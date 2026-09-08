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

/// ブラウザのタブ（設定 JSON で配るのと同じ型）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserPage {
    /// 人が付けた名前（設定 JSON の title / タブのダブルクリック）。空ならページのタイトルを出す
    #[serde(default)]
    pub title: String,
    pub url: String,
    /// ページ自身の `<title>`。`on_document_title_changed` で追従する。配布用 JSON には出さない
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub document_title: String,
}

/// displayウィンドウのサイズ（論理ピクセル）と、ブラウザ・パネルの状態
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub width: f64,
    pub height: f64,
    /// ブラウザに表示するURL（今開いているもの）
    #[serde(default = "default_browser_url")]
    pub browser_url: String,
    /// ブラウザのタブ。各ページの `url` はそのタブで最後に開いていた URL に更新される。
    /// 空なら `browser_url` から1つ作る（旧形式からの移行）
    #[serde(default)]
    pub pages: Vec<BrowserPage>,
    /// 今開いているタブの番号
    #[serde(default)]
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
    /// タブが無ければ `browser_url` から1つ作り、番号を範囲内に収め、`browser_url` を開いているタブに揃える
    pub fn normalize_pages(&mut self) {
        self.pages.retain(|p| !p.url.trim().is_empty());
        if self.pages.is_empty() {
            self.pages.push(BrowserPage {
                title: String::new(),
                url: self.browser_url.clone(),
                document_title: String::new(),
            });
        }
        if self.active_page >= self.pages.len() {
            self.active_page = 0;
        }
        self.browser_url = self.pages[self.active_page].url.clone();
    }
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            width: 1200.0,
            height: 800.0,
            browser_url: default_browser_url(),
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

    /// displayウィンドウのサイズを保存
    pub fn save_window_state(&self, state: &WindowState) -> Result<(), String> {
        let json = serde_json::to_string_pretty(state)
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
