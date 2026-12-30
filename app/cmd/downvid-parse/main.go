// Command downvid-parse 是 DownVid 的解析子进程。
//
// ## 为什么解析还留在 Go
//
// ADR-006：Rust 外壳不重写内建平台解析（抖音 API / 抖音 CDP 无头兜底 / 快手）与
// Cookie 自动模式（浏览器 Cookie 提取 + 快照轮换），这两块留在 Go 侧。外壳只做转发：
// 插件优先仍在 Rust 里先问，没命中再把链接交给本命令。
//
// ## 输出约定
//
// stdout 是机器可读的（一行 JSON），stderr 是人类日志。
//
//		downvid-parse parse         --data-dir <dir> --url <url> [--proxy <url>] [--ytdlp <path>]
//		downvid-parse cookie-status --data-dir <dir>
//
//	  - parse：一行 `{"ok":true,"info":{...}}`（`parse.VideoInfo` 的 JSON 形状）或
//	    `{"ok":false,"error":"<带 [[parse-error:kind]] / [[deps-missing:xxx]] 标记的文案>"}`。
//	    语义等于桌面端 `App.Parse(url, proxy)` **去掉插件优先那一段**：直链判断、
//	    内建抖音/快手解析（含 CDP 兜底）、Cookie 管理器的 attempts 循环与快照提升、
//	    yt-dlp 执行与 JS 运行时选择。成功与解析失败都退出 0（看 JSON 的 ok 字段），
//	    参数误用退出 2。
//	  - cookie-status：一行 JSON，与前端 `CookieStatus` 同形（即 `cookie.Status`），
//	    语义等于桌面端 `App.GetCookieStatus()`。
//
// <data-dir> 即 userData：设置读 `<data-dir>/settings.json`，解析缓存落
// `<data-dir>/parse-cache`，Cookie 快照在 `<data-dir>/ytdlp-cookies`
// （与桌面端 `appdir` 的约定一致）。
package main

import (
	"encoding/json"
	"fmt"
	"io"
	"log"
	"os"
	"strings"

	"github.com/Downvid/downvid/app/internal/parse"
)

func main() {
	os.Exit(run(os.Args[1:], os.Stdout, os.Stderr))
}

func usage(w io.Writer) {
	fmt.Fprint(w, `downvid-parse — DownVid 解析子进程

  parse          解析一个链接：一行 {"ok":true,"info":{...}} 或 {"ok":false,"error":"..."}
  cookie-status  当前 Cookie 可用状态：一行 JSON（同前端 CookieStatus）

参数：
  --data-dir <dir>  userData 目录（必填）：settings.json / parse-cache / ytdlp-cookies 都在这
  --url <url>       parse 的链接（parse 必填）
  --proxy <url>     生效代理（不传则按 settings.json 的 proxy，并尊重 bypassProxy）
  --ytdlp <path>    yt-dlp 可执行文件（不传则按 settings.depPaths → 托管目录 → PATH 自己找）

退出码：成功与解析失败都是 0（看 JSON 的 ok 字段），参数误用 2。
`)
}

// defaultParseTimeout 与桌面端 App.Parse 的 90 秒一致。
const defaultParseTimeout = 90

// cliOptions 是公共参数。dataDir 即 userData（与桌面端 App.dataDir 同一个目录）。
type cliOptions struct {
	dataDir string
	url     string
	proxy   string
	ytdlp   string
	// log 是 stderr 上的人类日志；nil 表示不记（单测里用不到）。
	log func(format string, args ...any)
}

func parseArgs(args []string) (cliOptions, []string, error) {
	var opts cliOptions
	var positional []string
	for i := 0; i < len(args); i++ {
		a := args[i]
		if a == "--" {
			positional = append(positional, args[i+1:]...)
			break
		}
		if !strings.HasPrefix(a, "--") {
			positional = append(positional, a)
			continue
		}
		name := strings.TrimPrefix(a, "--")
		value := ""
		hasValue := false
		if idx := strings.IndexByte(name, '='); idx >= 0 {
			name, value, hasValue = name[:idx], name[idx+1:], true
		}
		switch name {
		case "data-dir", "url", "proxy", "ytdlp":
			if !hasValue {
				if i+1 >= len(args) {
					return opts, nil, fmt.Errorf("参数 --%s 缺少取值", name)
				}
				i++
				value = args[i]
			}
			switch name {
			case "data-dir":
				opts.dataDir = value
			case "url":
				opts.url = value
			case "proxy":
				opts.proxy = value
			case "ytdlp":
				opts.ytdlp = value
			}
		default:
			return opts, nil, fmt.Errorf("未知参数：--%s", name)
		}
	}
	return opts, positional, nil
}

func run(args []string, stdout, stderr io.Writer) int {
	if len(args) == 0 {
		usage(stderr)
		return 2
	}
	command := args[0]
	if command == "help" || command == "--help" || command == "-h" {
		usage(stdout)
		return 0
	}

	opts, positionals, err := parseArgs(args[1:])
	if err != nil {
		fmt.Fprintf(stderr, "downvid-parse: %v\n", err)
		usage(stderr)
		return 2
	}
	opts.log = log.New(stderr, "downvid-parse: ", log.LstdFlags).Printf

	if len(positionals) != 0 {
		fmt.Fprintf(stderr, "downvid-parse: %s 不接受位置参数\n", command)
		usage(stderr)
		return 2
	}
	if strings.TrimSpace(opts.dataDir) == "" {
		fmt.Fprintf(stderr, "downvid-parse: %s 需要 --data-dir <dir>\n", command)
		usage(stderr)
		return 2
	}

	switch command {
	case "parse":
		url := strings.TrimSpace(opts.url)
		if url == "" {
			fmt.Fprintln(stderr, "downvid-parse: parse 需要 --url <url>")
			usage(stderr)
			return 2
		}
		if err := writeJSON(stdout, opts.parse(url)); err != nil {
			fmt.Fprintf(stderr, "downvid-parse: 写出解析结果失败：%v\n", err)
			return 1
		}
		return 0

	case "cookie-status":
		if err := writeJSON(stdout, opts.cookieStatus()); err != nil {
			fmt.Fprintf(stderr, "downvid-parse: 写出 Cookie 状态失败：%v\n", err)
			return 1
		}
		return 0

	default:
		fmt.Fprintf(stderr, "downvid-parse: 未知子命令：%s\n", command)
		usage(stderr)
		return 2
	}
}

// parseResult 是 parse 的一行输出。
//
// 成功与失败都用同一个结构：调用方只看 ok 字段，不必依赖退出码。
type parseResult struct {
	OK    bool             `json:"ok"`
	Info  *parse.VideoInfo `json:"info,omitempty"`
	Error string           `json:"error,omitempty"`
}

func writeJSON(w io.Writer, v any) error {
	return json.NewEncoder(w).Encode(v)
}
