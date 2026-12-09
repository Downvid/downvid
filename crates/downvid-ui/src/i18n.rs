//! 界面文案（中 / 英）。
//!
//! 为什么放 Rust 而不是 .slint：文案是最容易写漏、写错、忘记翻译的东西。
//! 放在 Rust 里可以：
//!
//!   * 用一个结构体表示「一份完整的文案」，**缺字段直接编译失败**——
//!     这是 .slint 做不到的（属性拼错只会在运行时显示成空字符串）
//!   * 用 `every_locale_is_complete` 之类的测试锁住两种语言都不缺条目
//!   * 切语言时只换一个结构体，界面里不出现任何中文字面量
//!
//! 新增文案的步骤：加字段 → 两份 `Strings` 都填 → 测试会逼着你填全。

use downvid_core::settings::Settings;

/// 界面语言。`auto` 在加载设置时就已经解析成具体语言（见 [`resolve`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    ZhCn,
    EnUs,
}

impl Lang {
    /// 设置里存的值。写回 `settings.json` 时用这个。
    pub fn as_setting(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    /// 另一种语言，供语言切换按钮使用。
    pub fn toggled(self) -> Self {
        match self {
            Self::ZhCn => Self::EnUs,
            Self::EnUs => Self::ZhCn,
        }
    }

    /// 从设置里的值解析；`auto` 或任何未知值都落到中文。
    ///
    /// 为什么 auto 落中文而不是跟随系统：现有界面就是中文优先（README、
    /// CHANGELOG、默认发行渠道都在中文语境），跟随系统会让「装了英文系统但
    /// 看中文文档」的用户困惑。真正的跟随系统留到有明确的系统语言探测之后。
    pub fn from_setting(value: &str) -> Self {
        match value {
            "en-US" => Self::EnUs,
            _ => Self::ZhCn,
        }
    }

    /// 由设置推出语言。
    pub fn from_settings(settings: &Settings) -> Self {
        Self::from_setting(&settings.language)
    }
}

/// 一份完整的界面文案。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Strings {
    // 导航
    pub nav_download: &'static str,
    pub nav_history: &'static str,
    pub nav_settings: &'static str,
    pub nav_about: &'static str,
    // 侧栏分组与统计
    pub rail_main: &'static str,
    pub rail_more: &'static str,
    pub stat_total: &'static str,
    pub stat_days: &'static str,
    pub stat_streak: &'static str,
    pub update_title: &'static str,
    pub update_checking: &'static str,
    pub update_latest: &'static str,
    pub update_manual_only: &'static str,
    pub update_ready: &'static str,
    pub update_later: &'static str,
    pub update_restart: &'static str,
    pub update_download: &'static str,
    pub update_download_page: &'static str,
    pub action_ok: &'static str,
    // 下载页
    pub url_placeholder: &'static str,
    pub action_paste: &'static str,
    pub action_parse: &'static str,
    pub empty_title: &'static str,
    pub empty_hint: &'static str,
    pub status_ready: &'static str,
    pub lang_switch: &'static str,
    pub page_pending: &'static str,
    // 下载中
    pub title_transfers: &'static str,
    pub state_downloading: &'static str,
    pub state_merging: &'static str,
    pub state_completed: &'static str,
    pub state_paused: &'static str,
    pub state_failed: &'static str,
    pub action_cancel: &'static str,
    pub action_open_folder: &'static str,
    // 结果
    pub tab_video: &'static str,
    pub tab_audio: &'static str,
    pub tab_subtitle: &'static str,
    pub action_download: &'static str,
    pub save_to: &'static str,
    pub result_back: &'static str,
    pub recommended: &'static str,
    pub action_check_update: &'static str,
    pub status_checking: &'static str,
    pub status_parsing: &'static str,
    // 设置
    pub section_download: &'static str,
    pub section_acceleration: &'static str,
    pub section_network: &'static str,
    pub section_update: &'static str,
    pub setting_download_dir: &'static str,
    pub setting_download_dir_hint: &'static str,
    pub setting_filename: &'static str,
    pub setting_filename_hint: &'static str,
    pub setting_quality: &'static str,
    pub setting_quality_hint: &'static str,
    pub quality_best: &'static str,
    pub quality_1080: &'static str,
    pub quality_720: &'static str,
    pub quality_audio: &'static str,
    pub setting_acceleration: &'static str,
    pub setting_acceleration_hint: &'static str,
    pub setting_connections: &'static str,
    pub setting_connections_prefix: &'static str,
    pub setting_connections_suffix: &'static str,
    pub setting_proxy: &'static str,
    pub setting_proxy_hint: &'static str,
    pub setting_bypass_proxy: &'static str,
    pub setting_bypass_proxy_hint: &'static str,
    pub setting_cookie_mode: &'static str,
    pub setting_cookie_mode_hint: &'static str,
    pub cookie_auto: &'static str,
    pub cookie_manual: &'static str,
    pub action_pick_file: &'static str,
    pub setting_update_source: &'static str,
    pub setting_update_source_hint: &'static str,
    pub source_auto: &'static str,
    pub source_github: &'static str,
    pub source_cnb: &'static str,
    pub setting_auto_check: &'static str,
    pub setting_auto_download: &'static str,
    pub setting_language: &'static str,
    pub lang_auto: &'static str,
    // 历史
    pub history_title: &'static str,
    pub history_empty: &'static str,
    pub history_missing: &'static str,
    pub action_clear: &'static str,
    // 关于
    pub about_intro: &'static str,
    pub about_license: &'static str,
    pub link_website: &'static str,
    pub link_repo: &'static str,
    pub link_telegram: &'static str,
}

/// 取某种语言的文案。
pub fn strings(lang: Lang) -> Strings {
    match lang {
        Lang::ZhCn => Strings {
            nav_download: "解析下载",
            nav_history: "下载历史",
            nav_settings: "设置",
            nav_about: "关于",
            rail_main: "功能",
            rail_more: "更多",
            stat_total: "累计下载",
            stat_days: "有下载的天数",
            stat_streak: "连续天数",
            update_title: "软件更新",
            update_checking: "正在检查更新…",
            update_latest: "已经是最新版本",
            update_manual_only: "需手动安装",
            update_ready: "已下载并校验，可以安装了",
            update_later: "稍后",
            update_restart: "重启并安装",
            update_download: "下载更新",
            update_download_page: "打开下载页面",
            action_ok: "知道了",
            url_placeholder: "粘贴视频链接…",
            action_paste: "粘贴",
            action_parse: "解析",
            empty_title: "粘贴一个链接开始",
            empty_hint: "支持 YouTube、Bilibili、抖音等 1000+ 站点",
            status_ready: "依赖就绪",
            lang_switch: "切换语言",
            page_pending: "此页面尚未迁移到 Slint",
            title_transfers: "下载任务",
            state_downloading: "下载中",
            state_merging: "正在合并音视频",
            state_completed: "已完成",
            state_paused: "已暂停",
            state_failed: "失败",
            action_cancel: "取消",
            action_open_folder: "打开所在文件夹",
            tab_video: "视频",
            tab_audio: "音频",
            tab_subtitle: "字幕",
            action_download: "下载",
            save_to: "保存到",
            result_back: "返回",
            recommended: "推荐",
            action_check_update: "检查更新",
            status_checking: "正在检查更新…",
            status_parsing: "正在解析…",
            section_download: "下载",
            section_acceleration: "加速",
            section_network: "网络与 Cookie",
            section_update: "更新与语言",
            setting_download_dir: "保存位置",
            setting_download_dir_hint: "下载的视频默认存放在这里",
            setting_filename: "文件名模板",
            setting_filename_hint: "yt-dlp 模板；不含清晰度字段时会自动补上，避免不同画质互相覆盖",
            setting_quality: "默认画质",
            setting_quality_hint: "解析后仍可在结果页改选",
            quality_best: "最佳画质",
            quality_1080: "最高 1080P",
            quality_720: "最高 720P",
            quality_audio: "仅音频",
            setting_acceleration: "多连接下载",
            setting_acceleration_hint: "同时用多个连接拉同一个文件，对限速的站点效果明显",
            setting_connections: "连接数",
            setting_connections_prefix: "当前 ",
            setting_connections_suffix: "；YouTube 上超过 8 会被限流，实际按 8 执行",
            setting_proxy: "代理",
            setting_proxy_hint: "留空则直连；格式如 http://127.0.0.1:7890",
            setting_bypass_proxy: "解析与下载不走代理",
            setting_bypass_proxy_hint: "开着系统级代理（TUN）时开启它，避免双重代理拖慢速度",
            setting_cookie_mode: "Cookie 来源",
            setting_cookie_mode_hint: "自动会从浏览器读取；手动则用你指定的 cookies.txt",
            cookie_auto: "自动（读浏览器）",
            cookie_manual: "手动指定文件",
            action_pick_file: "选择文件",
            setting_update_source: "更新源",
            setting_update_source_hint: "自动会在 GitHub 与 CNB 之间取较新的那个",
            source_auto: "自动",
            source_github: "GitHub",
            source_cnb: "CNB",
            setting_auto_check: "启动时检查更新",
            setting_auto_download: "自动下载更新包",
            setting_language: "界面语言",
            lang_auto: "跟随设置",
            history_title: "下载历史",
            history_empty: "还没有下载记录",
            history_missing: "文件已删除",
            action_clear: "清空",
            about_intro: "开源视频下载器，基于 yt-dlp。解析、下载、合并与字幕全部在本机完成。",
            about_license: "MIT 许可证 · 本应用不含任何遥测与广告",
            link_website: "官网",
            link_repo: "源代码",
            link_telegram: "交流群",
        },
        Lang::EnUs => Strings {
            nav_download: "Download",
            nav_history: "History",
            nav_settings: "Settings",
            nav_about: "About",
            rail_main: "SECTIONS",
            rail_more: "MORE",
            stat_total: "Downloads",
            stat_days: "Active days",
            stat_streak: "Day streak",
            update_title: "Software update",
            update_checking: "Checking for updates…",
            update_latest: "You are on the latest version",
            update_manual_only: "Manual install",
            update_ready: "Downloaded and verified, ready to install",
            update_later: "Later",
            update_restart: "Restart and install",
            update_download: "Download update",
            update_download_page: "Open downloads page",
            action_ok: "Got it",
            url_placeholder: "Paste a video link…",
            action_paste: "Paste",
            action_parse: "Parse",
            empty_title: "Paste a link to begin",
            empty_hint: "Works with YouTube, Bilibili, Douyin and 1000+ sites",
            status_ready: "Dependencies ready",
            lang_switch: "Switch language",
            page_pending: "This page has not been ported to Slint yet",
            title_transfers: "Transfers",
            state_downloading: "Downloading",
            state_merging: "Merging audio and video",
            state_completed: "Completed",
            state_paused: "Paused",
            state_failed: "Failed",
            action_cancel: "Cancel",
            action_open_folder: "Show in folder",
            tab_video: "Video",
            tab_audio: "Audio",
            tab_subtitle: "Subtitles",
            action_download: "Download",
            save_to: "Save to",
            result_back: "Back",
            recommended: "Recommended",
            action_check_update: "Check updates",
            status_checking: "Checking for updates…",
            status_parsing: "Parsing…",
            section_download: "Downloads",
            section_acceleration: "Acceleration",
            section_network: "Network and cookies",
            section_update: "Updates and language",
            setting_download_dir: "Save to",
            setting_download_dir_hint: "Where downloaded videos are stored",
            setting_filename: "Filename template",
            setting_filename_hint: "yt-dlp template; a quality tag is appended when missing so resolutions do not overwrite each other",
            setting_quality: "Default quality",
            setting_quality_hint: "You can still change it on the result screen",
            quality_best: "Best available",
            quality_1080: "Up to 1080P",
            quality_720: "Up to 720P",
            quality_audio: "Audio only",
            setting_acceleration: "Multi-connection download",
            setting_acceleration_hint: "Pulls one file over several connections; helps on rate-limited sites",
            setting_connections: "Connections",
            setting_connections_prefix: "Currently ",
            setting_connections_suffix: "; YouTube throttles above 8, so 8 is used there",
            setting_proxy: "Proxy",
            setting_proxy_hint: "Empty means direct; e.g. http://127.0.0.1:7890",
            setting_bypass_proxy: "Parse and download without the proxy",
            setting_bypass_proxy_hint: "Turn on when a system-wide (TUN) proxy is active to avoid double proxying",
            setting_cookie_mode: "Cookie source",
            setting_cookie_mode_hint: "Auto reads from your browser; manual uses a cookies.txt you pick",
            cookie_auto: "Auto (from browser)",
            cookie_manual: "Manual file",
            action_pick_file: "Choose file",
            setting_update_source: "Update source",
            setting_update_source_hint: "Auto picks the newer of GitHub and CNB",
            source_auto: "Auto",
            source_github: "GitHub",
            source_cnb: "CNB",
            setting_auto_check: "Check for updates on launch",
            setting_auto_download: "Download updates automatically",
            setting_language: "Language",
            lang_auto: "Follow settings",
            history_title: "Download history",
            history_empty: "No downloads yet",
            history_missing: "File deleted",
            action_clear: "Clear",
            about_intro: "An open-source video downloader built on yt-dlp. Parsing, downloading, merging and subtitles all run locally.",
            about_license: "MIT licensed · no telemetry, no ads",
            link_website: "Website",
            link_repo: "Source code",
            link_telegram: "Community",
        },
    }
}

#[cfg(test)]
impl Strings {
    /// 所有字段的（名字, 值）列表，供测试检查「没有空字符串」。
    pub fn entries(&self) -> Vec<(&'static str, &'static str)> {
        vec![
            ("nav_download", self.nav_download),
            ("nav_history", self.nav_history),
            ("nav_settings", self.nav_settings),
            ("nav_about", self.nav_about),
            ("rail_main", self.rail_main),
            ("rail_more", self.rail_more),
            ("stat_total", self.stat_total),
            ("stat_days", self.stat_days),
            ("stat_streak", self.stat_streak),
            ("update_title", self.update_title),
            ("update_checking", self.update_checking),
            ("update_latest", self.update_latest),
            ("update_manual_only", self.update_manual_only),
            ("update_ready", self.update_ready),
            ("update_later", self.update_later),
            ("update_restart", self.update_restart),
            ("update_download", self.update_download),
            ("update_download_page", self.update_download_page),
            ("action_ok", self.action_ok),
            ("url_placeholder", self.url_placeholder),
            ("action_paste", self.action_paste),
            ("action_parse", self.action_parse),
            ("empty_title", self.empty_title),
            ("empty_hint", self.empty_hint),
            ("status_ready", self.status_ready),
            ("lang_switch", self.lang_switch),
            ("page_pending", self.page_pending),
            ("title_transfers", self.title_transfers),
            ("state_downloading", self.state_downloading),
            ("state_merging", self.state_merging),
            ("state_completed", self.state_completed),
            ("state_paused", self.state_paused),
            ("state_failed", self.state_failed),
            ("action_cancel", self.action_cancel),
            ("action_open_folder", self.action_open_folder),
            ("tab_video", self.tab_video),
            ("tab_audio", self.tab_audio),
            ("tab_subtitle", self.tab_subtitle),
            ("action_download", self.action_download),
            ("save_to", self.save_to),
            ("result_back", self.result_back),
            ("recommended", self.recommended),
            ("action_check_update", self.action_check_update),
            ("status_checking", self.status_checking),
            ("status_parsing", self.status_parsing),
            ("section_download", self.section_download),
            ("section_acceleration", self.section_acceleration),
            ("section_network", self.section_network),
            ("section_update", self.section_update),
            ("setting_download_dir", self.setting_download_dir),
            ("setting_download_dir_hint", self.setting_download_dir_hint),
            ("setting_filename", self.setting_filename),
            ("setting_filename_hint", self.setting_filename_hint),
            ("setting_quality", self.setting_quality),
            ("setting_quality_hint", self.setting_quality_hint),
            ("quality_best", self.quality_best),
            ("quality_1080", self.quality_1080),
            ("quality_720", self.quality_720),
            ("quality_audio", self.quality_audio),
            ("setting_acceleration", self.setting_acceleration),
            ("setting_acceleration_hint", self.setting_acceleration_hint),
            ("setting_connections", self.setting_connections),
            (
                "setting_connections_prefix",
                self.setting_connections_prefix,
            ),
            (
                "setting_connections_suffix",
                self.setting_connections_suffix,
            ),
            ("setting_proxy", self.setting_proxy),
            ("setting_proxy_hint", self.setting_proxy_hint),
            ("setting_bypass_proxy", self.setting_bypass_proxy),
            ("setting_bypass_proxy_hint", self.setting_bypass_proxy_hint),
            ("setting_cookie_mode", self.setting_cookie_mode),
            ("setting_cookie_mode_hint", self.setting_cookie_mode_hint),
            ("cookie_auto", self.cookie_auto),
            ("cookie_manual", self.cookie_manual),
            ("action_pick_file", self.action_pick_file),
            ("setting_update_source", self.setting_update_source),
            (
                "setting_update_source_hint",
                self.setting_update_source_hint,
            ),
            ("source_auto", self.source_auto),
            ("source_github", self.source_github),
            ("source_cnb", self.source_cnb),
            ("setting_auto_check", self.setting_auto_check),
            ("setting_auto_download", self.setting_auto_download),
            ("setting_language", self.setting_language),
            ("lang_auto", self.lang_auto),
            ("history_title", self.history_title),
            ("history_empty", self.history_empty),
            ("history_missing", self.history_missing),
            ("action_clear", self.action_clear),
            ("about_intro", self.about_intro),
            ("about_license", self.about_license),
            ("link_website", self.link_website),
            ("link_repo", self.link_repo),
            ("link_telegram", self.link_telegram),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCALES: [Lang; 2] = [Lang::ZhCn, Lang::EnUs];

    #[test]
    fn every_locale_is_complete() {
        for lang in LOCALES {
            for (field, value) in strings(lang).entries() {
                assert!(!value.trim().is_empty(), "{lang:?} 的 {field} 是空的");
            }
        }
    }

    #[test]
    fn locales_do_not_share_copy_by_accident() {
        // 英文条目里出现中文，说明复制粘贴时忘了翻译。
        // 反方向不检查：中文里夹英文单词（GitHub / Slint）是正常的。
        for (field, value) in strings(Lang::EnUs).entries() {
            assert!(
                !value
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "EnUs 的 {field} 含中文：{value}"
            );
        }
        assert_ne!(strings(Lang::ZhCn), strings(Lang::EnUs), "两份文案完全相同");
    }

    #[test]
    fn split_hints_still_form_a_sentence() {
        // 连接数说明拆成前后两段（Slint 的文本属性不能当函数调用），
        // 拆开后两段都必须非空，否则界面上会出现「当前 8」后面没有下文的句子
        let zh = strings(Lang::ZhCn);
        assert!(!zh.setting_connections_prefix.is_empty());
        assert!(!zh.setting_connections_suffix.is_empty());
        let en = strings(Lang::EnUs);
        assert!(!en.setting_connections_prefix.is_empty());
        assert!(!en.setting_connections_suffix.is_empty());
    }

    #[test]
    fn auto_and_unknown_fall_back_to_chinese() {
        for value in ["auto", "", "fr-FR", "zh", "en"] {
            assert_eq!(Lang::from_setting(value), Lang::ZhCn, "值 {value:?}");
        }
        assert_eq!(Lang::from_setting("zh-CN"), Lang::ZhCn);
        assert_eq!(Lang::from_setting("en-US"), Lang::EnUs);
    }

    #[test]
    fn toggle_round_trips() {
        for lang in LOCALES {
            assert_eq!(lang.toggled().toggled(), lang);
            assert_ne!(lang.toggled(), lang);
        }
    }

    #[test]
    fn setting_value_parses_back() {
        for lang in LOCALES {
            assert_eq!(Lang::from_setting(lang.as_setting()), lang);
        }
    }

    #[test]
    fn lang_follows_settings() {
        let mut settings = Settings::defaults();
        settings.language = "en-US".to_string();
        assert_eq!(Lang::from_settings(&settings), Lang::EnUs);
        settings.language = "auto".to_string();
        assert_eq!(Lang::from_settings(&settings), Lang::ZhCn);
    }
}
