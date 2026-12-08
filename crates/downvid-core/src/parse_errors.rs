//! 解析错误的分类与脱敏诊断。
//!
//! 对应 `app/internal/parse/errors.go`。这块决定两件用户能感知的事：
//!
//! 1. 用户看到的是**可行动的提示**（「需要登录」/「更新 yt-dlp」）还是一条
//!    `Error: exit status 1`；
//! 2. 「提交 Issue」按钮出不出现——出现得不对会让仓库堆满空报告。
//!
//! 分类靠两层：先认**我方自己打的标记**（`[[parse-error:xxx]]`），再按 yt-dlp
//! 的英文输出做启发式匹配。标记优先是因为它精确；启发式只是兜底。

use std::sync::LazyLock;

use regex::Regex;

/// 错误类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    UnsupportedUrl,
    InvalidUrl,
    RuntimeUnavailable,
    FormatUnavailable,
    PageReload,
    ChallengeFailed,
    Authentication,
    AccessDenied,
    Network,
    NotFound,
    RateLimit,
    /// 站点要求请求签名 / 人机验证，本应用当前拿不到。
    ///
    /// 与 [`Self::Authentication`] 分开是必须的：抖音的 403 是缺 a_bogus 签名，
    /// 快手是滑块验证。两者**配 Cookie 也解决不了**——归到 authentication 会让
    /// 用户反复去配 Cookie，而那条路是死的。
    PlatformBlocked,
    Unknown,
}

impl ErrorKind {
    /// 稳定字符串。诊断文本与界面都按它分流，改名等于改协议。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedUrl => "unsupported-url",
            Self::InvalidUrl => "invalid-url",
            Self::RuntimeUnavailable => "runtime-unavailable",
            Self::FormatUnavailable => "format-unavailable",
            Self::PageReload => "page-reload",
            Self::ChallengeFailed => "challenge-failed",
            Self::Authentication => "authentication",
            Self::AccessDenied => "access-denied",
            Self::Network => "network",
            Self::NotFound => "not-found",
            Self::RateLimit => "rate-limit",
            Self::PlatformBlocked => "platform-blocked",
            Self::Unknown => "unknown",
        }
    }

    #[allow(clippy::should_implement_trait)] // 返回 Option 而不是 Err，与 std 的 FromStr 语义不同
    pub fn from_str(value: &str) -> Option<Self> {
        Some(match value {
            "unsupported-url" => Self::UnsupportedUrl,
            "invalid-url" => Self::InvalidUrl,
            "runtime-unavailable" => Self::RuntimeUnavailable,
            "format-unavailable" => Self::FormatUnavailable,
            "page-reload" => Self::PageReload,
            "challenge-failed" => Self::ChallengeFailed,
            "authentication" => Self::Authentication,
            "access-denied" => Self::AccessDenied,
            "network" => Self::Network,
            "not-found" => Self::NotFound,
            "rate-limit" => Self::RateLimit,
            "platform-blocked" => Self::PlatformBlocked,
            "unknown" => Self::Unknown,
            _ => return None,
        })
    }

    /// 给人看的话。
    ///
    /// 文案与 Go / TS 逐字一致：界面上已经按这些文案做过截图与文档，
    /// 改动会让人以为出了别的问题。
    pub fn message(self) -> &'static str {
        match self {
            Self::UnsupportedUrl => "暂不支持该网站或链接类型",
            Self::InvalidUrl => "请输入有效的链接",
            Self::RuntimeUnavailable => {
                "YouTube 解析需要 JS 运行时：在「设置 → 运行依赖」下载 Deno（或安装 Node.js 22+）"
            }
            Self::FormatUnavailable => "未找到可下载的视频格式，请检查运行依赖或登录状态",
            Self::PageReload => "YouTube 客户端解析失败，请更新 yt-dlp 后重试",
            Self::ChallengeFailed => "YouTube 验证脚本执行失败，请检查 JS 运行时和 yt-dlp",
            Self::Authentication => "该视频需要登录或访问权限，请检查 Cookies 设置",
            Self::AccessDenied => "网站拒绝了访问请求，请检查权限或稍后重试",
            Self::Network => "网络请求失败或超时，请检查连接后重试",
            Self::NotFound => "视频不存在、不可用或已被删除",
            Self::RateLimit => "网站请求过于频繁，请稍后重试",
            Self::PlatformBlocked => {
                "该平台要求请求签名或人机验证，当前版本无法解析。请在浏览器中打开该链接后手动下载"
            }
            Self::Unknown => "无法解析该链接",
        }
    }
}

/// 我方自己的标记，两种形态都认：
///
/// * `[[parse-error:xxx]]` —— 渲染进程从主进程收到的消息里带
/// * `错误类别：xxx` —— 诊断文本里的中文形态
static MARKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\[\[parse-error:|错误类别：)([\w-]+)").unwrap());

/// 启发式规则。
///
/// **顺序有意义**：后面的规则更宽泛，放前面会把具体错误吃掉
/// （例如 `403` 同时能匹配 access-denied 与 network 的某些形态）。
static RULES: LazyLock<Vec<(ErrorKind, Regex)>> = LazyLock::new(|| {
    let rule = |kind, pattern: &str| (kind, Regex::new(pattern).unwrap());
    vec![
        rule(ErrorKind::UnsupportedUrl, r"(?i)Unsupported URL"),
        // 平台要求请求签名 / 人机验证。**必须排在 access-denied 与
        // authentication 之前**：抖音那条响应以 403 开头（会被 403 规则吃掉），
        // 快手那条带 "captcha" 字样。两条都是「配 Cookie 也没用」。
        rule(
            ErrorKind::PlatformBlocked,
            r#"(?i)ArgusSecurityPlugin|Need captcha|verification_filter|status_code"\s*:\s*11110"#,
        ),
        rule(
            ErrorKind::InvalidUrl,
            r"(?i)not a valid URL|请输入有效的链接",
        ),
        rule(
            ErrorKind::FormatUnavailable,
            r"(?i)Requested format is not available|No video formats found|Only images are available",
        ),
        rule(ErrorKind::PageReload, r"(?i)The page needs to be reloaded"),
        rule(
            ErrorKind::ChallengeFailed,
            r"(?i)challenge.*fail|signature.*fail|No supported JavaScript runtime",
        ),
        // 抖音 / 快手对「没有新鲜 cookie」的请求直接返回空，yt-dlp 原话是
        // `Fresh cookies (not necessarily logged in) are needed`：不需要登录，
        // 但必须有一次真实浏览器会话产生的 cookie。
        rule(
            ErrorKind::Authentication,
            // `only works when logged-in`（vimeo）与 `Sign in to confirm`
            // （YouTube 的反机器人页）都是「要凭证」，不是「链接坏了」。
            // 这条是跑真实链接时补的：原先 vimeo 会被判成 unknown。
            r"(?i)Sign in|private video|登录|authentication|cookies? .{0,40}needed|logged-?in",
        ),
        rule(ErrorKind::RateLimit, r"(?i)429|Too Many Requests"),
        rule(ErrorKind::AccessDenied, r"(?i)403|Forbidden"),
        rule(
            ErrorKind::Network,
            r"(?i)timed? out|timeout|network|Unable to download.*page|ConnectionError",
        ),
        rule(
            ErrorKind::NotFound,
            // yt-dlp 的原文是 `This video is unavailable`；只写 `Video unavailable`
            // 会漏掉中间那个 is（这是跑真实链接时才发现的）
            r"(?i)video (is )?unavailable|404|not found|已被删除|已被设为私享|私有视频",
        ),
    ]
});

/// 判断错误类别。
///
/// 先认标记，再走启发式：标记是我方打的，精确；启发式靠 yt-dlp 的英文输出，
/// 会随上游改文案失效——那时退化为 unknown，仍能给出可读提示。
pub fn classify(raw: &str) -> ErrorKind {
    if let Some(captures) = MARKER.captures(raw) {
        if let Some(kind) = captures
            .get(1)
            .and_then(|m| ErrorKind::from_str(m.as_str()))
        {
            return kind;
        }
    }
    for (kind, pattern) in RULES.iter() {
        if pattern.is_match(raw) {
            return *kind;
        }
    }
    ErrorKind::Unknown
}

/// 在通用分类之上补一层「站点上下文」。
///
/// 抖音 / 快手的分享短链对**匿名请求**会被重定向到站点首页，yt-dlp 收到首页
/// 地址只会说 `Unsupported URL`。那不是「不支持该网站」：
///
/// * 快手：yt-dlp 上游**没有** Kuaishou extractor，`Unsupported URL` 是字面事实，
///   与 Cookie 无关 → 保持 unsupported-url。
/// * 抖音：有 extractor，失败原因是缺签名/cookie → platform-blocked。
pub fn classify_for_url(raw: &str, page_url: &str) -> ErrorKind {
    let kind = classify(raw);
    if kind != ErrorKind::UnsupportedUrl {
        return kind;
    }
    if is_kuaishou(page_url) {
        return ErrorKind::UnsupportedUrl;
    }
    if is_douyin(page_url) {
        return ErrorKind::PlatformBlocked;
    }
    kind
}

pub fn is_douyin(url: &str) -> bool {
    url.contains("douyin.com") || url.contains("iesdouyin.com")
}

pub fn is_kuaishou(url: &str) -> bool {
    url.contains("kuaishou.com") || url.contains("chenzhongtech.com")
}

pub fn is_youtube(url: &str) -> bool {
    url.contains("youtube.com") || url.contains("youtu.be")
}

/// 诊断时能附带的版本信息。
#[derive(Debug, Clone, Default)]
pub struct Versions {
    pub ytdlp: String,
    pub runtime: String,
}

/// 限定诊断里能出现的版本号形态。
///
/// 只允许 `node@1.2.3` / `deno@1.2.3` 与 yt-dlp 的日期版本 `2026.10.10.233141`。
/// **绝不能**把原始子进程输出拼进诊断——里面可能带 URL、token、Cookie。
static SAFE_VERSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(?:node|deno)@\d+\.\d+\.\d+|\d{4}\.\d{2}\.\d{2}(?:\.\d+)?)$").unwrap()
});

static YTDLP_IN_RAW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|\n)ytdlp：([^\n]+)").unwrap());
static RUNTIME_IN_RAW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|\n)runtime：([^\n]+)").unwrap());
static JS_HINT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)challenge.*fail|signature.*fail|No supported JavaScript runtime|诊断：JS 验证脚本未成功执行")
        .unwrap()
});
static STREAM_HINT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)PO Token|SABR|诊断：站点限制了部分流格式").unwrap());

/// 生成脱敏诊断。
///
/// **只输出允许公开的类别和版本，绝不拼接原始子进程输出。**
/// 这条约束是 Issue 模板的基础：用户贴诊断时不该连带泄露 URL 与 Cookie。
pub fn diagnostic(raw: &str, versions: &Versions) -> String {
    diagnostic_with_kind(raw, classify(raw), versions)
}

/// 用调用方已判定的类别生成诊断（给「按上下文改判」的那一处用）。
pub fn diagnostic_with_kind(raw: &str, kind: ErrorKind, versions: &Versions) -> String {
    let mut lines = vec![
        format!("错误类别：{}", kind.as_str()),
        kind.message().to_string(),
    ];

    let ytdlp = if versions.ytdlp.is_empty() {
        first_group(&YTDLP_IN_RAW, raw)
    } else {
        versions.ytdlp.clone()
    };
    let runtime = if versions.runtime.is_empty() {
        first_group(&RUNTIME_IN_RAW, raw)
    } else {
        versions.runtime.clone()
    };

    // 固定顺序输出：否则同一输入会生成逐字不同的诊断文本，
    // 用户与维护者看到的行序不一致会增加沟通成本
    for (name, value) in [("ytdlp", ytdlp), ("runtime", runtime)] {
        if !value.is_empty() && SAFE_VERSION.is_match(&value) {
            lines.push(format!("{name}：{value}"));
        }
    }

    if JS_HINT.is_match(raw) {
        lines.push("诊断：JS 验证脚本未成功执行".to_string());
    }
    if STREAM_HINT.is_match(raw) {
        lines.push("诊断：站点限制了部分流格式".to_string());
    }

    lines.join("\n")
}

fn first_group(pattern: &Regex, text: &str) -> String {
    pattern
        .captures(text)
        .and_then(|caps| caps.get(1))
        .map(|m| m.as_str().trim().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_wins_over_heuristics() {
        // 标记是我方打的，精确；启发式只是兜底
        let raw = "[[parse-error:rate-limit]]something about 403 Forbidden";
        assert_eq!(classify(raw), ErrorKind::RateLimit);
    }

    #[test]
    fn chinese_marker_form_is_accepted() {
        let raw = "错误类别：authentication\n该视频需要登录";
        assert_eq!(classify(raw), ErrorKind::Authentication);
    }

    #[test]
    fn unknown_marker_falls_through_to_heuristics() {
        // 手工构造的 `[[parse-error:whatever]]` 不该被当成有效分类
        let raw = "[[parse-error:whatever]]Unsupported URL";
        assert_eq!(classify(raw), ErrorKind::UnsupportedUrl);
    }

    #[test]
    fn platform_blocked_precedes_access_denied_and_authentication() {
        // 抖音的 403 + ArgusSecurityPlugin：配 Cookie 也没用，
        // 说成「需要登录」会让用户白折腾
        assert_eq!(
            classify("ERROR: 403 Forbidden ArgusSecurityPlugin Signature Not Found"),
            ErrorKind::PlatformBlocked
        );
        // 快手的滑块验证
        assert_eq!(
            classify("graphql error: Need captcha"),
            ErrorKind::PlatformBlocked
        );
    }

    #[test]
    fn common_ytdlp_messages_map_to_kinds() {
        assert_eq!(
            classify("ERROR: Unsupported URL: https://x"),
            ErrorKind::UnsupportedUrl
        );
        assert_eq!(
            classify("ERROR: Requested format is not available"),
            ErrorKind::FormatUnavailable
        );
        assert_eq!(
            classify("WARNING: The page needs to be reloaded"),
            ErrorKind::PageReload
        );
        assert_eq!(classify("ERROR: Video unavailable"), ErrorKind::NotFound);
        assert_eq!(
            classify("ERROR: HTTP Error 429: Too Many Requests"),
            ErrorKind::RateLimit
        );
        assert_eq!(
            classify("ERROR: Unable to download webpage: timeout"),
            ErrorKind::Network
        );
        assert_eq!(
            classify("ERROR: Sign in to confirm you're not a bot"),
            ErrorKind::Authentication
        );
        // vimeo 的原文（跑真实链接时发现的）：说 unknown 等于没分类
        assert_eq!(
            classify("ERROR: [vimeo] 1: The web client only works when logged-in."),
            ErrorKind::Authentication
        );
    }

    #[test]
    fn unrecognized_text_is_unknown_not_a_wrong_guess() {
        assert_eq!(classify(""), ErrorKind::Unknown);
        assert_eq!(classify("some unrelated log line"), ErrorKind::Unknown);
    }

    #[test]
    fn douyin_unsupported_url_is_reclassified_but_kuaishou_is_not() {
        // 抖音短链被重定向到首页 → yt-dlp 说 Unsupported URL
        assert_eq!(
            classify_for_url("ERROR: Unsupported URL", "https://v.douyin.com/abc"),
            ErrorKind::PlatformBlocked
        );
        // 快手在 yt-dlp 上游根本没有 extractor，字面事实就是「不支持」
        assert_eq!(
            classify_for_url("ERROR: Unsupported URL", "https://v.kuaishou.com/abc"),
            ErrorKind::UnsupportedUrl
        );
        // 非这两家时保持原判
        assert_eq!(
            classify_for_url("ERROR: Unsupported URL", "https://example.com/x"),
            ErrorKind::UnsupportedUrl
        );
    }

    #[test]
    fn diagnostic_never_leaks_raw_output() {
        // 原始 stderr 里可能带 URL / token / Cookie：诊断只能有类别与版本
        let raw = "ERROR: Unable to download webpage: timeout https://x/y?token=SECRET123";
        let out = diagnostic(raw, &Versions::default());
        assert!(!out.contains("SECRET123"), "{out}");
        assert!(out.contains("错误类别："));
        // 分类要落在网络类；文案跟着类别走
        assert_eq!(classify(raw), ErrorKind::Network);
        assert!(out.contains(ErrorKind::Network.message()));
    }

    #[test]
    fn diagnostic_only_includes_safe_versions() {
        let versions = Versions {
            ytdlp: "2026.12.07.232651".to_string(),
            // 含路径与空格：不是允许的形态，必须丢弃
            runtime: "/usr/local/bin/node v22.11.0".to_string(),
        };
        let out = diagnostic("boom", &versions);
        assert!(out.contains("ytdlp：2026.12.07.232651"), "{out}");
        assert!(!out.contains("node"), "非法版本串不该出现：{out}");
    }

    #[test]
    fn diagnostic_is_deterministic() {
        // 同一输入必须逐字相同的输出
        let raw = "ERROR: challenge failed, signature broken";
        let first = diagnostic(raw, &Versions::default());
        let second = diagnostic(raw, &Versions::default());
        assert_eq!(first, second);
        // 命中 JS 提示时多一行诊断
        assert!(first.contains("诊断：JS 验证脚本未成功执行"), "{first}");
    }

    #[test]
    fn messages_are_stable_and_non_empty() {
        // 界面按类别分流并直接展示这些文案，空串会让用户看到一片空白
        for kind in [
            ErrorKind::UnsupportedUrl,
            ErrorKind::InvalidUrl,
            ErrorKind::RuntimeUnavailable,
            ErrorKind::FormatUnavailable,
            ErrorKind::PageReload,
            ErrorKind::ChallengeFailed,
            ErrorKind::Authentication,
            ErrorKind::AccessDenied,
            ErrorKind::Network,
            ErrorKind::NotFound,
            ErrorKind::RateLimit,
            ErrorKind::PlatformBlocked,
            ErrorKind::Unknown,
        ] {
            assert!(!kind.message().is_empty(), "{:?}", kind);
            assert_eq!(ErrorKind::from_str(kind.as_str()), Some(kind));
        }
    }
}
