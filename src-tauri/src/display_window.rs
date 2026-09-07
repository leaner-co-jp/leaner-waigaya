//! 表示ウィンドウの生成と管理。ブラウザと Slack 表示を1つのウィンドウに載せる。
//!
//! 1つの `Window` に4つの webview を載せる。Tauri の `unstable` feature が必要。
//! 設定ファイル由来の `WebviewWindow` には子 webview を追加できないため、ここで手で組む。
//!
//! - `browser-bar`  : 上端。アドレスバー（戻る/進む/再読込/URL入力/レイアウト切替）。空いた部分でウィンドウを動かす
//! - `browser-view` : バーの下。外部サイト（Notion など）を表示する素のブラウザ
//! - `display-view` : Slack メッセージ表示（display.html）
//! - `drag-surface` : ドラッグ中だけウィンドウ全面に出す透明な受け皿。2ペインでは境目の帯にもなる
//!
//! レイアウトは2種類あり、アドレスバーのボタンで切り替える。
//! - float: ブラウザを全面に敷き、Slack 表示を浮かせたパネルとして重ねる。見出しで移動、右下の角でリサイズ
//! - split: 左にブラウザ、右に Slack 表示を並べる。境目の帯をドラッグして幅を変える
//!
//! パネルや境目のドラッグは、開始の mousedown こそその webview で受けるが、以降の mousemove は
//! `drag-surface` が受ける。webview をまたぐとマウスイベントが途切れるので、動かしている
//! webview 自身で追うとカーソルが少し外れただけでドラッグが切れてしまうため。

use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::webview::PageLoadEvent;
use tauri::{
    AppHandle, CursorIcon, Emitter, LogicalPosition, LogicalSize, Manager, Runtime, State, Url,
    WebviewBuilder, WebviewUrl, Window, WindowEvent,
};

use crate::storage::{LayoutMode, PanelRect, StorageState, WindowState};

pub const WINDOW_LABEL: &str = "display";
pub const BROWSER_LABEL: &str = "browser-view";
pub const BROWSER_BAR_LABEL: &str = "browser-bar";
pub const DISPLAY_LABEL: &str = "display-view";
pub const DRAG_SURFACE_LABEL: &str = "drag-surface";

/// アドレスバーの高さ（論理ピクセル）
const BAR_HEIGHT: f64 = 36.0;
/// 2ペインの境目の帯の幅（当たり判定）。見た目の線は drag-surface 側で中央に細く描く。
/// 6px だとつかむのが難しかったので広めにしてある
const DIVIDER_WIDTH: f64 = 16.0;
/// パネルの最小サイズ
const PANEL_MIN_WIDTH: f64 = 200.0;
const PANEL_MIN_HEIGHT: f64 = 120.0;
/// 未配置のパネルを右上に置くときの余白
const PANEL_MARGIN: f64 = 16.0;

/// レイアウト状態（リサイズ時に再配置するために保持する）
pub struct DisplayLayout {
    mode: Mutex<LayoutMode>,
    panel: Mutex<PanelRect>,
    split_ratio: Mutex<f64>,
    dragging: AtomicBool,
}

impl DisplayLayout {
    pub fn new(state: &WindowState) -> Self {
        Self {
            mode: Mutex::new(state.layout_mode),
            panel: Mutex::new(state.panel),
            split_ratio: Mutex::new(state.split_ratio),
            dragging: AtomicBool::new(false),
        }
    }
    pub fn mode(&self) -> LayoutMode {
        *self.mode.lock().unwrap()
    }
    pub fn set_mode(&self, mode: LayoutMode) {
        *self.mode.lock().unwrap() = mode;
    }
    pub fn panel(&self) -> PanelRect {
        *self.panel.lock().unwrap()
    }
    pub fn set_panel(&self, rect: PanelRect) {
        *self.panel.lock().unwrap() = rect;
    }
    pub fn split_ratio(&self) -> f64 {
        *self.split_ratio.lock().unwrap()
    }
    pub fn set_split_ratio(&self, ratio: f64) {
        *self.split_ratio.lock().unwrap() = ratio.clamp(0.1, 0.9);
    }
    fn is_dragging(&self) -> bool {
        self.dragging.load(Ordering::SeqCst)
    }
    fn set_dragging(&self, on: bool) {
        self.dragging.store(on, Ordering::SeqCst);
    }
    /// 保存用に現在の値を WindowState に書き戻す
    fn write_to(&self, state: &mut WindowState) {
        state.layout_mode = self.mode();
        state.panel = self.panel();
        state.split_ratio = self.split_ratio();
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

fn place<R: Runtime>(webview: &tauri::Webview<R>, x: f64, y: f64, w: f64, h: f64) {
    let _ = webview.set_position(LogicalPosition::new(x, y));
    let _ = webview.set_size(LogicalSize::new(w.max(1.0), h.max(1.0)));
}

/// ウィンドウの現在サイズとレイアウト状態から各 webview の位置・サイズを再配置する
fn apply_layout<R: Runtime>(window: &Window<R>, layout: &DisplayLayout) {
    let Ok(scale) = window.scale_factor() else { return };
    let Ok(size) = window.inner_size() else { return };
    let win: LogicalSize<f64> = size.to_logical(scale);
    if win.width < 1.0 || win.height < 1.0 {
        return;
    }
    let body_h = win.height - BAR_HEIGHT;
    let mode = layout.mode();
    let panel = clamp_panel(layout.panel(), win);
    layout.set_panel(panel);
    let left = (win.width * layout.split_ratio()).round();

    for webview in window.webviews() {
        match (webview.label(), mode) {
            (BROWSER_BAR_LABEL, _) => place(&webview, 0.0, 0.0, win.width, BAR_HEIGHT),

            (BROWSER_LABEL, LayoutMode::Float) => {
                place(&webview, 0.0, BAR_HEIGHT, win.width, body_h)
            }
            (DISPLAY_LABEL, LayoutMode::Float) => {
                place(&webview, panel.x, panel.y, panel.width, panel.height)
            }

            (BROWSER_LABEL, LayoutMode::Split) => place(&webview, 0.0, BAR_HEIGHT, left, body_h),
            (DISPLAY_LABEL, LayoutMode::Split) => {
                place(&webview, left, BAR_HEIGHT, win.width - left, body_h)
            }

            (DRAG_SURFACE_LABEL, _) => {
                if layout.is_dragging() {
                    place(&webview, 0.0, 0.0, win.width, win.height);
                    let _ = webview.show();
                } else if mode == LayoutMode::Split {
                    // 境目の帯として常に出しておく
                    place(
                        &webview,
                        left - DIVIDER_WIDTH / 2.0,
                        BAR_HEIGHT,
                        DIVIDER_WIDTH,
                        body_h,
                    );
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
    app.manage(DisplayLayout::new(&state));

    let window = tauri::window::WindowBuilder::new(app, WINDOW_LABEL)
        .title("Waigaya - 表示")
        .inner_size(state.width, state.height)
        .position(0.0, 0.0)
        .decorations(false)
        // ウィンドウ本体は不透明にする。ブラウザがウィンドウを敷き詰めているので透過は不要で、
        // 透過ウィンドウだと macOS が毎フレーム背後と合成するため Notion のスクロールが重くなる。
        // 上に重ねる Slack 表示と受け皿は子 webview 側の transparent で抜く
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
    // 後に追加したものが前面になる。Slack 表示はブラウザの上、受け皿はさらにその上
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
        "表示ウィンドウを生成: {}x{} mode={:?} URL={} パネル={:?} 比率={}",
        state.width,
        state.height,
        state.layout_mode,
        state.browser_url,
        state.panel,
        state.split_ratio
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
            app_handle.state::<DisplayLayout>().write_to(&mut state);
            if let Err(e) = storage.save_window_state(&state) {
                log::warn!("{}", e);
            }
        });
    });
}

/// レイアウト状態を保存する
fn save_layout(storage: &StorageState, layout: &DisplayLayout) -> Result<(), String> {
    let mut state = storage.load_window_state().unwrap_or_default();
    layout.write_to(&mut state);
    storage.save_window_state(&state)
}

fn relayout(app: &AppHandle, layout: &DisplayLayout) {
    if let Some(window) = app.get_window(WINDOW_LABEL) {
        apply_layout(&window, layout);
    }
}

// ---------------------------------------------------------------------------
// アドレスバー用コマンド
// ---------------------------------------------------------------------------

/// 現在のレイアウト状態（保存値にインメモリの値を重ねたもの）
#[tauri::command]
pub fn get_display_layout(
    storage: State<'_, StorageState>,
    layout: State<'_, DisplayLayout>,
) -> WindowState {
    let mut state = storage.load_window_state().unwrap_or_default();
    layout.write_to(&mut state);
    state
}

/// レイアウトを切り替えて保存し、`layout-changed`（LayoutMode payload）で各 webview に知らせる
#[tauri::command]
pub fn set_layout_mode(mode: LayoutMode, app: AppHandle) -> Result<(), String> {
    apply_layout_mode(&app, mode)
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

/// URL 文字列を検証して正規化する。スキームが無ければ https を補う
pub fn normalize_browser_url(url: &str) -> Result<Url, String> {
    let mut text = url.trim().to_string();
    if !text.contains("://") {
        text = format!("https://{}", text);
    }
    let parsed = Url::parse(&text).map_err(|e| format!("URLが不正です: {}", e))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("http または https のURLを指定してください".into());
    }
    Ok(parsed)
}

/// ブラウザのURLを差し替えて保存する
pub fn navigate_browser(app: &AppHandle, storage: &StorageState, url: &str) -> Result<String, String> {
    let parsed = normalize_browser_url(url)?;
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

#[tauri::command]
pub fn set_browser_url(
    url: String,
    app: AppHandle,
    storage: State<'_, StorageState>,
) -> Result<String, String> {
    navigate_browser(&app, &storage, &url)
}

/// レイアウトを切り替えて保存する（`set_layout_mode` の中身。設定 JSON の読み込みからも呼ぶ）
pub fn apply_layout_mode(app: &AppHandle, mode: LayoutMode) -> Result<(), String> {
    let layout = app.state::<DisplayLayout>();
    let storage = app.state::<StorageState>();
    layout.set_mode(mode);
    layout.set_dragging(false);
    relayout(app, &layout);
    let _ = app.emit("layout-changed", mode);
    save_layout(&storage, &layout)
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

/// マウスカーソルを差し替える。複数 webview を載せたウィンドウでは、フォーカスの無い
/// webview の CSS `cursor` が反映されないことがあるので、hover のタイミングで
/// フロント側から明示的に呼ぶ。`icon` は CursorIcon の文字列表現（"colresize" など）
#[tauri::command]
pub fn set_cursor(icon: String, app: AppHandle) -> Result<(), String> {
    let window = app
        .get_window(WINDOW_LABEL)
        .ok_or_else(|| "表示ウィンドウが見つかりません".to_string())?;
    let icon = match icon.as_str() {
        "colresize" => CursorIcon::ColResize,
        "nwseresize" => CursorIcon::NwseResize,
        "move" => CursorIcon::Move,
        _ => CursorIcon::Default,
    };
    window.set_cursor_icon(icon).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// ドラッグ用コマンド（パネルの移動・リサイズ、境目の移動）
// ---------------------------------------------------------------------------

/// 受け皿（drag-surface）に渡すドラッグ開始情報
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DragStart {
    /// "move" / "resize"（float のパネル）か "split"（2ペインの境目）
    pub mode: String,
    /// パネル左上を基準にした、つかんだ位置（move / resize のとき）
    pub offset_x: f64,
    pub offset_y: f64,
    pub panel: PanelRect,
    pub split_ratio: f64,
    pub window_width: f64,
    pub window_height: f64,
}

/// ドラッグ開始。つかんだ側の mousedown から呼ばれる。受け皿を全面に出し、
/// `drag-start` イベントで受け皿に開始情報を渡す
#[tauri::command]
pub fn begin_drag(
    mode: String,
    offset_x: f64,
    offset_y: f64,
    app: AppHandle,
    layout: State<'_, DisplayLayout>,
) -> Result<(), String> {
    if !matches!(mode.as_str(), "move" | "resize" | "split") {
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
    let info = DragStart {
        mode,
        offset_x,
        offset_y,
        panel: layout.panel(),
        split_ratio: layout.split_ratio(),
        window_width: win.width,
        window_height: win.height,
    };
    app.emit("drag-start", &info).map_err(|e| e.to_string())
}

/// ドラッグ中のプレビュー。値を更新して再配置するだけで保存はしない
#[tauri::command]
pub fn preview_drag(
    panel: Option<PanelRect>,
    split_ratio: Option<f64>,
    app: AppHandle,
    layout: State<'_, DisplayLayout>,
) {
    if let Some(rect) = panel {
        layout.set_panel(rect);
    }
    if let Some(ratio) = split_ratio {
        layout.set_split_ratio(ratio);
    }
    relayout(&app, &layout);
}

/// ドラッグ終了。受け皿を戻し、値を保存する
#[tauri::command]
pub fn end_drag(
    panel: Option<PanelRect>,
    split_ratio: Option<f64>,
    app: AppHandle,
    layout: State<'_, DisplayLayout>,
    storage: State<'_, StorageState>,
) -> Result<(), String> {
    if let Some(rect) = panel {
        layout.set_panel(rect);
    }
    if let Some(ratio) = split_ratio {
        layout.set_split_ratio(ratio);
    }
    layout.set_dragging(false);
    relayout(&app, &layout);
    save_layout(&storage, &layout)
}
