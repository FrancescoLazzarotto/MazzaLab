//! What a file holds, from what FFmpeg says about it.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::DecodeError;

/// The first video stream of a file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Probe {
    pub width: u32,
    pub height: u32,
    /// Frames a second.
    pub rate: f64,
    /// Seconds, when the file says.
    pub duration: Option<f64>,
}

/// Asks FFmpeg about `source`, a path or a URL.
pub fn probe(ffmpeg: &Path, source: &str) -> Result<Probe, DecodeError> {
    let output = Command::new(ffmpeg)
        .args(["-hide_banner", "-nostdin", "-i"])
        .arg(source)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| DecodeError::Spawn(error.to_string()))?;
    // Without an output file FFmpeg always ends with an error; what it
    // printed about the input is what matters.
    let text = String::from_utf8_lossy(&output.stderr);
    parse(&text, source)
}

fn parse(text: &str, source: &str) -> Result<Probe, DecodeError> {
    if !text.contains("Input #0") {
        return Err(DecodeError::Unreadable(source.to_owned()));
    }
    let video = text
        .lines()
        .find(|line| line.contains("Video:"))
        .ok_or_else(|| DecodeError::NoVideo(source.to_owned()))?;
    // "Video: h264 (High), yuv420p(progressive), 1920x1080 [SAR 1:1 DAR 16:9], 25 fps, 25 tbr"
    let (width, height) = video
        .split([',', ' '])
        .filter_map(|word| word.split_once('x'))
        .find_map(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
        .filter(|(w, h)| *w > 0 && *h > 0)
        .ok_or_else(|| DecodeError::NoVideo(source.to_owned()))?;
    let rate = number_before(video, " fps")
        .or_else(|| number_before(video, " tbr"))
        .filter(|rate| *rate > 0.0)
        .unwrap_or(25.0);
    let duration = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("Duration: "))
        .and_then(|rest| rest.split(',').next())
        .and_then(clock);
    Ok(Probe {
        width,
        height,
        rate,
        duration,
    })
}

/// The number written just before `unit` in `line`.
fn number_before(line: &str, unit: &str) -> Option<f64> {
    let end = line.find(unit)?;
    let start = line[..end]
        .rfind(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map_or(0, |at| at + 1);
    line[start..end].parse().ok()
}

/// `HH:MM:SS.ss` as seconds.
fn clock(text: &str) -> Option<f64> {
    let mut parts = text.trim().split(':');
    let hours: f64 = parts.next()?.parse().ok()?;
    let minutes: f64 = parts.next()?.parse().ok()?;
    let seconds: f64 = parts.next()?.parse().ok()?;
    Some(hours * 3600.0 + minutes * 60.0 + seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'a.mp4':
  Duration: 00:01:02.50, start: 0.000000, bitrate: 2000 kb/s
  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(progressive), 1920x1080 [SAR 1:1 DAR 16:9], 1900 kb/s, 29.97 fps, 29.97 tbr, 30k tbn (default)
  Stream #0:1[0x2](und): Audio: aac (LC), 48000 Hz, stereo, fltp, 128 kb/s (default)
";

    #[test]
    fn it_reads_what_ffmpeg_says() {
        assert_eq!(
            parse(SAMPLE, "a.mp4").unwrap(),
            Probe {
                width: 1920,
                height: 1080,
                rate: 29.97,
                duration: Some(62.5),
            }
        );
    }

    #[test]
    fn it_tells_a_missing_file_from_one_without_video() {
        assert!(matches!(
            parse("a.mp4: No such file or directory", "a.mp4"),
            Err(DecodeError::Unreadable(_))
        ));
        let audio = "Input #0, wav, from 'a.wav':\n  Duration: 00:00:01.00, bitrate: 1 kb/s\n  Stream #0:0: Audio: pcm_s16le, 44100 Hz, stereo\n";
        assert!(matches!(
            parse(audio, "a.wav"),
            Err(DecodeError::NoVideo(_))
        ));
    }

    #[test]
    fn a_real_file_is_probed() {
        let Some((ffmpeg, file)) = crate::testing::sample("probe.mp4", 1) else {
            return;
        };
        let found = probe(&ffmpeg, file.to_str().unwrap()).unwrap();
        assert_eq!((found.width, found.height), (64, 48));
        assert_eq!(found.rate, 10.0);
        assert!((found.duration.unwrap() - 1.0).abs() < 0.2);
        assert!(probe(&ffmpeg, "no-such-file.mp4").is_err());
    }
}
