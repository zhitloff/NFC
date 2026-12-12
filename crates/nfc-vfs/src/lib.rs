//! Virtual filesystem abstraction.
//!
//! Everything the server exposes goes through [`Vfs`]. Desktop uses
//! [`LocalVfs`] over the OS filesystem; Android will provide a SAF backed
//! implementation and iOS a security-scoped bookmark implementation, without
//! touching the protocol or the server.

use async_trait::async_trait;
use nfc_protocol::{BrowseResponse, FileEntry, PathError};
use tokio::io::{AsyncRead, AsyncSeek, AsyncWrite};

mod local;
mod readonly;

pub use local::LocalVfs;
pub use readonly::ReadOnlyVfs;

/// Read handle that can also seek, which the server needs for `Range`.
///
/// A trait object cannot combine two non-auto traits (`dyn AsyncRead + AsyncSeek`
/// is rejected), so the bounds are folded into one helper trait.
pub trait ReadSeek: AsyncRead + AsyncSeek + Send + Unpin {}
impl<T: AsyncRead + AsyncSeek + Send + Unpin> ReadSeek for T {}

/// A read/seek handle. `Unpin` is required so it can be streamed.
pub type ReadHandle = Box<dyn ReadSeek>;
pub type WriteHandle = Box<dyn AsyncWrite + Send + Unpin>;

/// A mount point shown in the UI (drive, share, or platform folder).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RootEntry {
    pub name: String,
    pub path: String,
    pub writable: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum VfsError {
    #[error("not found")]
    NotFound,
    #[error("permission denied")]
    PermissionDenied,
    #[error("not a directory")]
    NotADirectory,
    #[error("already exists")]
    AlreadyExists,
    #[error("invalid path: {0}")]
    InvalidPath(String),
    #[error("unsupported operation: {0}")]
    Unsupported(&'static str),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

impl From<PathError> for VfsError {
    fn from(err: PathError) -> Self {
        VfsError::InvalidPath(err.to_string())
    }
}

/// Filesystem backend exposed to peers.
///
/// All paths are virtual and normalized by the server before they reach the
/// backend, but implementations must validate them again: never trust a
/// remote peer.
#[async_trait]
pub trait Vfs: Send + Sync + 'static {
    /// Mount points this backend provides.
    fn roots(&self) -> Vec<RootEntry>;

    /// List a directory. `offset`/`limit` are pagination over the sorted
    /// (directories first) entry list.
    async fn browse(
        &self,
        path: &str,
        offset: u64,
        limit: u32,
    ) -> Result<BrowseResponse, VfsError>;

    /// Metadata for a single entry.
    async fn metadata(&self, path: &str) -> Result<FileEntry, VfsError>;

    /// Open a file for streaming reads.
    async fn open_read(&self, path: &str) -> Result<ReadHandle, VfsError>;

    /// Open a file for writing. `offset == 0` truncates/creates, a larger
    /// offset resumes an interrupted upload.
    async fn open_write(&self, path: &str, offset: u64) -> Result<WriteHandle, VfsError>;

    /// Create a directory (parent must exist).
    async fn create_dir(&self, path: &str) -> Result<(), VfsError>;

    /// Rename/move within the backend.
    async fn rename(&self, from: &str, to: &str) -> Result<(), VfsError>;

    /// Delete a file, or an empty directory.
    async fn remove(&self, path: &str) -> Result<(), VfsError>;
}
