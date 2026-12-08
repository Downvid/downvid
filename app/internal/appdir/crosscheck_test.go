package appdir

// 路径规则的**对拍**：Rust 版与这里必须对同一份环境给出同一批路径。
//
// 迁错的后果是「升级后历史、Cookie、托管依赖全部消失」，而不会报任何错。
// 只能对**当前平台**对拍：`runtime.GOOS` 是编译期常量，没法在一台机器上
// 模拟另外两个平台——那部分由 Rust 侧的单元测试（注入 Env）覆盖。
//
// 由 `scripts/crosscheck-settings.mjs --paths` 驱动。

import (
	"encoding/json"
	"os"
	"path/filepath"
	"testing"
)

func TestCrosscheckPathsDump(t *testing.T) {
	out := os.Getenv("DOWNVID_CROSSCHECK_PATHS_OUT")
	if out == "" {
		t.Skip("只在 crosscheck-settings.mjs 里运行")
	}

	userData := UserData()
	dump := map[string]string{
		"home":       Home(),
		"userData":   userData,
		"downloads":  DownloadsDir(),
		"settings":   SettingsPath(userData),
		"parseCache": ParseCacheDir(userData),
	}
	// history / managedBin 会顺手搬家（有副作用）。只有在 DOWNVID_HOME 指向
	// 临时目录时才输出它们，避免动到真实用户数据。
	if os.Getenv("DOWNVID_CROSSCHECK_PATHS_ALL") == "1" {
		dump["history"] = HistoryPath(userData)
		dump["managedBin"] = ManagedBinDir(userData)
	}

	// 路径在 Windows 上可能不是合法 UTF-8，统一转成 JSON 字符串再比。
	data, err := json.MarshalIndent(dump, "", "  ")
	if err != nil {
		t.Fatalf("序列化失败：%v", err)
	}
	if err := os.WriteFile(filepath.Clean(out), data, 0o644); err != nil {
		t.Fatalf("写输出失败：%v", err)
	}
}
