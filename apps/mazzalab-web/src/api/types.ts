// JSON shapes produced by mazzalab-server. Times are in seconds. Fields
// with default values are omitted by the server, hence the optionals.
import type { Projection } from "../projection";

export type Id = string;

export type ContinueMode = "do_not_continue" | "auto_continue" | "auto_follow";
export type CueColor = "red" | "orange" | "yellow" | "green" | "blue" | "purple" | "grey";
export type FadeCurve = "linear" | "s_curve";
export type GroupMode =
  | "timeline"
  | "start_first_and_enter"
  | "start_first"
  | "start_random"
  | "playlist";

export type OthersAction = "fade_and_stop" | "duck";
export type OthersScope = "list" | "all";

/** What a cue does to the others already playing when it starts. */
export interface Others {
  action: OthersAction;
  scope: OthersScope;
  /** Seconds the others take to fade out, or to go down and come back. */
  fade: number;
  /** How far ducked cues go down, in dB (positive). */
  duck_db: number;
}

interface CueBase {
  id: Id;
  number?: string;
  name?: string;
  notes?: string;
  others?: Others;
  color?: CueColor;
  pre_wait?: number;
  post_wait?: number;
  continue_mode?: ContinueMode;
  armed?: boolean;
  skip_if_disarmed?: boolean;
  flagged?: boolean;
  /** Nobody can change, move or delete the cue until it is unlocked; it still runs. */
  locked?: boolean;
  target?: Id;
  triggers?: Triggers;
}

export type MidiTriggerKind = "note_on" | "note_off" | "control_change" | "program_change";

/** An incoming MIDI message to react to. */
export interface MidiTrigger {
  kind: MidiTriggerKind;
  /** 1–16; absent listens on every channel. */
  channel?: number;
  /** The note, controller or program number. */
  number: number;
  /** The velocity or value that has to match; absent accepts any. */
  value?: number;
}

/** A channel message that arrived on one of the server's MIDI inputs. */
export interface MidiEvent {
  kind: MidiTriggerKind;
  channel: number;
  number: number;
  value: number;
}

/** MIDI messages that work the show's transport. */
export interface MidiControls {
  go?: MidiTrigger;
  stop_all?: MidiTrigger;
  panic?: MidiTrigger;
  playhead_next?: MidiTrigger;
  playhead_previous?: MidiTrigger;
}

/** A screen the show puts video and text on, `width` by `height` stage pixels. */
export interface Stage {
  name: string;
  width?: number;
  height?: number;
  /** The display the desktop app puts it on, full screen. */
  screen?: string;
  /** How the native stage puts the picture on its projector. */
  projection?: Projection;
}

/** A display of the machine the server runs on. */
export interface Screen {
  name: string;
  width: number;
  height: number;
  x: number;
  y: number;
  /** The one the operator's window is on. */
  main: boolean;
}

/** The machine's displays, and whether stages are up on them. */
export interface Screens {
  screens: Screen[];
  shown: boolean;
}

/** How a picture fills its stage before it is moved, scaled and turned. */
export type Fit = "fit" | "fill" | "stretch" | "native";

/** Where a picture or text sits on its stage; lengths in stage pixels, absent values at their defaults. */
export interface Geometry {
  fit?: Fit;
  /** From the stage's centre to the picture's; right and down are positive. */
  x?: number;
  y?: number;
  scale_x?: number;
  scale_y?: number;
  /** Degrees, clockwise. */
  rotation?: number;
  /** Fractions of the picture cut from each side. */
  crop_top?: number;
  crop_right?: number;
  crop_bottom?: number;
  crop_left?: number;
}

export type TextAlign = "left" | "center" | "right";

/** How a Text cue looks; sizes in stage pixels. */
export interface TextStyle {
  font?: string;
  size?: number;
  color?: string;
  align?: TextAlign;
  bold?: boolean;
  italic?: boolean;
  line_height?: number;
  width?: number;
  /** A box behind the text, `#rrggbb` or `#rrggbbaa`. */
  background?: string;
}

/** A cue that is up on a stage; times on the server's clock, in seconds. */
export type StageItem = {
  cue: Id;
  stage: string;
  layer: number;
  /** The opacity it has, or is fading to. */
  opacity: number;
  /** Where it sits, or is moving to. */
  geometry: Geometry;
  fade?: { from: number; from_geometry: Geometry; started: number; duration: number; curve: FadeCurve };
  /** When it started or last resumed. */
  started: number;
  /** How far into its action it was at `started`. */
  offset: number;
  paused: boolean;
} & (
  | { kind: "video"; start_time: number; end_time?: number; looped: boolean; hold: boolean; rate: number; effects?: PictureEffect[] }
  | { kind: "text"; text: string; style: TextStyle }
);

/** Everything up on every stage, with the server's clock when it was taken. */
export interface StageState {
  now: number;
  stages: Stage[];
  items: StageItem[];
}

export type SmpteFormat = "fps24" | "fps25" | "fps30_non_drop" | "fps30_drop" | "fps23_976" | "fps29_97_non_drop" | "fps29_97_drop";
export type TimecodeSignal = "mtc" | "ltc";

/** Timecode coming into the show. */
export interface TimecodeIn {
  timecode: string;
  format: SmpteFormat;
}

/** Ways of starting a cue other than GO and other cues. */
export interface Triggers {
  /** A key or combination such as `F5`, `Q` or `Ctrl+Shift+1`. */
  hotkey?: string;
  /** A MIDI message that starts the cue when it arrives on any input. */
  midi?: MidiTrigger;
  /** `HH:MM:SS:FF`: incoming timecode running forward past it starts the cue. */
  timecode?: string;
  /** An OSC address, `*` and `?` matching any characters: a message to it starts the cue. */
  osc?: string;
  /** A time of day that starts the cue. */
  wall_clock?: WallClockTrigger;
  /** Starts the cue when the show opens. */
  on_open?: boolean;
  on_close?: boolean;
}

export type Weekday = "monday" | "tuesday" | "wednesday" | "thursday" | "friday" | "saturday" | "sunday";

/**
 * `HH:MM` or `HH:MM:SS` on the show machine's clock, on some days of the week
 * (none: every day), and between two dates (`YYYY-MM-DD`, both included; none: no limit).
 */
export interface WallClockTrigger {
  time: string;
  days?: Weekday[];
  from?: string;
  until?: string;
}

/** Crosspoint levels in dB, `matrix[file channel][output]`; null is silent. */
export type Matrix = (number | null)[][];

/** A point that cuts an audio cue into slices; the slice ending here plays `play_count` times (0: until devamped). */
export interface SliceMarker {
  time: number;
  play_count?: number;
}

export interface AudioFields {
  file?: string;
  start_time?: number;
  end_time?: number;
  play_count?: number;
  infinite_loop?: boolean;
  /** With slices, `play_count` and `infinite_loop` do not apply. */
  slices?: SliceMarker[];
  /** How often the slice after the last marker plays; 0 loops it until devamped. */
  last_slice_play_count?: number;
  rate?: number;
  level_db?: number;
  output_patch?: string;
  fade_in?: number;
  fade_out?: number;
  /** The rate changes the speed and not the pitch (between 0.25 and 4). */
  keep_pitch?: boolean;
  /** Processors on this cue's sound, before its level and routing. */
  sound_effects?: OutputEffect[];
  matrix?: Matrix;
  /** Where the sound is put in the room; with a room it replaces the matrix. */
  placement?: Placement;
  media_duration?: number;
  media_channels?: number;
  /** Integrated loudness of the file in LUFS, once measured. */
  media_lufs?: number;
}

export type MidiMessage =
  | { kind: "note_on" | "note_off"; channel: number; note: number; velocity: number }
  | { kind: "control_change"; channel: number; controller: number; value: number }
  | { kind: "program_change"; channel: number; program: number }
  | { kind: "msc"; device_id: number; command_format: number; command: number; q_number?: string; q_list?: string }
  | { kind: "sys_ex"; data: number[] };

export type Cue = CueBase &
  (
    | ({ type: "audio" } & AudioFields)
    | {
        type: "video";
        file?: string;
        /** Absent is the stage called "Main". */
        stage?: string;
        layer?: number;
        opacity?: number;
        start_time?: number;
        end_time?: number;
        play_count?: number;
        infinite_loop?: boolean;
        rate?: number;
        media_duration?: number;
        hold_at_end?: boolean;
        geometry?: Geometry;
        /** Colour adjustments and a blur on the picture, in order. */
        effects?: PictureEffect[];
      }
    | { type: "text"; text: string; stage?: string; layer?: number; opacity?: number; style?: TextStyle; geometry?: Geometry }
    | { type: "mic"; device?: string; channels?: number[]; level_db?: number; matrix?: Matrix; fade_in?: number; sound_effects?: OutputEffect[] }
    | { type: "camera"; input_patch?: string; stage?: string }
    | { type: "light"; commands?: string[]; duration?: number; hold?: boolean }
    | { type: "fade"; duration?: number; curve?: FadeCurve; level_db?: number; relative?: boolean; matrix?: Matrix; placement?: Placement; path?: Placement[]; opacity?: number; geometry?: Geometry; stop_target_when_done?: boolean }
    | { type: "network"; patch?: string; message: string; duration?: number }
    | { type: "midi"; patch?: string; message: MidiMessage }
    | { type: "midi_file"; file?: string; patch?: string; rate?: number; media_duration?: number }
    | {
        type: "timecode";
        signal?: TimecodeSignal;
        format?: SmpteFormat;
        /** First timecode sent, `HH:MM:SS:FF`. */
        start: string;
        /** Absent runs until stopped. */
        duration?: number;
        /** MIDI patch for MTC; absent is the first. */
        patch?: string;
        /** Device output for LTC, from 1. */
        output?: number;
        level_db?: number;
      }
    | { type: "group"; mode?: GroupMode; children?: Cue[] }
    | { type: "start" | "stop" | "pause" | "reset" | "devamp" | "goto" | "arm" | "disarm" | "memo" }
    | { type: "load"; time?: number }
    | { type: "target"; assigned_number: string }
    | { type: "wait"; duration: number }
    | { type: "script"; language: string; source: string }
  );

export type CueType = Cue["type"];
export type AudioCue = Extract<Cue, { type: "audio" }>;
export type GroupCue = Extract<Cue, { type: "group" }>;

export interface CueList {
  id: Id;
  name: string;
  /** Shown as a grid of buttons instead of a list to GO through. */
  cart?: boolean;
  cues: Cue[];
}

/** What the output meters read, in dBFS (the loudness in LUFS). */
export interface MeterLevels {
  /** The highest sample of each channel since the previous message. */
  peaks: number[];
  /** The RMS of each channel over about the last 300 ms. */
  rms?: number[];
  /** The loudness of the mix over about the last 400 ms; absent for silence. */
  lufs?: number;
  /** The peak of each playing sound since the previous message, as `[cue, dBFS]`. */
  cues?: [Id, number][];
}

export interface AudioSettings {
  device?: string;
  sample_rate?: number;
  buffer_size?: number;
  master_db?: number;
  /** Device cues are auditioned on; absent is the system default output. */
  audition_device?: string;
  /** Files with a measured loudness play at this many LUFS (their trim is added to the cue's level); absent plays them as they are. */
  normalize_lufs?: number;
  /** What each output channel of the device does to the mix, by channel. */
  channels?: OutputChannel[];
  /** Processing on the mix of all outputs, in order. */
  effects?: OutputEffect[];
  /** The speakers and where they stand; cues with a placement are panned between them. */
  room?: Room;
}

/** A loudspeaker: centimetres from the listener's seat (x to the right, y towards the stage) and the output channel (from 0) it is wired to. */
export interface Speaker {
  name: string;
  x: number;
  y: number;
  channel: number;
}

export type PictureEffectKind = "brightness" | "contrast" | "saturation" | "hue" | "grayscale" | "sepia" | "invert" | "blur";

/** An effect on a picture: percent (brightness, contrast, saturation, grayscale, sepia, invert), degrees (hue) or pixels (blur). */
export interface PictureEffect {
  kind: PictureEffectKind;
  amount: number;
}

export type Panner = "dbap" | "vbap";

export interface Room {
  speakers: Speaker[];
  panner?: Panner;
  /** DBAP: dB lost each time the distance doubles (6 when absent). */
  rolloff_db?: number;
  /** DBAP: centimetres added to every distance (50 when absent). */
  blur_cm?: number;
}

/** Where a sound is put in the room, in centimetres; `width` keeps the channels of a stereo file that far apart. */
export interface Placement {
  x: number;
  y: number;
  width?: number;
}

export type EqShape = "peak" | "low_shelf" | "high_shelf" | "high_pass" | "low_pass";

export interface EqBand {
  shape?: EqShape;
  /** Hz. */
  frequency?: number;
  gain_db?: number;
  /** Higher is narrower. */
  q?: number;
}

/** A processor on the mix of the outputs. */
export type OutputEffect = { bypass?: boolean } & (
  | { type: "eq"; bands?: EqBand[] }
  | { type: "compressor"; threshold_db?: number; ratio?: number; attack_ms?: number; release_ms?: number; makeup_db?: number }
  | { type: "limiter"; ceiling_db?: number; release_ms?: number }
  | { type: "delay"; time_ms?: number; feedback?: number; mix?: number }
);

export type EffectType = OutputEffect["type"];

/** One output channel of the device, after the mix. */
export interface OutputChannel {
  name?: string;
  /** Added to everything that plays on the channel, in dB. */
  level_db?: number;
  mute?: boolean;
  /** Flips the polarity. */
  invert?: boolean;
  /** How late the channel plays, in ms (0 to 500). */
  delay_ms?: number;
}

/** For the last three the patch's `host` is a URL and its port is not used. */
export type NetworkProtocol = "osc_udp" | "osc_tcp" | "plain_udp" | "plain_tcp" | "http_get" | "http_post" | "websocket";

export interface NetworkPatch {
  name: string;
  host: string;
  port: number;
  protocol?: NetworkProtocol;
  /** The id of the device description the patch was made from, whose commands a cue can pick. */
  device?: string;
}

/** Something that changes between uses of a device command, written `{name}` in its message. */
export interface DeviceParameter {
  name: string;
  type?: "string" | "integer" | "number";
  default: string | number;
  min?: number;
  max?: number;
}

export interface DeviceCommand {
  name: string;
  description?: string;
  /** In the form of the device's protocol, with `{placeholders}`. */
  message: string;
  parameters?: DeviceParameter[];
}

/** What a Network cue can send to a device: how it is reached and the commands it takes. */
export interface DeviceDescription {
  schema: 1;
  id: string;
  name: string;
  manufacturer?: string;
  category?: string;
  description?: string;
  protocol: NetworkProtocol;
  port?: number;
  commands: DeviceCommand[];
}

export interface MidiPatch {
  name: string;
  /** Name of the output port, as the system lists it. */
  port: string;
}

export type DmxProtocol = "art_net" | "sacn" | "enttec_pro";

/** Sends one of the show's DMX universes to the network. */
export interface DmxOutput {
  /** The show's universe, counted from 1. */
  universe: number;
  protocol?: DmxProtocol;
  /** Empty broadcasts (Art-Net) or uses the multicast group (sACN). */
  host?: string;
  /** The universe on the wire: Art-Net counts from 0, sACN from 1. */
  net_universe: number;
  /** Release every frame together with ArtSync (Art-Net), or a sync packet on universe 63999 (sACN). */
  sync?: boolean;
}

/** A light in the rig, which light cues call by its name. */
export interface Fixture {
  name: string;
  /** The show's universe, counted from 1; absent is 1. */
  universe?: number;
  /** Its first DMX address, from 1 to 512. */
  address: number;
  /** What each channel does, in order from the first address; absent is a dimmer, `["intensity"]`. */
  parameters?: string[];
  /** Where it stands on the stage view, in whole percent of the width (0 left) and the depth (0 back). */
  x?: number;
  y?: number;
}

/** Fixtures (or other groups) that light cues set together by one name. */
export interface FixtureGroup {
  name: string;
  members?: string[];
}

/** A look kept under a name, used as `$name` where a light command has a value. */
export interface Palette {
  name: string;
  /** A value (`#ff8000`, `50`), or `parameter @ value` (`pan @ 25`), one per line. */
  lines?: string[];
}

/** A lit DMX slot: universe, address and value (1–255). */
export type DmxLevel = [number, number, number];

/** A passcode and what it lets a client on another machine do. Control and edit include view. */
export interface Passcode {
  code: string;
  name?: string;
  view: boolean;
  control: boolean;
  edit: boolean;
}

/** A cue kept to make others from. */
export interface CueTemplate {
  name: string;
  cue: Cue;
}

export type Severity = "error" | "warning" | "info";

export type PreflightKey =
  | "missing_media"
  | "no_file"
  | "no_target"
  | "missing_target"
  | "targets_itself"
  | "wrong_target"
  | "unknown_patch"
  | "no_patches"
  | "no_message"
  | "no_commands"
  | "bad_light_command"
  | "no_script"
  | "bad_script"
  | "unknown_stage"
  | "empty_group"
  | "not_supported"
  | "duplicate_number"
  | "hotkey_collision"
  | "midi_collision"
  | "osc_collision";

/** One thing to look at before the show, from `GET /api/preflight`. */
export interface PreflightIssue {
  severity: Severity;
  cue?: Id;
  key: PreflightKey;
  detail: string;
}

export interface WorkspaceSettings {
  /** Only editors are sent these. */
  passcodes?: Passcode[];
  double_go_protection: number;
  panic_duration: number;
  audio?: AudioSettings;
  network_patches?: NetworkPatch[];
  midi_patches?: MidiPatch[];
  dmx_outputs?: DmxOutput[];
  fixtures?: Fixture[];
  fixture_groups?: FixtureGroup[];
  palettes?: Palette[];
  stages?: Stage[];
  midi_controls?: MidiControls;
  /** An audio input LTC is read from; absent listens to none. */
  ltc_input?: LtcInput;
  /** The device ID (0-127) answered to for incoming MIDI Show Control; absent answers only to all (127). */
  msc_device_id?: number;
  cue_templates?: CueTemplate[];
}

/** Where linear timecode comes in: an input device (absent: the default input) and its channel, from 1. */
export interface LtcInput {
  device?: string;
  channel?: number;
}

/** An audio input of the machine the server runs on. */
export interface InputDevice {
  id: string;
  name: string;
  host: string;
  is_default: boolean;
  max_channels: number;
}

export interface Workspace {
  id: Id;
  name: string;
  settings: WorkspaceSettings;
  cue_lists: CueList[];
}

export interface Snapshot {
  revision: number;
  dirty: boolean;
  /** The unsaved changes come from an autosave of an earlier session. */
  recovered?: boolean;
  can_undo: boolean;
  can_redo: boolean;
  current_list: Id;
  selection: Id | null;
  workspace: Workspace;
}

export interface RunningCue {
  cue: Id;
  phase: "pre_wait" | "action";
  elapsed: number;
  length: number | null;
  paused: boolean;
}

export interface Status {
  now: number;
  panicking: boolean;
  playheads: { list: Id; cue: Id | null }[];
  running: RunningCue[];
  /** Cues loaded to a time (seconds from the start of their pre-wait). */
  loaded?: { cue: Id; time: number }[];
}

/** The audio output the server is playing on. */
export interface AudioStatus {
  running: boolean;
  device_id?: string;
  device_name?: string;
  sample_rate: number;
  channels: number;
  buffer_size?: number;
  /** The show's device is missing and the default one is in use. */
  fallback: boolean;
  error?: string;
  /** The cue being auditioned, if any. */
  audition?: Id;
}

export interface OutputDevice {
  id: string;
  name: string;
  host: string;
  is_default: boolean;
  max_channels: number;
  sample_rates: number[];
  default_sample_rate: number | null;
}

export interface AudioInfo {
  status: AudioStatus | null;
  devices: OutputDevice[];
  inputs?: InputDevice[];
}

/** The MIDI ports of the machine the server runs on. */
export interface MidiPorts {
  outputs: string[];
  inputs: string[];
}

export interface Waveform {
  duration: number;
  channels: number;
  sample_rate: number;
  /** `[min, max, min, max, ...]`, each from -127 to 127. */
  peaks: number[];
}

export interface Notice {
  level: "info" | "warning" | "error";
  message: string;
}

export type Container = { kind: "list"; id: Id } | { kind: "group"; id: Id };

export type Command =
  | { command: "go"; list?: Id }
  | { command: "start" | "stop" | "pause" | "resume"; cue: Id }
  | { command: "load"; cue: Id; time?: number }
  | { command: "fade_out"; cue: Id; duration?: number }
  | { command: "stop_all" | "pause_all" | "resume_all" | "panic" | "reset" | "undo" | "redo" }
  | { command: "set_playhead"; list?: Id; cue: Id | null }
  | { command: "playhead_next" | "playhead_previous"; list?: Id }
  | { command: "update_cue"; cue: Cue }
  | { command: "insert_cue"; container: Container; index?: number; cue: Cue }
  | { command: "delete_cue"; cue: Id }
  | { command: "move_cue"; cue: Id; container: Container; index?: number }
  | { command: "add_cue_list"; name: string; cart?: boolean }
  | { command: "rename_cue_list"; list: Id; name: string }
  | { command: "delete_cue_list"; list: Id }
  | { command: "rename_workspace"; name: string }
  | { command: "update_settings"; settings: WorkspaceSettings }
  | { command: "set_numbers"; numbers: [Id, string | null][] }
  | { command: "batch"; commands: Command[] };

export type EngineEvent = { at: number } & (
  | { kind: "triggered" | "skipped" | "action_completed" | "stopped" | "paused" | "resumed" | "unloaded" | "devamped"; cue: Id }
  | { kind: "loaded"; cue: Id; time: number }
  | { kind: "action_started"; cue: Id; armed: boolean }
  | { kind: "panicking"; cue: Id; fade: number }
  | { kind: "playhead_moved"; list: Id; cue: Id | null }
  | { kind: "fading_out"; cue: Id; fade: number }
  | { kind: "ducked"; cue: Id; by_db: number; fade: number }
  | { kind: "unducked"; cue: Id; fade: number }
);

/** Someone connected to the show, and the cue they have open for editing. */
export interface Peer {
  id: number;
  name: string;
  role: "view" | "control" | "edit";
  editing?: Id;
}

export type ServerMessage =
  | { type: "snapshot"; snapshot: Snapshot }
  | { type: "status"; status: Status }
  | { type: "events"; events: EngineEvent[] }
  | ({ type: "meters" } & MeterLevels)
  | { type: "audio"; audio: AudioStatus }
  | { type: "notice"; notice: Notice }
  | { type: "dmx"; levels: DmxLevel[] }
  | { type: "midi_in"; event: MidiEvent }
  | ({ type: "timecode" } & TimecodeIn)
  | ({ type: "stage" } & StageState)
  | { type: "presence"; you: number; peers: Peer[]; locked: string | null }
  | { type: "result"; id: number; error?: string };
