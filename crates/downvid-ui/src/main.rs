//! DownVid 的 Slint 界面入口。
//!
//! 这一版打通的是**数据通路**，不是把界面画全：
//!
//! 1. 用 `downvid-core` 的 `appdir` 定位真实的设置文件（路径规则已与 Go 对拍）
//! 2. 读一次 `settings.json`，把语言写进界面
//! 3. 语言切换写回 `settings.json`——同时验证 Store 的原子写入与 `update` 的
//!    「只改传入字段」语义
//!
//! 界面里除下载页外的视图都是「尚未迁移」的明确占位，而不是看着能用、点下去
//! 没反应的假界面。

mod i18n;

use downvid_core::appdir::{Env, Os};
use downvid_core::settings::{LoadError, Store};
use i18n::Lang;

slint::include_modules!();

/// 三端最常见的中文字体。缺失时 Slint 会退回默认字体（中文变方块），
/// 所以这只是「尽力而为」——真正的兜底是后面把字体打进包里。
fn cjk_font(os: Os) -> &'static str {
    match os {
        Os::Darwin => "PingFang SC",
        Os::Windows => "Microsoft YaHei",
        Os::Other => "Noto Sans CJK SC",
    }
}

/// 把一份文案填进界面的 `texts` 属性。
fn apply_lang(ui: &AppWindow, lang: Lang) {
    let s = i18n::strings(lang);
    ui.set_texts(Texts {
        nav_download: s.nav_download.into(),
        nav_history: s.nav_history.into(),
        nav_settings: s.nav_settings.into(),
        nav_about: s.nav_about.into(),
        url_placeholder: s.url_placeholder.into(),
        action_paste: s.action_paste.into(),
        action_parse: s.action_parse.into(),
        empty_title: s.empty_title.into(),
        empty_hint: s.empty_hint.into(),
        status_ready: s.status_ready.into(),
        lang_switch: s.lang_switch.into(),
        page_pending: s.page_pending.into(),
    });
    ui.set_language(lang.as_setting().into());
    ui.set_status(s.status_ready.into());
}

fn main() -> Result<(), slint::PlatformError> {
    let env = Env::from_process();
    let user_data = env.user_data();
    let settings_path = env.settings_path(&user_data);

    let store = Store::new(&settings_path);
    // 损坏时用默认值继续跑：界面能起来，用户还能改回来。
    // 但**必须**在状态栏说明，否则用户会以为自己的设置还在。
    let (settings, load_note) = match store.load() {
        Ok(settings) => (settings, String::new()),
        Err(LoadError::Corrupt(err)) => (
            downvid_core::settings::Settings::defaults(),
            format!("设置文件损坏，已备份到 {}", err.backup.display()),
        ),
        Err(LoadError::Io(err)) => (
            downvid_core::settings::Settings::defaults(),
            format!("读取设置失败：{err}"),
        ),
    };
    let lang = Lang::from_settings(&settings);

    let ui = AppWindow::new()?;
    ui.set_ui_font(cjk_font(env.os).into());
    ui.set_app_version(format!("v{}", env!("CARGO_PKG_VERSION")).into());
    apply_lang(&ui, lang);
    // 状态栏只放文件名：完整路径会把状态栏撑出窗口（见 app.slint 的说明）
    let settings_label = settings_path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    ui.set_status_detail(format!("设置：{settings_label}").into());
    if !load_note.is_empty() {
        ui.set_status(load_note.into());
    }

    // 语言切换：立即落盘。
    //
    // 用 `update` 而不是 `save(整份)`：整体覆盖会把别的组件写的字段抹掉——
    // 这正是 Go 侧记录过的历史事故（保存一次设置，depPaths 就没了）。
    let weak = ui.as_weak();
    let store_for_lang = Store::new(&settings_path);
    ui.on_toggle_language(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let next = Lang::from_setting(&ui.get_language()).toggled();
        match store_for_lang.update(|settings| {
            settings.language = next.as_setting().to_string();
        }) {
            Ok(_) => apply_lang(&ui, next),
            Err(err) => {
                // 写失败必须让用户看见：静默失败时他会以为设置生效了，
                // 下次启动又变回去，变成「设置自己会跳」
                ui.set_status(format!("保存失败：{err}").into());
            }
        }
    });

    let weak = ui.as_weak();
    ui.on_paste(move || {
        if let Some(ui) = weak.upgrade() {
            // 剪贴板要走平台 API，迁移期先明确提示，不假装成功
            ui.set_status("粘贴：剪贴板模块尚未迁移".into());
        }
    });

    let weak = ui.as_weak();
    ui.on_parse(move || {
        if let Some(ui) = weak.upgrade() {
            let url = ui.get_url_text();
            if url.trim().is_empty() {
                return;
            }
            // 解析链路（parse / fetch / jsruntime）还没迁。回显输入而不是
            // 清空，用户能确认自己粘对了。
            ui.set_status(format!("解析：{}（解析模块尚未迁移）", url.trim()).into());
        }
    });

    ui.run()
}
