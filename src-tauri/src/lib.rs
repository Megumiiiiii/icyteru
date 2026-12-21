mod bridge;
mod feed;
mod files;
mod hands;
mod notify;
mod sendto;
mod vault;
mod window;
mod workspace;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Both `ring` (via tauri-plugin-updater) and `aws-lc-rs` (via reqwest 0.13)
    // live in the dependency graph; install one process-level rustls provider
    // upfront so tokio-tungstenite's wss:// handshake never panics.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let bridge = bridge::Bridge::new().expect("failed to create native gateway bridge");
    tauri::Builder::default()
        // Registered first: a second launch must never race the first one's vault file.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            let send_files = sendto::extract_send_files(&args);
            if !send_files.is_empty() {
                window::show_main(app);
                sendto::enqueue_and_emit(app, send_files);
                return;
            }
            let session_id = notify::session_from_args(&args);
            window::activate_from_notification(app, session_id.as_deref());
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            notify::register_protocol();
            sendto::sync_if_enabled();
            let startup_args: Vec<String> = std::env::args().collect();
            let startup_files = sendto::extract_send_files(&startup_args);
            if !startup_files.is_empty() {
                sendto::enqueue_paths(app.handle(), startup_files);
            }
            window::install(app.handle())?;
            if let Some(window) = app.get_webview_window("main") {
                window::restore_bounds(&window);
                let _ = window.show();
                let _ = window.set_focus();
            }
            Ok(())
        })
        .on_window_event(|window, event| window::on_window_event(window, event))
        .manage(bridge)
        .manage(feed::Feed::default())
        .manage(window::WindowPrefs::default())
        .manage(hands::Hands::default())
        .manage(sendto::PendingFiles::default())
        .invoke_handler(tauri::generate_handler![
            bridge::gateway_request,
            bridge::ws_open,
            bridge::ws_send,
            bridge::ws_close,
            vault::vault_load,
            vault::vault_save,
            vault::vault_clear,
            vault::vault_import_electron,
            files::save_download,
            files::open_external,
            feed::feed_start,
            feed::feed_stop,
            feed::feed_set_active_session,
            notify::notify_send,
            workspace::workspace_load,
            workspace::workspace_save,
            window::get_close_behavior,
            window::set_close_behavior,
            hands::hands_start,
            hands::hands_stop,
            hands::hands_status,
            hands::hands_update_client,
            sendto::take_pending_files,
            sendto::get_explorer_context_menu,
            sendto::set_explorer_context_menu,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Icyteru")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                hands::stop_on_exit(app);
            }
        });
}
