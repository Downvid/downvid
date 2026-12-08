package update

// 基于 wmlUpdate 的更新发现与下载。
//
// ## 为什么保留自己的安装层
//
// wmlUpdate 的 SDK 能把「发现 → 下载 → 校验 → 安装」整条链路做完，但它的
// directory/file/command 策略都要求**固定的安装路径**；DownVid 可以被用户
// 放在任意目录，macOS 还要替换当前运行中的 .app，Windows 还必须等进程退出后
// 再跑 NSIS。所以这里只把「发现 + 下载 + 校验」交给 wmlUpdate，
// `install.type = external` 让它把校验过的安装包路径交回来，安装仍走
// `install_*.go`（那是三平台真机验证过的路径）。
//
// ## 三条更新源，全部走 static 清单
//
// auto 并行检查 GitHub / Gitee / CNB。三条都是**完整镜像**：各自的 manifest
// 指向自己 Release 的资产，所以任一条都能独立完成检查与下载。旧的
// jsDelivr / gh-proxy / 官网链路已经移除，减少需要同步的中间层。
//
// GitHub 也不再调 api.github.com：清单随发布提交到仓库 raw
// （`website/updates/manifest.github.json`），和 Gitee 同一套格式。这样检查更新
// 不消耗未认证 API 的 60 次/小时配额，也不会因为 403 退化成「无法确认」。
//
// Gitee 的清单放在仓库 raw（`website/updates/manifest.gitee.json`）；
// CNB 的 raw API 需要登录，清单作为固定 `update` Release 的公开资产提供。

import (
	"context"
	"errors"
	"runtime"
	"time"

	wmlupdate "github.com/yxxbc/wmlUpdate"
)

const (
	// WMLAppID 必须与 static manifest 里的 app_id 逐字一致。
	WMLAppID = "com.downvid.downvid"
	// WMLChannel 对应 stable 通道，排除 prerelease。
	WMLChannel = "stable"
)

// 三镜像的清单地址。每个镜像的 manifest 都指向**自己的**资产：
//
//	GitHub  —— 官网域名下的 manifest.github.json（源文件提交在仓库里，
//	           由 Cloudflare Pages 托管；国内外都能直接读，不依赖 raw 域名）
//	Gitee   —— Xynrin/downvid 仓库 raw 里的 manifest.gitee.json
//	CNB     —— yxxbc/downvid 的固定 update Release 资产 manifest.cnb.json
//
// 三者都是普通 HTTPS 直链，客户端不需要任何 token，也不经过任何 API。
// CNB 的 raw API 需要登录，所以清单放在 Release 资产里。
const (
	wmlGiteeManifestURL = "https://gitee.com/Xynrin/downvid/raw/main/website/updates/manifest.gitee.json"
	wmlCNBManifestURL   = "https://cnb.cool/yxxbc/downvid/-/releases/download/update/manifest.cnb.json"
)

// wmlGitHubManifestURLs 是 GitHub 清单的三条地址，按顺序尝试。
//
//  1. 自有域名（Cloudflare Pages，国内外都能直读）
//  2. 当前仓库 raw（Downvid/downvid）
//  3. **预留**：个人账号下的同名仓库 raw（yxxbc/downvid）
//
// 三条都指向同一份文件。只留一条的话，那条不可达的窗口就是全量用户
// 「无法确认」——域名未解析、Pages 部署失败、仓库迁移都算。
//
// 第三条是为「仓库迁回个人账号」预留的：GitHub 对改名/转移后的仓库做 301，
// 所以 raw 通常还能读到；但重定向不属于 API 契约，也可能被新仓库顶掉。
// 两个名字都列进客户端，迁移当天不需要跟着发版。
//
// 顺序上保留原仓库在前：迁移完成前它才是权威地址；迁移后二者等价，
// 靠后的那条只是多一次 404 的成本。
var wmlGitHubManifestURLs = []string{
	"https://downvid.yxxbc.bid/updates/manifest.github.json",
	"https://raw.githubusercontent.com/Downvid/downvid/main/website/updates/manifest.github.json",
	"https://raw.githubusercontent.com/yxxbc/downvid/main/website/updates/manifest.github.json",
}

// WMLProgress 是一次下载进度。
type WMLProgress struct {
	Percent float64
	Bytes   int64
	Total   int64
}

// WMLOptions 是创建 updater 的全部输入。
//
// 全部字段都由调用方解析后传入，`WMLConfig` 因此是纯函数，可以在不联网、
// 不创建 state 目录的情况下断言源链与资产规则。
type WMLOptions struct {
	Source         string
	CurrentVersion string
	Proxy          string
	StateDir       string
	OnProgress     func(WMLProgress)

	// manifestURLs 只用于测试：覆盖 static manifest 的地址，让 Check/Download
	// 能对着 httptest 跑完整链路，而不依赖 jsDelivr / Gitee / 官网。
	manifestURLs []string
}

// WMLRelease 是 `CheckWML` 的结果，只暴露界面需要的字段。
type WMLRelease struct {
	Available      bool
	CurrentVersion string
	Version        string
	Notes          string
	PublishedAt    time.Time
	Source         string
	AssetName      string
	AssetSize      int64
	AssetSHA256    string
}

// WMLDownload 是 `DownloadWML` 的结果。
type WMLDownload struct {
	Version string
	Path    string
	Kind    AssetKind
}

// WMLConfig 构造 wmlUpdate 的配置（纯函数）。
func WMLConfig(opts WMLOptions) *wmlupdate.Config {
	return &wmlupdate.Config{
		AppID:          WMLAppID,
		Channel:        WMLChannel,
		CurrentVersion: opts.CurrentVersion,
		Source:         wmlSource(opts.Source, opts.manifestURLs),
		AssetRules:     wmlAssetRules(),
		Install:        wmlupdate.InstallConfig{Type: wmlupdate.InstallExternal},
		StateDir:       opts.StateDir,
		Security: wmlupdate.SecurityConfig{
			ChecksumsAsset: "checksums.txt",
		},
		Download: wmlupdate.DownloadConfig{
			MaxBytes: 512 << 20,
			Timeout:  30 * time.Minute,
			Retries:  3,
			Proxy:    opts.Proxy,
		},
	}
}

// wmlSource 把用户选的更新源映射成 wmlUpdate 的 source。
//
// `auto` 比较三个源的有效版本，不以首个成功响应为准。三条都是完整镜像，
// 清单里的资产 URL 指向各自的 Release，所以任何一条都能独立完成检查 + 下载。
func wmlSource(source string, manifestURLs []string) wmlupdate.SourceConfig {
	githubURLs := wmlGitHubManifestURLs
	giteeURL := wmlGiteeManifestURL
	cnbURL := wmlCNBManifestURL
	if len(manifestURLs) > 0 {
		// 测试里只给一两份 httptest 清单：三源都指向它，覆盖 auto 的比较逻辑。
		githubURLs = manifestURLs[:1]
		giteeURL = manifestURLs[0]
		cnbURL = manifestURLs[len(manifestURLs)-1]
	}
	switch NormalizeSource(source) {
	case SourceGitHub:
		return wmlStaticSource(githubURLs)
	case SourceGitee:
		return wmlStaticSource([]string{giteeURL})
	case SourceCNB:
		return wmlStaticSource([]string{cnbURL})
	default:
		return wmlupdate.SourceConfig{
			Type: wmlupdate.SourceNewest,
			Sources: []wmlupdate.SourceConfig{
				wmlStaticSource(githubURLs),
				wmlStaticSource([]string{giteeURL}),
				wmlStaticSource([]string{cnbURL}),
			},
		}
	}
}

// wmlStaticSource 用同一份清单的若干地址构造 static 源。
// 多个地址是**顺序回退**：前一个失败（含 404 / 超时）才试下一个。
func wmlStaticSource(urls []string) wmlupdate.SourceConfig {
	return wmlupdate.SourceConfig{
		Type:         wmlupdate.SourceStatic,
		ManifestURLs: urls,
	}
}

// wmlAssetRules 认两套产物名：带 `Wails-` 的旧名与不带的新名。
//
// 旧名不能删：v1 客户端把规则编译在体内，而**旧客户端的规则不在我们手里**，
// 所以过渡期结束前，发布时仍要按旧名附上 discovery-only 产物（dmg / zip / deb）。
// 新名排在前面：新版本同时有两种名字时，优先用自己出的那种。
//
// 每个平台先给「可自动安装」的形态，再给一个只用于**发现版本**的后备形态。
// 后备形态让 `Check` 在产物不全时仍能报出「有新版本」，下载阶段再由
// WMLInstallableKind 拒绝并提示手动下载 —— 否则链停在 `no_asset`，
// 用户连版本号都看不到。
func wmlAssetRules() []wmlupdate.AssetRule {
	rules := []wmlupdate.AssetRule{
		// 新名（换框架后）。macOS 的 zip 依旧是可自动安装形态。
		{OS: "darwin", Match: "DownVid-mac-universal-{version}.zip", Format: "zip"},
		{OS: "darwin", Match: "DownVid-mac-universal-{version}.dmg", Format: "dmg"},
		{OS: "windows", Arch: "amd64", Match: "DownVid-windows-x64-{version}-installer.exe", Format: "exe"},
		{OS: "windows", Arch: "amd64", Match: "DownVid-windows-x64-{version}.zip", Format: "zip"},
		{OS: "linux", Arch: "amd64", Match: "DownVid-linux-x64-{version}.AppImage", Format: "raw"},
		{OS: "linux", Arch: "amd64", Match: "DownVid-linux-x64-{version}.tar.gz", Format: "tar.gz"},
		{OS: "linux", Arch: "amd64", Match: "DownVid-linux-x64-{version}.deb", Format: "raw"},
	}
	return append(rules, wmlLegacyAssetRules()...)
}

// wmlLegacyAssetRules 是 v1 的产物名。
//
// 保留它们是为了让存量用户还能收到「有新版本」的提醒（手动下载）；
// 过渡期完全结束后可以整段删除，同时删掉 wml_test.go 里对应的断言。
func wmlLegacyAssetRules() []wmlupdate.AssetRule {
	return []wmlupdate.AssetRule{
		{OS: "darwin", Match: "DownVid-Wails-mac-universal-{version}.zip", Format: "zip"},
		{OS: "darwin", Match: "DownVid-Wails-mac-universal-{version}.dmg", Format: "dmg"},
		{OS: "windows", Arch: "amd64", Match: "DownVid-Wails-windows-x64-{version}-installer.exe", Format: "exe"},
		{OS: "windows", Arch: "amd64", Match: "DownVid-Wails-windows-x64-{version}.zip", Format: "zip"},
		{OS: "linux", Arch: "amd64", Match: "DownVid-Wails-linux-x64-{version}.AppImage", Format: "raw"},
		{OS: "linux", Arch: "amd64", Match: "DownVid-Wails-linux-x64-{version}.tar.gz", Format: "tar.gz"},
		{OS: "linux", Arch: "amd64", Match: "DownVid-Wails-linux-x64-{version}.deb", Format: "raw"},
	}
}

// WMLInstallableKind 判断产物在当前平台能否自动安装。
//
// 这与 `PickInstallAsset` 的平台规则保持一致：macOS 只认 zip（内含 .app），
// Windows 只认 NSIS installer，Linux 只认 AppImage（目前不发布）。
// 其他形态只用于发现版本，下载时必须拒绝。
func WMLInstallableKind(name string) AssetKind {
	kind := ClassifyAsset(name)
	switch runtime.GOOS {
	case "darwin":
		if kind != KindZip {
			return KindUnsupported
		}
	case "windows":
		if kind != KindNsis {
			return KindUnsupported
		}
	case "linux":
		if kind != KindAppImage {
			return KindUnsupported
		}
	default:
		return KindUnsupported
	}
	return kind
}

// WMLErrorCode 把 wmlUpdate 的错误归成稳定的分类，供界面诊断使用。
func WMLErrorCode(err error) string {
	if err == nil {
		return ""
	}
	if code := wmlupdate.Code(err); code != "" {
		return code
	}
	return "source"
}

// NewWMLUpdater 创建 updater；调用方负责 Close。
func NewWMLUpdater(opts WMLOptions) (*wmlupdate.Updater, error) {
	if opts.StateDir == "" {
		return nil, errors.New("更新状态目录为空")
	}
	var events wmlupdate.EventFunc
	if opts.OnProgress != nil {
		events = func(e wmlupdate.Event) {
			if e.Type == wmlupdate.EventProgress {
				opts.OnProgress(WMLProgress{Percent: e.Percent, Bytes: e.Bytes, Total: e.Total})
			}
		}
	}
	return wmlupdate.New(wmlupdate.Options{
		Config:         WMLConfig(opts),
		BaseDir:        opts.StateDir,
		CurrentVersion: opts.CurrentVersion,
		Events:         events,
	})
}

// WMLPlan 保存 SDK 对同一次检查的快照与属主。它不会通过 Wails 暴露给界面。
type WMLPlan struct {
	updater *wmlupdate.Updater
	update  *wmlupdate.Update
}

func (p *WMLPlan) Close() {
	if p != nil {
		p.updater.Close()
	}
}

// CheckWML 查一次最新版本。返回非空计划时，调用方拥有计划并负责关闭。
func CheckWML(ctx context.Context, opts WMLOptions) (*WMLRelease, *WMLPlan, error) {
	u, err := NewWMLUpdater(opts)
	if err != nil {
		return nil, nil, err
	}

	upd, err := u.Check(ctx)
	if err != nil {
		u.Close()
		return nil, nil, err
	}
	out := &WMLRelease{
		Available:      upd.Available,
		CurrentVersion: upd.CurrentVersion,
		Version:        upd.Version,
		Notes:          upd.Notes,
		PublishedAt:    upd.PublishedAt,
		Source:         upd.Source,
		AssetName:      upd.Asset.Name,
		AssetSize:      upd.Asset.Size,
		AssetSHA256:    upd.Asset.SHA256,
	}
	if !upd.Available || WMLInstallableKind(upd.Asset.Name) == KindUnsupported {
		u.Close()
		return out, nil, nil
	}
	return out, &WMLPlan{updater: u, update: upd}, nil
}

// Download 只下载该计划中已检查的资产，不会再次发现版本。
func (p *WMLPlan) Download(ctx context.Context) (*WMLDownload, error) {
	upd := p.update
	kind := WMLInstallableKind(upd.Asset.Name)
	if kind == KindUnsupported {
		return nil, errors.New("这一版没有提供适合本机自动更新的安装包，请到 Releases 页面手动下载")
	}

	res, err := p.updater.Apply(ctx, upd, wmlupdate.ApplyOptions{})
	if err != nil {
		return nil, err
	}
	if res.ArtifactPath == "" {
		return nil, errors.New("下载完成但没有拿到安装包路径")
	}
	version := res.Version
	if version == "" {
		version = upd.Version
	}
	return &WMLDownload{Version: version, Path: res.ArtifactPath, Kind: kind}, nil
}
