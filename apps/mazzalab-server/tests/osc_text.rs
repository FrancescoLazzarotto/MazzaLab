//! The plain-text port and `/udpReplyPort`.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use mazzalab_core::{Cue, CueId, CueKind, CueList, WaitCue, Workspace};
use mazzalab_server::{RunningServer, ServerConfig};
use rosc::{OscMessage, OscType};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::timeout;

const LIST: CueId = CueId::from_u128(1000);
const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const TIMEOUT: Duration = Duration::from_secs(5);

async fn server() -> RunningServer {
    let cue = Cue::new(CueKind::Wait(WaitCue {
        duration: Duration::from_secs(60),
    }))
    .with_id(CueId::from_u128(1))
    .with_number("1")
    .with_name("Before");
    let mut workspace = Workspace::new("Text");
    workspace.cue_lists = vec![CueList::new("Main").with_id(LIST).with_cues(vec![cue])];
    mazzalab_server::start(
        ServerConfig {
            bind: LOCALHOST,
            osc_port: 0,
            udp_reply_port: None,
            text_port: Some(0),
            http_port: 0,
            announce: false,
            ..ServerConfig::default()
        },
        workspace,
        |_| Vec::new(),
    )
    .await
    .unwrap()
}

fn osc(address: &str, args: Vec<OscType>) -> Vec<u8> {
    mazzalab_osc::encode(&OscMessage {
        addr: address.into(),
        args,
    })
    .unwrap()
}

async fn name_of_cue(server: &RunningServer) -> String {
    let snapshot = server.handle.snapshot().await.unwrap();
    snapshot.workspace.cue_lists[0].cues[0].name.clone()
}

#[tokio::test]
async fn plain_text_lines_are_osc_messages() {
    let server = server().await;
    let mut client = TcpStream::connect(server.text.expect("no text port"))
        .await
        .unwrap();
    // Quotes keep the spaces; a blank line and a stray word are ignored;
    // both kinds of line end work, and a message can arrive in pieces.
    client
        .write_all(b"\nnonsense\n/cue/1/name \"After the rain\"\r")
        .await
        .unwrap();
    client.write_all(b"/cue/1/not").await.unwrap();
    client.write_all(b"es \"in two pieces\"\n").await.unwrap();
    let mut name = String::new();
    let mut notes = String::new();
    for _ in 0..100 {
        let snapshot = server.handle.snapshot().await.unwrap();
        let cue = &snapshot.workspace.cue_lists[0].cues[0];
        (name, notes) = (cue.name.clone(), cue.notes.clone());
        if name == "After the rain" && notes == "in two pieces" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(name, "After the rain");
    assert_eq!(notes, "in two pieces");
    server.shutdown();
}

#[tokio::test]
async fn the_text_port_is_off_unless_asked_for() {
    let server = mazzalab_server::start(
        ServerConfig {
            bind: LOCALHOST,
            osc_port: 0,
            udp_reply_port: None,
            http_port: 0,
            announce: false,
            ..ServerConfig::default()
        },
        Workspace::new("No text"),
        |_| Vec::new(),
    )
    .await
    .unwrap();
    assert!(server.text.is_none());
    server.shutdown();
}

#[tokio::test]
async fn a_client_chooses_where_its_udp_replies_go() {
    let server = server().await;
    let asking = UdpSocket::bind((LOCALHOST, 0)).await.unwrap();
    let listening = UdpSocket::bind((LOCALHOST, 0)).await.unwrap();
    asking.connect(server.osc_udp).await.unwrap();

    // Before: the reply comes back to the port it was sent from.
    asking.send(&osc("/version", vec![])).await.unwrap();
    let mut buffer = [0_u8; 4096];
    timeout(TIMEOUT, asking.recv(&mut buffer))
        .await
        .expect("no reply on the sending port")
        .unwrap();

    // After asking for another port, replies go there and not back.
    let port = i32::from(listening.local_addr().unwrap().port());
    asking
        .send(&osc("/udpReplyPort", vec![OscType::Int(port)]))
        .await
        .unwrap();
    asking.send(&osc("/version", vec![])).await.unwrap();
    let (length, _) = timeout(TIMEOUT, listening.recv_from(&mut buffer))
        .await
        .expect("no reply on the chosen port")
        .unwrap();
    let reply = mazzalab_osc::decode(&buffer[..length]).unwrap().remove(0);
    assert_eq!(reply.addr, "/reply/version");
    assert!(
        timeout(Duration::from_millis(300), asking.recv(&mut buffer))
            .await
            .is_err(),
        "a reply still came to the sending port"
    );

    // A port that is not one is refused.
    asking
        .send(&osc("/udpReplyPort", vec![OscType::Int(0)]))
        .await
        .unwrap();
    let (length, _) = timeout(TIMEOUT, listening.recv_from(&mut buffer))
        .await
        .expect("no refusal")
        .unwrap();
    let refusal = mazzalab_osc::decode(&buffer[..length]).unwrap().remove(0);
    assert_eq!(refusal.addr, "/reply/udpReplyPort");
    assert_eq!(name_of_cue(&server).await, "Before");
    server.shutdown();
}
