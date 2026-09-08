//! 配布用の設定 JSON（プロファイル）。
//!
//! 管理者が1つの JSON を配り、利用者が設定画面に貼るだけで Client ID・監視チャンネル・
//! ブラウザで開くページ・レイアウト・表示設定が揃うようにする。ローカルの保存ファイル
//! （`slack-config.json` / `window-state.json`）をそのまま出すのではなく、人に渡してよい
//! 項目だけを抜いた別の型にしている。トークンやパネル位置のような端末ごとの状態は含めない。
//! 表示設定（フォント・色）はフロントの localStorage にあるので、Rust は中身を見ずに
//! `serde_json::Value` のまま素通しする。

use crate::display_window;
use crate::slack_client::SlackClientState;
use crate::storage::{BrowserPage, LayoutMode, StorageState};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

pub const PROFILE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaigayaProfile {
    #[serde(default = "default_version")]
    pub version: u32,
    /// Slack アプリの Client ID。空ならビルド埋め込みの値を使う
    #[serde(default)]
    pub slack_client_id: String,
    /// 監視チャンネルの ID 一覧（C0123... 形式）
    #[serde(default)]
    pub channels: Vec<String>,
    /// ブラウザのタブ。インポートすると今のタブを丸ごと置き換え、先頭を開く
    #[serde(default)]
    pub pages: Vec<BrowserPage>,
    /// 省略時は今のレイアウトを変えない
    #[serde(default)]
    pub layout_mode: Option<LayoutMode>,
    /// 表示設定（フロントの `DisplaySettings`）。省略時は変えない
    #[serde(default)]
    pub display: Option<serde_json::Value>,
}

fn default_version() -> u32 {
    PROFILE_VERSION
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileImportResult {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// 適用した内容の要約（ログ表示用）
    pub applied: Vec<String>,
    /// フロントが localStorage に書いて表示側へ流す表示設定
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<serde_json::Value>,
}

impl ProfileImportResult {
    fn fail(msg: String) -> Self {
        Self { success: false, error: Some(msg), applied: Vec::new(), display: None }
    }
}

/// 今の設定を配布用 JSON にして返す。表示設定はフロントから受け取って同梱する
#[tauri::command]
pub async fn export_profile(
    display: Option<serde_json::Value>,
    slack: State<'_, SlackClientState>,
    storage: State<'_, StorageState>,
) -> Result<String, String> {
    let config = slack.current_config().await;
    let state = storage.load_window_state().unwrap_or_default();
    let profile = WaigayaProfile {
        version: PROFILE_VERSION,
        slack_client_id: crate::oauth::resolve_client_id(&config.client_id),
        channels: config.channels.clone(),
        // 人が付けた名前が無ければページ自身のタイトルを name として固定する。
        // 受け取った側は開く前から一覧に名前が出て、開いた後もその名前のままになる
        pages: state
            .pages
            .iter()
            .map(|p| BrowserPage {
                title: if p.title.is_empty() { p.document_title.clone() } else { p.title.clone() },
                url: p.url.clone(),
                document_title: String::new(),
            })
            .collect(),
        layout_mode: Some(state.layout_mode),
        display,
    };
    serde_json::to_string_pretty(&profile).map_err(|e| format!("JSON変換エラー: {}", e))
}

/// 貼り付けられた JSON を検証して各設定に反映する。
/// サインイン済みならチャンネル名を埋めてポーリングを張り直す
#[tauri::command]
pub async fn import_profile(
    json: String,
    slack: State<'_, SlackClientState>,
    storage: State<'_, StorageState>,
    app_handle: AppHandle,
) -> Result<ProfileImportResult, String> {
    let profile: WaigayaProfile = match serde_json::from_str(json.trim()) {
        Ok(p) => p,
        Err(e) => return Ok(ProfileImportResult::fail(format!("JSON を読めませんでした: {}", e))),
    };
    if profile.version > PROFILE_VERSION {
        return Ok(ProfileImportResult::fail(format!(
            "この設定は新しい形式（version {}）です。アプリを更新してください",
            profile.version
        )));
    }
    // 反映前にまとめて検証する。途中で失敗して半端に適用されるのを避ける
    for ch in &profile.channels {
        let id = ch.trim();
        if id.is_empty() || !id.starts_with(['C', 'G']) || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Ok(ProfileImportResult::fail(format!(
                "チャンネル ID が不正です: {}（C0123ABC のような ID を指定してください）",
                ch
            )));
        }
    }
    for page in &profile.pages {
        if let Err(e) = display_window::normalize_browser_url(&page.url) {
            return Ok(ProfileImportResult::fail(format!("ページ「{}」: {}", page.title, e)));
        }
    }

    let mut applied = Vec::new();

    // Client ID
    let client_id = profile.slack_client_id.trim().to_string();
    if !client_id.is_empty() {
        let mut config = slack.current_config().await;
        config.client_id = client_id;
        slack.update_config(config.clone()).await;
        if let Err(e) = storage.save_config(&config) {
            return Ok(ProfileImportResult::fail(format!("Client ID の保存に失敗: {}", e)));
        }
        applied.push("Slack Client ID".to_string());
    }

    // 監視チャンネル
    if !profile.channels.is_empty() {
        slack.set_watch_channels(&profile.channels, &storage).await;
        slack.fill_channel_names(&storage).await;
        applied.push(format!("監視チャンネル {} 件", profile.channels.len()));
        let name = slack.get_current_channel_name().await;
        let _ = app_handle.emit("channel-updated", &name);
    }

    // ブラウザのタブ。丸ごと差し替えて先頭を開く
    if !profile.pages.is_empty() {
        if let Err(e) = display_window::replace_browser_tabs(&app_handle, profile.pages.clone(), 0) {
            return Ok(ProfileImportResult::fail(e));
        }
        applied.push(format!("ページ {} 件", profile.pages.len()));
    }

    // レイアウト
    if let Some(mode) = profile.layout_mode {
        if let Err(e) = display_window::apply_layout_mode(&app_handle, mode) {
            return Ok(ProfileImportResult::fail(e));
        }
        applied.push(format!("レイアウト {:?}", mode).to_lowercase());
    }

    if profile.display.is_some() {
        applied.push("表示設定".to_string());
    }

    // サインイン済みなら新しいチャンネル構成でポーリングを張り直す
    if !profile.channels.is_empty() && slack.current_config().await.has_user_token() {
        let result = slack.connect(app_handle.clone()).await;
        if !result.success {
            crate::app_log::emit_slack_warning(&app_handle, format!("設定は反映しましたが再接続に失敗: {}", result.error.unwrap_or_default()),
            );
        }
    }

    let _ = app_handle.emit("session-changed", ());
    Ok(ProfileImportResult { success: true, error: None, applied, display: profile.display })
}
