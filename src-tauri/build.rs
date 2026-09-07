use std::path::Path;

/// リポジトリ直下の `.env` から動かす側の固有情報を読んで、`option_env!` で拾えるように
/// コンパイル時の環境変数に流す。シェルで既に設定されていればそちらを優先する。
/// 値をコードベースに置かないためのしくみで、CI は同名のリポジトリ変数で渡す。
const ENV_KEYS: &[&str] = &["WAIGAYA_SLACK_CLIENT_ID"];

fn main() {
    let dotenv = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.env");
    println!("cargo:rerun-if-changed={}", dotenv.display());
    for key in ENV_KEYS {
        println!("cargo:rerun-if-env-changed={}", key);
    }

    if let Ok(content) = std::fs::read_to_string(&dotenv) {
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let key = key.trim().trim_start_matches("export ").trim();
            if !ENV_KEYS.contains(&key) || std::env::var_os(key).is_some() {
                continue;
            }
            let value = value.trim().trim_matches('"').trim_matches('\'');
            println!("cargo:rustc-env={}={}", key, value);
        }
    }

    tauri_build::build()
}
