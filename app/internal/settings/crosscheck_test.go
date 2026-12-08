package settings

// 设置归一化的**对拍**：Rust 版与这里必须对同一份输入给出同一份输出。
//
// 迁移期间同一个规则有两份实现（Go 正在跑，Rust 将来跑）。分叉的后果不是报错，
// 而是「用户升级后设置悄悄变了」——最难发现、也最难归因的一类问题。
//
// 由 `scripts/crosscheck-settings.mjs` 驱动：
//
//	DOWNVID_CROSSCHECK_IN=... DOWNVID_CROSSCHECK_OUT=... go test -run TestCrosscheckDump .
//
// 两边共用同一段输入常量（见脚本里的 FIXTURE），输出按字节比较。

import (
	"encoding/json"
	"os"
	"testing"
)

func TestCrosscheckDump(t *testing.T) {
	in := os.Getenv("DOWNVID_CROSSCHECK_IN")
	out := os.Getenv("DOWNVID_CROSSCHECK_OUT")
	if in == "" || out == "" {
		t.Skip("只在 crosscheck-settings.mjs 里运行")
	}

	raw, err := os.ReadFile(in)
	if err != nil {
		t.Fatalf("读取输入失败：%v", err)
	}

	var parsed Settings
	if err := json.Unmarshal(raw, &parsed); err != nil {
		// 输入本身必须合法：否则测的是「怎么处理坏 JSON」而不是归一化
		t.Fatalf("输入不是合法 JSON：%v", err)
	}

	data, err := json.MarshalIndent(Normalize(parsed), "", "  ")
	if err != nil {
		t.Fatalf("序列化失败：%v", err)
	}
	if err := os.WriteFile(out, data, 0o644); err != nil {
		t.Fatalf("写输出失败：%v", err)
	}
}
