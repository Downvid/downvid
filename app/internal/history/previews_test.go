package history

import (
	"bytes"
	"encoding/base64"
	"errors"
	"image"
	"image/png"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func previewFixture(t *testing.T, width int) ([]byte, string) {
	t.Helper()
	var buf bytes.Buffer
	if err := png.Encode(&buf, image.NewRGBA(image.Rect(0, 0, width, 3))); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes(), "data:image/png;base64," + base64.StdEncoding.EncodeToString(buf.Bytes())
}

func TestHistoryPreviewCacheRoundTrip(t *testing.T) {
	c := PreviewCache{Dir: t.TempDir()}
	original, uri := previewFixture(t, 2)
	input := Record{ID: "1", Thumbnail: uri}
	projected := c.Project(input)
	if !strings.HasPrefix(projected.Thumbnail, previewPrefix) || projected.ID != input.ID {
		t.Fatalf("没有生成封面引用，或改动了记录元数据：%+v", projected)
	}
	if got := c.Project(input); got != projected {
		t.Fatalf("相同封面应复用引用：%+v", got)
	}
	remote := Record{Thumbnail: "https://example.test/cover.webp"}
	if got := c.Project(remote); got != remote {
		t.Fatalf("不应改写远程封面：%+v", got)
	}

	res := httptest.NewRecorder()
	c.ServeHTTP(res, httptest.NewRequest(http.MethodGet, projected.Thumbnail, nil))
	if res.Code != 200 || res.Header().Get("Content-Type") != "image/png" ||
		res.Header().Get("X-Content-Type-Options") != "nosniff" ||
		!strings.Contains(res.Header().Get("Content-Security-Policy"), "sandbox") ||
		!bytes.Equal(res.Body.Bytes(), original) {
		t.Fatalf("响应不是原图：HTTP %d %v", res.Code, res.Header())
	}

	head := httptest.NewRecorder()
	c.ServeHTTP(head, httptest.NewRequest(http.MethodHead, projected.Thumbnail, nil))
	if head.Code != 200 || head.Body.Len() != 0 {
		t.Fatalf("HEAD 不应读取正文：HTTP %d，%d 字节", head.Code, head.Body.Len())
	}

	_, second := previewFixture(t, 3)
	stale := c.Project(Record{Thumbnail: second})
	local := filepath.Join(c.Dir, "unrelated.txt")
	if err := os.WriteFile(local, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	c.Prune([]Record{projected, remote})
	for _, tc := range []struct {
		url  string
		want int
	}{{projected.Thumbnail, 200}, {stale.Thumbnail, 404}} {
		res := httptest.NewRecorder()
		c.ServeHTTP(res, httptest.NewRequest(http.MethodGet, tc.url, nil))
		if res.Code != tc.want {
			t.Fatalf("清理后的封面：HTTP %d，期望 %d", res.Code, tc.want)
		}
	}
	if _, err := os.Stat(local); err != nil {
		t.Fatalf("清理不能影响无关文件：%v", err)
	}
}

func TestHistoryPreviewRejectsNonImagePaths(t *testing.T) {
	c := PreviewCache{Dir: t.TempDir()}
	_, uri := previewFixture(t, 2)
	valid := c.Project(Record{Thumbnail: uri}).Thumbnail
	for _, tc := range []struct{ method, path string }{
		{http.MethodPost, valid},
		{http.MethodGet, strings.Replace(valid, ".png", ".svg", 1)},
		{http.MethodGet, strings.Replace(valid, "_downvid", "outside", 1)},
		{http.MethodGet, previewPrefix + "%2e%2e%2fsettings.json"},
		{http.MethodGet, previewPrefix + strings.Repeat("z", 64) + ".png"},
	} {
		res := httptest.NewRecorder()
		c.ServeHTTP(res, httptest.NewRequest(tc.method, tc.path, nil))
		if res.Code != 404 {
			t.Fatalf("%s %s：HTTP %d，期望 404", tc.method, tc.path, res.Code)
		}
	}

	outside := filepath.Join(t.TempDir(), "outside.png")
	if err := os.WriteFile(outside, []byte("不应读取"), 0o600); err != nil {
		t.Fatal(err)
	}
	link := strings.Repeat("9", 64) + ".png"
	if err := os.Symlink(outside, filepath.Join(c.Dir, link)); err != nil {
		t.Skipf("平台不允许创建符号链接：%v", err)
	}
	res := httptest.NewRecorder()
	c.ServeHTTP(res, httptest.NewRequest(http.MethodGet, previewPrefix+link, nil))
	if res.Code != 404 {
		t.Fatalf("不应跟随缓存目录之外的符号链接：HTTP %d", res.Code)
	}
}

func TestHistoryPreviewBoundedFallback(t *testing.T) {
	c := PreviewCache{Dir: t.TempDir()}
	for _, tc := range []struct {
		name, uri, want string
	}{
		{"旧格式的小封面", "data:image/svg+xml,svg", "data:image/svg+xml,svg"},
		{"不支持的大封面", "data:image/svg+xml," + strings.Repeat("a", 33<<10), ""},
		{"编码无效", "data:image/png;base64,!!!!", "data:image/png;base64,!!!!"},
		{"超过缓存边界", "data:image/png;base64," + strings.Repeat("a", base64.StdEncoding.EncodedLen(8<<20)+4), ""},
	} {
		t.Run(tc.name, func(t *testing.T) {
			if got := c.Project(Record{Thumbnail: tc.uri}); got.Thumbnail != tc.want {
				t.Fatalf("回退结果不符合预期，长度 %d", len(got.Thumbnail))
			}
		})
	}
	entries, err := os.ReadDir(c.Dir)
	if err != nil || len(entries) != 0 {
		t.Fatalf("无效封面不应留下缓存或临时文件：%v, %v", len(entries), err)
	}

	blocked := filepath.Join(c.Dir, "not-a-directory")
	if err := os.WriteFile(blocked, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	_, uri := previewFixture(t, 2)
	fallback := (PreviewCache{Dir: blocked}).Project(Record{Thumbnail: uri})
	if fallback.Thumbnail != uri {
		t.Fatalf("缓存写入失败时应保留原小封面：%+v", fallback)
	}
}

func TestLoadProjectedKeepsOriginalHistory(t *testing.T) {
	path := filepath.Join(t.TempDir(), "history.json")
	_, uri := previewFixture(t, 2)
	one := rec("/one", "first")
	one.Thumbnail = uri
	one.FileExists = bp(true)
	duplicate := rec("/one", "duplicate")
	if err := Save(path, []Record{one, duplicate, rec("", "empty-path")}); err != nil {
		t.Fatal(err)
	}

	calls := 0
	projected, err := LoadProjected(path, func(r Record) Record {
		calls++
		r.Thumbnail = "small-reference"
		return r
	})
	if err != nil || calls != 1 || len(projected) != 1 || projected[0].ID != "first" ||
		projected[0].Thumbnail != "small-reference" || projected[0].FileExists != nil {
		t.Fatalf("投影应只处理去重后的有效条目：%+v，调用 %d 次，%v", projected, calls, err)
	}
	original, err := Load(path)
	if err != nil || len(original) != 1 || original[0].Thumbnail != uri {
		t.Fatalf("投影不应写回磁盘：%+v, %v", original, err)
	}
}

func TestLoadProjectedRejectsInvalidTail(t *testing.T) {
	for _, content := range []string{
		`[{"filePath":"/ok"},`, `[{"filePath":"/ok"}] true`, `{"filePath":"/ok"}`, `[{"filePath":1}]`, `[{"filePath":"/ok"}}`,
	} {
		path := filepath.Join(t.TempDir(), "history.json")
		if err := os.WriteFile(path, []byte(content), 0o600); err != nil {
			t.Fatal(err)
		}
		got, err := LoadProjected(path, func(r Record) Record { return r })
		var corrupt *CorruptError
		if len(got) != 0 || !errors.As(err, &corrupt) {
			t.Fatalf("错误历史必须原样备份且不返回半截数据：%+v, %v", got, err)
		}
		if backup, err := os.ReadFile(corrupt.Backup); err != nil || string(backup) != content {
			t.Fatalf("保留的损坏快照不一致：%q, %v", backup, err)
		}
	}
}

// Absorb 必须把 data URL 换成短引用，且缓存文件真的落盘。
// 这是「历史文件 750 KB、每次读写都要搬大字符串」的回归测试。
func TestAbsorbReplacesDataURLWithReference(t *testing.T) {
	dir := t.TempDir()
	c := PreviewCache{Dir: dir}
	// 1x1 PNG
	data := "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="

	got := c.Absorb(Record{ID: "a", Thumbnail: data})
	if strings.HasPrefix(got.Thumbnail, "data:") {
		t.Fatalf("Absorb 后不应保留 data URL，got %.40s", got.Thumbnail)
	}
	if !strings.HasPrefix(got.Thumbnail, previewPrefix) {
		t.Fatalf("应换成预览引用，got %q", got.Thumbnail)
	}
	name := strings.TrimPrefix(got.Thumbnail, previewPrefix)
	if _, err := os.Stat(filepath.Join(dir, name)); err != nil {
		t.Fatalf("缓存文件应已写入：%v", err)
	}
	// 再吸收一次得到同一个引用（幂等，按内容哈希）
	if again := c.Absorb(Record{ID: "a", Thumbnail: data}); again.Thumbnail != got.Thumbnail {
		t.Errorf("同一张图应得到同一引用：%q vs %q", again.Thumbnail, got.Thumbnail)
	}
}

// 远程 URL 原样保留（不能把 http 地址当成内嵌图片）。
func TestAbsorbKeepsRemoteURL(t *testing.T) {
	c := PreviewCache{Dir: t.TempDir()}
	got := c.Absorb(Record{Thumbnail: "https://i.ytimg.com/vi/x/hq.jpg"})
	if got.Thumbnail != "https://i.ytimg.com/vi/x/hq.jpg" {
		t.Fatalf("远程 URL 不该被改写，got %q", got.Thumbnail)
	}
}
