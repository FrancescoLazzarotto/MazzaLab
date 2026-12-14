//! mazzalab-server entry point
//!
//! Headless show server: runs a show file and exposes OSC and the web API.

use std::net::IpAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use mazzalab_server::{
    AudioBackend, DEFAULT_HTTP_PORT, LightingBackend, LogOutput, LtcBackend, MidiBackend,
    NetworkBackend, Output, ServerConfig, StageBackend,
};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "mazzalab-server",
    version,
    about = "Headless MazzaLab show server"
)]
struct Args {
    /// Show file; created on first save if it does not exist.
    show: PathBuf,
    /// Address to listen on.
    #[arg(long, default_value = "0.0.0.0")]
    bind: IpAddr,
    /// OSC port (UDP and TCP).
    #[arg(long, default_value_t = mazzalab_osc::DEFAULT_PORT)]
    osc_port: u16,
    /// Port on the client's host that UDP replies are sent to.
    #[arg(long, default_value_t = mazzalab_osc::DEFAULT_REPLY_PORT)]
    udp_reply_port: u16,
    /// Port for plain-text messages over TCP, one per line (no replies).
    #[arg(long, default_value_t = mazzalab_osc::DEFAULT_TEXT_PORT)]
    text_port: u16,
    /// Do not listen for plain-text messages.
    #[arg(long)]
    no_text_port: bool,
    /// HTTP / WebSocket port.
    #[arg(long, default_value_t = DEFAULT_HTTP_PORT)]
    http_port: u16,
    /// Directory containing the built web UI.
    #[arg(long)]
    ui_dir: Option<PathBuf>,
    /// Run without audio output.
    #[arg(long)]
    no_audio: bool,
    /// Start from the unsaved changes an earlier session left behind, if
    /// there are any, instead of the show file as it was last saved.
    #[arg(long)]
    recover: bool,
    /// Ask clients on this machine for a passcode too, as for any other
    /// (for a server behind a proxy on the same machine).
    #[arg(long)]
    passcode_local: bool,
    /// Do not announce the server on the local network (mDNS).
    #[arg(long)]
    no_announce: bool,
    /// Run as the hot backup of the server at this address (e.g.
    /// `http://10.0.0.2:53080`, with `?passcode=` if it asks for one):
    /// follow it input by input and take over when it goes silent.
    #[arg(long)]
    follow: Option<String>,
    /// Where a backup keeps the media files it fetches from the main server
    /// (default: next to its show file, or in the temporary folder).
    #[arg(long, requires = "follow")]
    follow_media: Option<PathBuf>,
    /// How long to wait, on Ctrl+C, for the cues that run at the close.
    #[arg(long, default_value_t = 30)]
    close_wait: u64,
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let args = Args::parse();
    // A fault leaves a report beside the show, to be read and sent by hand.
    mazzalab_server::crash::install(
        args.show
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), PathBuf::from)
            .join("crashes"),
    );

    let mut workspace = match mazzalab_server::load_or_create(&args.show) {
        Ok(workspace) => workspace,
        Err(error) => {
            tracing::error!(%error, "cannot open {}", args.show.display());
            return ExitCode::FAILURE;
        }
    };
    let mut recovered = false;
    if let Some(autosaved) = mazzalab_server::recoverable(&args.show) {
        if args.recover {
            tracing::info!("starting from the unsaved changes of an earlier session");
            workspace = autosaved;
            recovered = true;
        } else {
            tracing::warn!(
                "an earlier session left unsaved changes behind; start with --recover to load them"
            );
        }
    }
    // Media paths are relative to the show file's folder.
    let base_dir = args
        .show
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    for (cue, problem) in mazzalab_audio::probe_workspace(&mut workspace, &base_dir) {
        tracing::warn!(%cue, %problem, "audio file unavailable");
    }
    let config = ServerConfig {
        show_path: Some(args.show.clone()),
        bind: args.bind,
        osc_port: args.osc_port,
        udp_reply_port: Some(args.udp_reply_port),
        text_port: (!args.no_text_port).then_some(args.text_port),
        http_port: args.http_port,
        ui_dir: args.ui_dir,
        recovered,
        trust_local: !args.passcode_local,
        follow: args.follow.clone(),
        follow_media: args.follow_media.clone(),
        announce: !args.no_announce,
        ..ServerConfig::default()
    };
    let no_audio = args.no_audio;
    let server = match mazzalab_server::start(config, workspace, move |completion| {
        let mut outputs: Vec<Box<dyn Output>> = vec![
            Box::new(LogOutput),
            Box::new(NetworkBackend::new(completion.clone())),
            Box::new(MidiBackend::new(completion.clone()).with_base_dir(&base_dir)),
            Box::new(LightingBackend::new(completion.clone())),
            Box::new(StageBackend::new()),
        ];
        if !no_audio {
            outputs.push(Box::new(LtcBackend::new(completion.clone())));
            outputs.push(Box::new(AudioBackend::new(&base_dir, completion)));
        }
        outputs
    })
    .await
    {
        Ok(server) => server,
        Err(error) => {
            tracing::error!(%error, "cannot start the server");
            return ExitCode::FAILURE;
        }
    };
    tracing::info!(
        show = %args.show.display(),
        osc = %server.osc_udp,
        http = %server.http,
        "MazzaLab server running; press Ctrl+C to stop"
    );

    let _ = tokio::signal::ctrl_c().await;
    let (ran, finished) = server
        .handle
        .close(std::time::Duration::from_secs(args.close_wait))
        .await;
    if ran > 0 {
        if finished {
            tracing::info!(cues = ran, "the closing cues have ended");
        } else {
            tracing::warn!(cues = ran, "closing without waiting for the closing cues");
        }
    }
    if server
        .handle
        .snapshot()
        .await
        .is_some_and(|snapshot| snapshot.dirty)
    {
        tracing::warn!("the show has unsaved changes");
    }
    server.shutdown();
    ExitCode::SUCCESS
}
