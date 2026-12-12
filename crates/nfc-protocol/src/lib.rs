//! Wire types for the Network File Commander (NFC) protocol, version 1.
//!
//! The protocol is intentionally close to LocalSend v2:
//! multicast discovery on `224.0.0.167:53317` and a JSON REST API on the same
//! TCP port. Unlike LocalSend, NFC is a *browse* protocol: a peer exposes a
//! virtual filesystem tree that can be listed and read on demand.

use serde::{Deserialize, Serialize};

/// Protocol version advertised by this build (major.minor).
pub const PROTOCOL_VERSION: &str = "0.1";

/// Default TCP/UDP port. Matches LocalSend so both can coexist on a LAN.
pub const DEFAULT_PORT: u16 = 53317;

/// Default IPv4 multicast group used for announcements.
pub const DEFAULT_MULTICAST: &str = "224.0.0.167";

/// Prefix for all HTTP routes.
pub const API_PREFIX: &str = "/api/nfc/v1";

/// Default page size for directory listings.
pub const DEFAULT_PAGE_SIZE: u32 = 500;

/// Hard upper bound accepted by the server for a single browse request.
pub const MAX_PAGE_SIZE: u32 = 5000;

fn default_page_size() -> u32 {
    DEFAULT_PAGE_SIZE
}

fn default_true() -> bool {
    true
}

fn default_protocol() -> String {
    "http".to_string()
}

/// What kind of device is on the other side. Only used for UI purposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum DeviceType {
    Mobile,
    #[default]
    Desktop,
    Web,
    Headless,
    Server,
}

/// Optional features a peer supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Capabilities {
    pub browse: bool,
    pub download: bool,
    pub upload: bool,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            browse: true,
            download: true,
            upload: true,
        }
    }
}

/// Identity advertised by a device, both in discovery and through `/info`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub alias: String,
    pub version: String,
    #[serde(default)]
    pub device_model: Option<String>,
    #[serde(default)]
    pub device_type: DeviceType,
    pub fingerprint: String,
    pub port: u16,
    #[serde(default = "default_protocol")]
    pub protocol: String,
    #[serde(default)]
    pub capabilities: Capabilities,
}

/// UDP multicast announcement.
///
/// `announce == true` asks peers to reply with `announce == false` so the
/// sender learns about everyone without an N^2 storm on every heartbeat.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Announcement {
    pub info: DeviceInfo,
    #[serde(default = "default_true")]
    pub announce: bool,
    #[serde(default)]
    pub goodbye: bool,
}

/// How a directory entry behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
}

/// A single entry of a remote or local directory listing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    /// Virtual, always `/`-separated absolute path.
    pub path: String,
    pub kind: EntryKind,
    pub size: u64,
    /// Milliseconds since the Unix epoch, if the backend can provide it.
    #[serde(default)]
    pub modified: Option<u64>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub readonly: bool,
}

/// Request body for `POST /browse`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseRequest {
    pub path: String,
    #[serde(default)]
    pub offset: u64,
    #[serde(default = "default_page_size")]
    pub limit: u32,
}

/// Response body for `POST /browse`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseResponse {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<FileEntry>,
    /// Total number of entries in the directory, ignoring pagination.
    pub total: u64,
    pub offset: u64,
    pub limit: u32,
}

/// Response body for `PUT /upload`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadResult {
    pub written: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MkdirRequest {
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameRequest {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRequest {
    pub path: String,
}

/// Uniform error body returned by the peer API.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiErrorBody {
    pub code: String,
    pub message: String,
}

/// Errors produced while validating a virtual path.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    #[error("path is empty")]
    Empty,
    #[error("path traversal is not allowed")]
    Traversal,
    #[error("path contains invalid characters")]
    Invalid,
    #[error("path segment is too long")]
    TooLong,
}

/// Normalize a client supplied path into an absolute virtual path.
///
/// Rules:
/// * always starts with `/`;
/// * `.` and empty segments are dropped, `/a//b/` becomes `/a/b`;
/// * `..` is rejected outright (the client must navigate with `parent`);
/// * `:` and control characters are rejected to stay portable across
///   Windows / macOS / Android backends.
pub fn normalize_virtual_path(input: &str) -> Result<String, PathError> {
    if input.is_empty() {
        return Err(PathError::Empty);
    }

    let mut segments: Vec<&str> = Vec::new();
    for raw in input.split(['/', '\\']) {
        if raw.is_empty() || raw == "." {
            continue;
        }
        if raw == ".." {
            return Err(PathError::Traversal);
        }
        if raw.len() > 255 {
            return Err(PathError::TooLong);
        }
        if raw.chars().any(|c| c == ':' || c.is_control()) {
            return Err(PathError::Invalid);
        }
        segments.push(raw);
    }

    let mut out = String::with_capacity(input.len() + 1);
    out.push('/');
    out.push_str(&segments.join("/"));
    Ok(out)
}

/// Parent of an already normalized virtual path. `/` has no parent.
pub fn parent_of(path: &str) -> Option<String> {
    let norm = normalize_virtual_path(path).ok()?;
    if norm == "/" {
        return None;
    }
    let idx = norm.rfind('/')?;
    if idx == 0 {
        Some("/".to_string())
    } else {
        Some(norm[..idx].to_string())
    }
}

/// Join a child name onto a parent virtual path.
pub fn child_path(parent: &str, name: &str) -> String {
    if parent == "/" || parent.is_empty() {
        format!("/{name}")
    } else {
        format!("{parent}/{name}")
    }
}

/// Last segment of a virtual path, e.g. `/a/b.txt` -> `b.txt`.
pub fn file_name_of(path: &str) -> &str {
    match path.rsplit('/').next() {
        Some(name) if !name.is_empty() => name,
        _ => path,
    }
}

/// Best-effort MIME type for a file name. Deliberately small: the webview
/// never renders remote content, this is only used for correct downloads.
pub fn content_type_of(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("txt") | Some("log") | Some("md") => "text/plain; charset=utf-8",
        Some("json") => "application/json",
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("xml") => "application/xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        Some("zip") => "application/zip",
        Some("mp4") => "video/mp4",
        Some("mp3") => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_root_and_relative_paths() {
        assert_eq!(normalize_virtual_path("/").unwrap(), "/");
        assert_eq!(normalize_virtual_path("").unwrap_err(), PathError::Empty);
        assert_eq!(normalize_virtual_path("a/b").unwrap(), "/a/b");
        assert_eq!(normalize_virtual_path("//a//b/").unwrap(), "/a/b");
        assert_eq!(normalize_virtual_path("/a/./b").unwrap(), "/a/b");
        assert_eq!(normalize_virtual_path(r"\a\b").unwrap(), "/a/b");
    }

    #[test]
    fn rejects_traversal_and_injection() {
        assert_eq!(normalize_virtual_path("/a/../b").unwrap_err(), PathError::Traversal);
        assert_eq!(normalize_virtual_path("/a/..").unwrap_err(), PathError::Traversal);
        assert_eq!(normalize_virtual_path("/a:b").unwrap_err(), PathError::Invalid);
        assert_eq!(normalize_virtual_path("/a\0b").unwrap_err(), PathError::Invalid);
    }

    #[test]
    fn computes_parents() {
        assert_eq!(parent_of("/"), None);
        assert_eq!(parent_of("/a").as_deref(), Some("/"));
        assert_eq!(parent_of("/a/b/c").as_deref(), Some("/a/b"));
    }

    #[test]
    fn joins_children() {
        assert_eq!(child_path("/", "a"), "/a");
        assert_eq!(child_path("/a", "b"), "/a/b");
        assert_eq!(file_name_of("/a/b.txt"), "b.txt");
    }

    #[test]
    fn roundtrips_device_info_json() {
        let info = DeviceInfo {
            alias: "Test".into(),
            version: PROTOCOL_VERSION.into(),
            device_model: Some("PC".into()),
            device_type: DeviceType::Desktop,
            fingerprint: "abc".into(),
            port: DEFAULT_PORT,
            protocol: "http".into(),
            capabilities: Capabilities::default(),
        };
        let json = serde_json::to_string(&info).unwrap();
        assert!(json.contains("\"deviceType\":\"desktop\""));
        let back: DeviceInfo = serde_json::from_str(&json).unwrap();
        assert_eq!(back.alias, "Test");
    }

    #[test]
    fn parses_announcement_with_defaults() {
        let json = r#"{"info":{"alias":"a","version":"0.1","fingerprint":"f","port":53317}}"#;
        let ann: Announcement = serde_json::from_str(json).unwrap();
        assert!(ann.announce);
        assert!(!ann.goodbye);
        assert_eq!(ann.info.protocol, "http");
        assert!(ann.info.capabilities.browse);
    }
}
