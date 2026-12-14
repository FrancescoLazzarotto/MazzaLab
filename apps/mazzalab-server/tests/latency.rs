//! How long a GO takes to reach the outputs: from the moment it is given to
//! the server to the moment an output is handed the cue that starts. This is
//! the software part of the time from GO to sound; the sound card's buffer
//! comes on top of it (and is measured on real hardware).

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mazzalab_core::{Cue, CueId, CueKind, CueList, WaitCue, Workspace};
use mazzalab_engine::{Event, EventKind};
use mazzalab_server::{Output, ServerConfig};
use mazzalab_show::{Command, Show};

const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const GOS: usize = 200;

/// Notes when each cue was started, as the sound card's backend would be told.
struct Stamps(Arc<Mutex<Vec<Instant>>>);

impl Output for Stamps {
    fn handle(&mut self, _: &Show, events: &[Event]) {
        let now = Instant::now();
        let mut stamps = self.0.lock().unwrap();
        for event in events {
            if matches!(event.kind, EventKind::ActionStarted { .. }) {
                stamps.push(now);
            }
        }
    }
}

#[tokio::test]
async fn a_go_reaches_the_outputs_in_a_few_milliseconds() {
    let cues: Vec<Cue> = (0..GOS as u128)
        .map(|n| {
            Cue::new(CueKind::Wait(WaitCue {
                duration: Duration::from_secs(1),
            }))
            .with_id(CueId::from_u128(n + 1))
        })
        .collect();
    let mut workspace = Workspace::new("Latency");
    workspace.cue_lists = vec![CueList::new("Main").with_cues(cues)];
    let stamps = Arc::new(Mutex::new(Vec::new()));
    let output = stamps.clone();
    let config = ServerConfig {
        bind: LOCALHOST,
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        announce: false,
        ..ServerConfig::default()
    };
    let server = mazzalab_server::start(config, workspace, move |_| {
        vec![Box::new(Stamps(output)) as Box<dyn Output>]
    })
    .await
    .unwrap();

    let mut taken = Vec::new();
    for n in 0..GOS {
        let before = Instant::now();
        server
            .handle
            .execute(Command::Go { list: None })
            .await
            .unwrap();
        // The command has been answered; the output is told in the same turn
        // of the actor, but allow it a moment to be seen.
        let mut waited = 0;
        let stamp = loop {
            if let Some(stamp) = stamps.lock().unwrap().get(n).copied() {
                break stamp;
            }
            waited += 1;
            assert!(waited < 2000, "GO {n} never reached the output");
            tokio::time::sleep(Duration::from_millis(1)).await;
        };
        taken.push(stamp.saturating_duration_since(before));
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    taken.sort();
    let median = taken[taken.len() / 2];
    let slowest = taken[taken.len() * 99 / 100];
    eprintln!("GO to output: median {median:?}, 99th percentile {slowest:?} over {GOS} GOs");
    // The budget for the whole path (GO to sound) is 5 ms with a 128-sample
    // buffer, about 2.7 ms of which is the buffer. A debug build on a shared
    // CI machine is far slower than a release build, so this only catches a
    // path that has become slow by an order of magnitude.
    assert!(median < Duration::from_millis(20), "median {median:?}");
    assert!(slowest < Duration::from_millis(250), "p99 {slowest:?}");
    server.stop().await;
}
