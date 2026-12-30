package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/Downvid/downvid/app/internal/pluginhost"
	plugin "github.com/yxxbc/mygo-plugin"
)

// 插件结果转 VideoInfo 时**每个字段都要落到**（与桌面端 plugins_test.go 同款检查）。
//
// 变异点：漏一个字段不报错、不崩，只是界面上某处永远空白。
func TestPluginResultToInfoKeepsEveryField(t *testing.T) {
	res := &pluginhost.Result{
		ID:          "BV1xx",
		Title:       "标题",
		Description: "描述",
		Thumbnail:   "https://i0.hdslb.com/cover.jpg",
		Duration:    123.5,
		Uploader:    "UP主",
		WebpageURL:  "https://www.bilibili.com/video/BV1xx",
		DirectURL:   "https://cdn.example.com/v.mp4",
		Notice:      "已选取无水印版本",
	}
	info := pluginResultToInfo(res, "https://fallback.example.com/v")

	if info.ID != res.ID || info.Title != res.Title || info.Description != res.Description {
		t.Errorf("基本信息丢失：%+v", info)
	}
	if info.Thumbnail != res.Thumbnail || info.Duration != res.Duration || info.Uploader != res.Uploader {
		t.Errorf("元数据丢失：%+v", info)
	}
	if info.WebpageURL != res.WebpageURL {
		t.Errorf("WebpageURL 丢了：%q", info.WebpageURL)
	}
	if info.DirectURL != res.DirectURL {
		t.Errorf("DirectURL 丢了：%q", info.DirectURL)
	}
	if info.ParseNotice != res.Notice {
		t.Errorf("Notice 丢了：%q", info.ParseNotice)
	}
}

func TestPluginResultFallsBackToURLAndTitle(t *testing.T) {
	info := pluginResultToInfo(&pluginhost.Result{}, "https://example.com/v/1")
	if info.WebpageURL != "https://example.com/v/1" {
		t.Errorf("应回落到入参 url，got %q", info.WebpageURL)
	}
	if info.Title != "未知标题" {
		t.Errorf("标题应回落，got %q", info.Title)
	}
	if info.Formats == nil {
		t.Error("Formats 不应为 nil（JSON 会变成 null）")
	}
}

// 库的英文错误必须翻成人话（与桌面端 humanInstallError 同款断言）。
func TestHumanInstallErrorTranslates(t *testing.T) {
	c := cliOptions{appVersion: "1.2.3"}

	got := c.humanInstallError(&plugin.NeedsNewerApp{Plugin: "示例解析器", Version: "99.0.0"})
	if strings.Contains(got, "needs this app") {
		t.Fatalf("不该把库的英文原文丢给用户：%q", got)
	}
	if !strings.Contains(got, "示例解析器") || !strings.Contains(got, "99.0.0") || !strings.Contains(got, "1.2.3") {
		t.Errorf("应说清插件名、要求版本与当前版本：%q", got)
	}
	if !strings.Contains(got, "升级") {
		t.Errorf("应告诉用户下一步是升级应用：%q", got)
	}

	got = c.humanInstallError(plugin.ErrInstalled)
	if strings.Contains(got, "already installed") || !strings.Contains(got, "更新") {
		t.Errorf("已安装应引导到更新/卸载：%q", got)
	}

	got = c.humanInstallError(errors.New("connection reset"))
	if !strings.Contains(got, "connection reset") || !strings.Contains(got, "安装失败") {
		t.Errorf("未知错误应保留原因并加中文前缀：%q", got)
	}
}

func TestParseArgsAcceptsFlagsAroundPositional(t *testing.T) {
	opts, positional, err := parseArgs([]string{"demo", "--data-dir", "/tmp/x", "--proxy", "http://127.0.0.1:7890", "--app-version", "1.9.0"})
	if err != nil {
		t.Fatalf("解析失败：%v", err)
	}
	if len(positional) != 1 || positional[0] != "demo" {
		t.Errorf("位置参数错了：%v", positional)
	}
	if opts.dataDir != "/tmp/x" || opts.proxy != "http://127.0.0.1:7890" || opts.appVersion != "1.9.0" {
		t.Errorf("参数取值错了：%+v", opts)
	}

	// --name=value 形式，且 --proxy 空串是合法的（表示直连）
	opts, positional, err = parseArgs([]string{"--data-dir=/tmp/y", "--proxy=", "x"})
	if err != nil {
		t.Fatalf("解析失败：%v", err)
	}
	if opts.dataDir != "/tmp/y" || opts.proxy != "" || opts.appVersion != devVersion {
		t.Errorf("= 形式或默认值错了：%+v", opts)
	}
	if len(positional) != 1 || positional[0] != "x" {
		t.Errorf("位置参数错了：%v", positional)
	}

	if _, _, err := parseArgs([]string{"--bogus", "1"}); err == nil {
		t.Error("未知参数应报错")
	}
	if _, _, err := parseArgs([]string{"--data-dir"}); err == nil {
		t.Error("缺值应报错")
	}
}

// 断网/代理不可用时，list 仍要返回带 indexError 的合法 JSON，且 entries 是数组。
func TestRunListOfflineReturnsIndexError(t *testing.T) {
	dir := t.TempDir()
	var stdout, stderr bytes.Buffer
	// 不支持的代理协议：netx.Client 直接失败，不发任何网络请求（测试不依赖网络）
	code := run([]string{"list", "--data-dir", dir, "--proxy", "ftp://127.0.0.1:1"}, &stdout, &stderr)
	if code != 0 {
		t.Fatalf("list 应返回 0，got %d，stderr=%s", code, stderr.String())
	}

	var view pluginListView
	if err := json.Unmarshal(stdout.Bytes(), &view); err != nil {
		t.Fatalf("stdout 不是合法 JSON：%v\n%s", err, stdout.String())
	}
	if view.IndexError == "" {
		t.Error("拉索引失败必须写进 indexError")
	}
	if view.Dir != filepath.Join(dir, "plugins") {
		t.Errorf("dir 应为 <data-dir>/plugins，got %q", view.Dir)
	}
	if len(view.Entries) != 0 {
		t.Errorf("没有索引也没有已装插件时应为空，got %+v", view.Entries)
	}

	var raw map[string]json.RawMessage
	if err := json.Unmarshal(stdout.Bytes(), &raw); err != nil {
		t.Fatal(err)
	}
	if string(raw["entries"]) != "[]" {
		t.Errorf("entries 应为空数组而不是 null，got %s", raw["entries"])
	}
	if _, ok := raw["dir"]; !ok {
		t.Error("缺少 dir 字段")
	}
}

// 断网时已安装的插件仍要列出来：本机版本号与加载失败原因都要带上。
func TestRunListKeepsInstalledPluginWhenOffline(t *testing.T) {
	dir := t.TempDir()
	pluginDir := filepath.Join(dir, "plugins", "demo")
	if err := os.MkdirAll(pluginDir, 0o755); err != nil {
		t.Fatal(err)
	}
	// 只有 version 的 plugin.json：足以读出本机版本号，又会让宿主加载失败（缺 id）
	if err := os.WriteFile(filepath.Join(pluginDir, "plugin.json"), []byte(`{"version":"1.2.3"}`), 0o644); err != nil {
		t.Fatal(err)
	}

	var stdout, stderr bytes.Buffer
	code := run([]string{"list", "--data-dir", dir, "--proxy", "ftp://127.0.0.1:1"}, &stdout, &stderr)
	if code != 0 {
		t.Fatalf("list 应返回 0，got %d，stderr=%s", code, stderr.String())
	}

	var view pluginListView
	if err := json.Unmarshal(stdout.Bytes(), &view); err != nil {
		t.Fatalf("stdout 不是合法 JSON：%v\n%s", err, stdout.String())
	}
	if len(view.Entries) != 1 {
		t.Fatalf("应有 1 条已安装插件，got %+v", view.Entries)
	}
	e := view.Entries[0]
	if e.ID != "demo" || e.Name != "demo" || !e.Installed {
		t.Errorf("已安装条目形状不对：%+v", e)
	}
	if e.Description != "本机已安装（不在索引中）" {
		t.Errorf("补充条目的说明不对：%q", e.Description)
	}
	if e.InstalledVersion != "1.2.3" {
		t.Errorf("应读出本机版本号，got %q", e.InstalledVersion)
	}
	if e.LoadError == "" {
		t.Error("加载失败应写进 loadError")
	}
	if e.BlockedReason != "" {
		t.Errorf("已安装的不该被标成不可安装：%q", e.BlockedReason)
	}

	// 必出字段（前端依赖）：repo 与 installed 即使为空/false 也要有键
	var raw struct {
		Entries []map[string]json.RawMessage `json:"entries"`
	}
	if err := json.Unmarshal(stdout.Bytes(), &raw); err != nil {
		t.Fatal(err)
	}
	for _, key := range []string{"id", "name", "repo", "installed"} {
		if _, ok := raw.Entries[0][key]; !ok {
			t.Errorf("条目缺少必出字段 %q：%v", key, raw.Entries[0])
		}
	}
	for _, key := range []string{"author", "sites", "icon", "version", "blockedReason"} {
		if _, ok := raw.Entries[0][key]; ok {
			t.Errorf("空的可选字段 %q 不该出现（omitempty）", key)
		}
	}
}

// uninstall 只删插件本体，保留 plugin-data/<id>。
func TestRunUninstallRemovesPluginButKeepsData(t *testing.T) {
	dir := t.TempDir()
	pluginDir := filepath.Join(dir, "plugins", "demo")
	dataDir := filepath.Join(dir, "plugin-data", "demo")
	if err := os.MkdirAll(pluginDir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(pluginDir, "index.js"), []byte("// x"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(dataDir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dataDir, "session.json"), []byte("{}"), 0o644); err != nil {
		t.Fatal(err)
	}

	var stdout, stderr bytes.Buffer
	code := run([]string{"uninstall", "demo", "--data-dir", dir}, &stdout, &stderr)
	if code != 0 {
		t.Fatalf("uninstall 应返回 0，got %d，stderr=%s", code, stderr.String())
	}
	if strings.TrimSpace(stdout.String()) != `{"ok":true}` {
		t.Errorf("结果行不对：%q", stdout.String())
	}
	if _, err := os.Stat(pluginDir); !os.IsNotExist(err) {
		t.Error("插件目录应被删掉")
	}
	if _, err := os.Stat(filepath.Join(dataDir, "session.json")); err != nil {
		t.Errorf("plugin-data 不该被卸载清掉：%v", err)
	}
}

// 非法 id 必须在碰任何网络/文件系统之前被拒：先出结果行，不发进度行，退出码 1。
func TestRunInstallRejectsInvalidID(t *testing.T) {
	dir := t.TempDir()
	var stdout, stderr bytes.Buffer
	code := run([]string{"install", "../evil", "--data-dir", dir}, &stdout, &stderr)
	if code != 1 {
		t.Fatalf("非法 id 应退出 1，got %d", code)
	}
	lines := strings.Split(strings.TrimSpace(stdout.String()), "\n")
	if len(lines) != 1 {
		t.Fatalf("失败前不该有进度行，got %d 行：%q", len(lines), stdout.String())
	}
	var result commandResult
	if err := json.Unmarshal([]byte(lines[0]), &result); err != nil {
		t.Fatalf("结果行不是合法 JSON：%v", err)
	}
	if result.OK || !strings.Contains(result.Error, "不合法") {
		t.Errorf("结果应为 ok:false 且说明 id 不合法：%+v", result)
	}
}

// 没装插件时 resolve 是正常路径：{"matched":false}，退出码 0。
func TestRunResolveWithoutPlugins(t *testing.T) {
	dir := t.TempDir()
	var stdout, stderr bytes.Buffer
	code := run([]string{"resolve", "https://example.com/v/1", "--data-dir", dir}, &stdout, &stderr)
	if code != 0 {
		t.Fatalf("resolve 应返回 0，got %d，stderr=%s", code, stderr.String())
	}
	if strings.TrimSpace(stdout.String()) != `{"matched":false}` {
		t.Errorf("输出应为 matched:false，got %q", stdout.String())
	}
}

// 用真实的 mygo-plugin 运行时走一遍 resolve：命中时输出 parse.VideoInfo 的 JSON 形状。
func TestRunResolveWithInstalledPlugin(t *testing.T) {
	dir := t.TempDir()
	pluginDir := filepath.Join(dir, "plugins", "bili")
	if err := os.MkdirAll(pluginDir, 0o755); err != nil {
		t.Fatal(err)
	}
	manifest := `{"id":"bili","name":"Bili","version":"1.0.0","main":"index.js","playback":"downvid-parser"}`
	if err := os.WriteFile(filepath.Join(pluginDir, "plugin.json"), []byte(manifest), 0o644); err != nil {
		t.Fatal(err)
	}
	module := `
export function resolve(url) {
  return {
    id: "BV1", title: "测试视频", uploader: "up",
    duration: 12.5, thumbnail: "https://i0.hdslb.com/x.jpg",
    formats: [{ formatId: "80", quality: "1080P", ext: "mp4", filesize: 100, width: 1920, height: 1080, fps: 60, hasAudio: true }],
    directUrl: "https://cdn.example.com/v.mp4"
  }
}`
	if err := os.WriteFile(filepath.Join(pluginDir, "index.js"), []byte(module), 0o644); err != nil {
		t.Fatal(err)
	}

	const input = "https://www.bilibili.com/video/BV1"
	var stdout, stderr bytes.Buffer
	code := run([]string{"resolve", input, "--data-dir", dir}, &stdout, &stderr)
	if code != 0 {
		t.Fatalf("resolve 应返回 0，got %d，stderr=%s", code, stderr.String())
	}
	var hit struct {
		Matched  bool            `json:"matched"`
		PluginID string          `json:"pluginId"`
		Info     json.RawMessage `json:"info"`
	}
	if err := json.Unmarshal(stdout.Bytes(), &hit); err != nil {
		t.Fatalf("stdout 不是合法 JSON：%v\n%s", err, stdout.String())
	}
	if !hit.Matched || hit.PluginID != "bili" {
		t.Fatalf("应命中 bili：%+v（raw=%s）", hit, stdout.String())
	}
	var info map[string]any
	if err := json.Unmarshal(hit.Info, &info); err != nil {
		t.Fatalf("info 不是合法 JSON：%v", err)
	}
	if info["title"] != "测试视频" || info["uploader"] != "up" || info["duration"] != 12.5 {
		t.Errorf("元数据不对：%v", info)
	}
	if info["webpageUrl"] != input {
		t.Errorf("webpageUrl 应回落到入参 url：%v", info["webpageUrl"])
	}
	if info["directUrl"] != "https://cdn.example.com/v.mp4" {
		t.Errorf("直链丢了：%v", info["directUrl"])
	}
	if info["isYoutube"] != false {
		t.Errorf("isYoutube 应为 false：%v", info["isYoutube"])
	}
	if _, ok := info["parseNotice"]; !ok {
		t.Error("parseNotice 字段应总是存在（Go 侧无 omitempty）")
	}
	formats, ok := info["formats"].([]any)
	if !ok || len(formats) != 1 {
		t.Fatalf("formats 形状不对：%v", info["formats"])
	}
	f := formats[0].(map[string]any)
	if f["formatId"] != "80" || f["quality"] != "1080P" || f["fps"] != float64(60) || f["hasAudio"] != true {
		t.Errorf("格式字段不对：%v", f)
	}
}

// 插件返回 null = 不认领，是正常路径：{"matched":false}，不是 error。
func TestRunResolvePluginNotClaiming(t *testing.T) {
	dir := t.TempDir()
	pluginDir := filepath.Join(dir, "plugins", "quiet")
	if err := os.MkdirAll(pluginDir, 0o755); err != nil {
		t.Fatal(err)
	}
	manifest := `{"id":"quiet","name":"Quiet","version":"1.0.0","main":"index.js","playback":"downvid-parser"}`
	if err := os.WriteFile(filepath.Join(pluginDir, "plugin.json"), []byte(manifest), 0o644); err != nil {
		t.Fatal(err)
	}
	module := `export function resolve(url) { return null }`
	if err := os.WriteFile(filepath.Join(pluginDir, "index.js"), []byte(module), 0o644); err != nil {
		t.Fatal(err)
	}

	var stdout, stderr bytes.Buffer
	code := run([]string{"resolve", "https://www.douyin.com/video/1", "--data-dir", dir}, &stdout, &stderr)
	if code != 0 {
		t.Fatalf("不认领应返回 0，got %d，stderr=%s", code, stderr.String())
	}
	if strings.TrimSpace(stdout.String()) != `{"matched":false}` {
		t.Errorf("不认领应输出 matched:false，got %q", stdout.String())
	}
}

// 插件抛错时输出 {"error":"..."}（只有 error 键），且退出码 0（这是协议里的结果，不是 CLI 崩溃）。
func TestRunResolvePluginErrorShape(t *testing.T) {
	dir := t.TempDir()
	pluginDir := filepath.Join(dir, "plugins", "bad")
	if err := os.MkdirAll(pluginDir, 0o755); err != nil {
		t.Fatal(err)
	}
	manifest := `{"id":"bad","name":"Bad","version":"1.0.0","main":"index.js","playback":"downvid-parser"}`
	if err := os.WriteFile(filepath.Join(pluginDir, "plugin.json"), []byte(manifest), 0o644); err != nil {
		t.Fatal(err)
	}
	module := `export function resolve(url) { throw new Error("boom") }`
	if err := os.WriteFile(filepath.Join(pluginDir, "index.js"), []byte(module), 0o644); err != nil {
		t.Fatal(err)
	}

	var stdout, stderr bytes.Buffer
	code := run([]string{"resolve", "https://example.com/v/1", "--data-dir", dir}, &stdout, &stderr)
	if code != 0 {
		t.Fatalf("插件返回 error 结果时退出码应为 0，got %d", code)
	}
	var raw map[string]json.RawMessage
	if err := json.Unmarshal(stdout.Bytes(), &raw); err != nil {
		t.Fatalf("stdout 不是合法 JSON：%v\n%s", err, stdout.String())
	}
	errValue, ok := raw["error"]
	if !ok || !strings.Contains(string(errValue), "boom") {
		t.Errorf("应带 error 字段且含插件原因：%s", stdout.String())
	}
	if _, hasMatched := raw["matched"]; hasMatched {
		t.Errorf("error 形状不该带 matched 键：%s", stdout.String())
	}
}
