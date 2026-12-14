//! mazzalab-core
//!
//! The show data model shared by every other MazzaLab crate: a [`Workspace`]
//! holds [`CueList`]s, which hold [`Cue`]s. A cue has common timing
//! properties (pre-wait, post-wait, continue mode, arming) plus a
//! type-specific payload described by [`CueKind`].
//!
//! This crate is deliberately free of I/O and playback logic so it can be
//! used unchanged by the engine, the file format, network remotes and UIs.

mod cue;
mod geometry;
mod id;
mod picture;
mod projection;
mod slice;
mod spatial;
pub mod time;
mod validate;
mod workspace;

pub use cue::{
    ActionLength, AudioCue, CameraCue, ContinueMode, Cue, CueColor, CueKind, FadeCue, FadeCurve,
    GroupCue, GroupMode, LightCue, LoadCue, MicCue, MidiCue, MidiFileCue, MidiMessage, MidiTrigger,
    MidiTriggerKind, NetworkCue, Others, OthersAction, OthersScope, ScriptCue, SmpteFormat,
    TargetCue, TextCue, TimecodeCue, TimecodeSignal, Triggers, VideoCue, WaitCue, WallClockTrigger,
    Weekday, parse_date,
};
pub use geometry::{DEFAULT_TEXT_SIZE, Fit, Geometry, TextAlign, TextStyle};
pub use id::{CueId, WorkspaceId};
pub use picture::{
    ColorTransform, PictureEffect, PictureEffectKind, blur_radius, color_transform,
    sanitized as sanitized_effects,
};
pub use projection::{
    Corners, EdgeBlend, MAX_MASK_POINTS, MAX_MASKS, MESH_SIZE, Mask, Mesh, Projection,
};
pub use slice::{Position, Segment, SliceMarker};
pub use spatial::{
    MAX_DISTANCE_CM, MAX_PATH_POINTS, MAX_SPEAKERS, Panner, Placement, Room, Speaker, along,
    effective_matrix,
};
pub use validate::{Issue, validate};
pub use workspace::{
    AudioSettings, Container, CueList, CueTemplate, DmxOutput, DmxProtocol, EffectKind, EqBand,
    EqShape, Fixture, FixtureGroup, LtcInput, MAX_CHANNEL_DELAY_MS, MAX_ECHO_MS, MAX_EQ_BANDS,
    MAX_NORMALIZE_DB, MidiControls, MidiPatch, NetworkPatch, NetworkProtocol, OutputChannel,
    OutputEffect, Palette, Passcode, Stage, Workspace, WorkspaceSettings,
};
