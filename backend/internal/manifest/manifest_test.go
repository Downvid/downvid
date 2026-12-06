package manifest

import (
	"os"
	"path/filepath"
	"regexp"
	"runtime"
	"testing"
	"time"

	rt "github.com/yxxbc/downvid/backend/internal/runtime"
)

var reSHA256 = regexp.MustCompile(`^[0-9a-f]{64}$`)

// 每个受支持的平台都必须能生成完整任务，否则 CI 构建出来的 sidecar 会在用户机上失败
func TestTasksCoverEveryPlatform(t *testing.T) {
	for _, platform := range Platforms {
		if _, ok := ytdlpAssets[platform]; !ok {
			t.Errorf("平台 %s 缺少 yt-dlp 产物", platform)
		}
		if _, ok := ffmpegAssets[platform]; !ok {
			t.Errorf("平台 %s 缺少 ffmpeg 产物", platform)
		}
		// deno 只影响 YouTube（issue #107）：缺了它，新机器上解析 YouTube
		// 会退化成「请自行安装 Node」——这正是不该再发生的事。
		if _, ok := denoAssets[platform]; !ok {
			t.Errorf("平台 %s 缺少 deno 产物", platform)
		}
	}
}

// yt-dlp 的 zipapp 要求 Python 3.11+；3.9 曾被误判为可用。
//
// 判错的代价不是「慢一点」：下载下来的 zipapp 在用户机上直接 ImportError，
// 探测永远找不到可用 yt-dlp，界面一直提示缺依赖。
func TestPythonSupportsZipapp(t *testing.T) {
	cases := []struct {
		version int
		want    bool
	}{
		{0, false},
		{27, false},  // Python 2.7
		{309, false}, // macOS 自带的 3.9：不能跑 zipapp
		{310, false},
		{311, true},
		{312, true},
		{400, true},
	}
	for _, c := range cases {
		if got := pythonSupportsZipapp(c.version); got != c.want {
			t.Errorf("pythonSupportsZipapp(%d) = %v，want %v", c.version, got, c.want)
		}
	}

	if got := parsePythonVersion("Python 3.9.6"); got != 309 {
		t.Errorf("parsePythonVersion 3.9.6 = %d，want 309", got)
	}
	if got := parsePythonVersion("Python 3.11.9"); got != 311 {
		t.Errorf("parsePythonVersion 3.11.9 = %d，want 311", got)
	}
}

func TestAssetNamesAndHashesWellFormed(t *testing.T) {
	// 清单文件是生成出来的；哈希必须齐全，否则校验形同虚设
	for platform, a := range ytdlpAssets {
		if a.Name == "" {
			t.Errorf("%s 的 yt-dlp 产物名为空", platform)
		}
		if !reSHA256.MatchString(a.SHA256) {
			t.Errorf("%s 的 yt-dlp 校验值不是 64 位十六进制（清单可能未更新）：%q", platform, a.SHA256)
		}
	}
	for platform, byKind := range ffmpegAssets {
		for kind, a := range byKind {
			if a.Name == "" {
				t.Errorf("%s/%s 产物名为空", platform, kind)
			}
			if !reSHA256.MatchString(a.SHA256) {
				t.Errorf("%s/%s 校验值不是 64 位十六进制：%q", platform, kind, a.SHA256)
			}
		}
	}
	for platform, a := range denoAssets {
		if a.URL == "" || a.Inner == "" {
			t.Errorf("%s 的 deno 产物描述不完整：%+v", platform, a)
		}
		if a.Archive != "zip" {
			t.Errorf("%s 的 deno 归档格式应为 zip，实际 %q", platform, a.Archive)
		}
		if !reSHA256.MatchString(a.SHA256) {
			t.Errorf("%s 的 deno 校验值不是 64 位十六进制：%q", platform, a.SHA256)
		}
	}
}

func TestTasksForCurrentPlatform(t *testing.T) {
	tasks, err := Tasks("/tmp/downvid-runtime/bin", nil)
	if err != nil {
		t.Skipf("当前平台 %s 无下载任务：%v", CurrentPlatform(), err)
	}
	if len(tasks) == 0 {
		t.Fatal("应至少生成一个下载任务")
	}

	seen := map[string]bool{}
	for _, task := range tasks {
		if task.Tool == "" || task.URL == "" || task.Target == "" {
			t.Errorf("任务字段不完整：%+v", task)
		}
		if !reSHA256.MatchString(task.SHA256) {
			t.Errorf("%s 缺少有效校验值：%q", task.Tool, task.SHA256)
		}
		// 归档形态按依赖种类区分，且每个任务必须恰好命中一种：
		//   yt-dlp        → 裸二进制（zipapp / 自包含 exe）
		//   ffmpeg/probe  → gzip 单文件
		//   aria2         → zip / tar.gz / 裸文件，**三端不同**（见 aria2Assets 注释）
		archives := 0
		if task.Gzip {
			archives++
		}
		if task.ZipInner != "" {
			archives++
		}
		if task.TarInner != "" {
			archives++
		}
		if archives > 1 {
			t.Errorf("%s 同时声明了多种归档格式：%+v", task.Tool, task)
		}
		switch task.Tool {
		case "yt-dlp":
			if archives != 0 {
				t.Errorf("yt-dlp 应是裸二进制，不应带归档标记：%+v", task)
			}
		case "ffmpeg", "ffprobe":
			if !task.Gzip {
				t.Errorf("%s 应标记为 gzip", task.Tool)
			}
		case "aria2":
			// 三种都合法，只要 URL 与形态对得上即可
			if task.URL == "" {
				t.Error("aria2 任务缺少 URL")
			}
		case "deno":
			// 上游只发 zip，包内是单个 deno / deno.exe
			if task.ZipInner == "" {
				t.Errorf("deno 任务应标记 zip 内文件名：%+v", task)
			}
			if want := rt.BinaryName(rt.KindDeno); filepath.Base(task.Target) != want {
				t.Errorf("deno 安装目标应为 %s，实际 %s", want, task.Target)
			}
		}
		seen[task.Tool] = true
	}

	if !seen["yt-dlp"] || !seen["ffmpeg"] {
		t.Errorf("必须包含 yt-dlp 与 ffmpeg，实际：%v", seen)
	}
}

func TestTasksOnlyFilter(t *testing.T) {
	tasks, err := Tasks("/tmp/downvid-runtime/bin", []string{"ffmpeg"})
	if err != nil {
		t.Skipf("当前平台无任务：%v", err)
	}
	for _, task := range tasks {
		if task.Tool != "ffmpeg" {
			t.Errorf("--only ffmpeg 时不应出现 %s", task.Tool)
		}
	}
}

// Windows arm64 上游没有 ffmpeg 构建：应跳过而不是让整机不可用
func TestWindowsArm64FfmpegIsSkippedNotFatal(t *testing.T) {
	if _, ok := ffmpegAssets["win32/arm64"]; ok {
		t.Skip("上游已提供 Windows arm64 构建，可移除本用例")
	}
	if _, err := Tasks("/tmp/x", []string{"ffmpeg"}); err != nil {
		// 当前平台若不支持，Tasks 允许报错；这里只确认不会 panic
		t.Logf("当前平台无 ffmpeg 任务：%v", err)
	}
}

// 卡住的 python 探测不能把「下载依赖」拖死。
//
// macOS 上没装命令行工具时 `/usr/bin/python3` 会弹开发者工具安装框并一直等；
// 早先这里没有超时，选包阶段就卡住了（issue #107 的机器正是这种状态）。
func TestPythonProbeTimesOut(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("用 shell 脚本做夹具，Windows 上跳过")
	}
	dir := t.TempDir()
	hung := filepath.Join(dir, "python3")
	if err := os.WriteFile(hung, []byte("#!/bin/sh\nsleep 30\n"), 0o755); err != nil {
		t.Fatal(err)
	}

	start := time.Now()
	if pythonVersionUsable(hung, 300*time.Millisecond) {
		t.Fatal("卡住的解释器不该被当作可用")
	}
	if elapsed := time.Since(start); elapsed > 5*time.Second {
		t.Fatalf("探测用时 %v，超时没有生效", elapsed)
	}
}

// 超时按「不可用」处理，而不是「可用」：后者会给用户装一个跑不起来的 zipapp。
func TestPythonProbeRejectsOldVersion(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("用 shell 脚本做夹具，Windows 上跳过")
	}
	dir := t.TempDir()
	cases := map[string]bool{"Python 3.9.6": false, "Python 3.11.9": true, "Python 3.12.0": true}
	for out, want := range cases {
		path := filepath.Join(dir, "python3")
		if err := os.WriteFile(path, []byte("#!/bin/sh\necho '"+out+"'\n"), 0o755); err != nil {
			t.Fatal(err)
		}
		if got := pythonVersionUsable(path, 3*time.Second); got != want {
			t.Errorf("%q 可用 = %v，want %v", out, got, want)
		}
	}
}
