//! Cues that ask to start when the show opens do so, once, when the server
//! starts and when another show is opened.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use mazzalab_core::{Cue, CueKind, Triggers, WaitCue, Workspace};
use mazzalab_server::ServerConfig;

fn show(name: &str, on_open: bool) -> Workspace {
    let mut workspace = Workspace::new(name);
    let mut cue = Cue::new(CueKind::Wait(WaitCue {
        duration: Duration::from_secs(60),
    }))
    .with_number("1");
    cue.triggers = Triggers {
        on_open,
        ..Triggers::default()
    };
    let other = Cue::new(CueKind::Wait(WaitCue {
        duration: Duration::from_secs(60),
    }))
    .with_number("2");
    workspace.cue_lists[0].cues = vec![cue, other];
    workspace
}

#[tokio::test]
async fn cues_that_ask_start_when_the_show_opens() {
    let config = ServerConfig {
        bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        announce: false,
        ..ServerConfig::default()
    };
    let first = show("First", true);
    let first_cue = first.cue_lists[0].cues[0].id;
    let server = mazzalab_server::start(config, first, |_| Vec::new())
        .await
        .unwrap();

    // At start-up: only the cue that asked, and the other one is left alone.
    let status = server.handle.status().await.unwrap();
    let running: Vec<_> = status.running.iter().map(|run| run.cue).collect();
    assert_eq!(running, vec![first_cue]);

    // Opening another show stops the old one and starts its own.
    let second = show("Second", true);
    let second_cue = second.cue_lists[0].cues[0].id;
    server.handle.open(second, None, false).await;
    let status = server.handle.status().await.unwrap();
    let running: Vec<_> = status.running.iter().map(|run| run.cue).collect();
    assert_eq!(running, vec![second_cue]);

    // A show where nothing asks starts nothing.
    server.handle.open(show("Third", false), None, false).await;
    assert!(server.handle.status().await.unwrap().running.is_empty());
    server.stop().await;
}

#[tokio::test]
async fn cues_that_ask_run_when_the_server_closes_and_it_waits_for_them() {
    let config = ServerConfig {
        bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        announce: false,
        ..ServerConfig::default()
    };
    let mut workspace = Workspace::new("Closing");
    let mut goodnight = Cue::new(CueKind::Wait(WaitCue {
        duration: Duration::from_secs(60),
    }))
    .with_number("1");
    goodnight.triggers = Triggers {
        on_close: true,
        ..Triggers::default()
    };
    let other = Cue::new(CueKind::Wait(WaitCue {
        duration: Duration::from_secs(60),
    }))
    .with_number("2");
    let closing = goodnight.id;
    workspace.cue_lists[0].cues = vec![goodnight, other];
    let server = mazzalab_server::start(config, workspace, |_| Vec::new())
        .await
        .unwrap();
    // Nothing runs until the close.
    assert!(server.handle.status().await.unwrap().running.is_empty());

    // A minute-long cue is not waited for beyond the time given.
    let (ran, finished) = server.handle.close(Duration::from_millis(300)).await;
    assert_eq!((ran, finished), (1, false));
    let running: Vec<_> = server
        .handle
        .status()
        .await
        .unwrap()
        .running
        .iter()
        .map(|run| run.cue)
        .collect();
    assert_eq!(running, vec![closing]);

    // A show with none closes at once.
    server.handle.open(show("Plain", false), None, false).await;
    assert_eq!(server.handle.close(Duration::from_secs(5)).await, (0, true));
    server.stop().await;
}
