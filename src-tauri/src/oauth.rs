//! Slack OAuth（PKCE）でユーザートークンを取得する。
//!
//! 流れ: 127.0.0.1 に一時 HTTP サーバーを立てる → 既定ブラウザで認可 URL を開く →
//! Slack がローカルにリダイレクトしてくる → code を `oauth.v2.access` で交換する。
//! PKCE を有効にしたアプリは公開クライアント扱いなので client_secret を持たなくてよい。
//! Slack はリダイレクト先を厳密に照合するので、ここで使うポートは全部 Slack アプリ側の
//! Redirect URLs に登録しておく必要がある。

use base64::Engine as _;
use rand::RngCore;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Slack アプリの Client ID は設定（`SlackConfig::client_id`）が優先で、無ければビルド時に
/// 環境変数 `WAIGAYA_SLACK_CLIENT_ID` から埋め込んだ値を使う（`build.rs` がリポジトリ直下の
/// `.env` からも拾う）。動かす側の固有情報なのでコードには書かない。

/// リダイレクト先のポート候補。上から順に bind を試す。
/// ここに載せた分はすべて `http://localhost:<port>/oauth/callback` として Slack 側に登録する。
pub const REDIRECT_PORTS: &[u16] = &[41955, 41956];
const CALLBACK_PATH: &str = "/oauth/callback";

/// ユーザースコープ。DM 系は入れない（画面に映してよいものだけ読む）。
pub const USER_SCOPES: &str = "channels:read,groups:read,channels:history,groups:history,reactions:read,users:read,emoji:read,files:read";

/// ブラウザで許可されるのを待つ上限
const AUTHORIZE_TIMEOUT: Duration = Duration::from_secs(5 * 60);

pub fn built_in_client_id() -> &'static str {
    option_env!("WAIGAYA_SLACK_CLIENT_ID").unwrap_or("")
}

/// 設定に入っている Client ID を優先し、空ならビルド埋め込みに落ちる
pub fn resolve_client_id(configured: &str) -> String {
    if configured.trim().is_empty() {
        built_in_client_id().to_string()
    } else {
        configured.trim().to_string()
    }
}

#[derive(Debug, Clone)]
pub struct UserTokens {
    pub access_token: String,
    pub refresh_token: String,
    /// 失効時刻（UNIX 秒）。ローテーション無しなら None
    pub expires_at: Option<u64>,
    pub user_id: String,
    pub team_name: String,
}

#[derive(Debug, Deserialize)]
struct AccessResponse {
    ok: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    authed_user: Option<AuthedUser>,
    #[serde(default)]
    team: Option<Team>,
    /// リフレッシュ（grant_type=refresh_token）の応答は authed_user に入れ子にならず、
    /// トークン一式がトップレベルに `token_type: "user"` 付きで返る。初回サインインの
    /// 応答と形が違うので、両方受けられるようにしておく
    #[serde(default)]
    token_type: Option<String>,
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct AuthedUser {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct Team {
    #[serde(default)]
    name: Option<String>,
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn random_urlsafe(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf)
}

fn code_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
}

/// ポート候補を順に試して最初に開けたものを返す
async fn bind_listener() -> Result<(TcpListener, u16), String> {
    let mut last_err = String::new();
    for port in REDIRECT_PORTS {
        match TcpListener::bind(("127.0.0.1", *port)).await {
            Ok(l) => return Ok((l, *port)),
            Err(e) => last_err = format!("{}: {}", port, e),
        }
    }
    Err(format!(
        "サインイン用のローカルポートを開けませんでした（{}）。他の Waigaya がサインイン中でないか確認してください",
        last_err
    ))
}

/// ブラウザで「Slack でサインイン」を通し、ユーザートークンを返す。
/// `open_browser` に認可 URL を渡すので、呼び出し側が既定ブラウザで開く。
pub async fn sign_in<F>(client_id: &str, open_browser: F) -> Result<UserTokens, String>
where
    F: FnOnce(String) -> Result<(), String>,
{
    if client_id.is_empty() {
        return Err("Slack アプリの Client ID が設定されていません（設定 JSON を読み込むか、.env に WAIGAYA_SLACK_CLIENT_ID を設定してビルドし直してください）".to_string());
    }

    let (listener, port) = bind_listener().await?;
    let redirect_uri = format!("http://localhost:{}{}", port, CALLBACK_PATH);
    let verifier = random_urlsafe(48);
    let state = random_urlsafe(24);

    let mut authorize = url::Url::parse("https://slack.com/oauth/v2/authorize").unwrap();
    authorize
        .query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("user_scope", USER_SCOPES)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("state", &state)
        .append_pair("code_challenge", &code_challenge(&verifier))
        .append_pair("code_challenge_method", "S256");

    open_browser(authorize.to_string())?;
    log::info!("OAuth: ブラウザで認可待ち（redirect={}）", redirect_uri);

    let code = tokio::time::timeout(AUTHORIZE_TIMEOUT, wait_for_code(&listener, &state))
        .await
        .map_err(|_| "ブラウザでの許可を5分待ちましたが完了しませんでした".to_string())??;

    exchange_code(client_id, &code, &redirect_uri, &verifier).await
}

/// リダイレクトを受け取って code を取り出す。state が合わないリクエストや無関係なパスは
/// 無視して待ち続ける（ブラウザは favicon など余計なリクエストも投げてくる）。
async fn wait_for_code(listener: &TcpListener, expected_state: &str) -> Result<String, String> {
    loop {
        let (mut stream, _) = listener
            .accept()
            .await
            .map_err(|e| format!("ローカルサーバーの受付エラー: {}", e))?;

        let mut buf = vec![0u8; 8192];
        let n = match stream.read(&mut buf).await {
            Ok(n) => n,
            Err(_) => continue,
        };
        let request = String::from_utf8_lossy(&buf[..n]);
        let Some(target) = request
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
        else {
            continue;
        };

        let Ok(parsed) = url::Url::parse(&format!("http://localhost{}", target)) else {
            continue;
        };
        if parsed.path() != CALLBACK_PATH {
            let _ = respond(&mut stream, 404, "Not Found").await;
            continue;
        }

        let mut code = None;
        let mut state = None;
        let mut error = None;
        for (k, v) in parsed.query_pairs() {
            match k.as_ref() {
                "code" => code = Some(v.into_owned()),
                "state" => state = Some(v.into_owned()),
                "error" => error = Some(v.into_owned()),
                _ => {}
            }
        }

        if let Some(err) = error {
            let _ = respond(&mut stream, 200, &result_page(false, &format!("Slack が許可を返しませんでした: {}", err))).await;
            return Err(match err.as_str() {
                "access_denied" => "Slack でのサインインがキャンセルされました".to_string(),
                other => format!("Slack 認可エラー: {}", other),
            });
        }
        if state.as_deref() != Some(expected_state) {
            let _ = respond(&mut stream, 400, &result_page(false, "state が一致しません。もう一度サインインしてください")).await;
            continue;
        }
        match code {
            Some(c) => {
                let _ = respond(&mut stream, 200, &result_page(true, "Waigaya にサインインしました。このタブは閉じて構いません。")).await;
                return Ok(c);
            }
            None => {
                let _ = respond(&mut stream, 400, &result_page(false, "code がありません")).await;
                continue;
            }
        }
    }
}

async fn respond(stream: &mut tokio::net::TcpStream, status: u16, body: &str) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        _ => "Not Found",
    };
    let response = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status,
        reason,
        body.len(),
        body
    );
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await
}

fn result_page(ok: bool, message: &str) -> String {
    let (icon, color) = if ok { ("✅", "#2e7d32") } else { ("⚠️", "#c62828") };
    format!(
        "<!doctype html><html lang=\"ja\"><head><meta charset=\"utf-8\"><title>Leaner Waigaya</title></head>\
         <body style=\"font-family:-apple-system,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0;background:#f5f5f5\">\
         <div style=\"text-align:center;padding:2rem 3rem;background:#fff;border-radius:12px;box-shadow:0 2px 12px rgba(0,0,0,.08)\">\
         <div style=\"font-size:3rem\">{}</div><p style=\"color:{};font-size:1.1rem\">{}</p></div></body></html>",
        icon, color, html_escape(message)
    )
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

async fn exchange_code(
    client_id: &str,
    code: &str,
    redirect_uri: &str,
    verifier: &str,
) -> Result<UserTokens, String> {
    let params = [
        ("client_id", client_id),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("code_verifier", verifier),
    ];
    request_access(&params).await
}

/// ローテーション有効時のトークン更新。新しい access_token と refresh_token の組が返る。
pub async fn refresh(client_id: &str, refresh_token: &str) -> Result<UserTokens, String> {
    if client_id.is_empty() {
        return Err("Client ID が未設定です".to_string());
    }
    let params = [
        ("client_id", client_id),
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
    ];
    request_access(&params).await
}

async fn request_access(params: &[(&str, &str)]) -> Result<UserTokens, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("HTTP クライアント作成エラー: {}", e))?;
    let resp = client
        .post("https://slack.com/api/oauth.v2.access")
        .form(params)
        .send()
        .await
        .map_err(|e| format!("oauth.v2.access 通信エラー: {}", e))?;
    let body: AccessResponse = resp
        .json()
        .await
        .map_err(|e| format!("oauth.v2.access 解析エラー: {}", e))?;
    if !body.ok {
        let code = body.error.unwrap_or_else(|| "unknown".to_string());
        return Err(match code.as_str() {
            "invalid_code" => "認可コードが無効です。もう一度サインインしてください".to_string(),
            "bad_redirect_uri" => "リダイレクト URL が Slack アプリに登録されていません（Redirect URLs を確認）".to_string(),
            "invalid_client_id" => "Client ID が正しくありません".to_string(),
            "invalid_grant_type" | "invalid_refresh_token" => "リフレッシュトークンが無効です。もう一度サインインしてください".to_string(),
            other => format!("oauth.v2.access エラー: {}", other),
        });
    }
    let authed = match body.authed_user {
        Some(a) => a,
        // リフレッシュ応答（トップレベルにユーザートークン）を authed_user の形に寄せる
        None if body.token_type.as_deref() == Some("user")
            || body.access_token.as_deref().map_or(false, |t| t.contains("xoxp-")) =>
        {
            AuthedUser {
                id: None,
                access_token: body.access_token.clone(),
                refresh_token: body.refresh_token.clone(),
                expires_in: body.expires_in,
            }
        }
        None => return Err("応答に authed_user がありません".to_string()),
    };
    let access_token = authed
        .access_token
        .filter(|t| !t.is_empty())
        .ok_or_else(|| "応答にユーザートークンがありません（user_scope を要求しているか確認）".to_string())?;
    Ok(UserTokens {
        access_token,
        refresh_token: authed.refresh_token.unwrap_or_default(),
        expires_at: authed.expires_in.map(|sec| now_secs() + sec),
        user_id: authed.id.unwrap_or_default(),
        team_name: body.team.and_then(|t| t.name).unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_challenge_is_s256_of_verifier() {
        // RFC 7636 Appendix B の例
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(code_challenge(verifier), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn random_verifier_length_is_within_rfc_bounds() {
        let v = random_urlsafe(48);
        assert!(v.len() >= 43 && v.len() <= 128, "len={}", v.len());
    }
}
