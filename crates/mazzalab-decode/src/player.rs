//! A video that follows a clock.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::thread::JoinHandle;

use crate::{DecodeError, Decoder, Frame, Probe, probe};

/// Frames decoded ahead of the clock; the decoder waits when they are full.
const AHEAD: usize = 4;
/// How far behind or ahead of the frames the clock may go before the
/// decoder is started again at the new place, in seconds. Going ahead by
/// less than this is cheaper by decoding on.
const JUMP_BACK: f64 = 0.15;
const JUMP_AHEAD: f64 = 1.0;

/// The part of a file a cue plays and how.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    /// Trims, in seconds into the file.
    pub start: f64,
    pub end: Option<f64>,
    /// Plays the region over and over.
    pub looped: bool,
    /// Stays on the last frame when it ends.
    pub hold: bool,
    /// Speed: 2.0 plays twice as fast.
    pub rate: f64,
}

impl Region {
    /// The moment of the file that is on screen `position` seconds into the
    /// action, given how long the file is; `None` once it has played out
    /// (a held region stays on its last frame instead).
    pub fn media_time(&self, position: f64, duration: Option<f64>) -> Option<f64> {
        let travelled = position.max(0.0) * self.rate.max(0.0);
        let Some(end) = self.end.or(duration) else {
            return Some(self.start + travelled);
        };
        let length = end - self.start;
        if length <= 0.0 {
            Some(self.start)
        } else if self.looped {
            Some(self.start + travelled % length)
        } else if travelled < length {
            Some(self.start + travelled)
        } else {
            self.hold.then_some(end)
        }
    }
}

/// One file played on a stage: asked for the picture of a moment, it gives
/// the one that belongs there, decoding ahead on a thread of its own.
#[derive(Debug)]
pub struct Player {
    ffmpeg: PathBuf,
    source: String,
    region: Region,
    info: Probe,
    size: (u32, u32),
    stream: Option<Stream>,
    /// A frame taken from the stream that is still in the future.
    pending: Option<Frame>,
    current: Option<Frame>,
}

#[derive(Debug)]
struct Stream {
    frames: Receiver<Frame>,
    /// Not waited for: it ends at its next send once `frames` is dropped.
    _thread: Option<JoinHandle<()>>,
    /// Where the decoder was started, in the file.
    from: f64,
    /// The moment of the last frame taken from it.
    last: Option<f64>,
    /// It has no more frames: the file is over.
    finished: bool,
}

impl Player {
    /// Opens `source`, a path or a URL. Pictures are no larger than
    /// `limit` (the size of the stage, say), and keep the file's shape.
    pub fn open(
        ffmpeg: &Path,
        source: &str,
        region: Region,
        limit: (u32, u32),
    ) -> Result<Self, DecodeError> {
        let info = probe(ffmpeg, source)?;
        Ok(Self {
            ffmpeg: ffmpeg.to_owned(),
            source: source.to_owned(),
            region,
            info,
            size: fit(info, limit),
            stream: None,
            pending: None,
            current: None,
        })
    }

    pub fn info(&self) -> Probe {
        self.info
    }

    /// Whether the file has played out by `position` seconds into the
    /// action, for a region that is neither looped nor held.
    pub fn finished(&self, position: f64) -> bool {
        self.region
            .media_time(position, self.info.duration)
            .is_none()
    }

    /// The picture for `position` seconds into the action, or `None` until
    /// the decoder has one. Once the file is over the last picture stays.
    pub fn frame_at(&mut self, position: f64) -> Option<&Frame> {
        // Played out: the last picture stays until the show takes it down.
        let Some(wanted) = self.region.media_time(position, self.info.duration) else {
            return self.current.as_ref();
        };
        let half = 0.5 / self.info.rate;
        let restart = match &self.stream {
            None => true,
            Some(stream) => {
                // Judged by where the decoder is, not by what is on show:
                // after a jump the old picture stays until the first new one
                // comes, and the decoder must be left to deliver it.
                let at = stream.last.unwrap_or(stream.from);
                let ahead = if stream.last.is_some() {
                    JUMP_AHEAD
                } else {
                    JUMP_AHEAD + 3.0
                };
                // A decoder at the end of the file has nothing more to give.
                wanted < at - JUMP_BACK || (wanted > at + ahead && !stream.finished)
            }
        };
        if restart {
            self.restart(wanted);
        }
        if let Some(stream) = &mut self.stream {
            loop {
                let frame = match self.pending.take() {
                    Some(frame) => frame,
                    None => match stream.frames.try_recv() {
                        Ok(frame) => {
                            stream.last = Some(frame.time);
                            frame
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            stream.finished = true;
                            break;
                        }
                    },
                };
                if frame.time <= wanted + half {
                    self.current = Some(frame);
                } else {
                    self.pending = Some(frame);
                    break;
                }
            }
        }
        self.current.as_ref()
    }

    fn restart(&mut self, from: f64) {
        self.stream = None;
        self.pending = None;
        // The picture on show stays until a newer one arrives.
        let decoder = Decoder::start(
            &self.ffmpeg,
            &self.source,
            from,
            self.size.0,
            self.size.1,
            self.info.rate.min(60.0),
        );
        let Ok(mut decoder) = decoder else {
            return;
        };
        let (sender, frames) = sync_channel(AHEAD);
        let thread = std::thread::Builder::new()
            .name("mazzalab-decode".into())
            .spawn(move || {
                while let Some(frame) = decoder.next_frame() {
                    if sender.send(frame).is_err() {
                        break;
                    }
                }
            })
            .ok();
        self.stream = Some(Stream {
            frames,
            _thread: thread,
            from,
            last: None,
            finished: false,
        });
    }
}

/// The size to decode at: the file's, made smaller to fit `limit`.
fn fit(info: Probe, limit: (u32, u32)) -> (u32, u32) {
    let scale = (f64::from(limit.0.max(2)) / f64::from(info.width))
        .min(f64::from(limit.1.max(2)) / f64::from(info.height))
        .min(1.0);
    let even = |value: u32| ((f64::from(value) * scale / 2.0).round() as u32).max(1) * 2;
    (even(info.width), even(info.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGION: Region = Region {
        start: 1.0,
        end: Some(3.0),
        looped: false,
        hold: false,
        rate: 1.0,
    };

    #[test]
    fn the_clock_maps_to_the_file() {
        assert_eq!(REGION.media_time(0.5, Some(10.0)), Some(1.5));
        // Past the end it is over, unless it is held on the last frame.
        assert_eq!(REGION.media_time(9.0, Some(10.0)), None);
        let held = Region {
            hold: true,
            ..REGION
        };
        assert_eq!(held.media_time(9.0, Some(10.0)), Some(3.0));
        // Faster, and looping inside the trims.
        let fast = Region {
            looped: true,
            rate: 2.0,
            ..REGION
        };
        assert_eq!(fast.media_time(0.5, None), Some(2.0));
        assert_eq!(fast.media_time(1.25, None), Some(1.5));
        // Without an end the file's length is used.
        let whole = Region {
            end: None,
            looped: true,
            ..REGION
        };
        assert_eq!(whole.media_time(4.5, Some(5.0)), Some(1.5));
        assert_eq!(whole.media_time(2.0, None), Some(3.0));
    }

    #[test]
    fn pictures_keep_the_shape_and_do_not_grow() {
        let info = |width, height| Probe {
            width,
            height,
            rate: 25.0,
            duration: None,
        };
        assert_eq!(fit(info(1920, 1080), (960, 960)), (960, 540));
        assert_eq!(fit(info(64, 48), (1920, 1080)), (64, 48));
        assert_eq!(fit(info(101, 51), (1920, 1080)), (102, 52));
    }

    #[test]
    fn a_real_file_plays_in_step_with_the_clock() {
        let Some((ffmpeg, file)) = crate::testing::sample("play.mp4", 3) else {
            return;
        };
        let region = Region {
            start: 0.0,
            end: None,
            looped: true,
            hold: false,
            rate: 1.0,
        };
        let mut player =
            Player::open(&ffmpeg, file.to_str().unwrap(), region, (1920, 1080)).unwrap();
        assert_eq!(player.info().duration.map(f64::round), Some(3.0));

        // Waits for the decoder to catch up with a moment.
        let wait = |player: &mut Player, position: f64, expected: f64| {
            for _ in 0..200 {
                if let Some(frame) = player.frame_at(position)
                    && (frame.time - expected).abs() < 0.11
                {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            panic!("no frame near {expected}");
        };
        wait(&mut player, 0.0, 0.0);
        let frame = player.frame_at(0.0).unwrap();
        assert_eq!((frame.width, frame.height), (64, 48));
        assert_eq!(frame.rgba.len(), 64 * 48 * 4);
        assert!(frame.rgba.chunks(4).all(|pixel| pixel[3] == 255));

        // Decoding on, jumping ahead, jumping back and looping.
        wait(&mut player, 0.5, 0.5);
        wait(&mut player, 2.0, 2.0);
        wait(&mut player, 0.2, 0.2);
        wait(&mut player, 3.4, 0.4);
    }
}
