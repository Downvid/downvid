package history

import (
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
)

const previewPrefix = "/_downvid/history-preview/"

// PreviewCache 是桌面历史的可重建缓存。原始 data URL 仍留在历史 JSON，
// 只在传给 WebView 的记录中替换成短引用。
type PreviewCache struct {
	Dir string
}

var previewTypes = map[string]string{
	"jpg": "image/jpeg", "png": "image/png", "gif": "image/gif",
	"webp": "image/webp", "avif": "image/avif", "apng": "image/apng",
	"bmp": "image/bmp", "ico": "image/x-icon",
}

// Project 将受支持的内嵌图片按原始字节写入缓存。远程 URL 不发生变化。
func (c PreviewCache) Project(record Record) Record {
	raw, inline := strings.CutPrefix(record.Thumbnail, "data:")
	if !inline || c.Dir == "" {
		return record
	}
	// 缓存不可用或遇到旧格式时，仍显示小图；不重新把大字符串压进前端。
	fallback := record
	if len(record.Thumbnail) > 32<<10 {
		fallback.Thumbnail = ""
	}
	meta, data, present := strings.Cut(raw, ",")
	mime, encoded := strings.CutSuffix(meta, ";base64")
	// 覆盖历史中现有的 8 MiB 原图上限，同时限制异常历史数据的磁盘开销。
	if !present || !encoded || len(data) == 0 || len(data) > base64.StdEncoding.EncodedLen(8<<20) {
		return fallback
	}
	var ext string
	for candidate, typ := range previewTypes {
		if typ == mime {
			ext = candidate
			break
		}
	}
	if ext == "" {
		return fallback
	}
	digest := sha256.Sum256([]byte(record.Thumbnail))
	name := hex.EncodeToString(digest[:]) + "." + ext
	if err := c.cacheImage(name, data); err != nil {
		return fallback
	}
	record.Thumbnail = previewPrefix + name
	return record
}

// Absorb 把内嵌的 data URL 落成缓存文件，并在记录里换成短引用。
//
// 与 Project 的区别：Project 只改「传给界面」的那份副本，原始 data URL
// 仍会写进 `download-history.json`；Absorb 直接**把原文替换掉**，用于写入前。
//
// 为什么必须这么做：一条 8K 视频的封面 data URL 有 350 KB，历史里存上两三条
// 就是 750 KB。每次下载完成都要完整解析 + 重写这个文件，打开历史页也要再解析
// 一遍——纯属把大字符串在磁盘与 JSON 之间搬来搬去。换成短引用后只有几 KB。
func (c PreviewCache) Absorb(record Record) Record {
	if c.Dir == "" || !strings.HasPrefix(record.Thumbnail, "data:") {
		return record
	}
	projected := c.Project(record)
	// Project 失败时会把超长 data URL 清空；这里保留空串（比写回 350KB 好），
	// 封面本身是可重建的缓存。
	return projected
}

func (c PreviewCache) cacheImage(name, data string) error {
	target := filepath.Join(c.Dir, name)
	if st, err := os.Lstat(target); err == nil && st.Mode().IsRegular() && st.Size() > 0 {
		return nil
	}
	if err := os.MkdirAll(c.Dir, 0o700); err != nil {
		return err
	}
	f, err := os.CreateTemp(c.Dir, ".preview-*.tmp")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	_, copyErr := io.Copy(f, base64.NewDecoder(base64.StdEncoding, strings.NewReader(data)))
	closeErr := f.Close()
	if copyErr != nil {
		return copyErr
	}
	if closeErr != nil {
		return closeErr
	}
	return os.Rename(f.Name(), target)
}

func previewType(name string) string {
	hash, ext, ok := strings.Cut(name, ".")
	if !ok || len(hash) != sha256.Size*2 {
		return ""
	}
	for _, ch := range hash {
		if !(ch >= '0' && ch <= '9' || ch >= 'a' && ch <= 'f') {
			return ""
		}
	}
	return previewTypes[ext]
}

// Prune 删除当前历史已不再引用的缓存文件，只处理本应用生成的文件名。
func (c PreviewCache) Prune(records []Record) {
	if c.Dir == "" {
		return
	}
	keep := make(map[string]bool, len(records))
	for _, r := range records {
		if name, ok := strings.CutPrefix(r.Thumbnail, previewPrefix); ok {
			keep[name] = true
		}
	}
	entries, _ := os.ReadDir(c.Dir)
	for _, entry := range entries {
		if name := entry.Name(); !entry.IsDir() && previewType(name) != "" && !keep[name] {
			_ = os.Remove(filepath.Join(c.Dir, name))
		}
	}
}

// ServeHTTP 仅提供缓存目录内的光栅图片，不代理网页或任意文件路径。
func (c PreviewCache) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	name, ok := strings.CutPrefix(r.URL.Path, previewPrefix)
	mime := previewType(name)
	if c.Dir == "" || !ok || mime == "" || r.Method != http.MethodGet && r.Method != http.MethodHead {
		http.NotFound(w, r)
		return
	}
	root, err := os.OpenRoot(c.Dir)
	if err != nil {
		http.NotFound(w, r)
		return
	}
	defer root.Close()
	f, err := root.Open(name)
	if err != nil {
		http.NotFound(w, r)
		return
	}
	defer f.Close()
	info, err := f.Stat()
	if err != nil || !info.Mode().IsRegular() {
		http.NotFound(w, r)
		return
	}
	w.Header().Set("Content-Type", mime)
	w.Header().Set("X-Content-Type-Options", "nosniff")
	w.Header().Set("Content-Security-Policy", "default-src 'none'; sandbox")
	w.Header().Set("Cache-Control", "private, max-age=3600, immutable")
	http.ServeContent(w, r, name, info.ModTime(), f)
}

// DataURL 安全读取预览缓存图片并转为 data URL（用于开发模式等 HTTP 路径不可达时的兜底）。
func (c PreviewCache) DataURL(path string) string {
	name, ok := strings.CutPrefix(path, previewPrefix)
	mime := previewType(name)
	if c.Dir == "" || !ok || mime == "" {
		return ""
	}
	root, err := os.OpenRoot(c.Dir)
	if err != nil {
		return ""
	}
	defer root.Close()
	f, err := root.Open(name)
	if err != nil {
		return ""
	}
	defer f.Close()
	info, err := f.Stat()
	if err != nil || !info.Mode().IsRegular() || info.Size() > (8<<20) {
		return ""
	}
	data, err := io.ReadAll(io.LimitReader(f, (8<<20)+1))
	if err != nil || len(data) == 0 || len(data) > (8<<20) {
		return ""
	}
	return "data:" + mime + ";base64," + base64.StdEncoding.EncodeToString(data)
}
