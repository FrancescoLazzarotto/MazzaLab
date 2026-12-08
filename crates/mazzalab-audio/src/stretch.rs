//! Time-stretching that keeps the pitch: the sound plays faster or slower
//! without getting higher or lower.
//!
//! Waveform-similarity overlap-add (WSOLA). The sound is cut into windows
//! that overlap by half and laid down again at a steady spacing (the
//! *synthesis hop*), taken from the input at a spacing the speed sets (the
//! *analysis hop*). Each window starts not exactly where the speed says but
//! where, within a short reach, the input looks most like what the last
//! window left off with, so the joins do not break the waveform.
//!
//! It works on a stream, one frame at a time, and does all its allocating when
//! it is made: it is made to run on the audio thread.

use crate::mixer::MAX_CHANNELS;

/// What the stretcher asks its source for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Input {
    Frame([f32; MAX_CHANNELS]),
    /// Nothing yet: ask again later.
    Starved,
    /// No more.
    Drained,
}

/// What it gives back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Output {
    Frame([f32; MAX_CHANNELS]),
    Starved,
    Drained,
}

/// The slowest and fastest speeds it works at; outside them the sound is
/// played with the pitch following the speed.
pub(crate) const MIN_RATE: f64 = 0.25;
pub(crate) const MAX_RATE: f64 = 4.0;

/// The search for the best join looks at every this-many samples.
const DECIMATION: usize = 4;

pub(crate) struct Stretcher {
    channels: usize,
    /// Input frames consumed per output frame.
    rate: f64,
    /// The window, in frames; the hop is half of it.
    window_len: usize,
    hop: usize,
    /// How far from the nominal place a window may start.
    reach: usize,
    window: Vec<f32>,
    /// The input kept, interleaved, starting at the absolute frame `base`.
    input: Vec<f32>,
    /// The same, one value per frame (the mean of the channels), for the search.
    mono: Vec<f32>,
    base: u64,
    held: usize,
    capacity: usize,
    /// The absolute frame where the real input ended, once it has.
    end: Option<u64>,
    /// Overlap-add of the windows being laid down, interleaved.
    accumulator: Vec<f32>,
    /// Finished output waiting to be handed out, interleaved.
    ready: Vec<f32>,
    ready_at: usize,
    ready_len: usize,
    /// Where the next window would start at this speed.
    nominal: f64,
    /// Where the window laid down last started.
    previous: Option<u64>,
    finished: bool,
}

impl Stretcher {
    /// A stretcher for sound of `channels` channels at `sample_rate`, played
    /// at `rate` times the speed.
    pub(crate) fn new(channels: usize, sample_rate: u32, rate: f64) -> Self {
        let channels = channels.clamp(1, MAX_CHANNELS);
        // About 40 ms, a multiple of 8 so that the halves and the decimation come out whole.
        let window_len = (((f64::from(sample_rate) * 0.04) as usize) / 8 * 8).max(256);
        let hop = window_len / 2;
        let reach = window_len / 4;
        let capacity = window_len * 3;
        // Hann, periodic: the halves of two windows half a window apart add up to one.
        let window = (0..window_len)
            .map(|i| {
                let phase = std::f64::consts::TAU * i as f64 / window_len as f64;
                (0.5 - 0.5 * phase.cos()) as f32
            })
            .collect();
        Self {
            channels,
            rate: rate.clamp(MIN_RATE, MAX_RATE),
            window_len,
            hop,
            reach,
            window,
            input: vec![0.0; capacity * channels],
            mono: vec![0.0; capacity],
            base: 0,
            held: 0,
            capacity,
            end: None,
            accumulator: vec![0.0; window_len * channels],
            ready: vec![0.0; hop * channels],
            ready_at: 0,
            ready_len: 0,
            nominal: 0.0,
            previous: None,
            finished: false,
        }
    }

    /// The next frame of the stretched sound, taking frames from `source` as
    /// it needs them.
    pub(crate) fn next(&mut self, source: &mut impl FnMut() -> Input) -> Output {
        loop {
            if self.ready_at < self.ready_len {
                let mut frame = [0.0; MAX_CHANNELS];
                let from = self.ready_at * self.channels;
                frame[..self.channels].copy_from_slice(&self.ready[from..from + self.channels]);
                self.ready_at += 1;
                return Output::Frame(frame);
            }
            if self.finished {
                return Output::Drained;
            }
            if !self.lay_down(source) {
                return Output::Starved;
            }
        }
    }

    /// Lays down the next window and readies the half of the output that is
    /// complete. `false` when the source has nothing yet: nothing changed,
    /// and calling again carries on.
    fn lay_down(&mut self, source: &mut impl FnMut() -> Input) -> bool {
        let nominal = self.nominal.round().max(0.0) as u64;
        // Where the sound would carry on from, were the last window continued.
        let target = self.previous.map(|start| start + self.hop as u64);
        let low = nominal.saturating_sub(self.reach as u64);
        let high = nominal + self.reach as u64;
        let keep_from = target.map_or(low, |target| target.min(low));
        let upto = target.map_or(high, |target| target.max(high)) + self.window_len as u64;
        if let Some(end) = self.end
            && nominal >= end
        {
            // Nothing left to start a window on: let the last one fade out.
            self.release_tail();
            return true;
        }
        self.discard_before(keep_from);
        if !self.fill(upto, keep_from, source) {
            return false;
        }
        let start = match target {
            // The very first window starts at the start.
            None => 0,
            Some(target) => self.best_start(target, low, high),
        };
        self.add_window(start, target.is_none());
        self.previous = Some(start);
        self.nominal += self.hop as f64 * self.rate;
        true
    }

    /// Hands out what the windows have not covered twice and nothing more.
    fn release_tail(&mut self) {
        let frames = self.hop;
        self.ready[..frames * self.channels]
            .copy_from_slice(&self.accumulator[..frames * self.channels]);
        self.accumulator.fill(0.0);
        self.ready_at = 0;
        self.ready_len = frames;
        self.finished = true;
    }

    /// Drops the input before the absolute frame `from`, which is no use now.
    fn discard_before(&mut self, from: u64) {
        if from <= self.base {
            return;
        }
        let drop = ((from - self.base) as usize).min(self.held);
        if drop > 0 {
            self.input
                .copy_within(drop * self.channels..self.held * self.channels, 0);
            self.mono.copy_within(drop..self.held, 0);
            self.held -= drop;
            self.base += drop as u64;
        }
    }

    /// Reads input until the absolute frame `upto` is held (or the input
    /// has ended, when silence stands in for what is missing). Frames before
    /// `keep_from` are read and let go.
    fn fill(&mut self, upto: u64, keep_from: u64, source: &mut impl FnMut() -> Input) -> bool {
        while self.base + (self.held as u64) < upto {
            let frame = match self.end {
                Some(_) => [0.0; MAX_CHANNELS],
                None => match source() {
                    Input::Frame(frame) => frame,
                    Input::Starved => return false,
                    Input::Drained => {
                        self.end = Some(self.base + self.held as u64);
                        continue;
                    }
                },
            };
            let at = self.base + self.held as u64;
            if at < keep_from {
                // Nobody will look at it (the speed is fast, and skips input).
                self.base += 1;
                continue;
            }
            if self.held == self.capacity {
                // Not meant to happen; make room rather than overrun.
                let drop = self.window_len;
                self.input
                    .copy_within(drop * self.channels..self.held * self.channels, 0);
                self.mono.copy_within(drop..self.held, 0);
                self.held -= drop;
                self.base += drop as u64;
            }
            let slot = self.held;
            self.input[slot * self.channels..(slot + 1) * self.channels]
                .copy_from_slice(&frame[..self.channels]);
            self.mono[slot] = frame[..self.channels].iter().sum::<f32>() / self.channels as f32;
            self.held += 1;
        }
        true
    }

    /// The mean of the channels at an absolute frame.
    fn mono_at(&self, at: u64) -> f32 {
        at.checked_sub(self.base)
            .and_then(|index| self.mono.get(index as usize))
            .copied()
            .unwrap_or(0.0)
    }

    /// The start in `low..=high` whose sound looks most like what follows
    /// `target`.
    fn best_start(&self, target: u64, low: u64, high: u64) -> u64 {
        let points = self.window_len / DECIMATION;
        let score = |start: u64| -> f64 {
            let mut dot = 0.0_f64;
            let mut energy = 0.0_f64;
            for point in 0..points {
                let offset = (point * DECIMATION) as u64;
                let candidate = f64::from(self.mono_at(start + offset));
                dot += candidate * f64::from(self.mono_at(target + offset));
                energy += candidate * candidate;
            }
            // Normalised, so that a loud stretch is not preferred for being loud.
            dot / (energy + 1.0e-9).sqrt()
        };
        // Coarse, every few frames; then fine round the best.
        let mut best = (f64::NEG_INFINITY, low.max(self.base));
        let mut start = low.max(self.base);
        while start <= high {
            let value = score(start);
            if value > best.0 {
                best = (value, start);
            }
            start += DECIMATION as u64;
        }
        let around = best.1;
        let mut fine = best;
        for candidate in around.saturating_sub(DECIMATION as u64 - 1)..around + DECIMATION as u64 {
            if candidate < low.max(self.base) || candidate > high {
                continue;
            }
            let value = score(candidate);
            if value > fine.0 {
                fine = (value, candidate);
            }
        }
        fine.1
    }

    /// Adds the window that starts at the absolute frame `start` into the
    /// accumulator and moves the finished half to the output.
    fn add_window(&mut self, start: u64, first: bool) {
        let channels = self.channels;
        for frame in 0..self.window_len {
            // The first window has nothing before it to fade out of.
            let weight = if first && frame < self.hop {
                1.0
            } else {
                self.window[frame]
            };
            let at = start + frame as u64;
            let index = at.checked_sub(self.base).map(|index| index as usize);
            for channel in 0..channels {
                let sample = index
                    .filter(|&index| index < self.held)
                    .map_or(0.0, |index| self.input[index * channels + channel]);
                self.accumulator[frame * channels + channel] += sample * weight;
            }
        }
        let done = self.hop * channels;
        self.ready[..done].copy_from_slice(&self.accumulator[..done]);
        self.accumulator.copy_within(done.., 0);
        let keep = (self.window_len - self.hop) * channels;
        self.accumulator[keep..].fill(0.0);
        self.ready_at = 0;
        self.ready_len = self.hop;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    fn sine(hz: f64, seconds: f64) -> Vec<f32> {
        (0..(f64::from(RATE) * seconds) as usize)
            .map(|i| (std::f64::consts::TAU * hz * i as f64 / f64::from(RATE)).sin() as f32 * 0.5)
            .collect()
    }

    /// Runs `input` (mono) through a stretcher at `rate`; `starve_every`
    /// makes the source say "not yet" now and then.
    fn run(input: &[f32], rate: f64, starve_every: usize) -> Vec<f32> {
        let mut stretcher = Stretcher::new(1, RATE, rate);
        let mut position = 0;
        let mut calls = 0;
        let mut output = Vec::new();
        let mut guard = 0;
        loop {
            guard += 1;
            assert!(guard < 10_000_000, "never ends");
            let mut source = || {
                calls += 1;
                if starve_every > 0 && calls % starve_every == 0 {
                    return Input::Starved;
                }
                match input.get(position) {
                    Some(&sample) => {
                        position += 1;
                        let mut frame = [0.0; MAX_CHANNELS];
                        frame[0] = sample;
                        Input::Frame(frame)
                    }
                    None => Input::Drained,
                }
            };
            match stretcher.next(&mut source) {
                Output::Frame(frame) => output.push(frame[0]),
                Output::Starved => {}
                Output::Drained => break,
            }
        }
        output
    }

    /// Upward zero crossings per second: the pitch of a clean tone.
    fn pitch(samples: &[f32]) -> f64 {
        let crossings = samples
            .windows(2)
            .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0)
            .count();
        crossings as f64 / (samples.len() as f64 / f64::from(RATE))
    }

    #[test]
    fn faster_is_shorter_and_slower_is_longer_at_the_same_pitch() {
        let input = sine(440.0, 2.0);
        for (rate, expected) in [(2.0, 1.0), (0.5, 4.0), (1.25, 1.6), (0.8, 2.5)] {
            let output = run(&input, rate, 0);
            let seconds = output.len() as f64 / f64::from(RATE);
            assert!(
                (seconds - expected).abs() < 0.12,
                "rate {rate}: {seconds} s, wanted about {expected}"
            );
            // The middle, away from the ends.
            let middle = &output[output.len() / 4..output.len() * 3 / 4];
            assert!(
                (pitch(middle) - 440.0).abs() < 6.0,
                "rate {rate}: pitch {}",
                pitch(middle)
            );
        }
    }

    #[test]
    fn a_stretched_tone_stays_a_clean_tone() {
        // Stitched badly, the joins would make steps; the level stays about even.
        let output = run(&sine(220.0, 2.0), 1.5, 0);
        let middle = &output[output.len() / 4..output.len() * 3 / 4];
        let steps = middle
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0_f32, f32::max);
        // A 220 Hz tone of amplitude 0.5 moves at most about 0.016 a sample.
        assert!(steps < 0.05, "a join broke the wave: {steps}");
        let peak = middle
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        assert!((0.4..=0.6).contains(&peak), "level drifted: {peak}");
    }

    #[test]
    fn at_normal_speed_the_sound_comes_through_as_it_is() {
        let input = sine(330.0, 1.0);
        let output = run(&input, 1.0, 0);
        let length = input.len().min(output.len()) - 2000;
        let worst = (0..length)
            .map(|i| (input[i] - output[i]).abs())
            .fold(0.0_f32, f32::max);
        assert!(worst < 0.01, "differs by {worst}");
    }

    #[test]
    fn a_source_that_is_not_always_ready_changes_nothing() {
        let input = sine(440.0, 1.0);
        assert_eq!(run(&input, 1.4, 0), run(&input, 1.4, 7));
    }

    #[test]
    fn speeds_outside_the_range_are_kept_inside() {
        let input = sine(440.0, 1.0);
        let output = run(&input, 40.0, 0);
        // At the fastest it handles, 4x: a quarter as long.
        let seconds = output.len() as f64 / f64::from(RATE);
        assert!((seconds - 0.25).abs() < 0.12, "{seconds}");
    }

    #[test]
    fn silence_and_the_end_of_the_input_end_cleanly() {
        assert!(run(&[], 1.5, 0).len() < 2000);
        let output = run(&vec![0.0; 10_000], 0.7, 0);
        assert!(output.iter().all(|sample| *sample == 0.0));
    }
}
