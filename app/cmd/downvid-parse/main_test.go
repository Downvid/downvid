package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/Downvid/downvid/app/internal/parse"
	"github.com/Downvid/downvid/app/internal/settings"
)

// 直链（抖音 CDN 媒体地址）只做本地判断：不联网、不读 Cookie、不碰 yt-dlp。
// 桌面端 App.Parse 的第一条也是它。
const directMediaURL = "https://v26-web.douyinvod.com/abc123/video/tos/useast2a/xyz/?a=1"

// isolate 把 ~ 指到临时目录并清空 PATH：让 yt-dlp / 浏览器探测的结果只取决于本测试。
func isolate(t *testing.T) string {
	t.Helper()
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("USERPROFILE", home)
	t.Setenv("DOWNVID_HOME", "")
	t.Setenv("PATH", "")
	return home
}

func runCLI(t *testing.T, args ...string) (code int, stdout, stderr string) {
	t.Helper()
	var out, errBuf bytes.Buffer
	code = run(args, &out, &errBuf)
	return code, out.String(), errBuf.String()
}

// stdout 必须**恰好一行**合法 JSON：外壳按最后一行/整段解析，多一行日志就全乱。
func decodeOneLine(t *testing.T, stdout string) map[string]json.RawMessage {
	t.Helper()
	trimmed := strings.TrimSpace(stdout)
	if trimmed == "" {
		t.Fatalf("stdout 是空的")
	}
	lines := strings.Split(trimmed, "\n")
	if len(lines) != 1 {
		t.Fatalf("stdout 应恰好一行，got %d 行：%q", len(lines), stdout)
	}
	var raw map[string]json.RawMessage
	if err := json.Unmarshal([]byte(lines[0]), &raw); err != nil {
		t.Fatalf("stdout 不是合法 JSON：%v\n%s", err, stdout)
	}
	return raw
}

func TestParseArgsAcceptsFlagsAroundPositional(t *testing.T) {
	opts, positionals, err := parseArgs([]string{
		"--data-dir", "/tmp/x",
		"--url", "https://example.com/v/1",
		"--proxy", "http://127.0.0.1:7890",
		"--ytdlp", "/opt/yt-dlp",
	})
	if err != nil {
		t.Fatalf("解析失败：%v", err)
	}
	if len(positionals) != 0 {
		t.Errorf("不应有位置参数：%v", positionals)
	}
	if opts.dataDir != "/tmp/x" || opts.url != "https://example.com/v/1" ||
		opts.proxy != "http://127.0.0.1:7890" || opts.ytdlp != "/opt/yt-dlp" {
		t.Errorf("参数取值错了：%+v", opts)
	}

	// --name=value 形式，且 --proxy 空串合法（外壳在 bypassProxy 时会这么传）
	opts, _, err = parseArgs([]string{"--data-dir=/tmp/y", "--url=https://e.com/v", "--proxy="})
	if err != nil {
		t.Fatalf("解析失败：%v", err)
	}
	if opts.dataDir != "/tmp/y" || opts.url != "https://e.com/v" || opts.proxy != "" || opts.ytdlp != "" {
		t.Errorf("= 形式或默认值错了：%+v", opts)
	}

	if _, _, err := parseArgs([]string{"--bogus", "1"}); err == nil {
		t.Error("未知参数应报错")
	}
	if _, _, err := parseArgs([]string{"--data-dir"}); err == nil {
		t.Error("缺值应报错")
	}
}

// 参数误用退出 2，且不往 stdout 写任何东西（外壳会把 stdout 当 JSON 读）。
func TestRunUsageErrorsExitTwoAndWriteNoStdout(t *testing.T) {
	dir := t.TempDir()
	cases := []struct {
		name string
		args []string
	}{
		{"无参数", nil},
		{"未知子命令", []string{"nope", "--data-dir", dir}},
		{"缺 data-dir", []string{"cookie-status"}},
		{"data-dir 为空", []string{"parse", "--data-dir", "  ", "--url", "https://e.com/v/1"}},
		{"parse 缺 url", []string{"parse", "--data-dir", dir}},
		{"parse url 为空", []string{"parse", "--data-dir", dir, "--url", "  "}},
		{"多余位置参数", []string{"cookie-status", "--data-dir", dir, "extra"}},
		{"未知参数", []string{"cookie-status", "--data-dir", dir, "--what", "1"}},
	}
	for _, tc := range cases {
		code, stdout, stderr := runCLI(t, tc.args...)
		if code != 2 {
			t.Errorf("%s：退出码应为 2，got %d（stderr=%s）", tc.name, code, stderr)
		}
		if stdout != "" {
			t.Errorf("%s：参数误用时 stdout 应为空，got %q", tc.name, stdout)
		}
		if stderr == "" {
			t.Errorf("%s：应在 stderr 说明原因", tc.name)
		}
	}
}

// 成功形状：{"ok":true,"info":{...}}，字段名必须是前端读的驼峰（webpageUrl / directUrl …）。
func TestParseDirectMediaURLReturnsInfoJSON(t *testing.T) {
	isolate(t)
	dir := t.TempDir()

	code, stdout, stderr := runCLI(t, "parse", "--data-dir", dir, "--url", " "+directMediaURL+" ")
	if code != 0 {
		t.Fatalf("解析失败也应退出 0，got %d，stderr=%s", code, stderr)
	}
	raw := decodeOneLine(t, stdout)
	if string(raw["ok"]) != "true" {
		t.Fatalf("ok 应为 true，got %s（stderr=%s）", raw["ok"], stderr)
	}
	if _, has := raw["error"]; has {
		t.Errorf("成功时不该有 error 字段：%s", stdout)
	}

	var payload struct {
		OK   bool `json:"ok"`
		Info struct {
			ID          string `json:"id"`
			Title       string `json:"title"`
			WebpageURL  string `json:"webpageUrl"`
			DirectURL   string `json:"directUrl"`
			IsYoutube   bool   `json:"isYoutube"`
			ParseNotice string `json:"parseNotice"`
			Formats     []struct {
				FormatID string `json:"formatId"`
				Quality  string `json:"quality"`
				Ext      string `json:"ext"`
				HasAudio bool   `json:"hasAudio"`
			} `json:"formats"`
		} `json:"info"`
	}
	if err := json.Unmarshal([]byte(strings.TrimSpace(stdout)), &payload); err != nil {
		t.Fatalf("解析 info 形状失败：%v", err)
	}
	info := payload.Info
	if info.ID == "" || !strings.Contains(info.Title, "抖音视频") {
		t.Errorf("直链结果的基本字段不对：%+v", info)
	}
	if info.WebpageURL != directMediaURL || info.DirectURL != directMediaURL {
		t.Errorf("直链应原样带回（webpageUrl/directUrl）：%+v", info)
	}
	if info.IsYoutube {
		t.Error("直链不该标成 YouTube")
	}
	if len(info.Formats) != 1 || info.Formats[0].FormatID != "direct" || info.Formats[0].Ext != "mp4" || !info.Formats[0].HasAudio {
		t.Errorf("直链的格式列表不对：%+v", info.Formats)
	}
	// 前端 `info.directUrl` 决定走直连下载：键名错了会退回 yt-dlp 下载直链（必然失败）
	if _, has := raw["info"]; !has {
		t.Fatal("缺少 info 字段")
	}
	var keys map[string]json.RawMessage
	if err := json.Unmarshal(raw["info"], &keys); err != nil {
		t.Fatal(err)
	}
	for _, key := range []string{"id", "title", "webpageUrl", "directUrl", "formats", "isYoutube", "parseNotice"} {
		if _, has := keys[key]; !has {
			t.Errorf("info 缺少前端依赖的键 %q：%v", key, keys)
		}
	}
}

// 非抖音/快手链接没有 yt-dlp 时必须是带 [[deps-missing:yt-dlp]] 的失败，且退出码 0。
func TestParseMissingYtdlpIsMarkedAndExitsZero(t *testing.T) {
	isolate(t)
	dir := t.TempDir()

	code, stdout, stderr := runCLI(t, "parse", "--data-dir", dir, "--url", "https://example.com/watch?v=1")
	if code != 0 {
		t.Fatalf("解析失败也应退出 0，got %d，stderr=%s", code, stderr)
	}
	raw := decodeOneLine(t, stdout)
	if string(raw["ok"]) != "false" {
		t.Fatalf("ok 应为 false，got %s", raw["ok"])
	}
	if _, has := raw["info"]; has {
		t.Errorf("失败时不该带 info：%s", stdout)
	}
	var msg string
	if err := json.Unmarshal(raw["error"], &msg); err != nil {
		t.Fatalf("error 不是字符串：%v", err)
	}
	if !strings.HasPrefix(msg, "[[deps-missing:yt-dlp]]") {
		t.Errorf("缺 yt-dlp 必须带依赖标记：%q", msg)
	}
}

// yt-dlp 起不来时，失败文案必须带 [[parse-error:kind]] 标记（与 Go 规则一致），
// 并且退出码仍是 0。
func TestParseFailureKeepsParseErrorMarker(t *testing.T) {
	isolate(t)
	dir := t.TempDir()
	// 不存在的 yt-dlp：exec 立刻失败，不发任何网络请求。
	fake := filepath.Join(t.TempDir(), "no-such-yt-dlp")

	code, stdout, stderr := runCLI(t, "parse", "--data-dir", dir, "--url", "https://example.com/watch?v=1", "--ytdlp", fake)
	if code != 0 {
		t.Fatalf("解析失败也应退出 0，got %d，stderr=%s", code, stderr)
	}
	raw := decodeOneLine(t, stdout)
	if string(raw["ok"]) != "false" {
		t.Fatalf("ok 应为 false，got %s", raw["ok"])
	}
	var msg string
	if err := json.Unmarshal(raw["error"], &msg); err != nil {
		t.Fatalf("error 不是字符串：%v", err)
	}
	if !strings.HasPrefix(msg, "[[parse-error:") {
		t.Errorf("失败文案必须以 [[parse-error:kind]] 开头：%q", msg)
	}
	if got := parse.ClassifyParseError(msg); got != parse.KindUnknown {
		t.Errorf("标记里的类别应是 unknown，got %q（%q）", got, msg)
	}
}

// cookie-status 的输出必须与前端 CookieStatus 同形。
func TestCookieStatusShape(t *testing.T) {
	isolate(t)
	dir := t.TempDir()

	code, stdout, stderr := runCLI(t, "cookie-status", "--data-dir", dir)
	if code != 0 {
		t.Fatalf("cookie-status 应退出 0，got %d，stderr=%s", code, stderr)
	}
	raw := decodeOneLine(t, stdout)

	wantKeys := map[string]bool{
		"manual": true, "hasSnapshot": true, "snapshotAgeMs": true,
		"lastGoodBrowser": true, "availableBrowsers": true, "cookieReady": true,
	}
	if len(raw) != len(wantKeys) {
		t.Errorf("字段集合应与前端同形，got %v", keysOf(raw))
	}
	for key := range wantKeys {
		if _, has := raw[key]; !has {
			t.Errorf("缺少字段 %q：%v", key, keysOf(raw))
		}
	}

	var status struct {
		Manual            bool     `json:"manual"`
		HasSnapshot       bool     `json:"hasSnapshot"`
		SnapshotAgeMs     int64    `json:"snapshotAgeMs"`
		LastGoodBrowser   string   `json:"lastGoodBrowser"`
		AvailableBrowsers []string `json:"availableBrowsers"`
		CookieReady       bool     `json:"cookieReady"`
	}
	if err := json.Unmarshal([]byte(strings.TrimSpace(stdout)), &status); err != nil {
		t.Fatalf("解析状态失败：%v", err)
	}
	if status.Manual || status.HasSnapshot {
		t.Errorf("默认设置（auto、没快照）下 manual/hasSnapshot 应为 false：%+v", status)
	}
	if status.SnapshotAgeMs != -1 {
		t.Errorf("无快照时 snapshotAgeMs 应为 -1，got %d", status.SnapshotAgeMs)
	}
	if status.LastGoodBrowser != "" {
		t.Errorf("新进程里 lastGoodBrowser 应为空：%q", status.LastGoodBrowser)
	}
	if status.AvailableBrowsers == nil {
		t.Error("availableBrowsers 必须是数组（不是 null）")
	}
	if string(raw["availableBrowsers"]) == "null" {
		t.Error("availableBrowsers 不能序列化成 null")
	}
	if status.CookieReady != (len(status.AvailableBrowsers) > 0) {
		t.Errorf("cookieReady 应与「有可读浏览器」一致：%+v", status)
	}
}

// 手动模式：cookiesFile 存在且非空才算 manual；自动模式即使写了 cookiesFile 也不算。
func TestCookieStatusManualMode(t *testing.T) {
	isolate(t)
	dir := t.TempDir()
	cookies := filepath.Join(t.TempDir(), "cookies.txt")
	if err := os.WriteFile(cookies, []byte("# Netscape HTTP Cookie File\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	writeSettings(t, dir, map[string]any{"cookieMode": "manual", "cookiesFile": cookies})

	code, stdout, stderr := runCLI(t, "cookie-status", "--data-dir", dir)
	if code != 0 {
		t.Fatalf("cookie-status 应退出 0，got %d，stderr=%s", code, stderr)
	}
	status := decodeStatus(t, stdout)
	if !status.Manual || !status.CookieReady {
		t.Errorf("手动模式且文件非空：manual/cookieReady 应为 true，%+v", status)
	}

	// 文件是空的 → 不算可用
	if err := os.WriteFile(cookies, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	_, stdout, _ = runCLI(t, "cookie-status", "--data-dir", dir)
	if status := decodeStatus(t, stdout); status.Manual {
		t.Errorf("空 cookies.txt 不应算 manual：%+v", status)
	}

	// 自动模式下 settings.cookiesFile 不该被当成手动文件
	writeSettings(t, dir, map[string]any{"cookieMode": "auto", "cookiesFile": cookies})
	if err := os.WriteFile(cookies, []byte("x\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	_, stdout, _ = runCLI(t, "cookie-status", "--data-dir", dir)
	if status := decodeStatus(t, stdout); status.Manual {
		t.Errorf("auto 模式不该报 manual：%+v", status)
	}
}

// 自动模式：快照存在 → hasSnapshot=true 且给出毫秒年龄。
func TestCookieStatusSnapshot(t *testing.T) {
	isolate(t)
	dir := t.TempDir()
	snapDir := filepath.Join(dir, "ytdlp-cookies")
	if err := os.MkdirAll(snapDir, 0o700); err != nil {
		t.Fatal(err)
	}
	snap := filepath.Join(snapDir, "browser-cookies.txt")
	if err := os.WriteFile(snap, []byte("# Netscape HTTP Cookie File\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	old := time.Now().Add(-10 * time.Minute)
	if err := os.Chtimes(snap, old, old); err != nil {
		t.Fatal(err)
	}

	code, stdout, stderr := runCLI(t, "cookie-status", "--data-dir", dir)
	if code != 0 {
		t.Fatalf("cookie-status 应退出 0，got %d，stderr=%s", code, stderr)
	}
	status := decodeStatus(t, stdout)
	if !status.HasSnapshot || !status.CookieReady {
		t.Errorf("有快照时 hasSnapshot/cookieReady 应为 true：%+v", status)
	}
	if status.SnapshotAgeMs < int64(9*time.Minute/time.Millisecond) {
		t.Errorf("快照年龄应约 10 分钟（毫秒），got %d", status.SnapshotAgeMs)
	}
}

// 生效代理：显式 --proxy 优先，bypassProxy 关掉设置里的代理。
func TestEffectiveProxy(t *testing.T) {
	st := settings.Defaults()
	if got := effectiveProxy(st, ""); got != "" {
		t.Errorf("默认无代理，got %q", got)
	}
	st.Proxy = " http://127.0.0.1:7890 "
	if got := effectiveProxy(st, ""); got != "http://127.0.0.1:7890" {
		t.Errorf("应取设置里的代理，got %q", got)
	}
	if got := effectiveProxy(st, " socks5://127.0.0.1:1080 "); got != "socks5://127.0.0.1:1080" {
		t.Errorf("显式代理应覆盖设置，got %q", got)
	}
	st.BypassProxy = true
	if got := effectiveProxy(st, ""); got != "" {
		t.Errorf("bypassProxy 为真时不该有代理，got %q", got)
	}
}

// 缺 JS 运行时：同时带依赖标记与解析类别标记（前端两个都要用）。
func TestMarkParseMissingDeps(t *testing.T) {
	if markParseMissingDeps(nil) != nil {
		t.Error("nil 应原样返回")
	}
	runtimeErr := errors.New("[[parse-error:runtime-unavailable]]" + parse.ParseMessages[parse.KindRuntimeUnavailable])
	got := markParseMissingDeps(runtimeErr).Error()
	if !strings.HasPrefix(got, "[[deps-missing:deno]][[parse-error:runtime-unavailable]]") {
		t.Errorf("应补 [[deps-missing:deno]] 且保留原标记：%q", got)
	}
	other := errors.New("[[parse-error:network]]网络请求失败或超时")
	if got := markParseMissingDeps(other).Error(); strings.Contains(got, "deps-missing") {
		t.Errorf("非运行时错误不该补依赖标记：%q", got)
	}
}

// --- 测试辅助 ---

func keysOf(m map[string]json.RawMessage) []string {
	out := make([]string, 0, len(m))
	for k := range m {
		out = append(out, k)
	}
	return out
}

func writeSettings(t *testing.T, dataDir string, values map[string]any) {
	t.Helper()
	base := map[string]any{}
	raw, _ := json.Marshal(settings.Defaults())
	if err := json.Unmarshal(raw, &base); err != nil {
		t.Fatal(err)
	}
	for k, v := range values {
		base[k] = v
	}
	data, err := json.Marshal(base)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dataDir, "settings.json"), data, 0o644); err != nil {
		t.Fatal(err)
	}
}

type cookieStatusView struct {
	Manual            bool     `json:"manual"`
	HasSnapshot       bool     `json:"hasSnapshot"`
	SnapshotAgeMs     int64    `json:"snapshotAgeMs"`
	LastGoodBrowser   string   `json:"lastGoodBrowser"`
	AvailableBrowsers []string `json:"availableBrowsers"`
	CookieReady       bool     `json:"cookieReady"`
}

func decodeStatus(t *testing.T, stdout string) cookieStatusView {
	t.Helper()
	decodeOneLine(t, stdout)
	var status cookieStatusView
	if err := json.Unmarshal([]byte(strings.TrimSpace(stdout)), &status); err != nil {
		t.Fatalf("解析状态失败：%v\n%s", err, stdout)
	}
	return status
}
