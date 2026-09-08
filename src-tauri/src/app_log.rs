//! アプリ内ログ。以前はコントロールウィンドウの React state に溜めていたが、
//! ウィンドウが開いている間しか残らなかった。ここに Rust 側で保持しておき、
//! ログウィンドウを後から開いても開く前の分が見えるようにする。
//!
//! Slack 系のイベント（`slack-debug` / `slack-warning` / `slack-error` など）は
//! ここの `emit_*` を通して出す。既存のイベント名で emit しつつ、同じ内容を
//! リングバッファに積んで `log-appended` でログウィンドウに流す。

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};

/// 保持する件数
const MAX_ENTRIES: usize = 300;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: u64,
    /// UNIX ミリ秒
    pub at: u64,
    /// "info" / "warn" / "error"
    pub level: &'static str,
    pub category: String,
    pub message: String,
}

#[derive(Default)]
pub struct LogStore {
    entries: Mutex<VecDeque<LogEntry>>,
    next_id: AtomicU64,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// ログを1件積んで `log-appended` で流す
pub fn record(app: &AppHandle, level: &'static str, category: &str, message: impl Into<String>) {
    let message = message.into();
    match level {
        "error" => log::error!("[{}] {}", category, message),
        "warn" => log::warn!("[{}] {}", category, message),
        _ => log::info!("[{}] {}", category, message),
    }
    let Some(store) = app.try_state::<LogStore>() else {
        return;
    };
    let entry = LogEntry {
        id: store.next_id.fetch_add(1, Ordering::SeqCst),
        at: now_ms(),
        level,
        category: category.to_string(),
        message,
    };
    {
        let mut entries = store.entries.lock().unwrap();
        if entries.len() >= MAX_ENTRIES {
            entries.pop_front();
        }
        entries.push_back(entry.clone());
    }
    let _ = app.emit("log-appended", &entry);
}

pub fn info(app: &AppHandle, category: &str, message: impl Into<String>) {
    record(app, "info", category, message);
}

pub fn warn(app: &AppHandle, category: &str, message: impl Into<String>) {
    record(app, "warn", category, message);
}

pub fn error(app: &AppHandle, category: &str, message: impl Into<String>) {
    record(app, "error", category, message);
}

// --- Slack 接続イベント。既存のイベント名で emit しつつログにも残す ---

/// 接続は生きているが伝えたいこと
pub fn emit_slack_warning(app: &AppHandle, message: impl Into<String>) {
    let message = message.into();
    let _ = app.emit("slack-warning", &message);
    warn(app, "接続", message);
}

/// 接続が死んだ。UI は切断表示になる
pub fn emit_slack_error(app: &AppHandle, message: impl Into<String>) {
    let message = message.into();
    let _ = app.emit("slack-error", &message);
    error(app, "接続", message);
}

pub fn emit_slack_debug(app: &AppHandle, message: impl Into<String>) {
    let message = message.into();
    let _ = app.emit("slack-debug", &message);
    info(app, "接続", message);
}

/// 溜まっているログを古い順で返す
#[tauri::command]
pub fn get_logs(store: State<'_, LogStore>) -> Vec<LogEntry> {
    store.entries.lock().unwrap().iter().cloned().collect()
}

#[tauri::command]
pub fn clear_logs(store: State<'_, LogStore>) {
    store.entries.lock().unwrap().clear();
}
