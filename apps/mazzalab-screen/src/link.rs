//! The connection to the show: what the stage shows, and what it says back.

use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mazzalab_core::CueId;
use mazzalab_video::StageState;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error, Message};

/// What the stages showed when the last message came in.
#[derive(Debug, Clone)]
pub struct Received {
    pub state: StageState,
    pub at: Instant,
}

impl Received {
    /// The show's clock now: the server's `now` when this came, and the time
    /// that has gone by since.
    pub fn now(&self) -> f64 {
        self.state.now + self.at.elapsed().as_secs_f64()
    }
}

#[derive(Debug, Default)]
struct Shared {
    stage: Mutex<Option<Received>>,
    stop: AtomicBool,
    next_id: AtomicU64,
}

/// A connection to a server, kept up on a thread of its own: it comes back
/// by itself when the server goes away and returns.
#[derive(Debug)]
pub struct Link {
    shared: Arc<Shared>,
    outgoing: Sender<String>,
    thread: Option<JoinHandle<()>>,
}

/// The address of a server's WebSocket: `server` is what a person types,
/// `host:port` or a `http://` address.
pub fn websocket_url(server: &str, passcode: Option<&str>) -> String {
    let base = base_url(server);
    let host = base.strip_prefix("http://").unwrap_or(&base);
    let mut url = format!("ws://{host}/ws");
    if let Some(code) = passcode {
        url.push_str("?passcode=");
        url.push_str(&encode(code));
    }
    url
}

/// The server's HTTP address with no trailing slash.
pub fn base_url(server: &str) -> String {
    let server = server.trim().trim_end_matches('/');
    if server.contains("://") {
        server.to_owned()
    } else {
        format!("http://{server}")
    }
}

/// The address of the file of a cue.
pub fn media_url(server: &str, cue: CueId, passcode: Option<&str>) -> String {
    let mut url = format!("{}/api/cue-media?cue={cue}", base_url(server));
    if let Some(code) = passcode {
        url.push_str("&passcode=");
        url.push_str(&encode(code));
    }
    url
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

impl Link {
    pub fn connect(server: &str, passcode: Option<&str>) -> Self {
        let shared = Arc::new(Shared::default());
        let (outgoing, queue) = channel();
        let url = websocket_url(server, passcode);
        let thread = std::thread::Builder::new()
            .name("mazzalab-link".into())
            .spawn({
                let shared = shared.clone();
                move || run(&url, &shared, &queue)
            })
            .ok();
        Self {
            shared,
            outgoing,
            thread,
        }
    }

    /// What the stages showed at the last message, if one has come.
    pub fn latest(&self) -> Option<Received> {
        self.shared
            .stage
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Tells the show that the file of `cue` has played to its end.
    pub fn ended(&self, cue: CueId) {
        let id = self.shared.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.outgoing.send(format!(
            r#"{{"type":"stage_ended","id":{id},"cue":"{cue}"}}"#
        ));
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(url: &str, shared: &Shared, queue: &Receiver<String>) {
    while !shared.stop.load(Ordering::Relaxed) {
        if let Ok((mut socket, _)) = tungstenite::connect(url) {
            if let MaybeTlsStream::Plain(stream) = socket.get_mut() {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
                let _ = stream.set_nodelay(true);
            }
            if !talk(&mut socket, shared, queue) {
                return;
            }
        }
        // Not connected (yet): try again soon.
        for _ in 0..10 {
            if shared.stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Reads and writes until the connection ends; `false` to stop for good.
fn talk(
    socket: &mut tungstenite::WebSocket<MaybeTlsStream<TcpStream>>,
    shared: &Shared,
    queue: &Receiver<String>,
) -> bool {
    loop {
        if shared.stop.load(Ordering::Relaxed) {
            return false;
        }
        while let Ok(text) = queue.try_recv() {
            if socket.send(Message::text(text)).is_err() {
                return true;
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                if let Some(state) = read_stage(text.as_str()) {
                    *shared.stage.lock().unwrap_or_else(PoisonError::into_inner) = Some(Received {
                        state,
                        at: Instant::now(),
                    });
                }
            }
            Ok(Message::Close(_)) => return true,
            Ok(_) => {}
            Err(Error::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return true,
        }
    }
}

/// The stages' state in a message from the server, if that is what it is.
pub fn read_stage(text: &str) -> Option<StageState> {
    // The other messages (the whole show, say) are not worth reading.
    if !text.starts_with(r#"{"type":"stage""#) {
        return None;
    }
    serde_json::from_str(text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_made_from_what_a_person_types() {
        assert_eq!(
            websocket_url("10.0.0.5:53080", None),
            "ws://10.0.0.5:53080/ws"
        );
        assert_eq!(
            websocket_url("http://show.local:1/", Some("a b&c")),
            "ws://show.local:1/ws?passcode=a%20b%26c"
        );
        let cue = CueId::from_u128(7);
        assert_eq!(
            media_url("host:9", cue, Some("x")),
            format!("http://host:9/api/cue-media?cue={cue}&passcode=x")
        );
    }

    #[test]
    fn only_the_stage_message_is_read() {
        let state = r#"{"type":"stage","now":12.5,"stages":[{"name":"Main","width":1920,"height":1080}],"items":[]}"#;
        let read = read_stage(state).unwrap();
        assert_eq!(read.now, 12.5);
        assert_eq!(read.stages[0].width, 1920);
        assert!(read_stage(r#"{"type":"status","status":{}}"#).is_none());
        let received = Received {
            state: read,
            at: Instant::now() - Duration::from_secs(2),
        };
        assert!(received.now() >= 14.5);
    }
}
