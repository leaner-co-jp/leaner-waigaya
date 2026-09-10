//! ユーザートークン（OAuth）でのメッセージ取得。監視チャンネルの
//! `conversations.history` を数秒おきに読んで差分を流す。
//!
//! 1回の巡回でチャンネルごとに直近 WINDOW 件を1回だけ取り、
//! - 前回より新しい ts のメッセージ → 新着として `process_event` に渡す（Events API と同じ道）
//! - 各メッセージの `reactions` を前回の写しと比べて `slack-reaction` を出す
//! - `latest_reply` が進んだ親だけ `conversations.replies` でスレッド返信を取る
//! 新着だけ `oldest` で取る方式にしないのは、リアクションの変化を拾うのに直近分を
//! 読み直す必要があるため。API 呼び出しはチャンネルあたり毎回1回で済む。
//!
//! 内部アプリなので history は Tier 3（50+/分）。5秒間隔なら1チャンネル 12回/分。

use super::*;
use std::collections::HashSet;
use std::time::Duration;
use tauri::Manager;

/// 巡回間隔
pub(super) const POLL_INTERVAL: Duration = Duration::from_secs(5);
/// 1回に読む件数。5秒でこれ以上流れたら取りこぼす
const WINDOW: &str = "30";
/// 429 で Retry-After が無いときの待ち
const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(10);
/// 失効の何秒前にリフレッシュするか
const REFRESH_MARGIN_SECS: u64 = 300;

#[derive(Debug, Deserialize)]
struct HistoryResponse {
    ok: bool,
    #[serde(default)]
    messages: Vec<serde_json::Value>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Default, Clone)]
struct MessageSnapshot {
    /// reaction 名 → 付けたユーザー ID
    reactions: HashMap<String, HashSet<String>>,
    latest_reply: String,
}

#[derive(Default)]
struct ChannelState {
    /// 見た中で最大の ts。これより新しいものが新着
    latest_ts: String,
    messages: HashMap<String, MessageSnapshot>,
}

enum PollError {
    /// トークンが使えない。ポーリングを止めて UI を切断表示にする
    Fatal(String),
    /// 一時的な失敗。次の巡回で続ける
    Transient(String),
    /// レート制限。指定秒だけ待つ
    RateLimited(Duration),
}

fn ts_greater(a: &str, b: &str) -> bool {
    // Slack の ts は "1700000000.123456" 形式で桁数が揃っているので文字列比較で足りるが、
    // 念のため数値でも比べる
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(x), Ok(y)) => x > y,
        _ => a > b,
    }
}

fn snapshot_of(msg: &serde_json::Value) -> MessageSnapshot {
    let mut reactions = HashMap::new();
    if let Some(list) = msg.get("reactions").and_then(|r| r.as_array()) {
        for r in list {
            let name = r.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            let users: HashSet<String> = r
                .get("users")
                .and_then(|u| u.as_array())
                .map(|arr| arr.iter().filter_map(|u| u.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            reactions.insert(name, users);
        }
    }
    MessageSnapshot {
        reactions,
        latest_reply: msg
            .get("latest_reply")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    }
}

impl SlackClientState {
    /// ポーリングの本体。`cancel_rx` が true になるまで回る。
    pub(super) async fn run_polling(
        inner: Arc<RwLock<SlackClientInner>>,
        app_handle: tauri::AppHandle,
        mut cancel_rx: tokio::sync::watch::Receiver<bool>,
    ) {
        let mut states: HashMap<String, ChannelState> = HashMap::new();
        let mut connected_notified = false;
        let mut interval = tokio::time::interval(POLL_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        crate::app_log::emit_slack_debug(&app_handle, format!("ポーリング開始（{}秒間隔）", POLL_INTERVAL.as_secs()),
        );

        loop {
            tokio::select! {
                _ = interval.tick() => {}
                _ = cancel_rx.changed() => {
                    if *cancel_rx.borrow() { break; }
                }
            }

            let token = match Self::ensure_fresh_token(&inner, &app_handle).await {
                Ok(t) => {
                    // 監視チャンネルが0件でもここまで来れば接続扱いにする。
                    // 取得成功を待つと、チャンネルを追加するまで永久に「開始待ち」のまま
                    if !connected_notified {
                        connected_notified = true;
                        {
                            let mut w = inner.write().await;
                            w.is_connected = true;
                            w.last_error = None;
                        }
                        let _ = app_handle.emit("slack-connected", ());
                        crate::app_log::info(&app_handle, "接続", "Slack に接続（ポーリング開始）");
                    }
                    t
                }
                Err(PollError::Fatal(msg)) => {
                    Self::mark_disconnected(&inner, &app_handle, &msg).await;
                    return;
                }
                Err(PollError::Transient(msg)) => {
                    crate::app_log::emit_slack_warning(&app_handle, msg);
                    continue;
                }
                Err(PollError::RateLimited(d)) => {
                    tokio::time::sleep(d).await;
                    continue;
                }
            };

            let watched: Vec<String> = {
                let r = inner.read().await;
                r.watched_channels.iter().cloned().collect()
            };
            states.retain(|ch, _| watched.contains(ch));

            for channel in &watched {
                if *cancel_rx.borrow() {
                    return;
                }
                let state = states.entry(channel.clone()).or_default();
                match Self::poll_channel(&token, channel, state, &inner, &app_handle).await {
                    Ok(()) => {}
                    Err(PollError::Fatal(msg)) => {
                        Self::mark_disconnected(&inner, &app_handle, &msg).await;
                        return;
                    }
                    Err(PollError::Transient(msg)) => {
                        log::warn!("ポーリング失敗 ch={}: {}", channel, msg);
                        crate::app_log::emit_slack_warning(&app_handle, format!("取得失敗（{}）: {}", channel, msg));
                    }
                    Err(PollError::RateLimited(d)) => {
                        crate::app_log::emit_slack_warning(&app_handle, format!("Slack のレート制限に当たったので {}秒待ちます", d.as_secs()),
                        );
                        tokio::time::sleep(d).await;
                        break;
                    }
                }
            }
        }
        let _ = app_handle.emit("slack-disconnected", ());
        crate::app_log::warn(&app_handle, "接続", "Slack から切断");
    }

    async fn mark_disconnected(
        inner: &Arc<RwLock<SlackClientInner>>,
        app_handle: &tauri::AppHandle,
        msg: &str,
    ) {
        {
            let mut w = inner.write().await;
            w.is_connected = false;
            w.last_error = Some(msg.to_string());
        }
        crate::app_log::emit_slack_error(app_handle, msg);
    }

    /// 起動時や「再接続」の前に呼ぶ。期限切れならリフレッシュしてから auth.test に進めるようにする。
    /// ポーリングの巡回でも同じ関数を使うので、失効の扱いは1か所で済む。
    /// 期限内で更新に失敗しただけなら古いトークンで続けるので Ok
    pub async fn refresh_token_if_needed(&self, app_handle: &tauri::AppHandle) -> Result<(), String> {
        match Self::ensure_fresh_token(&self.inner, app_handle).await {
            Ok(_) => Ok(()),
            Err(PollError::Transient(msg)) => {
                crate::app_log::emit_slack_warning(app_handle, msg);
                Ok(())
            }
            Err(PollError::Fatal(msg)) => Err(msg),
            Err(PollError::RateLimited(_)) => Ok(()),
        }
    }

    /// 失効が近ければリフレッシュして保存する。使うトークンを返す。
    async fn ensure_fresh_token(
        inner: &Arc<RwLock<SlackClientInner>>,
        app_handle: &tauri::AppHandle,
    ) -> Result<String, PollError> {
        let (token, refresh_token, expires_at) = {
            let r = inner.read().await;
            (
                r.config.user_token.clone(),
                r.config.refresh_token.clone(),
                r.config.token_expires_at,
            )
        };
        if token.is_empty() {
            return Err(PollError::Fatal("ユーザートークンがありません。Slack でサインインしてください".to_string()));
        }
        let Some(expires_at) = expires_at else {
            return Ok(token);
        };
        let now = crate::oauth::now_secs();
        if now + REFRESH_MARGIN_SECS < expires_at {
            return Ok(token);
        }
        if refresh_token.is_empty() {
            return Err(PollError::Fatal("トークンの有効期限が切れました。もう一度サインインしてください".to_string()));
        }
        log::info!("ユーザートークンをリフレッシュ");
        let client_id = crate::oauth::resolve_client_id(&inner.read().await.config.client_id);
        match crate::oauth::refresh(&client_id, &refresh_token).await {
            Ok(t) => {
                let config = {
                    let mut w = inner.write().await;
                    w.config.user_token = t.access_token.clone();
                    if !t.refresh_token.is_empty() {
                        w.config.refresh_token = t.refresh_token.clone();
                    }
                    w.config.token_expires_at = t.expires_at;
                    w.config.clone()
                };
                let storage = app_handle.state::<crate::storage::StorageState>();
                if let Err(e) = storage.save_config(&config) {
                    crate::app_log::emit_slack_warning(app_handle, format!("更新したトークンの保存に失敗: {}", e));
                }
                crate::app_log::emit_slack_debug(app_handle, "ユーザートークンを更新しました");
                Ok(t.access_token)
            }
            Err(e) => {
                if now >= expires_at {
                    Err(PollError::Fatal(format!("トークンの更新に失敗しました: {}", e)))
                } else {
                    // まだ期限内なら今回は古いトークンで続け、次の巡回でもう一度試す
                    Err(PollError::Transient(format!("トークン更新に失敗（期限内なので継続）: {}", e)))
                }
            }
        }
    }

    async fn call_history(
        token: &str,
        url: &str,
        params: &[(&str, &str)],
    ) -> Result<Vec<serde_json::Value>, PollError> {
        let resp = http_client()
            .get(url)
            .bearer_auth(token)
            .query(params)
            .send()
            .await
            .map_err(|e| PollError::Transient(format!("通信エラー: {}", e)))?;

        if resp.status().as_u16() == 429 {
            let wait = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .map(|s| Duration::from_secs(s.min(60)))
                .unwrap_or(DEFAULT_RETRY_AFTER);
            return Err(PollError::RateLimited(wait));
        }

        let body: HistoryResponse = resp
            .json()
            .await
            .map_err(|e| PollError::Transient(format!("応答解析エラー: {}", e)))?;
        if !body.ok {
            let code = body.error.unwrap_or_else(|| "unknown".to_string());
            return Err(match code.as_str() {
                "invalid_auth" | "token_revoked" | "token_expired" | "account_inactive" | "not_authed" => {
                    PollError::Fatal(format!("{}（もう一度 Slack でサインインしてください）", translate_slack_error(&code)))
                }
                "missing_scope" => PollError::Fatal(
                    "ユーザートークンに必要な権限がありません。Slack アプリの User Token Scopes を確認して、もう一度サインインしてください".to_string(),
                ),
                "channel_not_found" | "not_in_channel" => PollError::Transient(
                    "チャンネルが見つからないか参加していません（プライベートチャンネルは参加が必要）".to_string(),
                ),
                "ratelimited" => PollError::RateLimited(DEFAULT_RETRY_AFTER),
                other => PollError::Transient(format!("API エラー: {}", other)),
            });
        }
        Ok(body.messages)
    }

    async fn poll_channel(
        token: &str,
        channel: &str,
        state: &mut ChannelState,
        inner: &Arc<RwLock<SlackClientInner>>,
        app_handle: &tauri::AppHandle,
    ) -> Result<(), PollError> {
        let messages = Self::call_history(
            token,
            "https://slack.com/api/conversations.history",
            &[("channel", channel), ("limit", WINDOW)],
        )
        .await?;

        let first_run = state.latest_ts.is_empty();
        let mut max_ts = state.latest_ts.clone();

        // 新着は古い順に流す（history は新しい順で返る）
        let mut new_messages: Vec<&serde_json::Value> = Vec::new();
        let mut reaction_events: Vec<(String, String, String, String)> = Vec::new(); // (action, name, user_id, ts)
        let mut thread_updates: Vec<(String, String)> = Vec::new(); // (parent ts, 前回 latest_reply)
        let mut next_snapshots: HashMap<String, MessageSnapshot> = HashMap::new();

        for msg in &messages {
            let Some(ts) = msg.get("ts").and_then(|v| v.as_str()) else { continue };
            if max_ts.is_empty() || ts_greater(ts, &max_ts) {
                max_ts = ts.to_string();
            }
            let snap = snapshot_of(msg);

            if !first_run {
                if ts_greater(ts, &state.latest_ts) {
                    new_messages.push(msg);
                } else if let Some(prev) = state.messages.get(ts) {
                    for (name, users) in &snap.reactions {
                        let before = prev.reactions.get(name);
                        for u in users {
                            if before.map_or(true, |b| !b.contains(u)) {
                                reaction_events.push(("added".into(), name.clone(), u.clone(), ts.to_string()));
                            }
                        }
                    }
                    for (name, users) in &prev.reactions {
                        let after = snap.reactions.get(name);
                        for u in users {
                            if after.map_or(true, |a| !a.contains(u)) {
                                reaction_events.push(("removed".into(), name.clone(), u.clone(), ts.to_string()));
                            }
                        }
                    }
                    if !snap.latest_reply.is_empty() && snap.latest_reply != prev.latest_reply {
                        thread_updates.push((ts.to_string(), prev.latest_reply.clone()));
                    }
                }
            }
            next_snapshots.insert(ts.to_string(), snap);
        }

        state.latest_ts = max_ts;
        state.messages = next_snapshots;

        if first_run {
            crate::app_log::emit_slack_debug(&app_handle, format!("{} の現在位置を記録（{}件）。これ以降の投稿を表示します", channel, messages.len()),
            );
            return Ok(());
        }

        new_messages.reverse();
        if !new_messages.is_empty() {
            crate::app_log::emit_slack_debug(&app_handle, format!("polling: {} に新着 {}件", channel, new_messages.len()),
            );
        }
        for msg in new_messages {
            Self::dispatch_message(msg, channel, token, inner, app_handle).await;
        }

        for (action, name, user_id, ts) in reaction_events {
            let user_info = Self::fetch_user_info_static(token, &user_id, inner).await;
            let ev = SlackReactionEvent {
                action,
                reaction: name,
                user: user_info.label().to_string(),
                channel: channel.to_string(),
                message_ts: ts,
            };
            let _ = app_handle.emit("slack-reaction", &ev);
            Self::touch_last_event(inner, app_handle).await;
        }

        for (parent_ts, prev_latest) in thread_updates {
            // 子だけ欲しいので oldest を前回の最新返信にする（親 ts で始めると親も混ざる）
            let oldest = if prev_latest.is_empty() { parent_ts.clone() } else { prev_latest.clone() };
            let replies = Self::call_history(
                token,
                "https://slack.com/api/conversations.replies",
                &[("channel", channel), ("ts", &parent_ts), ("oldest", &oldest), ("limit", WINDOW)],
            )
            .await?;
            let mut replies: Vec<&serde_json::Value> = replies
                .iter()
                .filter(|m| {
                    let ts = m.get("ts").and_then(|v| v.as_str()).unwrap_or("");
                    ts != parent_ts && ts_greater(ts, &oldest)
                })
                .collect();
            replies.sort_by(|a, b| {
                let ta = a.get("ts").and_then(|v| v.as_str()).unwrap_or("");
                let tb = b.get("ts").and_then(|v| v.as_str()).unwrap_or("");
                ta.cmp(tb)
            });
            for msg in replies {
                Self::dispatch_message(msg, channel, token, inner, app_handle).await;
            }
        }

        Ok(())
    }

    /// history / replies のメッセージを Events API のイベントと同じ形にして既存経路に流す。
    /// history の message オブジェクトは message イベントと同じ形（type/subtype/user/text/ts/
    /// thread_ts/files）で、channel だけ載っていないのでここで足す。
    async fn dispatch_message(
        msg: &serde_json::Value,
        channel: &str,
        token: &str,
        inner: &Arc<RwLock<SlackClientInner>>,
        app_handle: &tauri::AppHandle,
    ) {
        let mut event: SlackEvent = match serde_json::from_value(msg.clone()) {
            Ok(e) => e,
            Err(e) => {
                log::warn!("history メッセージの解析に失敗: {}", e);
                return;
            }
        };
        if event.event_type.is_none() {
            event.event_type = Some("message".to_string());
        }
        event.channel = Some(channel.to_string());
        Self::process_event(&event, token, inner, app_handle).await;
    }

    async fn touch_last_event(inner: &Arc<RwLock<SlackClientInner>>, app_handle: &tauri::AppHandle) {
        let now = std::time::SystemTime::now();
        inner.write().await.last_event_at = Some(now);
        let secs = now.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        let _ = app_handle.emit("slack-last-event", secs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ts_compare_uses_numeric_order() {
        assert!(ts_greater("1700000001.000000", "1700000000.999999"));
        assert!(!ts_greater("1700000000.000001", "1700000000.000001"));
    }

    #[test]
    fn snapshot_reads_reactions_and_latest_reply() {
        let v = serde_json::json!({
            "ts": "1.0",
            "reactions": [{ "name": "eyes", "users": ["U1", "U2"], "count": 2 }],
            "latest_reply": "2.0"
        });
        let s = snapshot_of(&v);
        assert_eq!(s.reactions["eyes"].len(), 2);
        assert_eq!(s.latest_reply, "2.0");
    }
}
