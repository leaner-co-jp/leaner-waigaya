mod app_log;
mod aux_windows;
mod browser_menu;
mod commands;
mod display_window;
mod favicon;
mod oauth;
mod slack_client;
mod startup;
mod storage;

use commands::{config, profile, slack};
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            // アプリデータディレクトリの初期化
            let app_data_dir = app.path().app_data_dir().expect("app data dir");
            std::fs::create_dir_all(&app_data_dir).ok();

            // SlackClientの状態を管理
            let slack_state = slack_client::SlackClientState::new();
            app.manage(slack_state);

            // StorageStateの管理
            let storage_state = storage::StorageState::new(app_data_dir);
            app.manage(storage_state);
            app.manage(favicon::FaviconCache::default());
            app.manage(app_log::LogStore::default());

            display_window::create(app)?;

            // 設定・ログはメニューからも開ける
            let menu = aux_windows::build_menu(app.handle())?;
            app.set_menu(menu)?;
            app.on_menu_event(|app, event| aux_windows::on_menu_event(app, event.id().as_ref()));

            // 保存済みのトークンがあれば起動直後に接続する
            startup::spawn(app.handle().clone());

            log::info!("Leaner Waigaya 起動完了");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Config commands
            config::save_settings,
            config::load_settings,
            profile::export_profile,
            profile::import_profile,
            // Display window commands
            display_window::get_display_layout,
            display_window::set_layout_mode,
            display_window::get_zoom,
            display_window::set_zoom,
            display_window::step_zoom,
            display_window::get_browser_url,
            display_window::set_browser_url,
            display_window::get_browser_tabs,
            display_window::select_browser_tab,
            display_window::add_browser_tab,
            display_window::close_browser_tab,
            display_window::pin_browser_tab,
            display_window::rename_browser_tab,
            display_window::move_browser_tab,
            display_window::copy_browser_tab_url,
            display_window::select_tab_group,
            display_window::create_tab_group,
            display_window::rename_tab_group,
            display_window::delete_tab_group,
            display_window::set_tab_group,
            browser_menu::popup_group_menu,
            browser_menu::popup_tab_menu,
            display_window::get_favicon,
            display_window::browser_history,
            display_window::set_cursor,
            display_window::begin_drag,
            display_window::preview_drag,
            display_window::end_drag,
            // Settings / log windows
            aux_windows::open_settings_window,
            aux_windows::open_log_window,
            aux_windows::open_profile_window,
            app_log::get_logs,
            app_log::clear_logs,
            // Slack commands
            slack::get_session_status,
            slack::slack_connect,
            slack::slack_disconnect,
            slack::slack_oauth_sign_in,
            slack::slack_sign_out,
            slack::get_oauth_info,
            slack::slack_test_connection,
            slack::slack_get_channels,
            slack::slack_add_channel,
            slack::slack_remove_channel,
            slack::slack_get_channel_info,
            slack::slack_get_watched_channels,
            slack::get_current_channel_name,
            slack::slack_reload_users,
            slack::get_users_count,
            slack::slack_get_custom_emojis,
            slack::save_emojis_data,
            slack::set_local_users_data,
            slack::set_local_emojis_data,
            slack::get_cache_status,
            slack::get_emoji_url,
            slack::get_emojis_last_updated,
        ])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                let state = app_handle.state::<slack_client::SlackClientState>();
                tauri::async_runtime::block_on(state.disconnect());
            }
        });
}
