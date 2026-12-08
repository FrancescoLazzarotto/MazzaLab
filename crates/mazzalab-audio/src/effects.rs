//! Processors on the mix of the outputs: an equalizer, a compressor, a
//! limiter and an echo. They are built away from the audio thread, which is
//! given the finished chain and only runs it: nothing here allocates once a
//! chain exists.

use mazzalab_core::{EffectKind, EqBand, EqShape, MAX_ECHO_MS, MAX_EQ_BANDS, OutputEffect};

use crate::mixer::MAX_OUTPUTS;

/// A processor working on a block of interleaved samples, in place.
trait Effect: Send {
    fn process(&mut self, block: &mut [f32], channels: usize);
}

struct Slot {
    bypass: bool,
    effect: Box<dyn Effect>,
}

/// The effects of the show, in order.
pub(crate) struct Chain {
    slots: Vec<Slot>,
}

impl std::fmt::Debug for Chain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Chain")
            .field("effects", &self.slots.len())
            .finish()
    }
}

impl Chain {
    /// Builds the chain for a device of `channels` running at `rate`.
    pub(crate) fn build(effects: &[OutputEffect], rate: u32, channels: usize) -> Self {
        let channels = channels.clamp(1, MAX_OUTPUTS);
        let slots = effects
            .iter()
            .map(|effect| Slot {
                bypass: effect.bypass,
                effect: match &effect.kind {
                    EffectKind::Eq { bands } => Box::new(Eq::new(bands, rate, channels)) as Box<_>,
                    EffectKind::Compressor {
                        threshold_db,
                        ratio,
                        attack_ms,
                        release_ms,
                        makeup_db,
                    } => Box::new(Compressor::new(
                        *threshold_db,
                        *ratio,
                        *attack_ms,
                        *release_ms,
                        *makeup_db,
                        rate,
                    )),
                    EffectKind::Limiter {
                        ceiling_db,
                        release_ms,
                    } => Box::new(Limiter::new(*ceiling_db, *release_ms, rate, channels)),
                    EffectKind::Delay {
                        time_ms,
                        feedback,
                        mix,
                    } => Box::new(Echo::new(*time_ms, *feedback, *mix, rate, channels)),
                },
            })
            .collect();
        Self { slots }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub(crate) fn process(&mut self, block: &mut [f32], channels: usize) {
        for slot in &mut self.slots {
            if !slot.bypass {
                slot.effect.process(block, channels);
            }
        }
    }
}

fn gain_of_db(db: f32) -> f32 {
    10_f32.powf(db / 20.0)
}

/// A second-order section: transposed direct form II.
#[derive(Clone, Copy)]
struct Coefficients {
    b: [f64; 3],
    a: [f64; 2],
}

impl Coefficients {
    /// The "Audio EQ Cookbook" filters.
    fn of(band: &EqBand, rate: u32) -> Self {
        let rate = f64::from(rate);
        let frequency = band.frequency.clamp(10.0, rate * 0.45);
        let q = band.q.clamp(0.1, 20.0);
        let gain = band.gain_db.clamp(-24.0, 24.0);
        let w = std::f64::consts::TAU * frequency / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        let a = 10_f64.powf(gain / 40.0);
        let shelf = 2.0 * a.sqrt() * alpha;
        let (b, a_) = match band.shape {
            EqShape::Peak => (
                [1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a],
                [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a],
            ),
            EqShape::LowShelf => (
                [
                    a * ((a + 1.0) - (a - 1.0) * cos + shelf),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - shelf),
                ],
                [
                    (a + 1.0) + (a - 1.0) * cos + shelf,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - shelf,
                ],
            ),
            EqShape::HighShelf => (
                [
                    a * ((a + 1.0) + (a - 1.0) * cos + shelf),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - shelf),
                ],
                [
                    (a + 1.0) - (a - 1.0) * cos + shelf,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - shelf,
                ],
            ),
            EqShape::HighPass => (
                [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0],
                [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
            ),
            EqShape::LowPass => (
                [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0],
                [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
            ),
        };
        Self {
            b: [b[0] / a_[0], b[1] / a_[0], b[2] / a_[0]],
            a: [a_[1] / a_[0], a_[2] / a_[0]],
        }
    }

    fn run(&self, state: &mut [f64; 2], input: f64) -> f64 {
        let output = self.b[0] * input + state[0];
        state[0] = self.b[1] * input - self.a[0] * output + state[1];
        state[1] = self.b[2] * input - self.a[1] * output;
        output
    }
}

/// A parametric equalizer: the same bands on every channel.
struct Eq {
    sections: Vec<Coefficients>,
    /// `state[channel * sections + band]`.
    state: Vec<[f64; 2]>,
}

impl Eq {
    fn new(bands: &[EqBand], rate: u32, channels: usize) -> Self {
        let sections: Vec<Coefficients> = bands
            .iter()
            .take(MAX_EQ_BANDS)
            .map(|band| Coefficients::of(band, rate))
            .collect();
        let state = vec![[0.0; 2]; sections.len() * channels];
        Self { sections, state }
    }
}

impl Effect for Eq {
    fn process(&mut self, block: &mut [f32], channels: usize) {
        let bands = self.sections.len();
        if bands == 0 {
            return;
        }
        for frame in block.chunks_exact_mut(channels) {
            for (channel, sample) in frame.iter_mut().enumerate() {
                let Some(states) = self.state.get_mut(channel * bands..(channel + 1) * bands)
                else {
                    break;
                };
                let mut value = f64::from(*sample);
                for (section, state) in self.sections.iter().zip(states) {
                    value = section.run(state, value);
                }
                *sample = value as f32;
            }
        }
    }
}

/// How far over `threshold` a level is turned down, smoothed by an attack
/// and a release; the loudest channel decides for all.
struct Compressor {
    threshold_db: f32,
    slope: f32,
    attack: f32,
    release: f32,
    makeup_db: f32,
    /// The turning down now, in dB.
    reduction_db: f32,
}

/// The coefficient of a one-pole smoother that moves most of the way in `ms`.
fn smoothing(ms: f64, rate: u32) -> f32 {
    let frames = (ms.max(0.01) * f64::from(rate) / 1000.0).max(1.0);
    (-1.0 / frames).exp() as f32
}

impl Compressor {
    fn new(
        threshold_db: f64,
        ratio: f64,
        attack_ms: f64,
        release_ms: f64,
        makeup_db: f64,
        rate: u32,
    ) -> Self {
        let ratio = ratio.clamp(1.0, 100.0);
        Self {
            threshold_db: threshold_db.clamp(-80.0, 0.0) as f32,
            slope: (1.0 - 1.0 / ratio) as f32,
            attack: smoothing(attack_ms, rate),
            release: smoothing(release_ms, rate),
            makeup_db: makeup_db.clamp(-24.0, 24.0) as f32,
            reduction_db: 0.0,
        }
    }
}

impl Effect for Compressor {
    fn process(&mut self, block: &mut [f32], channels: usize) {
        for frame in block.chunks_exact_mut(channels) {
            let peak = frame
                .iter()
                .fold(0.0_f32, |top, sample| top.max(sample.abs()));
            let level_db = 20.0 * peak.max(1e-6).log10();
            let target = ((level_db - self.threshold_db) * self.slope).max(0.0);
            let coefficient = if target > self.reduction_db {
                self.attack
            } else {
                self.release
            };
            self.reduction_db = target + coefficient * (self.reduction_db - target);
            let gain = gain_of_db(self.makeup_db - self.reduction_db);
            for sample in frame {
                *sample *= gain;
            }
        }
    }
}

/// A limiter that looks ahead: the gain it needs for each incoming frame is
/// spread over the frames before it, so the sound is turned down in time and
/// without a click.
struct Limiter {
    ceiling: f32,
    release: f32,
    /// Frames of lookahead; the audio is delayed by one less.
    span: usize,
    /// The audio waiting, `span` frames of every channel.
    audio: Vec<f32>,
    /// The gain each of the last `span` incoming frames needed.
    needs: Vec<f32>,
    /// The lowest of the needs over the window ending at each of the last
    /// `span` frames, and their sum.
    lows: Vec<f32>,
    lows_sum: f32,
    at: usize,
    gain: f32,
}

impl Limiter {
    fn new(ceiling_db: f64, release_ms: f64, rate: u32, channels: usize) -> Self {
        // About half a millisecond ahead, at least two frames.
        let span = ((f64::from(rate) * 0.0005).round() as usize).max(2);
        Self {
            ceiling: gain_of_db(ceiling_db.clamp(-24.0, 0.0) as f32),
            release: smoothing(release_ms, rate),
            span,
            audio: vec![0.0; span * channels],
            needs: vec![1.0; span],
            lows: vec![1.0; span],
            lows_sum: span as f32,
            at: 0,
            gain: 1.0,
        }
    }
}

impl Effect for Limiter {
    fn process(&mut self, block: &mut [f32], channels: usize) {
        for frame in block.chunks_exact_mut(channels) {
            let peak = frame
                .iter()
                .fold(0.0_f32, |top, sample| top.max(sample.abs()));
            self.needs[self.at] = if peak > self.ceiling {
                self.ceiling / peak
            } else {
                1.0
            };
            let low = self.needs.iter().fold(1.0_f32, |low, need| low.min(*need));
            self.lows_sum += low - self.lows[self.at];
            self.lows[self.at] = low;
            let wanted = (self.lows_sum / self.span as f32).clamp(0.0, 1.0);
            // Down at once (the lookahead already made it gradual), up slowly.
            self.gain = if wanted < self.gain {
                wanted
            } else {
                wanted + self.release * (self.gain - wanted)
            };

            // The frame that comes out is the one that went in `span - 1`
            // frames ago.
            let base = self.at * channels;
            let next = ((self.at + 1) % self.span) * channels;
            self.audio[base..base + channels].copy_from_slice(frame);
            frame.copy_from_slice(&self.audio[next..next + channels]);
            for sample in frame {
                *sample *= self.gain;
            }
            self.at = (self.at + 1) % self.span;
        }
    }
}

/// An echo with feedback.
struct Echo {
    line: Vec<f32>,
    frames: usize,
    at: usize,
    feedback: f32,
    mix: f32,
}

impl Echo {
    fn new(time_ms: f64, feedback: f64, mix: f64, rate: u32, channels: usize) -> Self {
        let frames =
            ((time_ms.clamp(1.0, MAX_ECHO_MS) * f64::from(rate) / 1000.0).round() as usize).max(1);
        Self {
            line: vec![0.0; frames * channels],
            frames,
            at: 0,
            feedback: feedback.clamp(0.0, 0.95) as f32,
            mix: mix.clamp(0.0, 1.0) as f32,
        }
    }
}

impl Effect for Echo {
    fn process(&mut self, block: &mut [f32], channels: usize) {
        for frame in block.chunks_exact_mut(channels) {
            let base = self.at * channels;
            for (channel, sample) in frame.iter_mut().enumerate() {
                let Some(slot) = self.line.get_mut(base + channel) else {
                    break;
                };
                let echo = *slot;
                *slot = *sample + self.feedback * echo;
                *sample += self.mix * echo;
            }
            self.at = (self.at + 1) % self.frames;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn tone(frequency: f32, amplitude: f32, frames: usize, channels: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let sample =
                    amplitude * (i as f32 / RATE as f32 * frequency * std::f32::consts::TAU).sin();
                std::iter::repeat_n(sample, channels)
            })
            .collect()
    }

    /// The highest sample of the second half, once the effect has settled.
    fn settled_peak(block: &[f32]) -> f32 {
        block[block.len() / 2..]
            .iter()
            .fold(0.0, |top, sample| top.max(sample.abs()))
    }

    fn run(kind: EffectKind, mut audio: Vec<f32>, channels: usize) -> Vec<f32> {
        let mut chain = Chain::build(
            &[OutputEffect {
                bypass: false,
                kind,
            }],
            RATE,
            channels,
        );
        for block in audio.chunks_mut(512 * channels) {
            chain.process(block, channels);
        }
        audio
    }

    fn band(shape: EqShape, frequency: f64, gain_db: f64) -> EqBand {
        EqBand {
            shape,
            frequency,
            gain_db,
            q: 1.0,
        }
    }

    #[test]
    fn a_peak_band_lifts_its_frequency_and_leaves_the_rest() {
        let bands = vec![band(EqShape::Peak, 1000.0, 6.0)];
        let at = run(
            EffectKind::Eq {
                bands: bands.clone(),
            },
            tone(1000.0, 0.25, 8000, 2),
            2,
        );
        // +6 dB doubles the amplitude.
        assert!(
            (settled_peak(&at) - 0.5).abs() < 0.02,
            "{}",
            settled_peak(&at)
        );
        let far = run(EffectKind::Eq { bands }, tone(100.0, 0.25, 8000, 2), 2);
        assert!((settled_peak(&far) - 0.25).abs() < 0.02);
    }

    #[test]
    fn a_low_pass_removes_the_high_and_a_high_pass_the_low() {
        let low_pass = vec![band(EqShape::LowPass, 1000.0, 0.0)];
        let treble = run(
            EffectKind::Eq {
                bands: low_pass.clone(),
            },
            tone(8000.0, 0.5, 8000, 1),
            1,
        );
        assert!(settled_peak(&treble) < 0.02, "{}", settled_peak(&treble));
        let bass = run(
            EffectKind::Eq { bands: low_pass },
            tone(100.0, 0.5, 8000, 1),
            1,
        );
        assert!((settled_peak(&bass) - 0.5).abs() < 0.03);
        let high_pass = vec![band(EqShape::HighPass, 1000.0, 0.0)];
        let rumble = run(
            EffectKind::Eq { bands: high_pass },
            tone(60.0, 0.5, 8000, 1),
            1,
        );
        assert!(settled_peak(&rumble) < 0.02);
    }

    #[test]
    fn shelves_move_their_side_by_the_gain() {
        let low = run(
            EffectKind::Eq {
                bands: vec![band(EqShape::LowShelf, 500.0, -12.0)],
            },
            tone(60.0, 0.5, 16000, 1),
            1,
        );
        // -12 dB is a quarter.
        assert!(
            (settled_peak(&low) - 0.125).abs() < 0.01,
            "{}",
            settled_peak(&low)
        );
        let high = run(
            EffectKind::Eq {
                bands: vec![band(EqShape::HighShelf, 4000.0, 6.0)],
            },
            tone(12000.0, 0.25, 16000, 1),
            1,
        );
        assert!(
            (settled_peak(&high) - 0.5).abs() < 0.03,
            "{}",
            settled_peak(&high)
        );
    }

    #[test]
    fn a_compressor_turns_down_what_is_over_the_threshold_by_the_ratio() {
        // A peak at -8 dBFS, 12 dB over -20, at 4:1 comes out 9 dB lower.
        let level = gain_of_db(-8.0);
        let out = run(
            EffectKind::Compressor {
                threshold_db: -20.0,
                ratio: 4.0,
                attack_ms: 1.0,
                release_ms: 50.0,
                makeup_db: 0.0,
            },
            tone(440.0, level, 48_000, 2),
            2,
        );
        let expected = level * gain_of_db(-9.0);
        assert!(
            (settled_peak(&out) - expected).abs() < expected * 0.1,
            "{} against {expected}",
            settled_peak(&out)
        );
        // Under the threshold it is left alone.
        let quiet = run(
            EffectKind::Compressor {
                threshold_db: -20.0,
                ratio: 4.0,
                attack_ms: 1.0,
                release_ms: 50.0,
                makeup_db: 0.0,
            },
            tone(440.0, 0.05, 8000, 1),
            1,
        );
        assert!((settled_peak(&quiet) - 0.05).abs() < 0.001);
    }

    #[test]
    fn a_limiter_never_lets_the_ceiling_through_and_leaves_quiet_sound_alone() {
        let loud = run(
            EffectKind::Limiter {
                ceiling_db: -6.0,
                release_ms: 80.0,
            },
            tone(220.0, 2.0, 24_000, 2),
            2,
        );
        let ceiling = gain_of_db(-6.0);
        let top = loud
            .iter()
            .fold(0.0_f32, |top, sample| top.max(sample.abs()));
        assert!(top <= ceiling * 1.001, "peak {top} over {ceiling}");
        assert!(
            settled_peak(&loud) > ceiling * 0.9,
            "it is not pumping to nothing"
        );
        let quiet = run(
            EffectKind::Limiter {
                ceiling_db: -6.0,
                release_ms: 80.0,
            },
            tone(220.0, 0.1, 8000, 1),
            1,
        );
        assert!((settled_peak(&quiet) - 0.1).abs() < 0.002);
    }

    #[test]
    fn an_echo_comes_back_after_its_time_and_goes_round_with_feedback() {
        let mut audio = vec![0.0_f32; 2 * 4800];
        audio[0] = 1.0;
        audio[1] = 1.0;
        let out = run(
            EffectKind::Delay {
                time_ms: 20.0,
                feedback: 0.5,
                mix: 1.0,
            },
            audio,
            2,
        );
        // 20 ms at 48 kHz is 960 frames.
        assert_eq!(out[0], 1.0);
        assert!((out[2 * 960] - 1.0).abs() < 1e-6);
        assert!((out[2 * 1920] - 0.5).abs() < 1e-6);
        assert_eq!(out[2 * 500], 0.0);
    }

    #[test]
    fn a_bypassed_effect_does_nothing_and_an_empty_chain_is_empty() {
        let mut chain = Chain::build(
            &[OutputEffect {
                bypass: true,
                kind: EffectKind::Limiter {
                    ceiling_db: -20.0,
                    release_ms: 10.0,
                },
            }],
            RATE,
            1,
        );
        let mut block = vec![1.0_f32; 64];
        chain.process(&mut block, 1);
        assert!(block.iter().all(|sample| *sample == 1.0));
        assert!(Chain::build(&[], RATE, 2).is_empty());
    }
}
