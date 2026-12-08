//! MIDI File cues: their length is read from the file, and a cue that cannot
//! play says why.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use mazzalab_core::{Cue, CueId, CueKind, CueList, MidiFileCue, Workspace};
use mazzalab_server::{MidiBackend, NoticeLevel, Output, ServerConfig, Update};
use mazzalab_show::Command;
use tokio::time::timeout;

const LIST: CueId = CueId::from_u128(1000);
const CUE: CueId = CueId::from_u128(1);

/// A format 0 file, 96 ticks to a beat at 120 bpm, whose track ends four
/// beats in (a beat after the note off, and then three more): two seconds.
fn two_seconds() -> Vec<u8> {
    let track = [
        0x00, 0x90, 60, 100, // note on
        0x60, 0x80, 60, 0, // note off a beat later
        0x82, 0x20, 0xFF, 0x2F, 0x00, // end of track 288 ticks on
    ];
    let mut bytes = b"MThd".to_vec();
    bytes.extend_from_slice(&6_u32.to_be_bytes());
    bytes.extend_from_slice(&[0, 0, 0, 1, 0, 96]);
    bytes.extend_from_slice(b"MTrk");
    bytes.extend_from_slice(&(track.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&track);
    bytes
}

async fn start(dir: &std::path::Path, file: &str, backend: bool) -> mazzalab_server::RunningServer {
    let mut workspace = Workspace::new("MIDI files");
    workspace.cue_lists = vec![CueList::new("Main").with_id(LIST).with_cues(
        vec![Cue::new(CueKind::MidiFile(MidiFileCue {
                file: Some(file.into()),
                patch: None,
                rate: 1.0,
                media_duration: None,
            }))
            .with_id(CUE)
            .with_number("1")],
    )];
    let config = ServerConfig {
        show_path: Some(dir.join("show.mazzalab")),
        bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        announce: false,
        ..ServerConfig::default()
    };
    let base = dir.to_path_buf();
    mazzalab_server::start(config, workspace, move |completion| {
        if backend {
            vec![Box::new(MidiBackend::new(completion).with_base_dir(&base)) as Box<dyn Output>]
        } else {
            Vec::new()
        }
    })
    .await
    .unwrap()
}

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mazzalab-midifile-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn the_length_of_the_file_becomes_the_length_of_the_cue() {
    let dir = folder("length");
    std::fs::write(dir.join("tune.mid"), two_seconds()).unwrap();
    let server = start(&dir, "tune.mid", false).await;
    let mut length = None;
    for _ in 0..100 {
        let snapshot = server.handle.snapshot().await.unwrap();
        if let Some(CueKind::MidiFile(midi)) =
            snapshot.workspace.find_cue(CUE).map(|cue| cue.kind.clone())
            && let Some(found) = midi.media_duration
        {
            length = Some(found);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let length = length.expect("the length was never read");
    assert!((length.as_secs_f64() - 2.0).abs() < 0.001, "{length:?}");
    server.stop().await;
}

#[tokio::test]
async fn a_cue_that_cannot_play_its_file_says_why() {
    let dir = folder("problems");
    std::fs::write(dir.join("not-midi.mid"), b"this is not a MIDI file").unwrap();
    let server = start(&dir, "not-midi.mid", true).await;
    let mut updates = server.handle.subscribe();
    server
        .handle
        .execute(Command::Go { list: None })
        .await
        .unwrap();
    // No MIDI patch comes first: the show has none.
    let notice = timeout(Duration::from_secs(60), async {
        loop {
            if let Update::Notice(notice) = updates.recv().await.unwrap() {
                break notice;
            }
        }
    })
    .await
    .expect("no notice");
    assert_eq!(notice.level, NoticeLevel::Warning);
    assert!(
        notice.message.contains("no MIDI patch"),
        "{}",
        notice.message
    );
    server.stop().await;
}
