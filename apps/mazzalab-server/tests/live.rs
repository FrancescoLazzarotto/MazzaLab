//! `/live` OSC changes belong to the run: the show file does not get them.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::time::Duration;

use mazzalab_core::{Cue, CueId, CueKind, WaitCue, Workspace};
use mazzalab_osc::{Arg, parse};
use mazzalab_server::ServerConfig;

const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

#[tokio::test]
async fn live_changes_are_left_out_of_the_file_and_the_autosave() {
    let dir: PathBuf = std::env::temp_dir().join(format!("mazzalab-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let show = dir.join("Live.mazzalab");

    let (id, other) = (CueId::from_u128(1), CueId::from_u128(2));
    let mut workspace = Workspace::new("Live");
    workspace.cue_lists[0].cues = vec![
        Cue::new(CueKind::Wait(WaitCue {
            duration: Duration::from_secs(5),
        }))
        .with_id(id)
        .with_number("1")
        .with_name("Saved"),
        Cue::new(CueKind::Wait(WaitCue {
            duration: Duration::from_secs(5),
        }))
        .with_id(other)
        .with_number("2"),
    ];
    let server = mazzalab_server::start(
        ServerConfig {
            show_path: Some(show.clone()),
            bind: LOCALHOST,
            osc_port: 0,
            udp_reply_port: None,
            http_port: 0,
            autosave: Some(Duration::from_millis(40)),
            announce: false,
            ..ServerConfig::default()
        },
        workspace,
        |_| Vec::new(),
    )
    .await
    .unwrap();
    let osc = |address: &str, args: &[Arg]| parse(address, args).unwrap();

    server
        .handle
        .osc(osc("/cue/1/name/live", &[Arg::String("Live".into())]))
        .await
        .unwrap();
    // The run has it, the show is not unsaved, the snapshot says so.
    let snapshot = server.handle.snapshot().await.unwrap();
    assert!(!snapshot.dirty);
    assert_eq!(snapshot.workspace.find_cue(id).unwrap().name, "Live");

    // An ordinary edit makes the show unsaved and is autosaved, without it.
    server
        .handle
        .osc(osc("/cue/2/notes", &[Arg::String("kept".into())]))
        .await
        .unwrap();
    server
        .handle
        .osc(osc("/cue/1/name/live", &[Arg::String("Live again".into())]))
        .await
        .unwrap();
    let autosave = mazzalab_project::autosave_path(&show);
    let mut found = None;
    for _ in 0..100 {
        if let Ok(saved) = mazzalab_project::load(&autosave) {
            found = Some(saved);
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let saved = found.expect("no autosave");
    let cue = saved.find_cue(id).unwrap();
    assert_eq!(cue.name, "Saved");
    assert_eq!(saved.find_cue(other).unwrap().notes, "kept");

    server.handle.save().await.unwrap();
    let file = mazzalab_project::load(&show).unwrap();
    assert_eq!(file.find_cue(id).unwrap().name, "Saved");
    assert_eq!(file.find_cue(other).unwrap().notes, "kept");
    server.stop().await;
}
