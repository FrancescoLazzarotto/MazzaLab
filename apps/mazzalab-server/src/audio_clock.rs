//! Keeping the show's time against the audio device's sample clock.
//!
//! The engine runs on the system's monotonic clock. A sound card's own
//! clock runs a little faster or slower than that (tens of parts per
//! million), so over a long show a cue that should end with the music drifts
//! off it. This follows the card: the engine's time is nudged, a hair at a
//! time, toward the audio the device has rendered, so the two never part
//! by more than a few milliseconds. It only ever moves time by tiny steps,
//! and the monotonic clock carries on alone if the device stops, or if
//! there is none.

use std::time::Duration;

/// Engine time is only corrected this often.
const EVERY: i64 = 100_000_000;
/// The largest correction in one step: well under what can be heard.
const MAX_STEP: i64 = 1_000_000;
/// The share of the error corrected in one step is 1 over this: the device
/// reports in whole buffers, so a single reading is noisy, and this smooths
/// it.
const GAIN: i64 = 64;
/// A device this far from the show's time was not running along with it
/// (it reopened, or the machine slept): its clock is taken as it is, not
/// chased.
const REBASE: i64 = 50_000_000;
/// A device that renders nothing for this long has stopped.
const STALL: i64 = 500_000_000;

/// Where the show's time stands against the device's.
#[derive(Debug, Default)]
pub struct AudioClock {
    /// What to add to the device's time to get engine time.
    offset: i64,
    /// The device's time when it last moved, and the engine's at that moment.
    seen: Option<(i64, i64)>,
    /// The engine time of the last correction.
    corrected: i64,
}

fn nanos(time: Duration) -> i64 {
    i64::try_from(time.as_nanos()).unwrap_or(i64::MAX)
}

impl AudioClock {
    /// Starts over: the engine time was set from somewhere else (another
    /// show opened, or this machine took over from the main one).
    pub fn reset(&mut self) {
        self.seen = None;
    }

    /// How far, in nanoseconds, engine time should move now so as to keep
    /// with the device, which has rendered `device` of audio while the
    /// engine stands at `engine`. Zero most of the time.
    pub fn correction(&mut self, engine: Duration, device: Duration) -> i64 {
        let (engine, device) = (nanos(engine), nanos(device));
        let Some((seen_device, seen_engine)) = self.seen else {
            self.rebase(engine, device);
            return 0;
        };
        if device < seen_device {
            // The device was reopened: a new count.
            self.rebase(engine, device);
            return 0;
        }
        if device == seen_device {
            // Nothing rendered: engine time goes on by itself.
            return 0;
        }
        if engine - seen_engine > STALL {
            // It was stopped and is back.
            self.rebase(engine, device);
            return 0;
        }
        self.seen = Some((device, engine));
        if engine - self.corrected < EVERY {
            return 0;
        }
        self.corrected = engine;
        let error = device + self.offset - engine;
        if error.abs() > REBASE {
            self.rebase(engine, device);
            return 0;
        }
        (error / GAIN).clamp(-MAX_STEP, MAX_STEP)
    }

    fn rebase(&mut self, engine: i64, device: i64) {
        self.offset = engine - device;
        self.seen = Some((device, engine));
        self.corrected = engine;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 1_000_000;

    /// Runs `seconds` of a show against a device whose clock is
    /// `ppm` parts per million fast, read every 10 ms like a buffer, and
    /// returns how far engine time ended from the device's.
    fn run(ppm: i64, seconds: i64) -> i64 {
        let mut clock = AudioClock::default();
        // Engine time as the monotonic clock gives it, plus what was moved.
        let mut moved = 0;
        let mut wall = 0;
        let mut end = 0;
        while wall < seconds * 1_000_000_000 {
            wall += 10 * MS;
            let engine = wall + moved;
            let device = wall + wall / 1_000_000 * ppm;
            moved += clock.correction(
                Duration::from_nanos(engine as u64),
                Duration::from_nanos(device as u64),
            );
            end = device - (wall + moved);
        }
        end
    }

    #[test]
    fn engine_time_keeps_with_a_device_that_drifts() {
        for ppm in [100, -100, 400] {
            // An hour, in a few milliseconds of the device.
            let error = run(ppm, 3600).abs();
            assert!(error < 5 * MS, "{ppm} ppm: {error} ns apart");
        }
        // Without drift nothing moves.
        assert_eq!(run(0, 60), 0);
    }

    #[test]
    fn it_never_moves_by_more_than_a_hair() {
        let mut clock = AudioClock::default();
        clock.correction(Duration::from_secs(1), Duration::from_secs(1));
        // 30 ms off, within what is chased, in one look.
        let step = clock.correction(Duration::from_millis(1_200), Duration::from_millis(1_230));
        assert!(step > 0 && step <= MAX_STEP, "{step}");
    }

    #[test]
    fn a_device_far_off_or_restarted_is_not_chased() {
        let mut clock = AudioClock::default();
        let s = Duration::from_secs;
        clock.correction(s(10), s(10));
        let ms = Duration::from_millis;
        // Its count starts again from nothing: taken as it is.
        assert_eq!(clock.correction(s(11), ms(5)), 0);
        // And a moment later it still keeps up.
        assert_eq!(clock.correction(ms(11_200), ms(205)), 0);
        // A jump of a minute: not chased either.
        assert_eq!(clock.correction(ms(11_400), s(60)), 0);
        assert_eq!(clock.correction(ms(11_600), ms(60_200)), 0);
    }

    #[test]
    fn a_stopped_device_leaves_time_to_the_monotonic_clock() {
        let mut clock = AudioClock::default();
        let s = Duration::from_secs;
        clock.correction(s(10), s(10));
        // Nothing rendered for two seconds: no correction.
        for second in 11..13 {
            assert_eq!(clock.correction(s(second), s(10)), 0);
        }
        // It comes back with the engine two seconds on: no chasing.
        assert_eq!(clock.correction(s(13), Duration::from_millis(10_010)), 0);
        assert_eq!(clock.correction(s(14), Duration::from_millis(11_010)), 0);
    }
}
