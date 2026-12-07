//! A hot backup fetches the main server's media files.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::time::Duration;

use mazzalab_core::{AudioCue, Cue, CueKind, CueList, Workspace};
use mazzalab_server::ServerConfig;

const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

fn config() -> ServerConfig {
    ServerConfig {
        bind: LOCALHOST,
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        autosave: None,
        announce: false,
        record_inputs: false,
        ..ServerConfig::default()
    }
}

fn audio(file: &str) -> Cue {
    Cue::new(CueKind::Audio(AudioCue {
        file: Some(PathBuf::from(file)),
        ..AudioCue::default()
    }))
}

#[tokio::test]
async fn a_backup_fetches_the_media_the_show_names() {
    let root = std::env::temp_dir().join(format!("mazzalab-follow-media-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (main_dir, backup_dir) = (root.join("main"), root.join("backup"));
    std::fs::create_dir_all(main_dir.join("media")).unwrap();
    let bytes: Vec<u8> = (0..200_000_u32).map(|n| (n % 251) as u8).collect();
    std::fs::write(main_dir.join("media/tone.wav"), &bytes).unwrap();
    // A file beside the backup's folder that a hostile show might name.
    std::fs::write(main_dir.join("secret.wav"), b"secret").unwrap();

    let mut workspace = Workspace::new("With media");
    workspace.cue_lists =
        vec![CueList::new("Main").with_cues(vec![audio("media/tone.wav"), audio("../secret.wav")])];
    let main = mazzalab_server::start(
        ServerConfig {
            show_path: Some(main_dir.join("Show.mazzalab")),
            ..config()
        },
        workspace,
        |_| Vec::new(),
    )
    .await
    .unwrap();
    let backup = mazzalab_server::start(
        ServerConfig {
            follow: Some(format!("http://{}", main.http)),
            follow_media: Some(backup_dir.clone()),
            ..config()
        },
        Workspace::new("Backup's own"),
        |_| Vec::new(),
    )
    .await
    .unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let fetched = backup_dir.join("media/tone.wav");
    while std::fs::read(&fetched).ok().as_deref() != Some(bytes.as_slice()) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the backup never fetched the file"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Nothing is written above the folder, and no half file stays.
    assert!(!root.join("secret.wav").exists());
    assert!(!backup_dir.join("secret.wav").exists());
    assert!(!backup_dir.join("media/tone.wav.part").exists());

    backup.shutdown();
    main.stop().await;
    let _ = std::fs::remove_dir_all(root);
}
