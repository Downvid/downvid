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
mod pages;
mod tasks;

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
    // Slint 把属性名的连字符换成下划线，所以字段名就是 snake_case
    ui.set_texts(Texts {
        nav_download: s.nav_download.into(),
        nav_history: s.nav_history.into(),
        nav_settings: s.nav_settings.into(),
        nav_about: s.nav_about.into(),
        rail_main: s.rail_main.into(),
        rail_more: s.rail_more.into(),
        stat_total: s.stat_total.into(),
        stat_days: s.stat_days.into(),
        stat_streak: s.stat_streak.into(),
        update_title: s.update_title.into(),
        update_checking: s.update_checking.into(),
        update_latest: s.update_latest.into(),
        update_manual_only: s.update_manual_only.into(),
        update_ready: s.update_ready.into(),
        update_later: s.update_later.into(),
        update_restart: s.update_restart.into(),
        update_download: s.update_download.into(),
        update_download_page: s.update_download_page.into(),
        action_ok: s.action_ok.into(),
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
        state_failed: s.state_failed.into(),
        action_cancel: s.action_cancel.into(),
        action_open_folder: s.action_open_folder.into(),
        tab_video: s.tab_video.into(),
        tab_audio: s.tab_audio.into(),
        tab_subtitle: s.tab_subtitle.into(),
        action_download: s.action_download.into(),
        save_to: s.save_to.into(),
        result_back: s.result_back.into(),
        r#recommended: s.recommended.into(),
        action_check_update: s.action_check_update.into(),
        status_checking: s.status_checking.into(),
        status_parsing: s.status_parsing.into(),
        section_download: s.section_download.into(),
        section_acceleration: s.section_acceleration.into(),
        section_network: s.section_network.into(),
        section_update: s.section_update.into(),
        setting_download_dir: s.setting_download_dir.into(),
        setting_download_dir_hint: s.setting_download_dir_hint.into(),
        setting_filename: s.setting_filename.into(),
        setting_filename_hint: s.setting_filename_hint.into(),
        setting_quality: s.setting_quality.into(),
        setting_quality_hint: s.setting_quality_hint.into(),
        quality_best: s.quality_best.into(),
        quality_1080: s.quality_1080.into(),
        quality_720: s.quality_720.into(),
        quality_audio: s.quality_audio.into(),
        setting_acceleration: s.setting_acceleration.into(),
        setting_acceleration_hint: s.setting_acceleration_hint.into(),
        setting_connections: s.setting_connections.into(),
        setting_connections_prefix: s.setting_connections_prefix.into(),
        setting_connections_suffix: s.setting_connections_suffix.into(),
        setting_proxy: s.setting_proxy.into(),
        setting_proxy_hint: s.setting_proxy_hint.into(),
        setting_bypass_proxy: s.setting_bypass_proxy.into(),
        setting_bypass_proxy_hint: s.setting_bypass_proxy_hint.into(),
        setting_cookie_mode: s.setting_cookie_mode.into(),
        setting_cookie_mode_hint: s.setting_cookie_mode_hint.into(),
        cookie_auto: s.cookie_auto.into(),
        cookie_manual: s.cookie_manual.into(),
        action_pick_file: s.action_pick_file.into(),
        setting_update_source: s.setting_update_source.into(),
        setting_update_source_hint: s.setting_update_source_hint.into(),
        source_auto: s.source_auto.into(),
        source_github: s.source_github.into(),
        source_cnb: s.source_cnb.into(),
        setting_auto_check: s.setting_auto_check.into(),
        setting_auto_download: s.setting_auto_download.into(),
        setting_language: s.setting_language.into(),
        lang_auto: s.lang_auto.into(),
        history_title: s.history_title.into(),
        history_empty: s.history_empty.into(),
        history_missing: s.history_missing.into(),
        action_clear: s.action_clear.into(),
        about_intro: s.about_intro.into(),
        about_license: s.about_license.into(),
        link_website: s.link_website.into(),
        link_repo: s.link_repo.into(),
        link_telegram: s.link_telegram.into(),
    });
    ui.set_language(lang.as_setting().into());
    ui.set_status(s.status_ready.into());
    // 关于页的链接标题是文案的一部分，语言变了要一起换
    ui.set_about_links(slint::ModelRc::new(slint::VecModel::from(
        pages::about_links(&s),
    )));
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
    if std::env::var("DOWNVID_UI_DEMO").as_deref() == Ok("result") {
        // DOWNVID_UI_DEMO_TAB=1/2 可切到音频/字幕，便于逐个核对标签页
        let tab = std::env::var("DOWNVID_UI_DEMO_TAB")
            .ok()
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(0);
        ui.set_result(demo_result_for_tab(&settings, tab));
        ui.set_download_view_state(ViewState::Result);
    }

    if std::env::var("DOWNVID_UI_DEMO").as_deref() == Ok("transfers") {
        ui.set_tasks(slint::ModelRc::new(slint::VecModel::from(demo_tasks())));
        ui.set_download_view_state(ViewState::Transfers);
    }

    // ===== 页面数据 =====
    //
    // 三个页面都不持有状态：读的时候从磁盘取，改的时候立刻落盘。
    // 两份状态（界面一份、磁盘一份）迟早会不一致，而用户看到的永远是界面那份。
    let history_path = env.history_path(Some(&user_data));
    let store_for_pages = Store::new(&settings_path);
    let refresh_pages = {
        let weak = ui.as_weak();
        let settings_path = settings_path.clone();
        let history_path = history_path.clone();
        // 每次新建 Store 而不是捕获一个：Store 不是 Clone，而刷新会被多处调用。
        // 它本身只是「路径 + 缓存」，新建的代价可以忽略。
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let settings = Store::new(&settings_path).load().unwrap_or_default();
            ui.set_settings(pages::settings_data(&settings));
            match pages::history_items(&history_path, downvid_core::history::default_file_checker) {
                Ok(items) => {
                    ui.set_history_items(slint::ModelRc::new(slint::VecModel::from(items)))
                }
                Err(err) => ui.set_status(format!("读取历史失败：{err}").into()),
            }
        }
    };
    let about_links = {
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                let strings = i18n::strings(Lang::from_setting(&ui.get_language()));
                ui.set_about_links(slint::ModelRc::new(slint::VecModel::from(
                    pages::about_links(&strings),
                )));
            }
        }
    };
    about_links();
    refresh_pages();

    {
        let refresh = refresh_pages.clone();
        let weak = ui.as_weak();
        ui.on_setting_changed(move |change| {
            let change = change.to_string();
            match pages::apply_change(&store_for_pages, &change) {
                Ok(settings) => {
                    refresh();
                    if let Some(ui) = weak.upgrade() {
                        // 语言改动要立即换文案，否则用户改完看不到变化
                        apply_lang(&ui, Lang::from_settings(&settings));
                    }
                }
                Err(err) => {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_status(err.into());
                    }
                }
            }
        });

        let history_for_reveal = history_path.clone();
        let weak = ui.as_weak();
        ui.on_history_reveal(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            match pages::history_path_at(&history_for_reveal, index as usize) {
                Some(path) => {
                    // 打开所在文件夹交给系统文件管理器，不自己实现
                    if let Some(dir) = path.parent() {
                        if let Err(err) = open_in_file_manager(dir) {
                            ui.set_status(format!("打开文件夹失败：{err}").into());
                        }
                    }
                }
                None => ui.set_status("该记录已不存在".into()),
            }
        });

        let history_for_remove = history_path.clone();
        let refresh = refresh_pages.clone();
        ui.on_history_remove(move |index| {
            if let Err(err) = pages::remove_history(&history_for_remove, index as usize) {
                eprintln!("[history] 删除失败：{err}");
            }
            refresh();
        });

        let history_for_clear = history_path.clone();
        let refresh = refresh_pages.clone();
        ui.on_history_clear(move || {
            if let Err(err) = pages::clear_history(&history_for_clear) {
                eprintln!("[history] 清空失败：{err}");
            }
            refresh();
        });
    }

    let weak = ui.as_weak();
    ui.on_open_url(move |url| {
        let Some(ui) = weak.upgrade() else { return };
        if let Err(err) = open_url(&url) {
            ui.set_status(format!("无法打开链接：{err}").into());
        }
    });

    // 原生文件选择器还没接：明确提示，不假装成功。
    // 假成功比不做更糟——用户会以为自己选好了，下载却还存到旧目录。
    let weak = ui.as_weak();
    ui.on_pick_download_dir(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_status("选择目录：原生文件对话框尚未接入，可直接编辑设置文件".into());
        }
    });
    let weak = ui.as_weak();
    ui.on_pick_cookies_file(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_status("选择文件：原生文件对话框尚未接入，可直接编辑设置文件".into());
        }
    });

    // 切到历史/设置页时刷新：别的窗口或下一次下载都可能改过磁盘上的数据
    let refresh = refresh_pages.clone();
    let weak = ui.as_weak();
    ui.on_navigate(move |_page| {
        if weak.upgrade().is_some() {
            refresh();
        }
    });

    // ===== 检查更新 =====
    //
    // 真网络、真清单：这一步验证的是 core 里的 update 模块（发现 + 选产物 +
    // 下载 + SHA-256），不是界面。所以它放在标题栏——全局操作，不属于任何一页。
    //
    // 检查本身可能有 30 秒超时，绝不能占住界面线程：放到独立线程，
    // 结果用 invoke_from_event_loop 送回界面。
    let weak = ui.as_weak();
    let current_version = std::env::var("DOWNVID_UI_VERSION")
        .unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_string());
    ui.on_check_update(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let strings = i18n::strings(Lang::from_setting(&ui.get_language()));
        ui.set_status(strings.status_checking.into());

        let weak = weak.clone();
        let current = current_version.clone();
        std::thread::spawn(move || {
            let options = downvid_core::update::CheckOptions::new(current);
            let message = match downvid_core::update::check(&options) {
                Ok(result) if result.available => {
                    let platform_hint = if result.asset.is_some() {
                        "可自动更新"
                    } else {
                        "需手动下载"
                    };
                    format!(
                        "发现新版本 {}（{}）{}",
                        result.latest_version, platform_hint, "，点「下载」开始"
                    )
                }
                Ok(result) => {
                    if result.incomplete {
                        format!(
                            "无法确认最新版本（{} 个源不可用）",
                            result.failed_sources.len()
                        )
                    } else {
                        format!("已是最新版本（{}）", result.latest_version)
                    }
                }
                Err(err) => format!("检查失败：{err}"),
            };
            eprintln!("[check-update] {message}");
            let weak = weak.clone();
            if let Err(err) = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_status(message.into());
                }
            }) {
                eprintln!("[check-update] 回送界面失败：{err}");
            }
        });
    });

    // 开发/验证用：启动就检查一次，不用手点
    // 演示/截图用：直接落到某一页
    if let Ok(page) = std::env::var("DOWNVID_UI_PAGE") {
        match page.as_str() {
            "history" => ui.set_page(Page::History),
            "settings" => ui.set_page(Page::Settings),
            "about" => ui.set_page(Page::About),
            _ => ui.set_page(Page::Download),
        }
    }

    if std::env::var("DOWNVID_UI_CHECK_UPDATE").as_deref() == Ok("1") {
        ui.invoke_check_update();
    }

    // ===== 格式选择 =====
    //
    // 这三条是**真逻辑**，不是占位：选中哪张卡片、切到哪个标签页、底部摘要
    // 显示什么，全在 Rust 侧算。等 parse 模块迁完，只需要把「取 items」的来源
    // 从 demo 换成真实解析结果。
    let weak = ui.as_weak();
    ui.on_pick(move |index| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut info = ui.get_result();
        let items = info.items.clone();
        // 用 Model trait 的方法取行：ModelRc 自己在 on_pick 会被移动进闭包，
        // 用 clone 出来的句柄更直接。
        use slint::Model as _;
        let Some(item) = items.row_data(index as usize) else {
            return;
        };
        info.selected_id = item.id.clone();
        info.selected_summary = format!("{} · {}", item.label, item.meta).into();
        ui.set_result(info);
    });

    // 演示数据要读下载目录；迁完 parse 之后这段整体删掉（改为从解析结果取）
    let tab_settings = settings.clone();
    let weak = ui.as_weak();
    ui.on_select_tab(move |tab| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut info = demo_result_for_tab(&tab_settings, tab);
        info.active_tab = tab;
        // 切标签页时保留标题与计数（它们不随标签变化）
        let current = ui.get_result();
        info.title = current.title;
        info.uploader = current.uploader;
        info.duration = current.duration;
        info.platform = current.platform;
        info.count_video = current.count_video;
        info.count_audio = current.count_audio;
        info.count_sub = current.count_sub;
        ui.set_result(info);
    });

    let weak = ui.as_weak();
    ui.on_result_back(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        ui.set_download_view_state(ViewState::Empty);
        ui.set_url_text("".into());
    });

    // ===== 真下载 =====
    //
    // 走的是核心的 runner：真起 yt-dlp、真解析进度、暂停真杀进程树。
    // 界面这一层只负责把事件翻成模型。
    let tasks = std::sync::Arc::new(tasks::Tasks::new(&env));
    {
        let tasks = std::sync::Arc::clone(&tasks);
        let store = Store::new(&settings_path);
        let weak = ui.as_weak();
        ui.on_download(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let info = ui.get_result();
            if info.selected_id.is_empty() {
                return;
            }
            let url = ui.get_url_text().to_string();
            if url.trim().is_empty() {
                ui.set_status("请先粘贴链接".into());
                return;
            }
            let settings = store.load().unwrap_or_default();
            let output_dir = if settings.download_dir.is_empty() {
                downvid_core::appdir::Env::from_process().downloads_dir()
            } else {
                std::path::PathBuf::from(&settings.download_dir)
            };

            let id = format!(
                "task-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            );
            let title = info.title.to_string();
            let summary = info.selected_summary.to_string();

            match tasks.start(id, title, url, info.selected_id.to_string(), output_dir, 2) {
                Ok(()) => {
                    ui.set_download_view_state(ViewState::Transfers);
                    ui.set_status(format!("开始下载：{summary}").into());
                }
                Err(err) => {
                    // 起不来时必须说清楚原因（通常是找不到 yt-dlp）
                    ui.set_status(format!("无法开始下载：{err}").into());
                }
            }
        });
    }

    // 进度刷新：80ms 一次。用 Timer 而不是每行 invoke_from_event_loop——
    // 后者每秒会唤醒几十次事件循环，进度条反而更卡。
    {
        let tasks = std::sync::Arc::clone(&tasks);
        let weak = ui.as_weak();
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(80),
            move || {
                let Some(ui) = weak.upgrade() else { return };
                let strings = i18n::strings(Lang::from_setting(&ui.get_language()));
                let rows = tasks.drain(&strings);
                if !rows.is_empty() {
                    ui.set_tasks(slint::ModelRc::new(slint::VecModel::from(rows)));
                }
                // 完成/失败要落到状态栏：完成给产物路径（用户下一步就是去那儿），
                // 失败给原因（否则界面只会停在「失败」两个字上）
                for done in tasks.take_finished() {
                    match done.error {
                        Some(err) => ui.set_status(err.into()),
                        None if !done.file_path.is_empty() => {
                            ui.set_status(format!("已完成：{}", done.file_path).into());
                        }
                        None => {}
                    }
                }
                // 没有任务在跑、也没有历史任务时回到「依赖就绪」
                if !tasks.has_running() && tasks.task_ids().is_empty() {
                    ui.set_status(strings.status_ready.into());
                }
            },
        );
        // Timer 必须活得比窗口久：泄漏一份是有意的，窗口关闭时进程也结束了
        std::mem::forget(timer);
    }

    {
        let tasks = std::sync::Arc::clone(&tasks);
        ui.set_status_detail(
            match (&tasks.ytdlp_path, &tasks.aria2_path) {
                (Some(_ytdlp), Some(_)) => "yt-dlp · aria2 就绪".to_string(),
                (Some(_ytdlp), None) => "yt-dlp 就绪（无 aria2）".to_string(),
                (None, _) => "未找到 yt-dlp".to_string(),
            }
            .as_str()
            .into(),
        );
    }

    let weak = ui.as_weak();
    let tasks_for_pause = std::sync::Arc::clone(&tasks);
    ui.on_pause_toggled(move |index| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        // 界面给的是行号，任务 id 在管理器内部与行号同序
        let ids = tasks_for_pause.task_ids();
        let Some(id) = ids.get(index as usize) else {
            return;
        };
        if tasks_for_pause.pause(id) {
            ui.set_status("已暂停（进程树已结束，续传会重新起进程）".into());
        } else {
            ui.set_status("该任务已不在运行".into());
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

    // ===== 真解析 =====
    //
    // 起 yt-dlp 拿 info JSON → 组装格式列表 → 写进结果页。
    // 解析要等站点响应（可能几十秒），所以放到独立线程，结果回送 UI 线程。
    {
        let weak = ui.as_weak();
        let settings_for_parse = Store::new(&settings_path);
        let cache_dir = env.user_data().join("parse-cache");
        let ytdlp = tasks.ytdlp_path.clone();
        ui.on_parse(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let url = ui.get_url_text().trim().to_string();
            if url.is_empty() {
                return;
            }
            let Some(ytdlp) = ytdlp.clone() else {
                ui.set_status("找不到 yt-dlp，请先在「设置 → 运行依赖」里安装".into());
                return;
            };

            let strings = i18n::strings(Lang::from_setting(&ui.get_language()));
            ui.set_status(strings.status_parsing.into());

            let settings = settings_for_parse.load().unwrap_or_default();
            let cache_dir = cache_dir.clone();
            let weak = weak.clone();
            std::thread::spawn(move || {
                let mut options =
                    downvid_core::parse_run::ParseOptions::new(&ytdlp, url.clone(), cache_dir);
                options.proxy = settings.proxy.clone();
                options.timeout = std::time::Duration::from_secs(90);
                // YouTube 需要 JS 运行时：没找到时不传参数，让 yt-dlp 自己报
                // 「需要 JS 运行时」，错误分类会把它翻成可行动的提示
                let runtime =
                    downvid_core::jsruntime::check(&downvid_core::jsruntime::Env::from_process());
                if runtime.available {
                    options.js_runtime = Some(downvid_core::parse_run::JsRuntime {
                        kind: runtime.kind.clone(),
                        path: runtime.path.clone(),
                    });
                }

                let result = downvid_core::parse_run::parse(&options);

                let weak = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else { return };
                    match result {
                        Ok(outcome) => {
                            let info = outcome.info;
                            ui.set_result(ui_result_from(&info, &settings));
                            ui.set_download_view_state(ViewState::Result);
                            ui.set_status(
                                format!("解析完成：{} 个格式", info.formats.len()).into(),
                            );
                        }
                        Err(err) => {
                            // 用户看的是可行动的文案；诊断留给日志
                            eprintln!("[parse] {}", err.diagnostic);
                            ui.set_status(err.message.into());
                        }
                    }
                });
            });
        });
    }

    // 开发期截图：设了 DOWNVID_UI_SNAPSHOT=<file.ppm> 时，窗口起来 400ms 后
    // 导出真实渲染结果并退出。
    //
    // 为什么要这个：靠系统截图核对界面，每次都得先抢焦点、再裁剪，
    // 而且截到的是「屏幕」不是「窗口」——尺寸、缩放、遮挡都会影响判断。
    // take_snapshot 拿到的就是这个窗口的光栅结果。
    let snapshot_timer = slint::Timer::default();
    // 默认 400ms；涉及网络的场景（如自动检查更新）用
    // DOWNVID_UI_SNAPSHOT_DELAY_MS 延后，否则拍到的还是「正在检查…」
    let snapshot_delay = std::env::var("DOWNVID_UI_SNAPSHOT_DELAY_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(400);
    if let Ok(path) = std::env::var("DOWNVID_UI_SNAPSHOT") {
        let weak = ui.as_weak();
        snapshot_timer.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(snapshot_delay),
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

/// 仅用于排版检查的样例解析结果（`DOWNVID_UI_DEMO=result`）。
///
/// 数据按真实抓取结果的形状填：首个格式标推荐、体积与帧率都有、
/// 数量与标签页一致。解析模块迁完后，这份函数整体删掉，改为从 `parse` 取。
/// 按标签页生成演示数据：0=视频 1=音频 2=字幕。
fn demo_result_for_tab(settings: &downvid_core::settings::Settings, tab: i32) -> ResultInfo {
    if tab == 1 {
        return demo_audio_result(settings);
    }
    if tab == 2 {
        return demo_subtitle_result(settings);
    }
    let items: Vec<FormatItem> = [
        ("4K 60fps", "20.5 GB · mp4 · VP9", "60 fps", true),
        ("2K 60fps", "11.7 GB · mp4 · VP9", "60 fps", false),
        ("1080P 60fps", "3.32 GB · mp4 · H.264", "60 fps", false),
        ("720P 60fps", "1.96 GB · mp4 · H.264", "60 fps", false),
        ("720P", "1.33 GB · mp4 · H.264", "30 fps", false),
        ("480P 60fps", "1.41 GB · mp4 · H.264", "60 fps", false),
        ("480P", "685 MB · mp4 · H.264", "30 fps", false),
        ("360P 60fps", "771 MB · mp4 · H.264", "60 fps", false),
        ("360P", "392 MB · mp4 · H.264", "30 fps", false),
        ("240P 60fps", "362 MB · mp4 · H.264", "60 fps", false),
        ("240P", "163 MB · mp4 · H.264", "30 fps", false),
        ("144P 60fps", "175 MB · mp4 · H.264", "60 fps", false),
        ("144P", "74.4 MB · mp4 · H.264", "30 fps", false),
    ]
    .iter()
    .enumerate()
    .map(|(i, (label, meta, badge, recommended))| FormatItem {
        id: format!("f{i}").into(),
        label: (*label).into(),
        meta: (*meta).into(),
        badge: (*badge).into(),
        recommended: *recommended,
    })
    .collect();

    demo_shell(settings, items, 13, 5, 157, 0)
}

/// 音频标签页的演示数据。
fn demo_audio_result(settings: &downvid_core::settings::Settings) -> ResultInfo {
    let items: Vec<FormatItem> = [
        ("320 kbps", "8.2 MB · mp3 · MP3", "", true),
        ("256 kbps", "6.6 MB · mp3 · MP3", "", false),
        ("160 kbps", "4.1 MB · m4a · AAC", "", false),
        ("128 kbps", "3.3 MB · m4a · AAC", "", false),
        ("64 kbps", "1.6 MB · m4a · AAC", "", false),
    ]
    .iter()
    .enumerate()
    .map(|(i, (label, meta, badge, recommended))| FormatItem {
        id: format!("a{i}").into(),
        label: (*label).into(),
        meta: (*meta).into(),
        badge: (*badge).into(),
        recommended: *recommended,
    })
    .collect();
    // 计数顺序是 (video, audio, subtitle, tab)：写错会串位，
    // 界面上看到「音频 157」，而实际只有 5 条。
    demo_shell(settings, items, 13, 5, 157, 1)
}

/// 字幕标签页的演示数据。
fn demo_subtitle_result(settings: &downvid_core::settings::Settings) -> ResultInfo {
    let items: Vec<FormatItem> = [
        ("简体中文", "人工 · srt", "", true),
        ("English", "人工 · srt", "", false),
        ("日本語", "人工 · srt", "", false),
        ("한국어", "自动生成 · srt", "自动", false),
        ("Español", "自动生成 · srt", "自动", false),
    ]
    .iter()
    .enumerate()
    .map(|(i, (label, meta, badge, recommended))| FormatItem {
        id: format!("s{i}").into(),
        label: (*label).into(),
        meta: (*meta).into(),
        badge: (*badge).into(),
        recommended: *recommended,
    })
    .collect();
    demo_shell(settings, items, 13, 5, 157, 2)
}

/// 把一组格式包成完整的结果壳（标题、计数、默认选中）。
fn demo_shell(
    settings: &downvid_core::settings::Settings,
    items: Vec<FormatItem>,
    count_video: i32,
    count_audio: i32,
    count_sub: i32,
    active_tab: i32,
) -> ResultInfo {
    let selected = items.first();
    ResultInfo {
        title: "Autumn Mt. Fuji Drive / 8K 60fps HDR / Relaxing Piano Music".into(),
        uploader: "Abao Vision".into(),
        duration: "1:42:30".into(),
        platform: "YouTube".into(),
        count_video,
        count_audio,
        count_sub,
        active_tab,
        selected_id: selected.map(|item| item.id.clone()).unwrap_or_default(),
        selected_summary: selected
            .map(|item| format!("{} · {}", item.label, item.meta).into())
            .unwrap_or_default(),
        items: slint::ModelRc::new(slint::VecModel::from(items)),
        save_dir: if settings.download_dir.is_empty() {
            "~/Downloads".into()
        } else {
            settings.download_dir.clone().into()
        },
    }
}

/// 核心解析结果 → 界面结构。
///
/// 只搬运，不做判断：格式列表、音轨、字幕都已在核心算好，这里再算一遍
/// 就会出现「界面显示的与下载用的不一致」。
fn ui_result_from(
    info: &downvid_core::parse_info::VideoInfo,
    settings: &downvid_core::settings::Settings,
) -> ResultInfo {
    let items: Vec<FormatItem> = info
        .formats
        .iter()
        .enumerate()
        .map(|(index, format)| FormatItem {
            id: format.format_id.clone().into(),
            label: format.quality.clone().into(),
            meta: {
                let mut parts = vec![format.ext.clone()];
                if format.filesize > 0 {
                    parts.push(downvid_core::progress::format_bytes(format.filesize));
                }
                parts.retain(|p| !p.is_empty());
                parts.join(" · ").into()
            },
            badge: if format.fps > 0 {
                format!("{} fps", format.fps).into()
            } else {
                "".into()
            },
            recommended: index == 0,
        })
        .collect();

    let selected = info.formats.first();
    ResultInfo {
        title: info.title.clone().into(),
        uploader: info.uploader.clone().into(),
        duration: format_duration(info.duration).into(),
        platform: downvid_core::parse_info::platform_of(&info.webpage_url)
            .to_uppercase()
            .into(),
        count_video: info.formats.len() as i32,
        count_audio: info.audio_formats.len() as i32,
        count_sub: info.subtitles.len() as i32,
        active_tab: 0,
        items: slint::ModelRc::new(slint::VecModel::from(items)),
        selected_id: selected
            .map(|f| f.format_id.clone().into())
            .unwrap_or_default(),
        selected_summary: selected
            .map(|f| {
                let size = if f.filesize > 0 {
                    format!(" · {}", downvid_core::progress::format_bytes(f.filesize))
                } else {
                    String::new()
                };
                format!("{} · {}{}", f.quality, f.ext, size)
            })
            .unwrap_or_default()
            .into(),
        save_dir: if settings.download_dir.is_empty() {
            "~/Downloads".into()
        } else {
            settings.download_dir.clone().into()
        },
    }
}

/// 用系统默认程序打开一个文件夹。
///
/// 三端各一条命令：macOS 用 `open`，Windows 用 `explorer`，Linux 用 `xdg-open`。
/// 不引 `opener` 之类的 crate：只是「交给系统」，多一个依赖就多一份跨平台风险。
fn open_in_file_manager(path: &std::path::Path) -> std::io::Result<()> {
    let status = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(path).status()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("explorer").arg(path).status()
    } else {
        std::process::Command::new("xdg-open").arg(path).status()
    }?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("退出码 {:?}", status.code())))
    }
}

/// 用系统浏览器打开一个链接。
///
/// **只接受 http(s)**：设置文件是用户可编辑的 json，别的协议（`file:`、`javascript:`）
/// 交给系统打开等于给了它一个任意命令入口。
fn open_url(url: &str) -> std::io::Result<()> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(std::io::Error::other("只支持 http(s) 链接"));
    }
    let status = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(trimmed).status()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("cmd")
            .args(["/c", "start", "", trimmed])
            .status()
    } else {
        std::process::Command::new("xdg-open").arg(trimmed).status()
    }?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("退出码 {:?}", status.code())))
    }
}

/// 秒数 → `h:mm:ss` / `m:ss`。
fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return String::new();
    }
    let total = seconds.round() as i64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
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
