package parse

import (
	"errors"
	"strings"
	"testing"
)

// 不属于作品的抖音网址不应被截断成另一个 ID，也不应尝试其他解析器。
func TestDouyinUnsupportedURLDoesNotFallBack(t *testing.T) {
	p := NewParser()
	_, err := p.Parse(ParseOptions{
		URL:       "https://www.douyin.com/video/7300000000000000000.invalid",
		YtdlpPath: "/nonexistent/yt-dlp-should-not-be-called",
	})
	if err == nil || ClassifyParseError(err.Error()) != KindUnsupportedURL {
		t.Fatalf("非作品地址应直接报不支持，实际 %v", err)
	}
}

// 快手的失败同理：上游没有 Kuaishou extractor，回落只会得到 `Unsupported URL`。
func TestKuaishouFailureDoesNotFallBack(t *testing.T) {
	p := NewParser()
	_, err := p.Parse(ParseOptions{
		URL:       "https://www.kuaishou.com/short-video/3xinvalid.invalid",
		YtdlpPath: "/nonexistent/yt-dlp-should-not-be-called",
		Timeout:   -1,
	})
	if err == nil {
		t.Fatal("无效 ID 不该解析成功")
	}
	want := "[[parse-error:" + string(KindUnsupportedURL) + "]]"
	if msg := err.Error(); !strings.Contains(msg, want) {
		t.Fatalf("快手失败应报 %s（上游无 extractor），got %q", want, msg)
	}
}

// platformBlockedError 的文案不许泄漏 cause（原始响应里可能带 URL/token）。
func TestPlatformBlockedErrorHidesCause(t *testing.T) {
	secret := "https://cdn.example.invalid/?token=fixture-secret-sentinel"
	err := platformBlockedError(KindPlatformBlocked, "抖音", errors.New(secret))
	if strings.Contains(err.Error(), "fixture-secret-sentinel") {
		t.Fatalf("错误文案不该透出原始响应：%q", err.Error())
	}
	// 但 cause 要能穿透，方便上层判断
	if !strings.Contains(errors.Unwrap(err).Error(), "fixture-secret-sentinel") {
		t.Error("cause 应保留在错误链里")
	}
	if !strings.Contains(err.Error(), "抖音") {
		t.Error("文案应点明是哪个平台")
	}
}
