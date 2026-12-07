package main

import (
	"strings"
	"testing"

	"github.com/Downvid/downvid/app/internal/update"
)

func TestDownloadUpdateRejectsStalePlan(t *testing.T) {
	app := &App{updateGeneration: 2, updateVersion: "1.14.1", updatePlan: &update.WMLPlan{}}
	for _, args := range [][2]string{{"1.14.1", "1"}, {"1.14.0", "2"}, {"1.14.1", "auto"}} {
		if res := app.DownloadUpdate(args[0], args[1]); res.OK || !strings.Contains(res.Error, "请重新检查") {
			t.Fatalf("DownloadUpdate(%q, %q) = %+v", args[0], args[1], res)
		}
	}
	if app.updatePlan == nil || app.updateDownloading {
		t.Fatal("无效请求消耗了当前计划")
	}
	app.updateDownloading = true
	if res := app.DownloadUpdate("1.14.1", "2"); res.OK {
		t.Fatal("应拒绝同时启动第二个下载")
	}
}
