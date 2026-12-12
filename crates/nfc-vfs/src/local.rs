//! Local (desktop) filesystem backend rooted at a single directory.

use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use async_trait::async_trait;
use nfc_protocol::{
    child_path, file_name_of, normalize_virtual_path, parent_of, BrowseResponse, EntryKind,
    FileEntry, MAX_PAGE_SIZE,
};
use tokio::io::AsyncSeekExt;

use crate::{ReadHandle, RootEntry, Vfs, VfsError, WriteHandle};

/// A backend that maps virtual paths under a single real directory.
pub struct LocalVfs {
    root: PathBuf,
    canonical_root: PathBuf,
    writable: bool,
}

impl LocalVfs {
    /// Create a writable backend, creating the root directory if needed.
    pub fn new(root: impl AsRef<Path>) -> io::Result<Self> {
        Self::build(root.as_ref(), true)
    }

    /// Create a read-only backend.
    pub fn read_only(root: impl AsRef<Path>) -> io::Result<Self> {
        Self::build(root.as_ref(), false)
    }

    fn build(root: &Path, writable: bool) -> io::Result<Self> {
        std::fs::create_dir_all(root)?;
        let canonical_root = root.canonicalize()?;
        Ok(Self {
            root: canonical_root.clone(),
            canonical_root,
            writable,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn ensure_writable(&self) -> Result<(), VfsError> {
        if self.writable {
            Ok(())
        } else {
            Err(VfsError::PermissionDenied)
        }
    }

    fn join(&self, normalized: &str) -> PathBuf {
        let rel = normalized.trim_start_matches('/');
        if rel.is_empty() {
            self.root.clone()
        } else {
            self.root.join(rel)
        }
    }

    fn ensure_inside(&self, path: &Path) -> Result<(), VfsError> {
        if path.starts_with(&self.canonical_root) {
            Ok(())
        } else {
            Err(VfsError::PermissionDenied)
        }
    }

    /// Resolve a path that must already exist, following symlinks, and make
    /// sure the result did not escape the root.
    fn resolve_existing(&self, virtual_path: &str) -> Result<PathBuf, VfsError> {
        let norm = normalize_virtual_path(virtual_path)?;
        let joined = self.join(&norm);
        let canonical = joined.canonicalize().map_err(map_io)?;
        self.ensure_inside(&canonical)?;
        Ok(canonical)
    }

    /// Resolve the parent of a path that may not exist yet.
    fn resolve_parent(&self, virtual_path: &str) -> Result<(PathBuf, String), VfsError> {
        let norm = normalize_virtual_path(virtual_path)?;
        let parent = parent_of(&norm).ok_or(VfsError::PermissionDenied)?;
        let name = file_name_of(&norm).to_string();
        if name.is_empty() || name == "/" {
            return Err(VfsError::InvalidPath("empty file name".into()));
        }
        let parent = self.resolve_existing(&parent)?;
        Ok((parent, name))
    }
}

fn map_io(err: io::Error) -> VfsError {
    use io::ErrorKind::*;
    match err.kind() {
        NotFound => VfsError::NotFound,
        PermissionDenied => VfsError::PermissionDenied,
        AlreadyExists => VfsError::AlreadyExists,
        NotADirectory => VfsError::NotADirectory,
        _ => VfsError::Io(err),
    }
}

fn modified_ms(metadata: &std::fs::Metadata) -> Option<u64> {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
}

#[cfg(windows)]
fn is_hidden(name: &str, metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    name.starts_with('.') || (metadata.file_attributes() & 0x2) != 0
}

#[cfg(not(windows))]
fn is_hidden(name: &str, _metadata: &std::fs::Metadata) -> bool {
    name.starts_with('.')
}

fn entry_from_metadata(
    name: &str,
    virtual_path: &str,
    kind: EntryKind,
    metadata: &std::fs::Metadata,
) -> FileEntry {
    FileEntry {
        name: name.to_string(),
        path: virtual_path.to_string(),
        kind,
        size: if kind == EntryKind::Directory {
            0
        } else {
            metadata.len()
        },
        modified: modified_ms(metadata),
        hidden: is_hidden(name, metadata),
        readonly: metadata.permissions().readonly(),
    }
}

#[async_trait]
impl Vfs for LocalVfs {
    fn roots(&self) -> Vec<RootEntry> {
        vec![RootEntry {
            name: self
                .root
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| self.root.display().to_string()),
            path: "/".to_string(),
            writable: self.writable,
        }]
    }

    async fn browse(
        &self,
        path: &str,
        offset: u64,
        limit: u32,
    ) -> Result<BrowseResponse, VfsError> {
        let norm = normalize_virtual_path(path)?;
        let dir = self.resolve_existing(&norm)?;
        let meta = tokio::fs::metadata(&dir).await.map_err(map_io)?;
        if !meta.is_dir() {
            return Err(VfsError::NotADirectory);
        }

        let mut entries: Vec<FileEntry> = Vec::new();
        let mut reader = tokio::fs::read_dir(&dir).await.map_err(map_io)?;
        while let Some(entry) = reader.next_entry().await.map_err(map_io)? {
            let name = entry.file_name().to_string_lossy().to_string();
            let file_type = entry.file_type().await.map_err(map_io)?;
            let metadata = entry.metadata().await;
            let kind = if file_type.is_symlink() {
                EntryKind::Symlink
            } else if file_type.is_dir() {
                EntryKind::Directory
            } else {
                EntryKind::File
            };
            // Broken symlinks have no metadata; still show them.
            let metadata = match metadata {
                Ok(md) => md,
                Err(_) => continue,
            };
            let child = child_path(&norm, &name);
            entries.push(entry_from_metadata(&name, &child, kind, &metadata));
        }

        entries.sort_by(|a, b| {
            let a_dir = a.kind == EntryKind::Directory;
            let b_dir = b.kind == EntryKind::Directory;
            b_dir
                .cmp(&a_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.name.cmp(&b.name))
        });

        let total = entries.len() as u64;
        let limit = limit.clamp(1, MAX_PAGE_SIZE) as usize;
        let start = (offset as usize).min(entries.len());
        let end = (start + limit).min(entries.len());
        let page = entries.split_off(start);
        let page = page.into_iter().take(end - start).collect();

        Ok(BrowseResponse {
            path: norm,
            parent: parent_of(path),
            entries: page,
            total,
            offset,
            limit: limit as u32,
        })
    }

    async fn metadata(&self, path: &str) -> Result<FileEntry, VfsError> {
        let norm = normalize_virtual_path(path)?;
        let target = self.resolve_existing(&norm)?;
        let metadata = tokio::fs::symlink_metadata(&target).await.map_err(map_io)?;
        let file_type = metadata.file_type();
        let kind = if file_type.is_symlink() {
            EntryKind::Symlink
        } else if file_type.is_dir() {
            EntryKind::Directory
        } else {
            EntryKind::File
        };
        let name = file_name_of(&norm).to_string();
        Ok(entry_from_metadata(&name, &norm, kind, &metadata))
    }

    async fn open_read(&self, path: &str) -> Result<ReadHandle, VfsError> {
        let target = self.resolve_existing(path)?;
        let file = tokio::fs::File::open(&target).await.map_err(map_io)?;
        Ok(Box::new(file))
    }

    async fn open_write(&self, path: &str, offset: u64) -> Result<WriteHandle, VfsError> {
        self.ensure_writable()?;
        let (parent, name) = self.resolve_parent(path)?;
        let target = parent.join(&name);

        if offset == 0 {
            let file = tokio::fs::File::create(&target).await.map_err(map_io)?;
            return Ok(Box::new(file));
        }

        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .open(&target)
            .await
            .map_err(map_io)?;
        file.seek(std::io::SeekFrom::Start(offset))
            .await
            .map_err(map_io)?;
        Ok(Box::new(file))
    }

    async fn create_dir(&self, path: &str) -> Result<(), VfsError> {
        self.ensure_writable()?;
        let (parent, name) = self.resolve_parent(path)?;
        tokio::fs::create_dir(parent.join(name))
            .await
            .map_err(map_io)
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), VfsError> {
        self.ensure_writable()?;
        let source = self.resolve_existing(from)?;
        let (parent, name) = self.resolve_parent(to)?;
        let target = parent.join(name);
        if target.exists() {
            return Err(VfsError::AlreadyExists);
        }
        tokio::fs::rename(source, target).await.map_err(map_io)
    }

    async fn remove(&self, path: &str) -> Result<(), VfsError> {
        self.ensure_writable()?;
        let target = self.resolve_existing(path)?;
        if target == self.canonical_root {
            return Err(VfsError::PermissionDenied);
        }
        let metadata = tokio::fs::symlink_metadata(&target).await.map_err(map_io)?;
        if metadata.is_dir() {
            tokio::fs::remove_dir(&target).await.map_err(map_io)
        } else {
            tokio::fs::remove_file(&target).await.map_err(map_io)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nfc-vfs-test-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn browses_and_pages() {
        let root = temp_root("browse");
        std::fs::write(root.join("b.txt"), b"hello").unwrap();
        std::fs::create_dir(root.join("adir")).unwrap();
        std::fs::write(root.join("a.txt"), b"x").unwrap();

        let vfs = LocalVfs::new(&root).unwrap();
        let page = vfs.browse("/", 0, 10).await.unwrap();
        assert_eq!(page.total, 3);
        assert_eq!(page.entries[0].kind, EntryKind::Directory);
        assert_eq!(page.entries[1].name, "a.txt");
        assert_eq!(page.entries[2].name, "b.txt");

        let page = vfs.browse("/", 1, 1).await.unwrap();
        assert_eq!(page.total, 3);
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.entries[0].name, "a.txt");
    }

    #[tokio::test]
    async fn rejects_traversal() {
        let root = temp_root("traversal");
        let vfs = LocalVfs::new(&root).unwrap();
        assert!(matches!(
            vfs.browse("/../", 0, 10).await,
            Err(VfsError::InvalidPath(_))
        ));
    }

    #[tokio::test]
    async fn writes_and_reads_files() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let root = temp_root("write");
        let vfs = LocalVfs::new(&root).unwrap();

        let mut writer = vfs.open_write("/hello.txt", 0).await.unwrap();
        writer.write_all(b"hello world").await.unwrap();
        writer.flush().await.unwrap();
        drop(writer);

        let mut reader = vfs.open_read("/hello.txt").await.unwrap();
        let mut buf = String::new();
        reader.read_to_string(&mut buf).await.unwrap();
        assert_eq!(buf, "hello world");

        vfs.create_dir("/sub").await.unwrap();
        vfs.rename("/hello.txt", "/sub/hi.txt").await.unwrap();
        assert!(vfs.metadata("/sub/hi.txt").await.is_ok());

        vfs.remove("/sub/hi.txt").await.unwrap();
        vfs.remove("/sub").await.unwrap();
        assert!(matches!(
            vfs.metadata("/sub").await,
            Err(VfsError::NotFound)
        ));
    }

    #[tokio::test]
    async fn read_only_blocks_writes() {
        let root = temp_root("readonly");
        let vfs = LocalVfs::read_only(&root).unwrap();
        assert!(matches!(
            vfs.open_write("/x.txt", 0).await,
            Err(VfsError::PermissionDenied)
        ));
    }
}
