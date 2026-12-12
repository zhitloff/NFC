//! Read-only view over another backend.
//!
//! The desktop panel must be able to write into its own shared folder even
//! when the peer server is configured to refuse writes (`allow_writes = false`).
//! The core keeps one writable backend and hands the server a [`ReadOnlyVfs`]
//! wrapper in that case, instead of swapping the local panel to a read-only
//! backend as a side effect.

use std::sync::Arc;

use async_trait::async_trait;
use nfc_protocol::{BrowseResponse, FileEntry};

use crate::{ReadHandle, RootEntry, Vfs, VfsError};

pub struct ReadOnlyVfs {
    inner: Arc<dyn Vfs>,
}

impl ReadOnlyVfs {
    pub fn new(inner: Arc<dyn Vfs>) -> Self {
        Self { inner }
    }
}

#[async_trait]
impl Vfs for ReadOnlyVfs {
    fn roots(&self) -> Vec<RootEntry> {
        self.inner
            .roots()
            .into_iter()
            .map(|mut root| {
                root.writable = false;
                root
            })
            .collect()
    }

    async fn browse(
        &self,
        path: &str,
        offset: u64,
        limit: u32,
    ) -> Result<BrowseResponse, VfsError> {
        self.inner.browse(path, offset, limit).await
    }

    async fn metadata(&self, path: &str) -> Result<FileEntry, VfsError> {
        self.inner.metadata(path).await
    }

    async fn open_read(&self, path: &str) -> Result<ReadHandle, VfsError> {
        self.inner.open_read(path).await
    }

    async fn open_write(&self, _path: &str, _offset: u64) -> Result<crate::WriteHandle, VfsError> {
        Err(VfsError::PermissionDenied)
    }

    async fn create_dir(&self, _path: &str) -> Result<(), VfsError> {
        Err(VfsError::PermissionDenied)
    }

    async fn rename(&self, _from: &str, _to: &str) -> Result<(), VfsError> {
        Err(VfsError::PermissionDenied)
    }

    async fn remove(&self, _path: &str) -> Result<(), VfsError> {
        Err(VfsError::PermissionDenied)
    }
}
