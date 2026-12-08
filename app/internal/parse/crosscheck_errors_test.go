package parse

// 错误分类的对拍：Rust 版与这里必须对同一段 yt-dlp 输出给出同一类别。
//
// 分类错了不会崩，只会让用户看到错误的建议：把「缺签名」说成「请检查 Cookies」，
// 用户会反复去配 Cookies，而那条路是死的。这段逻辑又是启发式匹配，
// 上游改一句文案就可能失配——只有对拍能及时发现。
//
// 由 `scripts/crosscheck-parse-errors.mjs` 驱动。

import (
	"encoding/json"
	"os"
	"testing"
)

type crosscheckErrCase struct {
	Name string `json:"Name"`
	Raw  string `json:"Raw"`
	URL  string `json:"URL"`
}

type crosscheckErrFile struct {
	Cases []crosscheckErrCase `json:"cases"`
}

func TestCrosscheckErrorsDump(t *testing.T) {
	out := os.Getenv("DOWNVID_CROSSCHECK_ERRORS_OUT")
	if out == "" {
		t.Skip("只在 crosscheck-parse-errors.mjs 里运行")
	}
	path := os.Getenv("DOWNVID_CROSSCHECK_ERRORS_IN")
	if path == "" {
		t.Fatal("缺少 DOWNVID_CROSSCHECK_ERRORS_IN")
	}

	raw, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("读取 fixture 失败：%v", err)
	}
	var fixture crosscheckErrFile
	if err := json.Unmarshal(raw, &fixture); err != nil {
		t.Fatalf("fixture 不是合法 JSON：%v", err)
	}

	type row struct {
		Name string `json:"name"`
		Kind string `json:"kind"`
	}
	rows := make([]row, 0, len(fixture.Cases))
	for _, c := range fixture.Cases {
		kind := ClassifyParseError(c.Raw)
		if c.URL != "" {
			kind = classifyForURL(c.Raw, c.URL)
		}
		rows = append(rows, row{Name: c.Name, Kind: string(kind)})
	}

	data, err := json.MarshalIndent(rows, "", "  ")
	if err != nil {
		t.Fatalf("序列化失败：%v", err)
	}
	if err := os.WriteFile(out, data, 0o644); err != nil {
		t.Fatalf("写输出失败：%v", err)
	}
}
