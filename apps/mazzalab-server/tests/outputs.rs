//! Restarting an output opens its devices again without stopping the server:
//! the show, its clients and the other outputs carry on.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use mazzalab_core::Workspace;
use mazzalab_engine::Event;
use mazzalab_server::{NoticeLevel, Output, ServerConfig, Update};
use mazzalab_show::Show;
use serde_json::Value;
use tokio::time::timeout;
use tower::ServiceExt;

const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// An output that counts how often it was opened again; the second restart
/// finds the device missing.
struct Interface {
    restarts: Arc<AtomicU32>,
}

impl Output for Interface {
    fn handle(&mut self, _: &Show, _: &[Event]) {}

    fn name(&self) -> Option<&'static str> {
        Some("audio")
    }

    fn restart(&mut self, _: &Show) -> Result<(), String> {
        match self.restarts.fetch_add(1, Ordering::SeqCst) {
            0 => Ok(()),
            _ => Err("the interface is not connected".to_owned()),
        }
    }
}

async fn post(app: &axum::Router, uri: &str) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(Request::post(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn an_output_is_restarted_while_the_server_runs() {
    let restarts = Arc::new(AtomicU32::new(0));
    let counted = restarts.clone();
    let server = mazzalab_server::start(
        ServerConfig {
            bind: LOCALHOST,
            osc_port: 0,
            udp_reply_port: None,
            http_port: 0,
            announce: false,
            ..ServerConfig::default()
        },
        Workspace::new("Outputs"),
        move |_| vec![Box::new(Interface { restarts: counted }) as Box<dyn Output>],
    )
    .await
    .unwrap();
    let app = mazzalab_server::router(server.handle.clone(), None);
    let mut updates = server.handle.subscribe();
    assert_eq!(server.handle.outputs().await, ["audio"]);
    let revision = server.handle.snapshot().await.unwrap().revision;

    let (status, _) = post(&app, "/api/outputs/audio/restart").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(restarts.load(Ordering::SeqCst), 1);
    // Operators are told, and the show was not touched.
    let notice = timeout(Duration::from_secs(5), async {
        loop {
            if let Update::Notice(notice) = updates.recv().await.unwrap() {
                break notice;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(notice.level, NoticeLevel::Info);
    assert!(notice.message.contains("audio"));
    assert_eq!(server.handle.snapshot().await.unwrap().revision, revision);

    // A device that is still missing is said so; so is a name nobody has.
    let (status, body) = post(&app, "/api/outputs/audio/restart").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "the interface is not connected");
    let (status, _) = post(&app, "/api/outputs/lasers/restart").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    server.stop().await;
}
