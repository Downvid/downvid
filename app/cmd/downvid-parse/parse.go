package main

// 解析链路：桌面端 App.Parse(url, proxy) **去掉插件优先那一段**。
//
// 与 app/bindings_download.go 的差异只有一处：插件由 Rust 外壳先问（插件命中不写
// parse_cache 的那条规则也在外壳里），这里从直链判断开始。其余顺序逐条对齐：
//
//  1. ParseDouyinMediaURL 直链判断（不联网、不读 Cookie）
//  2. yt-dlp 定位（--ytdlp → settings.depPaths → 托管目录 → PATH）；抖音/快手没有
//     它也能解析，其它站点缺它直接给 [[deps-missing:yt-dlp]]
//  3. 生效代理（显式 --proxy 覆盖 settings，并尊重 bypassProxy）
//  4. Cookie 尝试列表（手动 cookies.txt / 新鲜快照 / 各浏览器 / 旧快照 / 无 Cookie）
//  5. 每次尝试调 parse.Parser.Parse（内建抖音/快手解析含 CDP 兜底 → 磁盘缓存 → yt-dlp）
//  6. 成功走 cookie.Manager.Finish（先提升快照再清理临时文件）；Cookie 类错误记冷却后
//     换下一个来源，非 Cookie 错误不重试（与桌面端同一判断：cookie.IsCookieError）

import (
	"context"
	"errors"
	"fmt"
	"os"
	"strings"
	"sync"
	"time"

	"github.com/Downvid/downvid/app/internal/appdir"
	"github.com/Downvid/downvid/app/internal/cookie"
	"github.com/Downvid/downvid/app/internal/jsruntime"
	"github.com/Downvid/downvid/app/internal/parse"
	"github.com/Downvid/downvid/app/internal/settings"
)

// errNoResult 只在 attempts 为空时兜底：正常情况下 GetAttempts 至少给一条
// 「无 Cookie」尝试，走到这里说明逻辑被改坏了，也要给调用方一个可读的失败。
var errNoResult = errors.New("解析没有返回结果")

func (c cliOptions) logf(format string, args ...any) {
	if c.log == nil {
		return
	}
	c.log(format, args...)
}

// loadSettings 读 <data-dir>/settings.json。
//
// 读不出来时返回默认值并记日志：桌面端 App.Parse 在设置读失败时也是拿零值继续
// （`st, _ := a.settingsStore().Load()`），中断解析只会让「本来能解析的」变成失败。
func (c cliOptions) loadSettings() settings.Settings {
	store := settings.NewStore(appdir.SettingsPath(c.dataDir))
	st, err := store.Load()
	if err != nil {
		c.logf("读取设置失败，按默认值继续：%v", err)
	}
	return st
}

// effectiveProxy 与桌面端同一规则：settings.bypassProxy 为真时不用代理，
// 显式传入的 --proxy 优先。
func effectiveProxy(st settings.Settings, explicit string) string {
	proxy := strings.TrimSpace(st.Proxy)
	if st.BypassProxy {
		proxy = ""
	}
	if p := strings.TrimSpace(explicit); p != "" {
		proxy = p
	}
	return proxy
}

// 与桌面端 App.parseJSRuntime 一致：只在**真正要用**（YouTube）时探测，
// 探测一次后缓存（同一进程内多次尝试不必重复跑 `node --version`）。
func jsRuntimeGetter() func() *parse.JSRuntime {
	var once sync.Once
	var info jsruntime.Info
	return func() *parse.JSRuntime {
		once.Do(func() {
			info = jsruntime.Check(context.Background())
		})
		if !info.Available {
			return nil
		}
		return &parse.JSRuntime{Path: info.Path, Kind: info.Kind, Version: info.Version}
	}
}

// markParseMissingDeps 给「缺 JS 运行时」的解析错误补上依赖标记。
//
// 与 app/bindings_download.go 的同名函数逐字一致（那份在 main 包里，不能 import）：
// 只在运行时确实缺失时补 `[[deps-missing:deno]]`，其它 YouTube 失败不该把用户
// 引去重下一份 37MB 的 Deno。
func markParseMissingDeps(err error) error {
	if err == nil {
		return nil
	}
	if parse.ClassifyParseError(err.Error()) != parse.KindRuntimeUnavailable {
		return err
	}
	return fmt.Errorf("[[deps-missing:%s]]%w", jsruntime.KindDeno, err)
}

// parse 解析一个链接。返回值直接写成一行 JSON。
func (c cliOptions) parse(rawURL string) parseResult {
	// 文件直链不需要站点解析，也不该把附带的临时签名交给插件（桌面端同一位置）。
	if info := parse.ParseDouyinMediaURL(rawURL); info != nil {
		return parseResult{OK: true, Info: info}
	}

	st := c.loadSettings()

	// yt-dlp：外壳若已经定位好会通过 --ytdlp 传进来；没传就按 appdir 的规则自己找
	// （settings.depPaths → ~/.downvid/runtime/bin → PATH）。
	ytdlp := strings.TrimSpace(c.ytdlp)
	if ytdlp == "" {
		if found, ok := appdir.FindTool("yt-dlp", st.DepPaths); ok {
			ytdlp = found
		}
	}
	// 抖音和快手拥有专属原生 API 解析，不需要 yt-dlp（桌面端同一判断）。
	if ytdlp == "" && !parse.IsDouyin(rawURL) && !parse.IsKuaishou(rawURL) {
		// 标记必须带：前端据此弹「一键下载运行依赖」，而不是只显示一句解析失败。
		// 桌面端的 [[deps-stale:yt-dlp]] 变体依赖边车探测出的「找到了但版本过旧」，
		// 本命令不跑依赖探测，只给「没找到」这一种（与 parse.Parse 自己的文案一致）。
		return parseResult{OK: false, Error: "[[deps-missing:yt-dlp]]未找到可用的 yt-dlp，请在「设置 → 运行依赖」中下载后重试"}
	}

	proxy := effectiveProxy(st, c.proxy)

	manualFile := ""
	if st.CookieMode == "manual" {
		manualFile = st.CookiesFile
	}
	cookieMgr := cookie.NewManager(c.dataDir)
	// 抖音 / 快手的直连解析器拿不到 `--cookies-from-browser` 这种只对 yt-dlp 生效的
	// 参数：自动模式下把已有快照一并交给直连解析，否则直连那条永远是匿名请求。
	directAPICookies := manualFile
	if directAPICookies == "" {
		if snap := cookieMgr.SnapshotPath(); fileExists(snap) {
			directAPICookies = snap
		}
	}

	// preferSnapshot=true：30 分钟内的浏览器 Cookie 快照先用，省掉每次解浏览器加密
	// Cookie 库的几秒（macOS 上还要过 Keychain）。快照失效时按序回落到浏览器导出。
	attempts := cookieMgr.GetAttempts(manualFile, true)

	parser := parse.NewParser()
	// 注意：**不要**在退出前调 parser.CleanupTempFiles()。
	// 桌面端只在应用退出时清理；这里是解析子进程，info.CacheFile 要留给下载
	// （--load-info-json），删掉它等于把下载的二次提取优化废掉。
	jsRuntime := jsRuntimeGetter()

	var lastErr error
	var failedBrowsers []string

	for _, att := range attempts {
		var rawStderr string
		started := time.Now()
		info, err := parser.Parse(parse.ParseOptions{
			YtdlpPath:     ytdlp,
			URL:           rawURL,
			Proxy:         proxy,
			CookieArgs:    att.Args,
			CookiesFile:   directAPICookies,
			CacheDir:      appdir.ParseCacheDir(c.dataDir),
			Timeout:       defaultParseTimeout * time.Second,
			DouyinBrowser: true,
			RawStderr:     &rawStderr,
			JSRuntime:     jsRuntime,
		})
		if err == nil {
			// 同下载路径：Finish 先提升快照、再清理临时文件。
			cookieMgr.Finish(att, true)
			c.logf("解析耗时 %.2fs（cookie=%s）", time.Since(started).Seconds(), att.Label)
			return parseResult{OK: true, Info: info}
		}
		att.Cleanup()
		c.logf("解析尝试 cookie=%s 失败（%.2fs）：%v", att.Label, time.Since(started).Seconds(), err)
		lastErr = err
		checkStr := rawStderr
		if checkStr == "" {
			checkStr = err.Error()
		}
		if cookie.IsCookieError(checkStr) {
			cookieMgr.OnAttemptFailure(att, checkStr)
			if att.IsBrowser {
				failedBrowsers = append(failedBrowsers, att.Browser)
			}
			continue
		}
		// 非 Cookie 错误（如网络中断、无效链接、平台要求签名）不重试其他来源。
		return parseResult{OK: false, Error: markParseMissingDeps(err).Error()}
	}

	if lastErr == nil {
		lastErr = errNoResult
	}
	if len(failedBrowsers) > 0 {
		// 和桌面端一样把「哪个浏览器的 Cookie 没读到 + 怎么办」拼在错误后面。
		lastErr = fmt.Errorf("%s%s", lastErr.Error(), cookie.CookieFailureHint(failedBrowsers))
	}
	return parseResult{OK: false, Error: markParseMissingDeps(lastErr).Error()}
}

func fileExists(p string) bool {
	st, err := os.Stat(p)
	return err == nil && !st.IsDir()
}
