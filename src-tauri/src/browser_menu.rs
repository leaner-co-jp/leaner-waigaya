//! アドレスバーのタブに出すネイティブのコンテキストメニュー。
//!
//! バーは細い webview で HTML のドロップダウンははみ出せないため、Tauri のメニューを
//! ウィンドウ座標に `popup_at` で出す。タブの右クリックとホバーで出る ⋯ から呼ぶ。
//! 項目は普通のタブが「タブを固定」「名前を変更…」「グループに移動 ▸」―「URL を開く…」「URL をコピー」「再読み込み」―「タブを閉じる」、
//! 固定タブは「固定を解除」「名前を変更…」「グループに移動 ▸」―「URL を開く…」「URL をコピー」「再読み込み」。
//! 「URL を開く…」はそのタブに切り替えてからバーに URL 欄を出してもらう（⌘L と同じ `browser-open-url`）。
//! 左へ / 右へは付けない（並べ替えはドラッグ）。
//!
//! 項目の id は `tab:<操作>:<番号>[:<グループ id>]` で、アプリメニューと同じ `on_menu_event` に届くので
//! `aux_windows::on_menu_event` が `tab:` / `group:` 始まりをここの `handle` に回す。
//! 「名前を変更…」は入力欄がバー側にあるので `browser-tab-rename`（番号）を emit してバーに任せる。
//!
//! バー左端のグループボタンで出すグループ切替メニュー（`popup_group_menu`）もここ。
//! 項目は「グループ化されていないタブ」―各グループ―「開いているタブから新しいグループを…」「新しい空のグループ…」
//! ―「〜の名前を変更…」「〜を削除」（グループを見せているときだけ）。id は `group:<操作>[:<グループ id>]`。
//! 名前の入力もバー側なので、`browser-group-prompt`（`GroupPrompt`）を emit してバーに任せる。

use serde::Serialize;
use tauri::menu::{CheckMenuItemBuilder, ContextMenu, MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, Manager, Position};

use crate::display_window::{self, BrowserTabs, DisplayLayout, BROWSER_BAR_LABEL, WINDOW_LABEL};

const ID_PREFIX: &str = "tab:";
const GROUP_PREFIX: &str = "group:";

/// バーに名前の入力欄を出してもらうための合図。`kind` が何を作る / 変えるか
/// - `new`: 空のグループを作る
/// - `new-from-visible`: 今見せているタブを丸ごと入れた新しいグループを作る
/// - `new-for-tab`: `tab` 番のタブだけを入れた新しいグループを作る
/// - `rename`: `group` の名前を変える
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupPrompt {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

fn prompt(app: &AppHandle, kind: &'static str, tab: Option<usize>, group: Option<String>) -> Result<(), String> {
    app.emit_to(BROWSER_BAR_LABEL, "browser-group-prompt", GroupPrompt { kind, tab, group })
        .map_err(|e| e.to_string())
}

/// タブのメニューをバーの (x, y)（ウィンドウ論理座標。バーは左上にあるので webview 座標と同じ）に出す。
/// `popup_at` はコマンドのスレッドから呼ぶと出ないことがあるので、メインスレッドに回す
#[tauri::command]
pub fn popup_tab_menu(index: usize, x: f64, y: f64, app: AppHandle) -> Result<(), String> {
    let tabs = app.state::<DisplayLayout>().tabs();
    if index >= tabs.tabs.len() {
        return Err("そのタブはありません".into());
    }
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if let Err(e) = popup(&handle, index, &tabs, x, y) {
            log::warn!("タブメニューを開けません: {}", e);
        }
    })
    .map_err(|e| format!("メニューを開けません: {}", e))
}

fn popup(app: &AppHandle, index: usize, tabs: &BrowserTabs, x: f64, y: f64) -> Result<(), String> {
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
    let tab = &tabs.tabs[index];
    let pinned = tab.pinned;

    // 「グループに移動」サブメニュー。今いるグループはチェック付きで選べない
    let mut move_to = SubmenuBuilder::new(app, "グループに移動");
    let ungroup = CheckMenuItemBuilder::with_id(format!("{ID_PREFIX}ungroup:{index}"), "グループから外す")
        .checked(tab.group.is_none())
        .enabled(tab.group.is_some())
        .build(app)
        .map_err(err)?;
    move_to = move_to.item(&ungroup);
    if !tabs.groups.is_empty() {
        move_to = move_to.item(&separator()?);
    }
    for g in &tabs.groups {
        let here = tab.group.as_deref() == Some(g.id.as_str());
        let it = CheckMenuItemBuilder::with_id(format!("{ID_PREFIX}group:{index}:{}", g.id), &g.name)
            .checked(here)
            .enabled(!here)
            .build(app)
            .map_err(err)?;
        move_to = move_to.item(&it);
    }
    let new_group = item("newgroup", "新しいグループ…")?;
    let move_to = move_to.item(&separator()?).item(&new_group).build().map_err(err)?;

    let pin = if pinned { item("unpin", "固定を解除")? } else { item("pin", "タブを固定")? };
    let rename = item("rename", "名前を変更…")?;
    let open_url = item("openurl", "URL を開く…")?;
    let copy = item("copy", "URL をコピー")?;
    let reload = item("reload", "再読み込み")?;
    let mut menu = MenuBuilder::new(app)
        .item(&pin)
        .item(&rename)
        .item(&move_to)
        .item(&separator()?)
        .item(&open_url)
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

/// グループ切替メニューをバーの (x, y) に出す
#[tauri::command]
pub fn popup_group_menu(x: f64, y: f64, app: AppHandle) -> Result<(), String> {
    let tabs = app.state::<DisplayLayout>().tabs();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if let Err(e) = popup_groups(&handle, &tabs, x, y) {
            log::warn!("グループメニューを開けません: {}", e);
        }
    })
    .map_err(|e| format!("メニューを開けません: {}", e))
}

fn popup_groups(app: &AppHandle, tabs: &BrowserTabs, x: f64, y: f64) -> Result<(), String> {
    let window = app
        .get_window(WINDOW_LABEL)
        .ok_or_else(|| "表示ウィンドウが見つかりません".to_string())?;
    let err = |e: tauri::Error| format!("メニューの生成に失敗: {}", e);
    let separator = || PredefinedMenuItem::separator(app).map_err(err);
    let count = |group: &Option<String>| tabs.tabs.iter().filter(|t| &t.group == group).count();
    // 選択肢はチェック付き。ラベルの末尾にタブ数を添える（見せているものは数を出さずチェックだけ）
    let choice = |id: String, name: &str, group: &Option<String>| {
        let here = &tabs.active_group == group;
        let label = if here { name.to_string() } else { format!("{}    {}", name, count(group)) };
        CheckMenuItemBuilder::with_id(id, label).checked(here).build(app).map_err(err)
    };

    let ungrouped = choice(format!("{GROUP_PREFIX}select"), "グループ化されていないタブ", &None)?;
    let mut menu = MenuBuilder::new(app).item(&ungrouped).item(&separator()?);
    let mut items = Vec::new();
    for g in &tabs.groups {
        items.push(choice(format!("{GROUP_PREFIX}select:{}", g.id), &g.name, &Some(g.id.clone()))?);
    }
    for it in &items {
        menu = menu.item(it);
    }
    if !items.is_empty() {
        menu = menu.item(&separator()?);
    }
    let from_visible = MenuItemBuilder::with_id(format!("{GROUP_PREFIX}new-from-visible"), "開いているタブから新しいグループを…")
        .build(app)
        .map_err(err)?;
    let new_empty = MenuItemBuilder::with_id(format!("{GROUP_PREFIX}new"), "新しい空のグループ…")
        .build(app)
        .map_err(err)?;
    menu = menu.item(&from_visible).item(&new_empty);
    let rename;
    let delete;
    if let Some(current) = tabs.groups.iter().find(|g| Some(&g.id) == tabs.active_group.as_ref()) {
        rename = MenuItemBuilder::with_id(format!("{GROUP_PREFIX}rename:{}", current.id), format!("「{}」の名前を変更…", current.name))
            .build(app)
            .map_err(err)?;
        delete = MenuItemBuilder::with_id(format!("{GROUP_PREFIX}delete:{}", current.id), format!("「{}」を削除", current.name))
            .build(app)
            .map_err(err)?;
        menu = menu.item(&separator()?).item(&rename).item(&delete);
    }
    let menu = menu.build().map_err(err)?;
    menu.popup_at(window, Position::Logical(LogicalPosition::new(x, y)))
        .map_err(|e| format!("メニューを開けません: {}", e))
}

/// `tab:` / `group:` 始まりのメニュー id を処理する。該当しなければ None
pub fn handle(app: &AppHandle, id: &str) -> Option<Result<(), String>> {
    if let Some(rest) = id.strip_prefix(GROUP_PREFIX) {
        let (action, group) = match rest.split_once(':') {
            Some((a, g)) => (a, Some(g.to_string())),
            None => (rest, None),
        };
        return Some(match action {
            "select" => display_window::select_tab_group(group, app.clone()),
            "new" => prompt(app, "new", None, None),
            "new-from-visible" => prompt(app, "new-from-visible", None, None),
            "rename" => prompt(app, "rename", None, group),
            "delete" => match group {
                Some(g) => display_window::delete_tab_group(g, app.clone()),
                None => Ok(()),
            },
            _ => Ok(()),
        });
    }
    let rest = id.strip_prefix(ID_PREFIX)?;
    let (action, rest) = rest.split_once(':')?;
    // 番号のあとにグループ id が続くことがある（`tab:group:<番号>:<グループ id>`）
    let (index, group) = match rest.split_once(':') {
        Some((i, g)) => (i, Some(g.to_string())),
        None => (rest, None),
    };
    let index = index.parse::<usize>().ok()?;
    Some(match action {
        "pin" => display_window::pin_browser_tab(index, true, app.clone()),
        "unpin" => display_window::pin_browser_tab(index, false, app.clone()),
        "rename" => app
            .emit_to(BROWSER_BAR_LABEL, "browser-tab-rename", index)
            .map_err(|e| e.to_string()),
        "openurl" => open_url_in_tab(app, index),
        "copy" => display_window::copy_browser_tab_url(index, app.clone()),
        "reload" => reload_tab(app, index),
        "close" => display_window::close_browser_tab(index, app.clone()),
        "ungroup" => display_window::set_tab_group(index, None, app.clone()),
        "group" => display_window::set_tab_group(index, group, app.clone()),
        "newgroup" => prompt(app, "new-for-tab", Some(index), None),
        _ => Ok(()),
    })
}

/// そのタブに切り替えてから、バーに URL 欄を出してもらう
fn open_url_in_tab(app: &AppHandle, index: usize) -> Result<(), String> {
    if app.state::<DisplayLayout>().tabs().active != index {
        display_window::select_browser_tab(index, app.clone())?;
    }
    app.emit_to(BROWSER_BAR_LABEL, "browser-open-url", ()).map_err(|e| e.to_string())
}

/// 開いているタブなら webview を再読み込み、別のタブならそのタブに切り替える（切り替えが読み直しになる）
fn reload_tab(app: &AppHandle, index: usize) -> Result<(), String> {
    if app.state::<DisplayLayout>().tabs().active == index {
        display_window::browser_history("reload".into(), app.clone())
    } else {
        display_window::select_browser_tab(index, app.clone())
    }
}
