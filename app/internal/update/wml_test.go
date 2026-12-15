package update

import (
	"errors"
	"runtime"
	"strings"
	"testing"

	wmlupdate "github.com/yxxbc/wmlUpdate"
)

// TestWMLSourceMapping 钉住「更新源只有 GitHub、始终走 static 清单」。
func TestWMLSourceMapping(t *testing.T) {
	t.Run("所有源值都落到 GitHub static", func(t *testing.T) {
		for _, source := range []string{"github", "auto", "cnb", "gitee", ""} {
			sc := wmlSource(source, nil)
			if sc.Type != wmlupdate.SourceStatic {
				t.Fatalf("%s: type = %q, want static", source, sc.Type)
			}
			if len(sc.ManifestURLs) < 2 ||
				!strings.Contains(sc.ManifestURLs[0], "downvid.yxxbc.bid") {
				t.Fatalf("%s: manifest urls = %v", source, sc.ManifestURLs)
			}
			// 自有域名之外必须留 raw 兜底：域名没解析或 Pages 部署失败时，
			// 只留一条地址就是全量用户「无法确认」。
			if !strings.Contains(sc.ManifestURLs[1], "raw.githubusercontent.com") {
				t.Fatalf("%s: github 清单缺少 raw 兜底：%v", source, sc.ManifestURLs)
			}
		}
	})

	t.Run("manifestURLs 覆盖真实地址", func(t *testing.T) {
		sc := wmlSource("github", []string{"http://127.0.0.1:1/manifest.json"})
		if len(sc.ManifestURLs) != 1 || sc.ManifestURLs[0] != "http://127.0.0.1:1/manifest.json" {
			t.Fatalf("source = %+v, want overridden url", sc)
		}
	})
}

// TestWMLManifestOrder 钉住 GitHub 清单的三条地址与顺序。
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
		{"linux", "amd64", "DownVid-linux-x64-{version}.rpm", "raw"},
		{"linux", "arm64", "DownVid-linux-arm64-{version}.AppImage", "raw"},
		{"linux", "arm64", "DownVid-linux-arm64-{version}.tar.gz", "tar.gz"},
		{"linux", "arm64", "DownVid-linux-arm64-{version}.deb", "raw"},
		{"linux", "arm64", "DownVid-linux-arm64-{version}.rpm", "raw"},
		// 旧名（v1 客户端用），排在新名之后
		{"darwin", "", "DownVid-Wails-mac-universal-{version}.zip", "zip"},
		{"darwin", "", "DownVid-Wails-mac-universal-{version}.dmg", "dmg"},
		{"windows", "amd64", "DownVid-Wails-windows-x64-{version}-installer.exe", "exe"},
		{"windows", "amd64", "DownVid-Wails-windows-x64-{version}.zip", "zip"},
		{"linux", "amd64", "DownVid-Wails-linux-x64-{version}.AppImage", "raw"},
		{"linux", "amd64", "DownVid-Wails-linux-x64-{version}.tar.gz", "tar.gz"},
		{"linux", "amd64", "DownVid-Wails-linux-x64-{version}.deb", "raw"},
		{"linux", "amd64", "DownVid-Wails-linux-x64-{version}.rpm", "raw"},
		{"linux", "arm64", "DownVid-Wails-linux-arm64-{version}.AppImage", "raw"},
		{"linux", "arm64", "DownVid-Wails-linux-arm64-{version}.tar.gz", "tar.gz"},
		{"linux", "arm64", "DownVid-Wails-linux-arm64-{version}.deb", "raw"},
		{"linux", "arm64", "DownVid-Wails-linux-arm64-{version}.rpm", "raw"},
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
