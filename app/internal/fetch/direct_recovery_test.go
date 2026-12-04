package fetch

import (
	"bytes"
	"context"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"sync/atomic"
	"testing"
)

func TestDirectFallsBackWhenCDNRejectsRanges(t *testing.T) {
	content := bytes.Repeat([]byte("fake mp4\x00fixture"), 90000)
	for _, code := range []int{200, 403, 416} {
		t.Run(fmt.Sprint(code), func(t *testing.T) {
			var full atomic.Int32
			var segment atomic.Int32
			srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				w.Header().Set("Content-Type", "video/mp4")
				switch r.Header.Get("Range") {
				case "bytes=0-0":
					w.Header().Set("Content-Range", fmt.Sprintf("bytes 0-0/%d", len(content)))
					w.WriteHeader(206)
					_, _ = w.Write(content[:1])
				case "":
					full.Add(1)
					_, _ = w.Write(content)
				default:
					segment.Add(1)
					w.WriteHeader(code)
				}
			}))
			defer srv.Close()
			out := filepath.Join(t.TempDir(), "recovered.mp4")
			got, err := (Direct{}).Download(context.Background(), DirectOptions{
				CDNURL: srv.URL, PageURL: "https://www.douyin.com/video/1", OutputPath: out,
				Connections: 4, Client: srv.Client(),
			})
			if err != nil || full.Load() != 1 || segment.Load() == 0 || got.Total != int64(len(content)) {
				t.Fatalf("应在失败后只发一次完整请求：%+v，完整=%d，分段=%d，%v", got, full.Load(), segment.Load(), err)
			}
			if file, err := os.ReadFile(out); err != nil || !bytes.Equal(file, content) {
				t.Fatalf("完整请求应覆盖部分数据并保存原文件：文件长度 %d，%v", len(file), err)
			}
		})
	}
}

func TestDirectDoesNotPublishErrorPageOrPartialFile(t *testing.T) {
	for _, tc := range []struct {
		name, mime, body, contentRange string
		status                         int
		ok                             bool
	}{
		{"HTML 拦截页", "text/html", "<html>验证</html>", "", 200, false},
		{"伪装成二进制的拦截页", "application/octet-stream", "<html>验证</html>", "", 200, false},
		{"HLS 文本不是 MP4", "application/octet-stream", "#EXTM3U\n#EXT-X-VERSION:3", "", 200, false},
		{"JSON 报错", "application/problem+json", `{"message":"expired"}`, "", 200, false},
		{"空响应", "video/mp4", "", "", 200, false},
		{"截断的 206", "video/mp4", "abcd", "bytes 0-3/8", 206, false},
		{"覆盖整文件的 206", "video/mp4", "abcdefgh", "bytes 0-7/8", 206, true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				// 一字节探测失败，真实请求只走单流。
				if r.Header.Get("Range") != "" {
					w.WriteHeader(416)
					return
				}
				w.Header().Set("Content-Type", tc.mime)
				w.Header().Set("Content-Range", tc.contentRange)
				w.WriteHeader(tc.status)
				_, _ = w.Write([]byte(tc.body))
			}))
			defer srv.Close()
			out := filepath.Join(t.TempDir(), "test.mp4")
			_, err := (Direct{}).Download(context.Background(), DirectOptions{
				CDNURL: srv.URL, OutputPath: out, Client: srv.Client(),
			})
			if tc.ok {
				file, readErr := os.ReadFile(out)
				if err != nil || readErr != nil || string(file) != tc.body {
					t.Fatalf("完整视频应该保存：%v / %v", err, readErr)
				}
			} else {
				if err == nil {
					t.Fatal("无效响应不应报告成功")
				}
				if _, statErr := os.Stat(out); !os.IsNotExist(statErr) {
					t.Fatalf("无效响应不应生成最终文件：%v", statErr)
				}
			}
		})
	}
}
