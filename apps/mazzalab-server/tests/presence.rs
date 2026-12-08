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
    // Not listed until it says who it is.
    assert_eq!(first["peers"].as_array().unwrap().len(), 0);
    let send = |value: Value| Message::Text(value.to_string().into());
    anna.send(send(json!({ "type": "presence", "id": 1 })))
        .await
        .unwrap();
    presence(&mut anna, |m| m["peers"].as_array().unwrap().len() == 1).await;

    let (mut bruno, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    // A client that only connects (a stage window, say) is not listed.
    let url_again = url.clone();
    let (stage, _) = tokio_tungstenite::connect_async(&url_again).await.unwrap();
    bruno
        .send(send(json!({ "type": "presence", "id": 1 })))
        .await
        .unwrap();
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

    // And leaves; the one that never said who it is made no difference.
    drop(stage);
    drop(bruno);
    let alone = presence(&mut anna, |m| m["peers"].as_array().unwrap().len() == 1).await;
    assert_eq!(alone["peers"][0]["id"], anna_id);
    server.stop().await;
}

/// The next result for `id`.
async fn result(socket: &mut Socket, id: u64) -> Value {
    timeout(Duration::from_secs(5), async {
        loop {
            if let Message::Text(text) = socket.next().await.unwrap().unwrap() {
                let value: Value = serde_json::from_str(text.as_str()).unwrap();
                if value["type"] == "result" && value["id"] == id {
                    break value;
                }
            }
        }
    })
    .await
    .expect("no result")
}

#[tokio::test]
async fn a_locked_show_is_changed_by_no_one_until_it_is_unlocked() {
    let server = mazzalab_server::start(
        ServerConfig {
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            osc_port: 0,
            udp_reply_port: None,
            http_port: 0,
            announce: false,
            ..ServerConfig::default()
        },
        Workspace::new("Locked"),
        |_| Vec::new(),
    )
    .await
    .unwrap();
    let url = format!("ws://{}/ws", server.http);
    let (mut anna, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let (mut bruno, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let send = |value: Value| Message::Text(value.to_string().into());
    anna.send(send(json!({ "type": "presence", "id": 1, "name": "Anna" })))
        .await
        .unwrap();
    result(&mut anna, 1).await;

    anna.send(send(json!({ "type": "lock", "id": 2, "on": true })))
        .await
        .unwrap();
    assert!(result(&mut anna, 2).await["error"].is_null());
    let locked = presence(&mut bruno, |m| m["locked"] == "Anna").await;
    assert_eq!(locked["locked"], "Anna");

    // Locked: nobody can save or edit, whoever they are, but they can look and run.
    bruno
        .send(send(json!({ "type": "save", "id": 3 })))
        .await
        .unwrap();
    assert!(result(&mut bruno, 3).await["error"].is_string());
    bruno
        .send(send(
            json!({ "type": "command", "id": 4, "command": { "command": "go" } }),
        ))
        .await
        .unwrap();
    assert!(result(&mut bruno, 4).await["error"].is_null());
    let reply: Value = reqwest_free_get(server.http, "/api/access").await;
    assert_eq!(reply["locked"], "Anna");
    assert_eq!(reply["edit"], false);
    assert_eq!(reply["can_lock"], true);

    // Anyone who could edit may unlock.
    bruno
        .send(send(json!({ "type": "lock", "id": 5, "on": false })))
        .await
        .unwrap();
    assert!(result(&mut bruno, 5).await["error"].is_null());
    let open = presence(&mut anna, |m| m["locked"].is_null()).await;
    assert!(open["locked"].is_null());
    let reply: Value = reqwest_free_get(server.http, "/api/access").await;
    assert_eq!(reply["edit"], true);
    server.stop().await;
}

/// A bare GET over a socket, so the test needs no HTTP client.
async fn reqwest_free_get(addr: std::net::SocketAddr, path: &str) -> Value {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut body = String::new();
    stream.read_to_string(&mut body).await.unwrap();
    let json = body.split("\r\n\r\n").nth(1).unwrap();
    serde_json::from_str(json.trim()).unwrap()
}
