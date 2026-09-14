//! アドレスバーのタブに出すネイティブのコンテキストメニュー。
//!
//! バーは細い webview で HTML のドロップダウンははみ出せないため、Tauri のメニューを
//! ウィンドウ座標に `popup_at` で出す。タブの右クリックとホバーで出る ⋯ から呼ぶ。
//! 項目は普通のタブが「タブを固定」「名前を変更…」―「URL をコピー」「再読み込み」―「タブを閉じる」、
//! 固定タブは「固定を解除」「名前を変更…」―「URL をコピー」「再読み込み」。
//! 左へ / 右へは付けない（並べ替えはドラッグ）。
//!
//! 項目の id は `tab:<操作>:<番号>` で、アプリメニューと同じ `on_menu_event` に届くので
//! `aux_windows::on_menu_event` が `tab:` 始まりをここの `handle` に回す。
//! 「名前を変更…」は入力欄がバー側にあるので `browser-tab-rename`（番号）を emit してバーに任せる。

use tauri::menu::{ContextMenu, MenuBuilder, MenuItemBuilder, PredefinedMenuItem};
use tauri::{AppHandle, Emitter, LogicalPosition, Manager, Position};

use crate::display_window::{self, DisplayLayout, BROWSER_BAR_LABEL, WINDOW_LABEL};

const ID_PREFIX: &str = "tab:";

/// タブのメニューをバーの (x, y)（ウィンドウ論理座標。バーは左上にあるので webview 座標と同じ）に出す。
/// `popup_at` はコマンドのスレッドから呼ぶと出ないことがあるので、メインスレッドに回す
#[tauri::command]
pub fn popup_tab_menu(index: usize, x: f64, y: f64, app: AppHandle) -> Result<(), String> {
    let pinned = app
        .state::<DisplayLayout>()
        .tabs()
        .tabs
        .get(index)
        .map(|t| t.pinned)
        .ok_or("そのタブはありません")?;
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if let Err(e) = popup(&handle, index, pinned, x, y) {
            log::warn!("タブメニューを開けません: {}", e);
        }
    })
    .map_err(|e| format!("メニューを開けません: {}", e))
}

fn popup(app: &AppHandle, index: usize, pinned: bool, x: f64, y: f64) -> Result<(), String> {
    let window = app
        .get_window(WINDOW_LABEL)
        .ok_or_else(|| "表示ウィンドウが見つかりません".to_string())?;
    let err = |e: tauri::Error| format!("メニューの生成に失敗: {}", e);
    let item = |action: &str, label: &str| {
        MenuItemBuilder::with_id(format!("{ID_PREFIX}{action}:{index}"), label)
            .build(app)
            .map_err(err)
    };
    let separator = || PredefinedMenuItem::separator(app).map_err(err);

    let pin = if pinned { item("unpin", "固定を解除")? } else { item("pin", "タブを固定")? };
    let rename = item("rename", "名前を変更…")?;
    let copy = item("copy", "URL をコピー")?;
    let reload = item("reload", "再読み込み")?;
    let mut menu = MenuBuilder::new(app)
        .item(&pin)
        .item(&rename)
        .item(&separator()?)
        .item(&copy)
        .item(&reload);
    let close;
    if !pinned {
        close = item("close", "タブを閉じる")?;
        menu = menu.item(&separator()?).item(&close);
    }
    let menu = menu.build().map_err(err)?;
    menu.popup_at(window, Position::Logical(LogicalPosition::new(x, y)))
        .map_err(|e| format!("メニューを開けません: {}", e))
}

/// `tab:` 始まりのメニュー id を処理する。該当しなければ None
pub fn handle(app: &AppHandle, id: &str) -> Option<Result<(), String>> {
    let rest = id.strip_prefix(ID_PREFIX)?;
    let (action, index) = rest.split_once(':')?;
    let index = index.parse::<usize>().ok()?;
    Some(match action {
        "pin" => display_window::pin_browser_tab(index, true, app.clone()),
        "unpin" => display_window::pin_browser_tab(index, false, app.clone()),
        "rename" => app
            .emit_to(BROWSER_BAR_LABEL, "browser-tab-rename", index)
            .map_err(|e| e.to_string()),
        "copy" => display_window::copy_browser_tab_url(index, app.clone()),
        "reload" => reload_tab(app, index),
        "close" => display_window::close_browser_tab(index, app.clone()),
        _ => Ok(()),
    })
}

/// 開いているタブなら webview を再読み込み、別のタブならそのタブに切り替える（切り替えが読み直しになる）
fn reload_tab(app: &AppHandle, index: usize) -> Result<(), String> {
    if app.state::<DisplayLayout>().tabs().active == index {
        display_window::browser_history("reload".into(), app.clone())
    } else {
        display_window::select_browser_tab(index, app.clone())
    }
}
