package parse

import (
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

type douyinTestTransport func(*http.Request) (*http.Response, error)

func (f douyinTestTransport) RoundTrip(r *http.Request) (*http.Response, error) { return f(r) }

func douyinFixtureResponse(r *http.Request, status int, location, body string) *http.Response {
	h := make(http.Header)
	if location != "" {
		h.Set("Location", location)
	}
	return &http.Response{
		Request: r, StatusCode: status, Header: h, Body: io.NopCloser(strings.NewReader(body)),
	}
}

func TestDouyinShortLinkKeepsQueryAndResolvesVideo(t *testing.T) {
	const page = "https://v.douyin.com/example/?key=fixture%2Fvalue"
	const cdn = "https://v26-web.douyinvod.com/video/tos/cn/fixture?key=fixture%2Fvalue"
	var requests []string
	c := &http.Client{Transport: douyinTestTransport(func(r *http.Request) (*http.Response, error) {
		requests = append(requests, r.URL.Hostname()+r.URL.Path)
		switch len(requests) {
		case 1:
			if r.URL.String() != page {
				t.Fatalf("分享链接被改写：%q", r.URL.String())
			}
			return douyinFixtureResponse(r, 302, "https://www.iesdouyin.com/share/video/123/?from=fixture", ""), nil
		case 2:
			return douyinFixtureResponse(r, 200, "", "<html></html>"), nil
		case 3:
			if r.URL.Query().Get("aweme_id") != "123" {
				t.Fatalf("作品 ID 没有从跳转路径读取：%q", r.URL)
			}
			return douyinFixtureResponse(r, 200, "", `{"aweme_detail":{"aweme_id":"123","desc":"测试","video":{"play_addr":{"url_list":["","https://www.douyin.com/aweme/play/?v=1","`+cdn+`"]}}}}`), nil
		default:
			t.Fatal("出现额外请求")
			return nil, nil
		}
	})}
	info, err := parseDouyinAPI(c, page, "")
	if err != nil || info == nil || info.DirectURL != cdn || info.WebpageURL != page || len(requests) != 3 {
		t.Fatalf("没有使用可下载的 CDN 地址：%+v，%v，请求 %v", info, err, requests)
	}
}

func TestDouyinShortLinkStopsBeforeLeavingSite(t *testing.T) {
	cookies := filepath.Join(t.TempDir(), "cookies.txt")
	if err := os.WriteFile(cookies, []byte("# Netscape HTTP Cookie File\n.douyin.com\tTRUE\t/\tTRUE\t0\tsessionid\ttest\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	const cdn = "https://v26-web.douyinvod.com/video/tos/cn/fixture?key=opaque%2Bvalue"
	for _, tc := range []struct {
		name, target string
		useMedia     bool
	}{
		{"视频直链", cdn, true},
		{"无关网站", "https://example.invalid/video/123", false},
		{"不安全跳转", "http://www.douyin.com/video/123", false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			var calls int
			c := &http.Client{Transport: douyinTestTransport(func(r *http.Request) (*http.Response, error) {
				calls++
				if calls != 1 || r.URL.Scheme != "https" || r.Header.Get("Cookie") != "sessionid=test" {
					t.Fatalf("Cookie 未按预期留在站内：请求数 %d，协议 %s", calls, r.URL.Scheme)
				}
				return douyinFixtureResponse(r, 302, tc.target, ""), nil
			})}
			info, err := parseDouyinAPI(c, "http://v.douyin.com/example/", cookies)
			if tc.useMedia {
				if err != nil || info == nil || info.DirectURL != cdn {
					t.Fatalf("直链应交给下载器：%+v，%v", info, err)
				}
			} else if err == nil || ClassifyParseError(err.Error()) != KindPlatformBlocked {
				t.Fatalf("站外跳转应报告平台拦截，实际 %v", err)
			}
			if calls != 1 {
				t.Fatalf("不该发起外站请求，实际 %d 次", calls)
			}
		})
	}
}

func TestDouyinClassifiesByActualResponse(t *testing.T) {
	cookies := filepath.Join(t.TempDir(), "cookies.txt")
	if err := os.WriteFile(cookies, []byte(".douyin.com\tTRUE\t/\tTRUE\t0\tsessionid\ttest\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct {
		name    string
		url     string
		cookies string
		status  int
		want    ErrorKind
	}{
		{"详情 403", "https://www.douyin.com/video/123", "", 403, KindPlatformBlocked},
		{"详情 404", "https://www.douyin.com/video/123", "", 404, KindNotFound},
		{"短链 410", "https://v.douyin.com/example", "", 410, KindNotFound},
		{"限流", "https://www.douyin.com/video/123", "", 429, KindRateLimit},
		{"详情 401", "https://www.douyin.com/video/123", "", 401, KindAuthentication},
		{"网络故障", "https://v.douyin.com/example", cookies, 0, KindNetwork},
		{"匿名跳首页", "https://v.douyin.com/example", "", 302, KindAuthentication},
		{"有 Cookie 跳首页", "https://v.douyin.com/example", cookies, 302, KindPlatformBlocked},
	} {
		t.Run(tc.name, func(t *testing.T) {
			c := &http.Client{Transport: douyinTestTransport(func(r *http.Request) (*http.Response, error) {
				if tc.status == 0 {
					return nil, errors.New("secret-fixture")
				}
				if tc.status == 302 {
					if r.URL.Hostname() == "v.douyin.com" {
						return douyinFixtureResponse(r, 302, "https://www.douyin.com/", ""), nil
					}
					return douyinFixtureResponse(r, 200, "", ""), nil
				}
				return douyinFixtureResponse(r, tc.status, "", "secret-fixture"), nil
			})}
			_, err := parseDouyinAPI(c, tc.url, tc.cookies)
			if err == nil || ClassifyParseError(err.Error()) != tc.want || strings.Contains(err.Error(), "secret-fixture") {
				t.Fatalf("期望脱敏的 %s 诊断，实际 %v", tc.want, err)
			}
		})
	}
}

func TestDouyinExplicitReparseDoesNotReuseExpiredURL(t *testing.T) {
	p := NewParser()
	const page = "https://www.douyin.com/video/123"
	proxy := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusBadGateway)
	}))
	defer proxy.Close()
	p.toCache(page+"|"+proxy.URL, &VideoInfo{DirectURL: "https://old.douyinvod.com/video/tos/cn/expired"})
	info, err := p.Parse(ParseOptions{URL: page, Proxy: proxy.URL})
	if info != nil || err == nil || ClassifyParseError(err.Error()) != KindNetwork {
		t.Fatalf("重新解析应请求平台，而不是返回缓存直链：%+v，%v", info, err)
	}
}
