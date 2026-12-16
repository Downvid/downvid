package update

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"runtime"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

// installableAssetName 返回当前平台可自动安装的 Wails 产物名与格式。
func installableAssetName(version string) (string, string) {
	switch runtime.GOOS {
	case "darwin":
		return fmt.Sprintf("DownVid-Wails-mac-universal-%s.zip", version), "zip"
	case "windows":
		return fmt.Sprintf("DownVid-Wails-windows-x64-%s-installer.exe", version), "exe"
	default:
		return fmt.Sprintf("DownVid-Wails-linux-x64-%s.AppImage", version), "raw"
	}
}

// TestCheckAndDownloadAgainstStaticManifest 端到端跑一遍 static manifest：
// Check 选资产 → Apply(external) 下载并校验 SHA-256 → 返回安装包路径。
//
// 这条链路的核心风险不是「请求发不出去」，而是「选错资产 / 哈希没校验 /
// 下载路径没交回来」——它们都不会在编译期暴露。用 httptest 把真实
// wmlUpdate 引擎跑起来，才能覆盖。
func TestCheckAndDownloadAgainstStaticManifest(t *testing.T) {
	const version = "1.7.4"
	payload := []byte("downvid update artifact bytes")
	sum := sha256.Sum256(payload)
	name, format := installableAssetName(version)

	var baseURL string
	var checks atomic.Int32
	mux := http.NewServeMux()
	mux.HandleFunc("/manifest.json", func(w http.ResponseWriter, _ *http.Request) {
		if checks.Add(1) != 1 {
			http.Error(w, "清单在第一次检查后不可用", http.StatusServiceUnavailable)
			return
		}
		manifest := map[string]any{
			"schema_version": 1,
			"app_id":         WMLAppID,
			"channel":        WMLChannel,
			"version":        version,
			"published_at":   time.Now().UTC().Format(time.RFC3339),
			"notes":          "test release",
			"assets": []map[string]any{{
				"name":   name,
				"os":     runtime.GOOS,
				"url":    baseURL + "/" + name,
				"sha256": hex.EncodeToString(sum[:]),
				"size":   len(payload),
				"format": format,
			}},
		}
		_ = json.NewEncoder(w).Encode(manifest)
	})
	mux.HandleFunc("/"+name, func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write(payload)
	})
	srv := httptest.NewServer(mux)
	defer srv.Close()
	baseURL = srv.URL

	opts := WMLOptions{
		Source:         "cnb",
		CurrentVersion: "1.7.3",
		StateDir:       t.TempDir(),
		manifestURLs:   []string{srv.URL + "/manifest.json"},
	}

	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()

	rel, plan, err := CheckWML(ctx, opts)
	if err != nil {
		t.Fatalf("CheckWML: %v", err)
	}
	if !rel.Available || plan == nil {
		t.Fatal("应报告有更新")
	}
	if rel.Version != version {
		t.Fatalf("version = %q, want %s", rel.Version, version)
	}
	if rel.AssetName != name {
		t.Fatalf("asset = %q, want %s", rel.AssetName, name)
	}
	if rel.AssetSHA256 != hex.EncodeToString(sum[:]) {
		t.Fatalf("sha256 = %q", rel.AssetSHA256)
	}

	defer plan.Close()
	dl, err := plan.Download(ctx)
	if err != nil {
		t.Fatalf("WMLPlan.Download: %v", err)
	}
	if checks.Load() != 1 {
		t.Fatalf("下载重新请求了清单：%d 次", checks.Load())
	}
	if dl.Version != version {
		t.Fatalf("downloaded version = %q", dl.Version)
	}
	if dl.Kind != WMLInstallableKind(name) {
		t.Fatalf("kind = %q, want %q", dl.Kind, WMLInstallableKind(name))
	}
	got, err := os.ReadFile(dl.Path)
	if err != nil {
		t.Fatalf("read artifact: %v", err)
	}
	if string(got) != string(payload) {
		t.Fatalf("artifact bytes = %q", got)
	}
}

// discoveryOnlyAssetName 返回当前平台**只能发现版本**的旧名产物。
//
// 换框架后的第一版就长这样：新名产物给新客户端自动更新，旧名只留
// dmg / zip / deb，让 v1 客户端能报出「有新版本」但装不了。
func discoveryOnlyAssetName(version string) (string, string) {
	switch runtime.GOOS {
	case "darwin":
		return fmt.Sprintf("DownVid-Wails-mac-universal-%s.dmg", version), "dmg"
	case "windows":
		return fmt.Sprintf("DownVid-Wails-windows-x64-%s.zip", version), "zip"
	default:
		return fmt.Sprintf("DownVid-Wails-linux-x64-%s.deb", version), ""
	}
}

// TestCheckReportsManualOnlyRelease 覆盖「换框架的那一版」：
//
// 清单里只有 discovery-only 产物 → Check 必须报「有新版本」但**不给下载计划**，
// 界面因此显示「打开下载页面」。这是 v1 客户端唯一能安全跨过换框架的路径：
// 它们内置的安装器（ditto / NSIS / AppImage 覆盖）没有任何人验证过新架构。
func TestCheckReportsManualOnlyRelease(t *testing.T) {
	const version = "2.0.0"
	name, format := discoveryOnlyAssetName(version)

	var baseURL string
	mux := http.NewServeMux()
	mux.HandleFunc("/manifest.json", func(w http.ResponseWriter, _ *http.Request) {
		asset := map[string]any{
			"name":   name,
			"os":     runtime.GOOS,
			"url":    baseURL + "/" + name,
			"sha256": strings.Repeat("a", 64),
			"size":   1,
		}
		if format != "" {
			asset["format"] = format
		}
		_ = json.NewEncoder(w).Encode(map[string]any{
			"schema_version": 1,
			"app_id":         WMLAppID,
			"channel":        WMLChannel,
			"version":        version,
			"published_at":   time.Now().UTC().Format(time.RFC3339),
			"notes":          "new architecture",
			"assets":         []map[string]any{asset},
		})
	})
	srv := httptest.NewServer(mux)
	defer srv.Close()
	baseURL = srv.URL

	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()

	rel, plan, err := CheckWML(ctx, WMLOptions{
		Source:         "cnb",
		CurrentVersion: "1.14.1",
		StateDir:       t.TempDir(),
		manifestURLs:   []string{srv.URL + "/manifest.json"},
	})
	if err != nil {
		t.Fatalf("CheckWML: %v", err)
	}
	if !rel.Available || rel.Version != version {
		t.Fatalf("应报告 %s 可用，got %+v", version, rel)
	}
	if plan != nil {
		plan.Close()
		t.Fatal("只有 discovery-only 产物时不该给出下载计划")
	}
	if kind := WMLInstallableKind(name); kind != KindUnsupported {
		t.Fatalf("WMLInstallableKind(%s) = %q, want unsupported", name, kind)
	}
}

// TestCheckRejectsPrereleaseManifestOnStable 钉住 wmlUpdate v1.3.0 的新静态源约束：
// stable 通道的清单里出现 SemVer 预发布版本时必须直接失败，不能静默当成最新版。
func TestCheckRejectsPrereleaseManifestOnStable(t *testing.T) {
	const version = "1.7.4-beta.1"
	name, format := installableAssetName(version)

	mux := http.NewServeMux()
	mux.HandleFunc("/manifest.json", func(w http.ResponseWriter, _ *http.Request) {
		_ = json.NewEncoder(w).Encode(map[string]any{
			"schema_version": 1,
			"app_id":         WMLAppID,
			"channel":        WMLChannel,
			"version":        version,
			"published_at":   time.Now().UTC().Format(time.RFC3339),
			"notes":          "prerelease must stay off the stable feed",
			"assets": []map[string]any{{
				"name":   name,
				"os":     runtime.GOOS,
				"url":    "https://example.com/" + name,
				"sha256": strings.Repeat("a", 64),
				"size":   1,
				"format": format,
			}},
		})
	})
	srv := httptest.NewServer(mux)
	defer srv.Close()

	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()

	rel, plan, err := CheckWML(ctx, WMLOptions{
		Source:         "github",
		CurrentVersion: "1.7.3",
		StateDir:       t.TempDir(),
		manifestURLs:   []string{srv.URL + "/manifest.json"},
	})
	if err == nil {
		t.Fatal("stable 通道应拒绝预发布清单")
	}
	if rel != nil {
		t.Fatalf("失败时不应返回 release：%+v", rel)
	}
	if plan != nil {
		plan.Close()
		t.Fatal("失败时不应返回下载计划")
	}
	if !strings.Contains(err.Error(), "prerelease") && !strings.Contains(err.Error(), "stable") {
		t.Fatalf("错误应说明 stable 通道拒绝预发布：%v", err)
	}
}
