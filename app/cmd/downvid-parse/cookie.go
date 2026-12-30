package main

// Cookie 状态：桌面端 App.GetCookieStatus 的无头版本。

import (
	"github.com/Downvid/downvid/app/internal/appdir"
	"github.com/Downvid/downvid/app/internal/cookie"
	"github.com/Downvid/downvid/app/internal/settings"
)

// cookieStatus 返回当前机器的 Cookie 可用状态（同 cookie.Status）。
//
// 与 App.GetCookieStatus 逐条一致：
//   - 先读设置；只有 cookieMode == "manual" 才把 cookiesFile 当作手动文件
//   - 手动文件存在且非空才算 manual（大小写/空格按原样，不 trim——桌面端也没 trim）
//   - 快照年龄、最近成功浏览器、已安装浏览器列表都来自 cookie.Manager
//
// 唯一与桌面端输出的差异：availableBrowsers 在没有可用浏览器时是空数组 `[]`
// 而不是 `null`（前端按 string[] 消费，null 会让界面代码自己去兜）。
func (c cliOptions) cookieStatus() cookie.Status {
	manualFile := ""
	store := settings.NewStore(appdir.SettingsPath(c.dataDir))
	if st, err := store.Load(); err != nil {
		c.logf("读取设置失败，按无手动 Cookie 处理：%v", err)
	} else if st.CookieMode == "manual" {
		manualFile = st.CookiesFile
	}

	status := cookie.NewManager(c.dataDir).GetCookieStatus(manualFile)
	if status.AvailableBrowsers == nil {
		status.AvailableBrowsers = []string{}
	}
	return status
}
