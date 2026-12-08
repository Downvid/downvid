package update

import (
	"errors"
	"runtime"
	"strings"
	"testing"

	wmlupdate "github.com/yxxbc/wmlUpdate"
)

// TestWMLSourceMapping 钉住「用户选的源 → wmlUpdate source」的映射。
//
// 现在只有三条：GitHub / Gitee / CNB。三条都是完整镜像，清单里的
// 资产 URL 指向各自的 Release；GitHub 也走 static 清单，不再调 API。
func TestWMLSourceMapping(t *testing.T) {
	t.Run("auto 比较三个源", func(t *testing.T) {
		sc := wmlSource("auto", nil)
		if sc.Type != wmlupdate.SourceNewest {
			t.Fatalf("type = %q, want newest", sc.Type)
		}
		if len(sc.Sources) != 3 {
			t.Fatalf("sources = %d, want 3", len(sc.Sources))
		}
		if sc.Sources[0].Type != wmlupdate.SourceStatic ||
			!strings.Contains(sc.Sources[0].ManifestURLs[0], "downvid.yxxbc.bid") {
			t.Fatalf("source[0] = %+v, want github static", sc.Sources[0])
		}
		// 自有域名之外必须留 raw 兜底：域名没解析或 Pages 部署失败时，
		// 只留一条地址就是全量用户「无法确认」。
		if len(sc.Sources[0].ManifestURLs) < 2 ||
			!strings.Contains(sc.Sources[0].ManifestURLs[1], "raw.githubusercontent.com") {
			t.Fatalf("github 清单缺少 raw 兜底：%v", sc.Sources[0].ManifestURLs)
		}
		if sc.Sources[1].Type != wmlupdate.SourceStatic ||
			!strings.Contains(sc.Sources[1].ManifestURLs[0], "/Xynrin/downvid/") {
			t.Fatalf("source[1] = %+v, want gitee static", sc.Sources[1])
		}
		if sc.Sources[2].Type != wmlupdate.SourceStatic ||
			!strings.Contains(sc.Sources[2].ManifestURLs[0], "cnb.cool/yxxbc/downvid") {
			t.Fatalf("source[2] = %+v, want cnb static", sc.Sources[2])
		}
	})

	t.Run("钉死单个源", func(t *testing.T) {
		cases := []struct {
			source string
			typ    string
			host   string
		}{
			{"github", wmlupdate.SourceStatic, "downvid.yxxbc.bid"},
			{"gitee", wmlupdate.SourceStatic, "gitee.com"},
			{"cnb", wmlupdate.SourceStatic, "cnb.cool"},
		}
		for _, tc := range cases {
			t.Run(tc.source, func(t *testing.T) {
				sc := wmlSource(tc.source, nil)
				if sc.Type != tc.typ {
					t.Fatalf("type = %q, want %q", sc.Type, tc.typ)
				}
				if tc.host != "" {
					if len(sc.ManifestURLs) == 0 || !strings.Contains(sc.ManifestURLs[0], tc.host) {
						t.Fatalf("manifest urls = %v, want host %s", sc.ManifestURLs, tc.host)
					}
				}
			})
		}
	})

	t.Run("manifestURLs 覆盖三源", func(t *testing.T) {
		sc := wmlSource("auto", []string{"http://127.0.0.1:1/manifest.json"})
		for i, src := range sc.Sources {
			if len(src.ManifestURLs) != 1 || src.ManifestURLs[0] != "http://127.0.0.1:1/manifest.json" {
				t.Fatalf("source[%d] = %+v, want overridden url", i, src)
			}
		}
	})

	t.Run("旧源值回退 auto", func(t *testing.T) {
		for _, old := range []string{"jsdelivr", "ghproxy", "website", "not-a-source"} {
			if sc := wmlSource(old, nil); sc.Type != wmlupdate.SourceNewest {
				t.Errorf("%s: type = %q, want newest", old, sc.Type)
			}
		}
	})
}

// TestWMLManifestOrder 钉住三个完整镜像的清单地址。
func TestWMLManifestOrder(t *testing.T) {
	if len(wmlGitHubManifestURLs) < 3 {
		t.Fatalf("GitHub 清单应有自有域名 + 两个仓库 raw，got %v", wmlGitHubManifestURLs)
	}
	if !strings.Contains(wmlGitHubManifestURLs[0], "downvid.yxxbc.bid/updates/") ||
		!strings.Contains(wmlGitHubManifestURLs[0], "manifest.github.json") {
		t.Errorf("github manifest[0] = %q", wmlGitHubManifestURLs[0])
	}
	if !strings.Contains(wmlGitHubManifestURLs[1], "raw.githubusercontent.com/Downvid/downvid/") {
		t.Errorf("github manifest[1] = %q", wmlGitHubManifestURLs[1])
	}
	// 第三条是迁移到个人账号后要用的地址，现在就必须在客户端里——
	// 事发当天才加等于当天收不到更新。
	if !strings.Contains(wmlGitHubManifestURLs[2], "raw.githubusercontent.com/yxxbc/downvid/") {
		t.Errorf("github manifest[2] = %q", wmlGitHubManifestURLs[2])
	}
	// 三条必须是同一个文件名，否则拿到的不是同一份清单
	for _, u := range wmlGitHubManifestURLs {
		if !strings.HasSuffix(u, "/website/updates/manifest.github.json") &&
			!strings.HasSuffix(u, "/updates/manifest.github.json") {
			t.Errorf("清单地址指向了别处：%q", u)
		}
	}
	if !strings.Contains(wmlGiteeManifestURL, "/Xynrin/downvid/") ||
		!strings.Contains(wmlGiteeManifestURL, "manifest.gitee.json") {
		t.Errorf("gitee manifest = %q", wmlGiteeManifestURL)
	}
	if !strings.Contains(wmlCNBManifestURL, "cnb.cool/yxxbc/downvid") ||
		!strings.Contains(wmlCNBManifestURL, "/releases/download/update/manifest.cnb.json") {
		t.Errorf("cnb manifest = %q", wmlCNBManifestURL)
	}
}

// TestWMLAssetRulesOrder 钉住平台资产的选择顺序。
//
// 新名在前、旧名在后：新版本同时列出两套名字时，用自己出的那套。
// 第一规则必须是可自动安装的形态；后备规则只用于发现版本。
func TestWMLAssetRulesOrder(t *testing.T) {
	rules := wmlAssetRules()
	want := []struct {
		os     string
		arch   string
		match  string
		format string
	}{
		// 新名（无 Wails）
		{"darwin", "", "DownVid-mac-universal-{version}.zip", "zip"},
		{"darwin", "", "DownVid-mac-universal-{version}.dmg", "dmg"},
		{"windows", "amd64", "DownVid-windows-x64-{version}-installer.exe", "exe"},
		{"windows", "amd64", "DownVid-windows-x64-{version}.zip", "zip"},
		{"linux", "amd64", "DownVid-linux-x64-{version}.AppImage", "raw"},
		{"linux", "amd64", "DownVid-linux-x64-{version}.tar.gz", "tar.gz"},
		{"linux", "amd64", "DownVid-linux-x64-{version}.deb", "raw"},
		// 旧名（v1 客户端用），排在新名之后
		{"darwin", "", "DownVid-Wails-mac-universal-{version}.zip", "zip"},
		{"darwin", "", "DownVid-Wails-mac-universal-{version}.dmg", "dmg"},
		{"windows", "amd64", "DownVid-Wails-windows-x64-{version}-installer.exe", "exe"},
		{"windows", "amd64", "DownVid-Wails-windows-x64-{version}.zip", "zip"},
		{"linux", "amd64", "DownVid-Wails-linux-x64-{version}.AppImage", "raw"},
		{"linux", "amd64", "DownVid-Wails-linux-x64-{version}.tar.gz", "tar.gz"},
		{"linux", "amd64", "DownVid-Wails-linux-x64-{version}.deb", "raw"},
	}
	if len(rules) != len(want) {
		t.Fatalf("rules = %d, want %d", len(rules), len(want))
	}
	for i := range want {
		if rules[i].OS != want[i].os || rules[i].Arch != want[i].arch || rules[i].Match != want[i].match || rules[i].Format != want[i].format {
			t.Errorf("rule[%d] = %+v, want %+v", i, rules[i], want[i])
		}
	}
}

// TestWMLInstallableKind 钉住「哪些产物可以自动安装」。
//
// 后备资产（dmg / zip / deb）只能用来发现版本；如果这里放行，用户会下载
// 一个装不上的包，然后在 InstallUpdate 里失败。
func TestWMLInstallableKind(t *testing.T) {
	zipName := "DownVid-Wails-mac-universal-1.7.3.zip"
	dmgName := "DownVid-Wails-mac-universal-1.7.3.dmg"
	exeName := "DownVid-Wails-windows-x64-1.7.3-installer.exe"
	winZipName := "DownVid-Wails-windows-x64-1.7.3.zip"
	appImageName := "DownVid-1.7.3.AppImage"
	tarName := "DownVid-Wails-linux-x64-1.7.3.tar.gz"

	switch runtime.GOOS {
	case "darwin":
		if got := WMLInstallableKind(zipName); got != KindZip {
			t.Errorf("zip = %q, want zip", got)
		}
		if got := WMLInstallableKind(dmgName); got != KindUnsupported {
			t.Errorf("dmg = %q, want unsupported", got)
		}
		if got := WMLInstallableKind(exeName); got != KindUnsupported {
			t.Errorf("exe = %q, want unsupported", got)
		}
	case "windows":
		if got := WMLInstallableKind(exeName); got != KindNsis {
			t.Errorf("exe = %q, want nsis", got)
		}
		if got := WMLInstallableKind(winZipName); got != KindUnsupported {
			t.Errorf("zip = %q, want unsupported", got)
		}
		if got := WMLInstallableKind(dmgName); got != KindUnsupported {
			t.Errorf("dmg = %q, want unsupported", got)
		}
	case "linux":
		if got := WMLInstallableKind(appImageName); got != KindAppImage {
			t.Errorf("appimage = %q, want appimage", got)
		}
		if got := WMLInstallableKind(tarName); got != KindUnsupported {
			t.Errorf("tar.gz = %q, want unsupported", got)
		}
		if got := WMLInstallableKind(zipName); got != KindUnsupported {
			t.Errorf("zip = %q, want unsupported", got)
		}
	}
}

func TestWMLConfigCarriesRuntimeOptions(t *testing.T) {
	cfg := WMLConfig(WMLOptions{
		Source:         "auto",
		CurrentVersion: "1.7.3",
		Proxy:          "socks5://127.0.0.1:7890",
		StateDir:       "/tmp/downvid-updater",
	})
	if cfg.AppID != WMLAppID || cfg.Channel != WMLChannel {
		t.Fatalf("app id/channel = %q/%q", cfg.AppID, cfg.Channel)
	}
	if cfg.CurrentVersion != "1.7.3" {
		t.Fatalf("current version = %q", cfg.CurrentVersion)
	}
	if cfg.Install.Type != wmlupdate.InstallExternal {
		t.Fatalf("install type = %q, want external", cfg.Install.Type)
	}
	if cfg.Download.Proxy != "socks5://127.0.0.1:7890" {
		t.Fatalf("proxy = %q", cfg.Download.Proxy)
	}
	if cfg.StateDir != "/tmp/downvid-updater" {
		t.Fatalf("state dir = %q", cfg.StateDir)
	}
}

func TestWMLErrorCode(t *testing.T) {
	if got := WMLErrorCode(nil); got != "" {
		t.Fatalf("nil = %q, want empty", got)
	}
	if got := WMLErrorCode(errors.New("boom")); got != "internal" {
		t.Fatalf("plain error = %q, want internal", got)
	}
	if got := WMLErrorCode(&wmlupdate.Error{Code: "no_asset", Err: errors.New("boom")}); got != "no_asset" {
		t.Fatalf("typed error = %q, want no_asset", got)
	}
}
