package main

// Wails 桌面壳的 Go 侧。
//
// ## 设计原则：壳只做「搬运」
//
// 这个文件里**不该有业务逻辑**——所有规则都在 `internal/*` 里（那些都有测试
// 与 TS 对拍）。壳的职责只有三件：
//   1. 把窗口/启动/退出接起来
//   2. 把 `internal/*` 暴露成 Wails 绑定方法（前端可调）
//   3. 把数据目录从 Electron 的 `app.getPath('userData')` 换成 Go 侧推导
//
// 一旦业务规则漏到这里，就会出现「桌面端一套、容器端另一套」——
// 那正是这次重构要消掉的东西。
//
// ## 与容器端的关系
//
// 容器端（`cmd/downvid-server`）与本壳**共用同一批 `internal/*`**，
// 区别只在传输层：那边是 WebSocket RPC，这边是 Wails 绑定。

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/Downvid/downvid/app/internal/changelog"
	"github.com/Downvid/downvid/app/internal/cookie"
	"github.com/Downvid/downvid/app/internal/deps"
	"github.com/Downvid/downvid/app/internal/download"
	"github.com/Downvid/downvid/app/internal/history"
	"github.com/Downvid/downvid/app/internal/image"
	"github.com/Downvid/downvid/app/internal/parse"
	"github.com/Downvid/downvid/app/internal/settings"
	"github.com/Downvid/downvid/app/internal/shell"
	"github.com/Downvid/downvid/app/internal/update"
	wruntime "github.com/wailsapp/wails/v2/pkg/runtime"
)

// version 由构建期注入：-ldflags "-X main.version=1.6.0"
var version = "0.0.0-dev"

// buildDate 由构建期注入：-ldflags "-X main.buildDate=2026.10.26"
var buildDate = ""

// arch 由构建期注入：-ldflags "-X main.arch=wails"
//
// 决定**这个二进制属于哪个架构**（electron / wails）。用途：
//   - 新架构版要知道自己已经是新架构，不去读 electron-updater 的清单
//   - 过渡版（electron）要能被提示「可以迁移到新架构」
//
// 默认值必须是 electron：未注入时（比如手动 `go run`）按老架构处理最保守。
// 反过来若默认 wails，过渡版会误判自己是新架构、跳过 electron 更新通道。
var arch = string(update.ArchElectron)

func init() {
	update.CurrentArchitecture = update.Architecture(arch)
}

// App 是暴露给前端的绑定对象。
//
// Wails 会把它的**导出方法**生成到 `frontend/wailsjs/go/main/App.js`。
// 方法签名要简单：参数与返回值都必须是可 JSON 序列化的类型，
// 不要用 interface{}（生成的 TS 声明会变成 any，前端失去类型检查）。
type App struct {
	ctx context.Context

	dataDir      string
	downloadsDir string
	historyPath  string

	// emitHook 是测试钩子：非 nil 时代替 Wails 的事件发送。
	// 生产路径上永远是 nil——这样测试不用启动 Wails 运行时也能验证事件。
	emitHook func(event string, data any)

	// 解析器（带缓存，复用避免每次解析都新建）
	parser *parse.Parser

	// 依赖管理器（惰性创建，见 bindings_download.go 的 depsManager）
	deps *deps.Manager

	// 设置存储（惰性创建）
	settings *settings.Store

	// Cookie 管理器（惰性创建，见 bindings_download.go 的 cookieManager）
	cookieMgr *cookie.Manager

	// 图片抓取客户端（惰性创建）
	imageClient *image.Client

	// 下载相关（由 bindings_download.go 使用）
	runner *download.Runner

	// directCancels 是直链下载的暂停句柄（taskId → cancel）。
	//
	// 直链走的是 Go 自己的 HTTP 拉取，没有子进程可杀，所以暂停 = 取消 ctx。
	// yt-dlp 那条路径用的是 runner 里的进程句柄，两者不能混用。
	directCancels map[string]context.CancelFunc

	// proxy 是**当前生效**的代理。
	//
	// 与加速设置不同，它必须缓存在内存里：`Parse` 每次都会带上它，
	// 而每次解析都去读一次设置文件纯属浪费。启动时从设置载入（见 startup），
	// `UpdateSettings` / `ResetSettings` 写回（见 syncRuntimeSettings）。
	proxy string

	updateMu          sync.Mutex
	updateGeneration  uint64
	updateCancel      context.CancelFunc
	updatePlan        *update.WMLPlan
	updateVersion     string
	updateDownloading bool

	mu sync.Mutex
}

// NewApp 构造绑定对象。
//
// 加速设置**不放在这里**：它必须每次从 settings.json 读（见
// bindings_download.go 的 acceleration）。留一份内存副本就会有
// 「设置页显示 16、实际跑 8」这种漂移，而那正是之前的 bug。
func NewApp() *App {
	return &App{runner: download.NewRunner()}
}

// startup 是 Wails 的启动回调，拿到可用于发事件的 context。
func (a *App) startup(ctx context.Context) {
	a.ctx = ctx

	a.dataDir = resolveDataDir()
	a.downloadsDir = resolveDownloadsDir()
	a.historyPath = resolveHistoryPath(a.dataDir)

	if err := os.MkdirAll(a.downloadsDir, 0o755); err != nil {
		log.Printf("[downvid] 无法创建下载目录 %s：%v", a.downloadsDir, err)
	}

	// 把设置里「运行时要用到」的字段载入内存。
	//
	// 不做这一步的话，**重启后代理设置不生效**：settings.json 里有 proxy，
	// 但内存里的 a.proxy 只在 NewApp() 里被置空过，之后没人读文件。
	// 用户会以为「代理设置丢了」，实际是从来没被读回来。
	a.syncRuntimeSettings()

	log.Printf("[downvid] version=%s dataDir=%s downloads=%s", effectiveVersion(), a.dataDir, a.downloadsDir)
}

// shutdown 在退出时清理。
func (a *App) shutdown(ctx context.Context) {
	a.updateMu.Lock()
	a.updateGeneration++
	if a.updateCancel != nil {
		a.updateCancel()
		a.updateCancel = nil
	}
	a.updatePlan.Close()
	a.updatePlan = nil
	a.updateMu.Unlock()

	// 抖音解析共用的无头浏览器必须显式关掉：它是独立进程，
	// 不关会在退出后残留一个 Chrome（用户会当成异常）。
	parse.CloseDouyinBrowser()

	// 解析缓存里的原始 info JSON 也在这里清：否则 /tmp 式的临时文件
	// 会一直堆到系统重启。
	if a.parser != nil {
		a.parser.CleanupTempFiles()
	}
}

// ===== 应用信息 =====

// effectiveVersion 是「当前这个二进制是哪个版本」的**唯一判定处**。
//
// 开发构建（`go build` / `wails build` / `wails dev`，都没有 `-X main.version`）
// 的版本号是 `0.0.0-dev`，界面不能把它显示出来，更新检查也不能拿它去比：
// 否则界面写着 1.6.4、更新检查却拿 0.0.0-dev 去比最新 Release（1.6.4），
// 得出「有新版本」——用户点进去发现版本号和自己的完全一样。
// 所以两条路径必须共用这一个函数。
func effectiveVersion() string {
	if version != "" && version != "0.0.0-dev" {
		return version
	}
	// 退回 CHANGELOG 里最近一条已发布版本
	if entries, err := changelog.Local(); err == nil {
		for _, e := range entries {
			if !e.Unreleased && e.Version != "" {
				return e.Version
			}
		}
	}
	return version
}

// hasNewerRelease 判断最新 Release 是否比「本机这个二进制」新。
//
// 单独成函数是为了能被单测钉住：判定里用哪个版本号（effectiveVersion 还是
// 原始的 `0.0.0-dev`）直接决定开发构建会不会一直提示「有新版本」。
func hasNewerRelease(latest string) bool {
	return update.CompareVersions(latest, effectiveVersion()) > 0
}

// GetVersion 返回应用版本。
func (a *App) GetVersion() string { return effectiveVersion() }

// GetBuildDate 返回应用构建日期（格式形如 2026.10.26）。
func (a *App) GetBuildDate() string {
	if buildDate != "" {
		return buildDate
	}
	if entries, err := changelog.Local(); err == nil {
		for _, e := range entries {
			if !e.Unreleased && e.Date != "" {
				return strings.ReplaceAll(e.Date, "-", ".")
			}
		}
	}
	return time.Now().Format("2006.01.02")
}

// GetPlatform 返回平台标识（Go 风格：windows / darwin / linux）。
//
// 前端用它决定是否显示窗口控制按钮（macOS 用原生红绿灯）。
func (a *App) GetPlatform() string { return runtime.GOOS }

// GetDataDir 返回数据目录（排障时贴给维护者用）。
func (a *App) GetDataDir() string { return a.dataDir }

// GetDefaultDownloadDir 返回默认下载目录。
func (a *App) GetDefaultDownloadDir() string { return a.downloadsDir }

// ===== 历史 =====

func (a *App) historyPreviews() history.PreviewCache {
	if a.dataDir == "" {
		return history.PreviewCache{}
	}
	return history.PreviewCache{Dir: filepath.Join(a.dataDir, "history-previews")}
}

func (a *App) serveHistoryPreview(w http.ResponseWriter, r *http.Request) {
	a.historyPreviews().ServeHTTP(w, r)
}

// HistoryGet 读取历史（含文件是否存在）。
//
// 文件损坏时通过 `history:error` 告知前端，不把不完整的数据当作正常历史。
func (a *App) HistoryGet() []history.Record {
	a.mu.Lock()
	defer a.mu.Unlock()
	previews := a.historyPreviews()
	// 先读**原始**记录再压缩：LoadProjected 会把 data URL 就地换成引用，
	// 之后再判断「有没有内嵌封面」就永远为假，压缩逻辑形同虚设。
	records, err := history.Load(a.historyPath)
	if err == nil {
		// 旧版本把 350 KB 的封面 data URL 直接写进了历史 JSON（实测 957 KB）。
		// 读的时候顺手压一次：换成缓存引用后只有几 KB，后续读写都便宜。
		records = a.compactHistory(records)
		// 传给界面的副本换成短引用（原始 data URL 已在上面被吸收）
		view := make([]history.Record, len(records))
		for i, r := range records {
			view[i] = previews.Project(r)
		}
		records = view
	}
	if err != nil {
		log.Printf("[downvid] 历史文件读取异常：%v", err)
		a.emit("history:error", map[string]any{
			"message": err.Error(),
			// 备份路径让用户还有机会手工捞回数据
			"backup": backupPathOf(err),
		})
	} else {
		previews.Prune(records)
	}
	return history.AttachFileState(records, nil)
}

// compactHistory 把历史里残留的内嵌封面落成缓存引用，并只在真的有变化时重写文件。
//
// 幂等：已经是引用或远程 URL 的记录原样返回，不会每次打开历史页都写盘。
func (a *App) compactHistory(records []history.Record) []history.Record {
	changed := false
	out := make([]history.Record, len(records))
	for i, r := range records {
		if strings.HasPrefix(r.Thumbnail, "data:") {
			r = a.historyPreviews().Absorb(r)
			changed = true
		}
		out[i] = r
	}
	if !changed {
		return records
	}
	if err := history.Save(a.historyPath, out); err != nil {
		log.Printf("[downvid] 历史封面压缩后写入失败：%v", err)
		return records
	}
	return out
}

// emitHistory 发给界面的快照只带封面引用，不影响刚落盘的原始记录。
func (a *App) emitHistory(records []history.Record) {
	previews := a.historyPreviews()
	view := history.AttachFileState(records, nil)
	for i, r := range view {
		view[i] = previews.Project(r)
	}
	previews.Prune(view)
	a.emit("history:updated", view)
}

// HistoryAdd 新增或更新一条历史。
//
// 同一个本地文件只保留一条（`history.Upsert` 保证），并沿用原有的 id 与 createdAt
// ——那是「第一次下载这个文件」的时间，每次重下都刷新会让历史失去意义。
func (a *App) HistoryAdd(record history.Record) bool {
	a.mu.Lock()
	defer a.mu.Unlock()

	if record.FilePath == "" {
		return false
	}

	// 写入前把内嵌封面落成缓存文件：否则 350 KB 的 data URL 会原样进 JSON，
	// 让历史文件涨到几百 KB，每次读写都要解析/重写一遍。
	record = a.historyPreviews().Absorb(record)

	records, _ := history.Load(a.historyPath)
	next := history.Upsert(records, record, newID(), nowISO(), "")
	if err := history.Save(a.historyPath, next); err != nil {
		log.Printf("[downvid] 历史写入失败：%v", err)
		a.emit("history:error", map[string]any{"message": err.Error()})
		return false
	}

	a.emitHistory(next)
	return true
}

// HistoryDelete 按 id 删除一条。
func (a *App) HistoryDelete(id string) bool {
	a.mu.Lock()
	defer a.mu.Unlock()

	records, _ := history.Load(a.historyPath)
	kept := make([]history.Record, 0, len(records))
	for _, r := range records {
		if r.ID != id {
			kept = append(kept, r)
		}
	}
	if err := history.Save(a.historyPath, kept); err != nil {
		log.Printf("[downvid] 历史写入失败：%v", err)
		return false
	}

	a.emitHistory(kept)
	return true
}

// HistoryClear 清空历史。
func (a *App) HistoryClear() bool {
	a.mu.Lock()
	defer a.mu.Unlock()

	if err := history.Save(a.historyPath, nil); err != nil {
		log.Printf("[downvid] 历史清空失败：%v", err)
		return false
	}
	a.emitHistory(nil)
	return true
}

// ===== 解析结果（本地文件，不联网）=====

// BuildFormatsFromJSON 把一份 yt-dlp 的 info JSON 转成界面可选的格式列表。
//
// 参数是 JSON 字符串而不是结构体：这样前端可以把**原样的** info JSON 传进来，
// 不必先在 TS 侧复刻它的形状（复刻就会漂移）。
//
// isYoutube / allowManifests 与 TS 的 `buildVideoFormats(info, isYoutube, allow)` 对应。
func (a *App) BuildFormatsFromJSON(infoJSON string, isYoutube bool, allowManifests bool) ([]parse.Format, error) {
	var info parse.FmtInfo
	if err := json.Unmarshal([]byte(infoJSON), &info); err != nil {
		return nil, err
	}
	return parse.BuildVideoFormatsWithManifests(info, isYoutube, allowManifests), nil
}

// ===== 错误分类与诊断 =====

// ClassifyError 判断一段错误输出属于哪一类。
//
// 前端据此决定显示什么提示、要不要给「提交 Issue」入口。
func (a *App) ClassifyError(raw string) string {
	return string(parse.ClassifyParseError(raw))
}

// Diagnostic 生成脱敏诊断（只含错误类别与版本号，不含 URL/Cookie）。
func (a *App) Diagnostic(raw string, ytdlpVersion string, runtimeVersion string) string {
	return parse.ParseDiagnostic(raw, parse.Versions{Ytdlp: ytdlpVersion, Runtime: runtimeVersion})
}

// ShouldOfferIssue 这条错误是否值得开 Issue。
func (a *App) ShouldOfferIssue(kind string) bool {
	return parse.ShouldOfferIssue(parse.ErrorKind(kind))
}

// ===== 更新检查（真实网络）=====

// updateSourceID 解析用户选的更新源；空值读设置，非法值回退 github。
func (a *App) updateSourceID(source string) update.SourceID {
	if source == "" {
		source = a.GetSettings().UpdateSource
	}
	return update.NormalizeSource(source)
}

// wmlOptions 是 wmlUpdate 的运行参数。代理与状态目录都由壳解析后传入。
func (a *App) wmlOptions(source update.SourceID) update.WMLOptions {
	return update.WMLOptions{
		Source:         string(source),
		CurrentVersion: effectiveVersion(),
		Proxy:          a.currentProxy(),
		StateDir:       filepath.Join(a.dataDir, "updater"),
	}
}

// CheckUpdate 只在拿到可信的检查结论时返回 release；错误不是「已是最新」。
func (a *App) CheckUpdate(source string) map[string]any {
	norm := a.updateSourceID(source)
	current := effectiveVersion()
	out := map[string]any{
		"version":      current,
		"architecture": string(update.CurrentArchitecture),
	}

	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()

	a.updateMu.Lock()
	a.updateGeneration++
	generation := a.updateGeneration
	if a.updateCancel != nil {
		a.updateCancel()
	}
	a.updateCancel = cancel
	a.updatePlan.Close()
	a.updatePlan = nil
	a.updateVersion = ""
	a.updateMu.Unlock()

	opts := a.wmlOptions(norm)
	opts.OnProgress = a.emitUpdateDownloadProgress
	rel, plan, err := update.CheckWML(ctx, opts)

	a.updateMu.Lock()
	defer a.updateMu.Unlock()
	if generation != a.updateGeneration {
		plan.Close()
		return out
	}
	a.updateCancel = nil
	if err == nil && plan != nil {
		a.updatePlan = plan
		a.updateVersion = rel.Version
		out["planId"] = strconv.FormatUint(generation, 10)
	}
	if err == nil {
		date := ""
		if !rel.PublishedAt.IsZero() {
			date = rel.PublishedAt.Format(time.RFC3339)
		}
		out["release"] = map[string]any{
			"version":      rel.Version,
			"releaseNotes": rel.Notes,
			"releaseDate":  date,
			"source":       rel.Source,
		}
		out["hasUpdate"] = rel.Available
		out["manualOnly"] = rel.Available && plan == nil
		out["attempts"] = []map[string]any{{"source": rel.Source, "ok": true}}
		out["summary"] = ""
		// 迁移判定：Wails 版会直接得到「当前已经是新架构」；过渡版（Electron）
		// 则根据选中的 Wails 产物判断这一版能不能迁移。
		migrationRelease := &update.Release{Version: rel.Version}
		if rel.AssetName != "" {
			migrationRelease.Assets = []string{rel.AssetName}
		}
		out["migration"] = update.EvaluateMigration(update.CurrentArchitecture, migrationRelease)
		return out
	}

	if code := update.WMLErrorCode(err); code != "" {
		out["release"] = nil
		out["hasUpdate"] = false
		out["attempts"] = []map[string]any{{
			"source":  string(norm),
			"ok":      false,
			"failure": code,
			"detail":  err.Error(),
		}}
		out["summary"] = err.Error()
		out["migration"] = update.MigrationHint{Reason: "检查更新失败，无法判断新架构版本"}
		return out
	}
	return out
}

// ===== 自更新：下载与安装 =====

// DownloadUpdate 用 wmlUpdate 下载并校验新版本安装包。
//
// **异步**：立即返回，进度走 `update:progress` 事件。安装包可能有几十 MB，
// 同步等待会让界面卡住且无法显示进度。
//
// 只做「下载 + 校验 + 记到 pending」，不安装 —— 用户可以继续手头的活，
// 下次启动时再装（或主动点「重启并安装」）。安装仍走 install_*.go：
// wmlUpdate 的 deferred helper 只对它自己的 CLI 生效，嵌入到 DownVid 时
// 复制出来的是 DownVid 本身，不会执行安装计划。
func (a *App) DownloadUpdate(version string, planID string) StartDownloadResult {
	a.updateMu.Lock()
	if a.updateDownloading {
		a.updateMu.Unlock()
		return StartDownloadResult{OK: false, Error: "已有更新正在下载"}
	}
	if a.updatePlan == nil || version != a.updateVersion || planID != strconv.FormatUint(a.updateGeneration, 10) {
		a.updateMu.Unlock()
		return StartDownloadResult{OK: false, Error: "此更新检查结果已失效，请重新检查"}
	}
	plan := a.updatePlan
	a.updatePlan = nil
	a.updateVersion = ""
	a.updateDownloading = true
	a.updateMu.Unlock()

	go func() {
		defer plan.Close()
		defer func() {
			a.updateMu.Lock()
			a.updateDownloading = false
			a.updateMu.Unlock()
		}()
		ctx, cancel := context.WithTimeout(context.Background(), 30*time.Minute)
		defer cancel()

		res, err := plan.Download(ctx)
		if err != nil {
			a.emit("update:progress", map[string]any{
				"status": "error", "message": err.Error(),
			})
			return
		}

		state := update.PendingUpdate{
			Version:      res.Version,
			Path:         res.Path,
			Kind:         res.Kind,
			DownloadedAt: nowISO(),
		}
		if err := update.SavePending(a.pendingUpdatePath(), state); err != nil {
			a.emit("update:progress", map[string]any{
				"status": "error", "message": "保存更新记录失败：" + err.Error(),
			})
			return
		}
		a.emit("update:progress", map[string]any{"status": "downloaded", "version": res.Version})
	}()

	return StartDownloadResult{OK: true}
}

func (a *App) emitUpdateDownloadProgress(p update.WMLProgress) {
	a.emit("update:progress", map[string]any{
		"status": "downloading", "percent": p.Percent, "received": p.Bytes, "total": p.Total,
	})
}

// InstallUpdate 应用已下载的更新并重启。
//
// 三个平台各一套（见 internal/update/install_*.go），共同点：
// 替换动作都在**本进程退出之后**发生，所以这里返回后必须立刻退出。
func (a *App) InstallUpdate() StartDownloadResult {
	pending := update.LoadPending(a.pendingUpdatePath())
	if pending == nil {
		return StartDownloadResult{OK: false, Error: "没有待安装的更新，请先下载"}
	}

	exe, err := os.Executable()
	if err != nil {
		return StartDownloadResult{OK: false, Error: "拿不到可执行文件路径"}
	}
	ok, reason := update.CanSelfInstall(exe, func(dir string) bool {
		// 在**目标目录**里实际写一个临时文件再删掉：能写才说明这个位置
		// 可以由我们替换。用 CreateTemp + Remove 而不是固定文件名，
		// 避免残留（macOS 上曾经把 `.downvid-write-test` 留在 .app 里）。
		f, err := os.CreateTemp(dir, ".downvid-write-*")
		if err != nil {
			return false
		}
		name := f.Name()
		_ = f.Close()
		_ = os.Remove(name)
		return true
	})
	if !ok {
		return StartDownloadResult{OK: false, Error: reason}
	}

	logPath := filepath.Join(a.dataDir, "update-install.log")
	bundle := update.InstallTarget(exe)

	var installErr error
	switch runtime.GOOS {
	case "darwin":
		installErr = update.InstallMac(pending.Path, bundle, logPath)
	case "windows":
		installErr = update.InstallWindows(pending.Path, logPath)
	default:
		installErr = update.InstallLinux(pending.Path)
	}
	if installErr != nil {
		return StartDownloadResult{OK: false, Error: installErr.Error()}
	}

	update.ClearPending(a.pendingUpdatePath())

	// 安装脚本在等这个进程退出。延迟一点再退，让返回值先送达前端。
	go func() {
		time.Sleep(300 * time.Millisecond)
		wruntime.Quit(a.ctx)
	}()
	return StartDownloadResult{OK: true}
}

// PendingUpdateInfo 报告是否有已下载待安装的更新（启动时用来提示）。
func (a *App) PendingUpdateInfo() map[string]any {
	p := update.LoadPending(a.pendingUpdatePath())
	if p == nil {
		return map[string]any{"pending": false}
	}
	return map[string]any{
		"pending": true,
		"version": p.Version,
		"kind":    string(p.Kind),
	}
}

// pendingUpdatePath 是「待安装更新」记录的位置。
func (a *App) pendingUpdatePath() string {
	return filepath.Join(a.dataDir, "pending-update.json")
}

// ===== 前端用得到的辅助 =====

// OpenExternal 用系统浏览器打开链接。
//
// 走 shell 包而不是 Wails 的 BrowserOpenURL：前者会校验协议，
// 只允许 http/https——历史记录里的 URL 是可被手工编辑的 JSON，
// 能打开任意 scheme 就等于给了一个「执行系统命令」的入口。
func (a *App) OpenExternal(url string) OpenPathResult {
	if err := shell.OpenExternal(url); err != nil {
		return OpenPathResult{Error: err.Error()}
	}
	return OpenPathResult{OK: true}
}

// emit 发事件给前端。
//
// 事件名与容器端的 WebSocket 事件保持一致，这样前端只写一套订阅逻辑。
func (a *App) emit(event string, data any) {
	if a.emitHook != nil {
		a.emitHook(event, data)
		return
	}
	if a.ctx == nil {
		return
	}
	wruntime.EventsEmit(a.ctx, event, data)
}

// backupPathOf 从 CorruptError 里取备份路径。
func backupPathOf(err error) string {
	var ce *history.CorruptError
	if errorsAs(err, &ce) {
		return ce.Backup
	}
	return ""
}

func newID() string { return hexOf(16) }

func nowISO() string { return time.Now().UTC().Format(time.RFC3339Nano) }

// ===== 小工具 =====

func hexOf(n int) string {
	b := make([]byte, n)
	if _, err := randRead(b); err != nil {
		return strconv.FormatInt(time.Now().UnixNano(), 36)
	}
	return hex.EncodeToString(b)
}

func randRead(b []byte) (int, error) { return rand.Read(b) }

func errorsAs(err error, target **history.CorruptError) bool { return errors.As(err, target) }
