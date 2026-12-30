// Command downvid-plugins 是 DownVid 插件宿主的 Go 子进程。
//
// ## 为什么插件宿主留在 Go
//
// 插件运行时（mygo-plugin，内含 moejs 的 JS 引擎）只在 Go 侧实现，见
// docs/provenance/decisions.md 的 ADR-006。Tauri 外壳不重写一份插件引擎，
// 而是把插件列表、安装/更新/卸载与解析交给本命令，自己只做转发。
//
// ## 输出约定
//
// stdout 是机器可读的（JSON / NDJSON），stderr 是人类日志。
//
//		downvid-plugins list      --data-dir <dir> [--proxy <url>] [--app-version <v>]
//		downvid-plugins install   <id>  --data-dir <dir> [--proxy <url>] [--app-version <v>]
//		downvid-plugins update    <id>  --data-dir <dir> [--proxy <url>] [--app-version <v>]
//		downvid-plugins uninstall <id>  --data-dir <dir> [--proxy <url>] [--app-version <v>]
//		downvid-plugins resolve   <url> --data-dir <dir> [--proxy <url>] [--app-version <v>]
//
//	  - list：一行 JSON，与桌面端 PluginListView 同形状（entries / indexError / dir）。
//	  - install / update：NDJSON，进度行同 PluginProgress（id / stage / message），
//	    最后一行为 {"ok":true} 或 {"ok":false,"error":"..."}；失败退出码 1。
//	  - uninstall：一行 {"ok":true} 或 {"ok":false,"error":"..."}；失败退出码 1。
//	  - resolve：一行 {"matched":true,"pluginId":"...","info":{...}}、{"matched":false"}
//	    或 {"error":"..."}。
//
// 目录约定与桌面端一致：插件根目录 <data-dir>/plugins，插件数据 <data-dir>/plugin-data
// （<data-dir> 即 userData）。
package main

import (
	"encoding/json"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/Downvid/downvid/app/internal/pluginhost"
)

// devVersion 是未注入版本号时的默认值，与桌面端 app.go 的 version 默认一致。
const devVersion = "0.0.0-dev"

// 与桌面端 plugins.go 的 pluginHost() 保持同样的参数。
const (
	// 单次插件调用 20 秒：解析插件要联网，但超过 20 秒基本是挂住了。
	hostCallTimeout = 20 * time.Second
	// 一次 resolve 的总时限：插件数量多时，逐个超时不能把整次解析拖到分钟级。
	resolveTimeout = 30 * time.Second
)

func main() {
	os.Exit(run(os.Args[1:], os.Stdout, os.Stderr))
}

func usage(w io.Writer) {
	fmt.Fprint(w, `downvid-plugins — DownVid 插件宿主子进程

  list      输出插件列表（一行 JSON，同 PluginListView）
  install   从索引安装一个插件（NDJSON 进度 + 结果行）
  update    删旧目录后重装（语义同 install）
  uninstall 卸载插件（只删 plugins/<id>，保留 plugin-data/<id>）
  resolve   让已安装插件解析链接（一行 JSON）

所有子命令都接受：
  --data-dir <dir>      userData 目录（必填）；插件在 <dir>/plugins，数据在 <dir>/plugin-data
  --proxy <url>         拉索引 / 校验声明 / 下载用的代理
  --app-version <v>     当前应用版本（用于插件 minAppVersion 校验）
`)
}

// cliOptions 是三个公共参数。目录约定与桌面端 pluginHostDir()/pluginDataDir() 一致。
type cliOptions struct {
	dataDir    string
	proxy      string
	appVersion string
}

func (c cliOptions) pluginsDir() string    { return filepath.Join(c.dataDir, "plugins") }
func (c cliOptions) pluginDataDir() string { return filepath.Join(c.dataDir, "plugin-data") }

// host 构造插件宿主（每次进程调用都是新进程，等价于桌面端首次初始化 + Reload）。
func (c cliOptions) host() *pluginhost.Host {
	return pluginhost.New(pluginhost.HostOptions{
		Dir:        c.pluginsDir(),
		DataDir:    c.pluginDataDir(),
		AppVersion: c.appVersion,
		// 与桌面端一致：nil 表示按插件 manifest 的 permissions.network 逐条放行，
		// 而不是「全都允许」。
		CallTimeout: hostCallTimeout,
		Allowed:     nil,
	})
}

// parseArgs 把位置参数与 --name value / --name=value 分开。
//
// 标准库 flag 遇到第一个位置参数就停止，而协议里位置参数写在子命令之后
// （`install <id> --data-dir ...`），所以这里自己分拣。
func parseArgs(args []string) (cliOptions, []string, error) {
	opts := cliOptions{appVersion: devVersion}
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
		case "data-dir", "proxy", "app-version":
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
			case "proxy":
				opts.proxy = value
			case "app-version":
				opts.appVersion = value
			}
		default:
			return opts, nil, fmt.Errorf("未知参数：--%s", name)
		}
	}
	if strings.TrimSpace(opts.appVersion) == "" {
		opts.appVersion = devVersion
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
		fmt.Fprintf(stderr, "downvid-plugins: %v\n", err)
		usage(stderr)
		return 2
	}
	if strings.TrimSpace(opts.dataDir) == "" {
		fmt.Fprintf(stderr, "downvid-plugins: %s 需要 --data-dir <dir>\n", command)
		usage(stderr)
		return 2
	}

	switch command {
	case "list":
		if len(positionals) != 0 {
			return usageError(stderr, "list 不接受位置参数")
		}
		if err := writeJSON(stdout, opts.list()); err != nil {
			fmt.Fprintf(stderr, "downvid-plugins: 写出插件列表失败：%v\n", err)
			return 1
		}
		return 0

	case "install", "update":
		if len(positionals) != 1 {
			return usageError(stderr, command+" 需要一个插件 id")
		}
		emit := func(p pluginProgress) { _ = writeJSON(stdout, p) }
		if command == "install" {
			err = opts.install(positionals[0], emit)
		} else {
			err = opts.update(positionals[0], emit)
		}
		return emitResult(stdout, stderr, command, err)

	case "uninstall":
		if len(positionals) != 1 {
			return usageError(stderr, "uninstall 需要一个插件 id")
		}
		return emitResult(stdout, stderr, command, opts.uninstall(positionals[0]))

	case "resolve":
		if len(positionals) != 1 {
			return usageError(stderr, "resolve 需要一个链接")
		}
		url := strings.TrimSpace(positionals[0])
		if url == "" {
			return usageError(stderr, "resolve 需要一个非空链接")
		}
		if err := writeJSON(stdout, opts.resolve(url)); err != nil {
			fmt.Fprintf(stderr, "downvid-plugins: 写出解析结果失败：%v\n", err)
			return 1
		}
		return 0

	default:
		fmt.Fprintf(stderr, "downvid-plugins: 未知子命令：%s\n", command)
		usage(stderr)
		return 2
	}
}

func usageError(stderr io.Writer, message string) int {
	fmt.Fprintf(stderr, "downvid-plugins: %s\n", message)
	usage(stderr)
	return 2
}

// commandResult 是 install / update / uninstall 的最后一行。
type commandResult struct {
	OK    bool   `json:"ok"`
	Error string `json:"error,omitempty"`
}

func emitResult(stdout, stderr io.Writer, command string, err error) int {
	if err != nil {
		fmt.Fprintf(stderr, "downvid-plugins: %s 失败：%v\n", command, err)
		_ = writeJSON(stdout, commandResult{OK: false, Error: err.Error()})
		return 1
	}
	if writeErr := writeJSON(stdout, commandResult{OK: true}); writeErr != nil {
		fmt.Fprintf(stderr, "downvid-plugins: 写出结果失败：%v\n", writeErr)
		return 1
	}
	return 0
}

func writeJSON(w io.Writer, v any) error {
	return json.NewEncoder(w).Encode(v)
}
