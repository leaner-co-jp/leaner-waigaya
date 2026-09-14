use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tauri::Emitter;
use tokio::sync::RwLock;

mod poller;

// === 型定義 (TypeScript types.ts に対応) ===

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SlackConfig {
    #[serde(default)]
    pub channels: Vec<String>,
    #[serde(default)]
    pub watched_channel_data: HashMap<String, SlackChannel>,
    /// OAuth（PKCE）で取得したユーザートークン（xoxp）
    #[serde(default)]
    pub user_token: String,
    /// トークンローテーションが有効なときだけ入る
    #[serde(default)]
    pub refresh_token: String,
    /// user_token の失効時刻（UNIX 秒）。None なら無期限
    #[serde(default)]
    pub token_expires_at: Option<u64>,
    #[serde(default)]
    pub authed_user_id: String,
    #[serde(default)]
    pub team_name: String,
    /// Slack アプリの Client ID。空ならビルド時に埋め込んだ値（`oauth::built_in_client_id`）を使う
    #[serde(default)]
    pub client_id: String,
}

impl SlackConfig {
    pub fn has_user_token(&self) -> bool {
        !self.user_token.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlackChannel {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub is_private: Option<bool>,
    #[serde(default)]
    pub is_member: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlackMessage {
    pub text: String,
    pub user: String,
    #[serde(rename = "userIcon")]
    pub user_icon: String,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub timestamp: Option<String>,
    #[serde(rename = "_queueAction", default)]
    pub queue_action: Option<String>,
    #[serde(rename = "threadTs", default)]
    pub thread_ts: Option<String>,
    #[serde(rename = "replyToUser", default)]
    pub reply_to_user: Option<String>,
    #[serde(rename = "replyToText", default)]
    pub reply_to_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<ImageData>>,
    /// 画像を非同期取得中。テキストが空でもフロントのキューから捨てられないようにする
    #[serde(rename = "hasPendingImages", default, skip_serializing_if = "std::ops::Not::not")]
    pub has_pending_images: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageData {
    #[serde(rename = "dataUrl")]
    pub data_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SlackFileObject {
    #[allow(dead_code)]
    id: Option<String>,
    mimetype: Option<String>,
    url_private_download: Option<String>,
    url_private: Option<String>,
    thumb_480: Option<String>,
    thumb_360: Option<String>,
    #[allow(dead_code)]
    name: Option<String>,
    #[allow(dead_code)]
    filetype: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlackConnectionResult {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelListResult {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channels: Option<Vec<SlackChannel>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelActionResult {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomEmoji {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmojiListResult {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emojis: Option<Vec<CustomEmoji>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchedChannelsResult {
    pub ids: Vec<String>,
    pub data: HashMap<String, SlackChannel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheStatus {
    pub users: usize,
    pub emojis: usize,
}

/// 表示に必要なユーザー情報だけを持つ。users.list の生データは1人あたり
/// 2KB 近くあるが、実際に使うのは名前とアイコンだけなので絞って保持する。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CachedUser {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub real_name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub image: String,
}

impl CachedUser {
    /// Slack の user オブジェクト（users.list / users.info）と、旧形式・新形式の
    /// users.json のどちらからも読めるようにしておく。
    pub fn from_json(v: &serde_json::Value) -> Self {
        let str_at = |v: &serde_json::Value, key: &str| -> String {
            v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
        };
        let profile = v.get("profile");
        let display_name = {
            let flat = str_at(v, "display_name");
            if !flat.is_empty() { flat } else { profile.map(|p| str_at(p, "display_name")).unwrap_or_default() }
        };
        let image = {
            let flat = str_at(v, "image");
            if !flat.is_empty() {
                flat
            } else if let Some(p) = profile {
                let i72 = str_at(p, "image_72");
                if !i72.is_empty() { i72 } else { str_at(p, "image_48") }
            } else {
                String::new()
            }
        };
        Self {
            name: str_at(v, "name"),
            real_name: str_at(v, "real_name"),
            display_name,
            image,
        }
    }

    fn unknown() -> Self {
        Self { name: "unknown".to_string(), ..Default::default() }
    }

    /// 表示名（real_name → name の順）
    pub fn label(&self) -> &str {
        if !self.real_name.is_empty() { &self.real_name }
        else if !self.name.is_empty() { &self.name }
        else { "unknown" }
    }

    /// メンション展開用（display_name → real_name → name の順）
    pub fn mention_label(&self) -> &str {
        if !self.display_name.is_empty() { &self.display_name } else { self.label() }
    }
}

// === Slack API レスポンス型 ===

#[derive(Debug, Deserialize)]
struct AuthTestResponse {
    ok: bool,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ConversationsListResponse {
    ok: bool,
    #[serde(default)]
    channels: Vec<ConversationChannel>,
    #[serde(default)]
    response_metadata: Option<ResponseMetadata>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ConversationChannel {
    id: String,
    name: String,
    #[serde(default)]
    is_private: bool,
    #[serde(default)]
    is_member: bool,
}

#[derive(Debug, Deserialize)]
struct ConversationsInfoResponse {
    #[allow(dead_code)]
    ok: bool,
    #[serde(default)]
    channel: Option<ConversationChannel>,
}

#[derive(Debug, Deserialize)]
struct ResponseMetadata {
    #[serde(default)]
    next_cursor: String,
}

#[derive(Debug, Deserialize)]
struct UsersListResponse {
    ok: bool,
    #[serde(default)]
    members: Vec<serde_json::Value>,
    #[serde(default)]
    response_metadata: Option<ResponseMetadata>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UsersInfoResponse {
    #[allow(dead_code)]
    ok: bool,
    #[serde(default)]
    user: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct EmojiListResponse {
    ok: bool,
    #[serde(default)]
    emoji: HashMap<String, String>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ConversationsRepliesResponse {
    ok: bool,
    #[serde(default)]
    messages: Vec<ReplyMessage>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ReplyMessage {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    user: Option<String>,
}

// === イベント関連型 ===

#[derive(Debug, Clone, Serialize)]
struct MessageImagesReady {
    channel: String,
    timestamp: String,
    images: Vec<ImageData>,
}

#[derive(Debug, Deserialize)]
struct SlackEvent {
    #[serde(rename = "type")]
    event_type: Option<String>,
    #[serde(default)]
    subtype: Option<String>,
    channel: Option<String>,
    user: Option<String>,
    text: Option<String>,
    ts: Option<String>,
    thread_ts: Option<String>,
    #[allow(dead_code)]
    #[serde(default)]
    parent_user_id: Option<String>,
    #[serde(default)]
    files: Option<Vec<SlackFileObject>>,
    #[serde(default)]
    reaction: Option<String>,
    #[serde(default)]
    item: Option<SlackReactionItem>,
}

#[derive(Debug, Deserialize)]
struct SlackReactionItem {
    #[serde(rename = "type")]
    #[allow(dead_code)]
    item_type: Option<String>,
    channel: Option<String>,
    ts: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct SlackReactionEvent {
    action: String,
    reaction: String,
    user: String,
    channel: String,
    message_ts: String,
}

// === エラーコード翻訳 ===

fn translate_slack_error(code: &str) -> String {
    match code {
        "invalid_auth" | "token_revoked" | "token_expired" | "not_authed" =>
            "トークンが無効または失効しています。もう一度 Slack でサインインしてください。",
        "missing_scope" =>
            "ユーザートークンに必要な権限がありません。Slack アプリの User Token Scopes を確認して再サインインしてください。",
        "account_inactive" =>
            "Slackアカウントが無効化されています。",
        _ => return format!("Slack APIエラー: {}", code),
    }.to_string()
}

const HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const IMAGE_FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
static HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
static IMAGE_HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

fn http_client() -> &'static reqwest::Client {
    HTTP_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .build()
            .unwrap_or_default()
    })
}

fn image_http_client() -> &'static reqwest::Client {
    IMAGE_HTTP_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(HTTP_TIMEOUT)
            .build()
            .unwrap_or_default()
    })
}

/// 起動通知に載せる「誰が起動したか」。OSのユーザー名とホスト名で、マシン単位に区別できる。
// === SlackClient 本体 ===

pub struct SlackClientState {
    inner: Arc<RwLock<SlackClientInner>>,
}

struct SlackClientInner {
    config: SlackConfig,
    is_connected: bool,
    watched_channels: std::collections::HashSet<String>,
    user_cache: HashMap<String, CachedUser>,
    custom_emoji_cache: HashMap<String, String>,
    current_channel_name: String,
    poll_cancel: Option<tokio::sync::watch::Sender<bool>>,
    poll_task: Option<tokio::task::JoinHandle<()>>,
    last_event_at: Option<std::time::SystemTime>,
    /// 切れた理由。接続できたら消す。表示パネルと設定画面が「再サインインが要る」と示すのに使う
    last_error: Option<String>,
}

impl SlackClientInner {
    /// 表示パネルの見出しに出すチャンネル名を監視一覧から決め直す。
    /// 先頭の監視チャンネルの名前（まだ名前が取れていなければ ID）、無ければ既定の "waigaya"
    fn refresh_current_channel_name(&mut self) {
        self.current_channel_name = self
            .config
            .channels
            .first()
            .map(|id| {
                self.config
                    .watched_channel_data
                    .get(id)
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| id.clone())
            })
            .unwrap_or_else(|| "waigaya".to_string());
    }
}

impl SlackClientState {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(RwLock::new(SlackClientInner {
                config: SlackConfig::default(),
                is_connected: false,
                watched_channels: std::collections::HashSet::new(),
                user_cache: HashMap::new(),
                custom_emoji_cache: HashMap::new(),
                current_channel_name: "waigaya".to_string(),
                poll_cancel: None,
                poll_task: None,
                last_event_at: None,
                last_error: None,
            })),
        }
    }

    // --- 設定管理 ---

    pub async fn update_config(&self, config: SlackConfig) {
        let mut inner = self.inner.write().await;
        if !config.channels.is_empty() {
            log::info!("監視チャンネルを復元: {:?}", config.channels);
            inner.watched_channels = config.channels.iter().cloned().collect();
        }
        inner.config = SlackConfig {
            channels: if config.channels.is_empty() {
                inner.config.channels.clone()
            } else {
                config.channels
            },
            watched_channel_data: if config.watched_channel_data.is_empty() {
                inner.config.watched_channel_data.clone()
            } else {
                config.watched_channel_data
            },
            // OAuth 系は1組で差し替える（トークンだけ新しくて期限が古い、を避ける）
            user_token: if config.user_token.is_empty() {
                inner.config.user_token.clone()
            } else {
                config.user_token.clone()
            },
            refresh_token: if config.user_token.is_empty() {
                inner.config.refresh_token.clone()
            } else {
                config.refresh_token.clone()
            },
            token_expires_at: if config.user_token.is_empty() {
                inner.config.token_expires_at
            } else {
                config.token_expires_at
            },
            authed_user_id: if config.user_token.is_empty() {
                inner.config.authed_user_id.clone()
            } else {
                config.authed_user_id.clone()
            },
            team_name: if config.user_token.is_empty() {
                inner.config.team_name.clone()
            } else {
                config.team_name.clone()
            },
            client_id: if config.client_id.is_empty() {
                inner.config.client_id.clone()
            } else {
                config.client_id
            },
        };
        inner.refresh_current_channel_name();
    }

    /// サインアウト。ユーザートークン一式を消す（監視チャンネルは残す）
    pub async fn clear_user_token(&self) -> SlackConfig {
        let mut inner = self.inner.write().await;
        inner.config.user_token.clear();
        inner.config.refresh_token.clear();
        inner.config.token_expires_at = None;
        inner.config.authed_user_id.clear();
        inner.config.team_name.clear();
        inner.last_error = None;
        inner.config.clone()
    }

    pub async fn current_config(&self) -> SlackConfig {
        self.inner.read().await.config.clone()
    }

    pub async fn get_current_channel_name(&self) -> String {
        self.inner.read().await.current_channel_name.clone()
    }

    pub async fn is_connected(&self) -> bool {
        self.inner.read().await.is_connected
    }

    pub async fn last_error(&self) -> Option<String> {
        self.inner.read().await.last_error.clone()
    }

    /// 接続が切れた理由を覚える（`get_session_status` で UI に出す）
    pub async fn set_last_error(&self, msg: impl Into<String>) {
        self.inner.write().await.last_error = Some(msg.into());
    }

    // --- 接続管理 ---

    pub async fn test_connection(&self) -> SlackConnectionResult {
        let user_token = self.inner.read().await.config.user_token.clone();
        if user_token.is_empty() {
            return SlackConnectionResult {
                success: false,
                error: Some("Slack にサインインしていません".to_string()),
            };
        }
        match self.auth_test(&user_token).await {
            Ok(resp) if resp.ok => SlackConnectionResult { success: true, error: None },
            Ok(resp) => SlackConnectionResult {
                success: false,
                error: Some(format!(
                    "認証失敗: {}",
                    translate_slack_error(resp.error.as_deref().unwrap_or("unknown"))
                )),
            },
            Err(e) => SlackConnectionResult {
                success: false,
                error: Some(format!("接続エラー: {}", e)),
            },
        }
    }

    /// ユーザートークンでポーリングを始める。走っているものがあれば止めてから張り直す
    pub async fn connect(&self, app_handle: tauri::AppHandle) -> SlackConnectionResult {
        if !self.inner.read().await.config.has_user_token() {
            return SlackConnectionResult {
                success: false,
                error: Some("Slack にサインインしていません".to_string()),
            };
        }
        self.stop_polling().await;

        let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
        let inner_clone = self.inner.clone();
        let handle = tokio::spawn(async move {
            Self::run_polling(inner_clone, app_handle, cancel_rx).await;
        });
        let mut inner = self.inner.write().await;
        inner.poll_cancel = Some(cancel_tx);
        inner.poll_task = Some(handle);
        SlackConnectionResult { success: true, error: None }
    }

    async fn stop_polling(&self) {
        let mut inner = self.inner.write().await;
        if let Some(cancel) = inner.poll_cancel.take() {
            let _ = cancel.send(true);
        }
        if let Some(handle) = inner.poll_task.take() {
            handle.abort();
        }
    }

    pub async fn disconnect(&self) {
        self.stop_polling().await;
        self.inner.write().await.is_connected = false;
        log::info!("Slack切断完了");
    }

    // --- Slack Web API ---

    async fn auth_test(&self, token: &str) -> Result<AuthTestResponse, String> {
        let client = http_client();
        let resp = client
            .post("https://slack.com/api/auth.test")
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("HTTP通信エラー: {}", e))?;

        resp.json::<AuthTestResponse>()
            .await
            .map_err(|e| format!("レスポンス解析エラー: {}", e))
    }

    pub async fn get_channel_list(&self) -> ChannelListResult {
        let inner = self.inner.read().await;
        let bot_token = inner.config.user_token.clone();
        drop(inner);

        if bot_token.is_empty() {
            return ChannelListResult {
                success: false,
                channels: None,
                error: Some("Slack にサインインしていません".to_string()),
            };
        }

        let client = http_client();
        let mut all_channels = Vec::new();
        let mut cursor = String::new();

        loop {
            let mut params = vec![
                ("types", "public_channel,private_channel"),
                ("exclude_archived", "true"),
                ("limit", "1000"),
            ];
            if !cursor.is_empty() {
                params.push(("cursor", &cursor));
            }

            let resp = match client
                .get("https://slack.com/api/conversations.list")
                .bearer_auth(&bot_token)
                .query(&params)
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    return ChannelListResult {
                        success: false,
                        channels: None,
                        error: Some(format!("チャンネル一覧取得エラー: {}", e)),
                    };
                }
            };

            let result: ConversationsListResponse = match resp.json().await {
                Ok(r) => r,
                Err(e) => {
                    return ChannelListResult {
                        success: false,
                        channels: None,
                        error: Some(format!("レスポンス解析エラー: {}", e)),
                    };
                }
            };

            if !result.ok {
                return ChannelListResult {
                    success: false,
                    channels: None,
                    error: Some(format!("APIエラー: {}", result.error.unwrap_or_default())),
                };
            }

            for ch in result.channels {
                all_channels.push(SlackChannel {
                    id: ch.id,
                    name: ch.name,
                    is_private: Some(ch.is_private),
                    is_member: Some(ch.is_member),
                });
            }

            match result.response_metadata {
                Some(meta) if !meta.next_cursor.is_empty() => {
                    cursor = meta.next_cursor;
                }
                _ => break,
            }
        }

        log::info!("チャンネル一覧取得完了: {}チャンネル", all_channels.len());
        ChannelListResult {
            success: true,
            channels: Some(all_channels),
            error: None,
        }
    }

    pub async fn get_channel_info(&self, channel_id: &str) -> SlackChannel {
        let inner = self.inner.read().await;
        let bot_token = inner.config.user_token.clone();
        drop(inner);

        if bot_token.is_empty() {
            return SlackChannel {
                id: channel_id.to_string(),
                name: "unknown".to_string(),
                is_private: None,
                is_member: None,
            };
        }

        let client = http_client();
        let resp = client
            .get("https://slack.com/api/conversations.info")
            .bearer_auth(&bot_token)
            .query(&[("channel", channel_id)])
            .send()
            .await;

        match resp {
            Ok(r) => {
                if let Ok(result) = r.json::<ConversationsInfoResponse>().await {
                    if let Some(ch) = result.channel {
                        return SlackChannel {
                            id: ch.id,
                            name: ch.name,
                            is_private: Some(ch.is_private),
                            is_member: Some(ch.is_member),
                        };
                    }
                }
            }
            Err(e) => {
                log::error!("チャンネル情報取得エラー: {}", e);
            }
        }

        SlackChannel {
            id: channel_id.to_string(),
            name: "unknown".to_string(),
            is_private: None,
            is_member: None,
        }
    }

    pub async fn add_watch_channel(&self, channel_id: &str, storage: &crate::storage::StorageState) -> ChannelActionResult {
        log::info!("add_watch_channel 開始: {}", channel_id);
        {
            let inner = self.inner.read().await;
            log::info!("現在の監視チャンネル: {:?}", inner.watched_channels);
            if inner.watched_channels.contains(channel_id) {
                log::warn!("チャンネルは既に監視されています: {}", channel_id);
                return ChannelActionResult {
                    success: false,
                    error: Some("指定されたチャンネルは既に監視されています".to_string()),
                    message: None,
                };
            }
        }

        log::info!("チャンネル情報を取得中: {}", channel_id);
        let channel_info = self.get_channel_info(channel_id).await;
        log::info!("チャンネル情報: name={}, is_member={:?}", channel_info.name, channel_info.is_member);
        if channel_info.is_member == Some(false) {
            log::warn!("ボットがチャンネルに参加していません: {}", channel_info.name);
            return ChannelActionResult {
                success: false,
                error: Some(format!("チャンネル「{}」にボットが参加していません", channel_info.name)),
                message: None,
            };
        }

        {
            let mut inner = self.inner.write().await;
            inner.watched_channels.insert(channel_id.to_string());
            inner.config.channels = inner.watched_channels.iter().cloned().collect();
            inner.config.watched_channel_data.insert(channel_id.to_string(), channel_info.clone());
            inner.refresh_current_channel_name();
        }

        log::info!("チャンネル監視追加完了: {}", channel_id);

        // 設定を自動保存
        self.save_channel_settings(storage).await;

        ChannelActionResult {
            success: true,
            error: None,
            message: Some(format!("#{} を監視対象に追加しました", channel_info.name)),
        }
    }

    pub async fn remove_watch_channel(&self, channel_id: &str, storage: &crate::storage::StorageState) -> ChannelActionResult {
        log::info!("チャンネル監視削除リクエスト: {}", channel_id);
        let mut inner = self.inner.write().await;
        log::info!("現在の監視チャンネル: {:?}", inner.watched_channels);
        if !inner.watched_channels.remove(channel_id) {
            log::warn!("チャンネルが見つかりません: {}", channel_id);
            return ChannelActionResult {
                success: false,
                error: Some("指定されたチャンネルは監視されていません".to_string()),
                message: None,
            };
        }
        inner.config.channels = inner.watched_channels.iter().cloned().collect();
        inner.config.watched_channel_data.remove(channel_id);
        inner.refresh_current_channel_name();
        drop(inner);

        self.save_channel_settings(storage).await;

        log::info!("チャンネル監視削除完了: {}", channel_id);
        ChannelActionResult {
            success: true,
            error: None,
            message: Some("監視を解除しました".to_string()),
        }
    }

    /// 監視チャンネルを丸ごと差し替える（設定 JSON の読み込み用）。
    /// 名前が分かっているものは残し、新顔は ID を仮の名前にして入れる。
    /// 名前は `fill_channel_names` がトークンのあるときに埋める
    pub async fn set_watch_channels(&self, channel_ids: &[String], storage: &crate::storage::StorageState) {
        {
            let mut inner = self.inner.write().await;
            let ids: Vec<String> = channel_ids
                .iter()
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty())
                .collect();
            let keep: std::collections::HashSet<String> = ids.iter().cloned().collect();
            inner.watched_channels = keep.clone();
            inner.config.channels = ids.clone();
            inner.config.watched_channel_data.retain(|id, _| keep.contains(id));
            for id in &ids {
                inner.config.watched_channel_data.entry(id.clone()).or_insert_with(|| SlackChannel {
                    id: id.clone(),
                    name: id.clone(),
                    is_private: None,
                    is_member: None,
                });
            }
            inner.refresh_current_channel_name();
        }
        self.save_channel_settings(storage).await;
    }

    /// 名前が無い、または ID のまま（設定 JSON から入れただけ）のチャンネルを Slack に聞いて埋める。
    /// トークンが無ければ何もしない
    pub async fn fill_channel_names(&self, storage: &crate::storage::StorageState) {
        let pending: Vec<String> = {
            let inner = self.inner.read().await;
            if !inner.config.has_user_token() {
                return;
            }
            inner
                .config
                .channels
                .iter()
                .filter(|id| {
                    inner
                        .config
                        .watched_channel_data
                        .get(*id)
                        .map_or(true, |c| c.name == c.id)
                })
                .cloned()
                .collect()
        };
        if pending.is_empty() {
            return;
        }
        let mut changed = false;
        for id in pending {
            let info = self.get_channel_info(&id).await;
            if info.name == "unknown" || info.name.is_empty() {
                log::warn!("チャンネル名を取得できませんでした: {}", id);
                continue;
            }
            let mut inner = self.inner.write().await;
            inner.config.watched_channel_data.insert(id.clone(), info.clone());
            inner.refresh_current_channel_name();
            changed = true;
        }
        if changed {
            self.save_channel_settings(storage).await;
        }
    }

    pub async fn get_watched_channels(&self) -> WatchedChannelsResult {
        let inner = self.inner.read().await;
        WatchedChannelsResult {
            ids: inner.watched_channels.iter().cloned().collect(),
            data: inner.config.watched_channel_data.clone(),
        }
    }

    async fn save_channel_settings(&self, storage: &crate::storage::StorageState) {
        let inner = self.inner.read().await;
        let config = inner.config.clone();
        drop(inner);

        if let Err(e) = storage.save_config(&config) {
            log::error!("チャンネル設定保存失敗: {}", e);
        }
    }

    // --- ユーザー管理 ---

    pub async fn fetch_all_users(&self) -> Result<(usize, serde_json::Value), String> {
        let inner = self.inner.read().await;
        let bot_token = inner.config.user_token.clone();
        drop(inner);

        if bot_token.is_empty() {
            return Err("Slack にサインインしていません".to_string());
        }

        let client = http_client();
        let mut user_cache: HashMap<String, CachedUser> = HashMap::new();
        let mut cursor = String::new();

        // users.list は大きなワークスペースだと1回で返り切らないのでカーソルで回す
        loop {
            let mut params = vec![("limit", "200")];
            if !cursor.is_empty() {
                params.push(("cursor", &cursor));
            }
            let resp = client
                .get("https://slack.com/api/users.list")
                .bearer_auth(&bot_token)
                .query(&params)
                .send()
                .await
                .map_err(|e| format!("ユーザー一覧取得エラー: {}", e))?;

            let result: UsersListResponse = resp
                .json()
                .await
                .map_err(|e| format!("レスポンス解析エラー: {}", e))?;

            if !result.ok {
                return Err(format!("APIエラー: {}", result.error.unwrap_or_default()));
            }

            for member in &result.members {
                if let Some(id) = member.get("id").and_then(|v| v.as_str()) {
                    if member.get("profile").is_some() {
                        user_cache.insert(id.to_string(), CachedUser::from_json(member));
                    }
                }
            }

            match result.response_metadata {
                Some(meta) if !meta.next_cursor.is_empty() => cursor = meta.next_cursor,
                _ => break,
            }
        }

        let count = user_cache.len();
        let users_json = serde_json::to_value(&user_cache)
            .map_err(|e| format!("JSON変換エラー: {}", e))?;

        // キャッシュに保存
        self.inner.write().await.user_cache = user_cache;

        log::info!("ユーザー情報を一括取得: {}件", count);
        Ok((count, users_json))
    }

    pub async fn get_users_count(&self) -> usize {
        self.inner.read().await.user_cache.len()
    }

    // --- 絵文字管理 ---

    pub async fn get_custom_emojis(&self) -> EmojiListResult {
        let inner = self.inner.read().await;
        let bot_token = inner.config.user_token.clone();
        drop(inner);

        if bot_token.is_empty() {
            return EmojiListResult {
                success: false,
                emojis: None,
                error: Some("Slack にサインインしていません".to_string()),
            };
        }

        let client = http_client();
        let resp = match client
            .get("https://slack.com/api/emoji.list")
            .bearer_auth(&bot_token)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                return EmojiListResult {
                    success: false,
                    emojis: None,
                    error: Some(format!("絵文字取得エラー: {}", e)),
                };
            }
        };

        let result: EmojiListResponse = match resp.json().await {
            Ok(r) => r,
            Err(e) => {
                return EmojiListResult {
                    success: false,
                    emojis: None,
                    error: Some(format!("レスポンス解析エラー: {}", e)),
                };
            }
        };

        if !result.ok {
            return EmojiListResult {
                success: false,
                emojis: None,
                error: Some(format!("APIエラー: {}", result.error.unwrap_or_default())),
            };
        }

        // 別名（`alias:tada` 形式）を解決する。別名の先がカスタム絵文字ならその URL に、
        // 標準絵文字なら `alias:名前` のまま残してフロントエンド側で Unicode に引く
        let mut emojis = Vec::new();
        let mut emoji_cache = HashMap::new();
        for (name, url) in &result.emoji {
            let resolved = Self::resolve_emoji_alias(&result.emoji, url);
            if resolved.starts_with("http") || resolved.starts_with("alias:") {
                emojis.push(CustomEmoji {
                    name: name.clone(),
                    url: resolved.clone(),
                });
                emoji_cache.insert(name.clone(), resolved);
            }
        }

        // キャッシュに保存
        self.inner.write().await.custom_emoji_cache = emoji_cache;

        log::info!("カスタム絵文字取得完了: {}個", emojis.len());
        EmojiListResult {
            success: true,
            emojis: Some(emojis),
            error: None,
        }
    }

    /// `alias:xxx` を最大数回たどる。カスタム絵文字に着地すれば URL、
    /// 標準絵文字なら `alias:最終名` を返す
    fn resolve_emoji_alias(all: &HashMap<String, String>, value: &str) -> String {
        let mut current = value.to_string();
        for _ in 0..5 {
            match current.strip_prefix("alias:") {
                Some(target) => match all.get(target) {
                    Some(next) if next != &current => current = next.clone(),
                    _ => return format!("alias:{}", target),
                },
                None => return current,
            }
        }
        current
    }

    pub async fn get_emoji_url(&self, name: &str) -> Option<String> {
        self.inner.read().await.custom_emoji_cache.get(name).cloned()
    }

    pub async fn get_cache_status(&self) -> CacheStatus {
        let inner = self.inner.read().await;
        CacheStatus {
            users: inner.user_cache.len(),
            emojis: inner.custom_emoji_cache.len(),
        }
    }

    // --- ローカルデータ管理 ---

    pub async fn set_local_users_data(&self, data: serde_json::Value) {
        if let Some(obj) = data.as_object() {
            let mut inner = self.inner.write().await;
            inner.user_cache.clear();
            for (k, v) in obj {
                inner.user_cache.insert(k.clone(), CachedUser::from_json(v));
            }
            log::info!("ローカルユーザーデータを設定: {}件", inner.user_cache.len());
        }
    }

    pub async fn set_local_emojis_data(&self, data: serde_json::Value) {
        if let Some(obj) = data.as_object() {
            let mut inner = self.inner.write().await;
            inner.custom_emoji_cache.clear();
            for (k, v) in obj {
                if let Some(url) = v.as_str() {
                    inner.custom_emoji_cache.insert(k.clone(), url.to_string());
                }
            }
            log::info!("ローカルカスタム絵文字データを設定: {}個", inner.custom_emoji_cache.len());
        }
    }

    /// Slack画像をダウンロードしてdata URLに変換
    /// Slackのファイル URLは302リダイレクトでCDNに転送される。
    /// リダイレクト時にAuthorizationヘッダーが別ホストに転送されないため、
    /// リダイレクトを無効化し、Locationヘッダーを取得して直接フェッチする。
    async fn fetch_image_as_data_url(bot_token: &str, url: &str, mimetype: &str) -> Option<String> {
        let client = image_http_client();

        // Step 1: Bearer認証付きでリクエスト → リダイレクトURLを取得
        let resp = client
            .get(url)
            .header("Authorization", format!("Bearer {}", bot_token))
            .send()
            .await
            .ok()?;

        let status = resp.status();

        if status.is_redirection() {
            // Step 2: リダイレクト先URL（CDN、認証トークン埋め込み済み）を取得してフェッチ
            let redirect_url = resp.headers().get("location")
                .and_then(|v| v.to_str().ok())?;
            log::debug!("画像リダイレクト先: {}", &redirect_url[..redirect_url.len().min(80)]);

            let img_resp = http_client().get(redirect_url).send().await.ok()?;
            if !img_resp.status().is_success() {
                log::warn!("画像リダイレクト先ダウンロード失敗: status={}", img_resp.status());
                return None;
            }
            let content_type = img_resp.headers().get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            if content_type.contains("text/html") {
                log::warn!("画像リダイレクト先がHTMLを返却: url={}", redirect_url);
                return None;
            }
            let actual_mime = if content_type.starts_with("image/") {
                content_type.split(';').next().unwrap_or(mimetype).to_string()
            } else {
                mimetype.to_string()
            };
            let bytes = img_resp.bytes().await.ok()?;
            let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
            Some(format!("data:{};base64,{}", actual_mime, encoded))
        } else if status.is_success() {
            // リダイレクトなしで直接取得できた場合
            let content_type = resp.headers().get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            if content_type.contains("text/html") {
                log::warn!("画像URLがHTMLを返却: url={}", url);
                return None;
            }
            let actual_mime = if content_type.starts_with("image/") {
                content_type.split(';').next().unwrap_or(mimetype).to_string()
            } else {
                mimetype.to_string()
            };
            let bytes = resp.bytes().await.ok()?;
            let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
            Some(format!("data:{};base64,{}", actual_mime, encoded))
        } else {
            log::warn!("画像ダウンロード失敗: status={}", status);
            None
        }
    }

    /// メッセージ / リアクション 1 件を処理して表示側へ流す。
    /// history から来たものも Events API と同じ形（`SlackEvent`）でここに入る。
    async fn process_event(
        event: &SlackEvent,
        bot_token: &str,
        inner: &Arc<RwLock<SlackClientInner>>,
        app_handle: &tauri::AppHandle,
    ) {
        let event_type_str = event.event_type.as_deref().unwrap_or("unknown");
        let subtype_str = event.subtype.as_deref().unwrap_or("");
        let channel_str = event.channel.as_deref().unwrap_or("(none)");
        let (watched, watched_ids_str) = if let Some(ch) = &event.channel {
            let r = inner.read().await;
            let is_w = r.watched_channels.contains(ch);
            let ids: Vec<String> = r.watched_channels.iter().cloned().collect();
            (is_w, ids.join(", "))
        } else { (false, String::new()) };
        let subtype_label = if subtype_str.is_empty() {
            String::new()
        } else {
            format!(" subtype={}", subtype_str)
        };
        log::info!("events_api: type={}{} ch={} watched={}", event_type_str, subtype_label, channel_str, watched);
        if !watched && !watched_ids_str.is_empty() {
            crate::app_log::emit_slack_debug(&app_handle, format!(
                "events_api: type={}{} ch={} watched=false (監視中: [{}])",
                event_type_str, subtype_label, channel_str, watched_ids_str
            ));
        } else {
            crate::app_log::emit_slack_debug(&app_handle, format!(
                "events_api: type={}{} ch={} watched={}",
                event_type_str, subtype_label, channel_str, watched
            ));
        }
        if event.event_type.as_deref() == Some("reaction_added") || event.event_type.as_deref() == Some("reaction_removed") {
            if let Some(item) = &event.item {
                if let Some(item_channel) = &item.channel {
                    let is_watched = {
                        inner.read().await.watched_channels.contains(item_channel)
                    };

                    if is_watched {
                        let action = if event.event_type.as_deref() == Some("reaction_added") {
                            "added"
                        } else {
                            "removed"
                        };
                        let reaction_name = event.reaction.clone().unwrap_or_default();
                        let user_id = event.user.clone().unwrap_or_default();
                        let user_info = Self::fetch_user_info_static(bot_token, &user_id, inner).await;
                        let user_name = user_info.label().to_string();
                        let message_ts = item.ts.clone().unwrap_or_default();

                        let reaction_event = SlackReactionEvent {
                            action: action.to_string(),
                            reaction: reaction_name.clone(),
                            user: user_name,
                            channel: item_channel.clone(),
                            message_ts,
                        };

                        if let Err(e) = app_handle.emit("slack-reaction", &reaction_event) {
                            log::error!("リアクションイベント送信エラー: {}", e);
                        } else {
                            let now = std::time::SystemTime::now();
                            inner.write().await.last_event_at = Some(now);
                            let secs = now.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
                            let _ = app_handle.emit("slack-last-event", secs);
                        }
                    }
                }
            }
        } else if event.event_type.as_deref() == Some("message") {
            // subtype 付きは基本スキップ（bot_message, message_changed, message_deleted 等）。
            // ただし画像付き投稿には必ず file_share が付き、スレッドの「チャンネルにも投稿」
            // には thread_broadcast が付く。どちらも人の通常投稿なので通す。
            let passthrough_subtype = matches!(
                event.subtype.as_deref(),
                None | Some("file_share") | Some("thread_broadcast")
            );
            if !passthrough_subtype {
                let st = event.subtype.as_deref().unwrap_or("");
                crate::app_log::emit_slack_debug(&app_handle, format!(
                    "message スキップ: subtype={} ch={}", st, channel_str
                ));
            } else if let Some(channel) = &event.channel {
                let is_watched = {
                    inner.read().await.watched_channels.contains(channel)
                };

                if is_watched {
                    let user_id = event.user.clone().unwrap_or_default();
                    let text = event.text.clone().unwrap_or_default();
                    let text = Self::resolve_mentions(&text, bot_token, inner).await;
                    let ts = event.ts.clone();

                    // ユーザー情報を取得
                    let user_info = Self::fetch_user_info_static(bot_token, &user_id, inner).await;
                    let user_name = user_info.label().to_string();
                    let user_icon = user_info.image.clone();

                    // スレッド返信の親メッセージ情報を取得
                    let thread_ts = event.thread_ts.clone();
                    let (reply_to_user, reply_to_text) = if let Some(ref tts) = thread_ts {
                        // thread_ts と ts が同じ場合はスレッドの親メッセージ自体なのでスキップ
                        if Some(tts.as_str()) != event.ts.as_deref() {
                            if let Some((parent_user_id, parent_text)) = Self::fetch_parent_message_static(bot_token, channel, tts).await {
                                // 親メッセージのユーザー名を解決
                                let parent_user_info = Self::fetch_user_info_static(bot_token, &parent_user_id, inner).await;
                                let parent_user_name = parent_user_info.label().to_string();
                                let parent_text = Self::resolve_mentions(&parent_text, bot_token, inner).await;
                                (Some(parent_user_name), Some(parent_text))
                            } else {
                                (None, None)
                            }
                        } else {
                            (None, None)
                        }
                    } else {
                        (None, None)
                    };

                    // 画像URLを収集（取得はバックグラウンドで非同期）
                    // 各ファイルについて候補URLを順に持つ。サムネイルは Slack 側で非同期に
                    // 生成されるためイベント到着時点ではまだ無いことがあり、先頭に置くと
                    // 取れない。原寸を先に、失敗したら順に次の候補を試す。
                    let mut image_jobs: Vec<(Vec<String>, String, Option<String>)> = Vec::new();
                    if let Some(files) = &event.files {
                        for file in files {
                            let mime = file.mimetype.as_deref().unwrap_or("");
                            if !mime.starts_with("image/") {
                                continue;
                            }
                            let candidates: Vec<String> = [
                                file.url_private_download.as_deref(),
                                file.url_private.as_deref(),
                                file.thumb_480.as_deref(),
                                file.thumb_360.as_deref(),
                            ]
                            .into_iter()
                            .flatten()
                            .map(str::to_string)
                            .collect();
                            if !candidates.is_empty() {
                                image_jobs.push((candidates, mime.to_string(), file.name.clone()));
                            }
                        }
                    }

                    let has_text = !text.is_empty();
                    let has_pending_images = !image_jobs.is_empty();

                    if has_text || has_pending_images {
                        let message = SlackMessage {
                            text,
                            user: user_name,
                            user_icon,
                            channel: Some(channel.clone()),
                            timestamp: ts.clone(),
                            queue_action: Some("addToQueue".to_string()),
                            thread_ts,
                            reply_to_user,
                            reply_to_text,
                            images: None,
                            has_pending_images,
                        };

                        if let Err(e) = app_handle.emit("add-to-text-queue", &message) {
                            log::error!("メッセージ送信エラー: {}", e);
                        } else {
                            log::info!("メッセージをフロントエンドに送信: {}", message.text.chars().take(50).collect::<String>());
                            let now = std::time::SystemTime::now();
                            inner.write().await.last_event_at = Some(now);
                            let secs = now.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
                            let _ = app_handle.emit("slack-last-event", secs);
                        }

                        if has_pending_images {
                            let channel_id = channel.clone();
                            let message_ts = ts.clone().unwrap_or_default();
                            let bot_token_spawn = bot_token.to_string();
                            let app_handle_spawn = app_handle.clone();
                            tokio::spawn(async move {
                                let fetch_result = tokio::time::timeout(
                                    IMAGE_FETCH_TIMEOUT,
                                    async {
                                        let mut image_list = Vec::new();
                                        for (candidates, mime, name) in image_jobs {
                                            for url in &candidates {
                                                if let Some(data_url) =
                                                    SlackClientState::fetch_image_as_data_url(
                                                        &bot_token_spawn,
                                                        url,
                                                        &mime,
                                                    )
                                                    .await
                                                {
                                                    image_list.push(ImageData { data_url, name });
                                                    break;
                                                }
                                                log::warn!("画像取得に失敗、次の候補を試す: {}", &url[..url.len().min(80)]);
                                            }
                                        }
                                        image_list
                                    },
                                )
                                .await;

                                if let Ok(images) = fetch_result {
                                    if !images.is_empty() {
                                        let payload = MessageImagesReady {
                                            channel: channel_id,
                                            timestamp: message_ts,
                                            images,
                                        };
                                        let _ = app_handle_spawn
                                            .emit("message-images-ready", &payload);
                                    }
                                }
                            });
                        }
                    } else {
                        crate::app_log::emit_slack_debug(&app_handle, format!(
                            "message スキップ: テキスト・画像なし ch={} user={}",
                            channel, user_id
                        ));
                    }
                }
            }
        }
    }

    /// ユーザー情報を取得（キャッシュ優先）
    async fn fetch_user_info_static(
        bot_token: &str,
        user_id: &str,
        inner: &Arc<RwLock<SlackClientInner>>,
    ) -> CachedUser {
        // キャッシュから取得
        {
            let read = inner.read().await;
            if let Some(user) = read.user_cache.get(user_id) {
                return user.clone();
            }
        }

        if bot_token.is_empty() || user_id.is_empty() {
            return CachedUser::unknown();
        }

        let resp = http_client()
            .get("https://slack.com/api/users.info")
            .bearer_auth(bot_token)
            .query(&[("user", user_id)])
            .send()
            .await;

        match resp {
            Ok(r) => {
                if let Ok(result) = r.json::<UsersInfoResponse>().await {
                    if let Some(user) = result.user {
                        let cached = CachedUser::from_json(&user);
                        inner.write().await.user_cache.insert(user_id.to_string(), cached.clone());
                        return cached;
                    }
                }
            }
            Err(e) => {
                log::error!("ユーザー情報取得エラー: {}", e);
            }
        }

        CachedUser::unknown()
    }

    /// スレッドの親メッセージを取得（ポーリングタスク内で使用）
    async fn fetch_parent_message_static(
        bot_token: &str,
        channel: &str,
        thread_ts: &str,
    ) -> Option<(String, String)> {
        if bot_token.is_empty() {
            return None;
        }

        let resp = http_client()
            .get("https://slack.com/api/conversations.replies")
            .bearer_auth(bot_token)
            .query(&[
                ("channel", channel),
                ("ts", thread_ts),
                ("limit", "1"),
                ("inclusive", "true"),
            ])
            .send()
            .await;

        match resp {
            Ok(r) => {
                if let Ok(result) = r.json::<ConversationsRepliesResponse>().await {
                    if result.ok {
                        if let Some(parent) = result.messages.first() {
                            let text = parent.text.clone().unwrap_or_default();
                            let truncated: String = text.chars().take(50).collect();
                            let user_id = parent.user.clone().unwrap_or_default();
                            return Some((user_id, truncated));
                        }
                    } else {
                        log::warn!("conversations.replies APIエラー: {:?}", result.error);
                    }
                }
            }
            Err(e) => {
                log::error!("親メッセージ取得エラー: {}", e);
            }
        }

        None
    }

    /// テキスト中の <@UXXXXX> メンションをユーザー名に置換する
    async fn resolve_mentions(
        text: &str,
        bot_token: &str,
        inner: &Arc<RwLock<SlackClientInner>>,
    ) -> String {
        let re = mention_regex();
        if !re.is_match(text) {
            return text.to_string();
        }

        // マッチするユーザーIDを収集（重複排除、出現順）
        let mut user_ids: Vec<String> = Vec::new();
        for cap in re.captures_iter(text) {
            if let Some(m) = cap.get(1) {
                let id = m.as_str();
                if !user_ids.iter().any(|x| x == id) {
                    user_ids.push(id.to_string());
                }
            }
        }

        let mut names: HashMap<String, String> = HashMap::new();
        for user_id in user_ids {
            let user_info = Self::fetch_user_info_static(bot_token, &user_id, inner).await;
            let escaped = user_info
                .mention_label()
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;");
            names.insert(user_id, escaped);
        }

        // 1回の走査で <@UXXXXX> と <@UXXXXX|name> をまとめて置換する
        re.replace_all(text, |cap: &regex::Captures| {
            let id = &cap[1];
            match names.get(id) {
                Some(name) => format!(r#"<span class="slack-mention">@{}</span>"#, name),
                None => cap[0].to_string(),
            }
        })
        .into_owned()
    }
}

/// メンション検出用の正規表現。毎メッセージでコンパイルし直さないよう1回だけ作る。
fn mention_regex() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"<@(U[A-Z0-9]+)(?:\|[^>]*)?>").unwrap())
}

#[cfg(test)]
mod tests {
    use super::CachedUser;

    #[test]
    fn cached_user_reads_slack_user_object() {
        let v = serde_json::json!({
            "id": "U1", "name": "taro", "real_name": "Taro Yamada",
            "profile": { "display_name": "たろう", "image_72": "https://x/72.png", "image_48": "https://x/48.png" }
        });
        let u = CachedUser::from_json(&v);
        assert_eq!(u.label(), "Taro Yamada");
        assert_eq!(u.mention_label(), "たろう");
        assert_eq!(u.image, "https://x/72.png");
    }

    #[test]
    fn cached_user_reads_slim_users_json() {
        // 新形式の users.json（絞った4フィールド）もそのまま読める
        let v = serde_json::json!({
            "name": "taro", "real_name": "", "display_name": "", "image": "https://x/72.png"
        });
        let u = CachedUser::from_json(&v);
        assert_eq!(u.label(), "taro");
        assert_eq!(u.mention_label(), "taro");
        assert_eq!(u.image, "https://x/72.png");
    }

    #[test]
    fn cached_user_falls_back_to_image_48() {
        let v = serde_json::json!({ "name": "x", "profile": { "image_48": "https://x/48.png" } });
        assert_eq!(CachedUser::from_json(&v).image, "https://x/48.png");
    }

    #[tokio::test]
    async fn abort_terminates_spawned_task() {
        let handle = tokio::spawn(async {
            tokio::time::sleep(tokio::time::Duration::from_secs(60)).await;
        });
        assert!(!handle.is_finished());
        handle.abort();
        let result = handle.await;
        assert!(result.is_err());
        assert!(result.unwrap_err().is_cancelled());
    }

    #[tokio::test]
    async fn abort_on_already_finished_task_is_safe() {
        let handle = tokio::spawn(async {});
        // yield して spawned タスクが完了するのを待つ
        tokio::task::yield_now().await;
        assert!(handle.is_finished());
        // 完了済みのタスクに abort() しても安全（no-op）
        handle.abort();
    }
}
