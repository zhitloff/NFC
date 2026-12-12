mod commands;

use std::path::PathBuf;
use std::sync::Arc;

use nfc_core::Core;
use tauri::{Emitter, Manager};

/// State shared with every Tauri command.
pub struct AppState {
    pub core: Arc<Core>,
}

fn config_dir() -> PathBuf {
    directories::ProjectDirs::from("dev", "nfc", "NetworkFileCommander")
        .map(|dirs| dirs.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".nfc"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,nfc=debug")),
        )
        .try_init();

    let core = Arc::new(Core::new(config_dir()).expect("failed to initialise core"));

    tauri::Builder::default()
        .manage(AppState { core: core.clone() })
        .setup(move |app| {
            // Forward core events to the webview.
            let handle = app.handle().clone();
            let mut events = core.subscribe();
            tauri::async_runtime::spawn(async move {
                loop {
                    match events.recv().await {
                        Ok(event) => {
                            let _ = handle.emit("nfc://event", &event);
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                            tracing::warn!(skipped, "ui event stream lagged");
                        }
                        Err(_) => break,
                    }
                }
            });

            let core = core.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(err) = core.start().await {
                    tracing::error!(%err, "failed to start the network core");
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_identity,
            commands::get_config,
            commands::set_alias,
            commands::list_devices,
            commands::server_status,
            commands::start_server,
            commands::stop_server,
            commands::browse_local,
            commands::browse_peer,
            commands::download_file,
            commands::upload_file,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
