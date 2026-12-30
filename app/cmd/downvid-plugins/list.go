package main

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/Downvid/downvid/app/internal/netx"
	"github.com/Downvid/downvid/app/internal/pluginhost"
)

// pluginEntryView 是插件列表里的一条，供界面渲染。
//
// 与桌面端 app/plugins_bindings.go 的 PluginEntryView **逐字段逐 JSON 名对齐**：
// 前端只读这个结构（见 app/frontend/src/lib/types.ts 的 PluginEntry）。
type pluginEntryView struct {
	ID          string   `json:"id"`
	Name        string   `json:"name"`
	Description string   `json:"description,omitempty"`
	Repo        string   `json:"repo"`
	Author      string   `json:"author,omitempty"`
	Sites       []string `json:"sites,omitempty"`
	// Icon 是 emoji 或 http(s) 图片地址；空则界面用名称首字。
	Icon string `json:"icon,omitempty"`
	// Version 是索引里记录的最新版本。
	Version string `json:"version,omitempty"`
	// InstalledVersion 是本机已安装的版本（未装时为空）。
	InstalledVersion string `json:"installedVersion,omitempty"`
	// Installed 表示本机 plugins/<id> 目录存在且含 plugin.json。
	Installed bool `json:"installed"`
	// BlockedReason 非空表示**不允许安装**（当前只用于风险声明不达标）。
	BlockedReason string `json:"blockedReason,omitempty"`
	// LoadError 非空表示目录在但加载失败（契约不符、语法错误等）。
	LoadError string `json:"loadError,omitempty"`
}

// pluginListView 是插件页的完整数据（同桌面端 PluginListView）。
type pluginListView struct {
	Entries []pluginEntryView `json:"entries"`
	// IndexError 非空表示拉取索引失败；此时 Entries 仍带上已安装的插件。
	IndexError string `json:"indexError,omitempty"`
	// Dir 是插件目录，界面用来提示用户「手动放到这里」。
	Dir string `json:"dir"`
}

// pluginProgress 是安装/更新进度行（同桌面端 PluginProgress）。
type pluginProgress struct {
	ID      string `json:"id"`
	Stage   string `json:"stage"` // resolving / downloading / installing / done / error
	Message string `json:"message,omitempty"`
}

// list 返回插件列表：索引里的条目 + 本机已安装的那些。
//
// 行为以桌面端 App.ListPlugins 为准（app/plugins_bindings.go）：
//   - 以索引为主，再把「装了但索引里没有」的插件补在后面；
//   - 拉索引失败记入 IndexError，但已安装的插件仍要列出来（断网可见）；
//   - 本机已装版本号、风险声明拦截原因、加载失败原因都填进去。
func (c cliOptions) list() pluginListView {
	// Entries 初始化为空切片而不是 nil：前端把它当数组遍历，serialize 成 null 会炸。
	view := pluginListView{Dir: c.pluginsDir(), Entries: []pluginEntryView{}}

	installed := installedPluginDirs(c.pluginsDir())

	// 拉索引：走代理设置，与桌面端一致（否则需要代理的网络下永远空列表）
	client, err := netx.Client(c.proxy, 20*time.Second)
	ctx := context.Background()
	if err != nil {
		view.IndexError = err.Error()
	} else {
		var cancel context.CancelFunc
		ctx, cancel = context.WithTimeout(ctx, 30*time.Second)
		defer cancel()
		if idx, err := pluginhost.FetchIndex(ctx, client, pluginhost.IndexURL); err != nil {
			view.IndexError = err.Error()
		} else {
			for _, e := range idx.Plugins {
				view.Entries = append(view.Entries, pluginEntryView{
					ID: e.ID, Name: e.Name, Description: e.Description,
					Repo: e.Repo, Author: e.Author, Sites: e.Sites,
					Icon:      e.Icon,
					Version:   e.Version,
					Installed: installed[e.ID],
				})
			}
		}
	}

	// 索引里没有、但本机装了的：补上（开发态与索引滞后都能覆盖）。
	// 与桌面端唯一的差别：按 id 排序——map 遍历顺序是随机的，而这是一次性
	// CLI 的输出，稳定顺序便于复现与测试。
	seen := map[string]bool{}
	for _, e := range view.Entries {
		seen[e.ID] = true
	}
	var extra []string
	for id := range installed {
		if !seen[id] {
			extra = append(extra, id)
		}
	}
	sort.Strings(extra)
	for _, id := range extra {
		view.Entries = append(view.Entries, pluginEntryView{
			ID: id, Name: id, Installed: true,
			Description: "本机已安装（不在索引中）",
		})
	}

	// 本机已装版本的版本号：界面用它判断「可更新」
	for i := range view.Entries {
		if view.Entries[i].Installed {
			view.Entries[i].InstalledVersion = readInstalledPluginVersion(c.pluginsDir(), view.Entries[i].ID)
		}
	}

	markDisclaimerBlocks(ctx, client, view.Entries)

	// 加载失败的原因填进去，让「已安装但没生效」可见
	host := c.host()
	errs := host.Errors()
	for i := range view.Entries {
		if why, ok := errs[view.Entries[i].ID]; ok {
			view.Entries[i].LoadError = why
		}
	}
	return view
}

// markDisclaimerBlocks 把「风险声明不达标」的插件标成不可安装。
//
// 并发查（与桌面端同一套逻辑）：每个插件拉一个 README，串行 20 个插件就是
// 20 次往返。单个失败不影响其他——读不到 README 时不标记，真正的拦截在安装
// 那一步还会再查。
func markDisclaimerBlocks(ctx context.Context, client *http.Client, entries []pluginEntryView) {
	const workers = 6
	sem := make(chan struct{}, workers)
	var wg sync.WaitGroup

	for i := range entries {
		e := &entries[i]
		if e.Installed || e.Repo == "" {
			continue
		}
		wg.Add(1)
		sem <- struct{}{}
		go func() {
			defer wg.Done()
			defer func() { <-sem }()
			err := pluginhost.VerifyRepoDisclaimer(ctx, client, e.Repo)
			var de *pluginhost.DisclaimerError
			if errors.As(err, &de) {
				// 这里只写行内列表需要的简短原因；完整做法在安装时给出
				e.BlockedReason = de.Reason
			}
		}()
	}
	wg.Wait()
}

// installedPluginDirs 返回本机 plugins 目录下已有的插件 id。
//
// 只列目录不看内容：能列出目录就说明「装过」，至于能不能加载由 host 判断。
func installedPluginDirs(pluginsDir string) map[string]bool {
	out := map[string]bool{}
	entries, err := os.ReadDir(pluginsDir)
	if err != nil {
		return out
	}
	for _, e := range entries {
		if e.IsDir() && e.Name()[0] != '.' {
			out[e.Name()] = true
		}
	}
	return out
}

// readInstalledPluginVersion 读本机插件的版本号。
//
// 读失败返回空串而不是报错：版本号只用于「能否更新」的提示，
// 读不到时界面显示「已安装」，不影响使用。
func readInstalledPluginVersion(pluginsDir, id string) string {
	if !pluginhost.ValidPluginID(id) {
		return ""
	}
	raw, err := os.ReadFile(filepath.Join(pluginsDir, id, "plugin.json"))
	if err != nil {
		return ""
	}
	var m struct {
		Version string `json:"version"`
	}
	if err := json.Unmarshal(raw, &m); err != nil {
		return ""
	}
	return strings.TrimSpace(m.Version)
}
