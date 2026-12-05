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

// douyinBrowserEligible 判断这次失败是否值得用真实浏览器再试一次。
//
// 与 douyinBrowserFallbackID 的区别：那个要求**已经拿到作品 ID**，
// 所以「短链没能跳转到作品页」（没有 Cookie 时抖音把 v.douyin.com 的短链
// 直接重定向到首页）永远轮不到浏览器兜底——用户看到的是
// 「可能已失效、也可能需要登录 Cookie」，而他其实只是没配 Cookie。
//
// 这里放宽到「只要不是明确的无效链接，就用浏览器打开用户给的那条 URL」：
// 浏览器自己会跟随短链跳转、执行站点脚本，再从最终页面的播放器取地址。
// 无效链接/不支持的站点仍直接返回，避免白开一个浏览器。
func douyinBrowserEligible(err error) bool {
	if err == nil {
		return false
	}
	var diagnosed wrappedError
	if errors.As(err, &diagnosed) {
		switch ClassifyParseError(diagnosed.Error()) {
		case KindInvalidURL, KindUnsupportedURL, KindNotFound:
			return false
		}
		return true
	}
	if errors.Is(err, errDouyinDeadLink) {
		return false
	}
	// 需要登录 / 被签名拦截 / 网络抖动：都值得让真实浏览器试一次
	return true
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
	page := douyinBrowserPage(opts.URL, id)
	b, reused, err := acquireDouyinBrowser(ctx, path, proxy, page)
	if err != nil {
		return nil
	}
	// 出问题时销毁实例：一个卡在验证码里的浏览器复用下去只会一直失败。
	keep := true
	defer func() { releaseDouyinBrowser(b, keep) }()

	if reused {
		if err := b.navigate(ctx, page); err != nil {
			keep = false
			return nil
		}
	}
	if _, err := b.session(ctx); err != nil {
		keep = false
		return nil
	}

	tick := time.NewTicker(350 * time.Millisecond)
	defer tick.Stop()
	var best *VideoInfo
	var previewUntil time.Time
	// 不知道作品 ID（短链）时，页面上一直没有播放器就意味着这条链接
	// 跳不回作品页。别把 20 秒全耗掉，8 秒就放弃并回落到原来的错误提示。
	unknownIDDeadline := time.Time{}
	if id == "" {
		unknownIDDeadline = time.Now().Add(8 * time.Second)
	}
	failures := 0
	for ctx.Err() == nil {
		sid, err := b.session(ctx)
		if err != nil {
			failures++
			if failures > 8 {
				keep = false
				return nil
			}
			time.Sleep(150 * time.Millisecond)
			continue
		}
		var result struct {
			Result struct{ Value douyinPlayerSnapshot }
		}
		if b.call(ctx, sid, "Runtime.evaluate", map[string]any{
			"expression": douyinPlayerExpression, "returnByValue": true,
		}, &result) != nil {
			// 刚导航完执行上下文会被销毁：重新附加再试，不要当成失败直接退出
			// （否则复用浏览器时第二次解析必然空手而归）。
			b.resetSession()
			failures++
			if failures > 12 {
				break
			}
			time.Sleep(150 * time.Millisecond)
			continue
		}
		failures = 0
		snapshot := result.Result.Value
		if snapshot.Challenge {
			keep = false
			return nil
		}
		// 短链进来时没有已知 ID：由浏览器自己跳转后的地址反推。
		// 这也是「用户粘贴的分享短链能不能解析」的关键一步。
		if id == "" {
			if u, err := url.Parse(snapshot.Page); err == nil {
				id = douyinVideoID(u)
			}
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
		if !unknownIDDeadline.IsZero() && time.Now().After(unknownIDDeadline) {
			return nil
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
	if u, err := url.Parse(input); err == nil && IsDouyin(input) &&
		(strings.EqualFold(u.Hostname(), "v.douyin.com") || id == "") {
		// 从原链接打开：短链由站点自行跳转；没有作品 ID 时也只能这样试。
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
	if player.Challenge || err != nil || u.Scheme != "https" {
		return nil
	}
	pageID := douyinVideoID(u)
	if id == "" {
		// 短链解析：以浏览器最终落地的作品页为准
		id = pageID
	}
	if id == "" || pageID != id {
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

	mu      sync.Mutex
	sid     string // 已附加的页面会话，复用同一进程时不必每次重新附加
	pageURL string
}

// 已附加的页面会话；没有时返回空串。
func (b *douyinBrowser) session(ctx context.Context) (string, error) {
	b.mu.Lock()
	if b.sid != "" {
		sid := b.sid
		b.mu.Unlock()
		return sid, nil
	}
	b.mu.Unlock()

	var targets struct {
		TargetInfos []struct{ TargetID, Type string }
	}
	if err := b.call(ctx, "", "Target.getTargets", nil, &targets); err != nil {
		return "", err
	}
	for _, target := range targets.TargetInfos {
		if target.Type != "page" {
			continue
		}
		var attached struct{ SessionID string }
		if err := b.call(ctx, "", "Target.attachToTarget", map[string]any{
			"targetId": target.TargetID, "flatten": true,
		}, &attached); err != nil || attached.SessionID == "" {
			return "", errors.New("无法附加到页面")
		}
		b.mu.Lock()
		b.sid = attached.SessionID
		b.mu.Unlock()
		return attached.SessionID, nil
	}
	return "", errors.New("没有可用的页面")
}

// navigate 让复用的浏览器切到新地址。首屏由启动参数加载，后续解析走这里。
func (b *douyinBrowser) navigate(ctx context.Context, target string) error {
	sid, err := b.session(ctx)
	if err != nil {
		return err
	}
	b.mu.Lock()
	same := b.pageURL == target
	b.pageURL = target
	b.mu.Unlock()
	if same {
		return nil
	}
	return b.call(ctx, sid, "Page.navigate", map[string]any{"url": target}, nil)
}

// resetSession 丢掉已附加的会话。
//
// 页面导航会销毁旧的执行上下文，之后 Runtime.evaluate 会报
// 「Cannot find context」——那不是失败，只是要重新附加。
func (b *douyinBrowser) resetSession() {
	b.mu.Lock()
	b.sid = ""
	b.mu.Unlock()
}

func (b *douyinBrowser) alive() bool {
	select {
	case <-b.done:
		return false
	default:
		return true
	}
}

// douyinBrowserIdle 是复用浏览器的空闲上限。
//
// 抖音解析必须由真实浏览器执行站点脚本（详情接口需要 a_bogus 签名，
// 裸 HTTP 一律 403）。每次冷启动 Chrome 要 4~5 秒，用户连点两条链接就会
// 明显感觉到慢。保留一个空闲实例，把「第二次解析」压到 1 秒级。
var douyinBrowserIdle = 3 * time.Minute

var (
	douyinPoolMu    sync.Mutex
	douyinPoolInst  *douyinBrowser
	douyinPoolProxy string
	douyinPoolTimer *time.Timer
)

// acquireDouyinBrowser 取得可复用的实例；没有则新建。
func acquireDouyinBrowser(ctx context.Context, executable, proxy, page string) (*douyinBrowser, bool, error) {
	douyinPoolMu.Lock()
	if b := douyinPoolInst; b != nil && b.alive() && douyinPoolProxy == proxy {
		if douyinPoolTimer != nil {
			douyinPoolTimer.Stop()
		}
		douyinPoolMu.Unlock()
		return b, true, nil
	}
	if b := douyinPoolInst; b != nil {
		go b.close()
		douyinPoolInst = nil
	}
	douyinPoolMu.Unlock()

	b, err := startDouyinBrowser(ctx, executable, proxy, page)
	if err != nil {
		return nil, false, err
	}
	b.mu.Lock()
	b.pageURL = page
	b.mu.Unlock()

	douyinPoolMu.Lock()
	douyinPoolInst = b
	douyinPoolProxy = proxy
	douyinPoolMu.Unlock()
	return b, false, nil
}

// releaseDouyinBrowser 归还实例：健康就留着复用，出过问题（验证码/异常）就销毁。
func releaseDouyinBrowser(b *douyinBrowser, keep bool) {
	if keep && b.alive() {
		douyinPoolMu.Lock()
		if douyinPoolInst == b {
			if douyinPoolTimer != nil {
				douyinPoolTimer.Stop()
			}
			douyinPoolTimer = time.AfterFunc(douyinBrowserIdle, func() {
				douyinPoolMu.Lock()
				inst := douyinPoolInst
				douyinPoolInst = nil
				douyinPoolMu.Unlock()
				if inst != nil {
					inst.close()
				}
			})
		}
		douyinPoolMu.Unlock()
		return
	}
	douyinPoolMu.Lock()
	if douyinPoolInst == b {
		douyinPoolInst = nil
	}
	douyinPoolMu.Unlock()
	b.close()
}

func startDouyinBrowser(ctx context.Context, executable, proxy, page string) (*douyinBrowser, error) {
	dir, err := os.MkdirTemp("", "downvid-douyin-")
	if err != nil {
		return nil, err
	}
	args := []string{
		"--headless=new", "--mute-audio", "--no-first-run", "--no-default-browser-check",
		"--disable-background-mode", "--disable-background-networking", "--disable-extensions",
		// 关掉与解析无关的后台服务（同步、翻译、默认应用）：它们会在页面加载
		// 之后继续占网络与 CPU，实测拖慢播放器出首帧。
		"--disable-dev-shm-usage", "--disable-sync", "--disable-translate", "--disable-default-apps",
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
			// dst 为 nil 表示调用方不关心返回值（如 Page.navigate）。
			// 直接 Unmarshal 到 nil 会得到 "json: Unmarshal(nil)"，
			// 把一次成功的导航误报成失败。
			if dst == nil || len(resp.Result) == 0 {
				return nil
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

// CloseDouyinBrowser 关闭复用的浏览器实例（应用退出时调用）。
//
// 不关的话，Chrome 会作为孤儿进程继续活到空闲超时，
// 用户在活动监视器里看到多出来的 "Google Chrome (Headless)" 会以为是异常。
func CloseDouyinBrowser() {
	douyinPoolMu.Lock()
	b := douyinPoolInst
	douyinPoolInst = nil
	if douyinPoolTimer != nil {
		douyinPoolTimer.Stop()
		douyinPoolTimer = nil
	}
	douyinPoolMu.Unlock()
	if b != nil {
		b.close()
	}
}
