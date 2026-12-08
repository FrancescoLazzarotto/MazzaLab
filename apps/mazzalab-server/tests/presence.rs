//! Clients see each other: who is connected and which cue each has open.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use mazzalab_core::{CueId, Workspace};
use mazzalab_server::ServerConfig;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The next presence message that satisfies `wanted`.
async fn presence(socket: &mut Socket, wanted: impl Fn(&Value) -> bool) -> Value {
    timeout(Duration::from_secs(5), async {
        loop {
            if let Message::Text(text) = socket.next().await.unwrap().unwrap() {
                let value: Value = serde_json::from_str(text.as_str()).unwrap();
                if value["type"] == "presence" && wanted(&value) {
                    break value;
                }
            }
        }
    })
    .await
    .expect("no presence message")
}

#[tokio::test]
async fn a_client_hears_who_else_is_there_and_what_they_edit() {
    let server = mazzalab_server::start(
        ServerConfig {
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            osc_port: 0,
            udp_reply_port: None,
            http_port: 0,
            announce: false,
            ..ServerConfig::default()
        },
        Workspace::new("Together"),
        |_| Vec::new(),
    )
    .await
    .unwrap();
    let url = format!("ws://{}/ws", server.http);
    let (mut anna, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let first = presence(&mut anna, |_| true).await;
    let anna_id = first["you"].as_u64().unwrap();
    assert_eq!(first["peers"].as_array().unwrap().len(), 1);

    let (mut bruno, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let both = presence(&mut anna, |m| m["peers"].as_array().unwrap().len() == 2).await;
    assert_eq!(both["you"], anna_id);
    let bruno_id = both["peers"][1]["id"].as_u64().unwrap();
    assert_ne!(bruno_id, anna_id);
    assert_eq!(both["peers"][1]["role"], "edit");

    // Bruno names himself and opens a cue.
    let cue = CueId::new();
    bruno
        .send(Message::Text(
            json!({ "type": "presence", "id": 1, "name": "Bruno", "editing": cue })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    let told = presence(&mut anna, |m| m["peers"][1]["name"] == "Bruno").await;
    assert_eq!(told["peers"][1]["editing"], cue.to_string());

    // And leaves.
    drop(bruno);
    let alone = presence(&mut anna, |m| m["peers"].as_array().unwrap().len() == 1).await;
    assert_eq!(alone["peers"][0]["id"], anna_id);
    server.stop().await;
}
