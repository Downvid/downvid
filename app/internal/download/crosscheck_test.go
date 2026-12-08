package download

// 参数组装的对拍：Rust 版与这里必须产出**完全相同**的 argv。
//
// 为什么值得单独做：`BuildArgs` 是逐字契约，参数顺序和取值都被下游依赖，
// 改坏不会报错，只会让下载变慢、拿不到想要的格式、或进度条不动。单元测试
// 只能证明「我以为的对」，对拍才能证明「两边一致」。
//
// 由 `scripts/crosscheck-download-args.mjs` 驱动：
//
//	DOWNVID_CROSSCHECK_ARGS_OUT=... go test -run TestCrosscheckArgsDump .
//
// 输入是仓库里的 `tests/fixtures/download-args.json`——Go 与 Rust 读同一份，
// 避免两边的用例悄悄分叉。

import (
	"encoding/json"
	"os"
	"testing"
)

type crosscheckCase struct {
	Name      string
	OutputDir string
	Options   Options
	Context   BuildArgsContext
}

type crosscheckFile struct {
	Cases []crosscheckCase `json:"cases"`
}

// TestCrosscheckArgsDump 把每个用例的 argv 原样写成一个 JSON 数组的数组。
func TestCrosscheckArgsDump(t *testing.T) {
	out := os.Getenv("DOWNVID_CROSSCHECK_ARGS_OUT")
	if out == "" {
		t.Skip("只在 crosscheck-download-args.mjs 里运行")
	}
	path := os.Getenv("DOWNVID_CROSSCHECK_ARGS_IN")
	if path == "" {
		t.Fatal("缺少 DOWNVID_CROSSCHECK_ARGS_IN")
	}

	raw, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("读取 fixture 失败：%v", err)
	}
	var fixture crosscheckFile
	if err := json.Unmarshal(raw, &fixture); err != nil {
		t.Fatalf("fixture 不是合法 JSON：%v", err)
	}

	type result struct {
		Name string   `json:"name"`
		Args []string `json:"args"`
	}
	results := make([]result, 0, len(fixture.Cases))
	for _, c := range fixture.Cases {
		args := BuildArgs(c.Options, c.OutputDir, c.Context)
		// 空切片要序列化成 []，不能是 null——Rust 侧同样处理
		if args == nil {
			args = []string{}
		}
		results = append(results, result{Name: c.Name, Args: args})
	}

	data, err := json.MarshalIndent(results, "", "  ")
	if err != nil {
		t.Fatalf("序列化失败：%v", err)
	}
	if err := os.WriteFile(out, data, 0o644); err != nil {
		t.Fatalf("写输出失败：%v", err)
	}
}
