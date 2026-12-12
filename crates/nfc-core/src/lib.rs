//! Application core: identity, configuration, peer server, discovery and
//! transfers. The Tauri layer is a thin shell over this crate, which keeps
//! the logic testable and reusable by a future mobile shell.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use nfc_client::{PeerClient, ProgressFn};
use nfc_discovery::{
    DiscoveredDevice, Discovery, DiscoveryConfig, DiscoveryEvent,
};
use nfc_protocol::{
    child_path, normalize_virtual_path, BrowseResponse, Capabilities, DeviceInfo, DeviceType,
    EntryKind, FileEntry, PathError, PROTOCOL_VERSION, DEFAULT_PORT,
};
use nfc_server::Server;
use nfc_vfs::{LocalVfs, Vfs, VfsError};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, Mutex};
use tokio::task::JoinHandle;
use uuid::Uuid;

const CONFIG_FILE: &str = "config.json";
const IDENTITY_FILE: &str = "identity.json";
const PROGRESS_STEP_BYTES: u64 = 1 << 20;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("vfs error: {0}")]
    Vfs(#[from] VfsError),
    #[error("client error: {0}")]
    Client(#[from] nfc_client::ClientError),
    #[error("invalid path: {0}")]
    Path(#[from] PathError),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("device not found: {0}")]
    DeviceNotFound(String),
    #[error("path is not a file")]
    NotAFile,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Download,
    Upload,
}

/// Events pushed to the UI (and to any other shell).
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CoreEvent {
    DeviceFound {
        device: DiscoveredDevice,
    },
    DeviceLost {
        fingerprint: String,
    },
    ServerStarted {
        port: u16,
    },
    ServerStopped,
    TransferProgress {
        id: String,
        direction: Direction,
        path: String,
        done: u64,
        total: u64,
    },
    TransferDone {
        id: String,
        direction: Direction,
        path: String,
    },
    TransferFailed {
        id: String,
        direction: Direction,
        path: String,
        error: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// Human readable name shown to peers.
    pub alias: String,
    /// Directory exposed to peers and used as the root of the local panel.
    pub shared_root: PathBuf,
    /// Preferred TCP/UDP port.
    pub port: u16,
    /// Whether peers may upload/rename/delete.
    pub allow_writes: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            alias: String::new(),
            shared_root: PathBuf::new(),
            port: DEFAULT_PORT,
            allow_writes: true,
        }
    }
}

/// Stable, machine-local identity. The fingerprint survives restarts so peers
/// can remember this device.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub fingerprint: String,
    pub device_model: Option<String>,
    pub device_type: DeviceType,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub running: bool,
    pub port: u16,
    pub root: String,
    pub writable: bool,
    pub alias: String,
    pub fingerprint: String,
    pub version: String,
}

/// The application core. Cheap to clone through an `Arc`.
pub struct Core {
    dir: PathBuf,
    identity: Identity,
    config: RwLock<Config>,
    vfs: RwLock<Arc<dyn Vfs>>,
    server: Mutex<Option<Server>>,
    discovery: Mutex<Option<Discovery>>,
    discovery_task: Mutex<Option<JoinHandle<()>>>,
    lifecycle: Mutex<()>,
    events: broadcast::Sender<CoreEvent>,
}

impl Core {
    pub fn new(dir: impl Into<PathBuf>) -> Result<Self, CoreError> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;

        let identity = load_or_create_identity(&dir)?;
        let mut config = load_config(&dir).unwrap_or_default();
        if config.alias.trim().is_empty() {
            config.alias = default_alias();
        }
        if config.shared_root.as_os_str().is_empty() {
            config.shared_root = default_share_root();
        }
        save_json(&dir.join(CONFIG_FILE), &config)?;

        let vfs = build_vfs(&config)?;
        let (events, _) = broadcast::channel(512);

        Ok(Self {
            dir,
            identity,
            config: RwLock::new(config),
            vfs: RwLock::new(vfs),
            server: Mutex::new(None),
            discovery: Mutex::new(None),
            discovery_task: Mutex::new(None),
            lifecycle: Mutex::new(()),
            events,
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.events.subscribe()
    }

    pub fn config(&self) -> Config {
        self.config.read().unwrap().clone()
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn device_info(&self) -> DeviceInfo {
        let config = self.config.read().unwrap();
        DeviceInfo {
            alias: config.alias.clone(),
            version: PROTOCOL_VERSION.to_string(),
            device_model: self.identity.device_model.clone(),
            device_type: self.identity.device_type,
            fingerprint: self.identity.fingerprint.clone(),
            port: config.port,
            protocol: "http".to_string(),
            capabilities: Capabilities::default(),
        }
    }

    /// Start the peer server and multicast discovery.
    pub async fn start(&self) -> Result<(), CoreError> {
        let _guard = self.lifecycle.lock().await;
        if self.server.lock().await.is_some() {
            return Ok(());
        }

        let config = self.config();
        let vfs = self.vfs.read().unwrap().clone();
        let info = self.device_info();

        let server = Server::start(vfs, info, config.port).await?;
        let actual = server.info.clone();

        let discovery = match Discovery::start(
            actual.clone(),
            DiscoveryConfig {
                port: config.port,
                ..Default::default()
            },
        )
        .await
        {
            Ok(discovery) => discovery,
            Err(err) => {
                // Do not leave a half-started core behind.
                server.stop().await;
                return Err(err.into());
            }
        };

        let mut receiver = discovery.subscribe();
        let events = self.events.clone();
        let task = tokio::spawn(async move {
            loop {
                match receiver.recv().await {
                    Ok(DiscoveryEvent::Found(device)) => {
                        let _ = events.send(CoreEvent::DeviceFound { device });
                    }
                    Ok(DiscoveryEvent::Lost { fingerprint }) => {
                        let _ = events.send(CoreEvent::DeviceLost { fingerprint });
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        *self.discovery_task.lock().await = Some(task);
        *self.discovery.lock().await = Some(discovery);
        *self.server.lock().await = Some(server);

        tracing::info!(port = actual.port, "core started");
        let _ = self.events.send(CoreEvent::ServerStarted {
            port: actual.port,
        });
        Ok(())
    }

    pub async fn stop(&self) {
        let _guard = self.lifecycle.lock().await;
        let task = self.discovery_task.lock().await.take();
        if let Some(task) = task {
            task.abort();
        }
        let discovery = self.discovery.lock().await.take();
        if let Some(discovery) = discovery {
            // Tell the UI that every known peer is gone, otherwise the chip
            // list stays stale after the server is stopped.
            for device in discovery.snapshot() {
                let _ = self.events.send(CoreEvent::DeviceLost {
                    fingerprint: device.info.fingerprint,
                });
            }
            discovery.stop();
        }
        let server = self.server.lock().await.take();
        if let Some(server) = server {
            server.stop().await;
        }
        tracing::info!("core stopped");
        let _ = self.events.send(CoreEvent::ServerStopped);
    }

    pub async fn is_running(&self) -> bool {
        self.server.lock().await.is_some()
    }

    pub async fn status(&self) -> ServerStatus {
        let config = self.config();
        let server = self.server.lock().await;
        ServerStatus {
            running: server.is_some(),
            port: server.as_ref().map(|s| s.addr.port()).unwrap_or(config.port),
            root: config.shared_root.display().to_string(),
            writable: config.allow_writes,
            alias: config.alias.clone(),
            fingerprint: self.identity.fingerprint.clone(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }

    pub async fn devices(&self) -> Vec<DiscoveredDevice> {
        let discovery = self.discovery.lock().await;
        match discovery.as_ref() {
            Some(discovery) => discovery.snapshot(),
            None => Vec::new(),
        }
    }

    /// Change the alias; peers pick it up on the next heartbeat.
    pub async fn set_alias(&self, alias: String) -> Result<(), CoreError> {
        {
            let mut config = self.config.write().unwrap();
            config.alias = alias;
            save_json(&self.dir.join(CONFIG_FILE), &*config)?;
        }
        // Restart so the new alias is announced immediately.
        if self.is_running().await {
            self.stop().await;
            self.start().await?;
        }
        Ok(())
    }

    /// Rebuild the exposed root (and optionally toggle writes).
    pub async fn set_share(
        &self,
        root: PathBuf,
        allow_writes: bool,
    ) -> Result<(), CoreError> {
        {
            let mut config = self.config.write().unwrap();
            config.shared_root = root;
            config.allow_writes = allow_writes;
            save_json(&self.dir.join(CONFIG_FILE), &*config)?;
        }
        let config = self.config();
        let vfs = build_vfs(&config)?;
        *self.vfs.write().unwrap() = vfs;
        if self.is_running().await {
            self.stop().await;
            self.start().await?;
        }
        Ok(())
    }

    pub async fn browse_local(
        &self,
        path: &str,
        offset: u64,
        limit: u32,
    ) -> Result<BrowseResponse, CoreError> {
        let vfs = self.vfs.read().unwrap().clone();
        Ok(vfs.browse(path, offset, limit).await?)
    }

    pub async fn browse_peer(
        &self,
        fingerprint: &str,
        path: &str,
        offset: u64,
        limit: u32,
    ) -> Result<BrowseResponse, CoreError> {
        let client = self.client_for(fingerprint).await?;
        Ok(client.browse(path, offset, limit).await?)
    }

    pub async fn stat_peer(
        &self,
        fingerprint: &str,
        path: &str,
    ) -> Result<FileEntry, CoreError> {
        let client = self.client_for(fingerprint).await?;
        Ok(client.metadata(path).await?)
    }

    /// Download a remote file into `~/Downloads/NetworkFileCommander`.
    pub async fn download(
        &self,
        fingerprint: &str,
        remote_path: &str,
    ) -> Result<PathBuf, CoreError> {
        let client = self.client_for(fingerprint).await?;
        let entry = client.metadata(remote_path).await?;
        if entry.kind == EntryKind::Directory {
            return Err(CoreError::NotAFile);
        }

        let dest_dir = downloads_dir().join("NetworkFileCommander");
        tokio::fs::create_dir_all(&dest_dir).await?;
        let dest = unique_destination(&dest_dir, &entry.name);

        let id = Uuid::new_v4().to_string();
        let progress = self.progress_fn(
            id.clone(),
            Direction::Download,
            remote_path.to_string(),
        );

        match client.download(remote_path, &dest, Some(progress)).await {
            Ok(_) => {
                let _ = self.events.send(CoreEvent::TransferDone {
                    id,
                    direction: Direction::Download,
                    path: dest.display().to_string(),
                });
                Ok(dest)
            }
            Err(err) => {
                let _ = tokio::fs::remove_file(&dest).await;
                let _ = self.events.send(CoreEvent::TransferFailed {
                    id,
                    direction: Direction::Download,
                    path: remote_path.to_string(),
                    error: err.to_string(),
                });
                Err(err.into())
            }
        }
    }

    /// Upload a file from the local VFS into a directory on the peer.
    pub async fn upload(
        &self,
        fingerprint: &str,
        local_path: &str,
        remote_dir: &str,
    ) -> Result<String, CoreError> {
        let client = self.client_for(fingerprint).await?;
        let vfs = self.vfs.read().unwrap().clone();
        let entry = vfs.metadata(local_path).await?;
        if entry.kind == EntryKind::Directory {
            return Err(CoreError::NotAFile);
        }
        let reader = vfs.open_read(local_path).await?;

        let remote_dir = normalize_virtual_path(remote_dir)?;
        let remote_path = child_path(&remote_dir, &entry.name);

        let id = Uuid::new_v4().to_string();
        let progress =
            self.progress_fn(id.clone(), Direction::Upload, remote_path.clone());

        match client
            .upload_reader(reader, entry.size, &remote_path, Some(progress))
            .await
        {
            Ok(_) => {
                let _ = self.events.send(CoreEvent::TransferDone {
                    id,
                    direction: Direction::Upload,
                    path: remote_path.clone(),
                });
                Ok(remote_path)
            }
            Err(err) => {
                let _ = self.events.send(CoreEvent::TransferFailed {
                    id,
                    direction: Direction::Upload,
                    path: remote_path,
                    error: err.to_string(),
                });
                Err(err.into())
            }
        }
    }

    async fn client_for(&self, fingerprint: &str) -> Result<PeerClient, CoreError> {
        let devices = self.devices().await;
        let device = devices
            .into_iter()
            .find(|device| device.info.fingerprint == fingerprint)
            .ok_or_else(|| CoreError::DeviceNotFound(fingerprint.to_string()))?;
        let address = *device
            .addresses
            .first()
            .ok_or_else(|| CoreError::DeviceNotFound(fingerprint.to_string()))?;
        Ok(PeerClient::new(address, device.info.port))
    }

    fn progress_fn(
        &self,
        id: String,
        direction: Direction,
        path: String,
    ) -> ProgressFn {
        let events = self.events.clone();
        let last = Arc::new(AtomicU64::new(0));
        Arc::new(move |done: u64, total: u64| {
            let previous = last.load(Ordering::Relaxed);
            if done < total && done.saturating_sub(previous) < PROGRESS_STEP_BYTES {
                return;
            }
            last.store(done, Ordering::Relaxed);
            let _ = events.send(CoreEvent::TransferProgress {
                id: id.clone(),
                direction,
                path: path.clone(),
                done,
                total,
            });
        })
    }
}

fn build_vfs(config: &Config) -> Result<Arc<dyn Vfs>, CoreError> {
    let vfs: Arc<dyn Vfs> = if config.allow_writes {
        Arc::new(LocalVfs::new(&config.shared_root)?)
    } else {
        Arc::new(LocalVfs::read_only(&config.shared_root)?)
    };
    Ok(vfs)
}

fn load_or_create_identity(dir: &Path) -> Result<Identity, CoreError> {
    let path = dir.join(IDENTITY_FILE);
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(identity) = serde_json::from_str::<Identity>(&text) {
            return Ok(identity);
        }
        tracing::warn!(path = %path.display(), "identity file is corrupted, regenerating");
    }

    let identity = Identity {
        fingerprint: Uuid::new_v4().simple().to_string(),
        device_model: Some(format!(
            "{} / {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )),
        device_type: DeviceType::Desktop,
    };
    save_json(&path, &identity)?;
    Ok(identity)
}

fn load_config(dir: &Path) -> Option<Config> {
    let path = dir.join(CONFIG_FILE);
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<(), CoreError> {
    let text = serde_json::to_string_pretty(value)?;
    std::fs::write(path, text)?;
    Ok(())
}

fn default_alias() -> String {
    gethostname::gethostname()
        .to_string_lossy()
        .trim()
        .to_string()
}

fn default_share_root() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir())
}

fn downloads_dir() -> PathBuf {
    directories::UserDirs::new()
        .and_then(|dirs| dirs.download_dir().map(|path| path.to_path_buf()))
        .unwrap_or_else(std::env::temp_dir)
}

/// Never overwrite an existing download: `report.pdf` becomes `report (1).pdf`.
fn unique_destination(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, Some(extension)),
        _ => (name, None),
    };
    for index in 1..10_000 {
        let file_name = match extension {
            Some(extension) => format!("{stem} ({index}).{extension}"),
            None => format!("{stem} ({index})"),
        };
        let candidate = dir.join(file_name);
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{name}.{}", Uuid::new_v4()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_destination_uses_counter() {
        let dir = std::env::temp_dir().join(format!("nfc-core-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        assert_eq!(
            unique_destination(&dir, "a.txt")
                .file_name()
                .and_then(|name| name.to_str()),
            Some("a (1).txt")
        );
        assert_eq!(
            unique_destination(&dir, "b.txt")
                .file_name()
                .and_then(|name| name.to_str()),
            Some("b.txt")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn creates_core_in_temp_dir() {
        let dir = std::env::temp_dir().join(format!("nfc-core-init-{}", Uuid::new_v4()));
        let core = Core::new(&dir).unwrap();
        assert!(!core.identity.fingerprint.is_empty());
        assert!(core.config().shared_root.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
