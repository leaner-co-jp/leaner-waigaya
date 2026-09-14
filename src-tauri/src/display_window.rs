//! 表示ウィンドウの生成と管理。ブラウザと Slack 表示を1つのウィンドウに載せる。
//!
//! 1つの `Window` に4つの webview を載せる。Tauri の `unstable` feature が必要。
//! 設定ファイル由来の `WebviewWindow` には子 webview を追加できないため、ここで手で組む。
//!
//! - `browser-bar`  : 上端。タブ列（固定タブ → 普通のタブ）・＋・歯車・レイアウト切替。空いた部分でウィンドウを動かす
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

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::webview::PageLoadEvent;
use tauri::{
    AppHandle, CursorIcon, Emitter, LogicalPosition, LogicalSize, Manager, Runtime, State, Url,
    WebviewBuilder, WebviewUrl, Window, WindowEvent,
};

use crate::storage::{
    clamp_zoom, BrowserTab, LayoutMode, PanelRect, StorageState, TabGroup, WindowState, ZOOM_STEP,
};

pub const WINDOW_LABEL: &str = "display";
pub const BROWSER_LABEL: &str = "browser-view";
pub const BROWSER_BAR_LABEL: &str = "browser-bar";
pub const DISPLAY_LABEL: &str = "display-view";
pub const DRAG_SURFACE_LABEL: &str = "drag-surface";

/// アドレスバーの高さ（論理ピクセル）。1段で、タブ列とボタンが横に並ぶ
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
    /// 文字の大きさの倍率。ブラウザ webview の set_zoom と Slack 表示の文字サイズに同じ値を使う
    zoom: Mutex<f64>,
    dragging: AtomicBool,
    /// タブ切り替えなどで遷移を頼んでから読み込みが始まるまで true。
    /// この間は webview.url() がまだ前のタブの URL を返すので、それを新しいタブに書き込まない
    navigating: AtomicBool,
    /// 遷移を頼んでから読み込みが終わるまで true。読み込み中に出る仮のタイトル
    /// （Notion なら「Notion」だけ、など）で覚えているタイトルを潰さないため
    loading: AtomicBool,
    /// ブラウザのタブ。webview は1つだけで、切り替えはそのタブの URL に遷移することで行う
    /// （あとから足した子 webview は Slack 表示の上に乗ってしまい、重なり順を変える API が無い）。
    /// 並びは常に「固定タブ…, 普通のタブ…」（`BrowserTabs::pinned_count` が境目）
    tabs: Mutex<BrowserTabs>,
}

/// ブラウザのタブ一覧と、今開いているタブの番号、タブグループと見せているグループ。
/// `tabs` は全グループぶんで、バーは `group == active_group` のタブだけを描く（番号は全体の中の番号）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTabs {
    pub tabs: Vec<BrowserTab>,
    pub active: usize,
    pub groups: Vec<TabGroup>,
    pub active_group: Option<String>,
}

impl BrowserTabs {
    /// 固定タブの枚数。配列の先頭からこの数だけが固定タブ
    fn pinned_count(&self) -> usize {
        self.tabs.iter().take_while(|t| t.pinned).count()
    }
    /// 見せているグループのタブの番号（全体の中の番号）を先頭から順に
    fn visible_indices(&self) -> Vec<usize> {
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| t.group == self.active_group)
            .map(|(i, _)| i)
            .collect()
    }
    /// 見せているグループに開けるタブが無ければ既定 URL で1枚作り、開いているタブを
    /// そのグループの中に収める。変えたら true
    fn ensure_active_visible(&mut self) -> bool {
        if self.tabs.get(self.active).map(|t| t.group == self.active_group).unwrap_or(false) {
            return false;
        }
        let group = self.active_group.clone();
        let last_url = self.groups.iter().find(|g| Some(&g.id) == group.as_ref()).and_then(|g| g.last_url.clone());
        let visible = self.visible_indices();
        self.active = visible
            .iter()
            .copied()
            .find(|&i| last_url.as_deref() == Some(self.tabs[i].home_url()))
            .or_else(|| visible.first().copied())
            .unwrap_or_else(|| {
                self.tabs.push(BrowserTab::new(crate::storage::DEFAULT_BROWSER_URL).in_group(group));
                self.tabs.len() - 1
            });
        true
    }
    /// 見せているグループに「最後に開いていたタブ」を覚えさせる（切り替えて戻ったときに開く）
    fn remember_active(&mut self) {
        let url = self.tabs.get(self.active).map(|t| t.home_url().to_string());
        if let Some(g) = self.groups.iter_mut().find(|g| Some(&g.id) == self.active_group.as_ref()) {
            g.last_url = url;
        }
    }
    fn group_exists(&self, id: &Option<String>) -> bool {
        match id {
            None => true,
            Some(id) => self.groups.iter().any(|g| &g.id == id),
        }
    }
    /// `from` の項目を `to` へ動かし、開いているタブが同じものを指し続けるように番号を直す
    fn relocate(&mut self, from: usize, to: usize) {
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        if self.active == from {
            self.active = to;
        } else {
            if self.active > from {
                self.active -= 1;
            }
            if self.active >= to {
                self.active += 1;
            }
        }
    }
}

impl DisplayLayout {
    pub fn new(state: &WindowState) -> Self {
        let mut state = state.clone();
        state.normalize_pages();
        Self {
            mode: Mutex::new(state.layout_mode),
            panel: Mutex::new(state.panel),
            split_ratio: Mutex::new(state.split_ratio),
            zoom: Mutex::new(clamp_zoom(state.zoom)),
            dragging: AtomicBool::new(false),
            navigating: AtomicBool::new(false),
            loading: AtomicBool::new(false),
            tabs: Mutex::new(BrowserTabs {
                tabs: state.tabs,
                active: state.active_tab,
                groups: state.groups,
                active_group: state.active_group,
            }),
        }
    }
    pub fn tabs(&self) -> BrowserTabs {
        self.tabs.lock().unwrap().clone()
    }
    /// 開いているタブの URL。タブ内で遷移したら `set_active_url` で追従させる
    pub fn active_url(&self) -> String {
        let tabs = self.tabs.lock().unwrap();
        tabs.tabs[tabs.active].url.clone()
    }
    /// 開いているタブの URL を差し替える。変わったときだけ true。
    /// 遷移待ちの間（まだ前のページが映っている）は無視する
    pub fn set_active_url(&self, url: &str) -> bool {
        if self.navigating.load(Ordering::SeqCst) {
            return false;
        }
        let mut tabs = self.tabs.lock().unwrap();
        let active = tabs.active;
        if tabs.tabs[active].url == url {
            return false;
        }
        tabs.tabs[active].url = url.to_string();
        true
    }
    /// 開いているタブのページタイトルを差し替える。変わったときだけ true。
    /// 読み込みが終わるまでは前のページのものか仮のタイトルなので無視する。
    /// 読み込み後の SPA 内の遷移（pushState）による変化は受け付ける
    pub fn set_active_document_title(&self, title: &str) -> bool {
        if self.loading.load(Ordering::SeqCst) || title.trim().is_empty() {
            return false;
        }
        let mut tabs = self.tabs.lock().unwrap();
        let active = tabs.active;
        if tabs.tabs[active].document_title == title {
            return false;
        }
        tabs.tabs[active].document_title = title.to_string();
        true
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
    pub fn zoom(&self) -> f64 {
        *self.zoom.lock().unwrap()
    }
    pub fn set_zoom(&self, zoom: f64) {
        *self.zoom.lock().unwrap() = clamp_zoom(zoom);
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
        state.zoom = self.zoom();
        let tabs = self.tabs();
        state.tabs = tabs.tabs;
        state.active_tab = tabs.active;
        state.groups = tabs.groups;
        state.active_group = tabs.active_group;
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

    let browser_url = Url::parse(&app.state::<DisplayLayout>().active_url())
        .unwrap_or_else(|_| Url::parse(crate::storage::DEFAULT_BROWSER_URL).unwrap());

    // 位置とサイズは直後の apply_layout で決めるので、ここでは仮の値でよい
    let zero = LogicalPosition::new(0.0, 0.0);
    let unit = LogicalSize::new(100.0, 100.0);

    // 既定のデータディレクトリを共有するので Notion のログイン状態は再起動しても残る。
    // ページ遷移をアドレスバーに反映するため、読み込み完了時に URL をイベントで流す。
    // SPA 内の pushState はこのイベントに乗らないので、アドレスバー側でも定期的に
    // get_browser_url を呼んで追いかける。
    let bar_handle = app.handle().clone();
    let title_handle = app.handle().clone();
    let browser = window.add_child(
        WebviewBuilder::new(BROWSER_LABEL, WebviewUrl::External(browser_url))
            .on_page_load(move |webview, payload| {
                // 読み込みが始まれば webview.url() は新しいページを返すようになる
                let layout = bar_handle.state::<DisplayLayout>();
                layout.navigating.store(false, Ordering::SeqCst);
                // ズームはページをまたいで残るはずだが、念のため読み込みのたびに当て直す
                let _ = webview.set_zoom(layout.zoom());
                if payload.event() == PageLoadEvent::Finished {
                    layout.loading.store(false, Ordering::SeqCst);
                    let _ = bar_handle.emit("browser-url-changed", payload.url().to_string());
                }
            })
            // ページの <title> をタブの見出しに使う。Notion はページを移るたびに変わる
            .on_document_title_changed(move |_webview, title| {
                let layout = title_handle.state::<DisplayLayout>();
                if layout.set_active_document_title(&title) {
                    let _ = save_layout(&title_handle.state::<StorageState>(), &layout);
                    let _ = title_handle.emit("browser-tabs-changed", layout.tabs());
                }
            }),
        zero,
        unit,
    )?;
    if let Err(e) = browser.set_zoom(app.state::<DisplayLayout>().zoom()) {
        log::warn!("ブラウザのズーム適用に失敗: {}", e);
    }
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
        "表示ウィンドウを生成: {}x{} mode={:?} URL={} パネル={:?} 比率={} 倍率={}",
        state.width,
        state.height,
        state.layout_mode,
        state.tabs.get(state.active_tab).map(|t| t.url.as_str()).unwrap_or(""),
        state.panel,
        state.split_ratio,
        state.zoom
    );
    Ok(())
}

/// リサイズに合わせて再配置し、落ち着いたらサイズを保存する
fn watch_resize(app_handle: AppHandle, window: Window) {
    // リサイズはドラッグ中に連発するので、最後のイベントから500ms待って1回だけ書く
    let generation = Arc::new(AtomicU64::new(0));
    let window_ = window.clone();
    window.on_window_event(move |event| {
        // 表示ウィンドウが唯一の常駐ウィンドウなので、閉じたらアプリごと終わる。
        // 設定やログのウィンドウだけが残って操作できなくなるのを防ぐ
        if let WindowEvent::CloseRequested { .. } = event {
            app_handle.exit(0);
            return;
        }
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

/// 文字の大きさの倍率を変えて保存し、ブラウザ webview のズームに当て、
/// `zoom-changed`（f64 payload）で各 webview に知らせる。Slack 表示側はこれを受けて文字サイズを変える
pub fn apply_zoom(app: &AppHandle, zoom: f64) -> Result<f64, String> {
    let layout = app.state::<DisplayLayout>();
    layout.set_zoom(zoom);
    let zoom = layout.zoom();
    if let Some(webview) = app.get_webview(BROWSER_LABEL) {
        webview
            .set_zoom(zoom)
            .map_err(|e| format!("ブラウザのズーム変更に失敗: {}", e))?;
    }
    save_layout(&app.state::<StorageState>(), &layout)?;
    let _ = app.emit("zoom-changed", zoom);
    Ok(zoom)
}

/// 今の倍率
#[tauri::command]
pub fn get_zoom(layout: State<'_, DisplayLayout>) -> f64 {
    layout.zoom()
}

/// 倍率を指定値にする（範囲外は収める）。戻り値は実際に適用した倍率
#[tauri::command]
pub fn set_zoom(zoom: f64, app: AppHandle) -> Result<f64, String> {
    apply_zoom(&app, zoom)
}

/// 倍率を1段（ZOOM_STEP）動かす。`direction` は "in" / "out" / "reset"
#[tauri::command]
pub fn step_zoom(direction: String, app: AppHandle) -> Result<f64, String> {
    let current = app.state::<DisplayLayout>().zoom();
    let next = match direction.as_str() {
        "in" => current + ZOOM_STEP,
        "out" => current - ZOOM_STEP,
        "reset" => 1.0,
        other => return Err(format!("不明なズーム操作: {}", other)),
    };
    apply_zoom(&app, next)
}

/// ブラウザ webview が今表示しているURL。アドレスバーが1秒ごとに呼ぶので、
/// ここで開いているタブの URL を追従させ、変わったときだけ保存する
#[tauri::command]
pub fn get_browser_url(app: AppHandle) -> Result<String, String> {
    let webview = app
        .get_webview(BROWSER_LABEL)
        .ok_or_else(|| "ブラウザペインが見つかりません".to_string())?;
    let url = webview.url().map(|u| u.to_string()).map_err(|e| e.to_string())?;
    if url != "about:blank" {
        let layout = app.state::<DisplayLayout>();
        if layout.set_active_url(&url) {
            let _ = save_layout(&app.state::<StorageState>(), &layout);
        }
    }
    Ok(url)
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

/// 開いているタブの URL を差し替えて保存する
pub fn navigate_browser(app: &AppHandle, storage: &StorageState, url: &str) -> Result<String, String> {
    let parsed = normalize_browser_url(url)?;
    let webview = app
        .get_webview(BROWSER_LABEL)
        .ok_or_else(|| "ブラウザペインが見つかりません".to_string())?;
    webview
        .navigate(parsed.clone())
        .map_err(|e| format!("ページ遷移に失敗: {}", e))?;

    let layout = app.state::<DisplayLayout>();
    layout.set_active_url(parsed.as_str());
    layout.navigating.store(true, Ordering::SeqCst);
    layout.loading.store(true, Ordering::SeqCst);
    save_layout(storage, &layout)?;
    let _ = app.emit("browser-tabs-changed", layout.tabs());
    Ok(parsed.to_string())
}

/// 固定タブを丸ごと差し替えて保存し、先頭を開く。設定のインポートから呼ぶ。
/// 普通のタブは閉じない（配られるのは「覚えておく URL」で、今見ているものは別）。
/// 各要素は (名前, URL, グループ名)。グループ名は同名のグループがあればそれに入れ、無ければ作る。
/// 空文字ならグループ無し。先頭の固定タブのグループを開く
pub fn replace_pinned_tabs(app: &AppHandle, pinned: Vec<(String, String, String)>) -> Result<(), String> {
    let layout = app.state::<DisplayLayout>();
    {
        let mut tabs = layout.tabs.lock().unwrap();
        let mut new_tabs = Vec::new();
        for (title, url, group_name) in pinned {
            if url.trim().is_empty() {
                continue;
            }
            let group_name = group_name.trim();
            let group = if group_name.is_empty() {
                None
            } else {
                let existing = tabs.groups.iter().find(|g| g.name == group_name).map(|g| g.id.clone());
                Some(existing.unwrap_or_else(|| {
                    let g = TabGroup::new(group_name);
                    tabs.groups.push(g.clone());
                    g.id
                }))
            };
            new_tabs.push(BrowserTab::pinned(normalize_browser_url(&url)?.to_string(), title.trim()).in_group(group));
        }
        if new_tabs.is_empty() {
            return Err("固定タブが1つもありません".into());
        }
        let pinned_count = tabs.pinned_count();
        let normal: Vec<BrowserTab> = tabs.tabs.drain(pinned_count..).collect();
        tabs.active_group = new_tabs[0].group.clone();
        tabs.tabs = new_tabs;
        tabs.tabs.extend(normal);
        tabs.active = 0;
        tabs.remember_active();
    }
    open_active_tab(app, &layout)
}

/// 開いているタブの URL に webview を遷移させ、保存して知らせる
fn open_active_tab(app: &AppHandle, layout: &DisplayLayout) -> Result<(), String> {
    let url = Url::parse(&layout.active_url()).map_err(|e| format!("URLが不正です: {}", e))?;
    let webview = app
        .get_webview(BROWSER_LABEL)
        .ok_or_else(|| "ブラウザペインが見つかりません".to_string())?;
    layout.navigating.store(true, Ordering::SeqCst);
    layout.loading.store(true, Ordering::SeqCst);
    webview
        .navigate(url)
        .map_err(|e| format!("ページ遷移に失敗: {}", e))?;
    save_layout(&app.state::<StorageState>(), layout)?;
    let _ = app.emit("browser-tabs-changed", layout.tabs());
    Ok(())
}

// ---------------------------------------------------------------------------
// タブ操作コマンド
// ---------------------------------------------------------------------------

/// タブ一覧と開いているタブの番号
#[tauri::command]
pub fn get_browser_tabs(layout: State<'_, DisplayLayout>) -> BrowserTabs {
    layout.tabs()
}

/// タブを切り替える
#[tauri::command]
pub fn select_browser_tab(index: usize, app: AppHandle) -> Result<(), String> {
    let layout = app.state::<DisplayLayout>();
    {
        let mut tabs = layout.tabs.lock().unwrap();
        if index >= tabs.tabs.len() {
            return Err("そのタブはありません".into());
        }
        if tabs.active == index {
            return Ok(());
        }
        tabs.active = index;
        tabs.active_group = tabs.tabs[index].group.clone();
        tabs.remember_active();
    }
    open_active_tab(&app, &layout)
}

/// タブを足して開く。URL を省略したら既定のページ
#[tauri::command]
pub fn add_browser_tab(url: Option<String>, app: AppHandle) -> Result<(), String> {
    let url = normalize_browser_url(url.as_deref().unwrap_or(crate::storage::DEFAULT_BROWSER_URL))?;
    let layout = app.state::<DisplayLayout>();
    {
        let mut tabs = layout.tabs.lock().unwrap();
        let group = tabs.active_group.clone();
        tabs.tabs.push(BrowserTab::new(url.to_string()).in_group(group));
        tabs.active = tabs.tabs.len() - 1;
        tabs.remember_active();
    }
    open_active_tab(&app, &layout)
}

/// 保存してタブ列に知らせる（遷移は伴わない変更のとき）
fn notify_tabs(app: &AppHandle, layout: &DisplayLayout) -> Result<(), String> {
    save_layout(&app.state::<StorageState>(), layout)?;
    let _ = app.emit("browser-tabs-changed", layout.tabs());
    Ok(())
}

/// タブを閉じる。固定タブは閉じられない。開いていたタブを閉じたら隣の普通のタブ、
/// 普通のタブが無くなれば先頭の固定タブを開く
#[tauri::command]
pub fn close_browser_tab(index: usize, app: AppHandle) -> Result<(), String> {
    let layout = app.state::<DisplayLayout>();
    let switched = {
        let mut tabs = layout.tabs.lock().unwrap();
        let tab = tabs.tabs.get(index).ok_or("そのタブはありません")?;
        if tab.pinned {
            return Err("固定タブは閉じられません。先に固定を解除してください".into());
        }
        tabs.tabs.remove(index);
        if tabs.active == index {
            // 同じグループの中で、閉じた位置以降の普通のタブ → その前のタブ → 無ければ既定 URL で1枚
            let visible = tabs.visible_indices();
            let pinned_count = tabs.pinned_count();
            let next = visible
                .iter()
                .copied()
                .find(|&i| i >= index && i >= pinned_count)
                .or_else(|| visible.iter().copied().filter(|&i| i < index).last())
                .or_else(|| visible.first().copied());
            match next {
                Some(i) => tabs.active = i,
                None => {
                    tabs.active = usize::MAX;
                    tabs.ensure_active_visible();
                }
            }
            tabs.remember_active();
            true
        } else {
            if tabs.active > index {
                tabs.active -= 1;
            }
            false
        }
    };
    if switched {
        open_active_tab(&app, &layout)
    } else {
        notify_tabs(&app, &layout)
    }
}

/// タブを固定する / 解除する。固定すると固定タブ群の末尾へ、解除すると普通のタブ群の先頭へ動く。
/// 固定した時点の URL を覚え、次回起動はそこから開く（`BrowserTab::pinned_url`）
#[tauri::command]
pub fn pin_browser_tab(index: usize, pinned: bool, app: AppHandle) -> Result<(), String> {
    let layout = app.state::<DisplayLayout>();
    {
        let mut tabs = layout.tabs.lock().unwrap();
        let tab = tabs.tabs.get_mut(index).ok_or("そのタブはありません")?;
        if tab.pinned == pinned {
            return Ok(());
        }
        tab.set_pinned(pinned);
        // 固定: 固定群の末尾（自分を除いた固定タブの数）。解除: 普通群の先頭（自分を除いた固定タブの数）
        let boundary = tabs.tabs.iter().enumerate().filter(|(i, t)| *i != index && t.pinned).count();
        tabs.relocate(index, boundary);
    }
    notify_tabs(&app, &layout)
}

/// タブに人が付けた名前を入れる。空にすればページの `<title>` に戻る
#[tauri::command]
pub fn rename_browser_tab(index: usize, title: String, app: AppHandle) -> Result<(), String> {
    let layout = app.state::<DisplayLayout>();
    {
        let mut tabs = layout.tabs.lock().unwrap();
        let tab = tabs.tabs.get_mut(index).ok_or("そのタブはありません")?;
        tab.title = title.trim().to_string();
    }
    notify_tabs(&app, &layout)
}

/// タブの並びを変える（from の項目を to の位置へ）。固定タブ群と普通のタブ群をまたぐ移動は不可
#[tauri::command]
pub fn move_browser_tab(from: usize, to: usize, app: AppHandle) -> Result<(), String> {
    let layout = app.state::<DisplayLayout>();
    {
        let mut tabs = layout.tabs.lock().unwrap();
        if from >= tabs.tabs.len() || to >= tabs.tabs.len() {
            return Err("そのタブはありません".into());
        }
        if from == to {
            return Ok(());
        }
        let pinned_count = tabs.pinned_count();
        if (from < pinned_count) != (to < pinned_count) {
            return Err("固定タブと普通のタブはまたいで並べ替えられません".into());
        }
        if tabs.tabs[from].group != tabs.tabs[to].group {
            return Err("別のグループのタブとは並べ替えられません".into());
        }
        tabs.relocate(from, to);
    }
    notify_tabs(&app, &layout)
}

/// タブの URL をクリップボードに入れる
#[tauri::command]
pub fn copy_browser_tab_url(index: usize, app: AppHandle) -> Result<(), String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    let url = app
        .state::<DisplayLayout>()
        .tabs()
        .tabs
        .get(index)
        .map(|t| t.url.clone())
        .ok_or("そのタブはありません")?;
    app.clipboard().write_text(url).map_err(|e| format!("コピーに失敗: {}", e))
}

// ---------------------------------------------------------------------------
// タブグループ
// ---------------------------------------------------------------------------

/// グループを切り替える。None は「グループ化されていないタブ」。
/// そのグループで最後に開いていたタブ（無ければ先頭、1枚も無ければ既定 URL の新しいタブ）を開く
#[tauri::command]
pub fn select_tab_group(group: Option<String>, app: AppHandle) -> Result<(), String> {
    let layout = app.state::<DisplayLayout>();
    {
        let mut tabs = layout.tabs.lock().unwrap();
        if !tabs.group_exists(&group) {
            return Err("そのグループはありません".into());
        }
        if tabs.active_group == group {
            return Ok(());
        }
        tabs.remember_active();
        tabs.active_group = group;
        tabs.active = usize::MAX;
        tabs.ensure_active_visible();
    }
    open_active_tab(&app, &layout)
}

/// 新しいグループを作って切り替える。`from_visible` なら今見せているタブを丸ごとそのグループに入れる
/// （「開いているタブから新しいグループを…」）。`tab` を渡すとそのタブだけを入れる（タブメニューの「新しいグループ…」）
#[tauri::command]
pub fn create_tab_group(name: String, from_visible: bool, tab: Option<usize>, app: AppHandle) -> Result<(), String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("グループの名前を入れてください".into());
    }
    let layout = app.state::<DisplayLayout>();
    let switched = {
        let mut tabs = layout.tabs.lock().unwrap();
        if let Some(i) = tab {
            if i >= tabs.tabs.len() {
                return Err("そのタブはありません".into());
            }
        }
        let group = TabGroup::new(name);
        let id = Some(group.id.clone());
        tabs.groups.push(group);
        if from_visible {
            let current = tabs.active_group.clone();
            for t in tabs.tabs.iter_mut().filter(|t| t.group == current) {
                t.group = id.clone();
            }
            // 見せていたタブがそのまま新しいグループになるので、開いているタブは変わらない
            tabs.active_group = id;
            tabs.remember_active();
            false
        } else if let Some(i) = tab {
            tabs.tabs[i].group = id.clone();
            let was_active = tabs.active == i;
            tabs.remember_active();
            tabs.active_group = id;
            tabs.active = i;
            tabs.remember_active();
            // 開いていたタブごと移ったなら遷移は要らない
            !was_active
        } else {
            tabs.remember_active();
            tabs.active_group = id;
            tabs.active = usize::MAX;
            tabs.ensure_active_visible();
            true
        }
    };
    if switched {
        open_active_tab(&app, &layout)
    } else {
        notify_tabs(&app, &layout)
    }
}

/// グループの名前を変える
#[tauri::command]
pub fn rename_tab_group(group: String, name: String, app: AppHandle) -> Result<(), String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("グループの名前を入れてください".into());
    }
    let layout = app.state::<DisplayLayout>();
    {
        let mut tabs = layout.tabs.lock().unwrap();
        let g = tabs.groups.iter_mut().find(|g| g.id == group).ok_or("そのグループはありません")?;
        g.name = name;
    }
    notify_tabs(&app, &layout)
}

/// グループを消す。中のタブは閉じずグループ無しへ戻す。見せていたグループならグループ無しへ切り替える
/// （開いていたタブもグループ無しへ移るので、遷移は要らない）
#[tauri::command]
pub fn delete_tab_group(group: String, app: AppHandle) -> Result<(), String> {
    let layout = app.state::<DisplayLayout>();
    {
        let mut tabs = layout.tabs.lock().unwrap();
        if !tabs.groups.iter().any(|g| g.id == group) {
            return Err("そのグループはありません".into());
        }
        tabs.groups.retain(|g| g.id != group);
        for t in tabs.tabs.iter_mut().filter(|t| t.group.as_deref() == Some(group.as_str())) {
            t.group = None;
        }
        if tabs.active_group.as_deref() == Some(group.as_str()) {
            tabs.active_group = None;
        }
        tabs.ensure_active_visible();
    }
    notify_tabs(&app, &layout)
}

/// タブを別のグループへ移す（None でグループ無しへ）。今見せているグループには残らないので、
/// 開いていたタブを移したときは同じグループの別のタブ（無ければ既定 URL の新しいタブ）を開く
#[tauri::command]
pub fn set_tab_group(index: usize, group: Option<String>, app: AppHandle) -> Result<(), String> {
    let layout = app.state::<DisplayLayout>();
    let switched = {
        let mut tabs = layout.tabs.lock().unwrap();
        if index >= tabs.tabs.len() {
            return Err("そのタブはありません".into());
        }
        if !tabs.group_exists(&group) {
            return Err("そのグループはありません".into());
        }
        if tabs.tabs[index].group == group {
            return Ok(());
        }
        tabs.tabs[index].group = group;
        let switched = tabs.ensure_active_visible();
        tabs.remember_active();
        switched
    };
    if switched {
        open_active_tab(&app, &layout)
    } else {
        notify_tabs(&app, &layout)
    }
}

/// タブに出す favicon を data URL で返す（オリジンごとにキャッシュ）。無ければ null
#[tauri::command]
pub async fn get_favicon(url: String, cache: State<'_, crate::favicon::FaviconCache>) -> Result<Option<String>, String> {
    Ok(cache.get(&url).await)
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
