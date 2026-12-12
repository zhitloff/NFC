//! HTTP client for talking to a peer's [`nfc_server`] endpoint.

use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures_util::stream::try_unfold;
use futures_util::StreamExt;
use nfc_protocol::{
    BrowseRequest, BrowseResponse, DeleteRequest, DeviceInfo, FileEntry, MkdirRequest,
    RenameRequest, UploadResult, API_PREFIX,
};
use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Progress callback: `(done, total)`. Must be cheap and non-blocking.
pub type ProgressFn = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// How long a transfer may go without receiving a single byte before it is
/// considered dead. Without this a silently dropped link leaves the UI stuck
/// on a progress bar forever, with the invoke never resolving.
const STALL_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("peer stopped sending data")]
    Stalled,
    #[error("peer returned {status}: {message}")]
    Api {
        status: StatusCode,
        message: String,
    },
}

/// A client bound to one peer address.
#[derive(Clone)]
pub struct PeerClient {
    base: String,
    http: reqwest::Client,
}

impl PeerClient {
    pub fn new(addr: IpAddr, port: u16) -> Self {
        let base = format!("http://{}", SocketAddr::new(addr, port));
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(4))
            // Peers are addressed directly on the LAN; a corporate HTTP proxy
            // from the environment must never intercept these requests.
            .no_proxy()
            .user_agent(concat!("network-file-commander/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { base, http }
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    fn url(&self, route: &str) -> String {
        format!("{}{}{}", self.base, API_PREFIX, route)
    }

    pub async fn info(&self) -> Result<DeviceInfo, ClientError> {
        let response = self.http.get(self.url("/info")).send().await?;
        into_json(response).await
    }

    /// Announce ourselves to the peer; it answers with its own info.
    pub async fn register(&self, me: &DeviceInfo) -> Result<DeviceInfo, ClientError> {
        let response = self
            .http
            .post(self.url("/register"))
            .json(me)
            .send()
            .await?;
        into_json(response).await
    }

    pub async fn browse(
        &self,
        path: &str,
        offset: u64,
        limit: u32,
    ) -> Result<BrowseResponse, ClientError> {
        let request = BrowseRequest {
            path: path.to_string(),
            offset,
            limit,
        };
        let response = self
            .http
            .post(self.url("/browse"))
            .json(&request)
            .send()
            .await?;
        into_json(response).await
    }

    pub async fn metadata(&self, path: &str) -> Result<FileEntry, ClientError> {
        let response = self
            .http
            .get(self.url("/stat"))
            .query(&[("path", path)])
            .send()
            .await?;
        into_json(response).await
    }

    pub async fn create_dir(&self, path: &str) -> Result<(), ClientError> {
        let response = self
            .http
            .post(self.url("/mkdir"))
            .json(&MkdirRequest {
                path: path.to_string(),
            })
            .send()
            .await?;
        ensure_ok(response).await?;
        Ok(())
    }

    pub async fn rename(&self, from: &str, to: &str) -> Result<(), ClientError> {
        let response = self
            .http
            .post(self.url("/rename"))
            .json(&RenameRequest {
                from: from.to_string(),
                to: to.to_string(),
            })
            .send()
            .await?;
        ensure_ok(response).await?;
        Ok(())
    }

    pub async fn delete(&self, path: &str) -> Result<(), ClientError> {
        let response = self
            .http
            .post(self.url("/delete"))
            .json(&DeleteRequest {
                path: path.to_string(),
            })
            .send()
            .await?;
        ensure_ok(response).await?;
        Ok(())
    }

    /// Stream a remote file into `dest`.
    pub async fn download(
        &self,
        remote_path: &str,
        dest: &Path,
        progress: Option<ProgressFn>,
    ) -> Result<u64, ClientError> {
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let file = tokio::fs::File::create(dest).await?;
        self.download_to(remote_path, file, progress).await
    }

    /// Stream a remote file into any async writer. The core uses this to copy
    /// into a [`nfc_vfs::Vfs`] instead of a raw path.
    pub async fn download_to<W>(
        &self,
        remote_path: &str,
        mut writer: W,
        progress: Option<ProgressFn>,
    ) -> Result<u64, ClientError>
    where
        W: tokio::io::AsyncWrite + Send + Unpin,
    {
        let response = self
            .http
            .get(self.url("/download"))
            .query(&[("path", remote_path)])
            .send()
            .await?;
        let response = ensure_ok(response).await?;
        let total = response.content_length().unwrap_or(0);

        let mut stream = response.bytes_stream();
        let mut done = 0u64;
        loop {
            let next = match tokio::time::timeout(STALL_TIMEOUT, stream.next()).await {
                Ok(next) => next,
                Err(_) => return Err(ClientError::Stalled),
            };
            let Some(chunk) = next else { break };
            let chunk = chunk?;
            writer.write_all(&chunk).await?;
            done += chunk.len() as u64;
            if let Some(cb) = &progress {
                cb(done, total);
            }
        }
        writer.flush().await?;
        Ok(done)
    }

    /// Stream a local file to `remote_path`. Returns the number of bytes sent.
    pub async fn upload(
        &self,
        local: &Path,
        remote_path: &str,
        progress: Option<ProgressFn>,
    ) -> Result<u64, ClientError> {
        let file = tokio::fs::File::open(local).await?;
        let total = file.metadata().await?.len();
        self.upload_reader(file, total, remote_path, progress).await
    }

    /// Stream any async reader to `remote_path`. This is what the core uses so
    /// the source can be any [`nfc_vfs::Vfs`] backend, not just a local path.
    pub async fn upload_reader<R>(
        &self,
        reader: R,
        size: u64,
        remote_path: &str,
        progress: Option<ProgressFn>,
    ) -> Result<u64, ClientError>
    where
        R: tokio::io::AsyncRead + Send + Unpin + 'static,
    {
        let total = size;

        let stream = try_unfold((reader, 0u64), move |(mut reader, sent)| {
            let progress = progress.clone();
            async move {
                let mut buffer = vec![0u8; 64 * 1024];
                let read = reader.read(&mut buffer).await?;
                if read == 0 {
                    return Ok::<_, std::io::Error>(None);
                }
                buffer.truncate(read);
                let sent = sent + read as u64;
                if let Some(cb) = &progress {
                    cb(sent, total);
                }
                Ok(Some((Bytes::from(buffer), (reader, sent))))
            }
        });

        let response = self
            .http
            .put(self.url("/upload"))
            .query(&[("path", remote_path)])
            .body(reqwest::Body::wrap_stream(stream))
            .send()
            .await?;
        let result: UploadResult = into_json(response).await?;
        Ok(result.written)
    }
}

async fn ensure_ok(response: reqwest::Response) -> Result<reqwest::Response, ClientError> {
    if response.status().is_success() {
        return Ok(response);
    }
    let status = response.status();
    let message = response.text().await.unwrap_or_default();
    Err(ClientError::Api { status, message })
}

async fn into_json<T: DeserializeOwned>(
    response: reqwest::Response,
) -> Result<T, ClientError> {
    let response = ensure_ok(response).await?;
    Ok(response.json::<T>().await?)
}
