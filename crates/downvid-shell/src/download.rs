//! 下载命令：把已经迁完的 `downvid-core::runner` 真正接到 Tauri 外壳上。
//!
//! 这一层仍然只做翻译：请求 JSON → core 的 `Options` / `RunOptions`，
//! core 的 `Event` → 前端 `download:progress` 载荷。并发上限、进程树终止、
//! 进度解析全部由 core 负责。

use std::collections::BTreeMap;
use std::sync::Arc;

use downvid_core::appdir::Env;
use downvid_core::download_args::{self, Acceleration, AudioTrack, BuildContext, Options};
use downvid_core::jsruntime;
use downvid_core::progress::{Event, MergingKind};
use downvid_core::runner::{RunOptions, Runner};
use downvid_core::settings::Settings;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use crate::AppState;

/// 前端 `StartDownload` 的请求体，字段名与 `app/frontend/src/lib/backend.ts` 对齐。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DownloadRequest {
    #[serde(default)]
    pub task_id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub format_id: String,
    #[serde(default)]
    pub download_mode: String,
    #[serde(default)]
    pub has_audio: bool,
    #[serde(default)]
    pub audio_track: Option<AudioTrackRequest>,
    #[serde(default)]
    pub subtitles: Vec<String>,
    #[serde(default)]
    pub auto_subtitles: Vec<String>,
    #[serde(default)]
    pub output_dir: String,
    #[serde(default)]
    pub filename_template: String,
    #[serde(default)]
    pub direct_url: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AudioTrackRequest {
    #[serde(default)]
    pub format_id: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub is_m3u8: bool,
}

/// `StartDownload` 的返回值，与 Go 壳的 `StartDownloadResult` 同形。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StartDownloadResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing_kind: Option<String>,
}

impl StartDownloadResult {
    fn ok() -> Self {
        Self {
            ok: true,
            error: None,
            missing_kind: None,
        }
    }

    fn fail(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
            missing_kind: None,
        }
    }

    fn missing(message: impl Into<String>, kind: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
            missing_kind: Some(kind.into()),
        }
    }
}

/// 发给前端的进度事件。字段名与 Go 壳 `DownloadProgress` 的 JSON tag 逐字一致。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DownloadProgress {
    pub task_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub status: String,
    pub percent: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_size: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eta: Option<String>,
    pub total_bytes: i64,
    pub bytes_done: i64,
    pub speed_bps: f64,
    pub eta_sec: f64,
    pub stream_index: i32,
    pub stream_count: i32,
    pub stream_percent: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn non_empty(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

impl DownloadProgress {
    fn base(task_id: &str, url: &str, status: &str) -> Self {
        Self {
            task_id: task_id.to_string(),
            url: non_empty(url),
            status: status.to_string(),
            percent: 0.0,
            total_size: None,
            speed: None,
            eta: None,
            total_bytes: 0,
            bytes_done: 0,
            speed_bps: 0.0,
            eta_sec: 0.0,
            stream_index: 0,
            stream_count: 0,
            stream_percent: 0.0,
            message: None,
            file_path: None,
            error: None,
        }
    }

    fn paused(task_id: &str, url: &str, file_path: &str) -> Self {
        let mut out = Self::base(task_id, url, "paused");
        out.file_path = non_empty(file_path);
        out
    }

    fn completed(task_id: &str, url: &str, file_path: &str) -> Self {
        let mut out = Self::base(task_id, url, "completed");
        out.percent = 100.0;
        out.file_path = non_empty(file_path);
        out
    }

    fn failed(task_id: &str, url: &str, message: impl Into<String>) -> Self {
        let mut out = Self::base(task_id, url, "error");
        out.error = Some(message.into());
        out
    }
}

/// core 事件 → 前端载荷。`Ignored` 不产生事件。
pub(crate) fn progress_for_event(
    task_id: &str,
    url: &str,
    event: &Event,
) -> Option<DownloadProgress> {
    match event {
        Event::Progress {
            percent,
            overall_percent,
            stream_index,
            stream_count,
            total_bytes,
            bytes_done,
            total_size,
            speed,
            eta,
            eta_sec,
            speed_bps,
        } => {
            // 多流时用整体百分比：单看当前流会在视频下完后停在 99%。
            let display_percent = if *stream_count > 0 {
                *overall_percent
            } else {
                *percent
            };
            let mut out = DownloadProgress::base(task_id, url, "downloading");
            out.percent = display_percent;
            out.total_size = non_empty(total_size);
            out.speed = non_empty(speed);
            out.eta = non_empty(eta);
            out.total_bytes = *total_bytes;
            out.bytes_done = *bytes_done;
            out.speed_bps = *speed_bps;
            out.eta_sec = *eta_sec;
            out.stream_index = *stream_index as i32;
            out.stream_count = *stream_count as i32;
            out.stream_percent = *percent;
            Some(out)
        }
        Event::Merging { message } => {
            // 合并阶段没有下载速度，显式归零；否则界面会停在上一帧的速度。
            let mut out = DownloadProgress::base(task_id, url, "merging");
            out.percent = 99.0;
            out.message = Some(merging_message(*message).to_string());
            Some(out)
        }
        Event::File { path } => {
            if path.is_empty() {
                return None;
            }
            let mut out = DownloadProgress::base(task_id, url, "downloading");
            out.percent = 99.0;
            out.file_path = Some(path.clone());
            Some(out)
        }
        Event::Ignored => None,
    }
}

fn merging_message(kind: MergingKind) -> &'static str {
    kind.message_zh()
}

fn manual_paths(settings: &Settings) -> BTreeMap<String, String> {
    let mut manual = settings.dep_paths.clone();
    let aria2 = settings.acceleration.aria2_path.trim();
    if !aria2.is_empty() {
        manual.insert("aria2".to_string(), aria2.to_string());
    }
    manual
}

fn has_ffmpeg_location(env: &Env, manual: &BTreeMap<String, String>) -> Option<String> {
    let path = downvid_core::appdir::find_tool(env, "ffmpeg", manual)?;
    path.parent()
        .map(|parent| parent.to_string_lossy().to_string())
}

fn build_download_options(request: &DownloadRequest, settings: &Settings) -> Options {
    let audio_track = request.audio_track.as_ref().map(|track| AudioTrack {
        format_id: track.format_id.clone(),
        language: track.language.clone(),
        is_m3u8: track.is_m3u8,
    });
    let acceleration = Acceleration {
        enabled: settings.acceleration.enabled,
        max_connections: settings.acceleration.max_connections,
    };
    Options {
        task_id: request.task_id.clone(),
        url: request.url.clone(),
        format_id: request.format_id.clone(),
        download_mode: if request.download_mode.is_empty() {
            "video".to_string()
        } else {
            request.download_mode.clone()
        },
        has_audio: request.has_audio,
        audio_track,
        subtitles: request.subtitles.clone(),
        auto_subtitles: request.auto_subtitles.clone(),
        proxy: if settings.bypass_proxy {
            String::new()
        } else {
            settings.proxy.clone()
        },
        filename_template: if request.filename_template.is_empty() {
            settings.filename_template.clone()
        } else {
            request.filename_template.clone()
        },
        acceleration: Some(acceleration),
    }
}

/// Go 壳的 `needsFfmpeg`：字幕模式不需要，音频转换与独立音轨视频需要。
fn needs_ffmpeg(options: &Options) -> bool {
    match options.download_mode.as_str() {
        "audio" => true,
        "video" => !options.has_audio,
        _ => false,
    }
}

fn cookie_args(_request: &DownloadRequest, settings: &Settings) -> Vec<String> {
    // 手动 cookies 文件可以直接用；浏览器自动导出还没迁到 core。
    if settings.cookie_mode == "manual" && !settings.cookies_file.trim().is_empty() {
        vec![
            "--cookies".to_string(),
            settings.cookies_file.trim().to_string(),
        ]
    } else {
        Vec::new()
    }
}

/// 构造一次运行所需的一切（不启动线程）。失败时返回可直接给前端的错误。
struct PreparedDownload {
    run_options: RunOptions,
    cookie_args: Vec<String>,
}

fn prepare_download(
    request: &DownloadRequest,
    settings: &Settings,
    env: &Env,
) -> Result<PreparedDownload, StartDownloadResult> {
    if request.task_id.trim().is_empty() || request.url.trim().is_empty() {
        return Err(StartDownloadResult::fail("缺少 taskId 或 url"));
    }
    if !request.direct_url.trim().is_empty() {
        return Err(StartDownloadResult::fail(
            "直链下载尚未迁移到 Rust 核心，请先使用 yt-dlp 路径",
        ));
    }

    let manual = manual_paths(settings);
    let Some(ytdlp_path) = downvid_core::appdir::find_tool(env, "yt-dlp", &manual) else {
        return Err(StartDownloadResult::missing(
            "未找到 yt-dlp，请先在「设置 → 运行依赖」中下载或填写路径",
            "yt-dlp",
        ));
    };

    let options = build_download_options(request, settings);

    let mut js_runtime = None;
    if download_args::is_youtube(&options.url) {
        let info = jsruntime::check(&jsruntime::Env::from_process());
        if !info.available {
            return Err(StartDownloadResult::missing(
                "YouTube 下载需要 JS 运行时：在「设置 → 运行依赖」下载 Deno（或安装 Node.js 22+）",
                "deno",
            ));
        }
        if !info.path.is_empty() && !info.kind.is_empty() {
            js_runtime = Some((info.kind, info.path));
        }
    }

    if needs_ffmpeg(&options) && has_ffmpeg_location(env, &manual).is_none() {
        let action = if options.download_mode == "audio" {
            "把音轨转成 MP3"
        } else {
            "合并音轨"
        };
        return Err(StartDownloadResult::missing(
            format!("下载需要 ffmpeg {action}，请在「设置 → 运行依赖」中下载后重试"),
            "ffmpeg",
        ));
    }

    let output_dir = {
        let requested = request.output_dir.trim();
        if !requested.is_empty() {
            std::path::PathBuf::from(requested)
        } else if !settings.download_dir.trim().is_empty() {
            std::path::PathBuf::from(settings.download_dir.trim())
        } else {
            env.downloads_dir()
        }
    };
    if let Err(err) = std::fs::create_dir_all(&output_dir) {
        return Err(StartDownloadResult::fail(format!(
            "无法创建下载目录 {}：{err}",
            output_dir.display()
        )));
    }

    let ctx = BuildContext {
        aria2_path: downvid_core::appdir::find_tool(env, "aria2", &manual)
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_default(),
        ffmpeg_location: has_ffmpeg_location(env, &manual).unwrap_or_default(),
        js_runtime,
        extractor_args: Vec::new(),
    };
    let args = download_args::build_args(&options, &output_dir, &ctx);
    let mut run_options =
        RunOptions::new(&ytdlp_path, &options.url, &output_dir).with_download_options(&options);
    run_options.args = args;

    Ok(PreparedDownload {
        run_options,
        cookie_args: cookie_args(request, settings),
    })
}

/// 启动一次下载。立即返回，进度与结果通过 `download:progress` 事件推送。
#[tauri::command]
pub(crate) fn start_download(
    app: AppHandle,
    state: State<'_, AppState>,
    request: DownloadRequest,
) -> StartDownloadResult {
    if !request.task_id.trim().is_empty() && state.runner.is_running(&request.task_id) {
        return StartDownloadResult::fail("该任务已在运行");
    }
    let limit = state.runner.max_concurrent();
    if state.runner.running_count() >= limit {
        return StartDownloadResult::fail(format!("已达并发上限（{limit}），请排队"));
    }

    let settings = match state.settings.load() {
        Ok(settings) => settings,
        Err(err) => return StartDownloadResult::fail(err.to_string()),
    };
    let prepared = match prepare_download(&request, &settings, &state.env) {
        Ok(prepared) => prepared,
        Err(result) => return result,
    };

    let task_id = request.task_id.clone();
    let url = request.url.clone();
    let runner: Arc<Runner> = state.runner.clone();
    let app_handle = app.clone();

    let spawned = std::thread::Builder::new()
        .name(format!("downvid-download-{task_id}"))
        .spawn(move || {
            let mut run_options = prepared.run_options;
            run_options.cookie_args = prepared.cookie_args;
            let outcome = runner.run(&task_id, &run_options, |event| {
                if let Some(payload) = progress_for_event(&task_id, &url, &event) {
                    let _ = app_handle.emit("download:progress", payload);
                }
            });
            let final_payload = match outcome {
                Ok(result) => {
                    if result.paused {
                        DownloadProgress::paused(&task_id, &url, &result.file_path)
                    } else if let Some(message) = result.start_error() {
                        DownloadProgress::failed(&task_id, &url, message)
                    } else if result.code != Some(0) {
                        let code = result
                            .code
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "信号终止".to_string());
                        let tail: String = result
                            .stderr
                            .chars()
                            .rev()
                            .take(300)
                            .collect::<String>()
                            .chars()
                            .rev()
                            .collect();
                        DownloadProgress::failed(
                            &task_id,
                            &url,
                            format!("yt-dlp 退出码 {code}：{}", tail.trim()),
                        )
                    } else {
                        DownloadProgress::completed(&task_id, &url, &result.file_path)
                    }
                }
                Err(err) => DownloadProgress::failed(&task_id, &url, err.to_string()),
            };
            let _ = app_handle.emit("download:progress", final_payload);
        });

    match spawned {
        Ok(_) => StartDownloadResult::ok(),
        Err(err) => StartDownloadResult::fail(format!("无法启动下载线程：{err}")),
    }
}

/// 暂停一次下载：终止 yt-dlp 整棵进程树（由 core 负责）。
#[tauri::command]
pub(crate) fn pause_download(state: State<'_, AppState>, task_id: String) -> bool {
    state.runner.pause(&task_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use downvid_core::progress::Event;

    #[test]
    fn progress_event_maps_to_frontend_contract() {
        let event = Event::Progress {
            percent: 50.0,
            overall_percent: 25.0,
            stream_index: 1,
            stream_count: 2,
            total_bytes: 2000,
            bytes_done: 1000,
            total_size: "2 KB".to_string(),
            speed: "1 KB/s".to_string(),
            eta: "00:01".to_string(),
            eta_sec: 1.0,
            speed_bps: 1024.0,
        };
        let payload = progress_for_event("task-1", "https://example.com/v", &event).unwrap();
        assert_eq!(payload.status, "downloading");
        assert_eq!(payload.percent, 25.0);
        assert_eq!(payload.stream_percent, 50.0);
        assert_eq!(payload.stream_index, 1);
        assert_eq!(payload.stream_count, 2);
        let json = serde_json::to_value(&payload).unwrap();
        assert_eq!(json["taskId"], "task-1");
        assert_eq!(json["speedBps"], 1024.0);
        assert_eq!(json["etaSec"], 1.0);
        assert_eq!(json["streamCount"], 2);
    }

    #[test]
    fn merging_clears_speed_and_eta() {
        let event = Event::Merging {
            message: MergingKind::AudioVideo,
        };
        let payload = progress_for_event("t", "u", &event).unwrap();
        assert_eq!(payload.status, "merging");
        assert_eq!(payload.percent, 99.0);
        assert_eq!(payload.speed_bps, 0.0);
        assert_eq!(payload.eta_sec, 0.0);
        assert!(payload.message.is_some());
    }

    #[test]
    fn file_event_carries_path_at_99_percent() {
        let event = Event::File {
            path: "/out/video.mp4".to_string(),
        };
        let payload = progress_for_event("t", "u", &event).unwrap();
        assert_eq!(payload.status, "downloading");
        assert_eq!(payload.percent, 99.0);
        assert_eq!(payload.file_path.as_deref(), Some("/out/video.mp4"));
    }

    #[test]
    fn ignored_event_is_not_emitted() {
        assert!(progress_for_event("t", "u", &Event::Ignored).is_none());
    }

    #[test]
    fn final_statuses_use_camel_case_and_expected_fields() {
        let completed = DownloadProgress::completed("t", "u", "/out/a.mp4");
        let json = serde_json::to_value(&completed).unwrap();
        assert_eq!(json["status"], "completed");
        assert_eq!(json["percent"], 100.0);
        assert_eq!(json["filePath"], "/out/a.mp4");

        let failed = DownloadProgress::failed("t", "u", "boom");
        let json = serde_json::to_value(&failed).unwrap();
        assert_eq!(json["status"], "error");
        assert_eq!(json["error"], "boom");
    }

    #[test]
    fn request_maps_to_core_options() {
        let request = DownloadRequest {
            task_id: "t".to_string(),
            url: "https://youtu.be/x".to_string(),
            format_id: "137".to_string(),
            download_mode: "audio".to_string(),
            has_audio: true,
            audio_track: Some(AudioTrackRequest {
                format_id: "251".to_string(),
                language: "zh".to_string(),
                is_m3u8: true,
            }),
            subtitles: vec!["zh".to_string()],
            auto_subtitles: vec!["en".to_string()],
            output_dir: String::new(),
            filename_template: String::new(),
            direct_url: String::new(),
        };
        let settings = Settings::defaults();
        let options = build_download_options(&request, &settings);
        assert_eq!(options.task_id, "t");
        assert_eq!(options.download_mode, "audio");
        assert!(options.audio_track.as_ref().unwrap().is_m3u8);
        assert_eq!(options.subtitles, vec!["zh".to_string()]);
        assert_eq!(options.auto_subtitles, vec!["en".to_string()]);
        assert_eq!(options.filename_template, settings.filename_template);
        assert!(options.acceleration.is_some());
    }
}
