use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::geometry::{Geometry, TextStyle};
use crate::id::CueId;
use crate::slice::SliceMarker;
use crate::time::{option_seconds, seconds};

/// What happens after a cue has been started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContinueMode {
    /// The sequence stops here; the operator has to GO again.
    #[default]
    DoNotContinue,
    /// The next cue starts once the post-wait has elapsed. The post-wait is
    /// counted from the moment this cue's action starts.
    AutoContinue,
    /// The next cue starts as soon as this cue's action completes.
    AutoFollow,
}

/// Colour label shown in cue lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CueColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Grey,
}

/// How long a cue's action runs once started, as far as the model can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionLength {
    /// The action happens instantly (send a message, move the playhead...).
    Instant,
    /// The action runs for a known amount of time.
    Fixed(Duration),
    /// The action runs until something stops it (live input, held frame...).
    UntilStopped,
    /// The length is only known to the media backend (e.g. an audio file that
    /// has not been probed yet), which reports completion to the engine.
    UntilReported,
    /// A group: the action lasts until every child it started has finished.
    UntilChildrenComplete,
}

fn default_true() -> bool {
    true
}

fn default_play_count() -> u32 {
    1
}

fn default_rate() -> f64 {
    1.0
}

fn default_opacity() -> f64 {
    1.0
}

fn is_one(value: &u32) -> bool {
    *value == 1
}

fn is_unit(value: &f64) -> bool {
    *value == 1.0
}

/// The kinds of incoming MIDI message that can trigger something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MidiTriggerKind {
    NoteOn,
    NoteOff,
    ControlChange,
    ProgramChange,
}

/// An incoming MIDI message to react to: a pedal, a pad, a fader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiTrigger {
    pub kind: MidiTriggerKind,
    /// Channel 1–16; `None` listens on all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
    /// The note, controller or program number.
    pub number: u8,
    /// The velocity or controller value that has to match; `None` accepts
    /// any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<u8>,
}

/// Ways of starting a cue other than GO and other cues.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Triggers {
    /// A key or key combination that starts the cue from any operator
    /// screen, written as `F5`, `Q` or `Ctrl+Shift+1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotkey: Option<String>,
    /// A MIDI message that starts the cue when it arrives on any input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi: Option<MidiTrigger>,
    /// A timecode, `HH:MM:SS:FF`, that starts the cue when incoming
    /// timecode running forward reaches it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timecode: Option<String>,
    /// An OSC address that starts the cue when a message to it arrives,
    /// with `*` and `?` matching any characters, e.g. `/scene/*/go`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub osc: Option<String>,
    /// A time of day that starts the cue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall_clock: Option<WallClockTrigger>,
    /// Starts the cue when the show is opened (by the server at start-up,
    /// or by opening the file), for what a show needs from the first moment:
    /// a light state, a message to a device.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_open: bool,
    /// Starts the cue when the server is asked to close in good order (Ctrl+C
    /// at the server, `close` from the API), which then waits for it to end:
    /// a light state to leave behind, a message to a device.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_close: bool,
}

impl Triggers {
    pub fn is_empty(&self) -> bool {
        self.hotkey.is_none()
            && self.midi.is_none()
            && self.timecode.is_none()
            && self.osc.is_none()
            && self.wall_clock.is_none()
            && !self.on_open
            && !self.on_close
    }
}

/// A day of the week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    /// Monday first, as ISO 8601 counts them.
    pub const ALL: [Self; 7] = [
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
        Self::Sunday,
    ];

    /// The day `days` after a Monday (0 is Monday, 6 Sunday).
    pub fn from_monday(days: u32) -> Self {
        Self::ALL[(days % 7) as usize]
    }
}

/// A time of day, on the show machine's clock, that starts a cue: an
/// installation that opens at ten, a preshow loop at half past seven.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WallClockTrigger {
    /// `HH:MM` or `HH:MM:SS`, 24-hour.
    pub time: String,
    /// The days it starts the cue on; none means every day.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub days: Vec<Weekday>,
    /// First date it starts the cue on, `YYYY-MM-DD`; none means no start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Last date it starts the cue on (included), `YYYY-MM-DD`; none means
    /// it never ends: a run of performances, a season.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
}

/// Reads `YYYY-MM-DD` as year, month and day, if it is a date that exists.
pub fn parse_date(text: &str) -> Option<(i32, u32, u32)> {
    let mut parts = text.trim().split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some()
        || year.len() != 4
        || month.len() != 2
        || day.len() != 2
        || !(year.bytes().chain(month.bytes()).chain(day.bytes())).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let (year, month, day): (i32, u32, u32) =
        (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let length = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (1..=length).contains(&day).then_some((year, month, day))
}

impl WallClockTrigger {
    /// Its time as seconds after midnight, if it reads as a time.
    pub fn seconds(&self) -> Option<u32> {
        let mut parts = self.time.trim().split(':');
        let mut next = |limit: u32| -> Option<u32> {
            let part = parts.next()?;
            if part.is_empty() || part.len() > 2 || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse().ok().filter(|value| *value < limit)
        };
        let hours = next(24)?;
        let minutes = next(60)?;
        let seconds = match parts.next() {
            None => 0,
            Some(part) => {
                if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                part.parse::<u32>().ok().filter(|value| *value < 60)?
            }
        };
        if parts.next().is_some() {
            return None;
        }
        Some(hours * 3600 + minutes * 60 + seconds)
    }

    /// Whether it starts the cue on `day`.
    pub fn on(&self, day: Weekday) -> bool {
        self.days.is_empty() || self.days.contains(&day)
    }

    /// Whether the date is within `from` and `until`, both included. A
    /// date that does not read as one makes the trigger fire never, rather
    /// than always.
    pub fn within(&self, date: (i32, u32, u32)) -> bool {
        let bound = |text: &Option<String>| match text {
            None => Some(None),
            Some(text) => parse_date(text).map(Some),
        };
        let (Some(from), Some(until)) = (bound(&self.from), bound(&self.until)) else {
            return false;
        };
        from.is_none_or(|from| from <= date) && until.is_none_or(|until| date <= until)
    }
}

/// A single cue. Timing fields are shared by every cue type; the
/// type-specific part lives in [`Cue::kind`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    pub id: CueId,
    /// Optional, user-facing cue number ("1", "12.5", "A"). Unique when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<CueColor>,
    #[serde(default, with = "seconds", skip_serializing_if = "Duration::is_zero")]
    pub pre_wait: Duration,
    #[serde(default, with = "seconds", skip_serializing_if = "Duration::is_zero")]
    pub post_wait: Duration,
    #[serde(default)]
    pub continue_mode: ContinueMode,
    /// A disarmed cue keeps its timing but performs no action.
    #[serde(default = "default_true")]
    pub armed: bool,
    /// When disarmed, skip the cue entirely (including its waits).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skip_if_disarmed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flagged: bool,
    /// Nobody can change, move or delete the cue (nor, for a group, put
    /// cues into it) until it is unlocked. It still runs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// The cue acted upon by fade and control cues.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<CueId>,
    #[serde(default, skip_serializing_if = "Triggers::is_empty")]
    pub triggers: Triggers,
    /// What the cue does to the other sounds and pictures playing when its
    /// action starts: fade them out and stop them, or duck them while it
    /// plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub others: Option<Others>,
    #[serde(flatten)]
    pub kind: CueKind,
}

/// "Fade and stop others" or "duck others", set on a cue.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Others {
    pub action: OthersAction,
    #[serde(default)]
    pub scope: OthersScope,
    /// How long the others take to fade out, or to go down and come back.
    #[serde(default, with = "seconds")]
    pub fade: Duration,
    /// How far ducked cues go down, in dB (a positive number).
    #[serde(default = "default_duck_db")]
    pub duck_db: f64,
}

fn default_duck_db() -> f64 {
    10.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OthersAction {
    /// The others fade to silence and stop.
    FadeAndStop,
    /// The others go down while this cue plays and come back after.
    Duck,
}

/// Which other cues are affected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OthersScope {
    /// Those in the cue's own list.
    #[default]
    List,
    /// Those in every list.
    All,
}

impl Cue {
    /// Creates a cue of the given kind with default timing and a fresh id.
    pub fn new(kind: CueKind) -> Self {
        Self {
            id: CueId::new(),
            number: None,
            name: String::new(),
            notes: String::new(),
            color: None,
            pre_wait: Duration::ZERO,
            post_wait: Duration::ZERO,
            continue_mode: ContinueMode::DoNotContinue,
            armed: true,
            skip_if_disarmed: false,
            flagged: false,
            locked: false,
            target: None,
            triggers: Triggers::default(),
            others: None,
            kind,
        }
    }

    pub fn with_id(mut self, id: CueId) -> Self {
        self.id = id;
        self
    }

    pub fn with_number(mut self, number: impl Into<String>) -> Self {
        self.number = Some(number.into());
        self
    }

    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    pub fn with_pre_wait(mut self, pre_wait: Duration) -> Self {
        self.pre_wait = pre_wait;
        self
    }

    pub fn with_post_wait(mut self, post_wait: Duration) -> Self {
        self.post_wait = post_wait;
        self
    }

    pub fn with_continue(mut self, mode: ContinueMode) -> Self {
        self.continue_mode = mode;
        self
    }

    pub fn with_target(mut self, target: CueId) -> Self {
        self.target = Some(target);
        self
    }

    pub fn with_armed(mut self, armed: bool) -> Self {
        self.armed = armed;
        self
    }

    pub fn type_name(&self) -> &'static str {
        self.kind.type_name()
    }

    /// The name shown to operators: the explicit name, else a default
    /// derived from the cue type.
    pub fn display_name(&self) -> String {
        if self.name.is_empty() {
            self.type_name().to_owned()
        } else {
            self.name.clone()
        }
    }

    /// Child cues, empty for anything that is not a group.
    pub fn children(&self) -> &[Cue] {
        match &self.kind {
            CueKind::Group(group) => &group.children,
            _ => &[],
        }
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<Cue>> {
        match &mut self.kind {
            CueKind::Group(group) => Some(&mut group.children),
            _ => None,
        }
    }
}

/// The type-specific part of a cue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CueKind {
    // Media
    Audio(AudioCue),
    Video(VideoCue),
    Text(TextCue),
    Mic(MicCue),
    Camera(CameraCue),
    // Control of external systems
    Light(LightCue),
    Fade(FadeCue),
    Network(NetworkCue),
    Midi(MidiCue),
    MidiFile(MidiFileCue),
    Timecode(TimecodeCue),
    // Structure
    Group(GroupCue),
    // Control of other cues (all act on `Cue::target`)
    Start,
    Stop,
    Pause,
    Load(LoadCue),
    Reset,
    Devamp,
    Goto,
    Arm,
    Disarm,
    Target(TargetCue),
    // Utility
    Wait(WaitCue),
    Memo,
    Script(ScriptCue),
}

impl CueKind {
    /// A new cue of the kind a name gives, as a script or a remote control
    /// asks for one: the type's name in any case, with or without spaces
    /// (`"audio"`, `"MIDI File"`, `"midifile"`, `"go to"`).
    pub fn from_type_name(name: &str) -> Option<Self> {
        let key: String = name
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        Some(match key.as_str() {
            "audio" => Self::Audio(AudioCue::default()),
            "video" => Self::Video(VideoCue::default()),
            "text" => Self::Text(TextCue::default()),
            "mic" => Self::Mic(MicCue::default()),
            "camera" => Self::Camera(CameraCue::default()),
            "light" => Self::Light(LightCue::default()),
            "fade" => Self::Fade(FadeCue::default()),
            "network" => Self::Network(NetworkCue::default()),
            "midi" => Self::Midi(MidiCue {
                patch: None,
                message: MidiMessage::ProgramChange {
                    channel: 1,
                    program: 0,
                },
            }),
            "midifile" => Self::MidiFile(MidiFileCue {
                file: None,
                patch: None,
                rate: default_rate(),
                media_duration: None,
            }),
            "timecode" => Self::Timecode(TimecodeCue::default()),
            "group" => Self::Group(GroupCue::default()),
            "start" => Self::Start,
            "stop" => Self::Stop,
            "pause" => Self::Pause,
            "load" => Self::Load(LoadCue::default()),
            "reset" => Self::Reset,
            "devamp" => Self::Devamp,
            "goto" => Self::Goto,
            "arm" => Self::Arm,
            "disarm" => Self::Disarm,
            "target" => Self::Target(TargetCue::default()),
            "wait" => Self::Wait(WaitCue::default()),
            "memo" => Self::Memo,
            "script" => Self::Script(ScriptCue {
                language: "lua".to_owned(),
                source: String::new(),
            }),
            _ => return None,
        })
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Audio(_) => "Audio",
            Self::Video(_) => "Video",
            Self::Text(_) => "Text",
            Self::Mic(_) => "Mic",
            Self::Camera(_) => "Camera",
            Self::Light(_) => "Light",
            Self::Fade(_) => "Fade",
            Self::Network(_) => "Network",
            Self::Midi(_) => "MIDI",
            Self::MidiFile(_) => "MIDI File",
            Self::Timecode(_) => "Timecode",
            Self::Group(_) => "Group",
            Self::Start => "Start",
            Self::Stop => "Stop",
            Self::Pause => "Pause",
            Self::Load(_) => "Load",
            Self::Reset => "Reset",
            Self::Devamp => "Devamp",
            Self::Goto => "Go To",
            Self::Arm => "Arm",
            Self::Disarm => "Disarm",
            Self::Target(_) => "Target",
            Self::Wait(_) => "Wait",
            Self::Memo => "Memo",
            Self::Script(_) => "Script",
        }
    }

    /// Whether this kind of cue is meaningless without a `target`.
    pub fn requires_target(&self) -> bool {
        matches!(
            self,
            Self::Fade(_)
                | Self::Start
                | Self::Stop
                | Self::Pause
                | Self::Load(_)
                | Self::Reset
                | Self::Devamp
                | Self::Goto
                | Self::Arm
                | Self::Disarm
                | Self::Target(_)
        )
    }

    pub fn action_length(&self) -> ActionLength {
        match self {
            Self::Audio(cue) => audio_length(cue),
            Self::Video(cue) if cue.hold_at_end => ActionLength::UntilStopped,
            Self::Video(cue) => media_length(
                cue.media_duration,
                cue.start_time,
                cue.end_time,
                cue.play_count,
                cue.rate,
                cue.infinite_loop,
            ),
            Self::MidiFile(cue) => {
                media_length(cue.media_duration, Duration::ZERO, None, 1, cue.rate, false)
            }
            Self::Text(_) | Self::Mic(_) | Self::Camera(_) => ActionLength::UntilStopped,
            Self::Timecode(cue) => cue
                .duration
                .map_or(ActionLength::UntilStopped, fixed_or_instant),
            Self::Light(LightCue { hold: true, .. }) => ActionLength::UntilStopped,
            Self::Light(LightCue { duration, .. })
            | Self::Fade(FadeCue { duration, .. })
            | Self::Network(NetworkCue { duration, .. })
            | Self::Wait(WaitCue { duration }) => fixed_or_instant(*duration),
            Self::Group(_) => ActionLength::UntilChildrenComplete,
            Self::Midi(_)
            | Self::Start
            | Self::Stop
            | Self::Pause
            | Self::Load(_)
            | Self::Reset
            | Self::Devamp
            | Self::Goto
            | Self::Arm
            | Self::Disarm
            | Self::Target(_)
            | Self::Memo
            | Self::Script(_) => ActionLength::Instant,
        }
    }
}

fn fixed_or_instant(duration: Duration) -> ActionLength {
    if duration.is_zero() {
        ActionLength::Instant
    } else {
        ActionLength::Fixed(duration)
    }
}

/// Slices included: a slice that loops until devamped runs until stopped.
fn audio_length(cue: &AudioCue) -> ActionLength {
    if cue
        .segments()
        .iter()
        .any(|segment| segment.passes.is_none())
    {
        return ActionLength::UntilStopped;
    }
    match cue.file_length() {
        Some(length) if cue.rate.is_finite() && cue.rate > 0.0 => {
            fixed_or_instant(length.div_f64(cue.rate))
        }
        _ => ActionLength::UntilReported,
    }
}

fn media_length(
    media_duration: Option<Duration>,
    start: Duration,
    end: Option<Duration>,
    play_count: u32,
    rate: f64,
    infinite_loop: bool,
) -> ActionLength {
    if infinite_loop {
        return ActionLength::UntilStopped;
    }
    let Some(end) = end.or(media_duration) else {
        return ActionLength::UntilReported;
    };
    if !(rate.is_finite() && rate > 0.0) {
        return ActionLength::UntilReported;
    }
    let one_pass = end.saturating_sub(start);
    fixed_or_instant(one_pass.saturating_mul(play_count.max(1)).div_f64(rate))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioCue {
    /// Media file, relative to the project folder when possible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    #[serde(default, with = "seconds", skip_serializing_if = "Duration::is_zero")]
    pub start_time: Duration,
    #[serde(
        default,
        with = "option_seconds",
        skip_serializing_if = "Option::is_none"
    )]
    pub end_time: Option<Duration>,
    #[serde(default = "default_play_count", skip_serializing_if = "is_one")]
    pub play_count: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub infinite_loop: bool,
    /// Markers that cut the file into slices, each played its own number
    /// of times; with slices, `play_count` and `infinite_loop` do not apply.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slices: Vec<SliceMarker>,
    /// How often the slice after the last marker plays; 0 loops it until
    /// devamped.
    #[serde(default = "default_play_count", skip_serializing_if = "is_one")]
    pub last_slice_play_count: u32,
    #[serde(default = "default_rate", skip_serializing_if = "is_unit")]
    pub rate: f64,
    /// `rate` changes the speed and not the pitch (time-stretching, between a
    /// quarter and four times the speed; outside it the pitch follows).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_pitch: bool,
    /// Processors on this cue's sound, in order, before its level and routing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sound_effects: Vec<crate::OutputEffect>,
    /// Main output level in dB.
    #[serde(default)]
    pub level_db: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_patch: Option<String>,
    /// Fade from silence applied when the cue starts.
    #[serde(default, with = "seconds", skip_serializing_if = "Duration::is_zero")]
    pub fade_in: Duration,
    /// Fade to silence applied before the cue's natural end (only when the
    /// length of the action is known).
    #[serde(default, with = "seconds", skip_serializing_if = "Duration::is_zero")]
    pub fade_out: Duration,
    /// Crosspoint levels in dB, `matrix[file channel][output channel]`;
    /// `None` entries are silent. Without a matrix the default routing is
    /// used: mono to outputs 1 and 2, otherwise channel N to output N.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matrix: Option<Vec<Vec<Option<f64>>>>,
    /// Where the sound is put in the room of the show's audio settings. With
    /// a room that has speakers it replaces `matrix`: the room works out the
    /// crosspoints.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<crate::Placement>,
    /// Length of the media file, filled in once the media layer has probed it.
    #[serde(
        default,
        with = "option_seconds",
        skip_serializing_if = "Option::is_none"
    )]
    pub media_duration: Option<Duration>,
    /// Channel count of the media file, filled in with `media_duration`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_channels: Option<u8>,
    /// Integrated loudness of the media file in LUFS, once measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_lufs: Option<f64>,
}

impl Default for AudioCue {
    fn default() -> Self {
        Self {
            file: None,
            start_time: Duration::ZERO,
            end_time: None,
            play_count: 1,
            infinite_loop: false,
            slices: Vec::new(),
            last_slice_play_count: 1,
            rate: 1.0,
            keep_pitch: false,
            sound_effects: Vec::new(),
            level_db: 0.0,
            output_patch: None,
            fade_in: Duration::ZERO,
            fade_out: Duration::ZERO,
            matrix: None,
            placement: None,
            media_duration: None,
            media_channels: None,
            media_lufs: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoCue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(default)]
    pub layer: i32,
    #[serde(default = "default_opacity")]
    pub opacity: f64,
    #[serde(default, with = "seconds", skip_serializing_if = "Duration::is_zero")]
    pub start_time: Duration,
    #[serde(
        default,
        with = "option_seconds",
        skip_serializing_if = "Option::is_none"
    )]
    pub end_time: Option<Duration>,
    #[serde(default = "default_play_count", skip_serializing_if = "is_one")]
    pub play_count: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub infinite_loop: bool,
    #[serde(default = "default_rate", skip_serializing_if = "is_unit")]
    pub rate: f64,
    /// Keep the last frame on screen until the cue is stopped.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hold_at_end: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_output_patch: Option<String>,
    #[serde(
        default,
        with = "option_seconds",
        skip_serializing_if = "Option::is_none"
    )]
    pub media_duration: Option<Duration>,
    #[serde(default, skip_serializing_if = "Geometry::is_default")]
    pub geometry: Geometry,
    /// Colour adjustments and a blur on the picture, applied in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<crate::PictureEffect>,
}

impl Default for VideoCue {
    fn default() -> Self {
        Self {
            file: None,
            stage: None,
            layer: 0,
            opacity: 1.0,
            start_time: Duration::ZERO,
            end_time: None,
            play_count: 1,
            infinite_loop: false,
            rate: 1.0,
            hold_at_end: false,
            audio_output_patch: None,
            media_duration: None,
            geometry: Geometry::default(),
            effects: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextCue {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(default)]
    pub layer: i32,
    #[serde(default = "default_opacity", skip_serializing_if = "is_unit")]
    pub opacity: f64,
    #[serde(default, skip_serializing_if = "TextStyle::is_default")]
    pub style: TextStyle,
    #[serde(default, skip_serializing_if = "Geometry::is_default")]
    pub geometry: Geometry,
}

impl Default for TextCue {
    fn default() -> Self {
        Self {
            text: String::new(),
            stage: None,
            layer: 0,
            opacity: 1.0,
            style: TextStyle::default(),
            geometry: Geometry::default(),
        }
    }
}

/// A live input (a microphone, a line from the band) through the show's
/// outputs while the cue runs.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MicCue {
    /// Input device identifier as the audio backend lists it; `None` is
    /// the system default input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// The input channels taken, from 1; empty takes the first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<u16>,
    #[serde(default)]
    pub level_db: f64,
    /// Crosspoint levels in dB, `matrix[taken channel][output channel]`;
    /// without one, as an audio cue with that many channels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matrix: Option<Vec<Vec<Option<f64>>>>,
    /// Fade from silence when the cue starts.
    #[serde(default, with = "seconds", skip_serializing_if = "Duration::is_zero")]
    pub fade_in: Duration,
    /// Processors on the input's sound, in order, before its level and routing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sound_effects: Vec<crate::OutputEffect>,
}

impl MicCue {
    /// The input channels taken, counted from 0.
    pub fn taken(&self) -> Vec<usize> {
        if self.channels.is_empty() {
            vec![0]
        } else {
            self.channels
                .iter()
                .map(|channel| usize::from(channel.saturating_sub(1)))
                .collect()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CameraCue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_patch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LightCue {
    /// Light commands such as `"front wash = 75"`.
    #[serde(default)]
    pub commands: Vec<String>,
    /// Fade time of the look.
    #[serde(default, with = "seconds")]
    pub duration: Duration,
    /// Holds the look as a layer of its own until the cue is stopped, merged
    /// with the other held looks (highest intensity wins, latest colour or
    /// position wins) and with the tracking looks, instead of setting the
    /// slots for good.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hold: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeCurve {
    Linear,
    #[default]
    SCurve,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FadeCue {
    #[serde(default, with = "seconds")]
    pub duration: Duration,
    #[serde(default)]
    pub curve: FadeCurve,
    /// Target main level in dB, when the fade affects audio; in relative
    /// mode, how many dB it moves the level by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_db: Option<f64>,
    /// `level_db` moves the level from where it is, instead of setting it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub relative: bool,
    /// Crosspoint levels the target's routing matrix fades to, in dB,
    /// `matrix[file channel][output channel]`; `None` entries fade out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matrix: Option<Vec<Vec<Option<f64>>>>,
    /// Where in the room the target's sound moves to; used instead of
    /// `matrix` when the show has a room with speakers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<crate::Placement>,
    /// A route through the room: the sound moves along these points, in
    /// order, taking the whole duration to reach the last, instead of going
    /// straight to `placement`. It starts at the first, so that a path says
    /// where it begins. Needs a room with speakers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<crate::Placement>,
    /// Target opacity, when the fade affects video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    /// Target geometry, when the fade moves a picture or a text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<Geometry>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stop_target_when_done: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NetworkCue {
    /// Network patch (destination device) to send to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    /// Message text, e.g. an OSC address followed by its arguments.
    pub message: String,
    /// Fade time for faded parameters; zero sends once.
    #[serde(default, with = "seconds", skip_serializing_if = "Duration::is_zero")]
    pub duration: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MidiMessage {
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    NoteOff {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    ControlChange {
        channel: u8,
        controller: u8,
        value: u8,
    },
    ProgramChange {
        channel: u8,
        program: u8,
    },
    /// MIDI Show Control.
    Msc {
        device_id: u8,
        command_format: u8,
        command: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        q_number: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        q_list: Option<String>,
    },
    /// Raw System Exclusive payload, without the leading F0 and trailing F7.
    SysEx {
        data: Vec<u8>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiCue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    pub message: MidiMessage,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MidiFileCue {
    pub file: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    #[serde(default = "default_rate", skip_serializing_if = "is_unit")]
    pub rate: f64,
    #[serde(
        default,
        with = "option_seconds",
        skip_serializing_if = "Option::is_none"
    )]
    pub media_duration: Option<Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmpteFormat {
    Fps24,
    Fps25,
    #[default]
    Fps30NonDrop,
    Fps30Drop,
    Fps23_976,
    Fps29_97NonDrop,
    Fps29_97Drop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimecodeSignal {
    #[default]
    Mtc,
    Ltc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimecodeCue {
    #[serde(default)]
    pub signal: TimecodeSignal,
    #[serde(default)]
    pub format: SmpteFormat,
    /// First timecode value sent, `HH:MM:SS:FF`.
    pub start: String,
    /// How long to generate timecode; `None` runs until stopped.
    #[serde(
        default,
        with = "option_seconds",
        skip_serializing_if = "Option::is_none"
    )]
    pub duration: Option<Duration>,
    /// The MIDI patch MTC goes to; `None` is the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    /// The output of the audio device LTC comes out of, counted from 1.
    #[serde(default = "first_output", skip_serializing_if = "is_first_output")]
    pub output: u16,
    /// LTC level in dB below full scale.
    #[serde(default = "default_ltc_level")]
    pub level_db: f64,
}

impl Default for TimecodeCue {
    fn default() -> Self {
        Self {
            signal: TimecodeSignal::default(),
            format: SmpteFormat::default(),
            start: "01:00:00:00".to_owned(),
            duration: None,
            patch: None,
            output: first_output(),
            level_db: default_ltc_level(),
        }
    }
}

fn first_output() -> u16 {
    1
}

fn is_first_output(output: &u16) -> bool {
    *output == 1
}

fn default_ltc_level() -> f64 {
    -18.0
}

/// How a group starts its children.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupMode {
    /// Start every child at once; each child's pre-wait is its offset.
    #[default]
    Timeline,
    /// Start the first child, then move the playhead to the second child.
    StartFirstAndEnter,
    /// Start the first child and let its continue chain run inside the group.
    StartFirst,
    /// Start one child chosen at random.
    StartRandom,
    /// Play children one after another.
    Playlist,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GroupCue {
    #[serde(default)]
    pub mode: GroupMode,
    #[serde(default)]
    pub children: Vec<Cue>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LoadCue {
    /// Position the target is loaded to.
    #[serde(default, with = "seconds")]
    pub time: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TargetCue {
    /// Number of the cue that becomes the new target of this cue's target.
    pub assigned_number: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct WaitCue {
    #[serde(with = "seconds")]
    pub duration: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ScriptCue {
    /// Scripting language identifier, e.g. `"lua"`.
    pub language: String,
    pub source: String,
}
