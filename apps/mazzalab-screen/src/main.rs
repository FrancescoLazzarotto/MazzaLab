//! The mazzalab-screen program: a stage on a window, or in a PNG file.

mod window;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::Parser;
use mazzalab_render::Compositor;
use mazzalab_screen::link::Link;
use mazzalab_screen::scene::{Scene, Source};

#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// The server: an address like `192.168.1.10:53080`.
    #[arg(long, default_value = "127.0.0.1:53080")]
    server: String,
    /// The stage to show.
    #[arg(long, default_value = mazzalab_video::DEFAULT_STAGE)]
    stage: String,
    /// The passcode of the show, if it has any.
    #[arg(long)]
    passcode: Option<String>,
    /// The FFmpeg to decode with, if not the one on the path or in
    /// `MAZZALAB_FFMPEG`.
    #[arg(long)]
    ffmpeg: Option<PathBuf>,
    /// Takes the whole screen it is on.
    #[arg(long)]
    fullscreen: bool,
    /// The display to open on, by the name the system gives it; by default
    /// the one the show assigns to the stage.
    #[arg(long)]
    screen: Option<String>,
    /// Writes one frame as a PNG file and quits, without opening a window.
    #[arg(long, value_name = "FILE")]
    snapshot: Option<PathBuf>,
    /// How long to wait for the pictures to come, for a snapshot.
    #[arg(long, default_value_t = 15.0, value_name = "SECONDS")]
    wait: f64,
    /// Quits by itself after this long.
    #[arg(long, value_name = "SECONDS")]
    exit_after: Option<f64>,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let ffmpeg = args.ffmpeg.clone().or_else(mazzalab_decode::find_ffmpeg);
    let link = Link::connect(&args.server, args.passcode.as_deref());
    let scene = Scene::new(
        &args.stage,
        Source {
            server: args.server.clone(),
            passcode: args.passcode.clone(),
            ffmpeg,
        },
    );
    let result = match &args.snapshot {
        Some(file) => snapshot(&args, &link, scene, file),
        None => window::run(&args, link, scene),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mazzalab-screen: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Waits for the show's pictures, draws one frame without a window and
/// writes it to `file`.
fn snapshot(args: &Args, link: &Link, mut scene: Scene, file: &PathBuf) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs_f64(args.wait.max(0.0));
    let mut compositor: Option<Compositor> = None;
    loop {
        if let Some(received) = link.latest() {
            let now = received.now();
            for cue in scene.advance(&received.state, now) {
                link.ended(cue);
            }
            for problem in scene.take_problems() {
                eprintln!("mazzalab-screen: {problem}");
            }
            if scene.ready(&received.state) || Instant::now() >= deadline {
                let size = received
                    .state
                    .stages
                    .iter()
                    .find(|stage| stage.name == args.stage)
                    .map_or((1920, 1080), |stage| (stage.width, stage.height));
                if compositor.as_ref().map(Compositor::size) != Some(size) {
                    compositor = Some(Compositor::new(size.0, size.1).map_err(|e| e.to_string())?);
                }
                let Some(compositor) = compositor.as_mut() else {
                    continue;
                };
                let layers = scene.layers(&received.state, now);
                let rgba = compositor
                    .render(&layers, [0.0, 0.0, 0.0, 1.0])
                    .map_err(|error| error.to_string())?;
                return write_png(file, size, &rgba);
            }
        } else if Instant::now() >= deadline {
            return Err(format!("no answer from {}", args.server));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn write_png(file: &PathBuf, size: (u32, u32), rgba: &[u8]) -> Result<(), String> {
    let output = std::fs::File::create(file).map_err(|error| error.to_string())?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(output), size.0, size.1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(rgba))
        .map_err(|error| error.to_string())
}
