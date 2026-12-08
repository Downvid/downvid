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

use slint::ComponentHandle;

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
        title_transfers: s.title_transfers.into(),
        state_downloading: s.state_downloading.into(),
        state_merging: s.state_merging.into(),
        state_completed: s.state_completed.into(),
        state_paused: s.state_paused.into(),
        action_cancel: s.action_cancel.into(),
        action_open_folder: s.action_open_folder.into(),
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

    // ===== 自绘标题栏的窗口按钮 =====
    //
    // 无边框窗口没有系统按钮，这三个动作由我们自己转发给系统。
    let weak = ui.as_weak();
    ui.on_window_close(move || {
        if let Some(ui) = weak.upgrade() {
            let _ = ui.hide();
        }
    });

    let weak = ui.as_weak();
    ui.on_window_minimize(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_minimized(true);
        }
    });

    let weak = ui.as_weak();
    ui.on_window_toggle_maximize(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_maximized(!ui.window().is_maximized());
        }
    });

    let weak = ui.as_weak();
    ui.on_paste(move || {
        if let Some(ui) = weak.upgrade() {
            // 剪贴板要走平台 API，迁移期先明确提示，不假装成功
            ui.set_status("粘贴：剪贴板模块尚未迁移".into());
        }
    });

    // ===== 下载中的视图 =====
    //
    // 下载模块（进程管理 + 进度解析）还没迁，所以这里**不伪造任务**：只有显式
    // 设置 `DOWNVID_UI_DEMO=transfers` 时才填样例数据，用来肉眼检查任务列表的
    // 排版。默认走空态，不会让用户以为真有任务在跑。
    if std::env::var("DOWNVID_UI_DEMO").as_deref() == Ok("transfers") {
        ui.set_tasks(slint::ModelRc::new(slint::VecModel::from(demo_tasks())));
        ui.set_download_view_state(ViewState::Transfers);
    }

    let weak = ui.as_weak();
    ui.on_pause_toggled(move |_index| {
        if let Some(ui) = weak.upgrade() {
            ui.set_status("暂停/继续：下载模块尚未迁移".into());
        }
    });

    let weak = ui.as_weak();
    ui.on_cancel(move |_index| {
        if let Some(ui) = weak.upgrade() {
            ui.set_status("取消任务：下载模块尚未迁移".into());
        }
    });

    let weak = ui.as_weak();
    ui.on_reveal(move |_index| {
        if let Some(ui) = weak.upgrade() {
            ui.set_status("打开所在文件夹：文件系统模块尚未迁移".into());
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

    // 开发期截图：设了 DOWNVID_UI_SNAPSHOT=<file.ppm> 时，窗口起来 400ms 后
    // 导出真实渲染结果并退出。
    //
    // 为什么要这个：靠系统截图核对界面，每次都得先抢焦点、再裁剪，
    // 而且截到的是「屏幕」不是「窗口」——尺寸、缩放、遮挡都会影响判断。
    // take_snapshot 拿到的就是这个窗口的光栅结果。
    let snapshot_timer = slint::Timer::default();
    if let Ok(path) = std::env::var("DOWNVID_UI_SNAPSHOT") {
        let weak = ui.as_weak();
        snapshot_timer.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(400),
            move || {
                if let Some(ui) = weak.upgrade() {
                    match ui.window().take_snapshot() {
                        Ok(buffer) => {
                            if let Err(err) = write_ppm(&path, &buffer) {
                                eprintln!("写快照失败：{err}");
                            } else {
                                println!(
                                    "快照已写入 {path}（{}x{}）",
                                    buffer.width(),
                                    buffer.height()
                                );
                            }
                        }
                        Err(err) => eprintln!("take_snapshot 失败：{err}"),
                    }
                }
                let _ = slint::quit_event_loop();
            },
        );
    }

    ui.run()
}

/// 把渲染结果写成 PPM（P6）。
///
/// 不为截图引入 png 依赖：PPM 是「头部 + 原始 RGB」，十几行就能写对，
/// 需要 PNG 时用 `sips -s format png` 转一下即可。
fn write_ppm(
    path: &str,
    buffer: &slint::SharedPixelBuffer<slint::Rgba8Pixel>,
) -> std::io::Result<()> {
    use std::io::Write;

    let (width, height) = (buffer.width(), buffer.height());
    let mut out = Vec::with_capacity(width as usize * height as usize * 3 + 32);
    write!(out, "P6\n{width} {height}\n255\n")?;
    for pixel in buffer.as_slice() {
        out.extend_from_slice(&[pixel.r, pixel.g, pixel.b]);
    }
    std::fs::write(path, out)
}

/// 仅用于排版检查的样例任务（`DOWNVID_UI_DEMO=transfers`）。
///
/// 三种状态各一条：下载中（有速度/剩余）、合并中（99%）、已完成。
/// 数据本身没有意义，只覆盖进度条的三种配色。
fn demo_tasks() -> Vec<Task> {
    vec![
        Task {
            title: "Autumn Mt. Fuji Drive / 8K 60fps HDR / Relaxing Piano Music".into(),
            meta: "1440P · mp4 · 74.4 MB".into(),
            progress: 0.42,
            state_text: "下载中".into(),
            detail: "3.2 MB/s · 剩余 18 秒".into(),
            kind: 0,
            accent_ok: false,
        },
        Task {
            title: "Real Coding Vlog - As a Software Engineer (ep. 404)".into(),
            meta: "1080P · mp4 · 312 MB".into(),
            progress: 0.99,
            state_text: "正在合并音视频".into(),
            detail: "99%".into(),
            kind: 3,
            accent_ok: false,
        },
        Task {
            title: "Day in the Life of a Google Senior Software Engineer".into(),
            meta: "1440P · mp4 · 128 MB".into(),
            progress: 1.0,
            state_text: "已完成".into(),
            detail: "128 MB".into(),
            kind: 2,
            accent_ok: true,
        },
    ]
}
