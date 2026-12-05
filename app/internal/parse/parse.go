// Package parse —— 调 yt-dlp 解析视频信息。
//
// 这是 electron/parsers/ytdlp.ts 的执行部分移植。`formats.go` 已有格式列表的
// 纯逻辑，这里补上「跑进程 → 拿 JSON → 组装结果」。
//
// ## 与 TS 版的三个关键对齐点
//
//  1. **重试在同一次 Cookie 生命周期内完成**：临时 cookie 快照只在整轮重试
//     结束后清理。中途清理会让第二轮拿着一份已删除的文件去请求。
//  2. **成功路径上不跑 `--version`**：PyInstaller 构建一次 8~12 秒，为诊断用的
//     版本号多跑一次等于把解析时间翻倍。只在失败时才取。
//  3. **只取第一行 JSON**：多视频推文等播放列表会逐行输出多个 JSON，
//     取第一个才是用户点的那条。
package parse

import (
	"bufio"
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

// VideoInfo 是一次解析的结果。
//
// 字段名与 TS 侧 `VideoInfo` **逐字一致**（JSON 键也一样）：
// 前端直接读这些键，改名不会有类型错误，只会让界面显示空白。
type VideoInfo struct {
	ID           string        `json:"id"`
	Title        string        `json:"title"`
	Description  string        `json:"description"`
	Thumbnail    string        `json:"thumbnail"`
	Duration     float64       `json:"duration"`
	Uploader     string        `json:"uploader"`
	WebpageURL   string        `json:"webpageUrl"`
	Formats      []Format      `json:"formats"`
	AudioTracks  []AudioTrack  `json:"audioTracks,omitempty"`
	Subtitles    []Subtitle    `json:"subtitles,omitempty"`
	AudioFormats []AudioFormat `json:"audioFormats,omitempty"`
	// AutomaticCaptions 是自动生成的字幕（机器转录），与 Subtitles 分开列出。
	AutomaticCaptions []Subtitle `json:"automaticCaptions,omitempty"`
	// Music 非空且 IsMusic=true 时表示这是歌曲而不是视频。
	Music       *MusicInfo `json:"music,omitempty"`
	IsYoutube   bool       `json:"isYoutube"`
	ParseNotice string     `json:"parseNotice"`
	// CacheFile 是原始 info JSON 的落盘路径，下载时用 --load-info-json 跳过二次提取
	CacheFile string `json:"cacheFile,omitempty"`
	// DirectURL 平台 CDN 直链（仅抖音/快手；有它时后端不走 yt-dlp）
	DirectURL string `json:"directUrl,omitempty"`
}

// AudioTrack 是 YouTube 的多音轨。
type AudioTrack struct {
	ID       string `json:"id"`
	Name     string `json:"name"`
	Language string `json:"language"`
	FormatID string `json:"formatId"`
	IsM3U8   bool   `json:"isM3u8,omitempty"`
}

// Subtitle 是一条字幕。
type Subtitle struct {
	Language string `json:"language"`
	Name     string `json:"name"`
	URL      string `json:"url"`
}

// AudioFormat 是纯音频格式。
type AudioFormat struct {
	FormatID string  `json:"formatId"`
	Quality  string  `json:"quality"`
	Ext      string  `json:"ext"`
	Filesize int64   `json:"filesize"`
	ABR      float64 `json:"abr"`
	Acodec   string  `json:"acodec"`
}

// ParseOptions 是一次解析的参数。
type ParseOptions struct {
	// YtdlpPath 是 yt-dlp 可执行文件
	YtdlpPath string
	URL       string
	// Proxy 可选
	Proxy string
	// CookieArgs 是 cookie 相关参数（由调用方解析好再传入）
	CookieArgs []string
	// CookiesFile 可选，用户指定的 cookies.txt 路径（用于平台专属 API）
	CookiesFile string
	// CacheDir 是原始 info JSON 的落盘目录（空则用系统临时目录）
	CacheDir string
	// Timeout 是单次解析的总时限
	Timeout time.Duration
	// DouyinBrowser 允许在抖音详情接口被拦截时，读取临时浏览器中的公开播放器。
	DouyinBrowser bool
	// RawStderr 可选：接收最后一次 yt-dlp 执行失败时的原始 stderr 输出（供调用方判断 Cookie 错误以触发降级）
	RawStderr *string
	// JSRuntime 只在**解析 YouTube** 时调用，返回 nil 表示没有可用的 Node.js / Deno。
	//
	// 做成函数而不是值：探测要真的执行一次 `node --version`，别的站点用不到它，
	// 没必要为它们付这个代价（TS 版同样只在 YouTube 时才探测）。
	JSRuntime func() *JSRuntime
}

// JSRuntime 是 YouTube 需要的 JS 运行时（由调用方探测好再传入）。
type JSRuntime struct {
	Path    string
	Kind    string // "node" 或 "deno"，即 yt-dlp `--js-runtimes` 的名字
	Version string // 只用于诊断（`node@22.11.0`），可以为空
}

// Parser 负责解析，并缓存结果（含条数上限）。
type Parser struct {
	mu    sync.Mutex
	cache map[string]*cacheEntry
}

type cacheEntry struct {
	info *VideoInfo
	at   time.Time
}

const (
	// cacheTTL 与 TS 版一致：30 分钟
	cacheTTL = 30 * time.Minute
	// cacheMax 是**条数**上限。
	//
	// 内存里只缓存给前端的元数据，完整 info JSON 在磁盘上。
	// 条数上限同时限制内存中的结果和用于下载的缓存文件。
	cacheMax = 60
)

// NewParser 创建解析器。
func NewParser() *Parser {
	return &Parser{cache: map[string]*cacheEntry{}}
}

// --- yt-dlp 的 info JSON 形状（只取用到的字段）---

type rawInfo struct {
	ID          string                 `json:"id"`
	Title       string                 `json:"title"`
	Description string                 `json:"description"`
	Thumbnail   string                 `json:"thumbnail"`
	Duration    float64                `json:"duration"`
	Uploader    string                 `json:"uploader"`
	WebpageURL  string                 `json:"webpage_url"`
	Ext         string                 `json:"ext"`
	Formats     []rawFormat            `json:"formats"`
	Subtitles   map[string]rawSubtitle `json:"subtitles"`
	// AutomaticCaptions 是**自动生成**的字幕。
	//
	// 与 subtitles 分开：自动字幕是机器转录，可能不准，且几乎每个 YouTube 视频
	// 都有几十种语言。只有用户主动要「自动字幕」时才列出，否则格式选择器会被
	// 一百多条机器翻译淹没，把真正人工校对过的字幕挤到看不见。
	AutomaticCaptions map[string]rawSubtitle `json:"automatic_captions"`
	// 音乐元数据。纯音频站点（SoundCloud / Bandcamp / 各大音乐平台）靠这几项
	// 判断「这是歌曲而不是视频」。
	Track       string `json:"track"`
	Artist      string `json:"artist"`
	Album       string `json:"album"`
	ReleaseYear int    `json:"release_year"`
	// LiveStatus 为 "is_live" / "is_upcoming" 时是直播，没有可下载的成品文件。
	LiveStatus string `json:"live_status"`
}

type rawFormat struct {
	FormatID   string  `json:"format_id"`
	FormatNote string  `json:"format_note"`
	Ext        string  `json:"ext"`
	AudioExt   string  `json:"audio_ext"`
	Vcodec     string  `json:"vcodec"`
	Acodec     string  `json:"acodec"`
	Protocol   string  `json:"protocol"`
	Language   string  `json:"language"`
	Height     int     `json:"height"`
	Width      int     `json:"width"`
	FPS        float64 `json:"fps"`
	ABR        float64 `json:"abr"`
	TBR        float64 `json:"tbr"`
	Filesize   int64   `json:"filesize"`
	FilesizeAp int64   `json:"filesize_approx"`
}

// platformBlockedError 把「平台直连解析失败」包成带类别标记的错误。
//
// 不把解析器的原始错误直接抛给用户：那里面可能带 URL / 响应片段。
// 只输出我方构造的固定文案；cause 仅用于错误链（`errors.Is`），
// 不进入 Error()，避免把原始响应漏到界面上。
func platformBlockedError(kind ErrorKind, platform string, cause error) error {
	return wrappedError{
		msg: fmt.Sprintf("[[parse-error:%s]]%s：%s",
			kind, platform, ParseMessages[kind]),
		cause: cause,
	}
}

// wrappedError 是带 cause 的错误，供 `errors.Is/As` 穿透。
type wrappedError struct {
	msg   string
	cause error
}

func (e wrappedError) Error() string { return e.msg }
func (e wrappedError) Unwrap() error { return e.cause }

// Parse 解析一个 URL。
//
// 失败时返回的错误消息带 `[[parse-error:kind]]` 标记（与 TS 版同一份契约），
// 前端据此显示可行动的提示，而不是把 yt-dlp 的英文原文丢给用户。
func (p *Parser) Parse(opts ParseOptions) (*VideoInfo, error) {
	if info := ParseDouyinMediaURL(opts.URL); info != nil {
		return info, nil
	}
	if opts.Timeout <= 0 {
		opts.Timeout = 90 * time.Second
	}

	// 优先尝试平台专属高速 API（抖音 / 快手）
	//
	// ## 为什么这两家失败后要直接返回，而不是回落到 yt-dlp
	//
	// 早先这里是 `if err == nil { return }`，**错误被静默丢弃**，然后继续走
	// yt-dlp。结果是对这两家给出的是 yt-dlp 的错误，与真实原因无关：
	//
	//   - 抖音：真实原因是平台要求 a_bogus 请求签名（403 ArgusSecurityPlugin）。
	//     带完整浏览器登录态实测仍是 403，**配 Cookie 解决不了**。而 yt-dlp 回的是
	//     `Fresh cookies (not necessarily logged in) are needed`，界面于是让用户
	//     反复去配 Cookie。
	//   - 快手：yt-dlp 上游**没有** Kuaishou extractor，回落只会得到
	//     `Unsupported URL`，被改判成「需要登录」，同样指向一条死路。
	//
	// 所以这里把解析器的错误原样上报：至少指向真实原因。
	if IsDouyin(opts.URL) {
		started := time.Now()
		info, err := parseDouyinAPI(newHTTPClient(opts.Proxy, min(opts.Timeout, 15*time.Second)), opts.URL, opts.CookiesFile)
		if err == nil && info != nil {
			// CDN 签名会过期；用户重新解析是为了换一条地址，不能再交回旧缓存。
			return info, nil
		}
		// 先用已有的作品 ID（详情接口已经被签名拦掉时）；短链没能跳转到作品页时
		// ID 为空，也交给浏览器去跳——它自己执行站点脚本，比我们伪造签名可靠。
		if opts.DouyinBrowser && douyinBrowserEligible(err) {
			remaining := opts.Timeout - time.Since(started)
			if remaining > 0 {
				withTimeout := opts
				withTimeout.Timeout = remaining
				if info := parseDouyinBrowser(withTimeout, douyinBrowserFallbackID(err)); info != nil {
					return info, nil
				}
			}
		}
		// 保留已经分类的 HTTP / 短链错误，避免把网络或作品下架都误报成平台验证。
		var diagnosed wrappedError
		if errors.As(err, &diagnosed) || errors.Is(err, errDouyinDeadLink) || errors.Is(err, errDouyinNeedsCookie) {
			return nil, err
		}
		return nil, platformBlockedError(KindPlatformBlocked, "抖音", err)
	}
	key := opts.URL + "|" + opts.Proxy
	if cached := p.fromCache(key); cached != nil {
		return cached, nil
	}
	if IsKuaishou(opts.URL) {
		info, err := ParseKuaishouAPI(opts.URL, opts.CookiesFile, opts.Proxy)
		if err == nil && info != nil {
			p.toCache(key, info)
			return info, nil
		}
		return nil, platformBlockedError(KindUnsupportedURL, "快手", err)
	}

	if opts.YtdlpPath == "" {
		return nil, errors.New("[[deps-missing:yt-dlp]]未找到可用的 yt-dlp，请在「设置 → 运行依赖」中下载后重试")
	}

	isYoutube := IsYouTube(opts.URL)

	// 跨进程复用上一次的解析结果（重启后、从历史重新下载时最有用）。
	// 命中时**完全不启动 yt-dlp**，解析耗时从 6~10 秒降到几十毫秒。
	// allowManifests 传 true：能进缓存说明上次已经成功给出过格式列表。
	if cached := p.fromDiskCache(opts, isYoutube, true); cached != nil {
		p.toCache(key, cached)
		return cached, nil
	}

	state := RetryState{}
	allowManifests := false
	retries := 0

	// 解析阶段的参数：与 electron/parsers/ytdlp.ts 的 buildBaseArgs 对齐
	base := []string{
		"--ignore-config", "--no-playlist", "--playlist-items", "1",
		"--no-check-certificates", "--no-check-formats", "--quiet",
		"--socket-timeout", "10", "--extractor-retries", "1",
		"--user-agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
		"--add-header", "Accept-Language:en-US,en;q=0.9",
	}
	if !isYoutube {
		base = append(base, "--no-warnings")
	}
	if opts.Proxy != "" {
		base = append(base, "--proxy", opts.Proxy)
	}
	base = append(base, "--dump-json")

	// YouTube 必须带上 JS 运行时，与 electron/parsers/ytdlp.ts 的 dumpInfo 一致：
	// 找不到可用的 Node.js / Deno 时直接报 runtime-unavailable，**不起 yt-dlp**
	// （TS 侧由 test:parse:integration 钉住「不起进程」这一点）。
	// 不传 `--js-runtimes` 时 yt-dlp 只会在 PATH 里找 deno，用不上已经探测到的 node。
	runtimeVersion := ""
	if isYoutube {
		var rt *JSRuntime
		if opts.JSRuntime != nil {
			rt = opts.JSRuntime()
		}
		if rt == nil || rt.Path == "" || rt.Kind == "" {
			return nil, fmt.Errorf("[[parse-error:%s]]%s", KindRuntimeUnavailable, ParseMessages[KindRuntimeUnavailable])
		}
		base = append(base, "--js-runtimes", rt.Kind+":"+rt.Path)
		if rt.Version != "" {
			runtimeVersion = rt.Kind + "@" + rt.Version
		}
	}

	var line []byte
	var stderr string
	var lastErr error

	for {
		args := append([]string{}, base...)
		if isYoutube {
			args = append(args, YoutubeExtractorArgs(state)...)
		}
		args = append(args, opts.CookieArgs...)
		args = append(args, opts.URL)

		line, stderr, lastErr = runYtdlp(opts, args)
		if lastErr == nil {
			break
		}
		// 有上限：没有上限时「格式不可用 → 换客户端 → 又不可用」会来回重试，
		// 把一次解析拖成几十秒
		if !isYoutube || retries >= 2 {
			break
		}
		next := NextYoutubeRetry(stderr, state, "")
		if next == nil {
			break
		}
		state = *next
		retries++
		allowManifests = state.Manifests
	}

	if lastErr != nil {
		if opts.RawStderr != nil {
			*opts.RawStderr = stderr
		}
		kind := classifyForURL(stderr, opts.URL)
		return nil, fmt.Errorf("[[parse-error:%s]]%s", kind, ParseDiagnosticWithKind(stderr, kind, Versions{Runtime: runtimeVersion}))
	}

	if opts.RawStderr != nil && stderr != "" {
		*opts.RawStderr = stderr
	}

	var raw rawInfo
	if err := json.Unmarshal(line, &raw); err != nil {
		return nil, errors.New("[[parse-error:unknown]]解析响应格式无效")
	}

	info := p.buildInfo(&raw, isYoutube, allowManifests, opts)

	// 保存原始 JSON：下载时用 --load-info-json 跳过二次提取
	info.CacheFile = p.writeCacheFile(opts, raw.ID, line)

	p.toCache(key, info)
	return info, nil
}

// buildInfo 把 yt-dlp 的原始 JSON 组装成前端要的形状。
func (p *Parser) buildInfo(raw *rawInfo, isYoutube, allowManifests bool, opts ParseOptions) *VideoInfo {
	// 格式列表走纯逻辑（有 16 条用例与 TS 对拍）
	fi := FmtInfo{
		Formats:  make([]RawFormat, 0, len(raw.Formats)),
		Duration: raw.Duration,
		Ext:      raw.Ext,
	}
	for _, f := range raw.Formats {
		acodec := f.Acodec
		fi.Formats = append(fi.Formats, RawFormat{
			FormatID:    f.FormatID,
			URL:         "",
			Vcodec:      f.Vcodec,
			Acodec:      &acodec,
			Height:      f.Height,
			Width:       f.Width,
			FPS:         f.FPS,
			Ext:         f.Ext,
			Protocol:    f.Protocol,
			Filesize:    f.Filesize,
			FilesizeApp: f.FilesizeAp,
			Tbr:         f.TBR,
			Abr:         f.ABR,
			QualityLbl:  "",
			FormatNote:  f.FormatNote,
		})
	}
	formats := BuildVideoFormatsWithManifests(fi, isYoutube, allowManifests)

	info := &VideoInfo{
		ID:          raw.ID,
		Title:       raw.Title,
		Description: raw.Description,
		Thumbnail:   raw.Thumbnail,
		Duration:    raw.Duration,
		Uploader:    raw.Uploader,
		WebpageURL:  raw.WebpageURL,
		Formats:     formats,
		IsYoutube:   isYoutube,
	}
	if info.Title == "" {
		info.Title = "未知标题"
	}
	if info.WebpageURL == "" {
		info.WebpageURL = opts.URL
	}

	if isYoutube {
		info.AudioTracks = buildAudioTracks(raw.Formats)
		info.AudioFormats = buildAudioFormats(raw.Formats)
	}
	// 非 YouTube 的纯音频站点（SoundCloud / Bandcamp / 音乐平台）也要能选音频。
	//
	// 变异点（修之前真实存在的问题）：这里原本只有 `if isYoutube`，于是
	// SoundCloud 这类**只有音频格式**的站点：BuildVideoFormats 把所有格式都
	// 过滤掉（它们 height=0），最后走兜底分支产出一条「最佳画质」的假视频格式，
	// audioFormats 却是空的 —— 界面上既选不到音频，又把一首歌说成视频。
	if !isYoutube && len(info.AudioFormats) == 0 {
		info.AudioFormats = buildAudioFormats(raw.Formats)
	}

	info.Subtitles = buildSubtitles(raw.Subtitles)
	info.AutomaticCaptions = buildSubtitles(raw.AutomaticCaptions)
	if m := buildMusic(raw); m.IsMusic {
		info.Music = &m
	}

	return info
}

// MusicInfo 是「这是一首歌」的识别结果。
//
// 单独一层的理由：前端要据此把界面从「选画质」换成「选音质」，
// 并把标题显示成「歌手 - 曲名」而不是视频标题。
type MusicInfo struct {
	// IsMusic 表示这条链接大概率是歌曲而不是视频。
	IsMusic bool   `json:"isMusic"`
	Track   string `json:"track,omitempty"`
	Artist  string `json:"artist,omitempty"`
	Album   string `json:"album,omitempty"`
	Year    int    `json:"year,omitempty"`
}

// buildMusic 判断一条链接是不是歌曲。
//
// 判据分两层，**先看站点给的元数据，再看格式形态**：
//
//  1. yt-dlp 给出 track/artist（SoundCloud、Bandcamp、YouTube Music）——
//     这是站点自报的，最可信。
//  2. 否则看格式：**全部**格式都没有视频流（vcodec 为 none 或空）且至少有一条
//     音频，说明这条链接本身只有声音。若允许直播混入，会把「正在直播的音频
//     电台」也算成歌曲，所以排除直播。
//
// 只凭扩展名判断（ext == "m4a"）是不够的：YouTube 的纯音频轨也是 m4a，
// 但那条链接整体仍然是视频。
func buildMusic(raw *rawInfo) MusicInfo {
	m := MusicInfo{
		Track:  strings.TrimSpace(raw.Track),
		Artist: strings.TrimSpace(raw.Artist),
		Album:  strings.TrimSpace(raw.Album),
		Year:   raw.ReleaseYear,
	}
	if raw.LiveStatus != "" && raw.LiveStatus != "not_live" {
		return MusicInfo{}
	}
	if m.Track != "" || m.Artist != "" {
		m.IsMusic = true
		return m
	}

	audioOnly := false
	for _, f := range raw.Formats {
		switch f.Vcodec {
		case "none", "":
			if f.Acodec != "" && f.Acodec != "none" {
				audioOnly = true
			}
		default:
			// 存在任何一条带视频流的格式 → 这是视频，不是歌曲
			return MusicInfo{}
		}
	}
	if !audioOnly {
		return MusicInfo{}
	}
	// 站点没给曲名时退回标题，前端就不用为「有歌但没曲名」写分支
	m.IsMusic = true
	m.Track = strings.TrimSpace(raw.Title)
	return m
}

// isAudioOnlyFormat 判断一条格式是否「纯音频」。
//
// 与 formats.go 的过滤条件必须一致，否则「音频列表」与「视频列表」会重叠。
func isAudioOnlyFormat(f rawFormat) bool {
	return (f.Vcodec == "none" || f.Vcodec == "") &&
		f.Acodec != "" && f.Acodec != "none"
}

// buildAudioTracks 提取 YouTube 的多音轨。
//
// 两种形态（与 TS 版一致）：
//   - 多个语言的 m3u8 音轨 → 每种语言取最高分辨率的那条
//   - 否则从纯音频格式里按语言取码率最高的
func buildAudioTracks(formats []rawFormat) []AudioTrack {
	m3u8Best := map[string]rawFormat{}
	for _, f := range formats {
		if !strings.Contains(f.Protocol, "m3u8") || f.Language == "" {
			continue
		}
		if cur, ok := m3u8Best[f.Language]; !ok || f.Height > cur.Height {
			m3u8Best[f.Language] = f
		}
	}

	if len(m3u8Best) > 1 {
		out := make([]AudioTrack, 0, len(m3u8Best))
		for lang, f := range m3u8Best {
			out = append(out, AudioTrack{
				ID: lang, Name: langName(lang), Language: lang,
				FormatID: f.FormatID, IsM3U8: true,
			})
		}
		return sortTracks(out)
	}

	langBest := map[string]rawFormat{}
	for _, f := range formats {
		if f.Vcodec != "none" || f.Acodec == "" || f.Acodec == "none" || f.Language == "" {
			continue
		}
		if cur, ok := langBest[f.Language]; !ok || f.ABR > cur.ABR {
			langBest[f.Language] = f
		}
	}
	out := make([]AudioTrack, 0, len(langBest))
	for lang, f := range langBest {
		out = append(out, AudioTrack{ID: lang, Name: langName(lang), Language: lang, FormatID: f.FormatID})
	}
	return sortTracks(out)
}

// sortTracks 按语言排序：map 迭代顺序随机，不排序会让界面每次刷新都换顺序
func sortTracks(t []AudioTrack) []AudioTrack {
	for i := 1; i < len(t); i++ {
		for j := i; j > 0 && t[j].Language < t[j-1].Language; j-- {
			t[j], t[j-1] = t[j-1], t[j]
		}
	}
	return t
}

// buildAudioFormats 提取纯音频格式（按码率降序，最多 6 条）。
func buildAudioFormats(formats []rawFormat) []AudioFormat {
	var out []AudioFormat
	seenAbr := map[float64]bool{}
	for _, f := range formats {
		if f.Vcodec != "none" || f.Acodec == "" || f.Acodec == "none" {
			continue
		}
		if seenAbr[f.ABR] {
			continue
		}
		seenAbr[f.ABR] = true

		quality := f.FormatNote
		if f.ABR > 0 {
			quality = fmt.Sprintf("%.0fkbps", f.ABR)
		}
		ext := f.Ext
		if ext == "" {
			ext = f.AudioExt
		}
		if ext == "" {
			ext = "m4a"
		}
		size := f.Filesize
		if size == 0 {
			size = f.FilesizeAp
		}
		out = append(out, AudioFormat{
			FormatID: f.FormatID, Quality: quality, Ext: ext,
			Filesize: size, ABR: f.ABR, Acodec: f.Acodec,
		})
	}
	// 按码率降序
	for i := 1; i < len(out); i++ {
		for j := i; j > 0 && out[j].ABR > out[j-1].ABR; j-- {
			out[j], out[j-1] = out[j-1], out[j]
		}
	}
	if len(out) > 6 {
		out = out[:6]
	}
	return out
}

// rawSubtitle 只解码界面使用的第一个字幕格式。
type rawSubtitle struct {
	Name string `json:"name"`
	URL  string `json:"url"`
}

func (s *rawSubtitle) UnmarshalJSON(data []byte) error {
	// 外层解码器已验证 JSON；忽略字段类型错误，保留仍可用的字段。
	// 只读数组中的第一个值；后续格式已由外层验证，无须再次扫描。
	type fields rawSubtitle
	var first fields
	switch data[0] {
	case '[':
		_ = json.NewDecoder(bytes.NewReader(data[1:])).Decode(&first)
	case '{':
		_ = json.Unmarshal(data, &first)
	}
	*s = rawSubtitle(first)
	return nil
}

// buildSubtitles 把 yt-dlp 的 subtitles 对象转成列表。
func buildSubtitles(subs map[string]rawSubtitle) []Subtitle {
	if len(subs) == 0 {
		return nil
	}
	langs := make([]string, 0, len(subs))
	for lang := range subs {
		langs = append(langs, lang)
	}
	// 排序：map 迭代随机，不排序会每次刷新都换顺序
	for i := 1; i < len(langs); i++ {
		for j := i; j > 0 && langs[j] < langs[j-1]; j-- {
			langs[j], langs[j-1] = langs[j-1], langs[j]
		}
	}

	out := make([]Subtitle, 0, len(langs))
	for _, lang := range langs {
		// `live_chat` 不是字幕：直播录播里 yt-dlp 会把聊天回放放在 subtitles 下，
		// 它不是可读文本（是需要播放器渲染的 JSON），列出来只会让用户下了个
		// 打不开的文件。
		if lang == "live_chat" {
			continue
		}
		sub := subs[lang]
		if sub.Name == "" {
			sub.Name = lang
		}
		out = append(out, Subtitle{Language: lang, Name: sub.Name, URL: sub.URL})
	}
	return out
}

// langName 把语言代码转成可读名称。
//
// 只覆盖常见语言：完整的映射表在 electron/constants.ts 的 LANG_NAMES 里，
// 后续移植。未命中时用大写代码——总比空白好。
func langName(code string) string {
	names := map[string]string{
		"ja": "日本語", "en": "English", "zh": "中文(原始)", "zh-Hans": "中文(简体)",
		"zh-Hant": "中文(繁體)", "zh-CN": "中文(简体)", "zh-TW": "中文(繁體)",
		"zh-HK": "中文(香港)", "ko": "한국어", "fr": "Français", "de": "Deutsch",
		"es": "Español", "pt": "Português", "ru": "Русский",
	}
	if n, ok := names[code]; ok {
		return n
	}
	return strings.ToUpper(code)
}

// ===== 进程执行 =====

// runYtdlp 跑一次 yt-dlp，只保留 stdout 的第一条 JSON 和诊断用的 stderr。
//
// 超时从 **opts.Timeout** 来而不是固定值：解析的时限与下载不同
// （解析要等站点响应，下载要等字节）。
func runYtdlp(opts ParseOptions, args []string) (line []byte, stderr string, err error) {
	ctx, cancel := context.WithTimeout(context.Background(), opts.Timeout)
	defer cancel()

	cmd := exec.CommandContext(ctx, opts.YtdlpPath, args...)
	if dir := filepath.Dir(opts.YtdlpPath); dir != "" {
		cmd.Dir = dir
	}
	hideWindowParse(cmd)
	cmd.WaitDelay = time.Second

	var errBuf strings.Builder
	cmd.Stderr = &errBuf
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		return nil, "", err
	}
	if err := cmd.Start(); err != nil {
		return nil, "", err
	}
	// 子进程退出后，其后代仍可能持有管道；超时时也要唤醒扫描和排空。
	stop := context.AfterFunc(ctx, func() { _ = stdout.Close() })
	defer stop()
	line = firstJSONLine(stdout)
	// 不再保留后续输出，但必须读完才能 Wait，否则子进程可能阻塞在写管道。
	_, _ = io.Copy(io.Discard, stdout)
	if err := cmd.Wait(); err != nil {
		return nil, errBuf.String(), err
	}
	return line, errBuf.String(), ctx.Err()
}

func firstJSONLine(r io.Reader) []byte {
	sc := bufio.NewScanner(r)
	sc.Buffer(make([]byte, 0, 64*1024), 64<<20)
	for sc.Scan() {
		line := sc.Bytes()
		if trimmed := bytes.TrimSpace(line); len(trimmed) > 0 && trimmed[0] == '{' {
			// 此后不再使用 Scanner，解码和落盘共用这段字节。
			return line
		}
	}
	return nil
}

// ===== 缓存 =====

func (p *Parser) fromCache(key string) *VideoInfo {
	p.mu.Lock()
	defer p.mu.Unlock()

	e, ok := p.cache[key]
	if !ok {
		return nil
	}
	if time.Since(e.at) > cacheTTL {
		delete(p.cache, key)
		return nil
	}
	return e.info
}

func (p *Parser) toCache(key string, info *VideoInfo) {
	p.mu.Lock()
	defer p.mu.Unlock()

	p.cache[key] = &cacheEntry{info: info, at: time.Now()}

	// 超过条数上限时淘汰最旧的。
	// **必须有上限**，只按 TTL 清理不够——见 cacheMax 的注释。
	for len(p.cache) > cacheMax {
		var oldestKey string
		var oldest time.Time
		for k, v := range p.cache {
			if oldestKey == "" || v.at.Before(oldest) {
				oldestKey, oldest = k, v.at
			}
		}
		if oldestKey == "" {
			break
		}
		if e := p.cache[oldestKey]; e != nil && e.info.CacheFile != "" {
			_ = os.Remove(e.info.CacheFile)
		}
		delete(p.cache, oldestKey)
	}
}

// writeCacheFile 把原始 info JSON 落盘（下载时 --load-info-json 用）。
func (p *Parser) writeCacheFile(opts ParseOptions, id string, line []byte) string {
	dir := opts.CacheDir
	if dir == "" {
		dir = os.TempDir()
	}
	if id == "" {
		id = fmt.Sprintf("%d", time.Now().UnixNano())
	}
	// ID 可能有非法字符，只保留字母数字与连字符
	safe := strings.Map(func(r rune) rune {
		if (r >= 'a' && r <= 'z') || (r >= 'A' && r <= 'Z') || (r >= '0' && r <= '9') || r == '-' || r == '_' {
			return r
		}
		return '_'
	}, id)

	// 目录可能不存在（首次运行 / 用户清过数据目录）。
	// 不 MkdirAll 的话 WriteFile 会失败，而失败被静默返回空串——
	// 表现是「下载时二次提取」而不是报错：解析能用，只是慢一倍，极难归因。
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return ""
	}

	path := filepath.Join(dir, "downvid-"+safe+".json")
	if err := os.WriteFile(path, line, 0o644); err != nil {
		return ""
	}
	// 同时写一份「URL → 缓存文件」的指针。
	//
	// 内存缓存只活在一个进程里：应用重启、或用户从历史点「重新下载」时，
	// 明明有一份 2 分钟前的完整 info JSON，却仍要再跑一遍 yt-dlp 提取
	// （YouTube 上实测 6~10 秒）。指针让跨进程复用成为可能。
	p.writeURLCachePointer(opts, safe)
	return path
}

// urlCachePointerMaxAge 是「URL 指针还能指回缓存」的时限。
//
// 比下载用的 infoJSONMaxAge（1 小时）短：解析结果里的事件、额外元数据可能过期，
// 而用户对「刚解析过又解析」的期待就是秒出。20 分钟足够覆盖典型操作。
const urlCachePointerMaxAge = 20 * time.Minute

// urlCacheKey 是 URL + 代理的哈希，用于指针文件名。
func urlCacheKey(opts ParseOptions) string {
	h := sha256.Sum256([]byte(opts.URL + "|" + opts.Proxy))
	return hex.EncodeToString(h[:8])
}

func (p *Parser) writeURLCachePointer(opts ParseOptions, safeID string) {
	dir := opts.CacheDir
	if dir == "" {
		dir = os.TempDir()
	}
	pointer := filepath.Join(dir, "url-"+urlCacheKey(opts)+".ptr")
	if err := os.WriteFile(pointer, []byte(safeID), 0o644); err != nil {
		// 指针只是加速手段，失败不影响正确性
		return
	}
}

// fromDiskCache 尝试用上次落盘的原始 JSON 重建解析结果。
//
// 只对「YT-DLP 通用解析」生效：抖音/快手的结果含短期签名直链，
// 交回旧缓存会让用户拿到必然 403 的地址（那种情况必须重新解析）。
func (p *Parser) fromDiskCache(opts ParseOptions, isYoutube, allowManifests bool) *VideoInfo {
	dir := opts.CacheDir
	if dir == "" {
		return nil
	}
	pointer := filepath.Join(dir, "url-"+urlCacheKey(opts)+".ptr")
	st, err := os.Stat(pointer)
	if err != nil || time.Since(st.ModTime()) > urlCachePointerMaxAge {
		return nil
	}
	rawID, err := os.ReadFile(pointer)
	if err != nil {
		return nil
	}
	id := strings.TrimSpace(string(rawID))
	if id == "" || strings.ContainsAny(id, "/\\.") {
		return nil
	}
	data, err := os.ReadFile(filepath.Join(dir, "downvid-"+id+".json"))
	if err != nil {
		return nil
	}
	var raw rawInfo
	if err := json.Unmarshal(data, &raw); err != nil {
		return nil
	}
	info := p.buildInfo(&raw, isYoutube, allowManifests, opts)
	info.CacheFile = filepath.Join(dir, "downvid-"+id+".json")
	return info
}

// CleanupTempFiles 清理缓存里记录的临时文件（退出时调用）。
//
// 不清理的话，`/tmp` 里会堆积几十上百个 `downvid-*.json`（每个几百 KB），
// 系统重启前不会回收。
func (p *Parser) CleanupTempFiles() {
	p.mu.Lock()
	defer p.mu.Unlock()
	for _, e := range p.cache {
		if e.info != nil && e.info.CacheFile != "" {
			_ = os.Remove(e.info.CacheFile)
		}
	}
	p.cache = map[string]*cacheEntry{}
}
