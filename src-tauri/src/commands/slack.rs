use crate::slack_client::{
    CacheStatus, ChannelActionResult, ChannelListResult, EmojiListResult,
    SlackChannel, SlackClientState, SlackConfig, SlackConnectionResult,
    WatchedChannelsResult,
};
use crate::storage::StorageState;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

// --- 接続管理 ---

/// 表示パネルや設定画面が「今どういう状態か」を知るための一括問い合わせ。
/// 変化したときは `session-changed` が飛ぶので、それを合図に取り直す
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatus {
    /// ユーザートークンを持っているか
    pub signed_in: bool,
    /// ポーリングが動いていて Slack と話せているか
    pub connected: bool,
    pub client_id_configured: bool,
    pub channel_count: usize,
    pub team_name: String,
    /// 切れた理由（トークン失効など）。繋がっているか未サインインなら None
    pub last_error: Option<String>,
}

#[tauri::command]
pub async fn get_session_status(slack: State<'_, SlackClientState>) -> Result<SessionStatus, String> {
    let config = slack.current_config().await;
    let client_id_configured = !crate::oauth::resolve_client_id(&config.client_id).is_empty();
    Ok(SessionStatus {
        signed_in: config.has_user_token(),
        connected: slack.is_connected().await,
        client_id_configured,
        channel_count: config.channels.len(),
        team_name: config.team_name.clone(),
        last_error: slack.last_error().await,
    })
}

#[tauri::command]
pub async fn slack_connect(
    config: SlackConfig,
    slack: State<'_, SlackClientState>,
    storage: State<'_, StorageState>,
    app_handle: AppHandle,
) -> Result<SlackConnectionResult, String> {
    slack.update_config(config).await;
    // 起動時の自動接続はここを通る。名前がまだ無いチャンネルを埋めて、
    // 先に開いている Display の見出しへ知らせる
    // 期限切れならここでリフレッシュする。ポーリングの中で失敗すると非同期の切断になって
    // 「再接続」ボタンの結果として返せないので、先に同期で済ませる
    if slack.current_config().await.has_user_token() {
        if let Err(e) = slack.refresh_token_if_needed(&app_handle).await {
            slack.set_last_error(e.clone()).await;
            let _ = app_handle.emit("session-changed", ());
            return Ok(SlackConnectionResult { success: false, error: Some(e) });
        }
    }
    slack.fill_channel_names(&storage).await;
    let _ = app_handle.emit("channel-updated", &slack.get_current_channel_name().await);
    let result = slack.connect(app_handle.clone()).await;
    let _ = app_handle.emit("session-changed", ());
    Ok(result)
}

#[tauri::command]
pub async fn slack_disconnect(
    slack: State<'_, SlackClientState>,
) -> Result<SlackConnectionResult, String> {
    slack.disconnect().await;
    Ok(SlackConnectionResult {
        success: true,
        error: None,
    })
}

/// 「Slack でサインイン」。ブラウザで許可されるまで待ち、取れたトークンを保存して
/// そのままポーリング接続を始める
#[tauri::command]
pub async fn slack_oauth_sign_in(
    slack: State<'_, SlackClientState>,
    storage: State<'_, StorageState>,
    app_handle: AppHandle,
) -> Result<SlackConnectionResult, String> {
    use tauri_plugin_opener::OpenerExt;
    let opener_handle = app_handle.clone();
    let client_id = crate::oauth::resolve_client_id(&slack.current_config().await.client_id);
    let tokens = match crate::oauth::sign_in(&client_id, move |url| {
        opener_handle
            .opener()
            .open_url(url, None::<&str>)
            .map_err(|e| format!("ブラウザを開けませんでした: {}", e))
    })
    .await
    {
        Ok(t) => t,
        Err(e) => {
            return Ok(SlackConnectionResult { success: false, error: Some(e) });
        }
    };

    let mut config = slack.current_config().await;
    config.user_token = tokens.access_token;
    config.refresh_token = tokens.refresh_token;
    config.token_expires_at = tokens.expires_at;
    config.authed_user_id = tokens.user_id;
    config.team_name = tokens.team_name;
    slack.update_config(config.clone()).await;
    if let Err(e) = storage.save_config(&config) {
        return Ok(SlackConnectionResult { success: false, error: Some(format!("トークン保存エラー: {}", e)) });
    }
    let _ = app_handle.emit("oauth-signed-in", &config.team_name);
    // 設定 JSON から ID だけ入れたチャンネルは名前が無いので、サインインできた今埋める
    slack.fill_channel_names(&storage).await;
    let _ = app_handle.emit("channel-updated", &slack.get_current_channel_name().await);
    crate::app_log::info(&app_handle, "接続", format!("サインイン成功: {}", config.team_name));
    let result = slack.connect(app_handle.clone()).await;
    let _ = app_handle.emit("session-changed", ());
    if result.success {
        // 以前はフロントが接続後に叩いていた。ユーザー名解決に要るので続けて取る
        let app = app_handle.clone();
        tauri::async_runtime::spawn(async move {
            crate::startup::refresh_users(&app).await;
            crate::startup::refresh_emojis_if_stale(&app).await;
        });
    }
    Ok(result)
}

/// サインアウト。ポーリングを止めてユーザートークン一式を消す
#[tauri::command]
pub async fn slack_sign_out(
    slack: State<'_, SlackClientState>,
    storage: State<'_, StorageState>,
    app_handle: AppHandle,
) -> Result<SlackConnectionResult, String> {
    slack.disconnect().await;
    let config = slack.clear_user_token().await;
    let result = match storage.save_config(&config) {
        Ok(()) => SlackConnectionResult { success: true, error: None },
        Err(e) => SlackConnectionResult { success: false, error: Some(e) },
    };
    crate::app_log::info(&app_handle, "接続", "Slack からサインアウト");
    let _ = app_handle.emit("slack-disconnected", ());
    let _ = app_handle.emit("session-changed", ());
    Ok(result)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthInfo {
    pub client_id_configured: bool,
    /// Client ID の出どころ。"config"（設定 JSON）/ "build"（ビルド埋め込み）/ "none"
    pub client_id_source: String,
    pub redirect_urls: Vec<String>,
    pub user_scopes: String,
}

/// 設定画面に出す OAuth の情報（Slack アプリ側に登録する値の案内用）
#[tauri::command]
pub async fn get_oauth_info(slack: State<'_, SlackClientState>) -> Result<OAuthInfo, String> {
    let configured = slack.current_config().await.client_id;
    let source = if !configured.trim().is_empty() {
        "config"
    } else if !crate::oauth::built_in_client_id().is_empty() {
        "build"
    } else {
        "none"
    };
    Ok(OAuthInfo {
        client_id_configured: source != "none",
        client_id_source: source.to_string(),
        redirect_urls: crate::oauth::REDIRECT_PORTS
            .iter()
            .map(|p| format!("http://localhost:{}/oauth/callback", p))
            .collect(),
        user_scopes: crate::oauth::USER_SCOPES.to_string(),
    })
}

#[tauri::command]
pub async fn slack_test_connection(
    config: SlackConfig,
    slack: State<'_, SlackClientState>,
) -> Result<SlackConnectionResult, String> {
    slack.update_config(config).await;
    Ok(slack.test_connection().await)
}

// --- チャンネル管理 ---

#[tauri::command]
pub async fn slack_get_channels(
    slack: State<'_, SlackClientState>,
) -> Result<ChannelListResult, String> {
    Ok(slack.get_channel_list().await)
}

#[tauri::command]
pub async fn slack_add_channel(
    channel_id: String,
    slack: State<'_, SlackClientState>,
    storage: State<'_, StorageState>,
    app_handle: AppHandle,
) -> Result<ChannelActionResult, String> {
    log::info!("slack_add_channel コマンド呼び出し: {}", channel_id);
    let result = slack.add_watch_channel(&channel_id, &storage).await;
    log::info!("slack_add_channel 結果: {:?}", result);

    // 表示ウィンドウにチャンネル更新を通知
    if result.success {
        let channel_name = slack.get_current_channel_name().await;
        let _ = app_handle.emit("channel-updated", &channel_name);
        let _ = app_handle.emit("session-changed", ());
        crate::app_log::info(&app_handle, "チャンネル", format!("監視チャンネルを追加: {}", channel_id));
    }

    Ok(result)
}

#[tauri::command]
pub async fn slack_remove_channel(
    channel_id: String,
    slack: State<'_, SlackClientState>,
    storage: State<'_, StorageState>,
    app_handle: AppHandle,
) -> Result<ChannelActionResult, String> {
    log::info!("slack_remove_channel コマンド呼び出し: {}", channel_id);
    let result = slack.remove_watch_channel(&channel_id, &storage).await;
    log::info!("slack_remove_channel 結果: {:?}", result);

    if result.success {
        let channel_name = slack.get_current_channel_name().await;
        let _ = app_handle.emit("channel-updated", &channel_name);
        let _ = app_handle.emit("session-changed", ());
        crate::app_log::info(&app_handle, "チャンネル", format!("監視チャンネルを外した: {}", channel_id));
    }

    Ok(result)
}

#[tauri::command]
pub async fn slack_get_channel_info(
    channel_id: String,
    slack: State<'_, SlackClientState>,
) -> Result<SlackChannel, String> {
    Ok(slack.get_channel_info(&channel_id).await)
}

#[tauri::command]
pub async fn slack_get_watched_channels(
    slack: State<'_, SlackClientState>,
) -> Result<WatchedChannelsResult, String> {
    Ok(slack.get_watched_channels().await)
}

#[tauri::command]
pub async fn get_current_channel_name(
    slack: State<'_, SlackClientState>,
) -> Result<String, String> {
    Ok(slack.get_current_channel_name().await)
}

// --- ユーザー管理 ---

#[derive(Debug, Serialize, Deserialize)]
pub struct UsersReloadResult {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct UsersCountResult {
    pub success: bool,
    pub count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[tauri::command]
pub async fn slack_reload_users(
    slack: State<'_, SlackClientState>,
    storage: State<'_, StorageState>,
    app_handle: AppHandle,
) -> Result<UsersReloadResult, String> {
    match slack.fetch_all_users().await {
        Ok((count, users_json)) => {
            // ファイルに保存
            if let Err(e) = storage.save_users_data(&users_json) {
                log::error!("ユーザーデータ保存エラー: {}", e);
            }
            // UIに更新を通知
            let _ = app_handle.emit("user-data-updated", count);
            Ok(UsersReloadResult {
                success: true,
                count: Some(count),
                error: None,
            })
        }
        Err(e) => Ok(UsersReloadResult {
            success: false,
            count: None,
            error: Some(e),
        }),
    }
}

#[tauri::command]
pub async fn get_users_count(
    slack: State<'_, SlackClientState>,
) -> Result<UsersCountResult, String> {
    let count = slack.get_users_count().await;
    Ok(UsersCountResult {
        success: true,
        count,
        error: None,
    })
}

// --- 絵文字管理 ---

#[derive(Debug, Serialize, Deserialize)]
pub struct EmojiSaveResult {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[tauri::command]
pub async fn slack_get_custom_emojis(
    slack: State<'_, SlackClientState>,
    storage: State<'_, StorageState>,
    app_handle: AppHandle,
) -> Result<EmojiListResult, String> {
    let result = slack.get_custom_emojis().await;

    if result.success {
        if let Some(ref emojis) = result.emojis {
            // {name: url} 形式に変換してファイル保存
            let emoji_data: serde_json::Value = emojis
                .iter()
                .map(|e| (e.name.clone(), serde_json::Value::String(e.url.clone())))
                .collect::<serde_json::Map<String, serde_json::Value>>()
                .into();

            if let Err(e) = storage.save_emojis_data(&emoji_data) {
                log::error!("絵文字データ保存エラー: {}", e);
            }

            // UIに更新を通知
            let _ = app_handle.emit("custom-emojis-data", &emoji_data);
        }
    }

    Ok(result)
}

#[tauri::command]
pub async fn save_emojis_data(
    emojis_data: serde_json::Value,
    storage: State<'_, StorageState>,
) -> Result<EmojiSaveResult, String> {
    match storage.save_emojis_data(&emojis_data) {
        Ok(()) => Ok(EmojiSaveResult {
            success: true,
            error: None,
        }),
        Err(e) => Ok(EmojiSaveResult {
            success: false,
            error: Some(e),
        }),
    }
}

#[tauri::command]
pub async fn get_emojis_last_updated(
    storage: State<'_, StorageState>,
) -> Result<Option<u64>, String> {
    Ok(storage.get_emojis_last_updated())
}

// --- ローカルデータ管理 ---

#[derive(Debug, Serialize, Deserialize)]
pub struct LocalDataResult {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[tauri::command]
pub async fn set_local_users_data(
    slack: State<'_, SlackClientState>,
    storage: State<'_, StorageState>,
) -> Result<LocalDataResult, String> {
    match storage.load_users_data() {
        Ok(data) => {
            if let Some(obj) = data.as_object() {
                if !obj.is_empty() {
                    // 呼び出し側は件数しか使わない。users.json を丸ごと IPC に載せない
                    let count = obj.len();
                    slack.set_local_users_data(data).await;
                    return Ok(LocalDataResult {
                        success: true,
                        count: Some(count),
                        data: None,
                        error: None,
                    });
                }
            }
            Ok(LocalDataResult {
                success: false,
                count: None,
                data: None,
                error: Some("No local user data found.".to_string()),
            })
        }
        Err(e) => Ok(LocalDataResult {
            success: false,
            count: None,
            data: None,
            error: Some(e),
        }),
    }
}

#[tauri::command]
pub async fn set_local_emojis_data(
    slack: State<'_, SlackClientState>,
    storage: State<'_, StorageState>,
    app_handle: AppHandle,
) -> Result<LocalDataResult, String> {
    match storage.load_emojis_data() {
        Ok(data) => {
            if let Some(obj) = data.as_object() {
                if !obj.is_empty() {
                    slack.set_local_emojis_data(data.clone()).await;
                    // UIに絵文字データを通知
                    let _ = app_handle.emit("custom-emojis-data", &data);
                    return Ok(LocalDataResult {
                        success: true,
                        count: None,
                        data: Some(data),
                        error: None,
                    });
                }
            }
            Ok(LocalDataResult {
                success: false,
                count: None,
                data: None,
                error: Some("No local emoji data found.".to_string()),
            })
        }
        Err(e) => Ok(LocalDataResult {
            success: false,
            count: None,
            data: None,
            error: Some(e),
        }),
    }
}

#[tauri::command]
pub async fn get_cache_status(
    slack: State<'_, SlackClientState>,
) -> Result<CacheStatus, String> {
    Ok(slack.get_cache_status().await)
}

#[tauri::command]
pub async fn get_emoji_url(
    name: String,
    slack: State<'_, SlackClientState>,
) -> Result<Option<String>, String> {
    Ok(slack.get_emoji_url(&name).await)
}
