package parse

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"net"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/gorilla/websocket"
)

const douyinBrowserTimeout = 20 * time.Second

// 同时只启动一个临时浏览器，避免连续点击重试时堆积进程。
var douyinBrowserMu sync.Mutex

func douyinBrowserFallbackID(err error) string {
	var detail douyinDetailError
	if !errors.As(err, &detail) {
		return ""
	}
	var diagnosed wrappedError
	if errors.As(detail.error, &diagnosed) && ClassifyParseError(diagnosed.Error()) != KindPlatformBlocked {
		return ""
	}
	return detail.id
}

func parseDouyinBrowser(opts ParseOptions, id string) *VideoInfo {
	path := chromiumExecutable()
	proxy, proxyOK := chromiumProxy(opts.Proxy)
	if path == "" || !proxyOK || !douyinBrowserMu.TryLock() {
		return nil
	}
	defer douyinBrowserMu.Unlock()

	timeout := douyinBrowserTimeout
	if opts.Timeout > 0 && opts.Timeout < timeout {
		timeout = opts.Timeout
	}
	ctx, cancel := context.WithTimeout(context.Background(), timeout)
	defer cancel()
	b, err := startDouyinBrowser(ctx, path, proxy, douyinBrowserPage(opts.URL, id))
	if err != nil {
		return nil
	}
	defer b.close()

	var targets struct {
		TargetInfos []struct{ TargetID, Type string }
	}
	if b.call(ctx, "", "Target.getTargets", nil, &targets) != nil {
		return nil
	}
	var targetID string
	for _, target := range targets.TargetInfos {
		if target.Type == "page" {
			targetID = target.TargetID
			break
		}
	}
	if targetID == "" {
		return nil
	}
	var attached struct{ SessionID string }
	if b.call(ctx, "", "Target.attachToTarget", map[string]any{"targetId": targetID, "flatten": true}, &attached) != nil || attached.SessionID == "" {
		return nil
	}

	tick := time.NewTicker(350 * time.Millisecond)
	defer tick.Stop()
	var best *VideoInfo
	var previewUntil time.Time
	for ctx.Err() == nil {
		var result struct {
			Result struct{ Value douyinPlayerSnapshot }
		}
		if b.call(ctx, attached.SessionID, "Runtime.evaluate", map[string]any{
			"expression": douyinPlayerExpression, "returnByValue": true,
		}, &result) != nil {
			break
		}
		snapshot := result.Result.Value
		if snapshot.Challenge {
			return nil
		}
		if info := douyinBrowserInfo(opts.URL, id, snapshot); info != nil {
			best = info
			if previewUntil.IsZero() {
				// 先保住能下载的直链，最多再等两秒让播放器解码，不要求一定有封面。
				previewUntil = time.Now().Add(2 * time.Second)
			}
			if info.Duration > 0 {
				return info
			}
		}
		if !previewUntil.IsZero() && time.Now().After(previewUntil) {
			break
		}
		select {
		case <-ctx.Done():
			return best
		case <-tick.C:
		}
	}
	return best
}

func douyinBrowserPage(input, id string) string {
	if u, err := url.Parse(input); err == nil && IsDouyin(input) && strings.EqualFold(u.Hostname(), "v.douyin.com") {
		// 从原短链打开，让站点自行完成同一条分享跳转。
		u.Scheme = "https"
		return u.String()
	}
	return "https://www.douyin.com/video/" + id
}

// 只读取作品区域内的播放器，不把导航栏宣传片或推荐视频当作目标作品。
const douyinPlayerExpression = `(() => {
	const challenge = Array.from(document.querySelectorAll(
		'#captcha_container,#tiktok-verify-ele,[id*="captcha-verify"],iframe[src*="captcha"],iframe[src*="verifycenter"]'
	)).some(el => {
		const rect = el.getBoundingClientRect(), style = getComputedStyle(el);
		return rect.width > 0 && rect.height > 0 && style.visibility !== 'hidden' && style.display !== 'none';
	});
	if (challenge) return { challenge: true };
	const root = document.querySelector('#video-detail,[data-e2e="video-detail"]');
	const player = root?.querySelector('#player-container,[data-e2e="player-container"]');
	const video = (player ?? root)?.querySelector('video');
	if (!video) return {};
	const thumbnail = video.poster || document.querySelector('meta[property="og:image"]')?.content || '';
	let frame = '';
	if (!thumbnail && video.readyState >= 2 && video.videoWidth > 0 && video.videoHeight > 0) {
		// Canvas 只从解码的视频取像素，不包含网页、控制栏或验证弹窗。
		// CDN 没授权跨域读取像素时让浏览器拒绝，不换地址、不重载视频。
		try {
			const canvas = document.createElement('canvas');
			const scale = Math.min(1, 320 / Math.max(video.videoWidth, video.videoHeight));
			canvas.width = Math.max(1, Math.round(video.videoWidth * scale));
			canvas.height = Math.max(1, Math.round(video.videoHeight * scale));
			canvas.getContext('2d').drawImage(video, 0, 0, canvas.width, canvas.height);
			const jpeg = canvas.toDataURL('image/jpeg', 0.65);
			if (jpeg.startsWith('data:image/jpeg;base64,')) frame = jpeg.slice(23);
		} catch {}
	}
	return {
		page: location.href,
		title: document.querySelector('meta[property="og:title"]')?.content || document.title,
		thumbnail,
		duration: Number.isFinite(video.duration) ? video.duration : 0,
		width: video.videoWidth,
		height: video.videoHeight,
		sources: [video.currentSrc || video.src, ...Array.from(video.querySelectorAll('source[src]'), source => source.src)],
		frame
	};
})()`

type douyinPlayerSnapshot struct {
	Page      string   `json:"page"`
	Title     string   `json:"title"`
	Thumbnail string   `json:"thumbnail"`
	Duration  float64  `json:"duration"`
	Width     int      `json:"width"`
	Height    int      `json:"height"`
	Sources   []string `json:"sources"`
	Frame     string   `json:"frame"`
	Challenge bool     `json:"challenge"`
}

func douyinFrameDataURL(data string) string {
	if data == "" || len(data) > 96<<10 {
		return ""
	}
	jpeg, err := base64.StdEncoding.DecodeString(data)
	if err != nil || len(jpeg) < 4 || jpeg[0] != 0xff || jpeg[1] != 0xd8 ||
		jpeg[len(jpeg)-2] != 0xff || jpeg[len(jpeg)-1] != 0xd9 {
		return ""
	}
	return "data:image/jpeg;base64," + data
}

func douyinBrowserInfo(inputURL, id string, player douyinPlayerSnapshot) *VideoInfo {
	u, err := url.Parse(player.Page)
	if player.Challenge || id == "" || err != nil || u.Scheme != "https" || douyinVideoID(u) != id {
		return nil
	}
	for _, src := range player.Sources {
		info := ParseDouyinMediaURL(src)
		if info == nil {
			continue
		}
		info.ID, info.WebpageURL = id, inputURL
		info.Title = "抖音视频 " + id
		if title := strings.TrimSpace(strings.TrimSuffix(player.Title, " - 抖音")); title != "" && title != "抖音" {
			info.Title = title
		}
		if thumb, err := url.Parse(player.Thumbnail); err == nil && thumb.Scheme == "https" && thumb.Hostname() != "" && thumb.User == nil {
			info.Thumbnail = player.Thumbnail
		} else {
			info.Thumbnail = douyinFrameDataURL(player.Frame)
		}
		info.Duration = player.Duration
		info.Formats[0].Width, info.Formats[0].Height = player.Width, player.Height
		return info
	}
	return nil
}

func chromiumExecutable() string {
	var paths []string
	home, _ := os.UserHomeDir()
	switch runtime.GOOS {
	case "darwin":
		for _, dir := range []string{"/Applications", filepath.Join(home, "Applications")} {
			for _, name := range []string{"Google Chrome", "Microsoft Edge", "Chromium"} {
				paths = append(paths, filepath.Join(dir, name+".app", "Contents", "MacOS", name))
			}
		}
	case "windows":
		for _, key := range []string{"ProgramFiles", "ProgramFiles(x86)", "LocalAppData"} {
			if dir := os.Getenv(key); dir != "" {
				paths = append(paths, filepath.Join(dir, "Google", "Chrome", "Application", "chrome.exe"),
					filepath.Join(dir, "Microsoft", "Edge", "Application", "msedge.exe"))
			}
		}
	}
	paths = append(paths, "google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge")
	for _, path := range paths {
		if executable, err := exec.LookPath(path); err == nil {
			return executable
		}
	}
	return ""
}

// 浏览器无法直接使用含凭据的代理地址。此时宁可不启用回退，也不绕过代理。
func chromiumProxy(raw string) (string, bool) {
	if raw == "" {
		return "", true
	}
	u, err := url.Parse(raw)
	if err != nil || u.Hostname() == "" || u.User != nil || u.RawQuery != "" ||
		u.Fragment != "" || (u.Path != "" && u.Path != "/") {
		return "", false
	}
	switch u.Scheme {
	case "http", "https", "socks4", "socks5":
		return u.Scheme + "://" + u.Host, true
	default:
		return "", false
	}
}

type douyinBrowser struct {
	dir  string
	cmd  *exec.Cmd
	done chan struct{}
	conn *websocket.Conn
	id   int
}

func startDouyinBrowser(ctx context.Context, executable, proxy, page string) (*douyinBrowser, error) {
	dir, err := os.MkdirTemp("", "downvid-douyin-")
	if err != nil {
		return nil, err
	}
	args := []string{
		"--headless=new", "--mute-audio", "--no-first-run", "--no-default-browser-check",
		"--disable-background-mode", "--disable-background-networking", "--disable-extensions",
		"--remote-debugging-address=127.0.0.1", "--remote-debugging-port=0", "--user-data-dir=" + dir,
	}
	if proxy != "" {
		args = append(args, "--proxy-server="+proxy)
	}
	cmd := exec.Command(executable, append(args, page)...)
	hideWindowParse(cmd)
	if err := cmd.Start(); err != nil {
		_ = os.RemoveAll(dir)
		return nil, err
	}
	b := &douyinBrowser{dir: dir, cmd: cmd, done: make(chan struct{})}
	go func() {
		_ = cmd.Wait()
		close(b.done)
	}()

	tick := time.NewTicker(100 * time.Millisecond)
	defer tick.Stop()
	for {
		if data, err := os.ReadFile(filepath.Join(dir, "DevToolsActivePort")); err == nil {
			if endpoint := douyinDebugEndpoint(string(data)); endpoint != "" {
				dialer := websocket.Dialer{HandshakeTimeout: time.Second}
				conn, _, err := dialer.DialContext(ctx, endpoint, nil)
				if err == nil {
					conn.SetReadLimit(1 << 20)
					b.conn = conn
					return b, nil
				}
			}
		}
		select {
		case <-ctx.Done():
			b.close()
			return nil, ctx.Err()
		case <-b.done:
			b.close()
			return nil, errors.New("临时浏览器提前退出")
		case <-tick.C:
		}
	}
}

func douyinDebugEndpoint(data string) string {
	lines := strings.Split(strings.TrimSpace(data), "\n")
	if len(lines) != 2 {
		return ""
	}
	port := strings.TrimSpace(lines[0])
	n, err := strconv.ParseUint(port, 10, 16)
	path := strings.TrimSpace(lines[1])
	token, ok := strings.CutPrefix(path, "/devtools/browser/")
	if err != nil || n == 0 || !ok || token == "" || strings.IndexFunc(token, func(r rune) bool {
		return !(r >= '0' && r <= '9' || r >= 'a' && r <= 'f' || r == '-')
	}) >= 0 {
		return ""
	}
	return (&url.URL{Scheme: "ws", Host: net.JoinHostPort("127.0.0.1", port), Path: path}).String()
}

func (b *douyinBrowser) call(ctx context.Context, session, method string, params map[string]any, dst any) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	deadline, _ := ctx.Deadline()
	_ = b.conn.SetReadDeadline(deadline)
	_ = b.conn.SetWriteDeadline(deadline)
	b.id++
	msg := map[string]any{"id": b.id, "method": method}
	if params != nil {
		msg["params"] = params
	}
	if session != "" {
		msg["sessionId"] = session
	}
	if err := b.conn.WriteJSON(msg); err != nil {
		return err
	}
	for {
		var resp struct {
			ID     int
			Result json.RawMessage
			Error  json.RawMessage
		}
		if err := b.conn.ReadJSON(&resp); err != nil {
			return err
		}
		if resp.ID == b.id {
			if len(resp.Error) != 0 {
				return errors.New("临时浏览器命令失败")
			}
			return json.Unmarshal(resp.Result, dst)
		}
	}
}

func (b *douyinBrowser) close() {
	if b.conn != nil {
		// 先让本次 Chrome 会话自行关闭所有子进程，再删除临时资料。
		_ = b.conn.SetWriteDeadline(time.Now().Add(time.Second))
		_ = b.conn.WriteJSON(map[string]any{"id": b.id + 1, "method": "Browser.close"})
		_ = b.conn.Close()
	}
	select {
	case <-b.done:
	case <-time.After(time.Second):
		_ = b.cmd.Process.Kill()
		<-b.done
	}
	_ = os.RemoveAll(b.dir)
}
