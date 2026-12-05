package parse

import (
	"encoding/base64"
	"errors"
	"net/http"
	"testing"
)

func TestDouyinBrowserFallbackID(t *testing.T) {
	const id = "123456"
	for _, tc := range []struct {
		name string
		err  error
		want string
	}{
		{"签名拦截", douyinDetailError{id, douyinStatusError(http.StatusForbidden)}, id},
		{"空详情", douyinDetailError{id, errors.New("缺少作品详情")}, id},
		{"作品不存在", douyinDetailError{id, douyinStatusError(http.StatusNotFound)}, ""},
		{"需要登录", douyinDetailError{id, douyinStatusError(http.StatusUnauthorized)}, ""},
		{"请求限流", douyinDetailError{id, douyinStatusError(http.StatusTooManyRequests)}, ""},
		{"网络错误", douyinDetailError{id, douyinStatusError(http.StatusBadGateway)}, ""},
		{"短链未确认作品", douyinStatusError(http.StatusForbidden), ""},
		{"解析成功", nil, ""},
	} {
		t.Run(tc.name, func(t *testing.T) {
			if got := douyinBrowserFallbackID(tc.err); got != tc.want {
				t.Fatalf("作品 ID = %q，期望 %q", got, tc.want)
			}
		})
	}
}

func TestDouyinFrameDataURL(t *testing.T) {
	const jpegMarkers = "/9j/2Q=="
	if got := douyinFrameDataURL(jpegMarkers); got != "data:image/jpeg;base64,"+jpegMarkers {
		t.Fatalf("没有保留 JPEG 数据：%q", got)
	}
	oversized := make([]byte, 96<<10)
	oversized[0], oversized[1], oversized[len(oversized)-2], oversized[len(oversized)-1] = 0xff, 0xd8, 0xff, 0xd9
	for _, data := range []string{"", "%%%?", "eHl6eg==", "/9j//w==", base64.StdEncoding.EncodeToString(oversized)} {
		if got := douyinFrameDataURL(data); got != "" {
			t.Fatal("接受了非 JPEG 或超出限制的图像数据")
		}
	}
}

func TestDouyinBrowserInfo(t *testing.T) {
	const (
		id    = "123456"
		page  = "https://www.douyin.com/video/" + id
		input = "https://v.douyin.com/abc/"
		cdn   = "https://v11-weba.douyinvod.com/video/tos/sample/?signature=x%2Fy&expires=123"
	)
	player := douyinPlayerSnapshot{
		Page: page, Title: "视频标题 - 抖音", Width: 576, Height: 1024, Duration: 10.25,
		Sources: []string{
			"blob:https://www.douyin.com/stream",
			"https://www.douyin.com/aweme/v1/play/?id=123456",
			"https://lf-douyin-pc-web.douyinstatic.com/header.mp4",
			"https://douyinvod.com.example.com/video/tos/sample.mp4",
			cdn,
			"https://v26-web.douyinvod.com/video/tos/another",
		},
		Thumbnail: "https://img.example.com/cover.jpg",
	}
	got := douyinBrowserInfo(input, id, player)
	if got == nil || got.ID != id || got.WebpageURL != input || got.DirectURL != cdn ||
		got.Title != "视频标题" || got.Thumbnail != player.Thumbnail || got.Duration != player.Duration ||
		len(got.Formats) != 1 || got.Formats[0].Width != 576 || got.Formats[0].Height != 1024 {
		t.Fatalf("未保留作品信息、首条有效 CDN 地址及其签名：%+v", got)
	}

	for _, wrongPage := range []string{
		"https://www.douyin.com/video/654321", "https://www.douyin.com/",
		"https://www.douyin.com.example.com/video/" + id, "http://www.douyin.com/video/" + id, "%",
	} {
		wrong := player
		wrong.Page = wrongPage
		if info := douyinBrowserInfo(input, id, wrong); info != nil {
			t.Errorf("错误页面 %s 却返回了媒体", wrongPage)
		}
	}
	if got := douyinBrowserInfo(input, "", player); got != nil {
		t.Error("没有确认作品 ID 却返回了媒体")
	}
	player.Sources = player.Sources[:4]
	if got := douyinBrowserInfo(input, id, player); got != nil {
		t.Error("没有有效 CDN 地址却返回了媒体")
	}
	player.Sources, player.Title, player.Thumbnail = []string{cdn}, "抖音", "javascript:alert(1)"
	if got := douyinBrowserInfo(input, id, player); got == nil || got.Title != "抖音视频 "+id || got.Thumbnail != "" {
		t.Fatalf("通用标题或无效封面处理不正确：%+v", got)
	}
	player.Frame = "/9j/2Q=="
	if got := douyinBrowserInfo(input, id, player); got == nil || got.Thumbnail != "data:image/jpeg;base64,"+player.Frame {
		t.Fatal("没有使用合法的视频帧作为封面")
	}
	player.Thumbnail = "https://img.example.com/cover.jpg"
	if got := douyinBrowserInfo(input, id, player); got == nil || got.Thumbnail != player.Thumbnail {
		t.Fatal("不应覆盖站点已经提供的封面")
	}
	player.Challenge = true
	if got := douyinBrowserInfo(input, id, player); got != nil {
		t.Fatal("验证页不应返回解析结果，即使还残留媒体地址和封面")
	}
}

func TestDouyinBrowserPage(t *testing.T) {
	const id = "123456"
	if got := douyinBrowserPage("http://v.douyin.com/abc/?s=A%2Fb", id); got != "https://v.douyin.com/abc/?s=A%2Fb" {
		t.Fatalf("没有原样保留短链参数：%q", got)
	}
	for _, input := range []string{"https://www.iesdouyin.com/share/video/123456/", "https://v.douyin.com.example.org/abc"} {
		if got := douyinBrowserPage(input, id); got != "https://www.douyin.com/video/123456" {
			t.Errorf("应使用已验证的作品 ID：%q", got)
		}
	}
}

func TestDouyinDebugEndpoint(t *testing.T) {
	const path = "/devtools/browser/123-abc"
	if got := douyinDebugEndpoint("45555\r\n" + path + "\r\n"); got != "ws://127.0.0.1:45555"+path {
		t.Fatalf("调试地址 = %q", got)
	}
	for _, input := range []string{
		"45555", "0\n" + path, "65536\n" + path, "external:45555\n" + path,
		"45555\nhttps://example.com", "45555\n/devtools/browser/", "45555\n" + path + "?evil",
	} {
		if got := douyinDebugEndpoint(input); got != "" {
			t.Errorf("接受了无效调试地址：%q", input)
		}
	}
}

func TestChromiumProxy(t *testing.T) {
	for _, tc := range []struct {
		input, want string
		ok          bool
	}{
		{"", "", true},
		{"http://127.0.0.1:8888", "http://127.0.0.1:8888", true},
		{"socks5://[::1]:1080/", "socks5://[::1]:1080", true},
		{"ftp://example.com", "", false},
		{"http://user:pass@example.com:8888", "", false},
		{"http://example.com/extra", "", false},
		{"http://example.com/?query=x", "", false},
		{"http://example.com/#fragment", "", false},
		{"http://", "", false},
	} {
		if got, ok := chromiumProxy(tc.input); got != tc.want || ok != tc.ok {
			t.Errorf("代理 %q = (%q, %v)，期望 (%q, %v)", tc.input, got, ok, tc.want, tc.ok)
		}
	}
}
