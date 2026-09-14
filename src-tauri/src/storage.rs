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
/// - 固定タブ（`pinned`）: 再起動しても残り、配布用 JSON にも入る。閉じられない。
///   固定した時点の URL を `pinned_url` に覚え、保存・エクスポート・次回起動はそれを使う
///   （`url` はセッション中に最後に開いていたページで、固定タブでも動く）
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
    /// 固定した時点の URL。固定タブだけ持つ。ファイルに書くときは `url` にこれを入れる（`persistable`）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_url: Option<String>,
    /// 人が付けた名前。空ならページの `<title>`、それも無ければホスト名を出す
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// 属するタブグループの id（`WindowState::groups` の要素）。None なら「グループ化されていないタブ」
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

impl BrowserTab {
    pub fn new(url: impl Into<String>) -> Self {
        Self { url: url.into(), document_title: String::new(), pinned: false, pinned_url: None, title: String::new(), group: None }
    }
    pub fn pinned(url: impl Into<String>, title: impl Into<String>) -> Self {
        let url = url.into();
        Self { url: url.clone(), document_title: String::new(), pinned: true, pinned_url: Some(url), title: title.into(), group: None }
    }
    /// 固定 / 解除。固定するとその時点の URL を覚え、解除すると忘れる
    pub fn set_pinned(&mut self, pinned: bool) {
        self.pinned = pinned;
        self.pinned_url = if pinned { Some(self.url.clone()) } else { None };
    }
    /// 覚えておく URL。固定タブは固定した時点の URL、普通のタブは今の URL
    pub fn home_url(&self) -> &str {
        self.pinned_url.as_deref().unwrap_or(&self.url)
    }
    pub fn in_group(mut self, group: Option<String>) -> Self {
        self.group = group;
        self
    }
}

/// タブグループ。アドレスバーはどれか1つのグループ（または「グループ化されていないタブ」）の
/// タブだけを見せ、左端のボタンで切り替える（Notion のタブグループと同じ「切り替え」型）。
/// グループは固定タブと普通のタブをどちらも持てる。再起動しても残り、配布用 JSON には名前で入る。
/// 消しても中のタブは閉じず、グループ無しへ戻る
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabGroup {
    pub id: String,
    pub name: String,
    /// このグループで最後に開いていたタブの URL。切り替えて戻ってきたときにそのタブを開く
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_url: Option<String>,
}

impl TabGroup {
    pub fn new(name: impl Into<String>) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Self { id: format!("g{:x}", nanos), name: name.into(), last_url: None }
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
    /// タブグループ。アドレスバーのメニューに並ぶ順
    #[serde(default)]
    pub groups: Vec<TabGroup>,
    /// 今バーに見せているグループの id。None なら「グループ化されていないタブ」
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_group: Option<String>,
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
        // 起動時は固定した時点の URL から開く。旧ファイル（pinnedUrl 無し）は今の url をそれとみなす
        for t in &mut self.tabs {
            match &t.pinned_url {
                Some(u) if !u.trim().is_empty() => t.url = u.clone(),
                _ => t.pinned_url = Some(t.url.clone()),
            }
        }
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
                    pinned_url: Some(p.url.clone()),
                    title: if p.title.is_empty() { p.document_title.clone() } else { p.title.clone() },
                    group: None,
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
        self.normalize_groups();
        self.bookmarks.clear();
        self.pages.clear();
        self.browser_url.clear();
        self.active_page = 0;
    }

    /// 並び順の不変条件「固定タブ…, 普通のタブ…」を保つ（安定ソートなので群の中の順は変わらない）
    pub fn sort_tabs(&mut self) {
        self.tabs.sort_by_key(|t| !t.pinned);
    }

    /// グループの整合を取る。無いグループを指すタブはグループ無しへ戻し、
    /// 見せているグループが無くなっていればグループ無しへ。開いているタブが見せているグループの
    /// 外にあれば、そのグループのタブ（無ければ既定 URL で作ったタブ）を開く
    pub fn normalize_groups(&mut self) {
        let ids: Vec<String> = self.groups.iter().map(|g| g.id.clone()).collect();
        for t in &mut self.tabs {
            if t.group.as_ref().map(|g| !ids.contains(g)).unwrap_or(false) {
                t.group = None;
            }
        }
        if self.active_group.as_ref().map(|g| !ids.contains(g)).unwrap_or(false) {
            self.active_group = None;
        }
        let in_group = |t: &BrowserTab, g: &Option<String>| &t.group == g;
        if !self.tabs.get(self.active_tab).map(|t| in_group(t, &self.active_group)).unwrap_or(false) {
            let group = self.active_group.clone();
            let last_url = self
                .groups
                .iter()
                .find(|g| Some(&g.id) == group.as_ref())
                .and_then(|g| g.last_url.clone());
            let candidate = self
                .tabs
                .iter()
                .position(|t| in_group(t, &group) && last_url.as_deref() == Some(t.home_url()))
                .or_else(|| self.tabs.iter().position(|t| in_group(t, &group)));
            self.active_tab = match candidate {
                Some(i) => i,
                None => {
                    self.tabs.push(BrowserTab::new(default_browser_url()).in_group(group));
                    self.tabs.len() - 1
                }
            };
        }
    }

    /// ファイルに書く形。固定タブだけを残し、`url` には固定した時点の URL を入れる（次回はそこから開く）。
    /// 開いていたのが普通のタブなら見せているグループの先頭の固定タブに寄せる
    /// （無ければ次の起動時に `normalize_groups` が既定 URL のタブを作る）。
    /// 固定タブが0枚なら既定 URL で1枚作る（次の起動で開くものが無くならないように）
    pub fn persistable(&self) -> WindowState {
        let mut state = self.clone();
        let active_url = state.tabs.get(state.active_tab).filter(|t| t.pinned).map(|t| t.home_url().to_string());
        state.tabs.retain(|t| t.pinned);
        for t in &mut state.tabs {
            t.url = t.home_url().to_string();
        }
        if state.tabs.is_empty() {
            state.tabs.push(BrowserTab::pinned(default_browser_url(), ""));
        }
        state.active_tab = active_url
            .and_then(|url| state.tabs.iter().position(|t| t.url == url && t.group == state.active_group))
            .or_else(|| state.tabs.iter().position(|t| t.group == state.active_group))
            .unwrap_or(0);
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
            groups: Vec::new(),
            active_group: None,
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

    #[test]
    fn groups_are_normalized_on_load() {
        // 無いグループを指すタブはグループ無しへ。見せているグループにタブが無ければ既定 URL で作る
        let state = load(
            r#"{"width":1200,"height":800,"groups":[{"id":"g1","name":"定例"}],"activeGroup":"g1","tabs":[{"url":"https://a.example/","pinned":true,"group":"gone"}],"activeTab":0}"#,
        );
        assert_eq!(state.tabs[0].group, None);
        assert_eq!(state.active_group.as_deref(), Some("g1"));
        assert_eq!(state.tabs.len(), 2);
        assert_eq!(state.tabs[1].group.as_deref(), Some("g1"));
        assert_eq!(state.active_tab, 1);
    }

    #[test]
    fn switching_back_opens_last_url_of_group() {
        let state = load(
            r#"{"width":1200,"height":800,"groups":[{"id":"g1","name":"定例","lastUrl":"https://b.example/"}],"activeGroup":"g1","tabs":[{"url":"https://x.example/","pinned":true},{"url":"https://a.example/","pinned":true,"group":"g1"},{"url":"https://b.example/","pinned":true,"group":"g1"}],"activeTab":0}"#,
        );
        assert_eq!(state.active_tab, 2);
    }

    #[test]
    fn persistable_keeps_groups_and_active_within_group() {
        let mut state = WindowState::default();
        state.groups = vec![TabGroup { id: "g1".into(), name: "定例".into(), last_url: None }];
        state.active_group = Some("g1".into());
        state.tabs = vec![
            BrowserTab::pinned("https://p.example/", ""),
            BrowserTab::pinned("https://q.example/", "").in_group(Some("g1".into())),
            BrowserTab::new("https://n.example/").in_group(Some("g1".into())),
        ];
        state.active_tab = 2;
        let saved = state.persistable();
        assert_eq!(saved.tabs.len(), 2);
        assert_eq!(saved.active_tab, 1);
        assert_eq!(saved.groups.len(), 1);
        let json = serde_json::to_string(&saved).unwrap();
        assert!(json.contains("\"activeGroup\":\"g1\""));
    }

    #[test]
    fn pinned_tab_is_saved_and_reopened_at_pinned_url() {
        let mut state = WindowState::default();
        let mut tab = BrowserTab::new("https://a.example/home");
        tab.set_pinned(true);
        tab.url = "https://a.example/elsewhere".into(); // セッション中に別ページへ動いた
        state.tabs = vec![tab];
        let saved = state.persistable();
        assert_eq!(saved.tabs[0].url, "https://a.example/home");

        // 旧ファイル（pinnedUrl 無し）は url をそのまま固定した URL とみなす
        let loaded = load(r#"{"width":1200,"height":800,"tabs":[{"url":"https://old.example/","pinned":true}]}"#);
        assert_eq!(loaded.tabs[0].pinned_url.as_deref(), Some("https://old.example/"));
    }
}
