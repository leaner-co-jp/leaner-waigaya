//! 起動時の自動接続。以前はコントロールウィンドウのフロントが起動時に
//! 「設定読込 → 接続テスト → 接続 → ローカルキャッシュ読込 → ユーザー一覧取得 →
//! 絵文字の鮮度確認」を順に叩いていた。コントロールウィンドウを無くしたので、
//! 同じ手順を Rust 側で起動直後に走らせる。
//!
//! サインインしていなければ何もしない（表示パネルが設定を促す案内を出す）。

use crate::app_log;
use crate::slack_client::SlackClientState;
use crate::storage::StorageState;
use tauri::{AppHandle, Emitter, Manager};

/// 絵文字キャッシュをこれより古ければ取り直す
const EMOJI_STALE_SECS: u64 = 7 * 24 * 60 * 60;

/// setup から呼ぶ。非同期で走らせて起動を待たせない
pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        run(app).await;
    });
}

async fn run(app: AppHandle) {
    let slack = app.state::<SlackClientState>();
    let storage = app.state::<StorageState>();

    // 保存済みの設定を状態に入れる（監視チャンネル・Client ID・トークン）
    match storage.load_config() {
        Ok(Some(config)) => slack.update_config(config).await,
        Ok(None) => {}
        Err(e) => app_log::error(&app, "設定", format!("設定の読み込みに失敗: {}", e)),
    }

    // ローカルキャッシュ（ユーザー・絵文字）はサインイン前でも使える
    load_local_caches(&app).await;

    if !slack.current_config().await.has_user_token() {
        app_log::info(&app, "接続", "サインインしていないので接続しません");
        let _ = app.emit("session-changed", ());
        return;
    }

    // アクセストークンは12時間で切れるので、前回起動から間が空いていればまず更新する。
    // これをせずに auth.test を叩くと invalid_auth で止まり、リフレッシュトークンが生きていても
    // 「サインインし直し」を求めることになる
    if let Err(e) = slack.refresh_token_if_needed(&app).await {
        let msg = format!("トークンの更新に失敗: {}", e);
        slack.set_last_error(msg.clone()).await;
        app_log::emit_slack_error(&app, msg);
        let _ = app.emit("session-changed", ());
        return;
    }

    let test = slack.test_connection().await;
    if !test.success {
        // トークンが壊れているなど。ポーリングを張っても同じ理由で落ちるので止める
        let msg = format!("接続テスト失敗: {}", test.error.unwrap_or_default());
        slack.set_last_error(msg.clone()).await;
        app_log::emit_slack_error(&app, msg);
        let _ = app.emit("session-changed", ());
        return;
    }
    app_log::info(&app, "接続", "接続テスト成功");

    slack.fill_channel_names(&storage).await;
    let _ = app.emit("channel-updated", &slack.get_current_channel_name().await);

    let connected = slack.connect(app.clone()).await;
    let _ = app.emit("session-changed", ());
    if !connected.success {
        let msg = format!("自動接続失敗: {}", connected.error.unwrap_or_default());
        slack.set_last_error(msg.clone()).await;
        app_log::emit_slack_error(&app, msg);
        let _ = app.emit("session-changed", ());
        return;
    }

    refresh_users(&app).await;
    refresh_emojis_if_stale(&app).await;
}

/// users.json / emojis.json をメモリに載せる
pub async fn load_local_caches(app: &AppHandle) {
    let slack = app.state::<SlackClientState>();
    let storage = app.state::<StorageState>();
    match storage.load_users_data() {
        Ok(data) if data.as_object().map_or(false, |o| !o.is_empty()) => {
            let count = data.as_object().map_or(0, |o| o.len());
            slack.set_local_users_data(data).await;
            app_log::info(app, "ユーザー", format!("ローカルユーザーデータを読み込み: {}件", count));
        }
        Ok(_) => app_log::warn(app, "ユーザー", "ローカルユーザーデータがありません"),
        Err(e) => app_log::warn(app, "ユーザー", format!("ローカルユーザーデータの読み込みに失敗: {}", e)),
    }
    match storage.load_emojis_data() {
        Ok(data) if data.as_object().map_or(false, |o| !o.is_empty()) => {
            slack.set_local_emojis_data(data.clone()).await;
            let _ = app.emit("custom-emojis-data", &data);
            app_log::info(app, "絵文字", "ローカル絵文字データを読み込み");
        }
        Ok(_) => app_log::warn(app, "絵文字", "ローカル絵文字データがありません"),
        Err(e) => app_log::warn(app, "絵文字", format!("ローカル絵文字データの読み込みに失敗: {}", e)),
    }
}

/// users.list を取り直して保存する
pub async fn refresh_users(app: &AppHandle) {
    let slack = app.state::<SlackClientState>();
    let storage = app.state::<StorageState>();
    match slack.fetch_all_users().await {
        Ok((count, users_json)) => {
            if let Err(e) = storage.save_users_data(&users_json) {
                app_log::error(app, "ユーザー", format!("ユーザーデータ保存エラー: {}", e));
            }
            let _ = app.emit("user-data-updated", count);
            app_log::info(app, "ユーザー", format!("ユーザー一覧取得完了: {}件", count));
        }
        Err(e) => app_log::warn(app, "ユーザー", format!("ユーザー一覧取得失敗: {}", e)),
    }
}

/// カスタム絵文字が無いか1週間以上古ければ取り直す
pub async fn refresh_emojis_if_stale(app: &AppHandle) {
    let storage = app.state::<StorageState>();
    let now = crate::oauth::now_secs();
    let reason = match storage.get_emojis_last_updated() {
        None => "データなし",
        Some(t) if now.saturating_sub(t) >= EMOJI_STALE_SECS => "1週間以上経過",
        Some(t) => {
            let days = now.saturating_sub(t) / 86400;
            app_log::info(app, "絵文字", format!("カスタム絵文字は最新（{}日前に取得済み）", days));
            return;
        }
    };
    app_log::info(app, "絵文字", format!("カスタム絵文字を取得（{}）", reason));
    let slack = app.state::<SlackClientState>();
    let result = slack.get_custom_emojis().await;
    match (result.success, result.emojis) {
        (true, Some(emojis)) => {
            let emoji_data: serde_json::Value = emojis
                .iter()
                .map(|e| (e.name.clone(), serde_json::Value::String(e.url.clone())))
                .collect::<serde_json::Map<String, serde_json::Value>>()
                .into();
            if let Err(e) = storage.save_emojis_data(&emoji_data) {
                app_log::error(app, "絵文字", format!("絵文字データ保存エラー: {}", e));
            }
            let _ = app.emit("custom-emojis-data", &emoji_data);
            app_log::info(app, "絵文字", format!("カスタム絵文字取得完了: {}個", emojis.len()));
        }
        _ => app_log::warn(app, "絵文字", format!("カスタム絵文字取得失敗: {}", result.error.unwrap_or_default())),
    }
}
