package main

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"time"

	"github.com/Downvid/downvid/app/internal/changelog"
	"github.com/Downvid/downvid/app/internal/netx"
	"github.com/Downvid/downvid/app/internal/pluginhost"
	plugin "github.com/yxxbc/mygo-plugin"
)

// install 从索引里的一条安装插件。
//
// 行为以桌面端 App.InstallPlugin 为准（app/plugins_install.go）：
// 走 mygo-plugin 的 GitHub.Install（release zip 或默认分支源码），
// 用带代理的 HTTP 客户端，把每一步通过 emit 推给界面，装完立刻检查加载结果。
func (c cliOptions) install(id string, emit func(pluginProgress)) error {
	entry, err := c.lookupPluginEntry(id)
	if err != nil {
		return err
	}
	client, err := netx.Client(c.proxy, 5*time.Minute)
	if err != nil {
		return err
	}

	emit(pluginProgress{ID: id, Stage: "resolving", Message: "正在下载插件…"})

	dir := c.pluginsDir()
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return fmt.Errorf("创建插件目录失败：%w", err)
	}

	gh := &plugin.GitHub{Client: client}
	ctx, cancel := context.WithTimeout(context.Background(), 4*time.Minute)
	defer cancel()

	// 安装前再核一次风险声明：索引可能收录之后作者把 README 改了，
	// 而用户是**现在**才点安装。责任条款必须覆盖到实际发生的这次安装。
	if err := pluginhost.VerifyRepoDisclaimer(ctx, client, entry.Repo); err != nil {
		var de *pluginhost.DisclaimerError
		if errors.As(err, &de) {
			why := de.Reason + "\n\n" + pluginhost.DisclaimerHint
			emit(pluginProgress{ID: id, Stage: "error", Message: de.Reason})
			return errors.New("这个插件不能安装：" + why)
		}
		return fmt.Errorf("校验插件声明失败：%w", err)
	}

	emit(pluginProgress{ID: id, Stage: "downloading"})
	if _, err := gh.Install(ctx, entry.Repo, dir); err != nil {
		why := c.humanInstallError(err)
		emit(pluginProgress{ID: id, Stage: "error", Message: why})
		return errors.New(why)
	}

	// 装上了但加载失败（契约不符、语法错）要如实报，而不是显示「已安装」。
	// 桌面端在这里 Reload 已有的宿主；本命令每个进程都是新宿主，New 本身就扫描一次。
	emit(pluginProgress{ID: id, Stage: "installing"})
	host := c.host()
	if why, bad := host.Errors()[id]; bad {
		emit(pluginProgress{ID: id, Stage: "error", Message: why})
		return fmt.Errorf("已下载但未生效：%s", why)
	}

	emit(pluginProgress{ID: id, Stage: "done", Message: "已安装"})
	return nil
}

// update 重新安装以获取最新版本。
//
// 行为以桌面端 App.UpdatePlugin 为准：先删旧目录再装。
// 宿主的 Install 在目标 id 已存在时返回 ErrInstalled，不先删就永远更新不了。
// 删的是 plugins/<id>，**不动 plugin-data/<id>**（那是插件的登录态等数据）。
func (c cliOptions) update(id string, emit func(pluginProgress)) error {
	if !pluginhost.ValidPluginID(id) {
		return fmt.Errorf("插件 id 不合法：%q", id)
	}
	dir := c.pluginsDir()
	if err := os.RemoveAll(filepath.Join(dir, id)); err != nil {
		return fmt.Errorf("清理旧版本失败：%w", err)
	}
	return c.install(id, emit)
}

// uninstall 删除一个已安装的插件。
//
// 行为以桌面端 App.UninstallPlugin 为准：只删 plugins/<id>，不动 plugin-data/<id>
// （插件自己的数据，例如登录态，要清得单独做）。
func (c cliOptions) uninstall(id string) error {
	if !pluginhost.ValidPluginID(id) {
		return fmt.Errorf("插件 id 不合法：%q", id)
	}
	dir := filepath.Join(c.pluginsDir(), id)
	if err := os.RemoveAll(dir); err != nil {
		return fmt.Errorf("卸载插件失败：%w", err)
	}
	return nil
}

// lookupPluginEntry 从索引里找一条。
//
// 找不到就报错而不是「随便装一个」：id 来自界面的列表，对不上索引说明
// 索引变过或调用方在乱传参数。
func (c cliOptions) lookupPluginEntry(id string) (pluginhost.Entry, error) {
	if !pluginhost.ValidPluginID(id) {
		return pluginhost.Entry{}, fmt.Errorf("插件 id 不合法：%q", id)
	}
	client, err := netx.Client(c.proxy, 20*time.Second)
	if err != nil {
		return pluginhost.Entry{}, err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	idx, err := pluginhost.FetchIndex(ctx, client, pluginhost.IndexURL)
	if err != nil {
		return pluginhost.Entry{}, fmt.Errorf("拉取插件索引失败：%w", err)
	}
	for _, e := range idx.Plugins {
		if e.ID == id {
			return e, nil
		}
	}
	return pluginhost.Entry{}, fmt.Errorf("索引里没有 id 为 %q 的插件", id)
}

// humanInstallError 把宿主库的英文错误翻成用户能懂的话。
//
// 与桌面端 app/plugins_install.go 的 humanInstallError 逐句一致：
// 可预期的错误（版本不够、已装）逐条给中文说明，其余保留原文并加前缀。
func (c cliOptions) humanInstallError(err error) string {
	if err == nil {
		return ""
	}
	var newer *plugin.NeedsNewerApp
	if errors.As(err, &newer) {
		return fmt.Sprintf("「%s」需要 %s 或更新的 DownVid（当前 %s），请先升级应用",
			newer.Plugin, newer.Version, c.effectiveVersion())
	}
	if errors.Is(err, plugin.ErrInstalled) {
		return "该插件已安装。若要更新请点「更新」；若确认已损坏，请先卸载再装"
	}
	return "安装失败：" + err.Error()
}

// effectiveVersion 是「当前这个二进制是哪个版本」，与桌面端 app.go 的
// effectiveVersion 同一规则：--app-version 传了真实版本就用它；否则退回
// 内嵌 CHANGELOG 里最近一条已发布版本；再不行就用传入值（默认 devVersion）。
func (c cliOptions) effectiveVersion() string {
	if v := c.appVersion; v != "" && v != devVersion {
		return v
	}
	if entries, err := changelog.Local(); err == nil {
		for _, e := range entries {
			if !e.Unreleased && e.Version != "" {
				return e.Version
			}
		}
	}
	return c.appVersion
}
