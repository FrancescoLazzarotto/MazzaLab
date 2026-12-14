//! mazzalab-decode
//!
//! Decodes video into pictures by running FFmpeg as a separate process and
//! reading raw frames from its output. Nothing is linked: a machine that
//! shows video natively needs an `ffmpeg` it can run, found by
//! [`find_ffmpeg`], and the licence of FFmpeg stays out of this program.
//!
//! [`Player`] is what stages use: it follows a clock, keeping the frame that
//! belongs to the moment and restarting the decoder where the clock jumps.

mod audio;
mod player;
mod probe;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};

use thiserror::Error;

pub use audio::{AudioProbe, probe_audio, spawn_audio};
pub use player::{Player, Region};
pub use probe::{Probe, probe};

#[derive(Debug, Error)]
pub enum DecodeError {
    #[error("FFmpeg could not be run: {0}")]
    Spawn(String),
    #[error("FFmpeg does not understand \"{0}\"")]
    Unreadable(String),
    #[error("\"{0}\" has no video")]
    NoVideo(String),
}

/// An FFmpeg that runs: the one `MAZZALAB_FFMPEG` names, else one beside the
/// program (`ffmpeg.exe` next to it, or in an `ffmpeg` or `ffmpeg/bin` folder
/// there, which is where an installed copy on Windows can put it, with no
/// need to touch the PATH), else the first `ffmpeg` on the path that answers
/// `-version`. A file by that name that does not run (a stub, a broken
/// install) is passed over.
pub fn find_ffmpeg() -> Option<PathBuf> {
    let from_env = std::env::var_os("MAZZALAB_FFMPEG").map(PathBuf::from);
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let path = std::env::var_os("PATH");
    candidates(from_env, beside.as_deref(), path.as_deref())
        .into_iter()
        .find(|candidate| candidate.is_file() && runs(candidate))
}

/// Where to look for FFmpeg, in order.
fn candidates(
    from_env: Option<PathBuf>,
    beside: Option<&Path>,
    path: Option<&std::ffi::OsStr>,
) -> Vec<PathBuf> {
    let named = |dir: &Path| [dir.join("ffmpeg"), dir.join("ffmpeg.exe")];
    let mut found: Vec<PathBuf> = from_env.into_iter().collect();
    if let Some(dir) = beside {
        for folder in [
            dir.to_path_buf(),
            dir.join("ffmpeg"),
            dir.join("ffmpeg").join("bin"),
        ] {
            found.extend(named(&folder));
        }
    }
    if let Some(paths) = path {
        for dir in std::env::split_paths(paths) {
            found.extend(named(&dir));
        }
    }
    found
}

fn runs(ffmpeg: &Path) -> bool {
    Command::new(ffmpeg)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// One decoded picture: 8-bit RGBA, rows from the top, with the moment of
/// the file it belongs to.
#[derive(Debug, Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Seconds into the file.
    pub time: f64,
}

/// FFmpeg decoding a file from a time, one frame after the other.
#[derive(Debug)]
pub struct Decoder {
    child: Child,
    output: ChildStdout,
    width: u32,
    height: u32,
    rate: f64,
    next: u64,
    start: f64,
}

impl Decoder {
    /// Starts decoding `source` (a path or a URL) at `start` seconds, as
    /// frames of `width`×`height` at `rate` frames a second.
    pub fn start(
        ffmpeg: &Path,
        source: &str,
        start: f64,
        width: u32,
        height: u32,
        rate: f64,
    ) -> Result<Self, DecodeError> {
        let mut child = Command::new(ffmpeg)
            .args(["-v", "error", "-nostdin", "-ss"])
            .arg(format!("{:.3}", start.max(0.0)))
            .arg("-i")
            .arg(source)
            .args(["-an", "-sn", "-vf"])
            .arg(format!("fps={rate:.3},scale={width}:{height}"))
            .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| DecodeError::Spawn(error.to_string()))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| DecodeError::Spawn("no output".into()))?;
        Ok(Self {
            child,
            output,
            width,
            height,
            rate,
            next: 0,
            start,
        })
    }

    /// The next frame, or `None` at the end of the file.
    pub fn next_frame(&mut self) -> Option<Frame> {
        let mut rgba = vec![0; self.width as usize * self.height as usize * 4];
        self.output.read_exact(&mut rgba).ok()?;
        let time = self.start + self.next as f64 / self.rate;
        self.next += 1;
        Some(Frame {
            width: self.width,
            height: self.height,
            rgba,
            time,
        })
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    /// A one second 64×48 test video made by FFmpeg, or `None` where there
    /// is no FFmpeg to make it (the tests that need one are skipped).
    pub fn sample(name: &str, seconds: u32) -> Option<(PathBuf, PathBuf)> {
        let Some(ffmpeg) = super::find_ffmpeg() else {
            // CI says where FFmpeg is installed: there a skip is a failure.
            assert!(
                std::env::var_os("MAZZALAB_REQUIRE_FFMPEG").is_none_or(|value| value.is_empty()),
                "MAZZALAB_REQUIRE_FFMPEG is set but no FFmpeg runs"
            );
            return None;
        };
        let dir = std::env::temp_dir().join(format!("mazzalab-decode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        let file = dir.join(name);
        let made = Command::new(&ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc=size=64x48:rate=10")
            .arg("-t")
            .arg(seconds.to_string())
            .args(["-pix_fmt", "yuv420p"])
            .arg(&file)
            .stdin(Stdio::null())
            .status()
            .ok()?
            .success();
        made.then_some((ffmpeg, file))
    }
}

#[cfg(test)]
mod find_tests {
    use super::*;

    #[test]
    fn ffmpeg_is_looked_for_by_name_then_beside_the_program_then_on_the_path() {
        let path = std::env::join_paths(["/usr/bin", "/opt/bin"]).unwrap();
        let found = candidates(
            Some(PathBuf::from("/chosen/ffmpeg")),
            Some(Path::new("/app")),
            Some(&path),
        );
        assert_eq!(found[0], PathBuf::from("/chosen/ffmpeg"));
        let position = |wanted: &Path| found.iter().position(|p| p == wanted).unwrap();
        let beside = position(&Path::new("/app").join("ffmpeg.exe"));
        let bin = position(
            &Path::new("/app")
                .join("ffmpeg")
                .join("bin")
                .join("ffmpeg.exe"),
        );
        let on_path = position(&Path::new("/usr/bin").join("ffmpeg"));
        assert!(0 < beside && beside < bin && bin < on_path);
        // Nothing to go on: nothing to try.
        assert!(candidates(None, None, None).is_empty());
    }
}
