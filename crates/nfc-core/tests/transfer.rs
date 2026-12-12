//! End-to-end check: two independent cores discover each other and exchange
//! a multi-megabyte file in both directions. Downloads land in the local VFS
//! (the folder the local panel is showing), never in an external directory.

use std::time::Duration;

use nfc_core::{Core, CoreEvent};
use uuid::Uuid;

async fn wait_for_alias(core: &Core, alias: &str) -> String {
    for _ in 0..150 {
        if let Some(device) = core
            .devices()
            .await
            .into_iter()
            .find(|device| device.info.alias == alias)
        {
            return device.info.fingerprint;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("peer {alias} was not discovered");
}

#[tokio::test(flavor = "multi_thread")]
async fn transfers_between_two_cores() {
    let base = std::env::temp_dir().join(format!("nfc-e2e-{}", Uuid::new_v4()));
    let a_share = base.join("share-a");
    let b_share = base.join("share-b");
    std::fs::create_dir_all(&a_share).unwrap();
    std::fs::create_dir_all(&b_share).unwrap();

    let a = Core::new(base.join("a")).unwrap();
    let b = Core::new(base.join("b")).unwrap();
    a.set_share(a_share.clone(), true).await.unwrap();
    b.set_share(b_share.clone(), true).await.unwrap();
    a.set_alias("E2E-A".into()).await.unwrap();
    b.set_alias("E2E-B".into()).await.unwrap();

    let payload = vec![0x5Au8; 5 * 1024 * 1024];
    std::fs::write(b_share.join("big.bin"), &payload).unwrap();
    std::fs::write(a_share.join("up.bin"), &payload).unwrap();

    a.start().await.unwrap();
    b.start().await.unwrap();

    let b_fp = wait_for_alias(&a, "E2E-B").await;
    let mut events = a.subscribe();

    // Download B -> A, into the root of A's local VFS.
    let dest = tokio::time::timeout(
        Duration::from_secs(30),
        a.download(&b_fp, "/big.bin", "/"),
    )
    .await
    .expect("download hung")
    .expect("download failed");
    assert_eq!(dest, "/big.bin");
    assert_eq!(std::fs::read(a_share.join("big.bin")).unwrap(), payload);

    // Copying the same file again must not overwrite the first copy.
    let second = tokio::time::timeout(
        Duration::from_secs(30),
        a.download(&b_fp, "/big.bin", "/"),
    )
    .await
    .expect("second download hung")
    .expect("second download failed");
    assert_eq!(second, "/big (1).bin");
    assert!(a_share.join("big (1).bin").exists());

    // And into a nested folder of the local VFS.
    std::fs::create_dir(a_share.join("incoming")).unwrap();
    let nested = tokio::time::timeout(
        Duration::from_secs(30),
        a.download(&b_fp, "/big.bin", "/incoming"),
    )
    .await
    .expect("nested download hung")
    .expect("nested download failed");
    assert_eq!(nested, "/incoming/big.bin");
    assert_eq!(
        std::fs::read(a_share.join("incoming").join("big.bin")).unwrap(),
        payload
    );

    let mut done_download = false;
    while let Ok(Ok(event)) = tokio::time::timeout(Duration::from_millis(500), events.recv()).await {
        if matches!(event, CoreEvent::TransferDone { .. }) {
            done_download = true;
        }
    }
    assert!(done_download, "no download completion event");

    // Upload A -> B.
    tokio::time::timeout(Duration::from_secs(30), a.upload(&b_fp, "/up.bin", "/"))
        .await
        .expect("upload hung")
        .expect("upload failed");
    assert_eq!(std::fs::read(b_share.join("up.bin")).unwrap(), payload);

    a.stop().await;
    b.stop().await;
    let _ = std::fs::remove_dir_all(&base);
}

/// `allowWrites = false` must block peers, not the local panel: the desktop
/// still saves a downloaded file into its own shared folder.
#[tokio::test(flavor = "multi_thread")]
async fn read_only_peer_still_copies_into_its_panel() {
    let base = std::env::temp_dir().join(format!("nfc-e2e-ro-{}", Uuid::new_v4()));
    let a_share = base.join("share-a");
    let b_share = base.join("share-b");
    std::fs::create_dir_all(&a_share).unwrap();
    std::fs::create_dir_all(&b_share).unwrap();

    let a = Core::new(base.join("a")).unwrap();
    let b = Core::new(base.join("b")).unwrap();
    a.set_share(a_share.clone(), false).await.unwrap();
    b.set_share(b_share.clone(), true).await.unwrap();
    a.set_alias("E2E-RO-A".into()).await.unwrap();
    b.set_alias("E2E-RO-B".into()).await.unwrap();

    let payload = vec![0x11u8; 64 * 1024];
    std::fs::write(b_share.join("payload.bin"), &payload).unwrap();
    std::fs::write(b_share.join("from-b.bin"), b"x").unwrap();

    a.start().await.unwrap();
    b.start().await.unwrap();

    let a_fp = wait_for_alias(&b, "E2E-RO-A").await;
    let b_fp = wait_for_alias(&a, "E2E-RO-B").await;

    // The read-only core can still copy into its own panel folder.
    let dest = tokio::time::timeout(
        Duration::from_secs(30),
        a.download(&b_fp, "/payload.bin", "/"),
    )
    .await
    .expect("download hung")
    .expect("local download into own share must work");
    assert_eq!(dest, "/payload.bin");
    assert_eq!(std::fs::read(a_share.join("payload.bin")).unwrap(), payload);

    // But a peer must be refused.
    let err = b
        .upload(&a_fp, "/from-b.bin", "/")
        .await
        .expect_err("peer upload into a read-only share must fail");
    assert!(
        err.to_string().contains("403"),
        "expected 403, got: {err}"
    );
    assert!(!a_share.join("from-b.bin").exists());

    a.stop().await;
    b.stop().await;
    let _ = std::fs::remove_dir_all(&base);
}
