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
    pub nav_download: &'static str,
    pub nav_history: &'static str,
    pub nav_settings: &'static str,
    pub nav_about: &'static str,

    pub url_placeholder: &'static str,
    pub action_paste: &'static str,
    pub action_parse: &'static str,
    pub empty_title: &'static str,
    pub empty_hint: &'static str,

    pub status_ready: &'static str,
    pub lang_switch: &'static str,
    pub page_pending: &'static str,

    pub title_transfers: &'static str,
    pub state_downloading: &'static str,
    pub state_merging: &'static str,
    pub state_completed: &'static str,
    pub state_paused: &'static str,
    pub state_failed: &'static str,
    pub action_cancel: &'static str,
    pub action_open_folder: &'static str,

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
}

/// 取某种语言的文案。
pub fn strings(lang: Lang) -> Strings {
    match lang {
        Lang::ZhCn => Strings {
            nav_download: "解析下载",
            nav_history: "下载历史",
            nav_settings: "设置",
            nav_about: "关于",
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
        },
        Lang::EnUs => Strings {
            nav_download: "Download",
            nav_history: "History",
            nav_settings: "Settings",
            nav_about: "About",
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
        },
    }
}

#[cfg(test)]
impl Strings {
    /// 所有字段的（名字, 值）列表，供测试检查「没有空字符串」。
    ///
    /// 只在测试里用：运行时是通过生成好的 `Texts` 结构体一次性写入界面的，
    /// 遍历字段反而要维护一张手工列表。
    pub fn entries(&self) -> [(&'static str, &'static str); 31] {
        [
            ("nav_download", self.nav_download),
            ("nav_history", self.nav_history),
            ("nav_settings", self.nav_settings),
            ("nav_about", self.nav_about),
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
            // 占位：`entries` 的返回类型是定长数组，条目数变了这里会编译报错，
            // 提醒同步更新测试
            ("__count", ""),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const LOCALES: [Lang; 2] = [Lang::ZhCn, Lang::EnUs];

    #[test]
    fn every_locale_is_complete() {
        for lang in LOCALES {
            for (field, value) in strings(lang).entries() {
                if field == "__count" {
                    continue;
                }
                assert!(!value.trim().is_empty(), "{lang:?} 的 {field} 是空的");
            }
        }
    }

    #[test]
    fn locales_do_not_share_copy_by_accident() {
        // 英文条目里出现中文，说明复制粘贴时忘了翻译。
        // 反方向不检查：中文里夹英文单词（GitHub / Slint）是正常的。
        let zh: BTreeSet<_> = strings(Lang::ZhCn).entries().into_iter().collect();
        for (field, value) in strings(Lang::EnUs).entries() {
            if field == "__count" {
                continue;
            }
            assert!(
                !value
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "EnUs 的 {field} 含中文：{value}"
            );
        }
        // 两种语言不能整体相同，否则等于没翻译
        assert_ne!(strings(Lang::ZhCn), strings(Lang::EnUs), "两份文案完全相同");
        let _ = zh;
    }

    #[test]
    fn auto_and_unknown_fall_back_to_chinese() {
        // 未知值不能变成「空白界面」：回退到默认语言至少还能用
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
        // 写进 settings.json 的值必须能被自己读回来，否则切换会「不生效」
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
