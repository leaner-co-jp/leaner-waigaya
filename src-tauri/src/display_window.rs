//! 表示ウィンドウの生成と管理。ブラウザの上に Slack 表示パネルを浮かせる構成。
//!
//! 1つの `Window` に4つの webview を載せる。Tauri の `unstable` feature が必要。
//! 設定ファイル由来の `WebviewWindow` には子 webview を追加できないため、ここで手で組む。
//!
//! - `browser-bar`  : 上端。アドレスバー（戻る/進む/再読込/URL入力）。空いた部分でウィンドウを動かす
//! - `browser-view` : バーの下、ウィンドウ全面。外部サイト（Notion など）を表示する素のブラウザ
//! - `display-view` : ブラウザの上に浮かせた Slack メッセージ表示パネル（display.html）。
//!                    見出しをつかんで移動、右下の角でリサイズ
//! - `drag-surface` : パネルの移動・リサイズ中だけウィンドウ全面に出す透明な受け皿
//!
//! パネルの移動やリサイズは、開始の mousedown こそパネル側で受けるが、その後の mousemove は
//! `drag-surface` が受ける。webview をまたぐとマウスイベントが途切れるので、動かしている
//! パネル自身で mousemove を追うとカーソルが少し外れただけでドラッグが切れてしまうため。
//! 受け皿は普段は隠しておき、ドラッグ中だけ最前面に全面表示する。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use serde::Serialize;
use tauri::webview::PageLoadEvent;
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Runtime, State, Url,
    WebviewBuilder, WebviewUrl, Window, WindowEvent,
};

use crate::storage::{PanelRect, StorageState, WindowState};

pub const WINDOW_LABEL: &str = "display";
pub const BROWSER_LABEL: &str = "browser-view";
pub const BROWSER_BAR_LABEL: &str = "browser-bar";
pub const DISPLAY_LABEL: &str = "display-view";
pub const DRAG_SURFACE_LABEL: &str = "drag-surface";

/// アドレスバーの高さ（論理ピクセル）
const BAR_HEIGHT: f64 = 36.0;
/// パネルの最小サイズ
const PANEL_MIN_WIDTH: f64 = 200.0;
const PANEL_MIN_HEIGHT: f64 = 120.0;
/// 未配置のパネルを右上に置くときの余白
const PANEL_MARGIN: f64 = 16.0;

/// パネル矩形とドラッグ状態（リサイズ時に再配置するために保持する）
pub struct DisplayLayout {
    panel: Mutex<PanelRect>,
    dragging: AtomicBool,
}

impl DisplayLayout {
    pub fn new(panel: PanelRect) -> Self {
        Self {
            panel: Mutex::new(panel),
            dragging: AtomicBool::new(false),
        }
    }
    pub fn panel(&self) -> PanelRect {
        *self.panel.lock().unwrap()
    }
    pub fn set_panel(&self, rect: PanelRect) {
        *self.panel.lock().unwrap() = rect;
    }
    fn is_dragging(&self) -> bool {
        self.dragging.load(Ordering::SeqCst)
    }
    fn set_dragging(&self, on: bool) {
        self.dragging.store(on, Ordering::SeqCst);
    }
}

/// パネルをウィンドウ内に収める。未配置（負座標）なら右上に寄せる
fn clamp_panel(rect: PanelRect, win: LogicalSize<f64>) -> PanelRect {
    let width = rect.width.clamp(PANEL_MIN_WIDTH, win.width.max(PANEL_MIN_WIDTH));
    let height = rect
        .height
        .clamp(PANEL_MIN_HEIGHT, (win.height - BAR_HEIGHT).max(PANEL_MIN_HEIGHT));
    let (x, y) = if rect.x < 0.0 || rect.y < 0.0 {
        (win.width - width - PANEL_MARGIN, BAR_HEIGHT + PANEL_MARGIN)
    } else {
        (rect.x, rect.y)
    };
    // 見出しが画面外に出ると二度とつかめなくなるので、上端はバーの下まで
    let x = x.clamp(0.0, (win.width - width).max(0.0));
    let y = y.clamp(BAR_HEIGHT, (win.height - height).max(BAR_HEIGHT));
    PanelRect { x, y, width, height }
}

/// ウィンドウの現在サイズから各 webview の位置・サイズを再配置する
fn apply_layout<R: Runtime>(window: &Window<R>, layout: &DisplayLayout) {
    let Ok(scale) = window.scale_factor() else { return };
    let Ok(size) = window.inner_size() else { return };
    let win: LogicalSize<f64> = size.to_logical(scale);
    if win.width < 1.0 || win.height < 1.0 {
        return;
    }
    let panel = clamp_panel(layout.panel(), win);
    layout.set_panel(panel);

    for webview in window.webviews() {
        match webview.label() {
            BROWSER_BAR_LABEL => {
                let _ = webview.set_position(LogicalPosition::new(0.0, 0.0));
                let _ = webview.set_size(LogicalSize::new(win.width, BAR_HEIGHT));
            }
            BROWSER_LABEL => {
                let _ = webview.set_position(LogicalPosition::new(0.0, BAR_HEIGHT));
                let _ = webview.set_size(LogicalSize::new(
                    win.width,
                    (win.height - BAR_HEIGHT).max(1.0),
                ));
            }
            DISPLAY_LABEL => {
                let _ = webview.set_position(LogicalPosition::new(panel.x, panel.y));
                let _ = webview.set_size(LogicalSize::new(panel.width, panel.height));
            }
            DRAG_SURFACE_LABEL => {
                if layout.is_dragging() {
                    let _ = webview.set_position(LogicalPosition::new(0.0, 0.0));
                    let _ = webview.set_size(LogicalSize::new(win.width, win.height));
                    let _ = webview.show();
                } else {
                    let _ = webview.hide();
                }
            }
            _ => {}
        }
    }
}

/// 表示ウィンドウを生成し、4つの webview を載せる
pub fn create(app: &tauri::App) -> tauri::Result<()> {
    let storage = app.state::<StorageState>();
    let state = storage.load_window_state().unwrap_or_default();
    app.manage(DisplayLayout::new(state.panel));

    let window = tauri::window::WindowBuilder::new(app, WINDOW_LABEL)
        .title("Waigaya - 表示")
        .inner_size(state.width, state.height)
        .position(0.0, 0.0)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .resizable(true)
        .build()?;

    let browser_url = Url::parse(&state.browser_url)
        .unwrap_or_else(|_| Url::parse(crate::storage::DEFAULT_BROWSER_URL).unwrap());

    // 位置とサイズは直後の apply_layout で決めるので、ここでは仮の値でよい
    let zero = LogicalPosition::new(0.0, 0.0);
    let unit = LogicalSize::new(100.0, 100.0);

    // 既定のデータディレクトリを共有するので Notion のログイン状態は再起動しても残る。
    // ページ遷移をアドレスバーに反映するため、読み込み完了時に URL をイベントで流す。
    // SPA 内の pushState はこのイベントに乗らないので、アドレスバー側でも定期的に
    // get_browser_url を呼んで追いかける。
    let bar_handle = app.handle().clone();
    window.add_child(
        WebviewBuilder::new(BROWSER_LABEL, WebviewUrl::External(browser_url)).on_page_load(
            move |_webview, payload| {
                if payload.event() == PageLoadEvent::Finished {
                    let _ = bar_handle.emit("browser-url-changed", payload.url().to_string());
                }
            },
        ),
        zero,
        unit,
    )?;
    window.add_child(
        WebviewBuilder::new(BROWSER_BAR_LABEL, WebviewUrl::App("browser-bar.html".into())),
        zero,
        unit,
    )?;
    // 後に追加したものが前面になる。パネルはブラウザの上、受け皿はさらにその上
    window.add_child(
        WebviewBuilder::new(DISPLAY_LABEL, WebviewUrl::App("display.html".into()))
            .transparent(true),
        zero,
        unit,
    )?;
    window.add_child(
        WebviewBuilder::new(DRAG_SURFACE_LABEL, WebviewUrl::App("drag-surface.html".into()))
            .transparent(true),
        zero,
        unit,
    )?;

    apply_layout(&window, &app.state::<DisplayLayout>());
    watch_resize(app.handle().clone(), window);
    log::info!(
        "表示ウィンドウを生成: {}x{} URL={} パネル={:?}",
        state.width,
        state.height,
        state.browser_url,
        state.panel
    );
    Ok(())
}

/// リサイズに合わせて再配置し、落ち着いたらサイズを保存する
fn watch_resize(app_handle: AppHandle, window: Window) {
    // リサイズはドラッグ中に連発するので、最後のイベントから500ms待って1回だけ書く
    let generation = Arc::new(AtomicU64::new(0));
    let window_ = window.clone();
    window.on_window_event(move |event| {
        let WindowEvent::Resized(size) = event else {
            return;
        };
        apply_layout(&window_, &app_handle.state::<DisplayLayout>());

        let scale = window_.scale_factor().unwrap_or(1.0);
        let logical: LogicalSize<f64> = size.to_logical(scale);
        // 最小化などで0になったサイズは記録しない
        if logical.width < 1.0 || logical.height < 1.0 {
            return;
        }
        let my_gen = generation.fetch_add(1, Ordering::SeqCst) + 1;
        let generation = generation.clone();
        let app_handle = app_handle.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if generation.load(Ordering::SeqCst) != my_gen {
                return;
            }
            let storage = app_handle.state::<StorageState>();
            let mut state = storage.load_window_state().unwrap_or_default();
            state.width = logical.width;
            state.height = logical.height;
            // clamp で動いたパネル位置も一緒に残す
            state.panel = app_handle.state::<DisplayLayout>().panel();
            if let Err(e) = storage.save_window_state(&state) {
                log::warn!("{}", e);
            }
        });
    });
}

// ---------------------------------------------------------------------------
// アドレスバー用コマンド
// ---------------------------------------------------------------------------

/// 保存済みのウィンドウ状態（アドレスバーの初期表示用）
#[tauri::command]
pub fn get_display_layout(storage: State<'_, StorageState>) -> WindowState {
    storage.load_window_state().unwrap_or_default()
}

/// ブラウザ webview が今表示しているURL
#[tauri::command]
pub fn get_browser_url(app: AppHandle) -> Result<String, String> {
    let webview = app
        .get_webview(BROWSER_LABEL)
        .ok_or_else(|| "ブラウザペインが見つかりません".to_string())?;
    webview
        .url()
        .map(|u| u.to_string())
        .map_err(|e| e.to_string())
}

/// ブラウザのURLを差し替えて保存する。スキームが無ければ https を補う
#[tauri::command]
pub fn set_browser_url(
    url: String,
    app: AppHandle,
    storage: State<'_, StorageState>,
) -> Result<String, String> {
    let mut text = url.trim().to_string();
    if !text.contains("://") {
        text = format!("https://{}", text);
    }
    let parsed = Url::parse(&text).map_err(|e| format!("URLが不正です: {}", e))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("http または https のURLを指定してください".into());
    }
    let webview = app
        .get_webview(BROWSER_LABEL)
        .ok_or_else(|| "ブラウザペインが見つかりません".to_string())?;
    webview
        .navigate(parsed.clone())
        .map_err(|e| format!("ページ遷移に失敗: {}", e))?;

    let mut state = storage.load_window_state().unwrap_or_default();
    state.browser_url = parsed.to_string();
    storage.save_window_state(&state)?;
    Ok(parsed.to_string())
}

/// 戻る / 進む / 再読込。Tauri に履歴 API は無いので JS の history を叩く
#[tauri::command]
pub fn browser_history(action: String, app: AppHandle) -> Result<(), String> {
    let webview = app
        .get_webview(BROWSER_LABEL)
        .ok_or_else(|| "ブラウザペインが見つかりません".to_string())?;
    match action.as_str() {
        "back" => webview.eval("history.back()"),
        "forward" => webview.eval("history.forward()"),
        "reload" => webview.reload(),
        _ => return Err(format!("不明な操作: {}", action)),
    }
    .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// パネルの移動・リサイズ用コマンド
// ---------------------------------------------------------------------------

/// 受け皿（drag-surface）に渡すドラッグ開始情報
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelDragStart {
    /// "move" か "resize"
    pub mode: String,
    /// パネル左上を基準にした、つかんだ位置
    pub offset_x: f64,
    pub offset_y: f64,
    pub panel: PanelRect,
    pub window_width: f64,
    pub window_height: f64,
}

/// ドラッグ開始。パネル側の mousedown から呼ばれる。受け皿を全面に出し、
/// `panel-drag-start` イベントで受け皿に開始情報を渡す
#[tauri::command]
pub fn begin_panel_drag(
    mode: String,
    offset_x: f64,
    offset_y: f64,
    app: AppHandle,
    layout: State<'_, DisplayLayout>,
) -> Result<(), String> {
    if !matches!(mode.as_str(), "move" | "resize") {
        return Err(format!("不明なドラッグ種別: {}", mode));
    }
    let window = app
        .get_window(WINDOW_LABEL)
        .ok_or_else(|| "表示ウィンドウが見つかりません".to_string())?;
    layout.set_dragging(true);
    apply_layout(&window, &layout);
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let win: LogicalSize<f64> = window
        .inner_size()
        .map_err(|e| e.to_string())?
        .to_logical(scale);
    let info = PanelDragStart {
        mode,
        offset_x,
        offset_y,
        panel: layout.panel(),
        window_width: win.width,
        window_height: win.height,
    };
    app.emit("panel-drag-start", &info).map_err(|e| e.to_string())
}

/// ドラッグ中のプレビュー。矩形を更新して再配置するだけで保存はしない
#[tauri::command]
pub fn preview_panel_rect(rect: PanelRect, app: AppHandle, layout: State<'_, DisplayLayout>) {
    layout.set_panel(rect);
    if let Some(window) = app.get_window(WINDOW_LABEL) {
        apply_layout(&window, &layout);
    }
}

/// ドラッグ終了。受け皿を隠し、矩形を保存する
#[tauri::command]
pub fn end_panel_drag(
    rect: PanelRect,
    app: AppHandle,
    layout: State<'_, DisplayLayout>,
    storage: State<'_, StorageState>,
) -> Result<(), String> {
    layout.set_panel(rect);
    layout.set_dragging(false);
    if let Some(window) = app.get_window(WINDOW_LABEL) {
        apply_layout(&window, &layout);
    }
    let mut state = storage.load_window_state().unwrap_or_default();
    state.panel = layout.panel();
    storage.save_window_state(&state)
}
