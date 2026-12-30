package main

import (
	"context"
	"errors"

	"github.com/Downvid/downvid/app/internal/parse"
	"github.com/Downvid/downvid/app/internal/pluginhost"
)

// resolveHit 是插件认领并解析成功时的输出。
type resolveHit struct {
	Matched  bool             `json:"matched"`
	PluginID string           `json:"pluginId"`
	Info     *parse.VideoInfo `json:"info"`
}

// resolveMiss 表示没有插件认领这个链接（正常路径，调用方继续走原有解析）。
type resolveMiss struct {
	Matched bool `json:"matched"`
}

// resolveFailure 表示插件出错（调用方不应因此阻断原有解析链路）。
type resolveFailure struct {
	Error string `json:"error"`
}

// resolve 依次询问已安装插件。
//
// 行为以桌面端 App.tryPlugins（app/plugins.go）为准：
//   - 没装插件 → {"matched":false}
//   - 没有插件认领（pluginhost.ErrNoPluginMatched）→ {"matched":false}，正常路径
//   - 插件出错 → {"error":"..."}，调用方应继续尝试其他解析路径
//   - 有插件认领 → {"matched":true,"pluginId":"...","info":<parse.VideoInfo>}
func (c cliOptions) resolve(url string) any {
	host := c.host()
	if !host.HasPlugins() {
		return resolveMiss{}
	}

	// 略小于宿主总时限：插件内部还有 20 秒单次超时，这里兜住「插件数量多、
	// 逐个超时」把整次解析拖到分钟级。
	ctx, cancel := context.WithTimeout(context.Background(), resolveTimeout)
	defer cancel()

	res, pluginID, err := host.Resolve(ctx, url)
	if err != nil {
		if errors.Is(err, pluginhost.ErrNoPluginMatched) {
			return resolveMiss{}
		}
		return resolveFailure{Error: err.Error()}
	}
	return resolveHit{Matched: true, PluginID: pluginID, Info: pluginResultToInfo(res, url)}
}

// pluginResultToInfo 把插件结果转成界面认识的 VideoInfo。
//
// 与桌面端 app/plugins.go 的 pluginResultToInfo 逐字段一致（显式转换，不走
// JSON 往返）：插件没给 webpageURL 回落到入参 url，没给标题回落到「未知标题」。
func pluginResultToInfo(r *pluginhost.Result, url string) *parse.VideoInfo {
	formats := make([]parse.Format, 0, len(r.RawFormats()))
	for _, f := range r.RawFormats() {
		formats = append(formats, parse.Format{
			FormatID: f.FormatID,
			Quality:  f.Quality,
			Ext:      f.Ext,
			Filesize: f.Filesize,
			Width:    f.Width,
			Height:   f.Height,
			FPS:      f.FPS,
			HasAudio: f.HasAudio,
		})
	}

	pageURL := r.WebpageURL
	if pageURL == "" {
		pageURL = url
	}
	title := r.Title
	if title == "" {
		title = "未知标题"
	}

	return &parse.VideoInfo{
		ID:          r.ID,
		Title:       title,
		Description: r.Description,
		Thumbnail:   r.Thumbnail,
		Duration:    r.Duration,
		Uploader:    r.Uploader,
		WebpageURL:  pageURL,
		Formats:     formats,
		// 直链原样带过去：有它时下载走 fetch 直连，不经过 yt-dlp
		DirectURL:   r.DirectURL,
		ParseNotice: r.Notice,
	}
}
