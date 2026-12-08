package jsruntime

// 与 Rust 版的对拍：候选表、版本判定、Electron 排除。
//
// 候选表的错法都是「静默」的：某个平台上装好的 Node 找不到，用户只会看到
// 「需要 Node.js 22+」，而终端里 `node -v` 明明是 v22。这类分支在真机上跑不出
// 别的平台，只能靠注入环境对拍。
//
// 由 `scripts/crosscheck-jsruntime.mjs` 驱动。

import (
	"encoding/json"
	"fmt"
	"os"
	"testing"
)

type rustCheckCase struct {
	Kind  string            `json:"kind"`
	Name  string            `json:"name"`
	Goos  string            `json:"goos"`
	Vars  map[string]string `json:"vars"`
	Home  string            `json:"home"`
	Dirs  map[string][]struct {
		Name  string `json:"Name"`
		IsDir bool   `json:"IsDir"`
	} `json:"dirs"`
	Runtime string `json:"runtime"`
	Output  string `json:"output"`
	Path    string `json:"path"`
}

func TestCrosscheckRustDump(t *testing.T) {
	out := os.Getenv("DOWNVID_CROSSCHECK_JSRT_OUT")
	if out == "" {
		t.Skip("只在 crosscheck-jsruntime.mjs 里运行")
	}
	path := os.Getenv("DOWNVID_CROSSCHECK_JSRT_IN")
	if path == "" {
		t.Fatal("缺少 DOWNVID_CROSSCHECK_JSRT_IN")
	}

	raw, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("读取 fixture 失败：%v", err)
	}
	var fixture struct {
		Cases []rustCheckCase `json:"cases"`
	}
	if err := json.Unmarshal(raw, &fixture); err != nil {
		t.Fatalf("fixture 不是合法 JSON：%v", err)
	}

	rows := make([]map[string]any, 0, len(fixture.Cases))
	for _, c := range fixture.Cases {
		row := map[string]any{"name": c.Name, "kind": c.Kind}
		switch c.Kind {
		case "candidates":
			dirs := c.Dirs
			vars := c.Vars
			list := Candidates(Env{
				GOOS:   c.Goos,
				Getenv: func(k string) string { return vars[k] },
				Home:   c.Home,
				ReadDir: func(dir string) ([]Entry, error) {
					names, ok := dirs[dir]
					if !ok {
						return nil, fmt.Errorf("ENOENT: %s", dir)
					}
					entries := make([]Entry, 0, len(names))
					for _, n := range names {
						entries = append(entries, Entry{Name: n.Name, IsDir: n.IsDir})
					}
					return entries, nil
				},
			})
			if list == nil {
				list = []Candidate{}
			}
			row["candidates"] = list
		case "version":
			row["version"] = SupportedVersion(c.Runtime, c.Output)
		case "looks-like-node":
			row["looksLikeNode"] = LooksLikeNode(c.Path)
		default:
			t.Fatalf("未知 kind=%q", c.Kind)
		}
		rows = append(rows, row)
	}

	data, err := json.MarshalIndent(rows, "", "  ")
	if err != nil {
		t.Fatalf("序列化失败：%v", err)
	}
	if err := os.WriteFile(out, data, 0o644); err != nil {
		t.Fatalf("写输出失败：%v", err)
	}
}
