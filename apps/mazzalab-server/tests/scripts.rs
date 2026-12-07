//! Script cues run on a live server, and tell the operators what they said.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use mazzalab_core::{Cue, CueKind, CueList, ScriptCue, WaitCue, Workspace};
use mazzalab_server::{ServerConfig, Update};
use mazzalab_show::Command;

fn script(number: &str, source: &str) -> Cue {
    Cue::new(CueKind::Script(ScriptCue {
        language: "lua".into(),
        source: source.into(),
    }))
    .with_number(number)
}

#[tokio::test]
async fn scripts_act_and_notify() {
    let mut workspace = Workspace::new("Scripts");
    workspace.cue_lists = vec![CueList::new("Main").with_cues(vec![
        script("1", "mazzalab.start('3') mazzalab.notify('hello from lua')"),
        script("2", "mazzalab.start('3') error('boom')"),
        Cue::new(CueKind::Wait(WaitCue {
            duration: Duration::from_secs(60),
        }))
        .with_number("3"),
    ])];
    let config = ServerConfig {
        bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        autosave: None,
        announce: false,
        record_inputs: false,
        ..ServerConfig::default()
    };
    let server = mazzalab_server::start(config, workspace, |_| Vec::new())
        .await
        .unwrap();
    let mut updates = server.handle.subscribe();
    server
        .handle
        .execute(Command::Go { list: None })
        .await
        .unwrap();
    server
        .handle
        .execute(Command::Go { list: None })
        .await
        .unwrap();

    let mut notices = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while notices.len() < 2 && tokio::time::Instant::now() < deadline {
        if let Ok(Ok(Update::Notice(notice))) =
            tokio::time::timeout(Duration::from_millis(200), updates.recv()).await
        {
            notices.push(notice.message.clone());
        }
    }
    assert!(
        notices.iter().any(|text| text == "hello from lua"),
        "{notices:?}"
    );
    assert!(
        notices
            .iter()
            .any(|text| text.contains("did not run") && text.contains("line 1: boom")),
        "{notices:?}"
    );
    // The first script started the wait cue; the failing one did nothing more.
    let running = server.handle.status().await.unwrap().running.len();
    assert_eq!(running, 1);
    server.shutdown();
}
