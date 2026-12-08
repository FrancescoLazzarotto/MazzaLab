//! The backends that turn engine events into sound and network messages.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mazzalab_audio::{AudioOutput, DeviceRequest};
use mazzalab_core::{
    ActionLength, AudioSettings, CueId, CueKind, DmxOutput, TimecodeCue, TimecodeSignal,
};
use mazzalab_engine::{Event, EventKind};
use mazzalab_show::Show;

use crate::actor::{AudioStatus, Completion, DmxLevel, NoticeLevel, Output};

/// Logs every engine event; useful headless and while developing backends.
#[derive(Debug, Default)]
pub struct LogOutput;

impl Output for LogOutput {
    fn handle(&mut self, show: &Show, events: &[Event]) {
        for event in events {
            let at = event.at.as_secs_f64();
            match event.kind {
                EventKind::ActionStarted { cue, armed } => {
                    tracing::info!(at, armed, "action {}", label(show, cue));
                }
                EventKind::ActionCompleted(cue) => tracing::info!(at, "done {}", label(show, cue)),
                EventKind::Stopped(cue) => tracing::info!(at, "stop {}", label(show, cue)),
                EventKind::Panicking { cue, .. } => {
                    tracing::info!(at, "panic {}", label(show, cue));
                }
                _ => tracing::debug!(at, ?event.kind),
            }
        }
    }
}

/// A cue as operators know it: number and name.
fn label(show: &Show, cue: CueId) -> String {
    show.workspace().find_cue(cue).map_or_else(
        || cue.to_string(),
        |cue| {
            format!(
                "{} {}",
                cue.number.as_deref().unwrap_or("-"),
                cue.display_name()
            )
        },
    )
}

/// The cues standing by at the playhead of every list.
fn playheads(show: &Show) -> Vec<CueId> {
    show.workspace()
        .cue_lists
        .iter()
        .filter_map(|list| show.engine().playhead(list.id))
        .collect()
}

/// The cues worth decoding ahead: those standing by at a playhead, and
/// those loaded to a time, which someone is about to start.
fn preload_targets(show: &Show) -> Vec<CueId> {
    let mut cues = playheads(show);
    cues.extend(show.engine().loaded_cues().map(|(cue, _)| cue));
    cues
}

/// Plays audio cues on the device chosen in the show's audio settings, and
/// follows those settings while the show runs.
#[derive(Debug)]
pub struct AudioBackend {
    base_dir: PathBuf,
    completion: Completion,
    output: Option<AudioOutput>,
    /// The settings the device was last opened with; `None` before the
    /// first attempt.
    applied: Option<AudioSettings>,
    error: Option<String>,
    /// The output cues are auditioned on, opened the first time it is
    /// needed, and the device it was opened for.
    audition: Option<(Option<String>, AudioOutput)>,
}

impl AudioBackend {
    /// The device is opened on the first [`Output::sync`], when the show's
    /// settings are known. Finished sounds are reported through `completion`.
    pub fn new(base_dir: &Path, completion: Completion) -> Self {
        Self {
            base_dir: base_dir.to_path_buf(),
            completion,
            output: None,
            applied: None,
            error: None,
            audition: None,
        }
    }

    /// Relative media paths start from `base_dir` from now on.
    fn set_base_dir(&mut self, base_dir: &Path) {
        self.base_dir = base_dir.to_path_buf();
        if let Some(output) = &mut self.output {
            output.set_base_dir(base_dir);
        }
        if let Some((_, audition)) = &mut self.audition {
            audition.set_base_dir(base_dir);
        }
    }

    /// The audition output for `device`, opened or reopened as needed.
    fn audition_output(&mut self, device: &Option<String>) -> Option<&mut AudioOutput> {
        if self
            .audition
            .as_ref()
            .is_none_or(|(opened, _)| opened != device)
        {
            self.audition = None;
            let request = DeviceRequest {
                device: device.clone(),
                ..DeviceRequest::default()
            };
            // Nothing in the show waits for an audition to end.
            match AudioOutput::start(&self.base_dir, request, |_| {}) {
                Ok(output) => self.audition = Some((device.clone(), output)),
                Err(error) => self
                    .completion
                    .notify(NoticeLevel::Error, format!("No audition output: {error}")),
            }
        }
        self.audition.as_mut().map(|(_, output)| output)
    }

    /// (Re)opens the output device for `settings`. Sounds playing on the
    /// previous device are cut and their cues end.
    fn open(&mut self, settings: &AudioSettings) {
        if let Some(previous) = self.output.take() {
            let cut = previous.playing_cues();
            drop(previous);
            for cue in cut {
                self.completion.action_finished(cue);
            }
        }
        let request = DeviceRequest {
            device: settings.device.clone(),
            sample_rate: settings.sample_rate,
            buffer_size: settings.buffer_size,
        };
        let completion = self.completion.clone();
        match AudioOutput::start(&self.base_dir, request, move |cue| {
            completion.action_finished(cue);
        }) {
            Ok(mut output) => {
                output.set_master_db(settings.master_db as f32);
                output.set_channels(&settings.channels);
                output.set_effects(&settings.effects);
                if output.info().fallback {
                    self.completion.notify(
                        NoticeLevel::Warning,
                        format!(
                            "The audio device chosen for this show is not connected; playing on {}.",
                            output.info().name
                        ),
                    );
                }
                self.output = Some(output);
                self.error = None;
            }
            Err(error) => {
                tracing::warn!(%error, "no audio output");
                self.completion
                    .notify(NoticeLevel::Error, format!("No audio output: {error}"));
                self.error = Some(error.to_string());
            }
        }
    }
}

impl Output for AudioBackend {
    fn name(&self) -> Option<&'static str> {
        Some("audio")
    }

    fn restart(&mut self, show: &Show) -> Result<(), String> {
        let settings = show.workspace().settings.audio.clone();
        self.audition = None;
        self.open(&settings);
        self.applied = Some(settings);
        if let Some(output) = &mut self.output {
            output.sync(show.workspace());
            output.preload(show.workspace(), &preload_targets(show));
        }
        match &self.error {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    fn rebase(&mut self, base: &Path) {
        self.set_base_dir(base);
    }

    fn handle(&mut self, show: &Show, events: &[Event]) {
        let workspace = show.workspace();
        // A panic silences everything, what is being auditioned included.
        if events
            .iter()
            .any(|event| matches!(event.kind, EventKind::Panicking { .. }))
            && let Some((_, audition)) = &mut self.audition
        {
            audition.stop_all();
        }
        let Some(output) = &mut self.output else {
            // Without a device nothing reports the end of sounds whose
            // length is unknown: end them at once rather than leave them
            // running forever.
            for event in events {
                if let EventKind::ActionStarted { cue, armed: true } = event.kind
                    && let Some(CueKind::Audio(audio)) =
                        workspace.find_cue(cue).map(|cue| &cue.kind)
                    && CueKind::Audio(audio.clone()).action_length() == ActionLength::UntilReported
                {
                    self.completion.action_finished(cue);
                }
            }
            return;
        };
        output.handle_events(workspace, events);
        for problem in output.take_problems() {
            self.completion.notify(NoticeLevel::Warning, problem);
        }
        let moved = events.iter().any(|event| {
            matches!(
                event.kind,
                EventKind::PlayheadMoved { .. }
                    | EventKind::ActionStarted { .. }
                    | EventKind::Loaded { .. }
                    | EventKind::Unloaded(_)
            )
        });
        if moved {
            output.preload(workspace, &preload_targets(show));
        }
    }

    fn sync(&mut self, show: &Show) {
        let settings = &show.workspace().settings.audio;
        let reopen = self.applied.as_ref().is_none_or(|applied| {
            applied.device != settings.device
                || applied.sample_rate != settings.sample_rate
                || applied.buffer_size != settings.buffer_size
        });
        if reopen {
            self.open(settings);
        } else if self
            .applied
            .as_ref()
            .is_some_and(|applied| applied.master_db != settings.master_db)
            && let Some(output) = &mut self.output
        {
            output.set_master_db(settings.master_db as f32);
        }
        if !reopen
            && self
                .applied
                .as_ref()
                .is_some_and(|applied| applied.channels != settings.channels)
            && let Some(output) = &mut self.output
        {
            output.set_channels(&settings.channels);
        }
        if !reopen
            && self
                .applied
                .as_ref()
                .is_some_and(|applied| applied.effects != settings.effects)
            && let Some(output) = &mut self.output
        {
            output.set_effects(&settings.effects);
        }
        self.applied = Some(settings.clone());
        if let Some(output) = &mut self.output {
            output.sync(show.workspace());
            output.preload(show.workspace(), &preload_targets(show));
        }
    }

    fn audition(&mut self, show: &Show, cue: Option<CueId>) {
        let Some(cue) = cue else {
            if let Some((_, output)) = &mut self.audition {
                output.stop_all();
            }
            return;
        };
        let workspace = show.workspace();
        let Some(CueKind::Audio(audio)) = workspace.find_cue(cue).map(|cue| &cue.kind) else {
            return;
        };
        let device = workspace.settings.audio.audition_device.clone();
        if let Some(output) = self.audition_output(&device) {
            output.audition(cue, audio);
        }
    }

    fn meters(&mut self) -> Option<mazzalab_audio::MeterLevels> {
        self.output.as_ref().map(AudioOutput::take_meter_levels)
    }

    fn audio_clock(&self) -> Option<Duration> {
        self.output.as_ref().and_then(AudioOutput::clock)
    }

    fn audio_load(&mut self) -> Option<mazzalab_audio::AudioLoad> {
        self.output.as_ref().map(AudioOutput::take_load)
    }

    fn audio_status(&self) -> Option<AudioStatus> {
        let audition = self
            .audition
            .as_ref()
            .and_then(|(_, output)| output.playing_cues().into_iter().next());
        Some(match &self.output {
            Some(output) => {
                let info = output.info();
                AudioStatus {
                    running: true,
                    device_id: Some(info.id.clone()),
                    device_name: Some(info.name.clone()),
                    sample_rate: info.sample_rate,
                    channels: info.channels,
                    buffer_size: info.buffer_size,
                    fallback: info.fallback,
                    error: None,
                    audition,
                }
            }
            None => AudioStatus {
                error: self.error.clone(),
                audition,
                ..AudioStatus::default()
            },
        })
    }
}

/// Sends the messages of Network cues to the show's network patches.
#[derive(Debug)]
pub struct NetworkBackend {
    sender: Option<mazzalab_network::Sender>,
    completion: Completion,
}

impl NetworkBackend {
    pub fn new(completion: Completion) -> Self {
        let on_error = completion.clone();
        let sender = mazzalab_network::Sender::new(move |patch, error| {
            // A URL names its own port; the others are host and port.
            let place = if patch.protocol.uses_url() {
                patch.host.clone()
            } else {
                format!("{}:{}", patch.host, patch.port)
            };
            on_error.notify(
                NoticeLevel::Warning,
                format!("Network patch \"{}\" ({place}): {error}", patch.name),
            );
        })
        .map_err(|error| tracing::error!(%error, "network cues are disabled"))
        .ok();
        Self { sender, completion }
    }
}

impl Output for NetworkBackend {
    fn handle(&mut self, show: &Show, events: &[Event]) {
        let workspace = show.workspace();
        for event in events {
            // A cue that is stopped stops its values fading.
            if let EventKind::Stopped(cue) = event.kind {
                if let Some(sender) = &self.sender {
                    sender.stop(cue);
                }
                continue;
            }
            let EventKind::ActionStarted { cue, armed: true } = event.kind else {
                continue;
            };
            let Some(CueKind::Network(network)) = workspace.find_cue(cue).map(|cue| &cue.kind)
            else {
                continue;
            };
            let patches = &workspace.settings.network_patches;
            let patch = match network.patch.as_deref().filter(|name| !name.is_empty()) {
                Some(name) => patches.iter().find(|patch| patch.name == name),
                None => patches.first(),
            };
            let problem = match (patch, &self.sender) {
                (Some(patch), Some(sender)) => sender
                    .send_fade(cue, patch, &network.message, network.duration)
                    .err()
                    .map(|error| error.to_string()),
                (None, _) => Some(match &network.patch {
                    Some(name) if !name.is_empty() => {
                        format!("there is no network patch named \"{name}\"")
                    }
                    _ => "the show has no network patch; add one in the settings".to_owned(),
                }),
                (_, None) => Some("network cues are disabled".to_owned()),
            };
            if let Some(problem) = problem {
                self.completion.notify(
                    NoticeLevel::Warning,
                    format!("Cue {}: {problem}", label(show, cue)),
                );
            }
        }
    }
}

/// Sends the messages of MIDI cues and the MTC of Timecode cues to the
/// show's MIDI patches, and listens on every MIDI input for the messages
/// and the timecode that trigger cues.
#[derive(Debug)]
pub struct MidiBackend {
    sender: Option<mazzalab_midi::Sender>,
    completion: Completion,
    /// MTC being sent, by Timecode cue.
    timecode: HashMap<CueId, mazzalab_midi::MtcGenerator>,
    /// MIDI files being played, by MIDI File cue.
    files: HashMap<CueId, mazzalab_midi::FilePlayer>,
    /// Relative file names start from here.
    base_dir: PathBuf,
    _listener: Option<mazzalab_midi::Listener>,
}

/// The port of the patch a cue names, or of the first patch.
fn midi_port<'a>(
    patches: &'a [mazzalab_core::MidiPatch],
    name: Option<&str>,
) -> Result<&'a str, String> {
    let name = name.filter(|name| !name.is_empty());
    let patch = match name {
        Some(name) => patches.iter().find(|patch| patch.name == name),
        None => patches.first(),
    };
    patch
        .map(|patch| patch.port.as_str())
        .ok_or_else(|| match name {
            Some(name) => format!("there is no MIDI patch named \"{name}\""),
            None => "the show has no MIDI patch; add one in the settings".to_owned(),
        })
}

impl MidiBackend {
    pub fn new(completion: Completion) -> Self {
        let on_error = completion.clone();
        let sender = mazzalab_midi::Sender::new(move |port, error| {
            on_error.notify(
                NoticeLevel::Warning,
                format!("MIDI output \"{port}\": {error}"),
            );
        })
        .map_err(|error| tracing::error!(%error, "MIDI cues are disabled"))
        .ok();
        let incoming = completion.clone();
        let clock = completion.clone();
        let control = completion.clone();
        // One decoder for every input: a show follows one timecode source.
        let decoder = std::sync::Mutex::new(mazzalab_timecode::mtc::Decoder::new());
        let listener = mazzalab_midi::Listener::start_with_sysex(
            move |_, event| incoming.midi_received(event),
            move |_, bytes| {
                let decoded = decoder
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .feed(bytes);
                if let Some((timecode, rate)) = decoded {
                    clock.timecode_received(timecode, rate);
                }
            },
            move |_, bytes| control.sysex_received(bytes),
        )
        .map_err(|error| tracing::error!(%error, "MIDI triggers are disabled"))
        .ok();
        Self {
            sender,
            completion,
            timecode: HashMap::new(),
            files: HashMap::new(),
            base_dir: PathBuf::from("."),
            _listener: listener,
        }
    }

    /// The folder the show's relative file names start from.
    #[must_use]
    pub fn with_base_dir(mut self, base_dir: &Path) -> Self {
        self.base_dir = base_dir.to_path_buf();
        self
    }
}

impl MidiBackend {
    /// Starts playing a MIDI File cue's file; says what is wrong if it cannot.
    fn start_file(
        &mut self,
        show: &Show,
        cue: CueId,
        midi: &mazzalab_core::MidiFileCue,
    ) -> Option<String> {
        let port = match midi_port(
            &show.workspace().settings.midi_patches,
            midi.patch.as_deref(),
        ) {
            Ok(port) => port.to_owned(),
            Err(problem) => return Some(problem),
        };
        let Some(sender) = self.sender.clone() else {
            return Some("MIDI cues are disabled".to_owned());
        };
        let Some(file) = &midi.file else {
            return Some("it has no file".to_owned());
        };
        let path = self.base_dir.join(file);
        let sequence = match std::fs::read(&path)
            .map_err(|error| format!("{}: {error}", path.display()))
            .and_then(|bytes| {
                mazzalab_midi::parse_file(&bytes)
                    .map_err(|error| format!("{}: {error}", path.display()))
            }) {
            Ok(sequence) => sequence,
            Err(problem) => return Some(problem),
        };
        // A cue loaded to a time starts that far into the file.
        let into = show
            .status()
            .running
            .iter()
            .find(|run| run.cue == cue)
            .map_or(0.0, |run| run.elapsed);
        let player = mazzalab_midi::FilePlayer::start_into(
            std::sync::Arc::new(sequence),
            into * midi.rate,
            midi.rate,
            move |bytes| sender.send_bytes(&port, bytes).is_ok(),
        );
        match player {
            Ok(player) => {
                self.files.insert(cue, player);
                None
            }
            Err(error) => Some(error.to_string()),
        }
    }

    /// Starts sending a Timecode cue's MTC; says what is wrong if it cannot.
    fn start_mtc(&mut self, show: &Show, cue: CueId, timecode: &TimecodeCue) -> Option<String> {
        let port = match midi_port(
            &show.workspace().settings.midi_patches,
            timecode.patch.as_deref(),
        ) {
            Ok(port) => port.to_owned(),
            Err(problem) => return Some(problem),
        };
        let Some(sender) = &self.sender else {
            return Some("MIDI cues are disabled".to_owned());
        };
        let rate = mazzalab_timecode::Rate::from(timecode.format);
        let start = match mazzalab_timecode::Timecode::parse(&timecode.start) {
            Ok(start) => start,
            Err(error) => return Some(error.to_string()),
        };
        // A cue loaded to a time is that much further on already.
        let into = show
            .status()
            .running
            .iter()
            .find(|run| run.cue == cue)
            .map_or(0.0, |run| run.elapsed);
        let start = rate.add(start, (into * rate.fps()).floor() as i64);
        match mazzalab_midi::MtcGenerator::start(sender.clone(), port, start, rate) {
            Ok(generator) => {
                self.timecode.insert(cue, generator);
                None
            }
            Err(error) => Some(error.to_string()),
        }
    }
}

impl Output for MidiBackend {
    fn name(&self) -> Option<&'static str> {
        Some("midi")
    }

    fn restart(&mut self, _show: &Show) -> Result<(), String> {
        // Generators of Timecode cues and players of files go with the old ports.
        *self = Self::new(self.completion.clone()).with_base_dir(&self.base_dir);
        if self.sender.is_some() {
            Ok(())
        } else {
            Err("MIDI is disabled: no MIDI system could be opened".to_owned())
        }
    }

    fn rebase(&mut self, base: &Path) {
        self.base_dir = base.to_path_buf();
    }

    fn handle(&mut self, show: &Show, events: &[Event]) {
        let workspace = show.workspace();
        for event in events {
            match event.kind {
                EventKind::Stopped(cue) | EventKind::ActionCompleted(cue) => {
                    self.timecode.remove(&cue);
                    self.files.remove(&cue);
                    continue;
                }
                EventKind::Paused(cue) => {
                    if let Some(generator) = self.timecode.get(&cue) {
                        generator.pause();
                    }
                    if let Some(player) = self.files.get(&cue) {
                        player.pause();
                    }
                    continue;
                }
                EventKind::Resumed(cue) => {
                    if let Some(generator) = self.timecode.get(&cue) {
                        generator.resume();
                    }
                    if let Some(player) = self.files.get(&cue) {
                        player.resume();
                    }
                    continue;
                }
                _ => {}
            }
            let EventKind::ActionStarted { cue, armed: true } = event.kind else {
                continue;
            };
            let patches = &workspace.settings.midi_patches;
            let problem = match workspace.find_cue(cue).map(|cue| &cue.kind) {
                Some(CueKind::Midi(midi)) => {
                    match (midi_port(patches, midi.patch.as_deref()), &self.sender) {
                        (Ok(port), Some(sender)) => sender
                            .send(port, &midi.message)
                            .err()
                            .map(|error| error.to_string()),
                        (Err(problem), _) => Some(problem),
                        (_, None) => Some("MIDI cues are disabled".to_owned()),
                    }
                }
                Some(CueKind::Timecode(timecode)) if timecode.signal == TimecodeSignal::Mtc => {
                    self.start_mtc(show, cue, timecode)
                }
                Some(CueKind::MidiFile(midi)) => self.start_file(show, cue, midi),
                _ => continue,
            };
            if let Some(problem) = problem {
                self.completion.notify(
                    NoticeLevel::Warning,
                    format!("Cue {}: {problem}", label(show, cue)),
                );
            }
        }
    }
}

/// Listens for LTC on the audio input the show names, and hands what it
/// reads to the show like any other incoming timecode.
pub struct LtcBackend {
    completion: Completion,
    /// The settings the input was opened with, and the input.
    input: Option<(mazzalab_core::LtcInput, mazzalab_audio::LtcInput)>,
    /// The settings last tried, so that a failing input is not retried on
    /// every edit.
    tried: Option<mazzalab_core::LtcInput>,
}

impl LtcBackend {
    pub fn new(completion: Completion) -> Self {
        Self {
            completion,
            input: None,
            tried: None,
        }
    }
}

impl std::fmt::Debug for LtcBackend {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LtcBackend")
            .field("input", &self.input.as_ref().map(|(settings, _)| settings))
            .finish_non_exhaustive()
    }
}

impl Output for LtcBackend {
    fn handle(&mut self, _show: &Show, _events: &[Event]) {}

    fn sync(&mut self, show: &Show) {
        let wanted = show.workspace().settings.ltc_input.clone();
        if wanted == self.tried {
            return;
        }
        self.tried = wanted.clone();
        // The old input goes first: the new one may be the same device.
        self.input = None;
        let Some(settings) = wanted else {
            return;
        };
        let completion = self.completion.clone();
        let channel = usize::from(settings.channel.max(1) - 1);
        match mazzalab_audio::LtcInput::start(
            settings.device.as_deref(),
            channel,
            move |timecode, rate| {
                completion.timecode_received(timecode, rate);
            },
        ) {
            Ok(input) => {
                let info = input.info();
                tracing::info!(device = %info.name, channel = info.channel + 1, "listening for LTC");
                if info.fallback {
                    self.completion.notify(
                        NoticeLevel::Warning,
                        format!("LTC input not found; listening on {}", info.name),
                    );
                }
                self.input = Some((settings, input));
            }
            Err(error) => {
                self.completion
                    .notify(NoticeLevel::Warning, format!("LTC input: {error}"));
            }
        }
    }
}

/// Keeps what the stages show, for the browsers that render them.
#[derive(Debug)]
pub struct StageBackend {
    stages: mazzalab_video::Stages,
    epoch: std::time::Instant,
    /// What was last worked out, and whether clients have seen it.
    state: Option<mazzalab_video::StageState>,
    fresh: bool,
}

impl Default for StageBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl StageBackend {
    pub fn new() -> Self {
        Self {
            stages: mazzalab_video::Stages::new(),
            epoch: std::time::Instant::now(),
            state: None,
            fresh: false,
        }
    }

    fn now(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }

    fn refresh(&mut self, show: &Show) {
        let state = self.stages.state(show.workspace(), self.now());
        let same = self
            .state
            .as_ref()
            .is_some_and(|last| last.items == state.items && last.stages == state.stages);
        if !same {
            self.state = Some(state);
            self.fresh = true;
        }
    }
}

impl Output for StageBackend {
    fn handle(&mut self, show: &Show, events: &[Event]) {
        let now = self.now();
        if self.stages.handle(show.workspace(), events, now) {
            self.refresh(show);
        }
    }

    fn sync(&mut self, show: &Show) {
        self.stages.sync(show.workspace());
        // The stage names may have changed too.
        self.refresh(show);
    }

    fn stage(&mut self, force: bool) -> Option<mazzalab_video::StageState> {
        if !(force || self.fresh) {
            return None;
        }
        self.fresh = false;
        let now = self.now();
        self.state.clone().map(|mut state| {
            // Stages line their clock up with this.
            state.now = now;
            state
        })
    }
}

/// Drives the lights: runs Light cues on a DMX rig and sends its universes
/// to the show's DMX outputs.
#[derive(Debug)]
pub struct LightingBackend {
    sender: Option<mazzalab_lighting::Sender>,
    completion: Completion,
    /// The outputs last handed to the sender.
    outputs: Option<Vec<DmxOutput>>,
    /// The sender's version when levels were last reported.
    reported: Option<u64>,
}

impl LightingBackend {
    pub fn new(completion: Completion) -> Self {
        let on_error = completion.clone();
        let sender = mazzalab_lighting::Sender::new(move |output, error| {
            on_error.notify(
                NoticeLevel::Warning,
                format!("DMX output for universe {}: {error}", output.universe),
            );
        })
        .map_err(|error| tracing::error!(%error, "light cues are disabled"))
        .ok();
        Self {
            sender,
            completion,
            outputs: None,
            reported: None,
        }
    }
}

impl Output for LightingBackend {
    fn name(&self) -> Option<&'static str> {
        Some("lights")
    }

    fn restart(&mut self, show: &Show) -> Result<(), String> {
        *self = Self::new(self.completion.clone());
        self.sync(show);
        if self.sender.is_some() {
            Ok(())
        } else {
            Err("light cues are disabled: the DMX sender could not start".to_owned())
        }
    }

    fn handle(&mut self, show: &Show, events: &[Event]) {
        let Some(sender) = &self.sender else {
            return;
        };
        let workspace = show.workspace();
        for event in events {
            // A held look goes when its cue is stopped.
            if let EventKind::Stopped(cue) = event.kind
                && let Some(CueKind::Light(light)) = workspace.find_cue(cue).map(|cue| &cue.kind)
                && light.hold
            {
                sender.release(cue, light.duration);
                continue;
            }
            let EventKind::ActionStarted { cue, armed: true } = event.kind else {
                continue;
            };
            let Some(CueKind::Light(light)) = workspace.find_cue(cue).map(|cue| &cue.kind) else {
                continue;
            };
            // Lines that can be read are run; the others are pointed out.
            let patch = mazzalab_lighting::Patch::of(&workspace.settings);
            let mut assignments = Vec::new();
            let mut effects = Vec::new();
            for line in light.commands.iter().filter(|line| !line.trim().is_empty()) {
                match patch.parse_line(line) {
                    Ok(mazzalab_lighting::Line::Look(more)) => assignments.extend(more),
                    // An effect needs a layer to live in, which a look that
                    // is not held does not have.
                    Ok(mazzalab_lighting::Line::Effect(_)) if !light.hold => {
                        self.completion.notify(
                            NoticeLevel::Warning,
                            format!(
                                "Cue {}: \"{line}\": effects run in a Light cue that holds its look",
                                label(show, cue)
                            ),
                        );
                    }
                    Ok(mazzalab_lighting::Line::Effect(effect)) => effects.push(effect),
                    Err(error) => self.completion.notify(
                        NoticeLevel::Warning,
                        format!("Cue {}: \"{line}\": {error}", label(show, cue)),
                    ),
                }
            }
            if light.hold {
                if !assignments.is_empty() || !effects.is_empty() {
                    sender.hold(cue, assignments, effects, light.duration);
                }
            } else if !assignments.is_empty() {
                sender.apply(assignments, light.duration);
            }
        }
    }

    fn programmer(&mut self, show: &Show, lines: &[String], fade: Duration) -> Option<Vec<String>> {
        let sender = self.sender.as_ref()?;
        let patch = mazzalab_lighting::Patch::of(&show.workspace().settings);
        let mut assignments = Vec::new();
        let mut problems = Vec::new();
        for line in lines.iter().filter(|line| !line.trim().is_empty()) {
            match patch.parse_line(line) {
                Ok(mazzalab_lighting::Line::Look(more)) => assignments.extend(more),
                Ok(mazzalab_lighting::Line::Effect(_)) => problems.push(format!(
                    "\"{line}\": effects run in a Light cue that holds its look, not in the programmer"
                )),
                Err(error) => problems.push(format!("\"{line}\": {error}")),
            }
        }
        if !assignments.is_empty() {
            sender.apply(assignments, fade);
        }
        Some(problems)
    }

    fn sync(&mut self, show: &Show) {
        let outputs = &show.workspace().settings.dmx_outputs;
        if self.outputs.as_ref() != Some(outputs) {
            if let Some(sender) = &self.sender {
                sender.set_outputs(outputs.clone());
            }
            self.outputs = Some(outputs.clone());
        }
    }

    fn dmx_levels(&mut self, force: bool) -> Option<Vec<DmxLevel>> {
        let sender = self.sender.as_ref()?;
        let version = sender.version();
        if !force && self.reported == Some(version) {
            return None;
        }
        self.reported = Some(version);
        Some(
            sender
                .levels()
                .into_iter()
                .map(|(slot, value)| (slot.universe, slot.address, value))
                .collect(),
        )
    }
}
