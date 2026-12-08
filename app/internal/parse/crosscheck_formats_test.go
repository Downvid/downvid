package parse

// 格式列表的对拍：Rust 版与这里必须对同一份 info JSON 产出同一个列表。
//
// 这段逻辑的坑全在「看起来等价的写法」里：帧率不归一化会让界面出现两个 1080P，
// 按码率排序会把最不兼容的编码推给用户，纯音频站点会凭空多出一条「最佳画质」。
// 单元测试只能证明各自的假设，对拍才能证明两边一致。
//
// 由 `scripts/crosscheck-parse-formats.mjs` 驱动。

import (
	"encoding/json"
	"os"
	"testing"
)

type crosscheckFmtCase struct {
	Name                 string  `json:"Name"`
	IsYouTube            bool    `json:"IsYouTube"`
	AllowYoutubeManifest bool    `json:"AllowYoutubeManifests"`
	Info                 FmtInfo `json:"Info"`
}

type crosscheckFmtFile struct {
	Cases []crosscheckFmtCase `json:"cases"`
}

// TestCrosscheckFormatsDump 输出每个用例的格式列表。
func TestCrosscheckFormatsDump(t *testing.T) {
	out := os.Getenv("DOWNVID_CROSSCHECK_FORMATS_OUT")
	if out == "" {
		t.Skip("只在 crosscheck-parse-formats.mjs 里运行")
	}
	path := os.Getenv("DOWNVID_CROSSCHECK_FORMATS_IN")
	if path == "" {
		t.Fatal("缺少 DOWNVID_CROSSCHECK_FORMATS_IN")
	}

	raw, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("读取 fixture 失败：%v", err)
	}
	var fixture crosscheckFmtFile
	if err := json.Unmarshal(raw, &fixture); err != nil {
		t.Fatalf("fixture 不是合法 JSON：%v", err)
	}

	type row struct {
		Name    string   `json:"name"`
		Formats []Format `json:"formats"`
	}
	rows := make([]row, 0, len(fixture.Cases))
	for _, c := range fixture.Cases {
		formats := BuildVideoFormatsWithManifests(c.Info, c.IsYouTube, c.AllowYoutubeManifest)
		if formats == nil {
			formats = []Format{}
		}
		rows = append(rows, row{Name: c.Name, Formats: formats})
	}

	data, err := json.MarshalIndent(rows, "", "  ")
	if err != nil {
		t.Fatalf("序列化失败：%v", err)
	}
	if err := os.WriteFile(out, data, 0o644); err != nil {
		t.Fatalf("写输出失败：%v", err)
	}
}
