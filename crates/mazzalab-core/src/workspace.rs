use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::cue::{Cue, MidiTrigger};
use crate::id::{CueId, WorkspaceId};
use crate::time::seconds;

/// An ordered list of cues with its own playhead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CueList {
    pub id: CueId,
    pub name: String,
    /// A cart: cues called up in no particular order, shown as a grid of
    /// buttons rather than as a list to GO through.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cart: bool,
    #[serde(default)]
    pub cues: Vec<Cue>,
}

impl CueList {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: CueId::new(),
            name: name.into(),
            cart: false,
            cues: Vec::new(),
        }
    }

    pub fn with_cart(mut self, cart: bool) -> Self {
        self.cart = cart;
        self
    }

    pub fn with_id(mut self, id: CueId) -> Self {
        self.id = id;
        self
    }

    pub fn with_cues(mut self, cues: Vec<Cue>) -> Self {
        self.cues = cues;
        self
    }
}

fn default_panic_duration() -> Duration {
    Duration::from_secs(1)
}

/// Which audio device the show plays on, and how it is opened.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AudioSettings {
    /// Device identifier as listed by the audio backend; `None` follows the
    /// system default output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Requested sample rate; `None` uses the device's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    /// Requested buffer size in frames; `None` lets the driver choose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer_size: Option<u32>,
    /// Master level in dB applied to every output.
    #[serde(default)]
    pub master_db: f64,
    /// Device cues are auditioned on (headphones, a desk monitor), away
    /// from the show's own output; `None` is the system default output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audition_device: Option<String>,
    /// Plays every measured file as loud as this, in LUFS, on top of its
    /// cue's own level; `None` plays files as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize_lufs: Option<f64>,
    /// What each output channel of the device does to the mix on its way
    /// out, by channel: its name, trim, mute, polarity and delay. Channels
    /// past the end of the list are left as they are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<OutputChannel>,
    /// Processing applied to the mix of all outputs, in order, after the
    /// master level and before the channels' own settings.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<OutputEffect>,
    /// The speakers and where they stand: cues with a placement are panned
    /// between them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<crate::Room>,
}

/// The most bands a parametric EQ has.
pub const MAX_EQ_BANDS: usize = 8;

/// One processor on the mix of the outputs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputEffect {
    /// Passes the sound through untouched, keeping the settings.
    #[serde(default)]
    pub bypass: bool,
    #[serde(flatten)]
    pub kind: EffectKind,
}

/// What an output effect does, and how.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EffectKind {
    /// A parametric equalizer, up to [`MAX_EQ_BANDS`] bands.
    Eq {
        #[serde(default)]
        bands: Vec<EqBand>,
    },
    /// Turns what goes over the threshold down by the ratio. Every channel
    /// is turned down together, so the stereo image holds.
    Compressor {
        /// Where it starts to act, in dBFS.
        #[serde(default = "default_threshold")]
        threshold_db: f64,
        /// 2 turns 2 dB over the threshold into 1 dB.
        #[serde(default = "default_ratio")]
        ratio: f64,
        #[serde(default = "default_attack")]
        attack_ms: f64,
        #[serde(default = "default_release")]
        release_ms: f64,
        /// Added after, to make up for what was turned down.
        #[serde(default)]
        makeup_db: f64,
    },
    /// Keeps the mix from going above the ceiling, by looking ahead about a
    /// millisecond and turning it down in time.
    Limiter {
        #[serde(default = "default_ceiling")]
        ceiling_db: f64,
        #[serde(default = "default_limiter_release")]
        release_ms: f64,
    },
    /// An echo.
    Delay {
        #[serde(default = "default_delay_time")]
        time_ms: f64,
        /// How much of the echo comes back around, 0 to 0.95.
        #[serde(default)]
        feedback: f64,
        /// How much of the echo is heard, 0 to 1.
        #[serde(default = "default_mix")]
        mix: f64,
    },
}

fn default_threshold() -> f64 {
    -18.0
}
fn default_ratio() -> f64 {
    3.0
}
fn default_attack() -> f64 {
    10.0
}
fn default_release() -> f64 {
    120.0
}
fn default_ceiling() -> f64 {
    -1.0
}
fn default_limiter_release() -> f64 {
    80.0
}
fn default_delay_time() -> f64 {
    250.0
}
fn default_mix() -> f64 {
    0.3
}

/// The longest echo, in milliseconds.
pub const MAX_ECHO_MS: f64 = 2000.0;

/// One band of a parametric EQ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EqBand {
    #[serde(default)]
    pub shape: EqShape,
    /// Centre or corner frequency in Hz.
    #[serde(default = "default_frequency")]
    pub frequency: f64,
    /// Boost or cut in dB (peak and shelves).
    #[serde(default)]
    pub gain_db: f64,
    /// Width: higher is narrower.
    #[serde(default = "default_q")]
    pub q: f64,
}

fn default_frequency() -> f64 {
    1000.0
}
fn default_q() -> f64 {
    1.0
}

/// How an EQ band shapes the sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EqShape {
    /// A bump or a dip around the frequency.
    #[default]
    Peak,
    LowShelf,
    HighShelf,
    /// Removes what is below the frequency.
    HighPass,
    /// Removes what is above the frequency.
    LowPass,
}

/// The longest delay an output channel can have, in milliseconds.
pub const MAX_CHANNEL_DELAY_MS: f64 = 500.0;

/// One output channel of the audio device, after the mix: named, trimmed,
/// muted, flipped in polarity or delayed to line speakers up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputChannel {
    /// What it is called: "Front left", "Sub".
    #[serde(default)]
    pub name: String,
    /// Added to the level of everything that plays on this channel, in dB.
    #[serde(default)]
    pub level_db: f64,
    #[serde(default)]
    pub mute: bool,
    /// Flips the signal's polarity.
    #[serde(default)]
    pub invert: bool,
    /// How late the channel plays, in milliseconds: up to
    /// [`MAX_CHANNEL_DELAY_MS`].
    #[serde(default)]
    pub delay_ms: f64,
}

impl Default for OutputChannel {
    fn default() -> Self {
        Self {
            name: String::new(),
            level_db: 0.0,
            mute: false,
            invert: false,
            delay_ms: 0.0,
        }
    }
}

impl OutputChannel {
    /// Whether the channel passes the mix on as it is.
    pub fn is_neutral(&self) -> bool {
        self.level_db == 0.0 && !self.mute && !self.invert && self.delay_ms <= 0.0
    }
}

/// The most a loudness normalization moves a file, either way, in dB.
pub const MAX_NORMALIZE_DB: f64 = 20.0;

impl AudioSettings {
    /// What normalization adds to a file of `lufs`, in dB.
    pub fn normalize_gain(&self, lufs: Option<f64>) -> f64 {
        match (self.normalize_lufs, lufs) {
            (Some(target), Some(lufs)) => {
                (target - lufs).clamp(-MAX_NORMALIZE_DB, MAX_NORMALIZE_DB)
            }
            _ => 0.0,
        }
    }
}

/// How a network patch talks to its device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkProtocol {
    /// OSC messages in UDP datagrams.
    #[default]
    OscUdp,
    /// OSC messages over TCP with SLIP framing (OSC 1.1).
    OscTcp,
    /// The message text as it is, in a UDP datagram.
    PlainUdp,
    /// The message text as it is, over a TCP connection.
    PlainTcp,
    /// An HTTP GET: the patch's `host` is the base URL, each line of the
    /// message a path (and query) added to it.
    HttpGet,
    /// An HTTP POST: each line is a path, then the body.
    HttpPost,
    /// A WebSocket client: `host` is the `ws://` URL, each line a text
    /// message.
    #[serde(rename = "websocket")]
    WebSocket,
}

impl NetworkProtocol {
    /// Whether the patch's `host` is a URL (and its port unused).
    pub fn uses_url(self) -> bool {
        matches!(self, Self::HttpGet | Self::HttpPost | Self::WebSocket)
    }
}

/// A named network destination that Network cues send to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkPatch {
    pub name: String,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub protocol: NetworkProtocol,
    /// The id of the device description this patch was made from, which
    /// lists the commands a cue can pick; it changes nothing about how
    /// messages are sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

/// A named MIDI output that MIDI cues send to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiPatch {
    pub name: String,
    /// Name of the output port, as the system lists it.
    pub port: String,
}

/// MIDI messages that work the show's transport: a GO pedal, a panic pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MidiControls {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub go: Option<MidiTrigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_all: Option<MidiTrigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panic: Option<MidiTrigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playhead_next: Option<MidiTrigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playhead_previous: Option<MidiTrigger>,
}

impl MidiControls {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// How DMX leaves the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DmxProtocol {
    /// Art-Net (ArtDmx), broadcast unless an address is given.
    #[default]
    ArtNet,
    /// sACN (ANSI E1.31), multicast unless an address is given.
    Sacn,
    /// An Enttec DMX USB Pro (or a compatible one, like the DMXking
    /// ultraDMX), on the serial port `host` names (`COM3`, `/dev/ttyUSB0`).
    EnttecPro,
}

/// Sends one of the show's DMX universes to the network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DmxOutput {
    /// The show's universe, counted from 1, as light cues name it.
    pub universe: u16,
    #[serde(default)]
    pub protocol: DmxProtocol,
    /// Address of the node, optionally with a port; empty broadcasts
    /// (Art-Net) or uses the universe's multicast group (sACN). For a USB
    /// interface, the name of its serial port.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub host: String,
    /// The universe number on the wire: Art-Net counts from 0, sACN from 1.
    pub net_universe: u16,
    /// Hold every frame until all the outputs' frames are out and then
    /// release them together: ArtSync for Art-Net, a sync packet on a
    /// sync universe for sACN. Nodes and receivers that do not know
    /// synchronization just show each frame as it comes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sync: bool,
}

/// A light in the rig, which Light cues call by its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fixture {
    pub name: String,
    /// The show's universe, counted from 1.
    #[serde(default = "first_universe")]
    pub universe: u16,
    /// Its first DMX address, from 1 to 512.
    pub address: u16,
    /// What each of its channels does, in order from the first address:
    /// `intensity`, `red`, `green`, `blue`, `pan`... A dimmer has just
    /// `intensity`.
    #[serde(default = "dimmer", skip_serializing_if = "is_dimmer")]
    pub parameters: Vec<String>,
    /// Where it stands on the stage drawn in the lighting panel, as a share
    /// of its width (0 left, 100 right) and of its depth (0 back, 100 front), in whole percent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<u8>,
}

impl Fixture {
    /// A plain dimmer at an address.
    pub fn dimmer(name: impl Into<String>, universe: u16, address: u16) -> Self {
        Self {
            name: name.into(),
            universe,
            address,
            parameters: dimmer(),
            x: None,
            y: None,
        }
    }

    pub fn with_parameters<S: Into<String>>(
        mut self,
        parameters: impl IntoIterator<Item = S>,
    ) -> Self {
        self.parameters = parameters.into_iter().map(Into::into).collect();
        self
    }
}

fn first_universe() -> u16 {
    1
}

fn dimmer() -> Vec<String> {
    vec!["intensity".to_owned()]
}

fn is_dimmer(parameters: &Vec<String>) -> bool {
    *parameters == dimmer()
}

/// Fixtures that Light cues set together, by one name. A group may also
/// hold other groups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixtureGroup {
    pub name: String,
    /// Names of fixtures or other groups.
    #[serde(default)]
    pub members: Vec<String>,
}

/// A look kept under a name, for light commands to use as a value:
/// `front wash @ $warm`.
///
/// Each line is a value (`#ff8000`, `50`) that goes to what the command
/// selects, or `parameter @ value` (`pan @ 25`) for one parameter of the
/// fixtures it selects, so that one palette can hold a colour or a position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Palette {
    pub name: String,
    #[serde(default)]
    pub lines: Vec<String>,
}

/// A screen the show puts video and text on: any client that opens the
/// stage by name shows it, scaled to fit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stage {
    pub name: String,
    /// Its size in pixels, which cue geometry and text sizes are measured
    /// in; usually the projector's resolution.
    #[serde(default = "default_stage_width")]
    pub width: u32,
    #[serde(default = "default_stage_height")]
    pub height: u32,
    /// The display the desktop app puts it on, full screen, by the name
    /// the system gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
    /// How the picture is put on the projector: corner pin, edge blend and
    /// alignment grid. Shown by the native stage window.
    #[serde(default, skip_serializing_if = "crate::Projection::is_default")]
    pub projection: crate::Projection,
}

impl Stage {
    /// A stage of the usual size, 1920 by 1080.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            width: default_stage_width(),
            height: default_stage_height(),
            screen: None,
            projection: crate::Projection::default(),
        }
    }
}

fn default_stage_width() -> u32 {
    1920
}

fn default_stage_height() -> u32 {
    1080
}

/// Workspace-wide behaviour settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceSettings {
    /// GO commands arriving within this window after a previous GO are ignored.
    #[serde(default, with = "seconds")]
    pub double_go_protection: Duration,
    /// How long a panic fades everything out before stopping.
    #[serde(default = "default_panic_duration", with = "seconds")]
    pub panic_duration: Duration,
    #[serde(default)]
    pub audio: AudioSettings,
    /// Destinations for Network cues; a cue without a patch uses the first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub network_patches: Vec<NetworkPatch>,
    /// Outputs for MIDI cues; a cue without a patch uses the first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub midi_patches: Vec<MidiPatch>,
    /// Where the universes that Light cues set are sent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dmx_outputs: Vec<DmxOutput>,
    /// The lights of the rig, for Light cues to call by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixtures: Vec<Fixture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixture_groups: Vec<FixtureGroup>,
    /// Looks kept under a name, used as `$name` where a command has a value.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub palettes: Vec<Palette>,
    /// The stages Video and Text cues go to; without any, there is one
    /// called "Main".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stages: Vec<Stage>,
    /// Incoming MIDI messages that GO, stop or panic the show.
    #[serde(default, skip_serializing_if = "MidiControls::is_empty")]
    pub midi_controls: MidiControls,
    /// An audio input to read LTC from; `None` listens to none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ltc_input: Option<LtcInput>,
    /// The device ID (0–127) this show answers to for incoming MIDI Show
    /// Control. Without one, only messages to all devices (127) are
    /// answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msc_device_id: Option<u8>,
    /// Cues kept to make others from, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cue_templates: Vec<CueTemplate>,
    /// What clients on other machines may do, by passcode. Without any,
    /// every client may do everything; the machine running the show always
    /// may.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passcodes: Vec<Passcode>,
}

/// A passcode and what it lets a client do. Edit and control include view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passcode {
    pub code: String,
    /// Who it is for, e.g. "Stage manager".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// See the show and its state.
    #[serde(default)]
    pub view: bool,
    /// Run it: GO, stop, playhead, live values.
    #[serde(default)]
    pub control: bool,
    /// Change it: cues, settings, saving, opening other shows.
    #[serde(default)]
    pub edit: bool,
}

/// Where linear timecode comes in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LtcInput {
    /// Input device identifier as listed by the audio backend; `None` is
    /// the system default input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// The channel the signal is on, from 1.
    #[serde(default = "first_channel")]
    pub channel: u16,
}

fn first_channel() -> u16 {
    1
}

impl Default for WorkspaceSettings {
    fn default() -> Self {
        Self {
            double_go_protection: Duration::ZERO,
            panic_duration: default_panic_duration(),
            audio: AudioSettings::default(),
            network_patches: Vec::new(),
            midi_patches: Vec::new(),
            dmx_outputs: Vec::new(),
            fixtures: Vec::new(),
            fixture_groups: Vec::new(),
            palettes: Vec::new(),
            stages: Vec::new(),
            midi_controls: MidiControls::default(),
            ltc_input: None,
            msc_device_id: None,
            cue_templates: Vec::new(),
            passcodes: Vec::new(),
        }
    }
}

/// A cue kept to make others from. Its id and number mean nothing: a new
/// cue made from it gets its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CueTemplate {
    pub name: String,
    pub cue: Cue,
}

/// One show document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
    #[serde(default)]
    pub settings: WorkspaceSettings,
    #[serde(default)]
    pub cue_lists: Vec<CueList>,
}

impl Workspace {
    /// Creates a workspace with a single empty cue list.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: WorkspaceId::new(),
            name: name.into(),
            settings: WorkspaceSettings::default(),
            cue_lists: vec![CueList::new("Main Cue List")],
        }
    }

    pub fn cue_list(&self, id: CueId) -> Option<&CueList> {
        self.cue_lists.iter().find(|list| list.id == id)
    }

    /// Every cue in the workspace, depth first, in list order.
    pub fn cues(&self) -> impl Iterator<Item = &Cue> {
        let mut out = Vec::new();
        for list in &self.cue_lists {
            collect(&list.cues, &mut out);
        }
        out.into_iter()
    }

    pub fn find_cue(&self, id: CueId) -> Option<&Cue> {
        self.cues().find(|cue| cue.id == id)
    }

    pub fn find_cue_mut(&mut self, id: CueId) -> Option<&mut Cue> {
        self.cue_lists
            .iter_mut()
            .find_map(|list| find_mut(&mut list.cues, id))
    }

    pub fn find_by_number(&self, number: &str) -> Option<&Cue> {
        self.cues()
            .find(|cue| cue.number.as_deref() == Some(number))
    }

    pub fn cue_list_mut(&mut self, id: CueId) -> Option<&mut CueList> {
        self.cue_lists.iter_mut().find(|list| list.id == id)
    }

    /// The cue list that contains `cue` (at any depth).
    pub fn list_of(&self, cue: CueId) -> Option<&CueList> {
        self.cue_lists.iter().find(|list| contains(&list.cues, cue))
    }

    /// Where a cue sits: its container and its index in it.
    pub fn locate(&self, cue: CueId) -> Option<(Container, usize)> {
        self.cue_lists
            .iter()
            .find_map(|list| locate_in(&list.cues, cue, Container::List(list.id)))
    }

    pub fn children_mut(&mut self, container: Container) -> Option<&mut Vec<Cue>> {
        match container {
            Container::List(id) => self.cue_list_mut(id).map(|list| &mut list.cues),
            Container::Group(id) => self.find_cue_mut(id)?.children_mut(),
        }
    }

    /// Removes a cue (with its children) and returns it with its old place.
    pub fn remove_cue(&mut self, cue: CueId) -> Option<(Container, usize, Cue)> {
        let (container, index) = self.locate(cue)?;
        let removed = self.children_mut(container)?.remove(index);
        Some((container, index, removed))
    }

    /// Inserts a cue into a container at `index` (appending when `None` or
    /// past the end). Gives the cue back if the container does not exist.
    pub fn insert_cue(
        &mut self,
        container: Container,
        index: Option<usize>,
        cue: Cue,
    ) -> Result<(), Box<Cue>> {
        let Some(children) = self.children_mut(container) else {
            return Err(Box::new(cue));
        };
        let index = index.unwrap_or(children.len()).min(children.len());
        children.insert(index, cue);
        Ok(())
    }
}

/// Something that holds an ordered list of cues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Container {
    List(CueId),
    Group(CueId),
}

fn contains(cues: &[Cue], id: CueId) -> bool {
    cues.iter()
        .any(|cue| cue.id == id || contains(cue.children(), id))
}

fn locate_in(cues: &[Cue], id: CueId, container: Container) -> Option<(Container, usize)> {
    cues.iter().enumerate().find_map(|(index, cue)| {
        if cue.id == id {
            Some((container, index))
        } else {
            locate_in(cue.children(), id, Container::Group(cue.id))
        }
    })
}

fn collect<'a>(cues: &'a [Cue], out: &mut Vec<&'a Cue>) {
    for cue in cues {
        out.push(cue);
        collect(cue.children(), out);
    }
}

fn find_mut(cues: &mut [Cue], id: CueId) -> Option<&mut Cue> {
    for cue in cues {
        if cue.id == id {
            return Some(cue);
        }
        if let Some(found) = cue
            .children_mut()
            .and_then(|children| find_mut(children, id))
        {
            return Some(found);
        }
    }
    None
}
