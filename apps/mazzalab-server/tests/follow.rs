//! A hot backup follows the main server and takes over when it goes silent.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use mazzalab_core::{Cue, CueKind, CueList, WaitCue, Workspace};
use mazzalab_server::{RunningServer, ServerConfig};
use mazzalab_show::Command;

const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

fn config(follow: Option<String>) -> ServerConfig {
    ServerConfig {
        bind: LOCALHOST,
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        autosave: None,
        announce: false,
        record_inputs: false,
        follow,
        ..ServerConfig::default()
    }
}

fn show() -> Workspace {
    let wait = |number: &str, seconds: u64| {
        Cue::new(CueKind::Wait(WaitCue {
            duration: Duration::from_secs(seconds),
        }))
        .with_number(number)
    };
    let mut workspace = Workspace::new("Main show");
    workspace.cue_lists =
        vec![CueList::new("Main").with_cues(vec![wait("1", 60), wait("2", 1), wait("3", 60)])];
    workspace
}

async fn until(what: &str, mut done: impl AsyncFnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !done().await {
        assert!(tokio::time::Instant::now() < deadline, "{what}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn running(server: &RunningServer) -> Vec<String> {
    let snapshot = server.handle.snapshot().await.unwrap();
    let mut numbers: Vec<String> = server
        .handle
        .status()
        .await
        .unwrap()
        .running
        .iter()
        .filter_map(|run| snapshot.workspace.find_cue(run.cue)?.number.clone())
        .collect();
    numbers.sort();
    numbers
}

#[tokio::test]
async fn a_backup_follows_input_by_input_and_takes_over() {
    let main = mazzalab_server::start(config(None), show(), |_| Vec::new())
        .await
        .unwrap();
    // Something happened before the backup joined: it catches up silently.
    main.handle
        .execute(Command::Go { list: None })
        .await
        .unwrap();

    let backup = mazzalab_server::start(
        config(Some(format!("http://{}", main.http))),
        Workspace::new("Backup's own"),
        |_| Vec::new(),
    )
    .await
    .unwrap();
    until("the backup never loaded the main show", async || {
        backup.handle.snapshot().await.unwrap().workspace.name == "Main show"
    })
    .await;
    until("the backup did not catch up", async || {
        running(&backup).await == ["1"]
    })
    .await;
    assert!(backup.handle.is_following());
    let remote = backup.handle.access(None, true);
    assert!(remote.view && !remote.control && !remote.edit, "{remote:?}");

    // Live inputs follow: a GO, and an edit.
    main.handle
        .execute(Command::Go { list: None })
        .await
        .unwrap();
    main.handle
        .execute(Command::RenameWorkspace {
            name: "Main show, act 2".into(),
        })
        .await
        .unwrap();
    until("the backup missed the live GO", async || {
        running(&backup).await == ["1", "2"]
    })
    .await;
    until("the backup missed the edit", async || {
        backup.handle.snapshot().await.unwrap().workspace.name == "Main show, act 2"
    })
    .await;
    // Cue 2 ends by itself after a second, on both machines.
    until("cue 2 did not end on the backup", async || {
        running(&backup).await == ["1"]
    })
    .await;
    assert_eq!(running(&main).await, ["1"]);

    // The main server goes away: the backup takes over and runs the show.
    main.stop().await;
    until("the backup never took over", async || {
        !backup.handle.is_following()
    })
    .await;
    assert_eq!(running(&backup).await, ["1"]);
    let local = backup.handle.access(None, true);
    assert!(local.control && local.edit);
    backup
        .handle
        .execute(Command::Go { list: None })
        .await
        .unwrap();
    assert_eq!(running(&backup).await, ["1", "3"]);
    backup.shutdown();
}

#[tokio::test]
async fn a_server_can_start_and_stop_following_while_it_runs() {
    let main = mazzalab_server::start(config(None), show(), |_| Vec::new())
        .await
        .unwrap();
    let backup =
        mazzalab_server::start(config(None), Workspace::new("Backup's own"), |_| Vec::new())
            .await
            .unwrap();
    assert!(backup.handle.following_url().is_none());

    let media = std::env::temp_dir().join(format!("mazzalab-follow-live-{}", std::process::id()));
    backup
        .handle
        .start_following(format!("http://{}", main.http), media.clone());
    until("the backup never loaded the main show", async || {
        backup.handle.snapshot().await.unwrap().workspace.name == "Main show"
    })
    .await;
    assert!(backup.handle.is_following());
    assert!(backup.handle.following_url().is_some());

    // Taken over by hand while the main server is still there.
    backup.handle.stop_following().await;
    assert!(!backup.handle.is_following());
    assert!(backup.handle.following_url().is_none());
    assert!(backup.handle.access(None, true).control);
    // And it stays so: the main server's next lines are not applied.
    main.handle
        .execute(Command::RenameWorkspace {
            name: "Renamed after".into(),
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(
        backup.handle.snapshot().await.unwrap().workspace.name,
        "Main show"
    );
    backup.shutdown();
    main.stop().await;
    let _ = std::fs::remove_dir_all(media);
}

/// Remembers which cues were told to start.
struct Starts(std::sync::Arc<std::sync::Mutex<Vec<(mazzalab_core::CueId, Duration)>>>);

impl mazzalab_server::Output for Starts {
    fn handle(&mut self, _show: &mazzalab_show::Show, events: &[mazzalab_engine::Event]) {
        use mazzalab_engine::EventKind;
        let mut started = self.0.lock().unwrap();
        let mut loaded = std::collections::HashMap::new();
        for event in events {
            match event.kind {
                EventKind::Loaded { cue, time } => {
                    loaded.insert(cue, time);
                }
                EventKind::ActionStarted { cue, armed: true } => {
                    started.push((cue, loaded.remove(&cue).unwrap_or_default()));
                }
                _ => {}
            }
        }
    }
}

#[tokio::test]
async fn a_backup_that_joins_late_starts_the_sounds_already_playing() {
    use mazzalab_core::{AudioCue, Cue, CueKind};
    let sound = Cue::new(CueKind::Audio(AudioCue::default())).with_number("1");
    let id = sound.id;
    let mut workspace = Workspace::new("Playing");
    workspace.cue_lists = vec![CueList::new("Main").with_cues(vec![sound])];
    let main = mazzalab_server::start(config(None), workspace, |_| Vec::new())
        .await
        .unwrap();
    main.handle
        .execute(Command::Go { list: None })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;

    let starts = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = std::sync::Arc::clone(&starts);
    let backup = mazzalab_server::start(
        config(Some(format!("http://{}", main.http))),
        Workspace::new("Backup's own"),
        move |_| vec![Box::new(Starts(seen)) as Box<dyn mazzalab_server::Output>],
    )
    .await
    .unwrap();
    until("the backup never started the sound", async || {
        starts.lock().unwrap().iter().any(|(cue, _)| *cue == id)
    })
    .await;
    // It starts where the main server's sound is, not from the top.
    let (_, into) = starts.lock().unwrap()[0];
    assert!(into >= Duration::from_millis(300), "{into:?}");
    backup.shutdown();
    main.stop().await;
}
