//! A native stage follows a real server, decodes a real video with FFmpeg
//! and draws it. Skipped where there is no FFmpeg or no graphics adapter.

use std::net::{IpAddr, Ipv4Addr};
use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use mazzalab_core::{Cue, CueId, CueKind, TextCue, TextStyle, VideoCue, Workspace};
use mazzalab_render::Compositor;
use mazzalab_screen::link::Link;
use mazzalab_screen::scene::{Scene, Source};
use mazzalab_server::{Output, ServerConfig, StageBackend};
use mazzalab_show::Command;

const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

#[tokio::test(flavor = "multi_thread")]
async fn a_video_the_show_starts_is_decoded_and_drawn() {
    let Some(ffmpeg) = mazzalab_decode::find_ffmpeg() else {
        assert!(
            std::env::var_os("MAZZALAB_REQUIRE_FFMPEG").is_none_or(|value| value.is_empty()),
            "MAZZALAB_REQUIRE_FFMPEG is set but no FFmpeg runs"
        );
        return;
    };
    let dir = std::env::temp_dir().join(format!("mazzalab-screen-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bars.mp4");
    let made = Process::new(&ffmpeg)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x90:rate=10",
        ])
        .args(["-t", "30", "-pix_fmt", "yuv420p"])
        .arg(&file)
        .stdin(Stdio::null())
        .status()
        .unwrap();
    assert!(made.success());

    let id = CueId::from_u128(1);
    let video = Cue::new(CueKind::Video(VideoCue {
        file: Some(file),
        ..VideoCue::default()
    }))
    .with_id(id);
    let mut workspace = Workspace::new("Screen");
    workspace.cue_lists[0].cues = vec![video];
    let server = mazzalab_server::start(
        ServerConfig {
            bind: LOCALHOST,
            osc_port: 0,
            udp_reply_port: None,
            http_port: 0,
            announce: false,
            ..ServerConfig::default()
        },
        workspace,
        |_| vec![Box::new(StageBackend::new()) as Box<dyn Output>],
    )
    .await
    .unwrap();
    server
        .handle
        .execute(Command::Start { cue: id })
        .await
        .unwrap();

    let address = server.http.to_string();
    let frame = tokio::task::spawn_blocking(move || {
        let link = Link::connect(&address, None);
        let mut scene = Scene::new(
            "Main",
            Source {
                server: address,
                passcode: None,
                ffmpeg: Some(ffmpeg),
            },
        );
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(received) = link.latest() {
                let now = received.now();
                scene.advance(&received.state, now);
                if !received.state.items.is_empty() && scene.ready(&received.state) {
                    let layers = scene.layers(&received.state, now);
                    assert_eq!(layers.len(), 1);
                    let mut compositor = match Compositor::new(1920, 1080) {
                        Ok(compositor) => compositor,
                        Err(error) => {
                            eprintln!("skipped drawing: {error}");
                            return None;
                        }
                    };
                    return Some(compositor.render(&layers, [0.0, 0.0, 0.0, 1.0]).unwrap());
                }
            }
            assert!(Instant::now() < deadline, "the video never came up");
            std::thread::sleep(Duration::from_millis(20));
        }
    })
    .await
    .unwrap();

    if let Some(frame) = frame {
        // The picture fits the stage with its shape: bars of colour in the
        // middle, black at the sides.
        let pixel = |x: usize, y: usize| &frame[(y * 1920 + x) * 4..(y * 1920 + x) * 4 + 3];
        assert_eq!(pixel(10, 540), [0, 0, 0], "bars at the sides");
        let colours: std::collections::HashSet<[u8; 3]> = (0..1920)
            .step_by(7)
            .map(|x| <[u8; 3]>::try_from(pixel(x, 540)).unwrap())
            .collect();
        assert!(colours.len() > 5, "{} colours", colours.len());
    }
    server.stop().await;
}

fn config() -> ServerConfig {
    ServerConfig {
        bind: LOCALHOST,
        osc_port: 0,
        udp_reply_port: None,
        http_port: 0,
        announce: false,
        ..ServerConfig::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_text_the_show_starts_is_drawn_where_the_geometry_puts_it() {
    let id = CueId::from_u128(2);
    let text = Cue::new(CueKind::Text(TextCue {
        text: "Hello, stage".into(),
        style: TextStyle {
            size: 120.0,
            color: "#ff0000".into(),
            background: Some("#0000ff".into()),
            ..TextStyle::default()
        },
        ..TextCue::default()
    }))
    .with_id(id);
    let mut workspace = Workspace::new("Text");
    workspace.cue_lists[0].cues = vec![text];
    let server = mazzalab_server::start(config(), workspace, |_| {
        vec![Box::new(StageBackend::new()) as Box<dyn Output>]
    })
    .await
    .unwrap();
    server
        .handle
        .execute(Command::Start { cue: id })
        .await
        .unwrap();

    let address = server.http.to_string();
    let frame = tokio::task::spawn_blocking(move || {
        let link = Link::connect(&address, None);
        let mut scene = Scene::new(
            "Main",
            Source {
                server: address,
                passcode: None,
                ffmpeg: None,
            },
        );
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(received) = link.latest() {
                let now = received.now();
                scene.advance(&received.state, now);
                if !received.state.items.is_empty() && scene.ready(&received.state) {
                    let layers = scene.layers(&received.state, now);
                    assert_eq!(layers.len(), 1);
                    let Ok(mut compositor) = Compositor::new(1920, 1080) else {
                        return None;
                    };
                    return Some(compositor.render(&layers, [0.0, 0.0, 0.0, 1.0]).unwrap());
                }
                // No fonts (a bare CI machine): nothing can be drawn.
                if scene
                    .take_problems()
                    .iter()
                    .any(|problem| problem.contains("fonts"))
                {
                    return None;
                }
            }
            assert!(Instant::now() < deadline, "the text never came up");
            std::thread::sleep(Duration::from_millis(20));
        }
    })
    .await
    .unwrap();

    if let Some(frame) = frame {
        if let Some(file) = std::env::var_os("MAZZALAB_SCREEN_SHOT") {
            let output = std::fs::File::create(file).unwrap();
            let mut encoder = png::Encoder::new(std::io::BufWriter::new(output), 1920, 1080);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&frame)
                .unwrap();
        }
        let pixel = |x: usize, y: usize| &frame[(y * 1920 + x) * 4..(y * 1920 + x) * 4 + 3];
        // Black at the corner; blue box and red letters round the middle.
        assert_eq!(pixel(5, 5), [0, 0, 0]);
        let around: Vec<&[u8]> = (400..1520).step_by(3).map(|x| pixel(x, 540)).collect();
        assert!(
            around.iter().any(|p| p[2] > 200 && p[0] < 40),
            "the box is missing"
        );
        assert!(
            around.iter().any(|p| p[0] > 200 && p[2] < 60),
            "the letters are missing"
        );
    }
    server.stop().await;
}
