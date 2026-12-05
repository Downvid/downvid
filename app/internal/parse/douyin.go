package parse

import (
	"crypto/sha256"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"path"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"time"
)

// IsDouyin 报告是否是抖音链接。
func IsDouyin(u string) bool {
	parsed, err := url.Parse(u)
	if err != nil || (parsed.Scheme != "https" && parsed.Scheme != "http") || parsed.User != nil {
		return false
	}
	host := strings.ToLower(parsed.Hostname())
	return host == "douyin.com" || strings.HasSuffix(host, ".douyin.com") ||
		host == "iesdouyin.com" || strings.HasSuffix(host, ".iesdouyin.com")
}

var douyinVideoIDRegexp = regexp.MustCompile(`^/(?:share/)?video/(\d+)/?$`)

func douyinVideoID(u *url.URL) string {
	if !IsDouyin(u.String()) {
		return ""
	}
	if m := douyinVideoIDRegexp.FindStringSubmatch(u.Path); len(m) > 1 {
		return m[1]
	}
	return ""
}

// douyinMediaURL 只接受抖音视频 CDN 的文件地址，不把分享页或播放列表当成 MP4。
func douyinMediaURL(u *url.URL) bool {
	host := strings.ToLower(u.Hostname())
	p := strings.TrimSuffix(strings.ToLower(u.Path), "/")
	ext := path.Ext(p)
	_, object, tos := strings.Cut(p, "/video/tos/")
	return u.Scheme == "https" && u.User == nil && u.Port() == "" &&
		(host == "douyinvod.com" || strings.HasSuffix(host, ".douyinvod.com")) &&
		(ext == ".mp4" || (ext == "" && tos && object != ""))
}

// ParseDouyinMediaURL 识别用户已经取得的媒体直链，不请求详情接口，也不读取 Cookie。
// 非媒体直链返回 nil，调用方可以继续使用正常的站点解析。
func ParseDouyinMediaURL(rawURL string) *VideoInfo {
	u, err := url.Parse(rawURL)
	if err != nil || !douyinMediaURL(u) {
		return nil
	}
	// URL 的签名会轮换；文件名不含查询参数，也不直接暴露 CDN 路径。
	sum := sha256.Sum256([]byte(u.EscapedPath()))
	id := fmt.Sprintf("%x", sum[:6])
	return &VideoInfo{
		ID:         id,
		Title:      "抖音视频 " + id,
		WebpageURL: rawURL,
		DirectURL:  rawURL,
		Formats:    []Format{{FormatID: "direct", Quality: "原始画质", Ext: "mp4", HasAudio: true}},
	}
}

type douyinBitRateItem struct {
	GearName string `json:"gear_name"`
	Height   int    `json:"height"`
	Width    int    `json:"width"`
	FPS      int    `json:"fps"`
	DataSize int64  `json:"data_size"`
	PlayAddr struct {
		URLList []string `json:"url_list"`
		Height  int      `json:"height"`
		Width   int      `json:"width"`
	} `json:"play_addr"`
}

type douyinDetailResponse struct {
	AwemeDetail *struct {
		AwemeID string `json:"aweme_id"`
		Desc    string `json:"desc"`
		Author  struct {
			Nickname string `json:"nickname"`
		} `json:"author"`
		Video struct {
			Duration int64 `json:"duration"` // 毫秒
			Cover    struct {
				URLList []string `json:"url_list"`
			} `json:"cover"`
			DynamicCover struct {
				URLList []string `json:"url_list"`
			} `json:"dynamic_cover"`
			BitRate  []douyinBitRateItem `json:"bit_rate"`
			PlayAddr struct {
				URLList  []string `json:"url_list"`
				Height   int      `json:"height"`
				Width    int      `json:"width"`
				DataSize int64    `json:"data_size"`
			} `json:"play_addr"`
		} `json:"video"`
	} `json:"aweme_detail"`
}

func newHTTPClient(proxyStr string, timeout time.Duration) *http.Client {
	transport := &http.Transport{
		Proxy:               http.ProxyFromEnvironment,
		DisableKeepAlives:   false,
		MaxIdleConns:        10,
		IdleConnTimeout:     30 * time.Second,
		TLSHandshakeTimeout: 10 * time.Second,
	}
	if proxyStr != "" {
		if u, err := url.Parse(proxyStr); err == nil {
			transport.Proxy = http.ProxyURL(u)
		}
	}
	if timeout <= 0 {
		timeout = 15 * time.Second
	}
	return &http.Client{
		Transport: transport,
		Timeout:   timeout,
	}
}

// errDouyinDeadLink 仅用于短链明确返回 404 或 410；跳到首页不足以断言作品已失效。
var errDouyinDeadLink = errors.New(
	"[[parse-error:not-found]]抖音短链已失效或视频不存在，请从 App 重新复制分享链接")

// errDouyinNeedsCookie 是同一个跳转结果，但**这次没带任何 Cookie**。
//
// 实测：匿名请求访问短链，抖音一律 302 到站点首页；浏览器里带着登录态点同一
// 条链接却能落到 /video/<id>。所以无 Cookie 时报「可能失效、也可能需要登录」，
// 别把缺登录态说成链接坏了。
var errDouyinNeedsCookie = errors.New(
	"[[parse-error:authentication]]抖音把该短链重定向到了站点首页：链接可能已失效，也可能需要登录 Cookie。" +
		"请先在浏览器里确认能打开，再到「设置 → Cookie」配置登录信息后重试")

// ParseDouyinAPI 用直接 HTTP API 快速解析抖音视频（耗时约 200ms）。
func ParseDouyinAPI(rawURL string, cookiesFile string, proxyStr string) (*VideoInfo, error) {
	client := newHTTPClient(proxyStr, 15*time.Second)
	return parseDouyinAPI(client, rawURL, cookiesFile)
}

func parseDouyinAPI(client *http.Client, rawURL, cookiesFile string) (*VideoInfo, error) {
	original, err := url.Parse(rawURL)
	if err != nil || !IsDouyin(rawURL) {
		return nil, platformBlockedError(KindInvalidURL, "抖音", err)
	}
	original.Scheme = "https"
	// 解析 Cookies
	var cookieHeader string
	if cookiesFile != "" {
		cookies := ParseCookiesFile(cookiesFile)
		cookieHeader = BuildCookieHeader(cookies, DouyinCookieDomains)
	}

	// 短链中的 Cookie 只发送给站点本身，不跟随跳转到外站或文件 CDN。
	scoped := *client
	scoped.CheckRedirect = func(req *http.Request, via []*http.Request) error {
		if len(via) >= 10 {
			return errors.New("抖音跳转次数过多")
		}
		if req.URL.Scheme != "https" || !IsDouyin(req.URL.String()) {
			return http.ErrUseLastResponse
		}
		return nil
	}
	videoID := douyinVideoID(original)
	if videoID == "" {
		if !strings.EqualFold(original.Hostname(), "v.douyin.com") || original.Path == "" || original.Path == "/" {
			return nil, platformBlockedError(KindUnsupportedURL, "抖音", nil)
		}
		resp, err := scoped.Do(douyinRequest(original, cookieHeader))
		if err != nil {
			return nil, platformBlockedError(KindNetwork, "抖音", err)
		}
		resp.Body.Close()
		if resp.StatusCode >= 300 && resp.StatusCode < 400 {
			// 如果平台直接给出了视频文件，保留它的签名查询串走直连。
			if target, err := resp.Location(); err == nil {
				if info := ParseDouyinMediaURL(target.String()); info != nil {
					info.WebpageURL = rawURL
					return info, nil
				}
			}
			return nil, platformBlockedError(KindPlatformBlocked, "抖音", nil)
		}
		if resp.StatusCode == http.StatusNotFound || resp.StatusCode == http.StatusGone {
			return nil, errDouyinDeadLink
		}
		if resp.StatusCode != http.StatusOK {
			return nil, douyinStatusError(resp.StatusCode)
		}
		if resp.Request != nil {
			videoID = douyinVideoID(resp.Request.URL)
		}
		if videoID == "" {
			if cookieHeader == "" {
				return nil, errDouyinNeedsCookie
			}
			// 跳到首页不是 404；有 Cookie 也可能被验证挡住。
			return nil, platformBlockedError(KindPlatformBlocked, "抖音", nil)
		}
	}

	info, err := fetchDouyinDetail(&scoped, videoID, rawURL, cookieHeader)
	if err != nil {
		return nil, douyinDetailError{id: videoID, error: err}
	}
	return info, nil
}

// douyinDetailError 保留已经从站内路径确认的作品 ID，不把它拼进错误文案。
type douyinDetailError struct {
	id string
	error
}

func (e douyinDetailError) Unwrap() error { return e.error }

func fetchDouyinDetail(client *http.Client, videoID, rawURL, cookieHeader string) (*VideoInfo, error) {
	apiURL := &url.URL{Scheme: "https", Host: "www.douyin.com", Path: "/aweme/v1/web/aweme/detail/",
		RawQuery: "aweme_id=" + videoID + "&aid=6383&channel=channel_pc_web&detail_list=1"}
	req := douyinRequest(apiURL, cookieHeader)
	req.Header.Set("Referer", "https://www.douyin.com/")
	req.Header.Set("Accept", "application/json")
	req.Header.Set("Accept-Language", "zh-CN,zh;q=0.9")
	resp, err := client.Do(req)
	if err != nil {
		return nil, platformBlockedError(KindNetwork, "抖音", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, douyinStatusError(resp.StatusCode)
	}

	const maxDetailBytes = 4 << 20
	body, err := io.ReadAll(io.LimitReader(resp.Body, maxDetailBytes+1))
	if err != nil {
		return nil, platformBlockedError(KindNetwork, "抖音", err)
	}
	if len(body) > maxDetailBytes {
		return nil, errors.New("抖音详情响应超过大小上限")
	}

	var data douyinDetailResponse
	if err := json.Unmarshal(body, &data); err != nil {
		return nil, fmt.Errorf("解析抖音 API 响应失败：%w", err)
	}
	if data.AwemeDetail == nil {
		return nil, errors.New("抖音 API 返回未包含 aweme_detail")
	}

	detail := data.AwemeDetail
	v := detail.Video
	durationSec := float64(v.Duration) / 1000

	formats, directURL := buildDouyinFormats(v.BitRate, v.Duration, v.PlayAddr.URLList, v.PlayAddr.Height, v.PlayAddr.Width, v.PlayAddr.DataSize)
	if len(formats) == 0 {
		return nil, errors.New("未能解析出可用的抖音播放格式")
	}

	thumb := ""
	if len(v.Cover.URLList) > 0 {
		thumb = v.Cover.URLList[0]
	} else if len(v.DynamicCover.URLList) > 0 {
		thumb = v.DynamicCover.URLList[0]
	}

	title := detail.Desc
	if title == "" {
		title = "抖音视频"
	}

	return &VideoInfo{
		ID:          detail.AwemeID,
		Title:       title,
		Description: detail.Desc,
		Thumbnail:   thumb,
		Duration:    durationSec,
		Uploader:    detail.Author.Nickname,
		WebpageURL:  rawURL,
		Formats:     formats,
		DirectURL:   directURL,
	}, nil
}

func douyinRequest(target *url.URL, cookieHeader string) *http.Request {
	req := &http.Request{Method: http.MethodGet, URL: target, Header: make(http.Header)}
	req.Header.Set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
	if cookieHeader != "" {
		req.Header.Set("Cookie", cookieHeader)
	}
	return req
}

func douyinStatusError(status int) error {
	kind := KindPlatformBlocked
	switch {
	case status == http.StatusNotFound || status == http.StatusGone:
		kind = KindNotFound
	case status == http.StatusTooManyRequests:
		kind = KindRateLimit
	case status == http.StatusUnauthorized:
		kind = KindAuthentication
	case status >= 500:
		kind = KindNetwork
	}
	return platformBlockedError(kind, "抖音", fmt.Errorf("HTTP %d", status))
}

func firstDouyinPlaybackURL(candidates []string) string {
	var fallback string
	for _, candidate := range candidates {
		u, err := url.Parse(candidate)
		if err != nil || u.Hostname() == "" || u.User != nil || (u.Scheme != "http" && u.Scheme != "https") {
			continue
		}
		// 详情有时同时给中转播放地址和真正的 CDN 文件。优先使用已有文件地址。
		if douyinMediaURL(u) {
			return candidate
		}
		if fallback == "" {
			fallback = candidate
		}
	}
	return fallback
}

func buildDouyinFormats(
	bitRate []douyinBitRateItem,
	durationMs int64,
	fallbackURLs []string,
	fallbackHeight, fallbackWidth int,
	fallbackDataSize int64,
) ([]Format, string) {
	gearMap := map[string]string{
		"超清": "1080P",
		"高清": "720P",
		"标清": "480P",
		"流畅": "360P",
		"4K": "2160P",
		"2K": "1440P",
	}

	qualityMap := make(map[string]struct {
		format Format
		url    string
	})

	digitReg := regexp.MustCompile(`(\d+)`)

	for idx, br := range bitRate {
		playURL := firstDouyinPlaybackURL(br.PlayAddr.URLList)
		if playURL == "" {
			continue
		}
		quality := "默认"
		qualityKey := "default"
		height := br.Height
		if height <= 0 {
			height = br.PlayAddr.Height
		}

		if height > 0 {
			quality = fmt.Sprintf("%dP", height)
			qualityKey = strconv.Itoa(height)
		} else if br.GearName != "" {
			if m := digitReg.FindStringSubmatch(br.GearName); len(m) > 1 {
				quality = m[1] + "P"
				qualityKey = m[1]
				height, _ = strconv.Atoi(m[1])
			} else if mapped, ok := gearMap[br.GearName]; ok {
				quality = mapped
				qualityKey = br.GearName
			} else {
				quality = br.GearName
				qualityKey = br.GearName
			}
		}

		filesize := br.DataSize
		if filesize <= 0 && durationMs > 0 {
			filesize = EstimateFileSize(height, durationMs)
		}

		width := br.Width
		if width <= 0 {
			width = br.PlayAddr.Width
		}
		fps := br.FPS
		if fps <= 0 {
			fps = 30
		}

		existing, exists := qualityMap[qualityKey]
		if !exists || filesize > existing.format.Filesize {
			qualityMap[qualityKey] = struct {
				format Format
				url    string
			}{
				format: Format{
					FormatID: fmt.Sprintf("hd_%d", idx),
					Quality:  quality,
					Ext:      "mp4",
					Filesize: filesize,
					Width:    width,
					Height:   height,
					FPS:      fps,
					HasAudio: true,
				},
				url: playURL,
			}
		}
	}

	var results []struct {
		format Format
		url    string
	}
	for _, item := range qualityMap {
		results = append(results, item)
	}

	sort.Slice(results, func(i, j int) bool {
		return results[i].format.Height > results[j].format.Height
	})

	if fallbackURL := firstDouyinPlaybackURL(fallbackURLs); len(results) == 0 && fallbackURL != "" {
		fs := fallbackDataSize
		if fs <= 0 && durationMs > 0 {
			fs = EstimateFileSize(fallbackHeight, durationMs)
		}
		results = append(results, struct {
			format Format
			url    string
		}{
			format: Format{
				FormatID: "normal",
				Quality:  "默认",
				Ext:      "mp4",
				Filesize: fs,
				Width:    fallbackWidth,
				Height:   fallbackHeight,
				FPS:      30,
				HasAudio: true,
			},
			url: fallbackURL,
		})
	}

	formats := make([]Format, len(results))
	directURL := ""
	for i, r := range results {
		formats[i] = r.format
		if i == 0 {
			directURL = r.url
		}
	}

	return formats, directURL
}
