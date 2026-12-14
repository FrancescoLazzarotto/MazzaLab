//! The real-time mixer. Everything here runs inside the audio callback, so
//! it never allocates, locks or blocks: voices arrive pre-built through a
//! lock-free queue and leave through another one to be dropped elsewhere.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use mazzalab_core::{CueId, FadeCurve};
use rtrb::{Consumer, Producer};

use crate::decode::{DEVAMP_END, DevampControl};
use crate::stretch::{Input, Output, Stretcher};

/// Maximum number of channels read from a source.
pub(crate) const MAX_CHANNELS: usize = 16;
/// Maximum number of output channels a voice can be routed to.
pub(crate) const MAX_OUTPUTS: usize = 64;
/// Maximum number of crosspoints one voice can feed.
pub(crate) const MAX_ROUTES: usize = 256;
/// Levels at or below this are treated as silence.
pub(crate) const SILENT_DB: f32 = -90.0;
/// The loudest a relative fade takes a cue.
const MAX_LEVEL_DB: f32 = 12.0;
/// Short fade applied when a voice is stopped, to avoid clicks.
const DECLICK_SECONDS: f32 = 0.005;

pub(crate) fn db_to_gain(db: f32) -> f32 {
    if db <= SILENT_DB {
        0.0
    } else {
        10_f32.powf(db / 20.0)
    }
}

#[derive(Debug, Clone, Copy)]
struct Ramp {
    from_db: f32,
    to_db: f32,
    total: u32,
    done: u32,
    curve: FadeCurve,
}

/// A level in dB that can glide to a new value. Fades are computed in the
/// dB domain, which sounds even to the ear.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Level {
    db: f32,
    ramp: Option<Ramp>,
    /// `db` as a linear gain, worked out when `db` changes and not for every
    /// frame: a power function per frame per voice is most of a mix's cost.
    gain: f32,
}

impl Level {
    pub(crate) fn new(db: f32) -> Self {
        Self {
            db,
            ramp: None,
            gain: db_to_gain(db),
        }
    }

    pub(crate) fn fade_to(&mut self, to_db: f32, frames: u32, curve: FadeCurve) {
        if frames == 0 {
            self.db = to_db;
            self.gain = db_to_gain(to_db);
            self.ramp = None;
        } else {
            self.ramp = Some(Ramp {
                from_db: self.db.max(SILENT_DB),
                to_db,
                total: frames,
                done: 0,
                curve,
            });
        }
    }

    /// The level it is at, or going to when a fade runs.
    pub(crate) fn heading(&self) -> f32 {
        self.ramp.map_or(self.db, |ramp| ramp.to_db)
    }

    fn is_settled_silent(&self) -> bool {
        self.ramp.is_none() && self.db <= SILENT_DB
    }

    /// Advances one frame and returns the linear gain for it.
    fn next_gain(&mut self) -> f32 {
        if let Some(ramp) = &mut self.ramp {
            ramp.done += 1;
            let t = ramp.done as f32 / ramp.total as f32;
            let shaped = match ramp.curve {
                FadeCurve::Linear => t,
                FadeCurve::SCurve => t * t * (3.0 - 2.0 * t),
            };
            self.db = ramp.from_db + (ramp.to_db - ramp.from_db) * shaped;
            if ramp.done >= ramp.total {
                self.db = ramp.to_db;
                self.ramp = None;
            }
            self.gain = db_to_gain(self.db);
        }
        self.gain
    }
}

/// A linear gain that glides along a quarter sine, used for the fades built
/// into a cue (fade in at the start, fade out before the end). It multiplies
/// the cue's [`Level`], so fade cues and built-in fades do not fight.
#[derive(Debug, Clone, Copy)]
struct Envelope {
    gain: f32,
    from: f32,
    to: f32,
    total: u32,
    done: u32,
}

impl Envelope {
    fn new(gain: f32) -> Self {
        Self {
            gain,
            from: gain,
            to: gain,
            total: 0,
            done: 0,
        }
    }

    fn fade_to(&mut self, to: f32, frames: u32) {
        if frames == 0 {
            *self = Self::new(to);
        } else {
            self.from = self.gain;
            self.to = to;
            self.total = frames;
            self.done = 0;
        }
    }

    fn next_gain(&mut self) -> f32 {
        if self.done < self.total {
            self.done += 1;
            let t = self.done as f32 / self.total as f32;
            // Equal-power shape: quick to become audible, smooth at the top.
            let shaped = if self.to >= self.from {
                (t * std::f32::consts::FRAC_PI_2).sin()
            } else {
                1.0 - ((1.0 - t) * std::f32::consts::FRAC_PI_2).sin()
            };
            self.gain = self.from + (self.to - self.from) * shaped;
            if self.done >= self.total {
                self.gain = self.to;
            }
        }
        self.gain
    }
}

/// One crosspoint: a source channel feeding an output channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Route {
    pub(crate) input: u8,
    pub(crate) output: u8,
    pub(crate) gain: f32,
    /// Where a fade of the crosspoint is taking `gain`, by `step` a frame
    /// for `remaining` more frames.
    target: f32,
    step: f32,
    remaining: u32,
}

impl Route {
    fn new(input: usize, output: usize, gain: f32) -> Self {
        Self {
            input: input as u8,
            output: output as u8,
            gain,
            target: gain,
            step: 0.0,
            remaining: 0,
        }
    }

    fn fade_to(&mut self, target: f32, frames: u32) {
        self.target = target;
        if frames == 0 {
            self.gain = target;
            self.remaining = 0;
        } else {
            self.step = (target - self.gain) / frames as f32;
            self.remaining = frames;
        }
    }

    /// Advances a running fade by one frame.
    fn advance(&mut self) {
        if self.remaining > 0 {
            self.remaining -= 1;
            self.gain = if self.remaining == 0 {
                self.target
            } else {
                self.gain + self.step
            };
        }
    }
}

/// The crosspoints of a voice, in a fixed array so that voices never
/// allocate on the audio thread.
#[derive(Clone, Copy)]
pub(crate) struct Routes {
    count: usize,
    items: [Route; MAX_ROUTES],
}

impl std::fmt::Debug for Routes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.as_slice()).finish()
    }
}

impl Routes {
    pub(crate) fn empty() -> Self {
        Self {
            count: 0,
            items: [Route::new(0, 0, 0.0); MAX_ROUTES],
        }
    }

    fn push(&mut self, input: usize, output: usize, gain: f32) {
        if self.count < MAX_ROUTES && gain != 0.0 {
            self.items[self.count] = Route::new(input, output, gain);
            self.count += 1;
        }
    }

    /// Fades every crosspoint to its level in `to` over `frames`: those
    /// `to` leaves out go silent, those only `to` has come up from silence.
    pub(crate) fn fade_to(&mut self, to: &Routes, frames: u32) {
        for route in &mut self.items[..self.count] {
            let target = to
                .as_slice()
                .iter()
                .find(|new| new.input == route.input && new.output == route.output)
                .map_or(0.0, |new| new.gain);
            route.fade_to(target, frames);
        }
        for new in to.as_slice() {
            let known = self.items[..self.count]
                .iter()
                .any(|route| route.input == new.input && route.output == new.output);
            if !known && self.count < MAX_ROUTES {
                let mut route = Route::new(usize::from(new.input), usize::from(new.output), 0.0);
                route.fade_to(new.gain, frames);
                self.items[self.count] = route;
                self.count += 1;
            }
        }
    }

    /// No crosspoint is in the middle of a fade.
    pub(crate) fn settled(&self) -> bool {
        self.items[..self.count]
            .iter()
            .all(|route| route.remaining == 0)
    }

    pub(crate) fn as_slice(&self) -> &[Route] {
        &self.items[..self.count]
    }

    /// The routing used when a cue has no matrix: mono goes to the first two
    /// outputs, anything else goes channel for channel. A single output
    /// receives an even mix of every channel.
    pub(crate) fn default_for(inputs: usize, outputs: usize) -> Self {
        let inputs = inputs.clamp(1, MAX_CHANNELS);
        let mut routes = Self::empty();
        if outputs == 1 {
            for input in 0..inputs {
                routes.push(input, 0, 1.0 / inputs as f32);
            }
        } else if inputs == 1 {
            routes.push(0, 0, 1.0);
            routes.push(0, 1, 1.0);
        } else {
            for channel in 0..inputs.min(outputs) {
                routes.push(channel, channel, 1.0);
            }
        }
        routes
    }

    /// Crosspoint levels in dB, `matrix[input][output]`; missing and `None`
    /// entries are silent, as are crosspoints outside the device.
    pub(crate) fn from_matrix(matrix: &[Vec<Option<f64>>], inputs: usize, outputs: usize) -> Self {
        let mut routes = Self::empty();
        for (input, row) in matrix.iter().enumerate().take(inputs.min(MAX_CHANNELS)) {
            for (output, level) in row.iter().enumerate().take(outputs.min(MAX_OUTPUTS)) {
                if let Some(db) = level {
                    routes.push(input, output, db_to_gain(*db as f32));
                }
            }
        }
        routes
    }
}

/// Peak level of every output channel since the last read. Written by the
/// audio thread and read by anyone, without locks.
#[derive(Debug)]
pub struct Meters {
    peaks: Vec<AtomicU32>,
    /// Mean square of every channel, smoothed over about 300 ms, as float
    /// bits. Written by the audio thread alone.
    squares: Vec<AtomicU32>,
    /// The K-weighted mean square of the mix, smoothed (see
    /// [`crate::loudness::Momentary`]), as float bits.
    momentary: AtomicU32,
    /// How hard the audio thread works.
    pub(crate) load: crate::load::CallbackLoad,
}

impl Meters {
    pub(crate) fn new(channels: usize) -> Self {
        Self {
            peaks: (0..channels.min(MAX_OUTPUTS))
                .map(|_| AtomicU32::new(0))
                .collect(),
            squares: (0..channels.min(MAX_OUTPUTS))
                .map(|_| AtomicU32::new(0))
                .collect(),
            momentary: AtomicU32::new(0),
            load: crate::load::CallbackLoad::new(),
        }
    }

    /// Bit patterns of non-negative floats order like the floats themselves,
    /// so an integer maximum is a float maximum.
    fn record(&self, channel: usize, peak: f32) {
        if let Some(slot) = self.peaks.get(channel) {
            slot.fetch_max(peak.to_bits(), Ordering::Relaxed);
        }
    }

    /// Smoothed mean squares of the channels, and of the K-weighted mix.
    pub(crate) fn powers(&self) -> (Vec<f32>, f32) {
        (
            self.squares
                .iter()
                .map(|slot| f32::from_bits(slot.load(Ordering::Relaxed)))
                .collect(),
            f32::from_bits(self.momentary.load(Ordering::Relaxed)),
        )
    }

    /// Linear peaks since the previous call; resets them.
    pub fn take(&self) -> Vec<f32> {
        self.peaks
            .iter()
            .map(|slot| f32::from_bits(slot.swap(0, Ordering::Relaxed)))
            .collect()
    }
}

/// Cubic Hermite interpolation between `y1` and `y2`.
fn hermite(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * t + c2) * t + c1) * t + y1
}

enum Pull {
    Frame,
    /// The source has ended; a silent frame was appended.
    Drained,
    /// The decoder has not caught up yet.
    Starved,
}

/// One playing sound: reads interleaved samples from its decoder's ring
/// buffer, resamples them to the output rate and applies its level.
pub struct Voice {
    pub(crate) cue: CueId,
    /// Tells voices of the same cue apart.
    pub(crate) serial: u64,
    /// The highest sample this voice gave the mix since it was last read, as
    /// float bits (which order like the numbers do for ones above zero).
    /// Written by the audio thread alone, read and cleared by the meters.
    peak: Arc<AtomicU32>,
    samples: Consumer<f32>,
    ended: Arc<AtomicBool>,
    channels: usize,
    /// Source frames per output frame (sample-rate ratio times playback rate).
    step: f64,
    /// Fractional read position between `history[1]` and `history[2]`.
    position: f64,
    history: [[f32; MAX_CHANNELS]; 4],
    drained: u8,
    level: Level,
    envelope: Envelope,
    /// How far other cues duck this one; multiplies `level`, so fade cues
    /// and ducking do not fight.
    duck: Level,
    routes: Routes,
    /// Output frames rendered so far.
    played: u64,
    /// Output frame at which the built-in fade out starts.
    fade_out_at: Option<u64>,
    fade_out_frames: u32,
    /// Source frames read so far.
    pulled: u64,
    /// Where devamps are asked for and answered by the reader.
    devamp: Arc<DevampControl>,
    /// A devamp was asked for and not answered yet.
    devamp_asked: bool,
    /// Source frame where the stream jumps to the next slice, and how many
    /// frames written past it are dropped there.
    skip_at: Option<(u64, u64)>,
    /// Source frame at which the voice ends, once devamped.
    stop_at: Option<u64>,
    paused: bool,
    stopping: bool,
    output_rate: u32,
    /// Changes the speed without the pitch, when the voice was asked to.
    stretch: Option<Box<Stretcher>>,
    /// This cue's own effects, on the source's channels before the level.
    effects: Option<Box<crate::effects::Chain>>,
    /// A path through the room being walked: its legs, and the next to start
    /// once the crosspoints have settled on the last.
    path: Option<(Arc<Path>, usize)>,
}

/// A sound's way through the room as crosspoints: each leg is where the
/// routes go next and the frames they take to get there.
#[derive(Debug)]
pub(crate) struct Path {
    pub(crate) legs: Vec<(Routes, u32)>,
}

/// Everything needed to build a [`Voice`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct VoiceConfig {
    pub cue: CueId,
    pub serial: u64,
    /// Channels in the source's ring buffer.
    pub channels: usize,
    pub source_rate: u32,
    pub output_rate: u32,
    /// Playback rate (1.0 is normal speed).
    pub rate: f64,
    /// The rate changes the speed and not the pitch.
    pub keep_pitch: bool,
    pub level_db: f32,
    pub routes: Routes,
    /// Length of the fade from silence at the start, in output frames.
    pub fade_in_frames: u32,
    /// Where the fade to silence starts and how long it lasts, in output
    /// frames.
    pub fade_out: Option<(u64, u32)>,
}

impl std::fmt::Debug for Voice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Voice")
            .field("cue", &self.cue)
            .field("channels", &self.channels)
            .field("step", &self.step)
            .finish_non_exhaustive()
    }
}

impl Voice {
    pub(crate) fn new(
        config: VoiceConfig,
        samples: Consumer<f32>,
        ended: Arc<AtomicBool>,
        devamp: Arc<DevampControl>,
    ) -> Self {
        let rate = if config.rate.is_finite() && config.rate > 0.0 {
            config.rate
        } else {
            1.0
        };
        // The stretcher takes the speed over: the voice then plays what it
        // gives at the source's own rate.
        let stretch = (config.keep_pitch
            && rate != 1.0
            && (crate::stretch::MIN_RATE..=crate::stretch::MAX_RATE).contains(&rate))
        .then(|| Box::new(Stretcher::new(config.channels, config.source_rate, rate)));
        let rate = if stretch.is_some() { 1.0 } else { rate };
        let mut envelope = Envelope::new(1.0);
        if config.fade_in_frames > 0 {
            envelope = Envelope::new(0.0);
            envelope.fade_to(1.0, config.fade_in_frames);
        }
        Self {
            cue: config.cue,
            serial: config.serial,
            peak: Arc::new(AtomicU32::new(0)),
            samples,
            ended,
            channels: config.channels.clamp(1, MAX_CHANNELS),
            step: f64::from(config.source_rate) * rate / f64::from(config.output_rate.max(1)),
            // Pull three frames before the first output frame.
            position: 3.0,
            history: [[0.0; MAX_CHANNELS]; 4],
            drained: 0,
            level: Level::new(config.level_db),
            duck: Level::new(0.0),
            envelope,
            routes: config.routes,
            played: 0,
            fade_out_at: config.fade_out.map(|(at, _)| at),
            fade_out_frames: config.fade_out.map_or(0, |(_, frames)| frames),
            pulled: 0,
            devamp,
            devamp_asked: false,
            skip_at: None,
            stop_at: None,
            paused: false,
            stopping: false,
            output_rate: config.output_rate,
            stretch,
            effects: None,
            path: None,
        }
    }

    /// Puts the cue's own effects on the voice. An empty chain is nothing.
    pub(crate) fn with_effects(mut self, chain: Box<crate::effects::Chain>) -> Self {
        self.effects = (!chain.is_empty()).then_some(chain);
        self
    }

    fn stop(&mut self) {
        if !self.stopping {
            self.stopping = true;
            self.paused = false;
            let frames = (DECLICK_SECONDS * self.output_rate as f32) as u32;
            self.level
                .fade_to(SILENT_DB, frames.max(1), FadeCurve::Linear);
        }
    }

    /// Stops looping: the voice plays the pass it is in to the end, then
    /// the next slice, or finishes there. The reader says where that is.
    fn devamp(&mut self) {
        if self.devamp_asked || self.stop_at.is_some() {
            return;
        }
        self.devamp_asked = true;
        self.devamp.request(self.pulled);
    }

    /// Takes in the reader's answer to a devamp, if it has come.
    fn follow_devamp(&mut self) {
        if !self.devamp_asked {
            return;
        }
        let Some((at, skip)) = self.devamp.take_answer() else {
            return;
        };
        self.devamp_asked = false;
        if skip == DEVAMP_END {
            self.stop_at = Some(at);
        } else {
            self.skip_at = Some((at, skip));
        }
    }

    fn shift(&mut self, frame: [f32; MAX_CHANNELS]) {
        self.history.rotate_left(1);
        self.history[3] = frame;
    }

    fn pull(&mut self) -> Pull {
        let Some(mut stretch) = self.stretch.take() else {
            return match self.source_frame() {
                Input::Frame(frame) => {
                    self.shift(frame);
                    Pull::Frame
                }
                Input::Drained => {
                    self.shift([0.0; MAX_CHANNELS]);
                    self.drained = self.drained.saturating_add(1);
                    Pull::Drained
                }
                Input::Starved => Pull::Starved,
            };
        };
        let output = stretch.next(&mut || self.source_frame());
        self.stretch = Some(stretch);
        match output {
            Output::Frame(frame) => {
                self.shift(frame);
                Pull::Frame
            }
            Output::Drained => {
                self.shift([0.0; MAX_CHANNELS]);
                self.drained = self.drained.saturating_add(1);
                Pull::Drained
            }
            Output::Starved => Pull::Starved,
        }
    }

    /// The next frame of the source as it is played: past a slice's end the
    /// stream goes on at the next one, and a devamp ends it.
    fn source_frame(&mut self) -> Input {
        if let Some((at, skip)) = self.skip_at
            && self.pulled >= at
        {
            // An answer that came late finds a few frames past the end of
            // the pass already played; the rest of what was written past it
            // goes, and the next slice follows.
            let drop = skip.saturating_sub(self.pulled - at) as usize * self.channels;
            if let Ok(chunk) = self.samples.read_chunk(drop.min(self.samples.slots())) {
                chunk.commit_all();
            }
            self.pulled = at;
            self.skip_at = None;
        }
        if self.stop_at.is_some_and(|at| self.pulled >= at) {
            return Input::Drained;
        }
        // The frame is taken in one go: a read per sample would check the
        // queue's ends again and again.
        if let Ok(chunk) = self.samples.read_chunk(self.channels) {
            let mut frame = [0.0; MAX_CHANNELS];
            let (first, second) = chunk.as_slices();
            frame[..first.len()].copy_from_slice(first);
            frame[first.len()..first.len() + second.len()].copy_from_slice(second);
            chunk.commit_all();
            self.pulled += 1;
            return Input::Frame(frame);
        }
        // The decoder pushes its last samples before raising `ended`, so
        // look at the buffer again once the flag is seen.
        if self.ended.load(Ordering::Acquire) {
            if self.samples.slots() >= self.channels {
                return self.source_frame();
            }
            return Input::Drained;
        }
        Input::Starved
    }

    /// Where the meters read what this voice gives the mix.
    pub(crate) fn peak_handle(&self) -> Arc<AtomicU32> {
        Arc::clone(&self.peak)
    }

    /// Adds this voice into `out` (interleaved). Returns `false` once the
    /// voice has finished and can be removed.
    fn mix(&mut self, out: &mut [f32], out_channels: usize) -> bool {
        let mut peak = 0.0_f32;
        let alive = self.mix_block(out, out_channels, &mut peak);
        if peak > 0.0 {
            self.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
        }
        alive
    }

    fn mix_block(&mut self, out: &mut [f32], out_channels: usize, peak: &mut f32) -> bool {
        self.follow_devamp();
        // The next leg of a path starts when the last has been reached.
        if let Some((path, next)) = &mut self.path
            && self.routes.settled()
            && let Some((to, frames)) = path.legs.get(*next)
        {
            self.routes.fade_to(to, *frames);
            *next += 1;
        }
        for frame in out.chunks_exact_mut(out_channels) {
            if self.paused {
                continue;
            }
            let mut starved = false;
            while self.position >= 1.0 {
                match self.pull() {
                    Pull::Frame => {}
                    // Three padding frames flush the interpolation history.
                    Pull::Drained if self.drained >= 3 => return false,
                    Pull::Drained => {}
                    Pull::Starved => {
                        starved = true;
                        break;
                    }
                }
                self.position -= 1.0;
            }
            if starved {
                continue;
            }

            if self.fade_out_at == Some(self.played) {
                self.envelope.fade_to(0.0, self.fade_out_frames);
            }
            self.played += 1;
            let gain = self.level.next_gain() * self.envelope.next_gain() * self.duck.next_gain();
            if self.stopping && self.level.is_settled_silent() {
                return false;
            }
            let t = self.position as f32;
            let [h0, h1, h2, h3] = &self.history;
            let mut inputs = [0.0_f32; MAX_CHANNELS];
            for (channel, value) in inputs.iter_mut().enumerate().take(self.channels) {
                // On a sample of the source (same rate), there is nothing to
                // interpolate: the curve passes through it.
                *value = if t == 0.0 {
                    h1[channel]
                } else {
                    hermite(h0[channel], h1[channel], h2[channel], h3[channel], t)
                };
            }
            // The cue's effects work on the sound itself, one frame at a time.
            if let Some(chain) = &mut self.effects {
                chain.process(&mut inputs[..self.channels], self.channels);
            }
            for value in inputs.iter_mut().take(self.channels) {
                *value *= gain;
                *peak = peak.max(value.abs());
            }
            for route in &mut self.routes.items[..self.routes.count] {
                if let Some(sample) = frame.get_mut(usize::from(route.output)) {
                    *sample += inputs[usize::from(route.input)] * route.gain;
                }
                route.advance();
            }
            self.position += self.step;
        }
        true
    }
}

fn find(voices: &mut [Box<Voice>], cue: CueId) -> impl Iterator<Item = &mut Box<Voice>> {
    voices.iter_mut().filter(move |voice| voice.cue == cue)
}

pub(crate) enum MixerCommand {
    Add(Box<Voice>),
    Stop(CueId),
    StopAll,
    Fade {
        cue: CueId,
        to_db: f32,
        frames: u32,
        curve: FadeCurve,
    },
    FadeAll {
        frames: u32,
    },
    /// Moves a cue's level by `by_db` from where it is heading.
    FadeBy {
        cue: CueId,
        by_db: f32,
        frames: u32,
        curve: FadeCurve,
    },
    /// Sets how far a cue is ducked, 0 dB being not at all.
    Duck {
        cue: CueId,
        db: f32,
        frames: u32,
    },
    Pause(CueId),
    Resume(CueId),
    /// Ends a looping cue at the end of the pass it is in.
    Devamp(CueId),
    /// Replaces the crosspoints of a playing cue.
    Route {
        cue: CueId,
        routes: Box<Routes>,
    },
    /// Fades the crosspoints of a playing cue to new levels.
    FadeRoutes {
        cue: CueId,
        routes: Box<Routes>,
        frames: u32,
    },
    /// Walks the crosspoints of a playing cue through a path, leg by leg.
    FadePath {
        cue: CueId,
        path: Arc<Path>,
    },
    Master(f32),
    /// Replaces what the output channels do to the mix.
    Strips(Box<StripSettings>),
    /// Replaces the effects on the mix.
    Effects(Box<crate::effects::Chain>),
}

/// What the output channels do to the mix, as the audio thread uses it.
#[derive(Debug, Clone)]
pub(crate) struct StripSettings {
    pub level_db: [f32; MAX_OUTPUTS],
    pub invert: [bool; MAX_OUTPUTS],
    pub delay_frames: [u32; MAX_OUTPUTS],
}

impl StripSettings {
    pub(crate) fn neutral() -> Self {
        Self {
            level_db: [0.0; MAX_OUTPUTS],
            invert: [false; MAX_OUTPUTS],
            delay_frames: [0; MAX_OUTPUTS],
        }
    }

    /// The settings of the show's output channels for a device running at
    /// `rate`; a muted channel is silent.
    pub(crate) fn of(channels: &[mazzalab_core::OutputChannel], rate: u32) -> Self {
        let mut settings = Self::neutral();
        for (index, channel) in channels.iter().enumerate().take(MAX_OUTPUTS) {
            settings.level_db[index] = if channel.mute {
                SILENT_DB
            } else {
                (channel.level_db as f32).clamp(SILENT_DB, 24.0)
            };
            settings.invert[index] = channel.invert;
            let delay = channel
                .delay_ms
                .clamp(0.0, mazzalab_core::MAX_CHANNEL_DELAY_MS);
            settings.delay_frames[index] = (delay * f64::from(rate) / 1000.0).round() as u32;
        }
        settings
    }

    fn is_neutral(&self) -> bool {
        self.level_db.iter().all(|db| *db == 0.0)
            && self.invert.iter().all(|invert| !invert)
            && self.delay_frames.iter().all(|frames| *frames == 0)
    }
}

pub(crate) enum MixerEvent {
    /// A voice left the mix; `natural` is true when it played to its end
    /// rather than being stopped. Dropped outside the audio thread.
    Done { voice: Box<Voice>, natural: bool },
    /// Memory to free outside the audio thread.
    Garbage(Box<Routes>),
    /// A path that was replaced or is done with.
    OldPath(Arc<Path>),
    /// Output channel settings that were replaced.
    OldStrips(Box<StripSettings>),
    /// Effects that were replaced.
    OldEffects(Option<Box<crate::effects::Chain>>),
}

pub(crate) struct Mixer {
    // Boxed on purpose: voices cross the lock-free queues as pointers, so the
    // audio thread never copies or allocates them.
    #[allow(clippy::vec_box)]
    voices: Vec<Box<Voice>>,
    commands: Consumer<MixerCommand>,
    events: Producer<MixerEvent>,
    channels: usize,
    master: Level,
    meters: Arc<Meters>,
    /// What the output channels do after the mix, and the levels gliding
    /// to it.
    strips: Box<StripSettings>,
    strip_levels: [Level; MAX_OUTPUTS],
    /// Frames to keep applying them after they went back to neutral, so the
    /// levels glide there.
    strips_settling: u32,
    /// The last `delay_len` frames of every channel, channel after channel.
    delay_line: Vec<f32>,
    delay_len: usize,
    delay_write: usize,
    /// The effects on the mix, after the master level.
    chain: Option<Box<crate::effects::Chain>>,
    /// Smoothed mean square of each output channel.
    squares: [f32; MAX_OUTPUTS],
    /// Frames the RMS smoothing takes to move most of the way.
    square_span: f32,
    momentary: crate::loudness::Momentary,
}

/// Frames a channel's level takes to glide to a new one.
const STRIP_GLIDE: u32 = 512;

impl Mixer {
    /// The meters the mixer writes, shared with the device callback.
    pub(crate) fn meters(&self) -> &Arc<Meters> {
        &self.meters
    }

    pub(crate) fn new(
        commands: Consumer<MixerCommand>,
        events: Producer<MixerEvent>,
        channels: usize,
        sample_rate: u32,
        meters: Arc<Meters>,
    ) -> Self {
        let channels = channels.max(1);
        // Room for the longest delay a channel can have.
        let delay_len = (mazzalab_core::MAX_CHANNEL_DELAY_MS * f64::from(sample_rate) / 1000.0)
            .ceil() as usize
            + 1;
        Self {
            voices: Vec::with_capacity(256),
            commands,
            events,
            channels,
            master: Level::new(0.0),
            meters,
            strips: Box::new(StripSettings::neutral()),
            strip_levels: [Level::new(0.0); MAX_OUTPUTS],
            strips_settling: 0,
            delay_line: vec![0.0; delay_len * channels.min(MAX_OUTPUTS)],
            delay_len,
            delay_write: 0,
            chain: None,
            squares: [0.0; MAX_OUTPUTS],
            square_span: sample_rate as f32 * 0.3,
            momentary: crate::loudness::Momentary::new(sample_rate),
        }
    }

    fn apply(&mut self, command: MixerCommand) {
        match command {
            MixerCommand::Add(voice) => {
                for old in find(&mut self.voices, voice.cue) {
                    old.stop();
                }
                self.voices.push(voice);
            }
            MixerCommand::Stop(cue) => {
                for voice in find(&mut self.voices, cue) {
                    voice.stop();
                }
            }
            MixerCommand::StopAll => {
                for voice in &mut self.voices {
                    voice.stop();
                }
            }
            MixerCommand::Fade {
                cue,
                to_db,
                frames,
                curve,
            } => {
                for voice in find(&mut self.voices, cue).filter(|voice| !voice.stopping) {
                    voice.level.fade_to(to_db, frames, curve);
                }
            }
            MixerCommand::FadeBy {
                cue,
                by_db,
                frames,
                curve,
            } => {
                for voice in find(&mut self.voices, cue).filter(|voice| !voice.stopping) {
                    let to = (voice.level.heading() + by_db).clamp(SILENT_DB, MAX_LEVEL_DB);
                    voice.level.fade_to(to, frames, curve);
                }
            }
            MixerCommand::Duck { cue, db, frames } => {
                for voice in find(&mut self.voices, cue) {
                    voice.duck.fade_to(db, frames, FadeCurve::SCurve);
                }
            }
            MixerCommand::FadeAll { frames } => {
                for voice in self.voices.iter_mut().filter(|voice| !voice.stopping) {
                    voice.level.fade_to(SILENT_DB, frames, FadeCurve::Linear);
                }
            }
            MixerCommand::Pause(cue) => {
                for voice in find(&mut self.voices, cue) {
                    voice.paused = true;
                }
            }
            MixerCommand::Resume(cue) => {
                for voice in find(&mut self.voices, cue) {
                    voice.paused = false;
                }
            }
            MixerCommand::Devamp(cue) => {
                for voice in find(&mut self.voices, cue) {
                    voice.devamp();
                }
            }
            MixerCommand::Route { cue, routes } => {
                for voice in find(&mut self.voices, cue) {
                    voice.routes = *routes;
                    if let Some((old, _)) = voice.path.take() {
                        let _ = self.events.push(MixerEvent::OldPath(old));
                    }
                }
                // The box is freed away from the audio thread.
                let _ = self.events.push(MixerEvent::Garbage(routes));
            }
            MixerCommand::FadeRoutes {
                cue,
                routes,
                frames,
            } => {
                for voice in find(&mut self.voices, cue).filter(|voice| !voice.stopping) {
                    voice.routes.fade_to(&routes, frames);
                    if let Some((old, _)) = voice.path.take() {
                        let _ = self.events.push(MixerEvent::OldPath(old));
                    }
                }
                let _ = self.events.push(MixerEvent::Garbage(routes));
            }
            MixerCommand::FadePath { cue, path } => {
                for voice in find(&mut self.voices, cue).filter(|voice| !voice.stopping) {
                    if let Some((old, _)) = voice.path.replace((path.clone(), 0)) {
                        let _ = self.events.push(MixerEvent::OldPath(old));
                    }
                }
                // The command's own hold is let go away from the audio thread.
                let _ = self.events.push(MixerEvent::OldPath(path));
            }
            // A short glide keeps master moves free of zipper noise.
            MixerCommand::Master(db) => self.master.fade_to(db, 512, FadeCurve::Linear),
            MixerCommand::Effects(chain) => {
                let old = self.chain.replace(chain).filter(|old| !old.is_empty());
                let _ = self.events.push(MixerEvent::OldEffects(old));
            }
            MixerCommand::Strips(mut settings) => {
                let was_neutral = self.strips.is_neutral();
                for (level, db) in self.strip_levels.iter_mut().zip(settings.level_db) {
                    level.fade_to(db, STRIP_GLIDE, FadeCurve::Linear);
                }
                if was_neutral {
                    // Nothing of what played before may come out late.
                    self.delay_line.fill(0.0);
                    self.delay_write = 0;
                }
                // A delay never reaches past the room there is for it.
                for frames in &mut settings.delay_frames {
                    *frames = (*frames).min(self.delay_len as u32 - 1);
                }
                self.strips_settling = STRIP_GLIDE + 1;
                std::mem::swap(&mut self.strips, &mut settings);
                let _ = self.events.push(MixerEvent::OldStrips(settings));
            }
        }
    }

    /// Renders one block of interleaved output.
    pub(crate) fn process(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        while let Ok(command) = self.commands.pop() {
            self.apply(command);
        }
        let mut index = 0;
        while index < self.voices.len() {
            if self.voices[index].mix(out, self.channels) {
                index += 1;
            } else {
                let voice = self.voices.swap_remove(index);
                let natural = !voice.stopping;
                // If the queue is full the voice is dropped here; it is rare
                // and only costs a deallocation.
                let _ = self.events.push(MixerEvent::Done { voice, natural });
            }
        }
        let mut peaks = [0.0_f32; MAX_OUTPUTS];
        let mut energy = [0.0_f32; MAX_OUTPUTS];
        let frames = out.len() / self.channels;
        let strips_on = !self.strips.is_neutral() || self.strips_settling > 0;
        self.strips_settling = self
            .strips_settling
            .saturating_sub(u32::try_from(frames).unwrap_or(u32::MAX));
        let lines = self.channels.min(MAX_OUTPUTS);
        for frame in out.chunks_exact_mut(self.channels) {
            let gain = self.master.next_gain();
            for sample in frame {
                *sample *= gain;
            }
        }
        if let Some(chain) = &mut self.chain {
            chain.process(out, self.channels);
        }
        for frame in out.chunks_exact_mut(self.channels) {
            for (channel, sample) in frame.iter_mut().enumerate() {
                if strips_on && channel < lines {
                    let level = self.strip_levels[channel].next_gain();
                    let sign = if self.strips.invert[channel] {
                        -1.0
                    } else {
                        1.0
                    };
                    let line = channel * self.delay_len;
                    self.delay_line[line + self.delay_write] = *sample * level * sign;
                    let behind = self.strips.delay_frames[channel] as usize;
                    let read = (self.delay_write + self.delay_len - behind) % self.delay_len;
                    *sample = self.delay_line[line + read];
                }
                if let Some(peak) = peaks.get_mut(channel) {
                    *peak = peak.max(sample.abs());
                    energy[channel] += *sample * *sample;
                }
            }
            if strips_on {
                self.delay_write = (self.delay_write + 1) % self.delay_len;
            }
        }
        for (channel, peak) in peaks.iter().enumerate().take(self.channels) {
            if *peak > 0.0 {
                self.meters.record(channel, *peak);
            }
        }
        if frames > 0 {
            let follow = 1.0 - (-(frames as f32) / self.square_span).exp();
            for (channel, slot) in self.meters.squares.iter().enumerate() {
                let square = &mut self.squares[channel];
                *square += (energy[channel] / frames as f32 - *square) * follow;
                slot.store(square.to_bits(), Ordering::Relaxed);
            }
            let power = self.momentary.feed(out, self.channels);
            self.meters
                .momentary
                .store((power as f32).to_bits(), Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::RingBuffer;

    const RATE: u32 = 1000;

    struct Rig {
        mixer: Mixer,
        commands: Producer<MixerCommand>,
        events: Consumer<MixerEvent>,
        meters: Arc<Meters>,
        channels: usize,
    }

    fn rig(channels: usize) -> Rig {
        let (commands, command_rx) = RingBuffer::new(64);
        let (event_tx, events) = RingBuffer::new(64);
        let meters = Arc::new(Meters::new(channels));
        Rig {
            mixer: Mixer::new(command_rx, event_tx, channels, RATE, meters.clone()),
            commands,
            events,
            meters,
            channels,
        }
    }

    fn config(
        cue: u128,
        channels: usize,
        source_rate: u32,
        level_db: f32,
        outputs: usize,
    ) -> VoiceConfig {
        VoiceConfig {
            cue: CueId::from_u128(cue),
            serial: 0,
            channels,
            source_rate,
            output_rate: RATE,
            rate: 1.0,
            keep_pitch: false,
            level_db,
            routes: Routes::default_for(channels, outputs),
            fade_in_frames: 0,
            fade_out: None,
        }
    }

    fn loaded(samples: &[f32]) -> (Consumer<f32>, Arc<AtomicBool>) {
        let (mut producer, consumer) = RingBuffer::new(samples.len().max(1));
        for sample in samples {
            producer.push(*sample).unwrap();
        }
        (consumer, Arc::new(AtomicBool::new(true)))
    }

    fn voice_with(config: VoiceConfig, samples: &[f32]) -> Box<Voice> {
        voice_with_devamp(config, samples, Arc::default())
    }

    fn voice_with_devamp(
        config: VoiceConfig,
        samples: &[f32],
        devamp: Arc<DevampControl>,
    ) -> Box<Voice> {
        let (consumer, ended) = loaded(samples);
        Box::new(Voice::new(config, consumer, ended, devamp))
    }

    /// A voice whose source is already fully decoded, with default routing
    /// to a device that has at least as many outputs as the tests use.
    fn voice(
        cue: u128,
        samples: &[f32],
        channels: usize,
        source_rate: u32,
        level_db: f32,
    ) -> Box<Voice> {
        // Routing to a single output is exercised separately.
        let outputs = if channels == 1 { 2 } else { channels };
        voice_with(
            config(cue, channels, source_rate, level_db, outputs),
            samples,
        )
    }

    fn render(rig: &mut Rig, frames: usize, channels: usize) -> Vec<f32> {
        let mut out = vec![0.0; frames * channels];
        rig.mixer.process(&mut out);
        out
    }

    fn done(rig: &mut Rig) -> Vec<(CueId, bool)> {
        let mut out = Vec::new();
        while let Ok(event) = rig.events.pop() {
            if let MixerEvent::Done { voice, natural } = event {
                out.push((voice.cue, natural));
            }
        }
        out
    }

    fn channels(of: &[(f64, bool, bool, f64)]) -> MixerCommand {
        let channels: Vec<mazzalab_core::OutputChannel> = of
            .iter()
            .map(
                |(level_db, mute, invert, delay_ms)| mazzalab_core::OutputChannel {
                    level_db: *level_db,
                    mute: *mute,
                    invert: *invert,
                    delay_ms: *delay_ms,
                    ..mazzalab_core::OutputChannel::default()
                },
            )
            .collect();
        MixerCommand::Strips(Box::new(StripSettings::of(&channels, RATE)))
    }

    #[test]
    fn a_voice_that_keeps_its_pitch_plays_faster_without_going_higher() {
        // 20 Hz at 1 kHz, 2 s of it, at double speed: over in about 1 s, still 20 Hz.
        let tone: Vec<f32> = (0..2000)
            .map(|i| (std::f32::consts::TAU * 20.0 * i as f32 / RATE as f32).sin() * 0.5)
            .collect();
        let crossings = |out: &[f32], from: usize, to: usize| {
            (from + 1..to)
                .filter(|&frame| out[(frame - 1) * 2] <= 0.0 && out[frame * 2] > 0.0)
                .count()
        };
        let render_with = |keep_pitch: bool| {
            let mut rig = rig(2);
            let mut settings = config(1, 1, RATE, 0.0, 2);
            settings.rate = 2.0;
            settings.keep_pitch = keep_pitch;
            rig.commands
                .push(MixerCommand::Add(voice_with(settings, &tone)))
                .unwrap();
            let out = render(&mut rig, 1500, 2);
            (out, done(&mut rig))
        };

        let (kept, ended) = render_with(true);
        // 20 crossings in a second of 20 Hz: the middle second has about 10 in half a second.
        let count = crossings(&kept, 200, 700);
        assert!(
            (9..=11).contains(&count),
            "pitch moved: {count} crossings in 0.5 s"
        );
        // And it ended early: before the 2 s a plain play would take at this rate...
        assert_eq!(ended.len(), 1, "the voice ended");
        // ...while without it the pitch doubles.
        let (plain, _) = render_with(false);
        let count = crossings(&plain, 100, 600);
        assert!(
            (18..=22).contains(&count),
            "the plain voice went up: {count}"
        );
    }

    #[test]
    fn each_voice_reports_the_highest_sample_it_gave_the_mix() {
        let mut rig = rig(2);
        let loud = voice(1, &vec![0.5_f32; 2 * 600], 2, RATE, 0.0);
        let quiet = voice(2, &vec![0.5_f32; 2 * 600], 2, RATE, -12.0);
        let (loud_peak, quiet_peak) = (loud.peak_handle(), quiet.peak_handle());
        rig.commands.push(MixerCommand::Add(loud)).unwrap();
        rig.commands.push(MixerCommand::Add(quiet)).unwrap();
        // Before anything is mixed, nothing was given.
        assert_eq!(loud_peak.load(Ordering::Relaxed), 0);
        render(&mut rig, 400, 2);
        let read = |peak: &AtomicU32| f32::from_bits(peak.swap(0, Ordering::Relaxed));
        // Settled gains: half scale, and 12 dB under it (the level glide has
        // ended well before the end of the block).
        assert!((read(&loud_peak) - 0.5).abs() < 0.001);
        assert!((read(&quiet_peak) - 0.5 * 0.2512).abs() < 0.001);
        // Read once, cleared; a block that gives nothing leaves it at zero.
        assert_eq!(read(&loud_peak), 0.0);
        rig.commands
            .push(MixerCommand::Pause(CueId::from_u128(1)))
            .unwrap();
        render(&mut rig, 100, 2);
        assert_eq!(read(&loud_peak), 0.0);
    }

    #[test]
    fn output_channels_trim_mute_and_flip_what_plays_on_them() {
        let mut rig = rig(4);
        // A glide takes 512 frames: let it end, then look.
        let source = vec![1.0_f32; 4 * 2000];
        rig.commands
            .push(channels(&[
                (-6.0, false, false, 0.0),
                (0.0, true, false, 0.0),
                (0.0, false, true, 0.0),
            ]))
            .unwrap();
        rig.commands
            .push(MixerCommand::Add(voice(1, &source, 4, RATE, 0.0)))
            .unwrap();
        let out = render(&mut rig, 1500, 4);
        let last = &out[4 * 1400..4 * 1401];
        assert!((last[0] - 0.501).abs() < 0.01, "trimmed: {}", last[0]);
        assert_eq!(last[1], 0.0, "muted");
        assert_eq!(last[2], -1.0, "flipped");
        assert_eq!(last[3], 1.0, "a channel past the list is left alone");
    }

    #[test]
    fn an_output_channel_plays_late_by_its_delay() {
        let mut rig = rig(2);
        // 20 ms at 1 kHz is 20 frames, on the left channel only.
        rig.commands
            .push(channels(&[(0.0, false, false, 20.0)]))
            .unwrap();
        let source: Vec<f32> = (1..=100).flat_map(|i| [i as f32, i as f32]).collect();
        rig.commands
            .push(MixerCommand::Add(voice(1, &source, 2, RATE, 0.0)))
            .unwrap();
        let out = render(&mut rig, 100, 2);
        // Right is on time; left says what right said 20 frames ago.
        for frame in 20..100 {
            assert_eq!(out[2 * frame + 1], (frame + 1) as f32);
            assert_eq!(out[2 * frame], frame as f32 - 19.0);
        }
        assert!(out[..2 * 20].iter().step_by(2).all(|sample| *sample == 0.0));
    }

    #[test]
    fn going_back_to_neutral_glides_and_then_leaves_the_mix_alone() {
        let mut rig = rig(2);
        rig.commands
            .push(channels(&[(-20.0, false, false, 0.0)]))
            .unwrap();
        rig.commands
            .push(MixerCommand::Add(voice(
                1,
                &vec![1.0; 2 * 4000],
                2,
                RATE,
                0.0,
            )))
            .unwrap();
        let first = render(&mut rig, 1000, 2);
        assert!((first[2 * 999] - 0.1).abs() < 0.001);
        rig.commands.push(channels(&[])).unwrap();
        let second = render(&mut rig, 1500, 2);
        // On its way up, then all the way there.
        assert!(second[2] > 0.1 && second[2] < 1.0);
        assert_eq!(second[2 * 1499], 1.0);
    }

    /// 128 stereo voices at once, half of them resampled, with fades and the
    /// output channel strips on, must mix well within real time: a callback
    /// of 256 frames at 48 kHz is 5.3 ms of budget. Reports the load. The
    /// limit only applies to an optimized build (CI runs it with
    /// `--release`); an unoptimized one is several times slower than that.
    #[test]
    fn a_hundred_and_twenty_eight_voices_mix_faster_than_real_time() {
        const OUT_RATE: u32 = 48_000;
        const BLOCK: usize = 256;
        const SECONDS: usize = 2;
        let (commands, command_rx) = RingBuffer::new(512);
        let (event_tx, events) = RingBuffer::new(512);
        let meters = Arc::new(Meters::new(2));
        let mut mixer = Mixer::new(command_rx, event_tx, 2, OUT_RATE, meters);
        let mut commands = commands;
        let mut events = events;
        commands
            .push(channels(&[
                (-3.0, false, false, 2.0),
                (-3.0, false, true, 4.0),
            ]))
            .unwrap();
        for index in 0..128_u128 {
            // Half play at 44.1 kHz and are resampled on the way.
            let source_rate = if index % 2 == 0 { OUT_RATE } else { 44_100 };
            let frames = source_rate as usize * SECONDS;
            let samples: Vec<f32> = (0..frames * 2)
                .map(|i| ((i as f32) * 0.01 + index as f32).sin() * 0.01)
                .collect();
            let mut voice_config = config(index + 1, 2, source_rate, -6.0, 2);
            voice_config.output_rate = OUT_RATE;
            voice_config.fade_in_frames = 480;
            commands
                .push(MixerCommand::Add(voice_with(voice_config, &samples)))
                .unwrap();
        }
        let mut out = vec![0.0_f32; BLOCK * 2];
        let mut longest = std::time::Duration::ZERO;
        let started = std::time::Instant::now();
        let blocks = OUT_RATE as usize * SECONDS / BLOCK;
        for _ in 0..blocks {
            let block = std::time::Instant::now();
            mixer.process(&mut out);
            longest = longest.max(block.elapsed());
            while events.pop().is_ok() {}
        }
        let spent = started.elapsed().as_secs_f64();
        let load = spent / SECONDS as f64;
        eprintln!(
            "128 voices: {:.1}% of real time, longest block {:?} (budget {:.1} ms)",
            load * 100.0,
            longest,
            BLOCK as f64 / f64::from(OUT_RATE) * 1000.0
        );
        assert!(out.iter().any(|sample| sample.abs() > 0.0), "silence");
        if !cfg!(debug_assertions) {
            assert!(
                load < 0.6,
                "128 voices took {:.0}% of real time",
                load * 100.0
            );
        }
    }

    #[test]
    fn meters_read_rms_and_loudness_of_what_goes_out() {
        const OUT_RATE: u32 = 48_000;
        let (commands, command_rx) = RingBuffer::new(8);
        let (event_tx, _events) = RingBuffer::new(8);
        let meters = Arc::new(Meters::new(2));
        let mut mixer = Mixer::new(command_rx, event_tx, 2, OUT_RATE, meters.clone());
        let mut commands = commands;
        // Two seconds of a full-scale 1 kHz tone on both channels.
        let frames = OUT_RATE as usize * 2;
        let tone: Vec<f32> = (0..frames)
            .flat_map(|i| {
                let sample = (i as f32 / OUT_RATE as f32 * 1000.0 * std::f32::consts::TAU).sin();
                [sample, sample]
            })
            .collect();
        let mut tone_config = config(1, 2, OUT_RATE, 0.0, 2);
        tone_config.output_rate = OUT_RATE;
        commands
            .push(MixerCommand::Add(voice_with(tone_config, &tone)))
            .unwrap();
        let mut out = vec![0.0_f32; 512 * 2];
        for _ in 0..frames / 512 - 4 {
            mixer.process(&mut out);
        }
        let (squares, power) = meters.powers();
        // A full-scale sine has a mean square of a half: -3 dBFS.
        for square in &squares {
            let db = 10.0 * square.log10();
            assert!((db + 3.01).abs() < 0.2, "rms {db} dBFS");
        }
        // At 997 Hz in both channels, BS.1770 reads 0 LUFS.
        let lufs = -0.691 + 10.0 * f64::from(power).log10();
        assert!(lufs.abs() < 0.3, "loudness {lufs} LUFS");
    }

    #[test]
    fn a_voices_own_effects_work_on_its_sound_before_its_level() {
        let limiter = mazzalab_core::OutputEffect {
            bypass: false,
            kind: mazzalab_core::EffectKind::Limiter {
                ceiling_db: -12.0,
                release_ms: 50.0,
            },
        };
        let loud = vec![0.9_f32; 1000];
        let played = |effects: &[mazzalab_core::OutputEffect], level_db: f32| {
            let mut rig = rig(2);
            let mut voice = voice(1, &loud, 1, RATE, level_db);
            if !effects.is_empty() {
                voice = Box::new(
                    voice.with_effects(Box::new(crate::effects::Chain::build(effects, RATE, 1))),
                );
            }
            rig.commands.push(MixerCommand::Add(voice)).unwrap();
            let out = render(&mut rig, 600, 2);
            out[2 * 500]
        };
        // Without it the voice plays as loud as it is...
        assert!((played(&[], 0.0) - 0.9).abs() < 1e-3);
        // ...with it, the sound is held to the ceiling (-12 dB is 0.25)...
        let limited = played(std::slice::from_ref(&limiter), 0.0);
        assert!((limited - 0.251).abs() < 0.02, "{limited}");
        // ...and the voice's level comes after it: the ceiling, then -6 dB.
        let then_quieter = played(&[limiter], -6.0);
        assert!((then_quieter - 0.126).abs() < 0.015, "{then_quieter}");
    }

    #[test]
    fn effects_work_on_the_mix_after_the_master_level() {
        let mut rig = rig(2);
        let limiter = mazzalab_core::OutputEffect {
            bypass: false,
            kind: mazzalab_core::EffectKind::Limiter {
                ceiling_db: -6.0,
                release_ms: 50.0,
            },
        };
        rig.commands
            .push(MixerCommand::Effects(Box::new(
                crate::effects::Chain::build(&[limiter], RATE, 2),
            )))
            .unwrap();
        rig.commands
            .push(MixerCommand::Add(voice(
                1,
                &vec![0.9; 2 * 400],
                2,
                RATE,
                0.0,
            )))
            .unwrap();
        let out = render(&mut rig, 400, 2);
        let ceiling = 10_f32.powf(-6.0 / 20.0);
        assert!(out.iter().all(|sample| sample.abs() <= ceiling * 1.001));
        // A chain that was replaced is handed back to be freed elsewhere.
        let mut freed = false;
        while let Ok(event) = rig.events.pop() {
            freed |= matches!(event, MixerEvent::OldEffects(None));
        }
        assert!(freed);
    }

    #[test]
    fn plays_a_source_through_and_reports_the_end() {
        let mut rig = rig(2);
        let source: Vec<f32> = (0..100).flat_map(|i| [i as f32, -(i as f32)]).collect();
        rig.commands
            .push(MixerCommand::Add(voice(1, &source, 2, RATE, 0.0)))
            .unwrap();

        let out = render(&mut rig, 200, 2);
        // Same rate: samples come out unchanged and in order.
        assert_eq!(&out[..6], &[0.0, 0.0, 1.0, -1.0, 2.0, -2.0]);
        assert_eq!(out[2 * 99], 99.0);
        assert!(out[2 * 150..].iter().all(|s| *s == 0.0));
        assert_eq!(done(&mut rig), vec![(CueId::from_u128(1), true)]);
    }

    #[test]
    fn mono_goes_to_both_front_channels_with_gain() {
        let mut rig = rig(4);
        rig.commands
            .push(MixerCommand::Add(voice(1, &[1.0; 50], 1, RATE, -6.0)))
            .unwrap();
        let out = render(&mut rig, 10, 4);
        let gain = db_to_gain(-6.0);
        assert!((out[0] - gain).abs() < 1e-6);
        assert!((out[1] - gain).abs() < 1e-6);
        assert_eq!(out[2], 0.0);
        assert_eq!(out[3], 0.0);
    }

    #[test]
    fn resampling_changes_the_number_of_frames() {
        let mut rig = rig(1);
        // 100 frames at twice the output rate play in about 50 output frames.
        rig.commands
            .push(MixerCommand::Add(voice(1, &[1.0; 100], 1, RATE * 2, 0.0)))
            .unwrap();
        let out = render(&mut rig, 100, 1);
        let audible = out.iter().filter(|s| s.abs() > 0.5).count();
        assert!((48..=52).contains(&audible), "{audible}");
    }

    #[test]
    fn stop_fades_quickly_and_is_not_a_natural_end() {
        let mut rig = rig(1);
        rig.commands
            .push(MixerCommand::Add(voice(1, &[1.0; 1000], 1, RATE, 0.0)))
            .unwrap();
        render(&mut rig, 10, 1);
        rig.commands
            .push(MixerCommand::Stop(CueId::from_u128(1)))
            .unwrap();
        let out = render(&mut rig, 20, 1);
        assert!(out[0] < 1.0);
        assert!(out[10..].iter().all(|s| *s == 0.0));
        assert_eq!(done(&mut rig), vec![(CueId::from_u128(1), false)]);
    }

    #[test]
    fn fades_reach_their_target() {
        let mut rig = rig(1);
        rig.commands
            .push(MixerCommand::Add(voice(1, &[1.0; 1000], 1, RATE, 0.0)))
            .unwrap();
        rig.commands
            .push(MixerCommand::Fade {
                cue: CueId::from_u128(1),
                to_db: -20.0,
                frames: 100,
                curve: FadeCurve::SCurve,
            })
            .unwrap();
        let out = render(&mut rig, 200, 1);
        assert!(out[50] < 1.0 && out[50] > 0.1);
        assert!((out[150] - 0.1).abs() < 1e-3);
    }

    #[test]
    fn crosspoints_fade_to_a_new_matrix() {
        // Mono to outputs 1 and 2, then faded to output 2 alone at -6 dB.
        let mut rig = rig(2);
        rig.commands
            .push(MixerCommand::Add(voice(1, &[1.0; 4000], 1, RATE, 0.0)))
            .unwrap();
        let before = render(&mut rig, 10, 2);
        assert!((before[10] - 1.0).abs() < 1e-3 && (before[11] - 1.0).abs() < 1e-3);
        rig.commands
            .push(MixerCommand::FadeRoutes {
                cue: CueId::from_u128(1),
                routes: Box::new(Routes::from_matrix(&[vec![None, Some(-6.0)]], 1, 2)),
                frames: 100,
            })
            .unwrap();
        let out = render(&mut rig, 200, 2);
        // Halfway, both are on their way.
        let (left, right) = (out[100], out[101]);
        assert!(left > 0.3 && left < 0.7, "{left}");
        assert!(right > db_to_gain(-6.0) && right < 1.0, "{right}");
        // At the end, output 1 is silent and output 2 at -6 dB.
        assert!(out[300].abs() < 1e-4, "{}", out[300]);
        assert!((out[301] - db_to_gain(-6.0)).abs() < 1e-3, "{}", out[301]);
    }

    #[test]
    fn relative_fades_move_from_where_the_level_is_heading() {
        let mut rig = rig(1);
        rig.commands
            .push(MixerCommand::Add(voice(1, &[1.0; 4000], 1, RATE, -6.0)))
            .unwrap();
        let by = |by_db: f32, frames: u32| MixerCommand::FadeBy {
            cue: CueId::from_u128(1),
            by_db,
            frames,
            curve: FadeCurve::Linear,
        };
        rig.commands.push(by(-14.0, 100)).unwrap();
        let out = render(&mut rig, 150, 1);
        assert!((out[120] - 0.1).abs() < 1e-3, "{}", out[120]);
        // Halfway through a fade down, another relative fade starts from
        // where the first was going, not from where it had got to.
        rig.commands.push(by(-20.0, 200)).unwrap();
        render(&mut rig, 100, 1);
        rig.commands.push(by(10.0, 0)).unwrap();
        let out = render(&mut rig, 10, 1);
        assert!((out[5] - db_to_gain(-30.0)).abs() < 1e-4, "{}", out[5]);
    }

    #[test]
    fn ducking_multiplies_the_level_and_comes_back() {
        let mut rig = rig(1);
        rig.commands
            .push(MixerCommand::Add(voice(1, &[1.0; 2000], 1, RATE, -6.0)))
            .unwrap();
        rig.commands
            .push(MixerCommand::Duck {
                cue: CueId::from_u128(1),
                db: -14.0,
                frames: 100,
            })
            .unwrap();
        let ducked = render(&mut rig, 200, 1);
        // -6 dB of its own and -14 dB of ducking: -20 dB.
        assert!((ducked[150] - 0.1).abs() < 1e-3, "{}", ducked[150]);
        rig.commands
            .push(MixerCommand::Duck {
                cue: CueId::from_u128(1),
                db: 0.0,
                frames: 0,
            })
            .unwrap();
        let back = render(&mut rig, 10, 1);
        assert!((back[5] - db_to_gain(-6.0)).abs() < 1e-3, "{}", back[5]);
    }

    #[test]
    fn pause_holds_the_position() {
        let mut rig = rig(1);
        let source: Vec<f32> = (1..=100).map(|i| i as f32).collect();
        rig.commands
            .push(MixerCommand::Add(voice(1, &source, 1, RATE, 0.0)))
            .unwrap();
        render(&mut rig, 10, 1);
        rig.commands
            .push(MixerCommand::Pause(CueId::from_u128(1)))
            .unwrap();
        assert!(render(&mut rig, 10, 1).iter().all(|s| *s == 0.0));
        rig.commands
            .push(MixerCommand::Resume(CueId::from_u128(1)))
            .unwrap();
        assert_eq!(render(&mut rig, 1, 1), vec![11.0]);
    }

    #[test]
    fn starved_voice_waits_for_data() {
        let mut rig = rig(1);
        let (mut producer, consumer) = RingBuffer::new(16);
        let ended = Arc::new(AtomicBool::new(false));
        rig.commands
            .push(MixerCommand::Add(Box::new(Voice::new(
                config(1, 1, RATE, 0.0, 1),
                consumer,
                ended.clone(),
                Arc::default(),
            ))))
            .unwrap();
        assert!(render(&mut rig, 4, 1).iter().all(|s| *s == 0.0));
        for value in [5.0, 6.0, 7.0, 8.0] {
            producer.push(value).unwrap();
        }
        ended.store(true, Ordering::Release);
        let out = render(&mut rig, 8, 1);
        assert_eq!(&out[..4], &[5.0, 6.0, 7.0, 8.0]);
        assert!(done(&mut rig).len() == 1);
    }

    #[test]
    fn matrix_routes_channels_to_any_output() {
        let mut rig = rig(4);
        let source: Vec<f32> = (0..50).flat_map(|_| [1.0, 0.5]).collect();
        let mut config = config(1, 2, RATE, 0.0, 4);
        // Left to output 4 at full level, right to output 1 at -6 dB.
        config.routes = Routes::from_matrix(
            &[
                vec![None, None, None, Some(0.0)],
                vec![Some(-6.0), None, None, None],
            ],
            2,
            4,
        );
        rig.commands
            .push(MixerCommand::Add(voice_with(config, &source)))
            .unwrap();
        let out = render(&mut rig, 10, 4);
        let frame = &out[4 * 5..4 * 6];
        assert!((frame[0] - 0.5 * db_to_gain(-6.0)).abs() < 1e-6);
        assert_eq!(frame[1], 0.0);
        assert_eq!(frame[2], 0.0);
        assert!((frame[3] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn matrix_ignores_outputs_the_device_does_not_have() {
        let routes = Routes::from_matrix(&[vec![Some(0.0), None, Some(0.0)]], 1, 2);
        assert_eq!(routes.as_slice().len(), 1);
        assert_eq!(routes.as_slice()[0].output, 0);
    }

    #[test]
    fn stereo_is_mixed_down_on_a_single_output() {
        let mut rig = rig(1);
        let source: Vec<f32> = (0..50).flat_map(|_| [1.0, 0.5]).collect();
        rig.commands
            .push(MixerCommand::Add(voice_with(
                config(1, 2, RATE, 0.0, 1),
                &source,
            )))
            .unwrap();
        let out = render(&mut rig, 10, 1);
        assert!((out[5] - 0.75).abs() < 1e-6);
    }

    #[test]
    fn built_in_fades_shape_the_start_and_the_end() {
        let mut rig = rig(1);
        let mut config = config(1, 1, RATE, 0.0, 1);
        config.fade_in_frames = 100;
        config.fade_out = Some((400, 100));
        rig.commands
            .push(MixerCommand::Add(voice_with(config, &[1.0; 500])))
            .unwrap();
        let out = render(&mut rig, 600, 1);
        assert!(out[0] < 0.05, "starts silent: {}", out[0]);
        assert!(out[50] > 0.5 && out[50] < 1.0, "rising: {}", out[50]);
        assert!((out[200] - 1.0).abs() < 1e-6, "full level in the middle");
        assert!(out[450] < 1.0 && out[450] > 0.0, "falling: {}", out[450]);
        assert!(out[499] < 0.05, "ends silent: {}", out[499]);
        assert_eq!(done(&mut rig), vec![(CueId::from_u128(1), true)]);
    }

    #[test]
    fn a_fade_cue_does_not_cancel_the_built_in_fade_in() {
        let mut rig = rig(1);
        let mut config = config(1, 1, RATE, 0.0, 1);
        config.fade_in_frames = 200;
        rig.commands
            .push(MixerCommand::Add(voice_with(config, &[1.0; 1000])))
            .unwrap();
        rig.commands
            .push(MixerCommand::Fade {
                cue: CueId::from_u128(1),
                to_db: -20.0,
                frames: 0,
                curve: FadeCurve::Linear,
            })
            .unwrap();
        let out = render(&mut rig, 400, 1);
        assert!(out[0] < 0.01);
        assert!((out[300] - 0.1).abs() < 1e-3);
    }

    #[test]
    fn route_command_repatches_a_playing_voice() {
        let mut rig = rig(2);
        rig.commands
            .push(MixerCommand::Add(voice(1, &[1.0; 100], 1, RATE, 0.0)))
            .unwrap();
        assert_eq!(&render(&mut rig, 1, 2), &[1.0, 1.0]);
        let routes = Routes::from_matrix(&[vec![None, Some(0.0)]], 1, 2);
        rig.commands
            .push(MixerCommand::Route {
                cue: CueId::from_u128(1),
                routes: Box::new(routes),
            })
            .unwrap();
        assert_eq!(&render(&mut rig, 1, 2), &[0.0, 1.0]);
    }

    #[test]
    fn meters_report_the_peak_of_each_output_once() {
        let mut rig = rig(2);
        let source: Vec<f32> = (0..50).flat_map(|_| [0.5, -0.25]).collect();
        rig.commands
            .push(MixerCommand::Add(voice(1, &source, 2, RATE, 0.0)))
            .unwrap();
        let channels = rig.channels;
        render(&mut rig, 20, channels);
        assert_eq!(rig.meters.take(), vec![0.5, 0.25]);
        assert_eq!(rig.meters.take(), vec![0.0, 0.0]);
    }

    #[test]
    fn devamp_asks_the_reader_and_ends_where_it_says() {
        let mut rig = rig(1);
        let source: Vec<f32> = (0..46).map(|i| (i + 1) as f32).collect();
        let devamp = Arc::new(DevampControl::default());
        rig.commands
            .push(MixerCommand::Add(voice_with_devamp(
                config(1, 1, RATE, 0.0, 1),
                &source,
                devamp.clone(),
            )))
            .unwrap();
        // Eight frames out: ten read, counting those read ahead for the
        // interpolation.
        assert_eq!(render(&mut rig, 8, 1)[7], 8.0);
        rig.commands
            .push(MixerCommand::Devamp(CueId::from_u128(1)))
            .unwrap();
        render(&mut rig, 1, 1);
        assert_eq!(devamp.requested(), Some(10));
        // Asked twice, it asks once.
        rig.commands
            .push(MixerCommand::Devamp(CueId::from_u128(1)))
            .unwrap();
        render(&mut rig, 1, 1);
        // The pass ends at frame 16.
        devamp.answer(16, DEVAMP_END);
        let out = render(&mut rig, 40, 1);
        assert_eq!(out[5], 16.0);
        assert!(
            out[6..].iter().all(|sample| *sample == 0.0),
            "{:?}",
            &out[..12]
        );
        // It ended on its own account, so the cue completes.
        assert_eq!(done(&mut rig), vec![(CueId::from_u128(1), true)]);
    }

    #[test]
    fn devamp_into_the_next_slice_drops_what_the_reader_wrote_ahead() {
        let mut rig = rig(1);
        let source: Vec<f32> = (0..20).map(|i| (i + 1) as f32).collect();
        let devamp = Arc::new(DevampControl::default());
        rig.commands
            .push(MixerCommand::Add(voice_with_devamp(
                config(1, 1, RATE, 0.0, 1),
                &source,
                devamp.clone(),
            )))
            .unwrap();
        render(&mut rig, 2, 1);
        rig.commands
            .push(MixerCommand::Devamp(CueId::from_u128(1)))
            .unwrap();
        render(&mut rig, 1, 1);
        // Frames 11 to 15 were a pass the reader wrote ahead: they go.
        devamp.answer(10, 5);
        let out = render(&mut rig, 20, 1);
        let played: Vec<f32> = out.into_iter().filter(|sample| *sample != 0.0).collect();
        assert_eq!(
            played,
            [
                4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 16.0, 17.0, 18.0, 19.0, 20.0
            ]
        );
    }

    #[test]
    fn a_path_moves_the_sound_from_one_output_to_the_other_leg_by_leg() {
        let mut rig = rig(2);
        rig.commands
            .push(MixerCommand::Add(voice(1, &[1.0; 40_000], 1, RATE, 0.0)))
            .unwrap();
        // Three legs of 1000 frames: to the left, to both, to the right.
        let leg = |left: f32, right: f32| {
            let mut routes = Routes::empty();
            routes.push(0, 0, left);
            routes.push(0, 1, right);
            (routes, 1000)
        };
        let path = Arc::new(Path {
            legs: vec![leg(1.0, 0.0), leg(0.7, 0.7), leg(0.0, 1.0)],
        });
        rig.commands
            .push(MixerCommand::FadePath {
                cue: CueId::from_u128(1),
                path,
            })
            .unwrap();
        // Blocks of 100 frames, as a device would ask for them.
        let mut out = Vec::new();
        for _ in 0..40 {
            out.extend(render(&mut rig, 100, 2));
        }
        let at = |frame: usize| (out[frame * 2], out[frame * 2 + 1]);
        // End of the first leg: left only. End of the second: both. End of the third: right only.
        let (l, r) = at(990);
        assert!(l > 0.95 && r < 0.05, "{l} {r}");
        let (l, r) = at(1990);
        assert!((l - 0.7).abs() < 0.05 && (r - 0.7).abs() < 0.05, "{l} {r}");
        let (l, r) = at(2990);
        assert!(l < 0.05 && r > 0.95, "{l} {r}");
        // And it stays where the path ended.
        let (l, r) = at(3900);
        assert!(l < 0.01 && r > 0.99, "{l} {r}");
    }
}
