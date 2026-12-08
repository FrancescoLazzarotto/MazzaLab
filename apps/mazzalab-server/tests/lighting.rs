//! Light cues, end to end: from GO to Art-Net packets on the network.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use mazzalab_core::{
    Cue, CueKind, DmxOutput, DmxProtocol, Fixture, FixtureGroup, LightCue, Workspace,
};
use mazzalab_server::{LightingBackend, NoticeLevel, Output, ServerConfig, Update};
use mazzalab_show::Command;
use tokio::net::UdpSocket;
use tokio::time::timeout;

const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const TIMEOUT: Duration = Duration::from_secs(5);

fn light(number: &str, commands: &[&str], seconds: f64) -> Cue {
    Cue::new(CueKind::Light(LightCue {
        commands: commands.iter().map(|line| (*line).to_owned()).collect(),
        duration: Duration::from_secs_f64(seconds),
        ..Default::default()
    }))
    .with_number(number)
}

/// Reads Art-Net packets until one satisfies `done`; returns its DMX data.
async fn dmx_until(socket: &UdpSocket, mut done: impl FnMut(&[u8]) -> bool) -> Vec<u8> {
    let mut buffer = [0_u8; 1024];
    timeout(TIMEOUT, async {
        loop {
            let (length, _) = socket.recv_from(&mut buffer).await.unwrap();
            assert_eq!(&buffer[..8], b"Art-Net\0");
            let data = &buffer[18..length];
            if done(data) {
                return data.to_vec();
            }
        }
    })
    .await
    .expect("the expected DMX never came")
}

#[tokio::test]
async fn light_cues_fade_dmx_out_and_report_what_they_cannot_read() {
    let node = UdpSocket::bind((LOCALHOST, 0)).await.unwrap();
    let mut workspace = Workspace::new("Lights");
    workspace.settings.dmx_outputs = vec![DmxOutput {
        universe: 1,
        protocol: DmxProtocol::ArtNet,
        host: format!("127.0.0.1:{}", node.local_addr().unwrap().port()),
        net_universe: 0,
        sync: false,
    }];
    workspace.cue_lists[0].cues = vec![
        light("1", &["1 thru 3 @ full", "", "10 @ 50"], 0.0),
        light("2", &["1 @ out", "front wash @ 75"], 0.4),
    ];

    let config = ServerConfig {
        bind: LOCALHOST,
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        announce: false,
        ..ServerConfig::default()
    };
    let server = mazzalab_server::start(config, workspace, |completion| {
        vec![Box::new(LightingBackend::new(completion)) as Box<dyn Output>]
    })
    .await
    .unwrap();
    let mut updates = server.handle.subscribe();

    // Nothing is lit before the first cue, and the node is kept alive.
    let dark = dmx_until(&node, |_| true).await;
    assert!(dark.iter().all(|value| *value == 0));
    assert_eq!(server.handle.dmx_levels().await, Some(Vec::new()));

    server
        .handle
        .execute(Command::Go { list: None })
        .await
        .unwrap();
    let look = dmx_until(&node, |data| data[0] == 255).await;
    assert_eq!(look[..4], [255, 255, 255, 0]);
    assert_eq!(look[9], 128);

    // Clients are told which slots are lit.
    let levels = timeout(TIMEOUT, async {
        loop {
            if let Update::Dmx(levels) = updates.recv().await.unwrap()
                && !levels.is_empty()
            {
                break levels;
            }
        }
    })
    .await
    .expect("no DMX update");
    assert_eq!(
        *levels,
        vec![(1, 1, 255), (1, 2, 255), (1, 3, 255), (1, 10, 128)]
    );

    // The second cue fades slot 1 out; the line that makes no sense is
    // reported and the rest still runs.
    server
        .handle
        .execute(Command::Go { list: None })
        .await
        .unwrap();
    dmx_until(&node, |data| (40..220).contains(&data[0])).await;
    let end = dmx_until(&node, |data| data[0] == 0).await;
    assert_eq!(end[1..3], [255, 255], "untouched slots keep their level");
    let notice = timeout(TIMEOUT, async {
        loop {
            if let Update::Notice(notice) = updates.recv().await.unwrap() {
                break notice;
            }
        }
    })
    .await
    .expect("no notice");
    assert_eq!(notice.level, NoticeLevel::Warning);
    assert!(notice.message.contains("front wash"), "{}", notice.message);

    assert_eq!(
        server.handle.dmx_levels().await,
        Some(vec![(1, 2, 255), (1, 3, 255), (1, 10, 128)])
    );
    server.stop().await;
}

#[tokio::test]
async fn held_looks_merge_and_going_brings_back_the_look_under() {
    let node = UdpSocket::bind((LOCALHOST, 0)).await.unwrap();
    let mut workspace = Workspace::new("Held");
    workspace.settings.dmx_outputs = vec![DmxOutput {
        universe: 1,
        protocol: DmxProtocol::ArtNet,
        host: format!("127.0.0.1:{}", node.local_addr().unwrap().port()),
        net_universe: 0,
        sync: false,
    }];
    let held = |number: &str, commands: &[&str]| {
        let mut cue = light(number, commands, 0.0);
        if let CueKind::Light(light) = &mut cue.kind {
            light.hold = true;
        }
        cue
    };
    let (high, low) = (held("1", &["1 @ 80", "2 @ 20"]), held("2", &["1 @ 30"]));
    let high_id = high.id;
    workspace.cue_lists[0].cues = vec![high, low];

    let config = ServerConfig {
        bind: LOCALHOST,
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        announce: false,
        ..ServerConfig::default()
    };
    let server = mazzalab_server::start(config, workspace, |completion| {
        vec![Box::new(LightingBackend::new(completion)) as Box<dyn Output>]
    })
    .await
    .unwrap();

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
    // The highest of the two wins slot 1.
    let both = dmx_until(&node, |data| data[0] == 204 && data[1] == 51).await;
    assert_eq!(both[..2], [204, 51]);

    // Stopping the higher one lets the lower show through.
    server
        .handle
        .execute(Command::Stop { cue: high_id })
        .await
        .unwrap();
    let rest = dmx_until(&node, |data| data[0] == 77).await;
    assert_eq!(rest[..2], [77, 0]);
    server.stop().await;
}

#[tokio::test]
async fn an_effect_of_a_held_look_moves_its_levels_until_the_cue_stops() {
    let node = UdpSocket::bind((LOCALHOST, 0)).await.unwrap();
    let mut workspace = Workspace::new("Effects");
    workspace.settings.dmx_outputs = vec![DmxOutput {
        universe: 1,
        protocol: DmxProtocol::ArtNet,
        host: format!("127.0.0.1:{}", node.local_addr().unwrap().port()),
        net_universe: 0,
        sync: false,
    }];
    let mut chase = light(
        "1",
        &["1 thru 4 @ full", "1 thru 4 effect chase rate 8"],
        0.0,
    );
    if let CueKind::Light(light) = &mut chase.kind {
        light.hold = true;
    }
    let chase_id = chase.id;
    // An effect with nothing to hold it is pointed out.
    let loose = light("2", &["5 @ full", "5 effect sine"], 0.0);
    workspace.cue_lists[0].cues = vec![chase, loose];

    let config = ServerConfig {
        bind: LOCALHOST,
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        announce: false,
        ..ServerConfig::default()
    };
    let server = mazzalab_server::start(config, workspace, |completion| {
        vec![Box::new(LightingBackend::new(completion)) as Box<dyn Output>]
    })
    .await
    .unwrap();
    let mut updates = server.handle.subscribe();
    server
        .handle
        .execute(Command::Go { list: None })
        .await
        .unwrap();

    // One of the four is full at a time, and it travels along them.
    let mut seen = std::collections::BTreeSet::new();
    dmx_until(&node, |data| {
        if let [one] = data[..4]
            .iter()
            .enumerate()
            .filter(|(_, value)| **value == 255)
            .map(|(index, _)| index)
            .collect::<Vec<_>>()[..]
            && data[..4].iter().filter(|value| **value == 0).count() == 3
        {
            seen.insert(one);
        }
        seen.len() == 4
    })
    .await;

    // Stopping the cue lets go of the look and of its effect.
    server
        .handle
        .execute(Command::Stop { cue: chase_id })
        .await
        .unwrap();
    dmx_until(&node, |data| data[..4].iter().all(|value| *value == 0)).await;

    server
        .handle
        .execute(Command::Go { list: None })
        .await
        .unwrap();
    let notice = timeout(TIMEOUT, async {
        loop {
            if let Update::Notice(notice) = updates.recv().await.unwrap()
                && notice.level == NoticeLevel::Warning
            {
                break notice;
            }
        }
    })
    .await
    .expect("no warning");
    assert!(
        notice.message.contains("holds its look"),
        "{}",
        notice.message
    );
    server.stop().await;
}

#[tokio::test]
async fn light_cues_call_fixtures_and_groups_of_the_show_patch() {
    let node = UdpSocket::bind((LOCALHOST, 0)).await.unwrap();
    let mut workspace = Workspace::new("Patch");
    workspace.settings.dmx_outputs = vec![DmxOutput {
        universe: 1,
        protocol: DmxProtocol::ArtNet,
        host: format!("127.0.0.1:{}", node.local_addr().unwrap().port()),
        net_universe: 0,
        sync: false,
    }];
    workspace.settings.fixtures = vec![
        Fixture::dimmer("Front left", 1, 1),
        Fixture::dimmer("Front right", 1, 2),
        Fixture::dimmer("Cyc", 1, 20).with_parameters(["intensity", "red", "green", "blue"]),
    ];
    workspace.settings.fixture_groups = vec![FixtureGroup {
        name: "Front wash".into(),
        members: vec!["Front left".into(), "Front right".into()],
    }];
    workspace.cue_lists[0].cues = vec![
        light(
            "1",
            &["front wash @ 75", "cyc @ full", "cyc @ #ff8000"],
            0.0,
        ),
        light("2", &["front wash @ out"], 0.0),
    ];
    let config = ServerConfig {
        bind: LOCALHOST,
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        announce: false,
        ..ServerConfig::default()
    };
    let server = mazzalab_server::start(config, workspace, |completion| {
        vec![Box::new(LightingBackend::new(completion)) as Box<dyn Output>]
    })
    .await
    .unwrap();

    let go = async || {
        server
            .handle
            .execute(Command::Go { list: None })
            .await
            .unwrap();
    };
    go().await;
    let look = dmx_until(&node, |data| data[0] == 191 && data[19] == 255).await;
    assert_eq!(look[..2], [191, 191]);
    assert_eq!(look[19..23], [255, 255, 128, 0]);

    // The patch is the show's: moved while the show runs, the group follows.
    let mut settings = server.handle.snapshot().await.unwrap().workspace.settings;
    settings.fixtures[1].address = 5;
    server
        .handle
        .execute(Command::UpdateSettings { settings })
        .await
        .unwrap();
    go().await;
    let look = dmx_until(&node, |data| data[0] == 0).await;
    assert_eq!(look[1], 191, "the old address is no longer the fixture");
    assert_eq!(look[4], 0);
    server.stop().await;
}

#[tokio::test]
async fn the_programmer_runs_light_commands_outside_the_show() {
    let node = UdpSocket::bind((LOCALHOST, 0)).await.unwrap();
    let mut workspace = Workspace::new("Programmer");
    workspace.settings.dmx_outputs = vec![DmxOutput {
        universe: 1,
        protocol: DmxProtocol::ArtNet,
        host: format!("127.0.0.1:{}", node.local_addr().unwrap().port()),
        net_universe: 0,
        sync: false,
    }];
    workspace.settings.fixtures = vec![Fixture::dimmer("Front", 1, 20)];
    let config = ServerConfig {
        bind: LOCALHOST,
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        announce: false,
        ..ServerConfig::default()
    };
    let server = mazzalab_server::start(config, workspace, |completion| {
        vec![Box::new(LightingBackend::new(completion)) as Box<dyn Output>]
    })
    .await
    .unwrap();
    let revision = server.handle.snapshot().await.unwrap().revision;

    // Lines that can be read run at once, with no cue; the one that cannot
    // is named in the error and the others still go out.
    let error = server
        .handle
        .programmer(
            vec![
                "1 thru 2 @ full".into(),
                "".into(),
                "nonsense @ 50".into(),
                "front @ 50".into(),
            ],
            Duration::ZERO,
        )
        .await
        .unwrap_err();
    assert!(error.contains("nonsense"), "{error}");
    let look = dmx_until(&node, |data| data[0] == 255).await;
    assert_eq!(look[..3], [255, 255, 0]);
    assert_eq!(look[19], 128);

    // The show is as it was: not edited, not even a new revision to save.
    let snapshot = server.handle.snapshot().await.unwrap();
    assert_eq!(snapshot.revision, revision);
    assert!(!snapshot.dirty);

    // Only lines that read fine: no error. A fade takes its time.
    server
        .handle
        .programmer(vec!["1 @ out".into()], Duration::from_millis(400))
        .await
        .unwrap();
    dmx_until(&node, |data| (30..225).contains(&data[0])).await;
    dmx_until(&node, |data| data[0] == 0).await;
    server.stop().await;
}

#[tokio::test]
async fn a_server_without_lights_says_so() {
    let config = ServerConfig {
        bind: LOCALHOST,
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        announce: false,
        ..ServerConfig::default()
    };
    let server = mazzalab_server::start(config, Workspace::new("Dark"), |_| Vec::new())
        .await
        .unwrap();
    let error = server
        .handle
        .programmer(vec!["1 @ full".into()], Duration::ZERO)
        .await
        .unwrap_err();
    assert!(error.contains("no lights"), "{error}");
    server.stop().await;
}
