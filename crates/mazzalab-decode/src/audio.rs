//! Audio through FFmpeg, for what the program's own decoders do not read
//! (Opus, WMA, AC-3...): what a file holds, and its samples as raw floats.

use std::path::Path;
use std::process::{Child, Command, Stdio};

use crate::DecodeError;

/// The first audio stream of a file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioProbe {
    pub channels: usize,
    pub sample_rate: u32,
    /// Seconds, when the file says.
    pub duration: Option<f64>,
}

/// Asks FFmpeg about the audio of `path`.
pub fn probe_audio(ffmpeg: &Path, path: &Path) -> Result<AudioProbe, DecodeError> {
    let output = Command::new(ffmpeg)
        .args(["-hide_banner", "-nostdin", "-i"])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| DecodeError::Spawn(error.to_string()))?;
    parse_audio(
        &String::from_utf8_lossy(&output.stderr),
        &path.display().to_string(),
    )
}

pub(crate) fn parse_audio(text: &str, source: &str) -> Result<AudioProbe, DecodeError> {
    if !text.contains("Input #0") {
        return Err(DecodeError::Unreadable(source.to_owned()));
    }
    let line = text
        .lines()
        .find(|line| line.contains("Audio:"))
        .ok_or_else(|| DecodeError::Unreadable(source.to_owned()))?;
    // "Stream #0:0: Audio: opus, 48000 Hz, stereo, fltp"
    let fields: Vec<&str> = line
        .split_once("Audio:")
        .map_or("", |(_, rest)| rest)
        .split(',')
        .map(str::trim)
        .collect();
    let sample_rate = fields
        .iter()
        .find_map(|field| field.strip_suffix(" Hz")?.parse::<u32>().ok())
        .filter(|rate| *rate > 0)
        .ok_or_else(|| DecodeError::Unreadable(source.to_owned()))?;
    let channels = fields
        .iter()
        .find_map(|field| channels_of(field))
        .ok_or_else(|| DecodeError::Unreadable(source.to_owned()))?;
    let duration = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("Duration: "))
        .and_then(|rest| rest.split(',').next())
        .and_then(clock);
    Ok(AudioProbe {
        channels,
        sample_rate,
        duration,
    })
}

/// How many channels a layout name says: `mono`, `stereo`, `5.1(side)`, `7.1`, `6 channels`.
fn channels_of(field: &str) -> Option<usize> {
    match field {
        "mono" => return Some(1),
        "stereo" => return Some(2),
        "quad" => return Some(4),
        _ => {}
    }
    if let Some(count) = field.strip_suffix(" channels") {
        return count.parse().ok().filter(|count| *count > 0);
    }
    // "5.1", "5.1(side)", "2.1", "7.1(wide)": the two numbers add up.
    let layout = field.split('(').next()?;
    let (main, low) = layout.split_once('.')?;
    let (main, low) = (main.parse::<usize>().ok()?, low.parse::<usize>().ok()?);
    (main + low > 0 && main + low <= 32).then_some(main + low)
}

/// `HH:MM:SS.ss` as seconds.
fn clock(text: &str) -> Option<f64> {
    let mut parts = text.trim().split(':');
    let hours: f64 = parts.next()?.parse().ok()?;
    let minutes: f64 = parts.next()?.parse().ok()?;
    let seconds: f64 = parts.next()?.parse().ok()?;
    Some(hours * 3600.0 + minutes * 60.0 + seconds)
}

/// FFmpeg decoding the audio of `path` from `start` seconds, as little-endian
/// 32-bit floats, interleaved, in `channels` channels at `sample_rate`, on its
/// standard output.
pub fn spawn_audio(
    ffmpeg: &Path,
    path: &Path,
    start: f64,
    channels: usize,
    sample_rate: u32,
) -> Result<Child, DecodeError> {
    let mut command = Command::new(ffmpeg);
    command.args(["-hide_banner", "-nostdin", "-loglevel", "error"]);
    if start > 0.0 {
        command.arg("-ss").arg(format!("{start:.6}"));
    }
    command
        .arg("-i")
        .arg(path)
        .args(["-vn", "-sn", "-dn", "-f", "f32le", "-ac"])
        .arg(channels.to_string())
        .arg("-ar")
        .arg(sample_rate.to_string())
        .arg("-")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| DecodeError::Spawn(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_ffmpeg_says_about_an_opus_file_is_read() {
        let text = "Input #0, ogg, from 'a.opus':\n  Duration: 00:00:05.02, start: 0.000000, bitrate: 36 kb/s\n  Stream #0:0: Audio: opus, 48000 Hz, stereo, fltp\n";
        let probe = parse_audio(text, "a.opus").unwrap();
        assert_eq!(probe.channels, 2);
        assert_eq!(probe.sample_rate, 48_000);
        assert!((probe.duration.unwrap() - 5.02).abs() < 1e-9);
    }

    #[test]
    fn channel_layouts_are_counted() {
        for (name, count) in [
            ("mono", 1),
            ("stereo", 2),
            ("quad", 4),
            ("5.1", 6),
            ("5.1(side)", 6),
            ("7.1", 8),
            ("2.1", 3),
            ("6 channels", 6),
        ] {
            assert_eq!(channels_of(name), Some(count), "{name}");
        }
        assert_eq!(channels_of("fltp"), None);
        assert_eq!(channels_of("0 channels"), None);
    }

    #[test]
    fn a_file_without_audio_or_unreadable_is_refused() {
        assert!(parse_audio("nothing", "x").is_err());
        let video_only =
            "Input #0, mov, from 'v.mov':\n  Stream #0:0: Video: h264, 1920x1080, 25 fps\n";
        assert!(parse_audio(video_only, "v.mov").is_err());
    }
}
