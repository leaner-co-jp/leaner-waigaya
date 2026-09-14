use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::slack_client::SlackConfig;

pub const DEFAULT_BROWSER_URL: &str = "https://www.notion.so";
pub const DEFAULT_SPLIT_RATIO: f64 = 0.6;

fn default_browser_url() -> String {
    DEFAULT_BROWSER_URL.to_string()
}
fn default_split_ratio() -> f64 {
    DEFAULT_SPLIT_RATIO
}

/// 表示ウィンドウのレイアウト
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayoutMode {
    /// ブラウザを全面に敷き、Slack 表示を浮かせたパネルとして重ねる
    #[default]
    Float,
    /// 左にブラウザ、右に Slack 表示を並べる
    Split,
}

/// ブラウザの上に浮かせる Slack 表示パネルの位置とサイズ（ウィンドウ内の論理ピクセル）。
/// x / y が負なら「まだ置いたことがない」ので、レイアウト時に右上へ寄せる
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Default for PanelRect {
    fn default() -> Self {
        Self {
            x: -1.0,
            y: -1.0,
            width: 420.0,
            height: 600.0,
        }
    }
}

/// ブラウザのタブ。配列の並びは常に「固定タブ…, 普通のタブ…」で、どの操作でもこれを崩さない。
///
/// - 固定タブ（`pinned`）: 再起動しても残り、配布用 JSON にも入る。閉じられない
/// - 普通のタブ: 今開いているだけのもの。再起動で消える
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTab {
    /// そのタブで最後に開いていた URL
    pub url: String,
    /// ページ自身の `<title>`。`on_document_title_changed` で追従する
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub document_title: String,
    /// 固定タブか
    #[serde(default)]
    pub pinned: bool,
    /// 人が付けた名前。空ならページの `<title>`、それも無ければホスト名を出す
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
}

impl BrowserTab {
    pub fn new(url: impl Into<String>) -> Self {
        Self { url: url.into(), document_title: String::new(), pinned: false, title: String::new() }
    }
    pub fn pinned(url: impl Into<String>, title: impl Into<String>) -> Self {
        Self { url: url.into(), document_title: String::new(), pinned: true, title: title.into() }
    }
}

/// 旧形式（v2.0 まで）の「ページ」と、途中版の「ブックマーク」。どちらも読み込み専用で、固定タブとして取り込む
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyPage {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub document_title: String,
}

/// displayウィンドウのサイズ（論理ピクセル）と、ブラウザ・パネルの状態
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub width: f64,
    pub height: f64,
    /// ブラウザのタブ（固定タブ → 普通のタブの順）。ファイルに書くのは固定タブだけ（`persistable`）
    #[serde(default)]
    pub tabs: Vec<BrowserTab>,
    /// 今開いているタブの番号
    #[serde(default)]
    pub active_tab: usize,
    /// 旧形式。読み込み時に固定タブへ移す。書き出さない。
    /// `pages` / `browser_url` / `active_page` は v2.0 まで、`bookmarks` は途中版のもの
    #[serde(default, skip_serializing)]
    pub bookmarks: Vec<LegacyPage>,
    #[serde(default, skip_serializing)]
    pub browser_url: String,
    #[serde(default, skip_serializing)]
    pub pages: Vec<LegacyPage>,
    #[serde(default, skip_serializing)]
    pub active_page: usize,
    /// Slack 表示パネルの位置とサイズ（float のとき）
    #[serde(default)]
    pub panel: PanelRect,
    /// レイアウトの種類
    #[serde(default)]
    pub layout_mode: LayoutMode,
    /// 左ペイン（ブラウザ）が占める幅の割合（split のとき、0.1〜0.9）
    #[serde(default = "default_split_ratio")]
    pub split_ratio: f64,
    /// 文字の大きさの倍率（ZOOM_MIN〜ZOOM_MAX、既定 1.0）。
    /// ブラウザ webview のズームと Slack 表示パネルの文字サイズを同じ値で動かす
    #[serde(default = "default_zoom")]
    pub zoom: f64,
}

/// 倍率の下限・上限・刻み。ボタン1回で ZOOM_STEP だけ動く
pub const ZOOM_MIN: f64 = 0.7;
pub const ZOOM_MAX: f64 = 2.0;
pub const ZOOM_STEP: f64 = 0.1;

fn default_zoom() -> f64 {
    1.0
}

/// 倍率を範囲に収め、浮動小数の誤差を落とす（0.1 刻みで 0.30000000000000004 のような値にならないように）
pub fn clamp_zoom(zoom: f64) -> f64 {
    let z = if zoom.is_finite() { zoom } else { 1.0 };
    (z.clamp(ZOOM_MIN, ZOOM_MAX) * 100.0).round() / 100.0
}

impl WindowState {
    /// 読み込んだ状態を整える。ファイルに残るのは固定タブだけなので普通のタブは捨て、
    /// 旧形式（`pages` / `browser_url` / 途中版の `bookmarks`）は固定タブとして取り込む。
    /// 固定タブが1つも無ければ既定 URL で1つ作り、並び順と番号を整える
    pub fn normalize_pages(&mut self) {
        self.tabs.retain(|t| t.pinned && !t.url.trim().is_empty());
        if self.tabs.is_empty() {
            let legacy: Vec<&LegacyPage> = if !self.bookmarks.is_empty() {
                self.bookmarks.iter().collect()
            } else {
                self.pages.iter().collect()
            };
            self.tabs = legacy
                .into_iter()
                .filter(|p| !p.url.trim().is_empty())
                .map(|p| BrowserTab {
                    url: p.url.clone(),
                    document_title: p.document_title.clone(),
                    pinned: true,
                    title: if p.title.is_empty() { p.document_title.clone() } else { p.title.clone() },
                })
                .collect();
            if self.tabs.is_empty() && !self.browser_url.trim().is_empty() {
                self.tabs.push(BrowserTab::pinned(self.browser_url.clone(), ""));
            }
            self.active_tab = if self.bookmarks.is_empty() { self.active_page } else { 0 };
        }
        if self.tabs.is_empty() {
            self.tabs.push(BrowserTab::pinned(default_browser_url(), ""));
        }
        self.sort_tabs();
        if self.active_tab >= self.tabs.len() {
            self.active_tab = 0;
        }
        self.bookmarks.clear();
        self.pages.clear();
        self.browser_url.clear();
        self.active_page = 0;
    }

    /// 並び順の不変条件「固定タブ…, 普通のタブ…」を保つ（安定ソートなので群の中の順は変わらない）
    pub fn sort_tabs(&mut self) {
        self.tabs.sort_by_key(|t| !t.pinned);
    }

    /// ファイルに書く形。固定タブだけを残し、開いていたのが普通のタブなら先頭の固定タブに寄せる。
    /// 固定タブが0枚なら既定 URL で1枚作る（次の起動で開くものが無くならないように）
    pub fn persistable(&self) -> WindowState {
        let mut state = self.clone();
        let active_pinned = state.tabs.get(state.active_tab).map(|t| t.pinned).unwrap_or(false);
        state.tabs.retain(|t| t.pinned);
        if state.tabs.is_empty() {
            state.tabs.push(BrowserTab::pinned(default_browser_url(), ""));
        }
        if !active_pinned || state.active_tab >= state.tabs.len() {
            state.active_tab = 0;
        }
        state
    }
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            width: 1200.0,
            height: 800.0,
            tabs: Vec::new(),
            active_tab: 0,
            bookmarks: Vec::new(),
            browser_url: String::new(),
            pages: Vec::new(),
            active_page: 0,
            panel: PanelRect::default(),
            layout_mode: LayoutMode::default(),
            split_ratio: default_split_ratio(),
            zoom: default_zoom(),
        }
    }
}

/// ストレージ管理の状態
pub struct StorageState {
    pub app_data_dir: PathBuf,
    /// 設定のインメモリキャッシュ
    config_cache: Mutex<Option<SlackConfig>>,
}

/// 一時ファイルに書いてから rename で差し替える。書き込み途中でクラッシュしても
/// 元のファイル（トークンや設定）が半端な状態で残らない。
fn write_atomic(path: &std::path::Path, content: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, content)?;
    fs::rename(&tmp, path)
}

impl StorageState {
    pub fn new(app_data_dir: PathBuf) -> Self {
        Self {
            app_data_dir,
            config_cache: Mutex::new(None),
        }
    }

    /// 設定ファイルのパスを取得
    fn config_path(&self) -> PathBuf {
        self.app_data_dir.join("slack-config.json")
    }

    /// ユーザーデータファイルのパスを取得
    pub fn users_path(&self) -> PathBuf {
        self.app_data_dir.join("users.json")
    }

    /// 絵文字データファイルのパスを取得
    pub fn emojis_path(&self) -> PathBuf {
        self.app_data_dir.join("emojis.json")
    }

    /// ウィンドウ状態ファイルのパスを取得
    fn window_state_path(&self) -> PathBuf {
        self.app_data_dir.join("window-state.json")
    }

    /// displayウィンドウの状態を保存。タブは固定タブだけ書く（`WindowState::persistable`）
    pub fn save_window_state(&self, state: &WindowState) -> Result<(), String> {
        let state = state.persistable();
        let json = serde_json::to_string_pretty(&state)
            .map_err(|e| format!("JSON変換エラー: {}", e))?;
        write_atomic(&self.window_state_path(), &json)
            .map_err(|e| format!("ウィンドウ状態保存エラー: {}", e))?;
        log::info!("ウィンドウ状態を保存しました: {}x{}", state.width, state.height);
        Ok(())
    }

    /// displayウィンドウのサイズを読み込み（未保存なら None）
    pub fn load_window_state(&self) -> Option<WindowState> {
        let path = self.window_state_path();
        if !path.exists() {
            return None;
        }
        let content = fs::read_to_string(&path).ok()?;
        let mut state: WindowState = serde_json::from_str(&content).ok()?;
        // 壊れた値で見えないウィンドウを作らないよう下限を設ける
        if state.width < 100.0 || state.height < 100.0 {
            return None;
        }
        // 小さすぎるパネルは既定値に戻す（つかむ場所が無くなる）
        if state.panel.width < 120.0 || state.panel.height < 80.0 {
            state.panel = PanelRect::default();
        }
        // 片方のペインが消える比率は既定値に戻す
        if !(0.1..=0.9).contains(&state.split_ratio) {
            state.split_ratio = DEFAULT_SPLIT_RATIO;
        }
        state.normalize_pages();
        Some(state)
    }

    /// 設定を保存
    pub fn save_config(&self, config: &SlackConfig) -> Result<(), String> {
        let json = serde_json::to_string_pretty(config)
            .map_err(|e| format!("JSON変換エラー: {}", e))?;

        write_atomic(&self.config_path(), &json)
            .map_err(|e| format!("設定保存エラー: {}", e))?;

        // キャッシュを更新
        *self.config_cache.lock().unwrap() = Some(config.clone());

        log::info!("設定を保存しました: {:?}", self.config_path());
        Ok(())
    }

    /// 設定を読み込み
    pub fn load_config(&self) -> Result<Option<SlackConfig>, String> {
        // キャッシュがあればそれを返す
        if let Some(cached) = self.config_cache.lock().unwrap().as_ref() {
            return Ok(Some(cached.clone()));
        }

        let path = self.config_path();
        if !path.exists() {
            return Ok(None);
        }

        let content = fs::read_to_string(&path)
            .map_err(|e| format!("設定読み込みエラー: {}", e))?;

        let config: SlackConfig = serde_json::from_str(&content)
            .map_err(|e| format!("JSON解析エラー: {}", e))?;

        // キャッシュに保存
        *self.config_cache.lock().unwrap() = Some(config.clone());

        log::info!("設定を読み込みました");
        Ok(Some(config))
    }

    /// ユーザーデータを保存
    pub fn save_users_data(&self, data: &serde_json::Value) -> Result<(), String> {
        let json = serde_json::to_string_pretty(data)
            .map_err(|e| format!("JSON変換エラー: {}", e))?;
        write_atomic(&self.users_path(), &json)
            .map_err(|e| format!("ユーザーデータ保存エラー: {}", e))?;
        log::info!("ユーザーデータを保存しました");
        Ok(())
    }

    /// ユーザーデータを読み込み
    pub fn load_users_data(&self) -> Result<serde_json::Value, String> {
        let path = self.users_path();
        if !path.exists() {
            return Ok(serde_json::json!({}));
        }
        let content = fs::read_to_string(&path)
            .map_err(|e| format!("ユーザーデータ読み込みエラー: {}", e))?;
        serde_json::from_str(&content)
            .map_err(|e| format!("ユーザーデータJSON解析エラー: {}", e))
    }

    /// 絵文字データを保存
    pub fn save_emojis_data(&self, data: &serde_json::Value) -> Result<(), String> {
        let json = serde_json::to_string_pretty(data)
            .map_err(|e| format!("JSON変換エラー: {}", e))?;
        write_atomic(&self.emojis_path(), &json)
            .map_err(|e| format!("絵文字データ保存エラー: {}", e))?;
        log::info!("絵文字データを保存しました");
        Ok(())
    }

    /// 絵文字データファイルの最終更新日時をUnixタイムスタンプ（秒）で取得
    pub fn get_emojis_last_updated(&self) -> Option<u64> {
        let path = self.emojis_path();
        if !path.exists() {
            return None;
        }
        fs::metadata(&path)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
    }

    /// 絵文字データを読み込み
    pub fn load_emojis_data(&self) -> Result<serde_json::Value, String> {
        let path = self.emojis_path();
        if !path.exists() {
            return Ok(serde_json::json!({}));
        }
        let content = fs::read_to_string(&path)
            .map_err(|e| format!("絵文字データ読み込みエラー: {}", e))?;
        serde_json::from_str(&content)
            .map_err(|e| format!("絵文字データJSON解析エラー: {}", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(json: &str) -> WindowState {
        let mut state: WindowState = serde_json::from_str(json).unwrap();
        state.normalize_pages();
        state
    }

    #[test]
    fn legacy_pages_become_pinned_tabs() {
        let state = load(
            r#"{"width":1200,"height":800,"pages":[{"title":"","url":"https://a.example/","documentTitle":"A"},{"title":"B","url":"https://b.example/"}],"activePage":1}"#,
        );
        assert_eq!(state.tabs.len(), 2);
        assert!(state.tabs.iter().all(|t| t.pinned));
        assert_eq!(state.tabs[0].title, "A");
        assert_eq!(state.tabs[1].title, "B");
        assert_eq!(state.active_tab, 1);
    }

    #[test]
    fn interim_bookmarks_become_pinned_tabs_and_plain_tabs_are_dropped() {
        let state = load(
            r#"{"width":1200,"height":800,"bookmarks":[{"title":"Notion","url":"https://www.notion.so/x"}],"tabs":[{"url":"https://t.example/"}],"activeTab":0}"#,
        );
        assert_eq!(state.tabs.len(), 1);
        assert!(state.tabs[0].pinned);
        assert_eq!(state.tabs[0].url, "https://www.notion.so/x");
        assert_eq!(state.tabs[0].title, "Notion");
    }

    #[test]
    fn legacy_browser_url_becomes_pinned_tab() {
        let state = load(r#"{"width":1200,"height":800,"browserUrl":"https://u.example/"}"#);
        assert_eq!(state.tabs.len(), 1);
        assert!(state.tabs[0].pinned);
    }

    #[test]
    fn empty_state_gets_default_pinned_tab() {
        let state = load(r#"{"width":1200,"height":800}"#);
        assert_eq!(state.tabs.len(), 1);
        assert!(state.tabs[0].pinned);
        assert_eq!(state.tabs[0].url, DEFAULT_BROWSER_URL);
    }

    #[test]
    fn persistable_keeps_only_pinned_and_fixes_active() {
        let mut state = WindowState::default();
        state.tabs = vec![
            BrowserTab::pinned("https://p1.example/", "P1"),
            BrowserTab::pinned("https://p2.example/", ""),
            BrowserTab::new("https://n.example/"),
        ];
        state.active_tab = 2;
        let saved = state.persistable();
        assert_eq!(saved.tabs.len(), 2);
        assert_eq!(saved.active_tab, 0);
        state.active_tab = 1;
        assert_eq!(state.persistable().active_tab, 1);

        let json = serde_json::to_string(&saved).unwrap();
        assert!(!json.contains("n.example"));
        assert!(!json.contains("bookmarks"));
    }
}
