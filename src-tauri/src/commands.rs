//! Tauri command layer. Each command is a thin, typed wrapper over
//! [`nfc_core::Core`]; no networking logic lives here.

use nfc_core::{Config, ServerStatus};
use nfc_discovery::DiscoveredDevice;
use nfc_protocol::{BrowseResponse, DeviceInfo, DEFAULT_PAGE_SIZE};
use tauri::State;

use crate::AppState;

type CommandResult<T> = Result<T, String>;

#[tauri::command]
pub async fn get_identity(state: State<'_, AppState>) -> CommandResult<DeviceInfo> {
    Ok(state.core.device_info())
}

#[tauri::command]
pub async fn get_config(state: State<'_, AppState>) -> CommandResult<Config> {
    Ok(state.core.config())
}

#[tauri::command]
pub async fn set_alias(state: State<'_, AppState>, alias: String) -> CommandResult<DeviceInfo> {
    state
        .core
        .set_alias(alias)
        .await
        .map_err(|err| err.to_string())?;
    Ok(state.core.device_info())
}

#[tauri::command]
pub async fn list_devices(
    state: State<'_, AppState>,
) -> CommandResult<Vec<DiscoveredDevice>> {
    Ok(state.core.devices().await)
}

#[tauri::command]
pub async fn server_status(state: State<'_, AppState>) -> CommandResult<ServerStatus> {
    Ok(state.core.status().await)
}

#[tauri::command]
pub async fn start_server(state: State<'_, AppState>) -> CommandResult<ServerStatus> {
    state.core.start().await.map_err(|err| err.to_string())?;
    Ok(state.core.status().await)
}

#[tauri::command]
pub async fn stop_server(state: State<'_, AppState>) -> CommandResult<ServerStatus> {
    state.core.stop().await;
    Ok(state.core.status().await)
}

#[tauri::command]
pub async fn browse_local(
    state: State<'_, AppState>,
    path: String,
    offset: Option<u64>,
    limit: Option<u32>,
) -> CommandResult<BrowseResponse> {
    state
        .core
        .browse_local(&path, offset.unwrap_or(0), limit.unwrap_or(DEFAULT_PAGE_SIZE))
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn browse_peer(
    state: State<'_, AppState>,
    fingerprint: String,
    path: String,
    offset: Option<u64>,
    limit: Option<u32>,
) -> CommandResult<BrowseResponse> {
    state
        .core
        .browse_peer(
            &fingerprint,
            &path,
            offset.unwrap_or(0),
            limit.unwrap_or(DEFAULT_PAGE_SIZE),
        )
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn download_file(
    state: State<'_, AppState>,
    fingerprint: String,
    remote_path: String,
) -> CommandResult<String> {
    state
        .core
        .download(&fingerprint, &remote_path)
        .await
        .map(|path| path.display().to_string())
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn upload_file(
    state: State<'_, AppState>,
    fingerprint: String,
    local_path: String,
    remote_dir: String,
) -> CommandResult<String> {
    state
        .core
        .upload(&fingerprint, &local_path, &remote_dir)
        .await
        .map_err(|err| err.to_string())
}
