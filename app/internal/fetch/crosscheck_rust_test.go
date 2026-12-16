package fetch

// Go 侧对拍钩子：由 scripts/crosscheck-direct-state.mjs 驱动。
//
// 与 Rust 读同一份 tests/fixtures/direct-state.json，各自算一遍再逐项比较。
// 分段与续传判据分叉不会报错，只会表现为「暂停后从零重下」或「把两个文件的
// 片段拼成损坏视频」——只有对拍能拦住。

import (
	"encoding/json"
	"os"
	"testing"
)

type directCrossCase struct {
	Name        string          `json:"name"`
	Kind        string          `json:"kind"`
	Total       int64           `json:"total"`
	Connections int             `json:"connections"`
	Checkpoint  json.RawMessage `json:"checkpoint"`
	Resource    *Resource       `json:"resource"`
	FileSize    int64           `json:"fileSize"`
	Header      *string         `json:"header"`
	Start       int64           `json:"start"`
	End         int64           `json:"end"`
}

func TestCrosscheckDirectStateDump(t *testing.T) {
	out := os.Getenv("DOWNVID_CROSSCHECK_DIRECT_OUT")
	if out == "" {
		t.Skip("只在 crosscheck-direct-state.mjs 里运行")
	}
	path := os.Getenv("DOWNVID_CROSSCHECK_DIRECT_IN")
	if path == "" {
		t.Fatal("缺少 DOWNVID_CROSSCHECK_DIRECT_IN")
	}
	raw, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("读取 fixture 失败：%v", err)
	}
	var fixture struct {
		Cases []directCrossCase `json:"cases"`
	}
	if err := json.Unmarshal(raw, &fixture); err != nil {
		t.Fatalf("fixture 不是合法 JSON：%v", err)
	}

	results := make([]map[string]any, 0, len(fixture.Cases))
	for _, c := range fixture.Cases {
		result := map[string]any{"name": c.Name, "kind": c.Kind}
		switch c.Kind {
		case "segments":
			segments := CreateDirectSegments(c.Total, c.Connections)
			if segments == nil {
				segments = []Segment{}
			}
			result["segments"] = segments
		case "resume":
			var saved Checkpoint
			decoded := false
			if len(c.Checkpoint) > 0 && string(c.Checkpoint) != "null" {
				if err := json.Unmarshal(c.Checkpoint, &saved); err == nil {
					decoded = true
				}
			}
			resumable := false
			if decoded && c.Resource != nil {
				_, resumable = CanResumeDirect(saved, *c.Resource, c.FileSize)
			}
			result["resumable"] = resumable
		case "range":
			header := ""
			if c.Header != nil {
				header = *c.Header
			}
			result["matches"] = MatchesDirectRange(header, c.Start, c.End, c.Total)
		default:
			t.Fatalf("未知 kind=%q", c.Kind)
		}
		results = append(results, result)
	}

	data, err := json.MarshalIndent(results, "", "  ")
	if err != nil {
		t.Fatalf("序列化失败：%v", err)
	}
	if err := os.WriteFile(out, data, 0o644); err != nil {
		t.Fatalf("写输出失败：%v", err)
	}
}
