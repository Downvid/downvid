package main

// Wails 壳的下载能力绑定。
//
// 与 `app.go` 分开是因为这两块职责不同：`app.go` 是「查信息 + 历史」，
// 这里是「跑进程 + 发进度事件」。混在一起会让 app.go 越来越难读。
//
// ## 依赖解析走 Go 边车
//
// 与桌面旧版一致：yt-dlp 不随包分发，由 Go 边车在用户的机器上**找**，
// 找不到才提示下载。这里调边车的 `detect` 子命令，不自己写候选路径表
// （那正是「依赖页说装了、加速页说没装」的来源）。

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/Downvid/downvid/app/internal/appdir"
	"github.com/Downvid/downvid/app/internal/changelog"
	"github.com/Downvid/downvid/app/internal/clipboard"
	"github.com/Downvid/downvid/app/internal/cookie"
	"github.com/Downvid/downvid/app/internal/deps"
	"github.com/Downvid/downvid/app/internal/download"
	"github.com/Downvid/downvid/app/internal/fetch"
	"github.com/Downvid/downvid/app/internal/image"
	"github.com/Downvid/downvid/app/internal/jsruntime"
	"github.com/Downvid/downvid/app/internal/netx"
	"github.com/Downvid/downvid/app/internal/parse"
	"github.com/Downvid/downvid/app/internal/pluginhost"
	"github.com/Downvid/downvid/app/internal/settings"
	"github.com/Downvid/downvid/app/internal/shell"
	"github.com/Downvid/downvid/app/internal/sidecar"
	wruntime "github.com/wailsapp/wails/v2/pkg/runtime"
)

// Dependency 是一次探测结果。
type Dependency struct {
	Kind     string `json:"kind"`
	Found    bool   `json:"found"`
	Optional bool   `json:"optional,omitempty"`
	Path     string `json:"path,omitempty"`
	Version  string `json:"version,omitempty"`
	Source   string `json:"source,omitempty"`
	Reason   string `json:"reason,omitempty"`
	Stale    bool   `json:"stale,omitempty"`
	Form     string `json:"form,omitempty"`
}

// DownloadProgress 是发给前端的进度事件载荷。
//
// 字段名与旧版 `download:progress` 事件**逐字一致**：前端只需把
// `window.electronAPI.onDownloadProgress` 换成 `EventsOn('download:progress')`。
type DownloadProgress struct {
	TaskID    string  `json:"taskId"`
	URL       string  `json:"url,omitempty"`
	Status    string  `json:"status"` // downloading / merging / completed / error / paused
	Percent   float64 `json:"percent"`
	TotalSize string  `json:"totalSize,omitempty"`
	Speed     string  `json:"speed,omitempty"`
	ETA       string  `json:"eta,omitempty"`
	// 数值版本：界面自己算速度会算错（暂停续传后是按起点平均的假速度），
	// 展示字符串又没法参与计算，所以数值单独给一份。
	TotalBytes int64 `json:"totalBytes"`
	BytesDone  int64 `json:"bytesDone"`
	// SpeedBps / ETASec **不加 omitempty**：0 是有效信息（换流、合并阶段要清掉旧速度），
	// 省略后前端只能沿用上一帧，表现为「速度一直不动」。
	SpeedBps float64 `json:"speedBps"`
	ETASec   float64 `json:"etaSec"`
	// StreamIndex 从 0 开始；StreamCount 是预期流数（视频+音频 = 2）。
	// 前端在 StreamIndex 变化时清空速度 / ETA，避免显示上一条流的旧值。
	StreamIndex   int     `json:"streamIndex"`
	StreamCount   int     `json:"streamCount"`
	StreamPercent float64 `json:"streamPercent"`
	Message       string  `json:"message,omitempty"`
	FilePath      string  `json:"filePath,omitempty"`
	Error         string  `json:"error,omitempty"`
}

// DetectDependencies 探测运行依赖（调 Go 边车）。
func (a *App) DetectDependencies() []Dependency {
	sidecar := a.sidecarPath()
	if sidecar == "" {
		// 边车没打进包里时如实说明，而不是返回空列表让界面显示「未找到」
		return []Dependency{
			{Kind: "yt-dlp", Found: false, Reason: "依赖探测程序缺失（downvid-deps 未打包）"},
		}
	}

	args := []string{"detect", "--managed-dir", a.managedBinDir(), "--json"}
	if st, err := a.settingsStore().Load(); err == nil {
		for kind, p := range st.DepPaths {
			if p != "" {
				args = append(args, "--manual", kind+"="+p)
			}
		}
		if st.Acceleration.Aria2Path != "" {
			args = append(args, "--manual", "aria2="+st.Acceleration.Aria2Path)
		}
	}

	out, err := runSidecar(sidecar, args...)
	if err != nil {
		log.Printf("[downvid] 依赖探测失败：%v", err)
		return []Dependency{{Kind: "yt-dlp", Found: false, Reason: err.Error()}}
	}

	var payload struct {
		Path    string       `json:"path"`
		Results []Dependency `json:"results"`
	}
	if err := json.Unmarshal([]byte(out), &payload); err != nil {
		return []Dependency{{Kind: "yt-dlp", Found: false, Reason: "探测结果解析失败"}}
	}

	// 采用边车解析好的 PATH（登录 shell 与当前进程合并后的那份）。
	//
	// 宿主要自己启动 yt-dlp / ffmpeg；GUI 进程的 PATH 通常只有系统目录，
	// 而托管目录里的 yt-dlp 是 zipapp，需要用户的 python3（≥3.11）。
	// 不接管这份 PATH 的话，检测（边车里跑）说「已就绪」，真正解析/下载
	// （宿主里跑）却启动失败——两边看到的是同一个依赖，却给出相反结论。
	// 空值表示边车版本较旧，不要覆盖现有 PATH。
	if payload.Path != "" {
		_ = os.Setenv("PATH", payload.Path)
	}
	return payload.Results
}

// ResolveYtdlp 返回可用的 yt-dlp 路径（找不到时返回空串）。
func (a *App) ResolveYtdlp() string {
	if d, ok := a.pathOf("yt-dlp"); ok {
		return d
	}
	return ""
}

// ytdlpMissing 在「没有可用 yt-dlp」时给出两句提示：纯文本与带标记的错误。
//
// 必须区分两种状态：
//   - **没找到**：`[[deps-missing:yt-dlp]]`，引导用户下载
//   - **找到了但版本过旧**：`[[deps-stale:yt-dlp]]`，引导用户更新
//
// 两者此前都返回 deps-missing，于是界面把「装了个旧版」说成「没装」。
// 用户按提示重新下载、检测页也明明写着「版本过旧」，解析却仍说「未找到」——
// 说的其实是同一件事，但看起来像两个互相矛盾的 bug。
func (a *App) ytdlpMissing() (clean, marked string) {
	for _, d := range a.detectCached() {
		if d.Kind != "yt-dlp" || d.Found {
			continue
		}
		if d.Stale {
			reason := d.Reason
			if reason == "" {
				reason = "yt-dlp 版本过旧，请在「设置 → 运行依赖」中更新"
			}
			return reason, "[[deps-stale:yt-dlp]]" + reason
		}
	}
	msg := "未找到可用的 yt-dlp，请在「设置 → 运行依赖」中下载后重试"
	return msg, "[[deps-missing:yt-dlp]]" + msg
}

// pathOf 在**一次探测**里取某个依赖的路径。
//
// ## 为什么要有这个（性能，但也是正确性）
//
// `StartDownload` 需要 yt-dlp、aria2、ffmpeg 三个路径。早先它分别调用
// `ResolveYtdlp()` / `resolveAria2()` / `ffmpegLocation()`，每个都独立跑一次
// 边车探测——**三次进程启动**，而每次探测都要真的执行 yt-dlp 读版本号
// （PyInstaller 构建首次 8~12 秒），三次就是半分钟。
//
// 用户点「下载」后要等半分钟才有第一字节，看起来就是「点了没反应」。
// 现在三处共享同一次探测结果。
func (a *App) pathOf(kind string) (string, bool) {
	for _, d := range a.detectCached() {
		if d.Kind == kind && d.Found && d.Path != "" {
			return d.Path, true
		}
	}
	return "", false
}

// depsCache / depsCachedAt 缓存一次探测结果。
//
// TTL 与 Go 边车里的 cacheTTL 一致（60 秒）。缓存只用于**下载发起前的路径解析**
// ——界面上的「检测依赖」按钮走 `DetectDependencies` 的实时探测，
// 不会被缓存挡住（用户点「重新检测」必须真的重新检测）。
var (
	depsCache    []Dependency
	depsCachedAt time.Time
	depsCacheMu  sync.Mutex
)

// depsCacheTTL 是「解析依赖路径」这份缓存的有效期。
//
// 只有**下载发起前的路径解析**（ResolveYtdlp / resolveAria2 / ffmpegLocation）
// 用它；界面上的「重新检测」走实时探测，不受影响。
//
// 原先 60 秒太短：一次完整探测要跑 4 个二进制的 `--version`（yt-dlp 首次
// 执行最慢 12 秒），于是「解析完等一会儿再点下载」会重新探测一遍，用户感觉
// 点了下载却半天没动静。依赖不会在一分钟内换位置，10 分钟足够，用户手动
// 下载/更新依赖时两侧都会显式 Invalidate。
const depsCacheTTL = 10 * time.Minute

// detectCached 取最近一次探测结果，超过 TTL 才重新探测。
func (a *App) detectCached() []Dependency {
	depsCacheMu.Lock()
	defer depsCacheMu.Unlock()

	if depsCache != nil && time.Since(depsCachedAt) < depsCacheTTL {
		return depsCache
	}
	result := a.DetectDependencies()
	depsCache = result
	depsCachedAt = time.Now()
	return result
}

// invalidateDepsCache 让下一次解析重新探测。
//
// 依赖刚下载完、或用户在设置里改了手动路径时必须调，否则会拿到旧路径。
func invalidateDepsCache() {
	depsCacheMu.Lock()
	depsCache = nil
	depsCachedAt = time.Time{}
	depsCacheMu.Unlock()
}

// buildArgs 把请求翻译成 yt-dlp 参数。
//
// 抽成方法是为了**能被测试**：`StartDownload` 会真的起进程，没法在单测里
// 断言参数；而这条映射恰恰出过 bug（`DownloadRequest` 少了 AudioTrack 字段，
// 于是界面上的音轨选择器完全不起作用，且没有任何报错）。
func (a *App) buildArgs(opts DownloadRequest) []string {
	// 只有 YouTube 用得到 JS 运行时；探测要真的执行一次 node，别的站点不付这个代价
	var jsRuntime *download.JSRuntime
	if download.IsYouTube(opts.URL) {
		jsRuntime = a.jsRuntime()
	}
	return download.BuildArgs(download.Options{
		TaskID:        opts.TaskID,
		URL:           opts.URL,
		FormatID:      opts.FormatID,
		DownloadMode:  opts.DownloadMode,
		HasAudio:      opts.HasAudio,
		Subtitles:     opts.Subtitles,
		AutoSubtitles: opts.AutoSubtitles,
		AudioTrack:    toDownloadAudioTrack(opts.AudioTrack),
		Proxy:         a.currentProxy(),
		FilenameTmpl:  opts.FilenameTemplate,
		Acceleration:  a.acceleration(),
	}, opts.OutputDir, download.BuildArgsContext{
		FfmpegLocation: a.ffmpegLocation(),
		Aria2Path:      a.resolveAria2(),
		JSRuntime:      jsRuntime,
	})
}

// startDirectDownload 走直链下载（抖音/快手），不经过 yt-dlp。
//
// 与 yt-dlp 路径共用的部分：进度事件名、`activeDownloads` 里的暂停句柄、
// 历史记录的落盘时机。差异只在「谁来拉字节」。
func (a *App) startDirectDownload(opts DownloadRequest) StartDownloadResult {
	// 直链也受同一并发上限约束：直链不走 download.Runner，必须在这里补上。
	a.mu.Lock()
	if len(a.directCancels)+a.runner.RunningCount() >= download.DefaultMaxConcurrent {
		limit := download.DefaultMaxConcurrent
		a.mu.Unlock()
		return StartDownloadResult{OK: false, Error: "已达并发上限（" + strconv.Itoa(limit) + "），请排队"}
	}
	a.mu.Unlock()

	client, err := netx.Client(a.currentProxy(), 0)
	if err != nil {
		// socks5 这类：如实告诉用户哪些功能用它、哪些不用。
		// 静默直连是最糟的选择（会暴露真实 IP 而用户不知道）。
		return StartDownloadResult{OK: false, Error: err.Error()}
	}

	// 输出文件名：与 yt-dlp 路径同一套模板规则，否则「同一个视频从两条路径下
	// 出来的文件名不一样」，用户会以为是两份东西。
	template := opts.FilenameTemplate
	if template == "" {
		template = "%(title)s.%(ext)s"
	}
	outputDir := opts.OutputDir
	if outputDir == "" {
		outputDir = a.downloadsDir
	}
	outputPath := filepath.Join(outputDir, directFilename(template, opts))

	ctx, cancel := context.WithCancel(context.Background())
	a.mu.Lock()
	if a.directCancels == nil {
		a.directCancels = map[string]context.CancelFunc{}
	}
	a.directCancels[opts.TaskID] = cancel
	a.mu.Unlock()

	// 进度节流：fetch 包已经节流到 200ms，这里可以直接转发
	onProgress := func(p fetch.DirectProgress) {
		a.emitProgress(DownloadProgress{
			TaskID:        opts.TaskID,
			URL:           opts.URL,
			Status:        "downloading",
			Percent:       p.Percent,
			TotalSize:     humanBytes(p.Total),
			Speed:         humanSpeed(p.SpeedBps),
			ETA:           humanETA(p.ETASec),
			TotalBytes:    p.Total,
			BytesDone:     p.Downloaded,
			SpeedBps:      p.SpeedBps,
			ETASec:        float64(p.ETASec),
			StreamIndex:   0,
			StreamCount:   1,
			StreamPercent: p.Percent,
			FilePath:      outputPath,
		})
	}

	go func() {
		defer func() {
			a.mu.Lock()
			delete(a.directCancels, opts.TaskID)
			a.mu.Unlock()
			cancel()
		}()

		res, err := (fetch.Direct{}).Download(ctx, fetch.DirectOptions{
			CDNURL:      opts.DirectURL,
			PageURL:     opts.URL,
			OutputPath:  outputPath,
			Connections: download.AccelerationConnections(a.acceleration()),
			Client:      client,
			OnProgress:  onProgress,
		})

		if errors.Is(err, context.Canceled) {
			// 用户暂停：.part 与检查点都还在，恢复时只请求未写入的范围
			a.emitProgress(DownloadProgress{
				TaskID: opts.TaskID, URL: opts.URL, Status: "paused", FilePath: outputPath,
			})
			return
		}
		if err != nil {
			a.emitProgress(DownloadProgress{
				TaskID: opts.TaskID, URL: opts.URL, Status: "error",
				Error: describeDirectError(err, opts.URL),
			})
			return
		}
		a.emitProgress(DownloadProgress{
			TaskID: opts.TaskID, URL: opts.URL, Status: "completed",
			Percent: 100, FilePath: res.Path,
		})
	}()

	return StartDownloadResult{OK: true}
}

// directFilename 按模板算文件名。
//
// 只实现模板里**真正常用**的几个占位符（title / id / ext / uploader / height）。
// 不追求与 yt-dlp 完全等价：直链这条路径拿不到 info JSON，能填的字段本来就少。
// 认不出来的占位符原样保留——那是用户自己写的，删掉会让文件名变得莫名。
func directFilename(template string, opts DownloadRequest) string {
	name := template

	ext := "mp4"
	if opts.DownloadMode == "audio" {
		ext = "m4a"
	}

	// title 用任务 id 兜底：拿不到标题时至少不会产生一个空文件名
	title := opts.Title
	if title == "" {
		title = opts.TaskID
	}

	replacements := []struct{ from, to string }{
		{"%(title)s", title},
		{"%(id)s", opts.TaskID},
		{"%(ext)s", ext},
		{"%(uploader)s", ""},
	}
	for _, r := range replacements {
		name = strings.ReplaceAll(name, r.from, r.to)
	}

	// 模板里没写扩展名时补上（与 yt-dlp 路径同一规则）
	if !strings.HasSuffix(strings.ToLower(name), "."+ext) {
		name += "." + ext
	}

	// 去掉路径分隔符：模板是用户可编辑的，`../` 之类会写到下载目录之外
	name = strings.Map(func(r rune) rune {
		switch r {
		case '/', '\\', 0:
			return '-'
		}
		return r
	}, name)
	return strings.TrimSpace(name)
}

// describeDirectError 把直链下载的错误翻译成人话。
func describeDirectError(err error, pageURL string) string {
	var requestErr *url.Error
	if errors.As(err, &requestErr) {
		if requestErr.Timeout() {
			return "下载连接超时，请检查网络后重试"
		}
		// net/http 的错误字符串会带完整请求地址，那里可能有短期签名。
		return "视频直链请求失败，请检查连接后重试"
	}
	renew := "请重新解析后再试"
	if parse.ParseDouyinMediaURL(pageURL) != nil {
		renew = "请重新复制可播放的视频文件链接"
	}
	msg := err.Error()
	switch {
	case strings.Contains(msg, "403"):
		return "平台拒绝了这次下载（403），直链可能已过期：" + renew
	case strings.Contains(msg, "404"):
		return "直链已失效（404）：" + renew
	case strings.Contains(msg, "超时"):
		return "下载连接超时：网络不稳定或直链已失效，请重试"
	}
	return msg
}

// 进度事件里的展示字段直接复用 internal/download 的格式化。
//
// 曾经这里自己写了一套（最小单位 B、一位小数），与下载进度行
// （最小单位 KB、四舍五入）不一致：同一次下载，事件里显示 "1.0 KB"、
// 命令行显示 "1 KB"。两套规则永远会对不上，所以只留一份。
func humanBytes(n int64) string { return download.FormatBytesInt(n) }

func humanSpeed(bps float64) string {
	if bps <= 0 {
		return ""
	}
	return download.FormatBytesInt(int64(bps)) + "/s"
}

func humanETA(sec int64) string {
	if sec <= 0 {
		return ""
	}
	return download.FormatETA(float64(sec))
}

// needsFfmpeg 判断这次下载是否必须用到 ffmpeg。
//
// 与 download.ExpectedStreams 的判定同源，但用途不同：那里决定进度怎么折算，
// 这里决定要不要在发起前拦下。字幕模式下 `--convert-subs` 由 yt-dlp 自己完成，
// 不经过 ffmpeg；已含音轨的视频也不需要合并。
func needsFfmpeg(opts DownloadRequest) bool {
	switch opts.DownloadMode {
	case "audio":
		// `-x --audio-format mp3` 是 ffmpeg 的后处理
		return true
	case "video":
		return !opts.HasAudio
	default:
		return false
	}
}

// StartDownload 启动一次下载（异步：立即返回，进度走 download:progress 事件）。
//
// 参数用一个结构体而不是长参数列表：Wails 会把结构体生成 TS 类型，
// 前端能获得字段提示；长参数列表在 TS 侧全是位置参数，改一个就全体错位。
func (a *App) StartDownload(opts DownloadRequest) StartDownloadResult {
	if opts.TaskID == "" || opts.URL == "" {
		return StartDownloadResult{OK: false, Error: "缺少 taskId 或 url"}
	}

	startedAt := time.Now()

	// 直链下载不需要 yt-dlp：只有走 yt-dlp 的路径才要求它存在。
	if opts.DirectURL != "" {
		return a.startDirectDownload(opts)
	}

	ytdlp := a.ResolveYtdlp()
	// 依赖探测是**同步**的：缓存命中是微秒级，未命中要起边车跑四个二进制的
	// --version（首次可达数秒）。用户点下载后那几秒的空白就来自这里或 Cookie 导出，
	// 有这行日志就能直接区分是哪一个。
	if cost := time.Since(startedAt); cost > 200*time.Millisecond {
		log.Printf("[downvid] 下载前置：依赖路径解析耗时 %.2fs", cost.Seconds())
	}
	if ytdlp == "" {
		// 「版本过旧」与「没找到」给不同的话；MissingKind 都带 yt-dlp，
		// 因为前端据此打开依赖面板——两种情况的下一步都是在那里处理。
		clean, _ := a.ytdlpMissing()
		return StartDownloadResult{OK: false, Error: clean, MissingKind: "yt-dlp"}
	}

	// 与 electron/download/ytdlp.ts 一致：YouTube 没有可用的 JS 运行时就不起 yt-dlp。
	// 解析时已经要求过一次，这里兜住「解析之后运行时没了」与解析缓存命中这两种情况。
	if download.IsYouTube(opts.URL) && a.jsRuntime() == nil {
		return StartDownloadResult{
			OK:          false,
			Error:       "YouTube 下载需要 JS 运行时：在「设置 → 运行依赖」下载 Deno（或安装 Node.js 22+）",
			MissingKind: deps.KindDeno,
		}
	}

	// 只有两种情况真的需要 ffmpeg：纯音频要转 MP3，视频要合并独立音轨
	// （选中格式自带音轨时 yt-dlp 不经过 ffmpeg）。缺了它 yt-dlp 会以一段
	// 英文报错结束，普通用户看不懂该做什么——提前拦下并带上 missingKind。
	if needsFfmpeg(opts) && a.ffmpegLocation() == "" {
		action := "合并音轨"
		if opts.DownloadMode == "audio" {
			action = "把音轨转成 MP3"
		}
		return StartDownloadResult{
			OK:          false,
			Error:       "下载需要 ffmpeg " + action + "，请在「设置 → 运行依赖」中下载后重试",
			MissingKind: deps.KindFfmpeg,
		}
	}

	args := a.buildArgs(opts)

	// 加速是否真的生效只有日志能看清：aria2 未找到 / 连接数=1 时
	// 走的是 yt-dlp 原生下载器，速度会差一个数量级，但界面毫无区别。
	{
		conns := download.AccelerationConnections(a.acceleration())
		aria := a.resolveAria2()
		mode := "native（aria2 未找到，连接数不起作用）"
		if aria != "" && conns > 1 {
			mode = "aria2×" + strconv.Itoa(conns)
		}
		log.Printf("[downvid] 下载引擎：%s，格式=%s，模板=%s", mode, opts.FormatID, opts.FilenameTemplate)
	}

	// 异步：Wails 的绑定方法若阻塞整个下载，界面会卡住
	go func() {
		prepStarted := time.Now()
		st, _ := a.settingsStore().Load()
		manualFile := ""
		if st.CookieMode == "manual" {
			manualFile = st.CookiesFile
		}
		attempts := a.cookieManager().GetAttempts(manualFile, true)
		log.Printf("[downvid] 下载前置：准备 %.2fs（cookie 尝试 %d 个，首个=%s）",
			time.Since(prepStarted).Seconds(), len(attempts), firstAttemptLabel(attempts))

		// 首帧进度到达的延迟与当时的速率：用户报「点了很久才开始动」时，
		// 这两行足以区分「进程启动慢」「网络慢」还是「只是界面没刷新」。
		var firstReported sync.Once
		var res download.RunResult
		var err error
		var failedBrowsers []string

		// 有解析缓存就用它跳过二次提取；失败（缓存过期/字段缺失）再退回正常提取。
		//
		// 但**只认一小时内**的缓存：info JSON 里的直链地址（googlevideo）几小时就
		// 过期，拿过期的缓存起步，yt-dlp 第一次注定失败、再回落完整提取——断点续传
		// 反而要等两遍。旧缓存直接跳过，一次正常提取更快。
		useInfo := ""
		if opts.InfoJSON != "" && fileExists(opts.InfoJSON) && cacheFileFresh(opts.InfoJSON, infoJSONMaxAge) {
			useInfo = opts.InfoJSON
		}

		for _, att := range attempts {
			for {
				runArgs := args
				runURL := opts.URL
				if useInfo != "" {
					runArgs = append(append([]string{}, args...), "--load-info-json", useInfo)
					runURL = "" // 有 info JSON 时 yt-dlp 不需要 URL
				}
				res, err = a.runner.Run(opts.TaskID, download.RunOptions{
					YtdlpPath:     ytdlp,
					Args:          runArgs,
					URL:           runURL,
					CookieArgs:    att.Args,
					OutputDir:     opts.OutputDir,
					WantSubtitles: opts.Subtitles,
					Streams:       expectedStreams(opts),
					OnEvent: func(ev download.Event) {
						if ev.Kind == "progress" {
							firstReported.Do(func() {
								log.Printf("[downvid] 首帧进度：距发起 %.2fs（%.1f%%，%s）",
									time.Since(prepStarted).Seconds(), ev.Percent, ev.Speed)
							})
						}
						a.forwardEvent(opts.TaskID, opts.URL, ev)
					},
				})

				if res.Paused {
					att.Cleanup()
					a.emitProgress(DownloadProgress{TaskID: opts.TaskID, URL: opts.URL, Status: "paused", FilePath: res.FilePath})
					return
				}
				// 缓存不可用（过期、缺 formats、被清理）→ 丢掉缓存并在当前 Cookie 尝试下立刻重跑完整提取。
				if useInfo != "" && (err != nil || (res.Code != nil && *res.Code != 0)) {
					log.Printf("[downvid] --load-info-json 失败，回落完整提取：%v", err)
					useInfo = ""
					continue
				}
				break
			}
			if err != nil {
				att.Cleanup()
				a.emitProgress(DownloadProgress{TaskID: opts.TaskID, URL: opts.URL, Status: "error", Error: err.Error()})
				return
			}
			if res.Code != nil && *res.Code == 0 {
				// Finish 内部保证「先提升快照、再清理临时文件」。
				// 这两步顺序写反会让快照永远建不起来，于是每次解析/下载都要
				// 重新解一遍 Chrome 的加密 Cookie 库（多等 2~4 秒，macOS 上还可能弹 Keychain）。
				a.cookieManager().Finish(att, true)
				// 成功即清掉本任务的 aria2 临时目录：否则半成品会一直堆在
				// 下载目录的 `.downvid-aria2/` 下（实测有机器堆到 36 GB）。
				// 暂停 / 失败**不清**——那份 `.aria2` 控制文件正是续传依据。
				if opts.OutputDir != "" {
					_ = os.RemoveAll(download.TempDirFor(opts.OutputDir, opts.TaskID))
				}
				a.emitProgress(DownloadProgress{
					TaskID: opts.TaskID, URL: opts.URL, Status: "completed",
					Percent: 100, FilePath: res.FilePath,
				})
				return
			}
			if cookie.IsCookieError(res.Stderr) {
				a.cookieManager().OnAttemptFailure(att, res.Stderr)
				if att.IsBrowser {
					failedBrowsers = append(failedBrowsers, att.Browser)
				}
				att.Cleanup()
				continue
			}
			// 非 0 退出但也不像 Cookie 问题：这条尝试结束，交给下面的错误分类。
			att.Cleanup()
			break
		}

		if res.Code != nil && *res.Code != 0 {
			// 用错误分类给出人话提示，而不是把 yt-dlp 的英文原文丢给用户
			kind := a.ClassifyError(res.Stderr)
			diag := a.Diagnostic(res.Stderr, "", "")
			if len(failedBrowsers) > 0 {
				diag += cookie.CookieFailureHint(failedBrowsers)
			}
			a.emitProgress(DownloadProgress{
				TaskID: opts.TaskID, URL: opts.URL, Status: "error",
				Error: diag, Message: kind,
			})
			return
		}
		a.emitProgress(DownloadProgress{
			TaskID: opts.TaskID, URL: opts.URL, Status: "completed",
			Percent: 100, FilePath: res.FilePath,
		})
	}()

	return StartDownloadResult{OK: true}
}

// PauseDownload 暂停（终止整棵进程树）。
//
// **不能在绑定调用里同步等待**：KillProcessTree 要先 SIGTERM 再等宽限期
// （3 秒）才 SIGKILL，而 Wails 的绑定调用是同步的——界面在这段时间里点什么都
// 没反应，用户看到的是「暂停按钮点了没用」。所以这里只做「标记 + 起后台终止」，
// 状态通过 download:progress 事件回到界面。
func (a *App) PauseDownload(taskID string) bool {
	// 直链：没有子进程，取消 ctx 即刻生效
	a.mu.Lock()
	cancel, isDirect := a.directCancels[taskID]
	a.mu.Unlock()
	if isDirect {
		cancel()
		return true
	}

	accepted := a.runner.MarkPaused(taskID)
	go func() {
		if !a.runner.Pause(taskID) {
			log.Printf("[downvid] 暂停 %s 失败：任务不在运行中", taskID)
		}
	}()
	return accepted
}

// toDownloadAudioTrack 把请求里的音轨转成 download 包的结构。
//
// 抽出来的理由：nil 与「空字段」必须区分开——nil 表示用户没选音轨
// （走默认 `bestaudio`），而非 nil 但 FormatID 为空则是前端传错了，
// 那种情况交给后端按语言匹配，别当成「没选」。
func toDownloadAudioTrack(t *DownloadAudioTrack) *download.AudioTrack {
	if t == nil {
		return nil
	}
	return &download.AudioTrack{
		FormatID: t.FormatID,
		Language: t.Language,
		IsM3U8:   t.IsM3U8,
	}
}

// DownloadRequest 是一次下载的参数。
type DownloadRequest struct {
	TaskID       string   `json:"taskId"`
	URL          string   `json:"url"`
	FormatID     string   `json:"formatId"`
	DownloadMode string   `json:"downloadMode"` // video / audio / subtitle
	HasAudio     bool     `json:"hasAudio"`
	Subtitles    []string `json:"subtitles"`
	// AutoSubtitles 是自动生成字幕的语言码（与 Subtitles 分开，见 download.Options）
	AutoSubtitles    []string `json:"autoSubtitles"`
	OutputDir        string   `json:"outputDir"`
	FilenameTemplate string   `json:"filenameTemplate"`
	// DirectURL 非空时走**直链下载**（抖音/快手），不经过 yt-dlp。
	//
	// 这两家的解析器给的是平台 CDN 直链，有效期只有几分钟；交给 yt-dlp
	// 会二次请求平台接口，拿不到同一份地址。所以解析器给了直链就必须直连。
	DirectURL string `json:"directUrl,omitempty"`
	// Title 用于直链路径的文件名（拿不到 info JSON，标题只能由前端带过来）
	Title string `json:"title,omitempty"`
	// InfoJSON 是解析阶段落盘的原始 info JSON（`userData/parse-cache/…`）。
	//
	// 有它就走 `--load-info-json`：下载不必再提取一遍。YouTube 上第二次提取
	// 实测要 15~25 秒（网页 + player API + nsig），这正是「点了下载半天不动」。
	// 文件不存在或 yt-dlp 报错时自动回落成正常提取（见下面的重试）。
	InfoJSON string `json:"infoJson,omitempty"`
	// AudioTrack 是选中的音轨（仅 YouTube 多音轨）。
	//
	// 早先这个字段根本不存在，于是界面上的「音轨」选择器**完全不起作用**：
	// 用户选了日语，下下来还是默认音轨，而且没有任何提示——因为后端
	// 压根没收到这个选择。download.Options.AudioTrack 早就支持了，
	// 断点只在这一次映射上。
	AudioTrack *DownloadAudioTrack `json:"audioTrack,omitempty"`
}

// DownloadAudioTrack 是前端传来的音轨选择。
type DownloadAudioTrack struct {
	FormatID string `json:"formatId"`
	Language string `json:"language"`
	IsM3U8   bool   `json:"isM3u8,omitempty"`
}

// StartDownloadResult 是启动结果。
type StartDownloadResult struct {
	OK bool `json:"ok"`
	// Error 是给用户看的说明
	Error string `json:"error,omitempty"`
	// MissingKind 非空时表示缺依赖，前端据此弹「一键下载」
	MissingKind string `json:"missingKind,omitempty"`
}

// ===== 内部：事件转发与路径解析 =====

// forwardEvent 把解析出的事件转成前端认识的形状。
func (a *App) forwardEvent(taskID, url string, ev download.Event) {
	switch ev.Kind {
	case "progress":
		// 多流时用整体百分比：单看 Percent 会在视频下完后停住，
		// 音频那一段完全看不到进度（用户看到的就是「卡在 99%」）。
		percent := ev.Percent
		if ev.StreamCount > 0 {
			percent = ev.OverallPercent
		}
		a.emitProgress(DownloadProgress{
			TaskID: taskID, URL: url, Status: "downloading",
			Percent: percent, TotalSize: ev.TotalSize, Speed: ev.Speed, ETA: ev.ETA,
			TotalBytes: ev.TotalBytes, BytesDone: ev.BytesDone,
			SpeedBps: ev.SpeedBps, ETASec: ev.ETASec,
			StreamIndex: ev.StreamIndex, StreamCount: ev.StreamCount, StreamPercent: ev.Percent,
		})
	case "merging":
		// 合并阶段没有下载速度，必须显式归零：否则界面停在最后一条流的
		// 「211 KB/s · 剩余 00:05」，看起来像卡死在 99%。
		a.emitProgress(DownloadProgress{
			TaskID: taskID, URL: url, Status: "merging",
			Percent: 99, Message: ev.Message, SpeedBps: 0, ETASec: 0,
		})
	case "file":
		if ev.FilePath != "" {
			a.emitProgress(DownloadProgress{TaskID: taskID, URL: url, Status: "downloading",
				Percent: 99, FilePath: ev.FilePath})
		}
	}
}

// expectedStreams 估算这次下载有几条独立的流（视频+音频 = 2）。
//
// 与 download.ExpectedStreams 同一套规则，单独写一份是因为壳里只有
// DownloadRequest，不构造 download.Options。
func expectedStreams(opts DownloadRequest) int {
	if opts.DownloadMode == "audio" || opts.DownloadMode == "subtitle" {
		return 1
	}
	if opts.HasAudio || opts.DirectURL != "" {
		return 1
	}
	return 2
}

// firstAttemptLabel 只用于日志：说明这次下载第一个 Cookie 来源是什么。
// 首个是 snapshot 时不会去碰浏览器 Cookie 库；是 chrome 等则会慢好几秒。
func firstAttemptLabel(attempts []cookie.Attempt) string {
	if len(attempts) == 0 {
		return "none"
	}
	return attempts[0].Label
}

func (a *App) emitProgress(p DownloadProgress) {
	a.emit("download:progress", p)
}

// resolveManagedDir 返回依赖托管目录。
// 三端统一固定在用户主目录下的 ~/.downvid/runtime/bin，防止不同系统环境数据目录差异导致下载或探测失败。
// 旧目录（userData/runtime/bin）里的依赖会被**逐项**搬过来（见 migrateTree）。
func resolveManagedDir(dataDir string) string {
	return appdir.ManagedBinDir(dataDir)
}

// managedBinDir 是 DownVid 自己下载的依赖目录。
func (a *App) managedBinDir() string {
	dataDir := a.dataDir
	if dataDir == "" {
		dataDir = resolveDataDir()
	}
	return resolveManagedDir(dataDir)
}

// sidecarPath 定位 Go 边车。
//
// 顺序是有讲究的，别随手调：
//
//  1. **带 sidecar 的构建（正式包）只认内嵌那份** —— 解到
//     `~/.downvid/runtime/bin/downvid-deps` 并用它。早先这里先找
//     `<app>/Contents/Resources/downvid-deps`，而 macOS 的 .app 恰好有 Resources
//     目录：从 Electron 版升级上来的用户，那里可能躺着一份**旧版边车**，于是
//     探测与安装跑的都是旧代码，界面还看不出来。内嵌那份永远与主程序同版本。
//  2. 开发构建（`wails dev` / `go run`，没有 `-tags withsidecar`）走仓库
//     `backend/build/<platform>-<arch>/`：那份是刚编的，才能测到当前改动。
//  3. 最后才是 Electron 时代的 Resources 位置，纯兜底。
func (a *App) sidecarPath() string {
	name := "downvid-deps"
	if runtime.GOOS == "windows" {
		name += ".exe"
	}

	// 1. 正式包：内嵌边车 → 落到托管目录（~/.downvid/runtime/bin）
	if sidecar.Available {
		dir := a.managedBinDir()
		if p, err := sidecar.Extract(dir); err == nil {
			return p
		} else {
			log.Printf("[downvid] 解出内嵌边车失败：%v", err)
		}
	}

	// 2. 开发：先看可执行文件同目录，再看仓库 backend/build/
	if exe, err := os.Executable(); err == nil {
		if dev := filepath.Join(filepath.Dir(exe), name); fileExists(dev) {
			return dev
		}
	}
	wd, _ := os.Getwd()
	for _, base := range []string{wd, filepath.Join(wd, "..")} {
		p := filepath.Join(base, "backend", "build", platformKey(), name)
		if fileExists(p) {
			return p
		}
	}

	// 3. 兜底：Electron 时代的 Resources/downvid-deps/（迁移过来的老安装才有）
	if exe, err := os.Executable(); err == nil {
		bundle := filepath.Join(filepath.Dir(exe), "..", "Resources", "downvid-deps", name)
		if fileExists(bundle) {
			return bundle
		}
	}
	return ""
}

func fileExists(p string) bool {
	st, err := os.Stat(p)
	return err == nil && st.Mode().IsRegular()
}

// platformKey 返回 electron 侧的目录命名（`darwin-arm64` 这种）。
func platformKey() string {
	arch := runtime.GOARCH // amd64 / arm64
	if runtime.GOOS == "linux" && arch == "amd64" {
		return "linux-x64"
	}
	if runtime.GOOS == "linux" && arch == "arm64" {
		return "linux-arm64"
	}
	if runtime.GOOS == "darwin" && arch == "amd64" {
		return "darwin-x64"
	}
	if runtime.GOOS == "windows" && arch == "amd64" {
		return "win32-x64"
	}
	return runtime.GOOS + "-" + arch
}

// ffmpegLocation 返回 ffmpeg 所在目录（yt-dlp 会在该目录里同时找 ffmpeg 与 ffprobe）。
func (a *App) ffmpegLocation() string {
	if st, err := a.settingsStore().Load(); err == nil {
		if p, ok := st.DepPaths["ffmpeg"]; ok && p != "" && fileExists(p) {
			return filepath.Dir(p)
		}
	}
	p, ok := a.pathOf("ffmpeg")
	if !ok {
		return ""
	}
	return filepath.Dir(p)
}

func (a *App) resolveAria2() string {
	if st, err := a.settingsStore().Load(); err == nil {
		if st.Acceleration.Aria2Path != "" && fileExists(st.Acceleration.Aria2Path) {
			return st.Acceleration.Aria2Path
		}
		if p, ok := st.DepPaths["aria2"]; ok && p != "" && fileExists(p) {
			return p
		}
	}
	p, _ := a.pathOf("aria2")
	return p
}

// acceleration 返回当前生效的加速设置。
//
// ## 这里的 bug 曾经让「加速」完全无效
//
// 早先 `accelEnabled` / `accelConnections` 只在 `NewApp()` 里初始化成
// `true / 8`，之后再没有任何地方写它们——`UpdateSettings` 只落盘，
// `ResetSettings` 只写默认文件。于是：
//
//   - 用户在滑块上拖到「激进」（16）→ 界面显示 16，实际仍是 8
//   - 用户关掉加速开关 → 界面关着，实际仍按 8 连接跑
//   - 重启后读回设置，但运行时状态还是 NewApp 的那份
//
// 表现是「加速开关和滑块都像摆设」。现在改为**每次都从设置文件读**，
// 唯一真相是 settings.json，运行时不再持有第二份可漂移的副本。
func (a *App) acceleration() *download.Acceleration {
	st, err := a.settingsStore().Load()
	if err != nil {
		// 设置读不出来时退回默认（开启 + 8 连接），而不是「静默关闭加速」：
		// 关掉加速会让下载慢一倍，用户却看不到任何提示。
		log.Printf("[downvid] 读取加速设置失败，回退默认值：%v", err)
		return download.NormalizeAccelerationPtr(nil)
	}
	return download.NormalizeAccelerationPtr(&download.Acceleration{
		Enabled:        st.Acceleration.Enabled,
		MaxConnections: st.Acceleration.MaxConnections,
	})
}

// jsRuntime / parseJSRuntime 返回可用的 JS 运行时（YouTube 需要），没有时返回 nil。
//
// 探测在 internal/jsruntime（electron/utils/js-runtime.ts 的移植，与 TS 交叉验证过）。
// 早先这里只用 exec.LookPath 查 PATH，而从 Finder / 程序坞 / 桌面启动的 GUI 进程
// 拿不到 shell 里配置的 PATH：Homebrew、nvm、fnm、mise 装的 node 全都找不到，
// 也不校验版本——低于 yt-dlp 最低要求的 Node 照样会被传过去。
func (a *App) jsRuntime() *download.JSRuntime {
	info := cachedJSRuntime()
	if !info.Available {
		return nil
	}
	return &download.JSRuntime{Path: info.Path, Kind: info.Kind}
}

func (a *App) parseJSRuntime() *parse.JSRuntime {
	info := cachedJSRuntime()
	if !info.Available {
		return nil
	}
	return &parse.JSRuntime{Path: info.Path, Kind: info.Kind, Version: info.Version}
}

// checkJSRuntime 是真实探测；测试里替换它，避免用例依赖宿主机装没装 Node。
var checkJSRuntime = jsruntime.Check

// jsRuntimeCache 只缓存**找到**的结果，TTL 与依赖探测一致（60 秒）。
//
// 每次解析 / 下载都执行一遍 `node --version` 没有必要；但「没找到」不能缓存——
// 用户照着提示装好 Node 后马上重试，必须立刻能用。
var (
	jsRuntimeCache    jsruntime.Info
	jsRuntimeCachedAt time.Time
	jsRuntimeCacheMu  sync.Mutex
)

func cachedJSRuntime() jsruntime.Info {
	jsRuntimeCacheMu.Lock()
	defer jsRuntimeCacheMu.Unlock()

	if jsRuntimeCache.Available && time.Since(jsRuntimeCachedAt) < depsCacheTTL {
		return jsRuntimeCache
	}
	info := checkJSRuntime(context.Background())
	if info.Available {
		jsRuntimeCache = info
		jsRuntimeCachedAt = time.Now()
	}
	return info
}

func (a *App) cookieManager() *cookie.Manager {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.cookieMgr == nil {
		a.cookieMgr = cookie.NewManager(a.dataDir)
	}
	return a.cookieMgr
}

// GetCookieStatus 返回当前系统/用户配置的 Cookie 可用状态。
func (a *App) GetCookieStatus() cookie.Status {
	st, err := a.settingsStore().Load()
	manualFile := ""
	if err == nil && st.CookieMode == "manual" {
		manualFile = st.CookiesFile
	}
	return a.cookieManager().GetCookieStatus(manualFile)
}

func (a *App) cookieArgs() []string {
	st, err := a.settingsStore().Load()
	manualFile := ""
	if err == nil && st.CookieMode == "manual" {
		manualFile = st.CookiesFile
	}
	attempts := a.cookieManager().GetAttempts(manualFile, true)
	if len(attempts) > 0 {
		return attempts[0].Args
	}
	return nil
}

// runSidecar 执行 Go 边车并返回 stdout。
//
// **必须有超时**：边车在探测依赖时会真的执行 yt-dlp / ffmpeg，
// 而 PyInstaller 构建的 yt-dlp 首次启动要 8~12 秒。没有超时的话
// 一个卡死的二进制会把整个界面拖住（Wails 的绑定调用是同步的）。
func runSidecar(sidecar string, args ...string) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 90*time.Second)
	defer cancel()

	cmd := exec.CommandContext(ctx, sidecar, args...)
	hideWindow(cmd)
	var stdout, stderr bytes.Buffer
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr

	if err := cmd.Run(); err != nil {
		return stdout.String(), fmt.Errorf("%v：%s", err, strings.TrimSpace(stderr.String()))
	}
	return stdout.String(), nil
}

// ===== 解析（前端最需要的能力）=====

// markParseMissingDeps 给「缺 JS 运行时」的解析错误补上依赖标记。
//
// parse 包只负责回答「没有可用的运行时」，不关心运行时怎么装；托管 Deno 属于
// 依赖体系。补上 `[[deps-missing:deno]]` 之后，前端能把这句话变成「下载运行依赖」
// 按钮，而不是让用户自己去装 Node（issue #107 的原始体验）。
//
// 只在运行时确实缺失时补：YouTube 的其它失败（验证脚本、格式）不该把用户
// 引去重下一份 37MB 的 Deno。
func markParseMissingDeps(err error) error {
	if err == nil {
		return nil
	}
	if parse.ClassifyParseError(err.Error()) != parse.KindRuntimeUnavailable {
		return err
	}
	return fmt.Errorf("[[deps-missing:%s]]%w", deps.KindDeno, err)
}

// Parse 解析一个 URL，返回视频信息（格式列表、音轨、字幕）。
//
// 这是 UI 的入口：粘贴链接 → 调这个 → 显示格式选择器。
//
// 失败时返回带 `[[parse-error:kind]]` 标记的错误消息，前端据此显示可行动提示
// （分类逻辑在 `internal/parse`，前端不重复实现——两处各判一次必然漂移）。
func (a *App) Parse(url string, proxy string) (*parse.VideoInfo, error) {
	// 文件地址不需要站点解析，也不要把它附带的临时签名传给第三方插件。
	if info := parse.ParseDouyinMediaURL(url); info != nil {
		return info, nil
	}

	parseStarted := time.Now()

	// 插件优先。插件是用户自己装的，认领链接时应当先于内置解析器与 yt-dlp：
	// 用户装它就是为了覆盖某个站点，若让 yt-dlp 先答，插件永远轮不到。
	//
	// 三种结果要分开处理：
	//   - 有插件认领且解析成功 → 直接返回
	//   - 没有插件认领（ErrNoPluginMatched）→ 继续走原来的链路，**不是错误**
	//   - 插件出错 → 报给用户，但**不阻断**后续解析
	//     （一个坏插件不该让用户连别的站点都解析不了）
	pluginStarted := time.Now()
	if info, pluginID, err := a.tryPlugins(url); info != nil {
		log.Printf("[downvid] 解析耗时 %.2fs（插件命中 %s）", time.Since(parseStarted).Seconds(), pluginID)
		// 插件给的是直链时，缓存它：直链有效期通常只有几分钟，
		// 缓存是为了让「解析后马上点下载」复用同一份签名地址。
		if pluginID != "" {
			log.Printf("[downvid] 由插件 %s 解析：%s", pluginID, url)
		}
		return info, nil
	} else if err != nil && !errors.Is(err, pluginhost.ErrNoPluginMatched) {
		log.Printf("[downvid] 插件解析失败（继续尝试内置解析器）：%v", err)
	}
	// 插件阶段即使没有命中也要计时间：装了插件却全部超时，是解析忽快忽慢的
	// 一个真实来源（每个插件单次 20 秒超时）。
	if elapsed := time.Since(pluginStarted); elapsed > 500*time.Millisecond {
		log.Printf("[downvid] 插件阶段耗时 %.2fs（未命中，继续 yt-dlp）", elapsed.Seconds())
	}

	ytdlp := a.ResolveYtdlp()
	// 抖音和快手拥有专属原生 API 解析，不需要 yt-dlp
	if ytdlp == "" && !parse.IsDouyin(url) && !parse.IsKuaishou(url) {
		// 带标记返回：前端据此区分「去下载」与「去更新」，而不是显示一句「解析失败」
		_, marked := a.ytdlpMissing()
		return nil, fmt.Errorf("%s", marked)
	}

	a.mu.Lock()
	parser := a.parser
	if parser == nil {
		parser = parse.NewParser()
		a.parser = parser
	}
	// 取一份局部的代理值：下面要多处用到，读字段两次中间可能被
	// UpdateSettings 改掉（那是另一个 goroutine），读到两个不同的值。
	effectiveProxy := a.proxy
	a.mu.Unlock()
	if proxy != "" {
		effectiveProxy = proxy
	}

	st, _ := a.settingsStore().Load()
	manualFile := ""
	if st.CookieMode == "manual" {
		manualFile = st.CookiesFile
	}
	// 抖音 / 快手的直连解析器走的是自己的 HTTP 请求，拿不到
	// `--cookies-from-browser` 这种只对 yt-dlp 生效的参数。自动模式下若已经有
	// 一份浏览器 Cookie 快照（上次 yt-dlp 成功导出的），就把它一并交给直连解析——
	// 否则直连那条永远是匿名请求，而抖音对匿名请求只会把短链重定向到站点首页。
	directAPICookies := manualFile
	if directAPICookies == "" {
		if snap := a.cookieManager().SnapshotPath(); fileExists(snap) {
			directAPICookies = snap
		}
	}

	// preferSnapshot=true：有 30 分钟内的浏览器 Cookie 快照时先用它。
	//
	// 这是「解析有时 3 秒、有时 11 秒」和「点了下载要等 3 秒」的主要原因：
	// 快照模式下 yt-dlp 直接读一个 txt 文件；没有快照才去解 Chrome 的加密
	// Cookie 库（macOS 上还要过 Keychain），每次都要多花几秒。
	// 快照失效时仍会按顺序回落到浏览器导出，行为不变。
	attempts := a.cookieManager().GetAttempts(manualFile, true)
	var lastErr error
	var failedBrowsers []string

	for _, att := range attempts {
		var rawStderr string
		attemptStarted := time.Now()
		info, err := parser.Parse(parse.ParseOptions{
			YtdlpPath:   ytdlp,
			URL:         url,
			Proxy:       effectiveProxy,
			CookieArgs:  att.Args,
			CookiesFile: directAPICookies,
			// 原始 info JSON 落在数据目录下而不是 /tmp：
			// 桌面端可能长期运行，/tmp 会被系统清理，而下载时要读它
			CacheDir:      filepath.Join(a.dataDir, "parse-cache"),
			Timeout:       90 * time.Second,
			DouyinBrowser: true,
			RawStderr:     &rawStderr,
			JSRuntime:     a.parseJSRuntime,
		})
		if err == nil {
			// 同下载路径：Finish 先提升快照、再清理临时文件
			a.cookieManager().Finish(att, true)
			log.Printf("[downvid] 解析耗时 %.2fs（cookie=%s，总 %.2fs）",
				time.Since(attemptStarted).Seconds(), att.Label, time.Since(parseStarted).Seconds())
			return info, nil
		}
		att.Cleanup()
		log.Printf("[downvid] 解析尝试 cookie=%s 失败（%.2fs）：%v",
			att.Label, time.Since(attemptStarted).Seconds(), err)
		lastErr = err
		checkStr := rawStderr
		if checkStr == "" {
			checkStr = err.Error()
		}
		if cookie.IsCookieError(checkStr) {
			a.cookieManager().OnAttemptFailure(att, checkStr)
			if att.IsBrowser {
				failedBrowsers = append(failedBrowsers, att.Browser)
			}
			continue
		}
		// 非 Cookie 错误（如网络中断、无效链接）不重试其他来源
		return nil, markParseMissingDeps(err)
	}

	if lastErr != nil && len(failedBrowsers) > 0 {
		return nil, markParseMissingDeps(fmt.Errorf("%s%s", lastErr.Error(), cookie.CookieFailureHint(failedBrowsers)))
	}
	return nil, markParseMissingDeps(lastErr)
}

// ParseDump 返回一份**固定的**解析结果，供 UI 在没有网络或依赖时联调。
//
// 单独一个方法而不是给 Parse 加 mock 开关：生产路径上不该有「假数据」分支，
// 那种开关迟早会在真实调用里被误开。
func (a *App) ParseDump() *parse.VideoInfo {
	acodecNone := "none"
	fi := parse.FmtInfo{
		Duration: 754,
		Formats: []parse.RawFormat{
			{FormatID: "30077", Vcodec: "hev1.1.6.L150", Acodec: &acodecNone, Height: 1080, FPS: 29.969, Tbr: 2070},
			{FormatID: "100026", Vcodec: "av01.0.00M.10", Acodec: &acodecNone, Height: 1080, FPS: 29.969, Tbr: 2000},
			{FormatID: "30080", Vcodec: "avc1.640032", Acodec: &acodecNone, Height: 1080, FPS: 29.97, Tbr: 3252},
			{FormatID: "30064", Vcodec: "avc1.640028", Acodec: &acodecNone, Height: 720, FPS: 29.97, Tbr: 1301},
		},
	}
	return &parse.VideoInfo{
		ID:         "demo",
		Title:      "示例视频标题 · 中文与 English 混排，用来检查换行与截断",
		Uploader:   "示例 UP 主",
		Duration:   754,
		WebpageURL: "https://example.com/v",
		Formats:    parse.BuildVideoFormats(fi, false),
		IsYoutube:  true,
		Subtitles: []parse.Subtitle{
			{Language: "zh-Hans", Name: "中文（简体）"},
			{Language: "en", Name: "English"},
		},
		AudioFormats: []parse.AudioFormat{
			{FormatID: "140", Quality: "128kbps", Ext: "m4a", Filesize: 12_000_000, ABR: 128},
			{FormatID: "251", Quality: "160kbps", Ext: "webm", Filesize: 15_000_000, ABR: 160},
		},
		AudioTracks: []parse.AudioTrack{
			{ID: "en", Name: "English", Language: "en", FormatID: "251"},
			{ID: "ja", Name: "日本語", Language: "ja", FormatID: "251"},
		},
	}
}

// ===== 运行依赖（你的 DepsDialog / SettingsView 需要）=====

// DetectDeps 探测所有运行依赖（带 60 秒缓存）。
//
// 边车缺失时返回一条「未找到」而不是空数组：空数组会让界面显示
// 「没有依赖」而不是「探测程序缺失」，两者的排查方向完全不同。
func (a *App) DetectDeps(force bool) []deps.Status {
	m := a.depsManager()
	snap, err := m.Detect(force)
	if err != nil {
		return []deps.Status{{
			Kind: deps.KindYtdlp, Found: false,
			Reason: err.Error(),
		}}
	}
	return snap.Results
}

// DepsSummary 返回「缺什么 / 哪个版本过旧」。
//
// 分开返回是因为修法不同：缺失要点「下载」，过旧要点「更新」。
func (a *App) DepsSummary() map[string]any {
	m := a.depsManager()
	snap, err := m.Detect(false)
	if err != nil {
		return map[string]any{"error": err.Error()}
	}
	missing, stale := deps.Summarize(snap)
	return map[string]any{
		"missing":    missing,
		"stale":      stale,
		"managedDir": m.ManagedDir(),
		"platform":   snap.Platform,
	}
}

// InstallDeps 下载并安装依赖。
//
// Wails 运行时在独立的 worker goroutine 执行该方法，前端通过 Promise 异步等待。
// 下载期间通过 `deps:progress` 事件流式推送进度。
func (a *App) InstallDeps(opts DepsInstallRequest) StartDownloadResult {
	m := a.depsManager()

	// 装之前先让探测缓存失效：装完的路径与版本都不一样了，
	// 不清的话下载发起时还会拿旧路径去 spawn
	invalidateDepsCache()
	defer invalidateDepsCache()

	mirror := opts.Mirror
	if mirror == "" {
		st := a.GetSettings()
		mirror = st.DepMirror
	}

	err := m.Install(deps.FetchOptions{
		Only:    opts.Only,
		Force:   opts.Force,
		Proxy:   a.currentProxy(),
		Mirror:  mirror,
		Timeout: 10 * time.Minute,
	}, func(p deps.Progress) {
		// 事件名与 TS 版一致：前端只把订阅方式换成 EventsOn
		a.emit("deps:progress", p)
	})

	if err != nil {
		a.emit("deps:progress", deps.Progress{Event: "error", Message: err.Error()})
		return StartDownloadResult{OK: false, Error: err.Error()}
	}
	// 下载完成后探测结果已失效（内容变了），主动推一次新状态
	a.emit("deps:progress", deps.Progress{Event: "done", Message: "依赖已就绪"})
	return StartDownloadResult{OK: true}
}

// CancelDepsInstall 取消依赖下载。
func (a *App) CancelDepsInstall() bool {
	return a.depsManager().Cancel()
}

// IsInstallingDeps 报告是否正在下载依赖。
func (a *App) IsInstallingDeps() bool {
	return a.depsManager().IsDownloading()
}

// OpenManagedDir 返回托管目录路径（前端用 OpenPath 打开）。
func (a *App) OpenManagedDir() string {
	return a.depsManager().ManagedDir()
}

// DepsInstallRequest 是依赖下载参数。
type DepsInstallRequest struct {
	Only   []deps.Kind `json:"only"`
	Force  bool        `json:"force"`
	Mirror string      `json:"mirror"`
}

// depsManager 惰性创建（sidecarPath 依赖 startup 里算出的路径）。
func (a *App) depsManager() *deps.Manager {
	a.mu.Lock()
	defer a.mu.Unlock()
	sc := a.sidecarPath()
	managedDir := a.managedBinDir()
	if a.deps == nil {
		a.deps = deps.NewManager(sc, managedDir)
	} else if a.deps.SidecarPath() == "" && sc != "" {
		a.deps.SetSidecarPath(sc)
	}
	return a.deps
}

// ===== 系统集成（打开文件 / 目录 / 链接 / 磁盘空间）=====

// OpenPathResult 是打开操作的结果。
//
// 用结构体而不是单个 bool：失败时前端要显示原因
// （「文件已被删除」与「没有权限」的处理方式完全不同）。
type OpenPathResult struct {
	OK    bool   `json:"ok"`
	Error string `json:"error,omitempty"`
}

// OpenPath 用系统默认程序打开文件或目录。
func (a *App) OpenPath(path string) OpenPathResult {
	if err := shell.OpenPath(path); err != nil {
		return OpenPathResult{Error: err.Error()}
	}
	return OpenPathResult{OK: true}
}

// ShowInFolder 在文件管理器里定位到该文件。
func (a *App) ShowInFolder(path string) OpenPathResult {
	if err := shell.ShowInFolder(path); err != nil {
		return OpenPathResult{Error: err.Error()}
	}
	return OpenPathResult{OK: true}
}

// DiskSpaceResult 是磁盘空间查询结果。
type DiskSpaceResult struct {
	Free  int64  `json:"free"`
	Total int64  `json:"total"`
	Error string `json:"error,omitempty"`
}

// GetDiskSpace 返回指定目录所在磁盘的剩余/总空间（字节）。
//
// 目录为空时用默认下载目录——前端不该为了查空间而先问一次下载目录在哪。
func (a *App) GetDiskSpace(dir string) DiskSpaceResult {
	if dir == "" {
		dir = a.downloadsDir
	}
	free, total, err := shell.DiskSpace(dir)
	if err != nil {
		return DiskSpaceResult{Error: err.Error()}
	}
	return DiskSpaceResult{Free: free, Total: total}
}

// ReadClipboard 返回系统剪贴板里的文本。
//
// ## 为什么由 Go 读而不是 navigator.clipboard
//
// WebView 里 `navigator.clipboard.readText()` 需要剪贴板权限，macOS 上会弹
// 系统授权对话框。用户点「粘贴」，看到的是一个权限菜单而不是真的粘贴，
// 还得再点一次「允许」——体验上就是「这个按钮没用」。
//
// 桌面程序读本机剪贴板是天经地义的，也不需要授权。失败时返回空串 +
// 错误信息，前端据此提示（而不是静默当成"剪贴板是空的"）。
func (a *App) ReadClipboard() ClipboardResult {
	text, err := clipboard.Read()
	if err != nil {
		return ClipboardResult{Error: err.Error()}
	}
	return ClipboardResult{Text: text}
}

// ClipboardResult 是读取剪贴板的结果。
type ClipboardResult struct {
	Text string `json:"text"`
	// Error 是给人看的原因（"剪贴板里没有文本" / "找不到命令 wl-paste"）
	Error string `json:"error,omitempty"`
}

// PickDirectory 弹系统目录选择框，返回用户选的目录（取消时返回空串）。
//
// ## 为什么必须是系统对话框
//
// 设置页「默认下载目录」旁边那个文件夹按钮，早先调的是 `openDownloadDir()`
// ——**打开**目录而不是**选择**目录。用户想换个保存位置，点一下却弹出了
// Finder，只能自己手动把路径敲进输入框。
//
// Wails 的对话框只能在 Go 侧弹（`runtime.OpenDirectoryDialog`），
// 前端的 `wailsjs/runtime` 里没有对应函数。
func (a *App) PickDirectory(title string) string {
	if a.ctx == nil {
		return ""
	}
	if strings.TrimSpace(title) == "" {
		title = "选择下载目录"
	}
	dir, err := wruntime.OpenDirectoryDialog(a.ctx, wruntime.OpenDialogOptions{
		Title: title,
		// 从当前下载目录开始：用户多半只是想换到相邻目录
		DefaultDirectory: a.downloadsDir,
	})
	if err != nil {
		log.Printf("[downvid] 打开目录选择框失败：%v", err)
		return ""
	}
	return dir
}

// PickFile 弹系统文件选择框，返回选中文件的路径（取消时返回空串）。
//
// 用于「Cookie 文件」。过滤器按扩展名收窄：这个字段只接受 cookies.txt
// 格式，让用户随手选一个 mp4 只会得到一句「格式不对」。
func (a *App) PickFile(title string, extensions []string) string {
	if a.ctx == nil {
		return ""
	}
	if strings.TrimSpace(title) == "" {
		title = "选择文件"
	}
	if len(extensions) == 0 {
		extensions = []string{"txt"}
	}
	// 传目录时带上当前值所在目录，比每次都从主目录开始顺手
	file, err := wruntime.OpenFileDialog(a.ctx, wruntime.OpenDialogOptions{
		Title:   title,
		Filters: []wruntime.FileFilter{{DisplayName: "文件", Pattern: "*." + strings.Join(extensions, ";*.")}},
	})
	if err != nil {
		log.Printf("[downvid] 打开文件选择框失败：%v", err)
		return ""
	}
	return file
}

// ChangelogList 返回全部更新日志条目（本地内嵌，离线可用）。
//
// 分了两个用途：
//   - 「关于」页展示历史版本
//   - 更新弹窗里，若 Release 没带 body（部分镜像不给），退回本地记录
//
// **出错时返回空切片而不是 nil**：Go 的 nil 切片会被 JSON 序列化成 `null`，
// 而前端的 `.map()` / `.length` 对 null 会直接抛 TypeError，整个「关于」页白屏。
// 空切片序列化成 `[]`，前端无需额外判空——这条是「后端把数据形状收紧」，
// 比让每个调用点都记得判空更可靠。
func (a *App) ChangelogList() []changelog.Entry {
	entries, err := changelog.Local()
	if err != nil {
		log.Printf("[downvid] 读取更新日志失败：%v", err)
		return []changelog.Entry{}
	}
	if entries == nil {
		return []changelog.Entry{}
	}
	return entries
}

// ChangelogCurrent 返回**当前运行版本**对应的更新日志。
//
// 找不到精确匹配时退回最新一条已发布版本 —— 开发构建（版本号为
// `0.0.0-dev`）在 CHANGELOG 里没有对应段落，直接返回空会让「关于」页
// 一片空白，用户会以为功能坏了。
func (a *App) ChangelogCurrent() *changelog.Entry {
	entries, err := changelog.Local()
	if err != nil {
		log.Printf("[downvid] 读取更新日志失败：%v", err)
		return nil
	}
	if e, ok := changelog.Find(entries, effectiveVersion()); ok {
		return &e
	}
	for _, e := range entries {
		if !e.Unreleased && e.Version != "" {
			return &e
		}
	}
	return nil
}

// ChangelogHistory 返回历史版本（从新到旧，不含 Unreleased）。
func (a *App) ChangelogHistory() []changelog.Entry {
	entries, err := changelog.Local()
	if err != nil {
		return []changelog.Entry{}
	}
	out := changelog.History(entries, effectiveVersion())
	if out == nil {
		return []changelog.Entry{}
	}
	return out
}

// TestProxy 实际测一次代理连通性。
//
// ## 为什么不能只做格式校验
//
// 早先前端的「测试」按钮只跑一个正则，于是 Clash 没开、端口填错、
// 协议写成 socks5 都显示「代理可用」。随后所有下载都超时，而用户
// 以为代理是好的——**假阳性比不检查更糟**。
//
// 现在真的发一次 HTTP 请求（经代理），并把失败翻译成人话
// （「连接被拒绝：代理软件没启动」比 `dial tcp ... connection refused` 有用）。
func (a *App) TestProxy(proxy string) netx.ProbeResult {
	// 空串表示「测直连」：这种情况下也值得测一次——用户可能只是想确认
	// 网络本身通不通，而那时不该返回「未配置代理」这种答非所问的结果。
	ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
	defer cancel()
	return netx.Probe(ctx, proxy)
}

// ===== 用户设置 =====

// GetSettings 读取用户设置。
//
// 文件损坏时**不静默**：返回默认值，同时通过 `settings:error` 事件告知前端
// （附备份路径）。旧实现吞掉错误返回默认值，用户看到「设置全丢」却没有提示。
func (a *App) GetSettings() settings.Settings {
	s := a.settingsStore()
	got, err := s.Load()
	if err != nil {
		a.emit("settings:error", map[string]any{
			"message": err.Error(),
			"path":    s.Path(),
		})
	}
	return got
}

// UpdateSettings 合并写入设置。
//
// 参数是 JSON 字符串而不是结构体：Wails 生成的 TS 类型对「部分字段」表达不出来
// （Go 的结构体字段没有 optional），而合并写入的前提就是「只传要改的字段」。
// 前端传 `{"proxy": "http://..."}` 即可，其余字段保持不变。
//
// **这是唯一的写入入口**。整体覆盖会把别的组件写的字段抹掉——
// 历史事故：在设置面板点一次「保存」，`depPaths` 就没了。
func (a *App) UpdateSettings(patchJSON string) OpenPathResult {
	var patch map[string]any
	if err := json.Unmarshal([]byte(patchJSON), &patch); err != nil {
		return OpenPathResult{Error: "设置格式无效：" + err.Error()}
	}
	if len(patch) == 0 {
		return OpenPathResult{OK: true}
	}

	s := a.settingsStore()
	_, err := s.Update(func(st *settings.Settings) {
		applySettingsPatch(st, patch)
	})
	if err != nil {
		return OpenPathResult{Error: err.Error()}
	}

	// 设置变了：重新从文件读运行时字段（代理），并清依赖探测缓存
	// （手动路径 / 代理会影响探测结果）
	a.syncRuntimeSettings()
	a.depsManager().InvalidateCache()
	// 手动路径 / 代理都可能改变探测结果：清掉这里的 60 秒缓存，
	// 否则用户改完设置后第一次下载仍会用旧路径
	invalidateDepsCache()
	return OpenPathResult{OK: true}
}

// ResetSettings 恢复默认值。
func (a *App) ResetSettings() OpenPathResult {
	if err := a.settingsStore().Save(settings.Defaults()); err != nil {
		return OpenPathResult{Error: err.Error()}
	}
	a.syncRuntimeSettings()
	a.depsManager().InvalidateCache()
	// 手动路径 / 代理都可能改变探测结果：清掉这里的 60 秒缓存，
	// 否则用户改完设置后第一次下载仍会用旧路径
	invalidateDepsCache()
	return OpenPathResult{OK: true}
}

// GetSettingsPath 返回设置文件路径（排障用）。
func (a *App) GetSettingsPath() string { return a.settingsStore().Path() }

// applySettingsPatch 把 JSON patch 应用到设置上。
//
// 逐字段处理而不是 `json.Unmarshal` 到结构体：后者对**部分字段**会把
// 未传的字段置零（`false` / `""`），那正是「合并写入」要避免的事。
func applySettingsPatch(st *settings.Settings, patch map[string]any) {
	str := func(key string, dst *string) {
		if v, ok := patch[key].(string); ok {
			*dst = v
		}
	}
	boolean := func(key string, dst *bool) {
		if v, ok := patch[key].(bool); ok {
			*dst = v
		}
	}

	str("downloadDir", &st.DownloadDir)
	str("filenameTemplate", &st.FilenameTemplate)
	str("preferredQuality", &st.PreferredQuality)
	str("cookieMode", &st.CookieMode)
	str("cookiesFile", &st.CookiesFile)
	str("proxy", &st.Proxy)
	str("depMirror", &st.DepMirror)
	str("updateSource", &st.UpdateSource)
	str("language", &st.Language)
	boolean("autoCheckUpdate", &st.AutoCheckUpdate)
	boolean("autoDownloadUpdate", &st.AutoDownloadUpdate)
	boolean("bypassProxy", &st.BypassProxy)

	if v, ok := patch["acceleration"].(map[string]any); ok {
		if enabled, ok := v["enabled"].(bool); ok {
			st.Acceleration.Enabled = &enabled
		}
		if n, ok := v["maxConnections"].(float64); ok {
			st.Acceleration.MaxConnections = int(n)
		}
		if p, ok := v["aria2Path"].(string); ok {
			st.Acceleration.Aria2Path = p
		}
	}

	if v, ok := patch["depPaths"].(map[string]any); ok {
		next := map[string]string{}
		for k, raw := range v {
			if s, ok := raw.(string); ok && s != "" {
				next[k] = s
			}
		}
		st.DepPaths = next
	}
}

// currentProxy 返回当前生效的代理（线程安全）。
func (a *App) currentProxy() string {
	a.mu.Lock()
	p := a.proxy
	a.mu.Unlock()
	// 「解析与下载不走代理」：TUN 机器上再传 --proxy 属于双重代理，实测更慢。
	// 放在这里统一处理，Parse / StartDownload / InstallDeps 都走同一份判断。
	if st, err := a.settingsStore().Load(); err == nil && st.BypassProxy {
		return ""
	}
	return p
}

// syncRuntimeSettings 把设置里「运行时要用到的字段」同步进内存。
//
// ## 为什么必须有这个函数
//
// 设置落盘 ≠ 生效。早先 `UpdateSettings` 只把 patch 写进 settings.json，
// 而 `Parse` / `StartDownload` / `InstallDeps` 读的是内存里的 `a.proxy`，
// `NewApp()` 之后再没人写过它。表现：
//
//   - 在设置页填了代理 → 解析/下载完全不走代理，用户以为代理不生效
//   - 重启后 `a.proxy` 仍是空串 → 代理「自己消失了」
//
// 加速设置在 `acceleration()` 里每次从文件读，不需要这份缓存；
// 代理需要，因为解析每次都会带上它。
func (a *App) syncRuntimeSettings() {
	st, err := a.settingsStore().Load()
	if err != nil {
		// 读不出来时保持现状：把代理清空会让「本来能下的」变成「下不了」
		log.Printf("[downvid] 读取设置失败，保留当前代理：%v", err)
		return
	}
	a.mu.Lock()
	a.proxy = strings.TrimSpace(st.Proxy)
	a.mu.Unlock()
}

// settingsStore 惰性创建设置存储。
func (a *App) settingsStore() *settings.Store {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.settings == nil {
		a.settings = settings.NewStore(filepath.Join(a.dataDir, "settings.json"))
	}
	return a.settings
}

// ===== 远程图片（B 站封面防盗链）=====

// FetchImage 抓取远程图片并返回 data URL。
//
// B 站（以及部分其他站点）的缩略图有防盗链：不带 Referer 直接请求会 403
// 或返回占位图。浏览器里 `<img src>` 拿不到，所以由主进程代抓。
//
// 失败时返回空串而不是抛错：前端用它渲染缩略图，失败应当退化成占位图，
// 弹错误框对用户没有价值。
func (a *App) FetchImage(url string, referer string) string {
	hc, err := netx.Client(a.currentProxy(), 15*time.Second)
	if err != nil {
		hc = nil
	}
	client := &image.Client{HTTP: hc}

	data, err := client.Fetch(url, referer)
	if err != nil {
		// 记日志而不是抛给前端：封面加载失败不是用户需要处理的事
		log.Printf("[downvid] 抓取图片失败 %s：%v", url, err)
		return ""
	}
	return data
}

// ReadHistoryPreview 读取本地历史预览缓存图片并返回 data URL（兜底开发模式等无法直连 /_downvid/ 的场景）。
func (a *App) ReadHistoryPreview(path string) string {
	return a.historyPreviews().DataURL(path)
}

// LoadPendingTasks 读取持久化在 dataDir/pending-tasks.json 的未完成与近期传输任务。
func (a *App) LoadPendingTasks() string {
	if a.dataDir == "" {
		return "[]"
	}
	data, err := os.ReadFile(filepath.Join(a.dataDir, "pending-tasks.json"))
	if err != nil || len(data) == 0 {
		return "[]"
	}
	return string(data)
}

// SavePendingTasks 原子写入传输队列快照到 dataDir/pending-tasks.json，保证跨重启不丢失。
func (a *App) SavePendingTasks(raw string) bool {
	if a.dataDir == "" {
		return false
	}
	if err := os.MkdirAll(a.dataDir, 0o755); err != nil {
		return false
	}
	target := filepath.Join(a.dataDir, "pending-tasks.json")
	tmp := target + ".tmp"
	if err := os.WriteFile(tmp, []byte(raw), 0o644); err != nil {
		return false
	}
	return os.Rename(tmp, target) == nil
}

// infoJSONMaxAge 是「解析缓存还能直接用来起下载」的时限。
//
// 依据是平台直链的有效期：YouTube 的 googlevideo 地址约 6 小时，抖音/快手更短。
// 取一小时是保守值——比它更旧的缓存，与其赌一把不如直接重新提取。
const infoJSONMaxAge = time.Hour

// cacheFileFresh 判断缓存文件是否还在可用时限内。
func cacheFileFresh(path string, maxAge time.Duration) bool {
	st, err := os.Stat(path)
	if err != nil {
		return false
	}
	return time.Since(st.ModTime()) <= maxAge
}
