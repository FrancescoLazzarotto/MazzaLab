//! JSON messages exchanged with web clients over the WebSocket.

use mazzalab_core::CueId;
use mazzalab_engine::{Event, EventKind};
use mazzalab_midi::MidiEvent;
use mazzalab_show::{Command, Snapshot, Status};
use serde::{Deserialize, Serialize};

use crate::actor::{AudioStatus, DmxLevel, Notice, TimecodeIn};
use mazzalab_video::StageState;

/// Server to client.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage<'a> {
    /// Full show structure: sent on connect and whenever the revision changes.
    Snapshot { snapshot: &'a Snapshot },
    /// Live playback state, sent continuously while cues run.
    Status { status: &'a Status },
    /// Engine events, in order.
    Events { events: &'a [EventDto] },
    /// Levels of the audio output, sent while there is signal: the peak in
    /// dBFS of every channel since the previous message, their RMS over the
    /// last 300 ms, and the loudness of the mix in LUFS over the last 400 ms
    /// (absent for silence).
    Meters {
        peaks: &'a [f32],
        rms: &'a [f32],
        #[serde(skip_serializing_if = "Option::is_none")]
        lufs: Option<f32>,
        /// The peak in dBFS each playing sound gave the mix since the
        /// previous message, as `[cue, level]`.
        #[serde(skip_serializing_if = "<[_]>::is_empty")]
        cues: &'a [(CueId, f32)],
    },
    /// The audio output: sent on connect and whenever it changes.
    Audio { audio: &'a AudioStatus },
    /// A message for the operator.
    Notice { notice: &'a Notice },
    /// The DMX slots that are lit, as `[universe, address, value]`: sent on
    /// connect and whenever they change.
    Dmx { levels: &'a [DmxLevel] },
    /// A MIDI message arrived on an input: `kind`, `channel`, `number` and
    /// `value`. Lets a client learn a trigger from the controller itself.
    MidiIn { event: MidiEvent },
    /// What the stages show: `now` on the server's clock, the `stages`
    /// the show names, and the `items` that are up.
    Stage {
        #[serde(flatten)]
        stage: &'a StageState,
    },
    /// Timecode came in: `timecode` as `HH:MM:SS:FF` and its `format`.
    Timecode {
        #[serde(flatten)]
        timecode: &'a TimecodeIn,
    },
    /// Who is connected, and the cue each has open for editing; `you` is the
    /// id of the client it is sent to. Sent on connect and when it changes.
    Presence {
        you: u64,
        peers: &'a [crate::presence::Peer],
        /// The name of whoever locked the show against changes.
        locked: Option<&'a str>,
    },
    /// Answer to a client request carrying the same `id`.
    Result {
        id: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
}

/// Client to server.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Command {
        id: u64,
        command: Box<Command>,
    },
    Save {
        id: u64,
    },
    /// Plays a cue by itself on the audition output; without a cue, stops
    /// what is being auditioned.
    Audition {
        id: u64,
        #[serde(default)]
        cue: Option<CueId>,
    },
    /// Runs light commands now, outside any cue and without touching the
    /// show: the programmer. `fade` is in seconds.
    Programmer {
        id: u64,
        lines: Vec<String>,
        #[serde(default)]
        fade: f64,
    },
    /// From a stage: it played the file of `cue` to its end.
    StageEnded {
        id: u64,
        cue: CueId,
    },
    /// What this client tells the others about itself: its `name` (kept
    /// when absent or empty) and the `cue` it has open for editing, if any.
    Presence {
        id: u64,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        editing: Option<CueId>,
    },
    /// Locks the show against changes by everyone (`on`), or unlocks it. A
    /// client may do it if it could edit when the show is not locked.
    Lock {
        id: u64,
        on: bool,
    },
}

impl ClientMessage {
    /// The id the answer carries.
    pub fn id(&self) -> u64 {
        match self {
            Self::Command { id, .. }
            | Self::Save { id }
            | Self::Audition { id, .. }
            | Self::Programmer { id, .. }
            | Self::StageEnded { id, .. }
            | Self::Presence { id, .. }
            | Self::Lock { id, .. } => *id,
        }
    }
}

/// An engine event in client form, times in seconds.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EventDto {
    pub at: f64,
    #[serde(flatten)]
    pub kind: EventKindDto,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventKindDto {
    Triggered { cue: CueId },
    Skipped { cue: CueId },
    ActionStarted { cue: CueId, armed: bool },
    ActionCompleted { cue: CueId },
    Stopped { cue: CueId },
    Paused { cue: CueId },
    Resumed { cue: CueId },
    Panicking { cue: CueId, fade: f64 },
    PlayheadMoved { list: CueId, cue: Option<CueId> },
    Loaded { cue: CueId, time: f64 },
    Unloaded { cue: CueId },
    Devamped { cue: CueId },
    FadingOut { cue: CueId, fade: f64 },
    Ducked { cue: CueId, by_db: f64, fade: f64 },
    Unducked { cue: CueId, fade: f64 },
}

impl From<&Event> for EventDto {
    fn from(event: &Event) -> Self {
        let kind = match event.kind {
            EventKind::Triggered(cue) => EventKindDto::Triggered { cue },
            EventKind::Skipped(cue) => EventKindDto::Skipped { cue },
            EventKind::ActionStarted { cue, armed } => EventKindDto::ActionStarted { cue, armed },
            EventKind::ActionCompleted(cue) => EventKindDto::ActionCompleted { cue },
            EventKind::Stopped(cue) => EventKindDto::Stopped { cue },
            EventKind::Paused(cue) => EventKindDto::Paused { cue },
            EventKind::Resumed(cue) => EventKindDto::Resumed { cue },
            EventKind::Panicking { cue, fade } => EventKindDto::Panicking {
                cue,
                fade: fade.as_secs_f64(),
            },
            EventKind::PlayheadMoved { list, cue } => EventKindDto::PlayheadMoved { list, cue },
            EventKind::Loaded { cue, time } => EventKindDto::Loaded {
                cue,
                time: time.as_secs_f64(),
            },
            EventKind::Unloaded(cue) => EventKindDto::Unloaded { cue },
            EventKind::FadingOut { cue, fade } => EventKindDto::FadingOut {
                cue,
                fade: fade.as_secs_f64(),
            },
            EventKind::Ducked { cue, by_db, fade } => EventKindDto::Ducked {
                cue,
                by_db,
                fade: fade.as_secs_f64(),
            },
            EventKind::Unducked { cue, fade } => EventKindDto::Unducked {
                cue,
                fade: fade.as_secs_f64(),
            },
            EventKind::Devamped(cue) => EventKindDto::Devamped { cue },
        };
        Self {
            at: event.at.as_secs_f64(),
            kind,
        }
    }
}
