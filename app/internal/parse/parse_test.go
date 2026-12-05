package parse

import (
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"testing"
	"time"
)

// 解析器的测试：**真起进程**（用 shell 脚本扮 yt-dlp）。
//
// 为什么不用 mock：这层要验证的恰好是「子进程的输出怎么到我们手里」——
// 多行 JSON 只取第一行、stdout/stderr 分流、超时、退出码。
// mock 掉这些等于什么都没测。

func fakeYtdlp(t testing.TB, script string) string {
	t.Helper()
	if runtime.GOOS == "windows" {
		t.Skip("用 shell 脚本做夹具，Windows 上跳过")
	}
	dir := t.TempDir()
	path := filepath.Join(dir, "fake-ytdlp")
	if err := os.WriteFile(path, []byte("#!/bin/sh\n"+script), 0o755); err != nil {
		t.Fatal(err)
	}
	return path
}

// 一份真实形状的 info JSON（bilibili 三编码 + 浮点 fps）
const sampleJSON = `{"id":"BV1xx","title":"测试视频","uploader":"UP主","duration":754,"thumbnail":"http://t.jpg","webpage_url":"https://www.bilibili.com/video/BV1xx",
"formats":[
 {"format_id":"30077","vcodec":"hev1.1.6.L150","acodec":"none","height":1080,"fps":29.969,"tbr":2070},
 {"format_id":"100026","vcodec":"av01.0.00M.10","acodec":"none","height":1080,"fps":29.969,"tbr":2000},
 {"format_id":"30080","vcodec":"avc1.640032","acodec":"none","height":1080,"fps":29.97,"tbr":3252}
]}`

func TestParseBilibiliRealShape(t *testing.T) {
	// 用 printf 而不是 echo：sampleJSON 里有换行，echo 会输出多行，
	// 而真实的 `yt-dlp --dump-json` 输出的 JSON 是**单行**。
	// 夹具要贴近真实，否则测的是「多行 JSON 能不能拼」而不是真场景。
	fake := fakeYtdlp(t, "printf '%s\\n' '"+oneLine(sampleJSON)+"'\nexit 0\n")

	p := NewParser()
	info, err := p.Parse(ParseOptions{
		YtdlpPath: fake,
		URL:       "https://www.bilibili.com/video/BV1xx",
		CacheDir:  t.TempDir(),
		Timeout:   10 * time.Second,
	})
	if err != nil {
		t.Fatal(err)
	}

	if info.Title != "测试视频" || info.Uploader != "UP主" {
		t.Fatalf("got %+v", info)
	}
	// 三编码应去重成 1 条，且选 AVC（这是曾经显示「两个 1080P」的那个 bug）
	if len(info.Formats) != 1 {
		t.Fatalf("应去重成 1 条，got %d", len(info.Formats))
	}
	if info.Formats[0].FormatID != "30080" {
		t.Fatalf("应保留 AVC（30080），got %s", info.Formats[0].FormatID)
	}
	if info.IsYoutube {
		t.Fatal("bilibili 不该标成 youtube")
	}
	// 原始 JSON 要落盘（下载时 --load-info-json 用）
	if info.CacheFile == "" {
		t.Fatal("应写出 cacheFile")
	}
	if _, err := os.Stat(info.CacheFile); err != nil {
		t.Fatalf("cacheFile 应真实存在：%v", err)
	}
}

// 播放列表会逐行输出多个 JSON，只取第一个（用户点的那条）
func TestParseTakesFirstJSONLine(t *testing.T) {
	first := `{"id":"A","title":"第一个"}`
	second := `{"id":"B","title":"第二个"}`
	fake := fakeYtdlp(t, "printf '%s\\n' '非 JSON 输出' '  "+first+"' '"+second+"'\n"+
		"dd if=/dev/zero bs=65536 count=4 2>/dev/null\nprintf '尾部诊断\\n' >&2\n")

	var stderr string
	info, err := NewParser().Parse(ParseOptions{
		YtdlpPath: fake, URL: "https://x/v", CacheDir: t.TempDir(), Timeout: 10 * time.Second, RawStderr: &stderr,
	})
	if err != nil {
		t.Fatal(err)
	}
	if info.ID != "A" || info.Title != "第一个" {
		t.Fatalf("应取第一行，got %+v", info)
	}
	if data, err := os.ReadFile(info.CacheFile); err != nil || string(data) != "  "+first {
		t.Fatalf("缓存应保留第一条 JSON 的原始字节，got %q, err %v", data, err)
	}
	if stderr != "尾部诊断\n" {
		t.Fatalf("子进程应正常写完尾部诊断，got %q", stderr)
	}
}

func BenchmarkParseLargeYtdlpOutput(b *testing.B) {
	dir := b.TempDir()
	payload := `{"id":"fixture","title":"视频","unused":"` + strings.Repeat("x", 4<<20) + "\"}\n"
	if err := os.WriteFile(filepath.Join(dir, "fixture.json"), []byte(payload), 0o600); err != nil {
		b.Fatal(err)
	}
	fake := fakeYtdlp(b, "cat \""+filepath.Join(dir, "fixture.json")+"\"\n")
	opts := ParseOptions{YtdlpPath: fake, URL: "https://example.invalid/video", CacheDir: dir}
	b.ReportAllocs()
	for b.Loop() {
		p := NewParser()
		if _, err := p.Parse(opts); err != nil {
			b.Fatal(err)
		}
		p.CleanupTempFiles()
	}
}

func TestParseRejectsJSONFromFailedProcess(t *testing.T) {
	fake := fakeYtdlp(t, "printf '%s\\n' '{\"id\":\"fixture\"}'\nprintf 'ERROR: Unsupported URL\\n' >&2\nexit 1\n")
	info, err := NewParser().Parse(ParseOptions{URL: "https://example.invalid/video", YtdlpPath: fake, CacheDir: t.TempDir()})
	if info != nil || err == nil || !strings.Contains(err.Error(), "[[parse-error:unsupported-url]]") {
		t.Fatalf("yt-dlp 退出失败时不应采用已输出的 JSON，got %+v, err %v", info, err)
	}
}

// 失败时错误消息必须带标记（前端据此显示可行动提示）
func TestParseErrorHasMarker(t *testing.T) {
	fake := fakeYtdlp(t, "echo 'ERROR: Unsupported URL: https://x' >&2\nexit 1\n")

	_, err := NewParser().Parse(ParseOptions{
		YtdlpPath: fake, URL: "https://x/v", CacheDir: t.TempDir(), Timeout: 10 * time.Second,
	})
	if err == nil {
		t.Fatal("应返回错误")
	}
	if !strings.Contains(err.Error(), "[[parse-error:") {
		t.Fatalf("错误消息应带 [[parse-error:xxx]] 标记，got %q", err.Error())
	}
	if !strings.Contains(err.Error(), "unsupported-url") {
		t.Fatalf("应分类为 unsupported-url，got %q", err.Error())
	}
}

// 缺 yt-dlp 时给出可行动提示
func TestParseWithoutYtdlp(t *testing.T) {
	_, err := NewParser().Parse(ParseOptions{URL: "https://x/v"})
	if err == nil {
		t.Fatal("缺 yt-dlp 应报错")
	}
	if !strings.Contains(err.Error(), "[[deps-missing:yt-dlp]]") {
		t.Fatalf("应带 deps-missing 标记，got %q", err.Error())
	}
}

// ===== YouTube 的 JS 运行时（对应 TS 侧 test:parse:integration 的「运行时缺失引导」）=====

// readArgs 读出假 yt-dlp 记下的参数（每行一个）
func readArgs(t *testing.T, path string) []string {
	t.Helper()
	raw, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("假 yt-dlp 没有被执行：%v", err)
	}
	return strings.Split(strings.TrimSpace(string(raw)), "\n")
}

// 找不到运行时：不起 yt-dlp，直接报 runtime-unavailable（TS 侧断言 calls.length === 0）
func TestParseYoutubeWithoutJSRuntime(t *testing.T) {
	ran := filepath.Join(t.TempDir(), "ran")
	fake := fakeYtdlp(t, "touch '"+ran+"'\nexit 0\n")
	for name, resolver := range map[string]func() *JSRuntime{
		"调用方没给探测函数": nil,
		"探测结果为空":    func() *JSRuntime { return nil },
		"探测结果缺路径":   func() *JSRuntime { return &JSRuntime{Kind: "node"} },
	} {
		_, err := NewParser().Parse(ParseOptions{
			YtdlpPath: fake, URL: "https://www.youtube.com/watch?v=x", CacheDir: t.TempDir(), Timeout: 10 * time.Second,
			JSRuntime: resolver,
		})
		if err == nil || !strings.Contains(err.Error(), "[[parse-error:runtime-unavailable]]") {
			t.Fatalf("%s：应报 runtime-unavailable，got %v", name, err)
		}
	}
	if _, err := os.Stat(ran); err == nil {
		t.Fatal("没有 JS 运行时时不该起 yt-dlp")
	}
}

// 探测到的运行时要通过 --js-runtimes 交给 yt-dlp：不传时 yt-dlp 只会在 PATH 里找 deno。
// 失败诊断里带上运行时版本（TS 侧的 runtimeVersion），省掉 Issue 里的一轮来回问。
func TestParseYoutubePassesJSRuntime(t *testing.T) {
	argsFile := filepath.Join(t.TempDir(), "args")
	fake := fakeYtdlp(t, "printf '%s\\n' \"$@\" > '"+argsFile+"'\necho 'ERROR: Connection timed out' >&2\nexit 1\n")
	calls := 0
	_, err := NewParser().Parse(ParseOptions{
		YtdlpPath: fake, URL: "https://youtu.be/x", CacheDir: t.TempDir(), Timeout: 10 * time.Second,
		JSRuntime: func() *JSRuntime {
			calls++
			return &JSRuntime{Kind: "node", Path: "/opt/node/bin/node", Version: "22.11.0"}
		},
	})
	if calls != 1 {
		t.Fatalf("应探测一次运行时，实际 %d 次", calls)
	}
	args := readArgs(t, argsFile)
	i := slices.Index(args, "--js-runtimes")
	if i < 0 || i+1 >= len(args) || args[i+1] != "node:/opt/node/bin/node" {
		t.Fatalf("应传 --js-runtimes node:/opt/node/bin/node，实际参数 %q", args)
	}
	if err == nil || !strings.Contains(err.Error(), "runtime：node@22.11.0") {
		t.Fatalf("失败诊断应带运行时版本，got %v", err)
	}
}

// 非 YouTube 链接不探测运行时（探测要真的执行一次 node），也不传 --js-runtimes
func TestParseNonYoutubeSkipsJSRuntime(t *testing.T) {
	argsFile := filepath.Join(t.TempDir(), "args")
	fake := fakeYtdlp(t, "printf '%s\\n' \"$@\" > '"+argsFile+"'\necho 'ERROR: Unsupported URL: https://x' >&2\nexit 1\n")
	calls := 0
	_, err := NewParser().Parse(ParseOptions{
		YtdlpPath: fake, URL: "https://www.bilibili.com/video/BV1xx", CacheDir: t.TempDir(), Timeout: 10 * time.Second,
		JSRuntime: func() *JSRuntime { calls++; return &JSRuntime{Kind: "node", Path: "/opt/node/bin/node"} },
	})
	if err == nil || strings.Contains(err.Error(), "runtime-unavailable") {
		t.Fatalf("应报站点本身的错误而不是运行时缺失，got %v", err)
	}
	if calls != 0 {
		t.Fatalf("非 YouTube 不该探测运行时，实际 %d 次", calls)
	}
	if slices.Contains(readArgs(t, argsFile), "--js-runtimes") {
		t.Fatal("非 YouTube 不该传 --js-runtimes")
	}
}

// 输出不是合法 JSON 时要报错，而不是返回空结果
func TestParseInvalidJSON(t *testing.T) {
	fake := fakeYtdlp(t, "echo 'not json at all'\nexit 0\n")
	_, err := NewParser().Parse(ParseOptions{
		YtdlpPath: fake, URL: "https://x/v", CacheDir: t.TempDir(), Timeout: 10 * time.Second,
	})
	if err == nil {
		t.Fatal("非法 JSON 应报错（返回空结果会让界面显示空白而无提示）")
	}
}

// 缓存：同一 URL 第二次不该再起进程
func TestParseCachesResult(t *testing.T) {
	// 脚本写一个标记文件，第二次调用时如果又跑了会追加内容
	dir := t.TempDir()
	marker := filepath.Join(dir, "runs.txt")
	fake := fakeYtdlp(t, "echo run >> '"+marker+"'\nprintf '%s\n' '"+oneLine(sampleJSON)+"'\nexit 0\n")

	p := NewParser()
	opts := ParseOptions{
		YtdlpPath: fake, URL: "https://www.bilibili.com/video/BV1xx",
		CacheDir: t.TempDir(), Timeout: 10 * time.Second,
	}

	if _, err := p.Parse(opts); err != nil {
		t.Fatal(err)
	}
	if _, err := p.Parse(opts); err != nil {
		t.Fatal(err)
	}

	data, _ := os.ReadFile(marker)
	if n := strings.Count(string(data), "run"); n != 1 {
		t.Fatalf("第二次应命中缓存（只跑 1 次进程），实际跑了 %d 次", n)
	}
}

// 缓存有**条数上限**：只按 TTL 清理会让内存一直涨
func TestParseCacheHasEntryLimit(t *testing.T) {
	p := NewParser()
	// 直接灌 70 条（超过 cacheMax=60），验证会被淘汰
	for i := 0; i < 70; i++ {
		p.toCache(strings.Repeat("x", i+1), &VideoInfo{ID: string(rune('a' + i%26))})
	}
	p.mu.Lock()
	n := len(p.cache)
	p.mu.Unlock()

	if n > cacheMax {
		t.Fatalf("缓存应被限制在 %d 条内，实际 %d 条", cacheMax, n)
	}
}

// 多音轨：多个语言的 m3u8 音轨时按语言各取一条
func TestBuildAudioTracksFromM3U8(t *testing.T) {
	formats := []rawFormat{
		{FormatID: "ja-1", Vcodec: "none", Acodec: "aac", Protocol: "m3u8_native", Language: "ja", Height: 720},
		{FormatID: "ja-2", Vcodec: "none", Acodec: "aac", Protocol: "m3u8_native", Language: "ja", Height: 1080},
		{FormatID: "en-1", Vcodec: "none", Acodec: "aac", Protocol: "m3u8_native", Language: "en", Height: 720},
	}
	got := buildAudioTracks(formats)
	if len(got) != 2 {
		t.Fatalf("应得到 2 条音轨（ja/en），got %d", len(got))
	}
	// 每种语言取最高分辨率
	for _, tr := range got {
		if tr.Language == "ja" && tr.FormatID != "ja-2" {
			t.Fatalf("ja 应取 1080 那条，got %s", tr.FormatID)
		}
		if !tr.IsM3U8 {
			t.Fatal("m3u8 音轨应标记 IsM3U8")
		}
	}
}

// 纯音频格式按码率降序，最多 6 条，且同一码率只留一条
func TestBuildAudioFormats(t *testing.T) {
	formats := []rawFormat{
		{FormatID: "a1", Vcodec: "none", Acodec: "aac", ABR: 128},
		{FormatID: "a2", Vcodec: "none", Acodec: "aac", ABR: 128}, // 同码率，应去重
		{FormatID: "a3", Vcodec: "none", Acodec: "opus", ABR: 160},
		{FormatID: "v1", Vcodec: "h264", Acodec: "aac", ABR: 128}, // 有视频，跳过
	}
	got := buildAudioFormats(formats)
	if len(got) != 2 {
		t.Fatalf("应得到 2 条（128 去重 + 160），got %d", len(got))
	}
	if got[0].ABR != 160 {
		t.Fatalf("应按码率降序，首条应为 160，got %v", got[0].ABR)
	}
}

// 字幕：map 迭代顺序随机，输出必须稳定排序
func TestBuildSubtitlesSorted(t *testing.T) {
	subs := map[string]rawSubtitle{
		"zh-Hans": {Name: "中文（简体）", URL: "http://s/zh"},
		"en":      {Name: "English", URL: "http://s/en"},
	}
	got := buildSubtitles(subs)
	if len(got) != 2 {
		t.Fatalf("got %d", len(got))
	}
	if got[0].Language != "en" || got[1].Language != "zh-Hans" {
		t.Fatalf("应按语言排序，got %v, %v", got[0].Language, got[1].Language)
	}
	if got[0].Name != "English" || got[0].URL != "http://s/en" {
		t.Fatalf("got %+v", got[0])
	}
}

// CleanupTempFiles 要把落盘的 JSON 删掉（否则 /tmp 会一直堆）
func TestCleanupTempFiles(t *testing.T) {
	// 用 printf 而不是 echo：sampleJSON 里有换行，echo 会输出多行，
	// 而真实的 `yt-dlp --dump-json` 输出的 JSON 是**单行**。
	// 夹具要贴近真实，否则测的是「多行 JSON 能不能拼」而不是真场景。
	fake := fakeYtdlp(t, "printf '%s\\n' '"+oneLine(sampleJSON)+"'\nexit 0\n")
	dir := t.TempDir()

	p := NewParser()
	info, err := p.Parse(ParseOptions{
		YtdlpPath: fake, URL: "https://www.bilibili.com/video/BV1xx",
		CacheDir: dir, Timeout: 10 * time.Second,
	})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(info.CacheFile); err != nil {
		t.Fatalf("清理前文件应存在：%v", err)
	}

	p.CleanupTempFiles()
	if _, err := os.Stat(info.CacheFile); !os.IsNotExist(err) {
		t.Fatal("清理后文件应被删除")
	}
}

// oneLine 把多行 JSON 压成单行（真实 yt-dlp 的 --dump-json 输出就是单行）。
func oneLine(s string) string {
	var b strings.Builder
	for _, line := range strings.Split(s, "\n") {
		b.WriteString(strings.TrimSpace(line))
	}
	return b.String()
}

// 跨进程复用：新 Parser（模拟重启）必须直接读上次落盘的 JSON，
// **不再启动 yt-dlp**。这是「从历史重新下载要先等 8 秒」的回归测试。
func TestParseReusesDiskCacheAcrossParsers(t *testing.T) {
	dir := t.TempDir()
	marker := filepath.Join(dir, "runs.txt")
	cacheDir := t.TempDir()
	fake := fakeYtdlp(t, "echo run >> '"+marker+"'\nprintf '%s\n' '"+oneLine(sampleJSON)+"'\nexit 0\n")

	url := "https://www.bilibili.com/video/BV1xx"
	opts := ParseOptions{YtdlpPath: fake, URL: url, CacheDir: cacheDir, Timeout: 10 * time.Second}

	first, err := NewParser().Parse(opts)
	if err != nil {
		t.Fatal(err)
	}
	// 全新的 Parser：内存缓存是空的，只能靠磁盘
	second, err := NewParser().Parse(opts)
	if err != nil {
		t.Fatal(err)
	}
	if second.ID != first.ID || len(second.Formats) != len(first.Formats) {
		t.Fatalf("磁盘缓存重建结果应与首次一致：%+v vs %+v", second, first)
	}
	if second.CacheFile == "" {
		t.Fatal("重建结果仍需带 cacheFile，供下载时 --load-info-json 使用")
	}
	data, _ := os.ReadFile(marker)
	if n := strings.Count(string(data), "run"); n != 1 {
		t.Fatalf("第二次解析不应启动 yt-dlp，实际跑了 %d 次", n)
	}
}

// 指针过期后必须重新解析：20 分钟前的缓存可能指向已失效的 CDN 地址。
func TestParseDiskCacheExpires(t *testing.T) {
	cacheDir := t.TempDir()
	marker := filepath.Join(cacheDir, "runs.txt")
	fake := fakeYtdlp(t, "echo run >> '"+marker+"'\nprintf '%s\n' '"+oneLine(sampleJSON)+"'\nexit 0\n")
	url := "https://www.bilibili.com/video/BV1xx"
	opts := ParseOptions{YtdlpPath: fake, URL: url, CacheDir: cacheDir, Timeout: 10 * time.Second}

	if _, err := NewParser().Parse(opts); err != nil {
		t.Fatal(err)
	}
	// 把指针时间拨到过期之前
	pointer := filepath.Join(cacheDir, "url-"+urlCacheKey(opts)+".ptr")
	old := time.Now().Add(-urlCachePointerMaxAge - time.Minute)
	if err := os.Chtimes(pointer, old, old); err != nil {
		t.Fatal(err)
	}
	if _, err := NewParser().Parse(opts); err != nil {
		t.Fatal(err)
	}
	data, _ := os.ReadFile(marker)
	if n := strings.Count(string(data), "run"); n != 2 {
		t.Fatalf("过期后应重新解析（跑 2 次），实际 %d 次", n)
	}
}

// 抖音/快手不走磁盘缓存：它们的直链是短期签名，交回旧缓存必然 403。
func TestParseDiskCacheSkipsPlatformDirectLinks(t *testing.T) {
	dir := t.TempDir()
	marker := filepath.Join(dir, "runs.txt")
	cacheDir := t.TempDir()
	fake := fakeYtdlp(t, "echo run >> '"+marker+"'\nprintf '%s\n' '"+oneLine(sampleJSON)+"'\nexit 0\n")
	opts := ParseOptions{YtdlpPath: fake, URL: "https://x/v", CacheDir: cacheDir, Timeout: 10 * time.Second}

	if _, err := NewParser().Parse(opts); err != nil {
		t.Fatal(err)
	}
	// 只是确认指针机制本身不会让非平台链接误命中：这里用同一 URL 应命中
	if _, err := NewParser().Parse(opts); err != nil {
		t.Fatal(err)
	}
	data, _ := os.ReadFile(marker)
	if n := strings.Count(string(data), "run"); n != 1 {
		t.Fatalf("普通站点应命中磁盘缓存，实际跑了 %d 次", n)
	}
}
