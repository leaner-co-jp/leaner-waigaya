//! 設定ウィンドウとログウィンドウ、アプリメニュー。
//!
//! 常駐するのは表示ウィンドウ（`display_window.rs`）だけで、設定とログは必要なときに
//! 開く普通の `WebviewWindow`。どちらも1つしか開かず、既に開いていれば前に出す。
//! 開き口は表示パネルの歯車（設定）とアプリメニュー（設定・ログ）。

use tauri::menu::{Menu, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

pub const SETTINGS_LABEL: &str = "settings";
pub const LOG_LABEL: &str = "log";
pub const PROFILE_LABEL: &str = "profile";

const MENU_SETTINGS: &str = "open-settings";
const MENU_LOG: &str = "open-log";
const MENU_ZOOM_IN: &str = "zoom-in";
const MENU_ZOOM_OUT: &str = "zoom-out";
const MENU_ZOOM_RESET: &str = "zoom-reset";
const MENU_IMPORT: &str = "profile-import";
const MENU_EXPORT: &str = "profile-export";
const MENU_BACK: &str = "browser-back";
const MENU_FORWARD: &str = "browser-forward";
const MENU_RELOAD: &str = "browser-reload";
const MENU_OPEN_URL: &str = "browser-open-url";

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

pub fn open_settings(app: &AppHandle) -> Result<(), String> {
    show_or_create(app, SETTINGS_LABEL, "settings.html", "Waigaya - 設定", (560.0, 760.0))
}

/// 設定のインポート / エクスポート用の小ウィンドウ。`dialog` は "import" / "export"。
/// 新しく作るときは URL のハッシュで、既に開いていればイベントで切り替える
pub fn open_profile(app: &AppHandle, dialog: &str) -> Result<(), String> {
    if !matches!(dialog, "import" | "export") {
        return Err(format!("不明なダイアログ: {}", dialog));
    }
    if app.get_webview_window(PROFILE_LABEL).is_some() {
        show_or_create(app, PROFILE_LABEL, "profile.html", "Waigaya - 設定の受け渡し", (0.0, 0.0))?;
        let _ = app.emit_to(PROFILE_LABEL, "profile-open-dialog", dialog);
        return Ok(());
    }
    let page = format!("profile.html#{}", dialog);
    show_or_create(app, PROFILE_LABEL, &page, "Waigaya - 設定の受け渡し", (520.0, 480.0))
}

pub fn open_log(app: &AppHandle) -> Result<(), String> {
    show_or_create(app, LOG_LABEL, "log.html", "Waigaya - ログ", (720.0, 480.0))
}

#[tauri::command]
pub fn open_settings_window(app: AppHandle) -> Result<(), String> {
    open_settings(&app)
}

#[tauri::command]
pub fn open_profile_window(dialog: String, app: AppHandle) -> Result<(), String> {
    open_profile(&app, &dialog)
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
    // 配布用の設定 JSON の受け渡し（profile ウィンドウ）。アドレスバーには置かない
    let import = MenuItemBuilder::with_id(MENU_IMPORT, "設定をインポート...").build(app)?;
    let export = MenuItemBuilder::with_id(MENU_EXPORT, "設定をエクスポート...").build(app)?;

    let app_menu = SubmenuBuilder::new(app, "Leaner Waigaya")
        .about(None)
        .separator()
        .item(&settings)
        .item(&import)
        .item(&export)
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
    // 文字の大きさ。ブラウザのズームと Slack 表示の文字サイズを一緒に動かす（display_window::step_zoom）
    let zoom_in = MenuItemBuilder::with_id(MENU_ZOOM_IN, "文字を大きく")
        .accelerator("CmdOrCtrl+=")
        .build(app)?;
    let zoom_out = MenuItemBuilder::with_id(MENU_ZOOM_OUT, "文字を小さく")
        .accelerator("CmdOrCtrl+-")
        .build(app)?;
    let zoom_reset = MenuItemBuilder::with_id(MENU_ZOOM_RESET, "文字を標準の大きさに")
        .accelerator("CmdOrCtrl+0")
        .build(app)?;
    // ブラウザの操作。バーからは外したのでここが入口（⌘L の URL 欄はバーに出る）
    let back = MenuItemBuilder::with_id(MENU_BACK, "戻る")
        .accelerator("CmdOrCtrl+[")
        .build(app)?;
    let forward = MenuItemBuilder::with_id(MENU_FORWARD, "進む")
        .accelerator("CmdOrCtrl+]")
        .build(app)?;
    let reload = MenuItemBuilder::with_id(MENU_RELOAD, "再読み込み")
        .accelerator("CmdOrCtrl+R")
        .build(app)?;
    let open_url = MenuItemBuilder::with_id(MENU_OPEN_URL, "URL を開く...")
        .accelerator("CmdOrCtrl+L")
        .build(app)?;
    let view_menu = SubmenuBuilder::new(app, "表示")
        .item(&back)
        .item(&forward)
        .item(&reload)
        .item(&open_url)
        .separator()
        .item(&zoom_in)
        .item(&zoom_out)
        .item(&zoom_reset)
        .build()?;
    let window_menu = SubmenuBuilder::new(app, "ウィンドウ")
        .item(&log)
        .separator()
        .minimize()
        .item(&PredefinedMenuItem::close_window(app, Some("閉じる"))?)
        .build()?;

    Menu::with_items(app, &[&app_menu, &edit_menu, &view_menu, &window_menu])
}

pub fn on_menu_event(app: &AppHandle, id: &str) {
    // アドレスバーのタブメニュー（browser_menu）の項目もここに届く
    if let Some(result) = crate::browser_menu::handle(app, id) {
        if let Err(e) = result {
            log::warn!("タブメニュー操作に失敗 ({}): {}", id, e);
        }
        return;
    }
    let result = match id {
        MENU_SETTINGS => open_settings(app),
        MENU_LOG => open_log(app),
        MENU_IMPORT => open_profile(app, "import"),
        MENU_EXPORT => open_profile(app, "export"),
        MENU_BACK => crate::display_window::browser_history("back".into(), app.clone()),
        MENU_FORWARD => crate::display_window::browser_history("forward".into(), app.clone()),
        MENU_RELOAD => crate::display_window::browser_history("reload".into(), app.clone()),
        // URL 欄はバーの中に出す（バーの webview は細く、外にはみ出せない）
        MENU_OPEN_URL => app
            .emit_to(crate::display_window::BROWSER_BAR_LABEL, "browser-open-url", ())
            .map_err(|e| e.to_string()),
        MENU_ZOOM_IN => step_zoom(app, "in"),
        MENU_ZOOM_OUT => step_zoom(app, "out"),
        MENU_ZOOM_RESET => step_zoom(app, "reset"),
        _ => Ok(()),
    };
    if let Err(e) = result {
        log::warn!("メニュー操作に失敗 ({}): {}", id, e);
    }
}

fn step_zoom(app: &AppHandle, direction: &str) -> Result<(), String> {
    crate::display_window::step_zoom(direction.to_string(), app.clone()).map(|_| ())
}
