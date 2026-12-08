//! Every common audio format opens, has the right length and decodes to a
//! sound that is not silence. The files are made by FFmpeg, so the test is
//! skipped where none runs, unless `MAZZALAB_REQUIRE_FFMPEG` says it must not
//! be (CI on Linux).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The output arguments for each format, for a second of a 440 Hz tone at
/// 44.1 kHz (FFmpeg's sine source peaks at 0.125).
const FORMATS: &[(&str, &[&str])] = &[
    ("tone.wav", &["-c:a", "pcm_s16le"]),
    ("tone24.wav", &["-c:a", "pcm_s24le"]),
    ("tone.aiff", &["-c:a", "pcm_s16be"]),
    ("tone.flac", &["-c:a", "flac"]),
    ("tone.mp3", &["-c:a", "libmp3lame"]),
    ("tone.ogg", &["-c:a", "libvorbis"]),
    ("tone.m4a", &["-c:a", "aac"]),
    ("tone.aac", &["-c:a", "aac", "-f", "adts"]),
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

/// Makes the file with FFmpeg and checks it through the decoder. One test
/// per format, so a failure says which format it was.
fn check(name: &str) {
    if !ffmpeg_runs() {
        assert!(
            std::env::var_os("MAZZALAB_REQUIRE_FFMPEG").is_none_or(|value| value.is_empty()),
            "MAZZALAB_REQUIRE_FFMPEG is set but no FFmpeg runs"
        );
        eprintln!("skipped: no FFmpeg that runs");
        return;
    }
    let output = FORMATS
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, output)| *output)
        .unwrap();
    let dir = std::env::temp_dir().join(format!("mazzalab-formats-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = match make(&dir, name, output) {
        Ok(path) => path,
        // This FFmpeg was built without the encoder: nothing to say about our side.
        Err(reason) => {
            eprintln!("{name}: not made here ({reason})");
            return;
        }
    };
    let info = mazzalab_audio::probe(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
    let length = info
        .duration
        .unwrap_or_else(|| panic!("{name}: no length"))
        .as_secs_f64();
    assert!((0.9..=1.15).contains(&length), "{name}: length {length}");
    let wave =
        mazzalab_audio::waveform(&path, 20).unwrap_or_else(|error| panic!("{name}: {error}"));
    let loudest = wave
        .peaks
        .iter()
        .fold(0.0_f32, |top, peak| top.max(peak.abs()));
    assert!(
        loudest > 0.05,
        "{name}: decoded to near silence (peak {loudest})"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

macro_rules! formats {
    ($($test:ident: $name:literal,)*) => {
        $(#[test] fn $test() { check($name); })*
    };
}

/// Opus is the one common format the decoder does not read (symphonia has no
/// Opus decoder). When it starts to, this fails: move it into `formats!`.
#[test]
fn opus_is_not_read_yet() {
    if !ffmpeg_runs() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("mazzalab-formats-{}-opus", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let Ok(path) = make(&dir, "tone.opus", &["-c:a", "libopus"]) else {
        return;
    };
    let opened = mazzalab_audio::probe(&path);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        opened.is_err(),
        "Opus opens now: make it one of the formats"
    );
}

formats! {
    wav_16_bit: "tone.wav",
    wav_24_bit: "tone24.wav",
    aiff: "tone.aiff",
    flac: "tone.flac",
    mp3: "tone.mp3",
    ogg_vorbis: "tone.ogg",
    aac_in_m4a: "tone.m4a",
    aac_adts: "tone.aac",
    sound_of_an_mp4: "clip.mp4",
    sound_of_a_mov: "clip.mov",
}
