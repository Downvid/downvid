//! DownVid 的 Slint 界面入口。
//!
//! 这一版只做三件事，目的是**把数据通路验证清楚**，而不是把界面画全：
//!
//! 1. 用 `downvid-core` 的 `appdir` 定位真实的设置文件（路径规则已与 Go 对拍）
//! 2. 读一次 `settings.json`，把语言写进界面
//! 3. 语言切换写回 `settings.json`——这一条同时验证了 Store 的原子写入
//!
//! 界面里的视图仍是占位；迁移期每补一个视图，就往 `ui/app.slint` 的槽里填。

use downvid_core::appdir::{Env, Os};
use downvid_core::settings::{Settings, Store};

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let env = Env::from_process();
    let user_data = env.user_data();
    let settings_path = env.settings_path(&user_data);

    let store = Store::new(&settings_path);
    // 损坏时用默认值继续跑：界面能起来，用户还能改回来。
    // （Go 版会把 .corrupt 备份位置报给界面，这里等设置页做出来再补提示。）
    let loaded: Settings = store.load().unwrap_or_default();

    let ui = AppWindow::new()?;

    // 中文必须用系统 CJK 字体：Slint 内置回退字体没有中日韩字形，不指定会渲染成方块。
    // 三端的系统字体名各不相同，按平台挑一个最常见的（缺失时 Slint 会退回默认）。
    let cjk_font = match env.os {
        Os::Darwin => "PingFang SC",
        Os::Windows => "Microsoft YaHei",
        Os::Other => "Noto Sans CJK SC",
    };
    ui.set_ui_font(cjk_font.into());

    ui.set_language(loaded.language.clone().into());
    ui.set_dependency_version(format!("设置：{}", settings_path.display()).as_str().into());

    // 语言切换：中文 ↔ 英文，立即落盘。
    //
    // 用 update 而不是 save(整份)：整体覆盖会把别的组件写的字段抹掉——
    // 这正是 Go 侧记录过的历史事故。
    let weak = ui.as_weak();
    let store_for_lang = Store::new(&settings_path);
    ui.on_toggle_language(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let next = if ui.get_language() == "zh-CN" {
            "en-US"
        } else {
            "zh-CN"
        };
        let saved = store_for_lang.update(|settings| {
            settings.language = next.to_string();
        });
        match saved {
            Ok(settings) => {
                ui.set_language(settings.language.into());
                ui.set_status("语言已保存".into());
            }
            Err(err) => {
                // 写失败必须让用户看见：静默失败时他会以为设置生效了
                ui.set_status(format!("保存失败：{err}").into());
            }
        }
    });

    let weak = ui.as_weak();
    ui.on_page_changed(move |page| {
        if let Some(ui) = weak.upgrade() {
            ui.set_page(page);
        }
    });

    let weak = ui.as_weak();
    ui.on_paste(move || {
        if let Some(ui) = weak.upgrade() {
            // 剪贴板读取要走平台 API，迁移期先明确提示，不假装成功
            ui.set_status("粘贴：等待剪贴板模块迁移".into());
        }
    });

    let weak = ui.as_weak();
    ui.on_parse(move || {
        if let Some(ui) = weak.upgrade() {
            let url = ui.get_url_text();
            // 解析链路（parse / fetch / jsruntime）还没迁，这里只回显输入，
            // 免得用户以为已经在解析
            ui.set_status(format!("解析：{}（解析模块尚未迁移）", url.trim()).into());
        }
    });

    ui.run()
}
