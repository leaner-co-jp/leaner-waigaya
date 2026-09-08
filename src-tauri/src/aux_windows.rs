//! 設定ウィンドウとログウィンドウ、アプリメニュー。
//!
//! 常駐するのは表示ウィンドウ（`display_window.rs`）だけで、設定とログは必要なときに
//! 開く普通の `WebviewWindow`。どちらも1つしか開かず、既に開いていれば前に出す。
//! 開き口は表示パネルの歯車（設定）とアプリメニュー（設定・ログ）。

use tauri::menu::{Menu, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

pub const SETTINGS_LABEL: &str = "settings";
pub const LOG_LABEL: &str = "log";

const MENU_SETTINGS: &str = "open-settings";
const MENU_LOG: &str = "open-log";

fn show_or_create(
    app: &AppHandle,
    label: &str,
    page: &str,
    title: &str,
    size: (f64, f64),
) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window(label) {
        existing.show().map_err(|e| e.to_string())?;
        existing.unminimize().ok();
        return existing.set_focus().map_err(|e| e.to_string());
    }
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into()))
        .title(title)
        .inner_size(size.0, size.1)
        .min_inner_size(400.0, 300.0)
        .center()
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// `dialog` は開いてすぐ出すダイアログ（今は "import" だけ）。
/// 新しく作るときは URL のハッシュで、既に開いていればイベントで伝える
pub fn open_settings(app: &AppHandle, dialog: Option<&str>) -> Result<(), String> {
    let already_open = app.get_webview_window(SETTINGS_LABEL).is_some();
    let page = match dialog {
        Some(d) if !already_open => format!("settings.html#{}", d),
        _ => "settings.html".to_string(),
    };
    show_or_create(app, SETTINGS_LABEL, &page, "Waigaya - 設定", (560.0, 760.0))?;
    if let (Some(d), true) = (dialog, already_open) {
        let _ = app.emit_to(SETTINGS_LABEL, "settings-open-dialog", d);
    }
    Ok(())
}

pub fn open_log(app: &AppHandle) -> Result<(), String> {
    show_or_create(app, LOG_LABEL, "log.html", "Waigaya - ログ", (720.0, 480.0))
}

#[tauri::command]
pub fn open_settings_window(dialog: Option<String>, app: AppHandle) -> Result<(), String> {
    open_settings(&app, dialog.as_deref())
}

#[tauri::command]
pub fn open_log_window(app: AppHandle) -> Result<(), String> {
    open_log(&app)
}

/// アプリメニューを組む。自前のメニューにすると既定の「終了」や編集メニューが消えるので、
/// PredefinedMenuItem で入れ直す。編集メニューが無いと設定画面の入力欄で Cmd+C / Cmd+V が効かない
pub fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let settings = MenuItemBuilder::with_id(MENU_SETTINGS, "設定...")
        .accelerator("CmdOrCtrl+,")
        .build(app)?;
    let log = MenuItemBuilder::with_id(MENU_LOG, "ログを表示")
        .accelerator("CmdOrCtrl+Shift+L")
        .build(app)?;

    let app_menu = SubmenuBuilder::new(app, "Leaner Waigaya")
        .about(None)
        .separator()
        .item(&settings)
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;
    let edit_menu = SubmenuBuilder::new(app, "編集")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    let window_menu = SubmenuBuilder::new(app, "ウィンドウ")
        .item(&log)
        .separator()
        .minimize()
        .item(&PredefinedMenuItem::close_window(app, Some("閉じる"))?)
        .build()?;

    Menu::with_items(app, &[&app_menu, &edit_menu, &window_menu])
}

pub fn on_menu_event(app: &AppHandle, id: &str) {
    let result = match id {
        MENU_SETTINGS => open_settings(app, None),
        MENU_LOG => open_log(app),
        _ => Ok(()),
    };
    if let Err(e) = result {
        log::warn!("メニュー操作に失敗 ({}): {}", id, e);
    }
}
