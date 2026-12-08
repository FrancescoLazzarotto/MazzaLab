//! Every common audio format opens, has the right length and decodes to a
//! sound that is not silence. The files are made by FFmpeg, so the test is
//! skipped where none runs, unless `MAZZALAB_REQUIRE_FFMPEG` says it must not
//! be (CI on Linux).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// `(file name, output arguments)` for a second of a 440 Hz tone, in stereo
/// at 44.1 kHz.
const FORMATS: &[(&str, &[&str])] = &[
    ("tone.wav", &["-c:a", "pcm_s16le"]),
    ("tone24.wav", &["-c:a", "pcm_s24le"]),
    ("tone.aiff", &["-c:a", "pcm_s16be"]),
    ("tone.flac", &["-c:a", "flac"]),
    ("tone.mp3", &["-c:a", "libmp3lame"]),
    ("tone.ogg", &["-c:a", "libvorbis"]),
    ("tone.m4a", &["-c:a", "aac"]),
    ("tone.aac", &["-c:a", "aac", "-f", "adts"]),
    ("tone.opus", &["-c:a", "libopus"]),
    // The sound of a video file.
    (
        "clip.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=64x64:d=1",
            "-c:v",
            "mpeg4",
            "-c:a",
            "aac",
            "-shortest",
        ],
    ),
    (
        "clip.mov",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=64x64:d=1",
            "-c:v",
            "mpeg4",
            "-c:a",
            "pcm_s16le",
            "-shortest",
        ],
    ),
];

fn ffmpeg_runs() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn make(dir: &Path, name: &str, output: &[&str]) -> Result<PathBuf, String> {
    let path = dir.join(name);
    let mut command = Command::new("ffmpeg");
    command
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1:sample_rate=44100",
        ])
        .args(output)
        .arg(&path)
        .stdout(Stdio::null());
    // A second input (the video of a clip) comes after the sound's.
    let result = command.output().map_err(|error| error.to_string())?;
    if result.status.success() {
        Ok(path)
    } else {
        Err(String::from_utf8_lossy(&result.stderr).trim().to_owned())
    }
}

#[test]
fn common_audio_formats_open_have_a_length_and_decode_to_sound() {
    if !ffmpeg_runs() {
        assert!(
            std::env::var_os("MAZZALAB_REQUIRE_FFMPEG").is_none_or(|value| value.is_empty()),
            "MAZZALAB_REQUIRE_FFMPEG is set but no FFmpeg runs"
        );
        eprintln!("skipped: no FFmpeg that runs");
        return;
    }
    let dir = std::env::temp_dir().join(format!("mazzalab-formats-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mut problems = Vec::new();
    for (name, output) in FORMATS {
        let path = match make(&dir, name, output) {
            Ok(path) => path,
            // This FFmpeg was built without the encoder: nothing to say about our side.
            Err(reason) => {
                eprintln!("{name}: not made here ({reason})");
                continue;
            }
        };
        let checked = (|| -> Result<(), String> {
            let info = mazzalab_audio::probe(&path).map_err(|error| error.to_string())?;
            let length = info.duration.ok_or("no length")?.as_secs_f64();
            if !(0.9..=1.15).contains(&length) {
                return Err(format!("length {length}"));
            }
            let wave = mazzalab_audio::waveform(&path, 20).map_err(|error| error.to_string())?;
            let loudest = wave
                .peaks
                .iter()
                .fold(0.0_f32, |top, peak| top.max(peak.abs()));
            if loudest < 0.2 {
                return Err(format!("decoded to near silence (peak {loudest})"));
            }
            Ok(())
        })();
        match checked {
            Ok(()) => eprintln!("{name}: ok"),
            Err(reason) => problems.push(format!("{name}: {reason}")),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    // On one line: CI annotations only keep the first line of a panic.
    assert!(
        problems.is_empty(),
        "formats that do not work: {}",
        problems.join(" | ")
    );
}
