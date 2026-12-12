//! End-to-end check: a real HTTP server on localhost, driven by the real
//! client, over a real temporary directory.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;

use nfc_client::PeerClient;
use nfc_protocol::{Capabilities, DeviceInfo, DeviceType, EntryKind, PROTOCOL_VERSION};
use nfc_server::Server;
use nfc_vfs::LocalVfs;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nfc-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn device_info(port: u16) -> DeviceInfo {
    DeviceInfo {
        alias: "test".into(),
        version: PROTOCOL_VERSION.into(),
        device_model: None,
        device_type: DeviceType::Headless,
        fingerprint: "test-fingerprint".into(),
        port,
        protocol: "http".into(),
        capabilities: Capabilities::default(),
    }
}

#[tokio::test]
async fn browses_downloads_and_uploads() {
    let root = temp_dir("roundtrip");
    std::fs::write(root.join("hello.txt"), b"hello world").unwrap();
    std::fs::create_dir(root.join("sub")).unwrap();

    let vfs = Arc::new(LocalVfs::new(&root).unwrap());
    let server = Server::start_on(vfs, device_info(0), 0, Ipv4Addr::LOCALHOST)
        .await
        .unwrap();
    let port = server.addr.port();

    let client = PeerClient::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);

    let info = client.info().await.unwrap();
    assert_eq!(info.alias, "test");
    assert_eq!(info.port, port);

    let listing = client.browse("/", 0, 10).await.unwrap();
    assert_eq!(listing.total, 2);
    assert_eq!(listing.entries[0].kind, EntryKind::Directory);

    let stat = client.metadata("/hello.txt").await.unwrap();
    assert_eq!(stat.size, 11);
    assert_eq!(stat.name, "hello.txt");

    let download_dir = temp_dir("download");
    let destination = download_dir.join("copy.txt");
    let written = client.download("/hello.txt", &destination, None).await.unwrap();
    assert_eq!(written, 11);
    assert_eq!(std::fs::read(&destination).unwrap(), b"hello world");

    let upload_source = download_dir.join("upload.txt");
    std::fs::write(&upload_source, b"from the client").unwrap();
    client.upload(&upload_source, "/uploaded.txt", None).await.unwrap();
    assert_eq!(std::fs::read(root.join("uploaded.txt")).unwrap(), b"from the client");

    client.create_dir("/created").await.unwrap();
    assert!(root.join("created").is_dir());

    client.rename("/uploaded.txt", "/created/moved.txt").await.unwrap();
    assert!(root.join("created/moved.txt").is_file());

    client.delete("/created/moved.txt").await.unwrap();
    client.delete("/created").await.unwrap();
    assert!(!root.join("created").exists());

    server.stop().await;
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&download_dir);
}

#[tokio::test]
async fn refuses_to_escape_the_root() {
    let root = temp_dir("escape");
    let vfs = Arc::new(LocalVfs::new(&root).unwrap());
    let server = Server::start_on(vfs, device_info(0), 0, Ipv4Addr::LOCALHOST)
        .await
        .unwrap();
    let port = server.addr.port();
    let client = PeerClient::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);

    let result = client.browse("/../../", 0, 10).await;
    assert!(result.is_err());

    server.stop().await;
    let _ = std::fs::remove_dir_all(&root);
}
