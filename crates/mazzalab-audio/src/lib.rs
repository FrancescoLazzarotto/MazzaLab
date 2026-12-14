//! mazzalab-audio
//!
//! Audio cue playback:
//!
//! * [`probe`] reads a file's length and format (used to fill
//!   `AudioCue::media_duration` so the engine knows when cues end) and
//!   [`waveform`] reduces a file to peaks for display;
//! * [`output_devices`] lists the machine's outputs, and a show picks one
//!   with a [`DeviceRequest`];
//! * a reader thread per playing cue decodes ahead into a lock-free ring
//!   buffer; cues at a playhead are decoded before GO ([`AudioOutput::preload`])
//!   so they start without waiting for the disk;
//! * the mixer, running in the device callback, resamples, applies levels,
//!   fades and the routing matrix, and sums every voice without allocating
//!   or locking;
//! * [`AudioOutput`] turns engine events (start, stop, pause, fade, panic)
//!   into mixer commands;
//! * [`LtcInput`] reads linear timecode from a channel of an input.

mod decode;
mod device;
mod effects;
mod input;
mod load;
mod loudness;
mod ltc;
mod mixer;
mod stretch;
mod waveform;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use mazzalab_core::{
    ActionLength, AudioCue, Cue, CueId, CueKind, FadeCurve, MicCue, TimecodeCue, TimecodeSignal,
    Workspace, effective_matrix,
};
use mazzalab_engine::{Event, EventKind};
use rtrb::{Producer, RingBuffer};
use thiserror::Error;

pub use decode::{MediaInfo, probe};
pub use device::{DeviceInfo, DeviceRequest, OutputDevice, output_devices};
pub use input::{InputDevice, LtcInput, LtcInputInfo, input_devices};
pub use load::AudioLoad;
pub use loudness::loudness;
pub use mixer::Meters;

/// What the output meters read, in dBFS (the loudness in LUFS).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MeterLevels {
    /// The highest sample of each output channel since the last reading.
    pub peaks: Vec<f32>,
    /// The RMS of each output channel over about the last 300 ms.
    pub rms: Vec<f32>,
    /// The loudness of the whole mix over about the last 400 ms (K-weighted,
    /// as BS.1770 measures it); `None` for silence.
    pub lufs: Option<f32>,
    /// The highest sample each playing sound gave the mix since the last
    /// reading, before the master, effects and output channels.
    pub cues: Vec<(CueId, f32)>,
}
pub use waveform::{Waveform, waveform};

use decode::{DevampControl, Playback};
use mixer::{Mixer, MixerCommand, MixerEvent, Path as RoomPath, Routes, Voice, VoiceConfig};

/// Seconds of audio each reader decodes ahead.
const READ_AHEAD_SECONDS: f64 = 1.0;
/// How many cues are kept decoded ahead of GO.
const MAX_PRELOADED: usize = 16;
/// Glide applied when a playing cue's level is edited.
const LIVE_EDIT_SECONDS: f64 = 0.03;
/// Meter readings below this are reported as this.
pub const METER_FLOOR_DB: f32 = -120.0;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("audio device: {0}")]
    Device(String),
    #[error("{path}: {message}")]
    Media { path: PathBuf, message: String },
}

/// Fills `media_duration` and `media_channels` for every audio cue whose
/// file can be probed. Returns the cues whose file could not be read, with
/// the reason.
pub fn probe_workspace(workspace: &mut Workspace, base_dir: &Path) -> Vec<(CueId, String)> {
    let mut problems = Vec::new();
    let audio_cues: Vec<(CueId, PathBuf)> = workspace
        .cues()
        .filter_map(|cue| match &cue.kind {
            CueKind::Audio(AudioCue {
                file: Some(file), ..
            }) => Some((cue.id, base_dir.join(file))),
            _ => None,
        })
        .collect();
    for (id, path) in audio_cues {
        match probe(&path) {
            Ok(info) => {
                if let Some(CueKind::Audio(audio)) =
                    workspace.find_cue_mut(id).map(|cue| &mut cue.kind)
                {
                    audio.media_duration = info.duration.or(audio.media_duration);
                    audio.media_channels = Some(info.channels as u8);
                }
            }
            Err(error) => problems.push((id, error.to_string())),
        }
    }
    problems
}

type FinishedCallback = Arc<dyn Fn(CueId) + Send + Sync>;

/// A cue with a voice in the mix.
#[derive(Debug)]
struct Playing {
    /// Tells this voice apart from an earlier one of the same cue.
    serial: u64,
    /// What the voice gives the mix, for the meters.
    peak: Arc<AtomicU32>,
    /// What the voice was built from, to notice live edits.
    definition: AudioCue,
    channels: usize,
}

/// A voice decoded ahead of GO.
struct Preloaded {
    definition: AudioCue,
    /// How far into the cue's action the voice starts.
    into: Duration,
    voice: Box<Voice>,
    channels: usize,
}

type PlayingMap = Arc<Mutex<HashMap<CueId, Playing>>>;

/// `cue` itself, or the audio cues inside it when it is a group.
fn sounds_in(workspace: &Workspace, cue: CueId) -> Vec<CueId> {
    fn collect(cue: &Cue, out: &mut Vec<CueId>) {
        match &cue.kind {
            CueKind::Audio(_) => out.push(cue.id),
            _ => {
                for child in cue.children() {
                    collect(child, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    if let Some(cue) = workspace.find_cue(cue) {
        collect(cue, &mut out);
    }
    out
}

/// Room for a Mic cue's input ahead of the mix: the most it can lag.
const MIC_ROOM_SECONDS: f64 = 0.08;
/// How much of a Mic cue's input gathers before it sounds.
const MIC_PREFILL_MS: usize = 20;

/// Plays audio cues on an output device.
pub struct AudioOutput {
    commands: Producer<MixerCommand>,
    info: DeviceInfo,
    meters: Arc<Meters>,
    base_dir: PathBuf,
    on_finished: FinishedCallback,
    playing: PlayingMap,
    preloaded: HashMap<CueId, Preloaded>,
    /// Cues loaded to a time, counted from the start of their pre-wait.
    loaded: HashMap<CueId, Duration>,
    next_serial: u64,
    /// The show's audio settings as last synced: loudness normalization.
    audio_settings: mazzalab_core::AudioSettings,
    /// The live inputs of running Mic cues.
    mics: HashMap<CueId, input::MicInput>,
    /// What went wrong, for [`take_problems`](Self::take_problems).
    problems: Vec<String>,
    /// While a batch of events is handled, the commands it gives, held back
    /// so they reach the audio thread together.
    batch: Option<Vec<MixerCommand>>,
    _device: device::DeviceThread,
    _housekeeping: JoinHandle<()>,
}

impl std::fmt::Debug for AudioOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioOutput")
            .field("info", &self.info)
            .field("base_dir", &self.base_dir)
            .finish_non_exhaustive()
    }
}

impl AudioOutput {
    /// Opens an output device. `base_dir` resolves relative media paths
    /// (normally the show file's folder); `on_finished` is called when a
    /// cue's audio plays to its natural end.
    pub fn start(
        base_dir: impl Into<PathBuf>,
        request: DeviceRequest,
        on_finished: impl Fn(CueId) + Send + Sync + 'static,
    ) -> Result<Self, AudioError> {
        let (commands, command_rx) = RingBuffer::new(1024);
        let (event_tx, mut events) = RingBuffer::new(1024);
        let (meters_tx, meters_rx) = std::sync::mpsc::channel();
        let (info, device) = device::start(request, move |info| {
            let meters = Arc::new(Meters::new(info.channels));
            let _ = meters_tx.send(meters.clone());
            Mixer::new(
                command_rx,
                event_tx,
                info.channels,
                info.sample_rate,
                meters,
            )
        })?;
        let meters = meters_rx
            .recv()
            .map_err(|_| AudioError::Device("audio thread exited".into()))?;

        let on_finished: FinishedCallback = Arc::new(on_finished);
        let callback = on_finished.clone();
        let playing: PlayingMap = Arc::default();
        let playing_cues = playing.clone();
        // Receives voices leaving the mix: reports natural ends and frees them
        // away from the audio thread.
        let housekeeping = std::thread::Builder::new()
            .name("mazzalab-audio-housekeeping".into())
            .spawn(move || {
                loop {
                    while let Ok(event) = events.pop() {
                        match event {
                            MixerEvent::Done { voice, natural } => {
                                let mut playing = lock(&playing_cues);
                                if playing
                                    .get(&voice.cue)
                                    .is_some_and(|entry| entry.serial == voice.serial)
                                {
                                    playing.remove(&voice.cue);
                                }
                                drop(playing);
                                if natural {
                                    callback(voice.cue);
                                }
                                drop(voice);
                            }
                            MixerEvent::Garbage(garbage) => drop(garbage),
                            MixerEvent::OldPath(path) => drop(path),
                            MixerEvent::OldStrips(old) => drop(old),
                            MixerEvent::OldEffects(old) => drop(old),
                        }
                    }
                    if events.is_abandoned() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            })
            .map_err(|error| AudioError::Device(error.to_string()))?;

        tracing::info!(
            device = %info.name,
            rate = info.sample_rate,
            channels = info.channels,
            buffer = ?info.buffer_size,
            "audio output started"
        );
        Ok(Self {
            commands,
            info,
            meters,
            base_dir: base_dir.into(),
            on_finished,
            playing,
            preloaded: HashMap::new(),
            loaded: HashMap::new(),
            next_serial: 0,
            audio_settings: mazzalab_core::AudioSettings::default(),
            mics: HashMap::new(),
            problems: Vec::new(),
            batch: None,
            _device: device,
            _housekeeping: housekeeping,
        })
    }

    pub fn info(&self) -> &DeviceInfo {
        &self.info
    }

    /// Relative media paths start from `base_dir` for the sounds started
    /// from now on.
    pub fn set_base_dir(&mut self, base_dir: impl Into<PathBuf>) {
        self.base_dir = base_dir.into();
    }

    pub fn set_master_db(&mut self, db: f32) {
        self.send(MixerCommand::Master(db));
    }

    /// The effects on the mix from now on, in order, after the master level:
    /// what was there before is replaced and starts from silence.
    pub fn set_effects(&mut self, effects: &[mazzalab_core::OutputEffect]) {
        let chain = effects::Chain::build(effects, self.info.sample_rate, self.info.channels);
        self.send(MixerCommand::Effects(Box::new(chain)));
    }

    /// What the output channels do to the mix from now on: trim, mute,
    /// polarity and delay, by channel. Channels past the end of the list
    /// are left as they are.
    pub fn set_channels(&mut self, channels: &[mazzalab_core::OutputChannel]) {
        let settings = mixer::StripSettings::of(channels, self.info.sample_rate);
        self.send(MixerCommand::Strips(Box::new(settings)));
    }

    /// How hard the audio thread has worked since the previous call, and
    /// how many of its callbacks came late since the device opened.
    pub fn take_load(&self) -> AudioLoad {
        self.meters.load.take()
    }

    /// How much audio the device has rendered since it opened: its sample
    /// clock, for a show to keep time against. `None` until it has rendered
    /// anything.
    pub fn clock(&self) -> Option<Duration> {
        self.meters.load.clock()
    }

    /// What the output meters read: peaks since the previous call, and the
    /// RMS and loudness of the last moments.
    pub fn take_meter_levels(&self) -> MeterLevels {
        let (squares, power) = self.meters.powers();
        let db = |square: f32| {
            if square > 0.0 {
                (10.0 * square.log10()).max(METER_FLOOR_DB)
            } else {
                METER_FLOOR_DB
            }
        };
        let lufs = (power > 0.0).then(|| loudness::power_to_lufs(f64::from(power)) as f32);
        MeterLevels {
            peaks: self.take_peaks_db(),
            rms: squares.into_iter().map(db).collect(),
            lufs: lufs.filter(|lufs| *lufs > METER_FLOOR_DB),
            cues: self.take_cue_peaks_db(),
        }
    }

    /// Peak level in dBFS of every sound playing, since the previous call.
    fn take_cue_peaks_db(&self) -> Vec<(CueId, f32)> {
        lock(&self.playing)
            .iter()
            .map(|(cue, playing)| {
                let peak = f32::from_bits(playing.peak.swap(0, Ordering::Relaxed));
                let db = if peak > 0.0 {
                    (20.0 * peak.log10()).max(METER_FLOOR_DB)
                } else {
                    METER_FLOOR_DB
                };
                (*cue, db)
            })
            .collect()
    }

    /// Peak level in dBFS of every output channel since the previous call.
    pub fn take_peaks_db(&self) -> Vec<f32> {
        self.meters
            .take()
            .into_iter()
            .map(|peak| {
                if peak > 0.0 {
                    (20.0 * peak.log10()).max(METER_FLOOR_DB)
                } else {
                    METER_FLOOR_DB
                }
            })
            .collect()
    }

    /// The cues that currently have a voice in the mix.
    pub fn playing_cues(&self) -> Vec<CueId> {
        lock(&self.playing).keys().copied().collect()
    }

    /// Reacts to a batch of engine events.
    ///
    /// What they set off reaches the audio thread in one piece, so cues
    /// that start together begin on the same sample, not one callback apart.
    pub fn handle_events(&mut self, workspace: &Workspace, events: &[Event]) {
        self.batch = Some(Vec::new());
        self.handle_batch(workspace, events);
        self.flush();
    }

    fn handle_batch(&mut self, workspace: &Workspace, events: &[Event]) {
        for event in events {
            match event.kind {
                EventKind::ActionStarted { cue, armed: true } => {
                    let Some(definition) = workspace.find_cue(cue) else {
                        continue;
                    };
                    match &definition.kind {
                        CueKind::Audio(audio) => {
                            // A loaded cue's time includes its pre-wait.
                            let into = self.loaded.remove(&cue).map_or(Duration::ZERO, |time| {
                                time.saturating_sub(definition.pre_wait)
                            });
                            self.play(cue, audio, into);
                        }
                        CueKind::Mic(mic) => self.play_mic(cue, mic),
                        CueKind::Timecode(timecode) if timecode.signal == TimecodeSignal::Ltc => {
                            let into = self.loaded.remove(&cue).map_or(Duration::ZERO, |time| {
                                time.saturating_sub(definition.pre_wait)
                            });
                            self.play_ltc(cue, timecode, into);
                        }
                        CueKind::Fade(fade) => {
                            // Moving a sound to a place in the room, or to a matrix.
                            let room = self
                                .audio_settings
                                .room
                                .clone()
                                .filter(|room| !room.speakers.is_empty());
                            // A path through the room, leg by leg.
                            if let (Some(target), Some(room), false) =
                                (definition.target, room.as_ref(), fade.path.is_empty())
                            {
                                let total = self.frames(fade.duration);
                                for cue in sounds_in(workspace, target) {
                                    let channels =
                                        lock(&self.playing).get(&cue).map(|entry| entry.channels);
                                    if let Some(channels) = channels {
                                        let legs = path_legs(
                                            room,
                                            &fade.path,
                                            channels,
                                            self.info.channels,
                                            total,
                                            fade.duration,
                                        );
                                        self.send(MixerCommand::FadePath {
                                            cue,
                                            path: Arc::new(RoomPath { legs }),
                                        });
                                    }
                                }
                            }
                            let to_place = if fade.path.is_empty() {
                                fade.placement.zip(room.as_ref())
                            } else {
                                None
                            };
                            if let (Some(target), true) = (
                                definition.target,
                                to_place.is_some() || fade.matrix.is_some(),
                            ) {
                                let frames = self.frames(fade.duration);
                                for cue in sounds_in(workspace, target) {
                                    let channels =
                                        lock(&self.playing).get(&cue).map(|entry| entry.channels);
                                    if let Some(channels) = channels {
                                        let matrix = match (to_place, &fade.matrix) {
                                            (Some((placement, room)), _) => {
                                                room.matrix(placement, channels)
                                            }
                                            (None, Some(matrix)) => matrix.clone(),
                                            (None, None) => continue,
                                        };
                                        let routes = Routes::from_matrix(
                                            &matrix,
                                            channels,
                                            self.info.channels,
                                        );
                                        self.send(MixerCommand::FadeRoutes {
                                            cue,
                                            routes: Box::new(routes),
                                            frames,
                                        });
                                    }
                                }
                            }
                            if let (Some(target), Some(level)) = (definition.target, fade.level_db)
                            {
                                // A group's fade takes every sound in it.
                                let frames = self.frames(fade.duration);
                                for cue in sounds_in(workspace, target) {
                                    self.send(if fade.relative {
                                        MixerCommand::FadeBy {
                                            cue,
                                            by_db: level as f32,
                                            frames,
                                            curve: fade.curve,
                                        }
                                    } else {
                                        MixerCommand::Fade {
                                            cue,
                                            to_db: level as f32,
                                            frames,
                                            curve: fade.curve,
                                        }
                                    });
                                }
                            }
                        }
                        _ => {}
                    }
                }
                EventKind::Loaded { cue, time } => {
                    self.loaded.insert(cue, time);
                }
                EventKind::Unloaded(cue) => {
                    self.loaded.remove(&cue);
                }
                EventKind::Devamped(cue) => self.send(MixerCommand::Devamp(cue)),
                EventKind::Stopped(cue) => {
                    self.send(MixerCommand::Stop(cue));
                    // A live input closes with its cue.
                    self.mics.remove(&cue);
                }
                EventKind::Paused(cue) => self.send(MixerCommand::Pause(cue)),
                EventKind::Resumed(cue) => self.send(MixerCommand::Resume(cue)),
                EventKind::FadingOut { cue, fade } => self.send(MixerCommand::Fade {
                    cue,
                    to_db: mixer::SILENT_DB,
                    frames: self.frames(fade),
                    curve: FadeCurve::Linear,
                }),
                EventKind::Ducked { cue, by_db, fade } => self.send(MixerCommand::Duck {
                    cue,
                    db: -(by_db as f32),
                    frames: self.frames(fade),
                }),
                EventKind::Unducked { cue, fade } => self.send(MixerCommand::Duck {
                    cue,
                    db: 0.0,
                    frames: self.frames(fade),
                }),
                // A panic fades every sound, whichever cue owns it.
                EventKind::Panicking { fade, .. } => self.send(MixerCommand::FadeAll {
                    frames: self.frames(fade),
                }),
                _ => {}
            }
        }
    }

    /// Decodes ahead the audio of `cues` (and of the cues inside them), so
    /// that starting them does not wait for the disk. Call it with the cues
    /// standing by at the playheads whenever those move or the show is
    /// edited; anything preloaded earlier and no longer listed is let go.
    pub fn preload(&mut self, workspace: &Workspace, cues: &[CueId]) {
        let mut wanted = Vec::new();
        for cue in cues.iter().filter_map(|cue| workspace.find_cue(*cue)) {
            collect_audio(cue, &mut wanted);
        }
        wanted.truncate(MAX_PRELOADED);

        // A loaded cue is decoded from where it will start.
        let wanted: Vec<(CueId, &AudioCue, Duration)> = wanted
            .into_iter()
            .map(|(cue, audio, pre_wait)| {
                let into = self
                    .loaded
                    .get(&cue)
                    .map_or(Duration::ZERO, |time| time.saturating_sub(pre_wait));
                (cue, audio, into)
            })
            .collect();
        self.preloaded.retain(|id, preloaded| {
            wanted.iter().any(|(cue, audio, into)| {
                cue == id && **audio == preloaded.definition && *into == preloaded.into
            })
        });
        for (cue, audio, into) in wanted {
            if !self.preloaded.contains_key(&cue)
                && let Ok((voice, channels)) = self.build_voice(cue, audio, into)
            {
                self.preloaded.insert(
                    cue,
                    Preloaded {
                        definition: audio.clone(),
                        into,
                        voice,
                        channels,
                    },
                );
            }
        }
    }

    /// Applies edits made to cues while they play: a changed level glides to
    /// its new value and a changed matrix is repatched.
    pub fn sync(&mut self, workspace: &Workspace) {
        let before = std::mem::replace(&mut self.audio_settings, workspace.settings.audio.clone());
        if before.normalize_lufs != self.audio_settings.normalize_lufs {
            // Decoded ahead at the old level.
            self.preloaded.clear();
        }
        let mut commands = Vec::new();
        {
            let mut playing = lock(&self.playing);
            for (cue, entry) in playing.iter_mut() {
                let Some(CueKind::Audio(audio)) = workspace.find_cue(*cue).map(|cue| &cue.kind)
                else {
                    continue;
                };
                let was =
                    entry.definition.level_db + before.normalize_gain(entry.definition.media_lufs);
                let is = audio.level_db + self.audio_settings.normalize_gain(audio.media_lufs);
                if is != was {
                    commands.push(MixerCommand::Fade {
                        cue: *cue,
                        to_db: is as f32,
                        frames: self.frames(Duration::from_secs_f64(LIVE_EDIT_SECONDS)),
                        curve: FadeCurve::Linear,
                    });
                }
                // The room moved, or the cue was put somewhere else in it.
                let was_routed = effective_matrix(
                    &entry.definition.matrix,
                    entry.definition.placement,
                    before.room.as_ref(),
                    entry.channels,
                );
                let is_routed = effective_matrix(
                    &audio.matrix,
                    audio.placement,
                    self.audio_settings.room.as_ref(),
                    entry.channels,
                );
                if is_routed != was_routed {
                    commands.push(MixerCommand::Route {
                        cue: *cue,
                        routes: Box::new(self.routes(audio, entry.channels)),
                    });
                }
                entry.definition = audio.clone();
            }
        }
        for command in commands {
            self.send(command);
        }
    }

    /// Plays a cue's audio by itself, outside the show: whatever was being
    /// auditioned stops, and the cue is heard with its trims, level and
    /// fades on the first outputs of this device, whatever its routing.
    pub fn audition(&mut self, cue: CueId, audio: &AudioCue) {
        self.stop_all();
        let plain = AudioCue {
            matrix: None,
            placement: None,
            // Heard once through, so it ends on its own.
            infinite_loop: false,
            ..audio.clone()
        };
        self.play(cue, &plain, Duration::ZERO);
    }

    /// Stops every voice immediately (with a de-click fade).
    pub fn stop_all(&mut self) {
        self.send(MixerCommand::StopAll);
    }

    fn frames(&self, duration: Duration) -> u32 {
        (duration.as_secs_f64() * f64::from(self.info.sample_rate)).round() as u32
    }

    fn send(&mut self, command: MixerCommand) {
        if let Some(batch) = &mut self.batch {
            batch.push(command);
        } else if self.commands.push(command).is_err() {
            tracing::warn!("audio command queue full; command dropped");
        }
    }

    /// Sends what [`send`](Self::send) held back, all at once.
    fn flush(&mut self) {
        if let Some(batch) = self.batch.take() {
            send_together(&mut self.commands, batch);
        }
    }

    fn routes(&self, audio: &AudioCue, channels: usize) -> Routes {
        let matrix = effective_matrix(
            &audio.matrix,
            audio.placement,
            self.audio_settings.room.as_ref(),
            channels,
        );
        match &matrix {
            Some(matrix) => Routes::from_matrix(matrix, channels, self.info.channels),
            None => Routes::default_for(channels, self.info.channels),
        }
    }

    /// Opens the cue's file and builds a voice whose reader is already
    /// decoding, starting `into` the cue's action. Returns the voice and its
    /// channel count.
    fn build_voice(
        &mut self,
        cue: CueId,
        audio: &AudioCue,
        into: Duration,
    ) -> Result<(Box<Voice>, usize), ()> {
        let file = audio.file.as_ref().ok_or(())?;
        let path = self.base_dir.join(file);
        let source = decode::open(&path).map_err(|error| {
            tracing::warn!(%error, "cannot play audio cue");
        })?;
        let info = source.info;
        let capacity = (READ_AHEAD_SECONDS * f64::from(info.sample_rate)) as usize * info.channels;
        let (producer, consumer) = RingBuffer::new(capacity.max(1024));
        let ended = Arc::new(AtomicBool::new(false));
        let devamp = Arc::new(DevampControl::default());

        // Where in the file `into` lands: which slice, which pass of it,
        // how far in. The file's own length stands in for one not probed.
        let rate = if audio.rate.is_finite() && audio.rate > 0.0 {
            audio.rate
        } else {
            1.0
        };
        let mut timeline = audio.clone();
        timeline.media_duration = audio.media_duration.or(info.duration);
        // Loaded past its end: there is nothing left to play.
        let start = timeline.locate(into.mul_f64(rate)).ok_or(())?;

        let fade_out_frames = self.frames(audio.fade_out);
        // The fade out needs to know where the end is.
        let fade_out = match CueKind::Audio(audio.clone()).action_length() {
            ActionLength::Fixed(length) if fade_out_frames > 0 => {
                let length = length.saturating_sub(into);
                let total =
                    (length.as_secs_f64() * f64::from(self.info.sample_rate)).round() as u64;
                let frames = u64::from(fade_out_frames).min(total) as u32;
                Some((total - u64::from(frames), frames))
            }
            _ => None,
        };
        self.next_serial += 1;
        let voice = Voice::new(
            VoiceConfig {
                cue,
                serial: self.next_serial,
                channels: info.channels,
                source_rate: info.sample_rate,
                output_rate: self.info.sample_rate,
                rate: audio.rate,
                keep_pitch: audio.keep_pitch,
                level_db: (audio.level_db + self.audio_settings.normalize_gain(audio.media_lufs))
                    as f32,
                routes: self.routes(audio, info.channels),
                // Started partway through, the fade in is already behind.
                fade_in_frames: if into.is_zero() {
                    self.frames(audio.fade_in)
                } else {
                    0
                },
                fade_out,
            },
            consumer,
            ended.clone(),
            devamp.clone(),
        )
        .with_effects(Box::new(effects::Chain::build(
            &audio.sound_effects,
            self.info.sample_rate,
            info.channels,
        )));
        let playback = Playback {
            segments: timeline.segments(),
            start,
        };
        decode::spawn_reader(source, playback, producer, ended, devamp).map_err(|error| {
            tracing::warn!(%error, "cannot start audio reader");
        })?;
        Ok((Box::new(voice), info.channels))
    }

    /// Sends a Timecode cue's LTC out of one output of the device, starting
    /// `into` its action.
    fn play_ltc(&mut self, cue: CueId, timecode: &TimecodeCue, into: Duration) {
        let Some((consumer, ended)) = ltc::start(timecode, into, self.info.sample_rate) else {
            (self.on_finished)(cue);
            return;
        };
        let output = usize::from(timecode.output.max(1)) - 1;
        if output >= self.info.channels {
            tracing::warn!(
                output = output + 1,
                channels = self.info.channels,
                "the device has no such output for LTC"
            );
        }
        let mut row = vec![None; self.info.channels.max(output + 1)];
        row[output] = Some(0.0);
        self.next_serial += 1;
        let voice = Voice::new(
            VoiceConfig {
                cue,
                serial: self.next_serial,
                channels: 1,
                source_rate: self.info.sample_rate,
                output_rate: self.info.sample_rate,
                rate: 1.0,
                keep_pitch: false,
                level_db: timecode.level_db as f32,
                routes: Routes::from_matrix(&[row], 1, self.info.channels),
                fade_in_frames: 0,
                fade_out: None,
            },
            consumer,
            ended,
            Arc::default(),
        );
        lock(&self.playing).insert(
            cue,
            Playing {
                serial: voice.serial,
                peak: voice.peak_handle(),
                // Not an audio cue: live edits leave it alone.
                definition: AudioCue::default(),
                channels: 1,
            },
        );
        self.send(MixerCommand::Add(Box::new(voice)));
    }

    /// Opens a Mic cue's input and puts it in the mix. The input fills a
    /// little before it sounds, so that the voice does not run dry between
    /// two input blocks; what arrives faster than it is played is dropped,
    /// which keeps the delay short.
    fn play_mic(&mut self, cue: CueId, mic: &MicCue) {
        let taken = mic.taken();
        let (input, opened, consumer) =
            match input::MicInput::start(mic.device.as_deref(), &taken, MIC_ROOM_SECONDS) {
                Ok(started) => started,
                Err(error) => {
                    self.problems.push(format!("Mic cue: {error}"));
                    return;
                }
            };
        let channels = opened.taken.len();
        let wanted = (opened.sample_rate as usize * MIC_PREFILL_MS / 1000) * channels;
        let deadline = std::time::Instant::now() + Duration::from_millis(200);
        while consumer.slots() < wanted && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.next_serial += 1;
        let routes = match &mic.matrix {
            Some(matrix) => Routes::from_matrix(matrix, channels, self.info.channels),
            None => Routes::default_for(channels, self.info.channels),
        };
        let voice = Voice::new(
            VoiceConfig {
                cue,
                serial: self.next_serial,
                channels,
                source_rate: opened.sample_rate,
                output_rate: self.info.sample_rate,
                rate: 1.0,
                keep_pitch: false,
                level_db: mic.level_db as f32,
                routes,
                fade_in_frames: self.frames(mic.fade_in),
                fade_out: None,
            },
            consumer,
            Arc::new(AtomicBool::new(false)),
            Arc::default(),
        )
        .with_effects(Box::new(effects::Chain::build(
            &mic.sound_effects,
            self.info.sample_rate,
            channels,
        )));
        self.send(MixerCommand::Add(Box::new(voice)));
        self.mics.insert(cue, input);
    }

    /// What went wrong since the previous call, for the operators.
    pub fn take_problems(&mut self) -> Vec<String> {
        std::mem::take(&mut self.problems)
    }

    fn play(&mut self, cue: CueId, audio: &AudioCue, into: Duration) {
        let ready = match self.preloaded.remove(&cue) {
            Some(preloaded) if preloaded.definition == *audio && preloaded.into == into => {
                Ok((preloaded.voice, preloaded.channels))
            }
            _ => self.build_voice(cue, audio, into),
        };
        let Ok((voice, channels)) = ready else {
            // Do not leave an open-ended cue hanging.
            (self.on_finished)(cue);
            return;
        };
        lock(&self.playing).insert(
            cue,
            Playing {
                serial: voice.serial,
                peak: voice.peak_handle(),
                definition: audio.clone(),
                channels,
            },
        );
        self.send(MixerCommand::Add(voice));
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The audio cues with a file in `cue` and everything inside it, each with
/// its pre-wait.
fn collect_audio<'a>(cue: &'a Cue, out: &mut Vec<(CueId, &'a AudioCue, Duration)>) {
    if let CueKind::Audio(audio) = &cue.kind
        && audio.file.is_some()
    {
        out.push((cue.id, audio, cue.pre_wait));
    }
    for child in cue.children() {
        collect_audio(child, out);
    }
}

/// How long one step of a path is, at most: the crosspoints glide linearly
/// between steps, and a step this short is smooth to the ear.
const PATH_STEP: f64 = 0.08;
/// The most steps of a path, so that a very long fade does not hold a very
/// long list.
const MAX_PATH_STEPS: usize = 300;

/// The crosspoints a sound goes through along `path` in `duration`, each with
/// the frames it takes to get there: the frames add up to `total`.
fn path_legs(
    room: &mazzalab_core::Room,
    path: &[mazzalab_core::Placement],
    channels: usize,
    outputs: usize,
    total: u32,
    duration: Duration,
) -> Vec<(Routes, u32)> {
    let steps = ((duration.as_secs_f64() / PATH_STEP).ceil() as usize)
        .clamp(1, MAX_PATH_STEPS)
        .min(total.max(1) as usize);
    let each = total / steps as u32;
    mazzalab_core::along(path, steps)
        .into_iter()
        .enumerate()
        .map(|(step, placement)| {
            let frames = if step + 1 == steps {
                total - each * (steps as u32 - 1)
            } else {
                each
            };
            let matrix = room.matrix(placement, channels);
            (Routes::from_matrix(&matrix, channels, outputs), frames)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use mazzalab_core::{CueList, GroupCue, GroupMode, WaitCue};

    use super::*;

    #[test]
    fn a_fade_on_a_group_takes_every_sound_inside() {
        let sound = |n| Cue::new(CueKind::Audio(AudioCue::default())).with_id(CueId::from_u128(n));
        let inner = Cue::new(CueKind::Group(GroupCue {
            mode: GroupMode::default(),
            children: vec![sound(3), Cue::new(CueKind::Wait(WaitCue::default()))],
        }));
        let group = Cue::new(CueKind::Group(GroupCue {
            mode: GroupMode::default(),
            children: vec![sound(1), inner, sound(2)],
        }));
        let group_id = group.id;
        let mut workspace = Workspace::new("fades");
        workspace.cue_lists = vec![CueList::new("Main").with_cues(vec![group, sound(4)])];
        assert_eq!(
            sounds_in(&workspace, group_id),
            [1, 3, 2].map(CueId::from_u128)
        );
        assert_eq!(
            sounds_in(&workspace, CueId::from_u128(4)),
            [CueId::from_u128(4)]
        );
    }
}

/// Puts `commands` in the queue so that the audio thread sees all of them
/// or none: a callback never takes some of a batch and leaves the rest for
/// the next one. A batch larger than the room left is sent as it fits.
fn send_together(queue: &mut Producer<MixerCommand>, commands: Vec<MixerCommand>) {
    if commands.is_empty() {
        return;
    }
    let count = commands.len();
    match queue.write_chunk_uninit(count) {
        Ok(chunk) => {
            chunk.fill_from_iter(commands);
        }
        Err(_) => {
            for command in commands {
                if queue.push(command).is_err() {
                    tracing::warn!("audio command queue full; command dropped");
                }
            }
        }
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;

    #[test]
    fn a_batch_is_never_seen_in_part() {
        const BATCH: usize = 3;
        let (mut producer, mut consumer) = RingBuffer::<MixerCommand>::new(64);
        let sender = std::thread::spawn(move || {
            for _ in 0..20_000 {
                while producer.slots() < BATCH {
                    std::hint::spin_loop();
                }
                send_together(
                    &mut producer,
                    (0..BATCH).map(|_| MixerCommand::StopAll).collect(),
                );
            }
        });
        let mut taken = 0;
        while taken < 20_000 * BATCH {
            let ready = consumer.slots();
            assert_eq!(ready % BATCH, 0, "a callback saw {ready} commands");
            for _ in 0..ready {
                consumer.pop().unwrap();
            }
            taken += ready;
        }
        sender.join().unwrap();
    }

    #[test]
    fn a_batch_larger_than_the_room_goes_as_it_fits() {
        let (mut producer, consumer) = RingBuffer::<MixerCommand>::new(4);
        send_together(
            &mut producer,
            (0..6).map(|_| MixerCommand::StopAll).collect(),
        );
        assert_eq!(consumer.slots(), 4);
    }

    #[test]
    fn a_path_is_cut_into_legs_that_fill_the_time_and_walk_the_room() {
        use mazzalab_core::{Panner, Placement, Room, Speaker};
        let speaker = |name: &str, x: i32, channel: u8| Speaker {
            name: name.into(),
            x,
            y: 300,
            channel,
        };
        let room = Room {
            speakers: vec![speaker("Left", -300, 0), speaker("Right", 300, 1)],
            panner: Panner::Vbap,
            ..Room::default()
        };
        let at = |x: i32| Placement {
            x,
            y: 300,
            width: 0,
        };
        let total = 48_000 * 4;
        let legs = path_legs(
            &room,
            &[at(-300), at(300)],
            1,
            2,
            total,
            Duration::from_secs(4),
        );
        // 4 s in steps of at most 80 ms.
        assert_eq!(legs.len(), 50);
        assert_eq!(legs.iter().map(|(_, frames)| *frames).sum::<u32>(), total);
        // It begins on the left speaker and ends on the right one.
        let gain = |legs: &[(Routes, u32)], index: usize, output: u8| {
            legs[index]
                .0
                .as_slice()
                .iter()
                .find(|route| route.output == output)
                .map_or(0.0, |route| route.gain)
        };
        assert!(gain(&legs, 0, 0) > gain(&legs, 0, 1));
        assert!(gain(&legs, 49, 1) > gain(&legs, 49, 0));
        // In the middle the two are about even.
        assert!((gain(&legs, 24, 0) - gain(&legs, 24, 1)).abs() < 0.1);
        // A fade shorter than a step is one leg; none at all makes one frame.
        assert_eq!(
            path_legs(&room, &[at(0)], 1, 2, 100, Duration::from_millis(10)).len(),
            1
        );
        assert_eq!(
            path_legs(&room, &[at(0), at(5)], 1, 2, 0, Duration::ZERO).len(),
            1
        );
    }
}
