//! OSC over UDP and TCP (SLIP framed), QLab-compatible.

use std::collections::HashMap;
use std::net::SocketAddr;

use mazzalab_osc::{Reply, ReplyStatus, slip};
use mazzalab_show::SessionRequest;
use rosc::OscMessage;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::broadcast::error::RecvError;
use tracing::{debug, warn};

use crate::access::osc_need;
use crate::actor::{ShowHandle, Update};

/// Per-client OSC state.
#[derive(Debug, Default)]
struct Session {
    /// Where this client asked its UDP replies to go (`/udpReplyPort`).
    reply_port: Option<u16>,
    updates: bool,
    always_reply: bool,
    /// The passcode given with `/connect`, checked against the show's
    /// passcodes on every message.
    passcode: Option<String>,
    /// The client runs on the show's own machine: no passcode needed.
    local: bool,
}

impl Session {
    fn new(peer: SocketAddr) -> Self {
        Self {
            local: peer.ip().is_loopback(),
            ..Self::default()
        }
    }
}

/// Runs one OSC message through the show and builds the reply, if one is due.
async fn process(
    handle: &ShowHandle,
    message: &OscMessage,
    session: &mut Session,
) -> Option<OscMessage> {
    // Cues can listen for any address, the show's own included.
    let triggered = handle.osc_trigger(message.addr.clone()).await;
    let request = match mazzalab_osc::parse_message(message) {
        Ok(request) => request,
        Err(_) if triggered > 0 => {
            return session.always_reply.then(|| {
                Reply {
                    workspace_id: Some(handle.workspace_id().to_string()),
                    address: message.addr.clone(),
                    status: ReplyStatus::Ok,
                    data: None,
                }
                .to_message()
            });
        }
        Err(error) => {
            debug!(address = %message.addr, %error, "rejected OSC message");
            let mut reply = Reply::with_status(message.addr.clone(), ReplyStatus::Error);
            reply.data = Some(serde_json::Value::String(error.to_string()));
            return Some(reply.to_message());
        }
    };
    let access = handle.access(session.passcode.as_deref(), session.local);
    let need = osc_need(&request.command);
    if !access.allows(need) {
        debug!(address = %message.addr, "OSC message refused: no permission");
        let mut reply = Reply::with_status(message.addr.clone(), ReplyStatus::Denied);
        reply.workspace_id = Some(handle.workspace_id().to_string());
        return Some(reply.to_message());
    }
    let mut outcome = handle.osc(request).await?;
    let mut force = false;
    match &outcome.session {
        Some(SessionRequest::Updates(on)) => session.updates = *on,
        Some(SessionRequest::AlwaysReply(on)) => session.always_reply = *on,
        Some(SessionRequest::UdpReplyPort(port)) => session.reply_port = Some(*port),
        Some(SessionRequest::Thump) => force = true,
        Some(SessionRequest::Connect { passcode }) => {
            // Answered as QLab does: "ok" and what the passcode allows, or
            // "badpass".
            let granted = handle.access(passcode.as_deref(), session.local);
            force = true;
            outcome.data = Some(serde_json::Value::String(if granted.view {
                session.passcode.clone_from(passcode);
                format!("ok:{}", granted.describe())
            } else {
                "badpass".to_owned()
            }));
        }
        Some(SessionRequest::Disconnect) => session.passcode = None,
        None => {}
    }
    let send =
        force || outcome.is_query || outcome.status != ReplyStatus::Ok || session.always_reply;
    send.then(|| {
        Reply {
            workspace_id: Some(handle.workspace_id().to_string()),
            address: message.addr.clone(),
            status: outcome.status,
            data: outcome.data,
        }
        .to_message()
    })
}

fn encode(message: &OscMessage) -> Option<Vec<u8>> {
    mazzalab_osc::encode(message)
        .inspect_err(|error| warn!(%error, "could not encode OSC reply"))
        .ok()
}

/// Where replies to a UDP client go: the port it asked for with
/// `/udpReplyPort`, else `reply_port`, else the port it sent from.
fn reply_address(from: SocketAddr, asked: Option<u16>, reply_port: Option<u16>) -> SocketAddr {
    asked
        .or(reply_port)
        .map_or(from, |port| SocketAddr::new(from.ip(), port))
}

/// Serves OSC on a UDP socket. Replies go to the sender's address on
/// `reply_port`, or back to the sender's own port when `None`; a client
/// can ask for another port with `/udpReplyPort`. A client is known by its
/// address, and by the port it sends from when replies go back there.
pub async fn serve_udp(socket: UdpSocket, handle: ShowHandle, reply_port: Option<u16>) {
    let mut sessions: HashMap<SocketAddr, Session> = HashMap::new();
    let mut updates = handle.subscribe();
    let mut buffer = vec![0_u8; 65_536];
    loop {
        tokio::select! {
            received = socket.recv_from(&mut buffer) => {
                let Ok((length, from)) = received else { continue };
                let key = reply_address(from, None, reply_port);
                let messages = match mazzalab_osc::decode(&buffer[..length]) {
                    Ok(messages) => messages,
                    Err(error) => {
                        debug!(%from, ?error, "undecodable OSC datagram");
                        continue;
                    }
                };
                let session = sessions
                    .entry(key)
                    .or_insert_with(|| Session::new(from));
                for message in messages {
                    let reply = process(&handle, &message, session).await;
                    // After the message: `/udpReplyPort` is answered where it asks.
                    let reply_to = reply_address(from, session.reply_port, reply_port);
                    if let Some(bytes) = reply.as_ref().and_then(encode) {
                        let _ = socket.send_to(&bytes, reply_to).await;
                    }
                }
            }
            update = updates.recv() => match update {
                Ok(Update::Osc(messages)) => {
                    let packets: Vec<Vec<u8>> = messages.iter().filter_map(encode).collect();
                    let visible = |session: &Session| {
                        session.updates
                            && handle.access(session.passcode.as_deref(), session.local).view
                    };
                    for (address, session) in sessions.iter().filter(|(_, session)| visible(session)) {
                        let to = reply_address(*address, session.reply_port, None);
                        for packet in &packets {
                            let _ = socket.send_to(packet, to).await;
                        }
                    }
                }
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            },
        }
    }
}

/// Serves plain-text messages over TCP: one per line, as typed or as a show
/// control system sends a string. Nothing is sent back; it is for commands.
pub async fn serve_text(listener: TcpListener, handle: ShowHandle) {
    loop {
        match listener.accept().await {
            Ok((stream, peer)) => {
                debug!(%peer, "plain-text client connected");
                tokio::spawn(text_connection(stream, peer, handle.clone()));
            }
            Err(error) => warn!(%error, "plain-text accept failed"),
        }
    }
}

/// The longest line read; a longer one is cut off.
const MAX_LINE: usize = 8192;

async fn text_connection(mut stream: TcpStream, peer: SocketAddr, handle: ShowHandle) {
    let mut session = Session::new(peer);
    let mut pending: Vec<u8> = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        let length = match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(length) => length,
        };
        for byte in &buffer[..length] {
            // A line ends at a line feed or a carriage return.
            if *byte == b'\n' || *byte == b'\r' {
                let line = String::from_utf8_lossy(&pending).into_owned();
                pending.clear();
                if let Some(message) = mazzalab_osc::parse_text(&line) {
                    let _ = process(&handle, &message, &mut session).await;
                }
            } else if pending.len() < MAX_LINE {
                pending.push(*byte);
            }
        }
    }
}

pub async fn serve_tcp(listener: TcpListener, handle: ShowHandle) {
    loop {
        match listener.accept().await {
            Ok((stream, peer)) => {
                debug!(%peer, "OSC TCP client connected");
                tokio::spawn(tcp_connection(stream, peer, handle.clone()));
            }
            Err(error) => warn!(%error, "OSC TCP accept failed"),
        }
    }
}

async fn tcp_connection(stream: TcpStream, peer: SocketAddr, handle: ShowHandle) {
    let (mut reader, mut writer) = stream.into_split();
    let mut decoder = slip::Decoder::new();
    let mut session = Session::new(peer);
    let mut updates = handle.subscribe();
    let mut buffer = [0_u8; 8192];
    loop {
        tokio::select! {
            read = reader.read(&mut buffer) => {
                let length = match read {
                    Ok(0) | Err(_) => break,
                    Ok(length) => length,
                };
                for frame in decoder.push(&buffer[..length]) {
                    let Ok(messages) = mazzalab_osc::decode(&frame) else { continue };
                    for message in messages {
                        if let Some(bytes) = process(&handle, &message, &mut session)
                            .await
                            .as_ref()
                            .and_then(encode)
                            && writer.write_all(&slip::encode(&bytes)).await.is_err()
                        {
                            return;
                        }
                    }
                }
            }
            update = updates.recv() => match update {
                Ok(Update::Osc(messages))
                    if session.updates
                        && handle.access(session.passcode.as_deref(), session.local).view =>
                {
                    for bytes in messages.iter().filter_map(encode) {
                        if writer.write_all(&slip::encode(&bytes)).await.is_err() {
                            return;
                        }
                    }
                }
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            },
        }
    }
}
