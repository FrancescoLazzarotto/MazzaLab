//! The output's levels reach clients: the peak and RMS of each channel and
//! the loudness of the mix. A stand-in backend plays the sound card.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use futures_util::StreamExt;
use mazzalab_audio::MeterLevels;
use mazzalab_core::{CueId, Workspace};
use mazzalab_engine::Event;
use mazzalab_server::{Output, ServerConfig};
use mazzalab_show::Show;
use serde_json::Value;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

struct Loud;

impl Output for Loud {
    fn handle(&mut self, _: &Show, _: &[Event]) {}

    fn meters(&mut self) -> Option<MeterLevels> {
        Some(MeterLevels {
            peaks: vec![-6.0, -12.0],
            rms: vec![-9.0, -15.5],
            lufs: Some(-18.5),
            cues: vec![(CueId::from_u128(7), -3.5)],
        })
    }
}

#[tokio::test]
async fn clients_get_peaks_rms_and_loudness() {
    let server = mazzalab_server::start(
        ServerConfig {
            bind: LOCALHOST,
            osc_port: 0,
            udp_reply_port: None,
            http_port: 0,
            announce: false,
            ..ServerConfig::default()
        },
        Workspace::new("Meters"),
        |_| vec![Box::new(Loud) as Box<dyn Output>],
    )
    .await
    .unwrap();
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws", server.http))
        .await
        .unwrap();
    let message = timeout(Duration::from_secs(5), async {
        loop {
            if let Message::Text(text) = socket.next().await.unwrap().unwrap() {
                let value: Value = serde_json::from_str(text.as_str()).unwrap();
                if value["type"] == "meters" {
                    break value;
                }
            }
        }
    })
    .await
    .expect("no meters message");
    assert_eq!(message["peaks"], serde_json::json!([-6.0, -12.0]));
    assert_eq!(message["rms"], serde_json::json!([-9.0, -15.5]));
    assert_eq!(message["lufs"], -18.5);
    assert_eq!(
        message["cues"],
        serde_json::json!([[CueId::from_u128(7).to_string(), -3.5]])
    );
    server.stop().await;
}
