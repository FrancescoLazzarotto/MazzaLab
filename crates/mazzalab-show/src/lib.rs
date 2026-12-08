//! mazzalab-show
//!
//! The show controller sits between front ends (web UI, OSC, CLI) and the
//! engine. It owns the [`Engine`], tracks the current cue list and the
//! selection, applies edits with undo/redo, and produces serializable
//! [`Snapshot`]s (structure) and [`Status`]es (live playback state) for
//! clients. Like the engine, it performs no I/O.

mod osc;
pub mod preflight;
mod record;
mod scripts;

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::time::Duration;

use mazzalab_core::{
    ActionLength, Container, Cue, CueId, CueKind, CueList, Workspace, WorkspaceSettings,
};
use mazzalab_engine::{Engine, EngineError, Event, RunPhase};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use osc::{OscOutcome, SessionRequest};
pub use record::{Entry, Header, Input, RECORD_FORMAT, ReplayError, replay};
pub use scripts::{ScriptMessage, ScriptMessageKind};

/// Maximum number of undo steps kept in memory.
const UNDO_LIMIT: usize = 200;

/// Everything a client can ask the show to do. Serialized as
/// `{"command": "go", ...}` on the client API.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    /// GO on a list (the current list by default).
    Go {
        #[serde(default)]
        list: Option<CueId>,
    },
    Start {
        cue: CueId,
    },
    Stop {
        cue: CueId,
    },
    Pause {
        cue: CueId,
    },
    /// Fades a running sound or video out and stops it, over `duration`
    /// seconds (the show's panic fade when absent). Nothing in the show
    /// changes.
    FadeOut {
        cue: CueId,
        #[serde(default)]
        duration: Option<f64>,
    },
    Resume {
        cue: CueId,
    },
    /// Loads a cue to a time in seconds, counted from the start of its
    /// pre-wait: its next start picks up from there.
    Load {
        cue: CueId,
        #[serde(default)]
        time: f64,
    },
    StopAll,
    PauseAll,
    ResumeAll,
    Panic,
    Reset,
    /// Sets a playhead. Without `list`, the list containing `cue` (or the
    /// current list when `cue` is `None`).
    SetPlayhead {
        #[serde(default)]
        list: Option<CueId>,
        cue: Option<CueId>,
    },
    PlayheadNext {
        #[serde(default)]
        list: Option<CueId>,
    },
    PlayheadPrevious {
        #[serde(default)]
        list: Option<CueId>,
    },
    Select {
        cue: Option<CueId>,
    },
    SetCurrentList {
        list: CueId,
    },
    /// Replaces a cue's properties. A group keeps its current children;
    /// children are changed with insert, move and delete.
    UpdateCue {
        cue: Cue,
    },
    InsertCue {
        container: Container,
        /// Position in the container; appended when absent.
        #[serde(default)]
        index: Option<usize>,
        cue: Cue,
    },
    DeleteCue {
        cue: CueId,
    },
    /// Moves a cue. `index` is the position in the target container after
    /// the cue has been taken out of its old place.
    MoveCue {
        cue: CueId,
        container: Container,
        #[serde(default)]
        index: Option<usize>,
    },
    AddCueList {
        name: String,
        /// Whether the new list is a cart.
        #[serde(default)]
        cart: bool,
    },
    RenameCueList {
        list: CueId,
        name: String,
    },
    DeleteCueList {
        list: CueId,
    },
    RenameWorkspace {
        name: String,
    },
    UpdateSettings {
        settings: WorkspaceSettings,
    },
    /// Sets (or clears, with `None`) the numbers of several cues at once, so
    /// that renumbering never trips over the numbers it is about to replace.
    SetNumbers {
        numbers: Vec<(CueId, Option<String>)>,
    },
    /// Several edits applied as one: either all of them succeed, as a single
    /// undo step, or the show is left untouched. Only editing commands are
    /// allowed inside.
    Batch {
        commands: Vec<Command>,
    },
    Undo,
    Redo,
}

#[derive(Debug, Clone, PartialEq, Error)]
pub enum ShowError {
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error("unknown cue {0}")]
    UnknownCue(CueId),
    #[error("unknown cue list {0}")]
    UnknownCueList(CueId),
    #[error("cue {0} is not a group")]
    NotAGroup(CueId),
    #[error("a cue cannot be moved into itself or one of its children")]
    InvalidMove,
    #[error("cue id {0} is already used")]
    DuplicateId(CueId),
    #[error("cue number {0:?} is already used")]
    DuplicateNumber(String),
    #[error("a workspace needs at least one cue list")]
    LastCueList,
    #[error("nothing to undo")]
    NothingToUndo,
    #[error("nothing to redo")]
    NothingToRedo,
    #[error("cue {0} is locked")]
    Locked(CueId),
    #[error("only editing commands can be batched")]
    NotAnEdit,
    #[error("{0}")]
    Invalid(String),
}

/// The structure of the show, sent to clients when it changes.
#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    /// Increments on every structural change.
    pub revision: u64,
    pub dirty: bool,
    /// The unsaved changes come from an autosave of an earlier session.
    pub recovered: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub current_list: CueId,
    pub selection: Option<CueId>,
    pub workspace: Workspace,
}

/// Live playback state, sent to clients continuously while cues run.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    /// Engine time in seconds.
    pub now: f64,
    pub panicking: bool,
    pub playheads: Vec<Playhead>,
    pub running: Vec<RunningCue>,
    /// Cues loaded to a time, which they will start from.
    pub loaded: Vec<LoadedCue>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LoadedCue {
    pub cue: CueId,
    /// Seconds from the start of the cue's pre-wait.
    pub time: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Playhead {
    pub list: CueId,
    pub cue: Option<CueId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    PreWait,
    Action,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunningCue {
    pub cue: CueId,
    pub phase: Phase,
    /// Seconds spent in the current phase.
    pub elapsed: f64,
    /// Length of the current phase in seconds, when known.
    pub length: Option<f64>,
    pub paused: bool,
}

#[derive(Debug)]
pub struct Show {
    engine: Engine,
    current_list: CueId,
    selection: Option<CueId>,
    undo: Vec<Workspace>,
    redo: Vec<Workspace>,
    revision: u64,
    dirty: bool,
    recovered: bool,
    /// Where inputs are recorded, if anywhere.
    recorder: Option<record::Recorder>,
    record_error: Option<String>,
    /// Above zero while an input is being carried out, so what it sets off
    /// is not recorded as an input of its own.
    nesting: u32,
    /// Script cues: how much of the engine's pending events was looked at,
    /// and what the scripts said.
    scripts: scripts::Scripts,
    /// Cues changed for the run only (`/live`): what they were is kept so
    /// the saved show does not have them.
    live: Option<Live>,
}

/// The cues a run has changed without editing the show.
#[derive(Debug)]
struct Live {
    /// The show as it was when each of them was first changed; only the
    /// cues in `cues` are taken from it.
    base: Workspace,
    cues: BTreeSet<CueId>,
}

impl Show {
    pub fn new(mut workspace: Workspace) -> Self {
        if workspace.cue_lists.is_empty() {
            workspace.cue_lists.push(CueList::new("Main Cue List"));
        }
        let current_list = workspace.cue_lists[0].id;
        Self {
            engine: Engine::new(workspace),
            current_list,
            selection: None,
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            dirty: false,
            recovered: false,
            recorder: None,
            record_error: None,
            nesting: 0,
            scripts: scripts::Scripts::default(),
            live: None,
        }
    }

    /// A show whose state was recovered from an autosave: it has changes
    /// that are not in its file, although nothing was edited yet.
    pub fn recovered(workspace: Workspace) -> Self {
        Self {
            dirty: true,
            recovered: true,
            ..Self::new(workspace)
        }
    }

    pub fn workspace(&self) -> &Workspace {
        self.engine.workspace()
    }

    /// The show as it goes in a file: without what `/live` messages changed
    /// for the run.
    pub fn saved_workspace(&self) -> Cow<'_, Workspace> {
        let Some(live) = &self.live else {
            return Cow::Borrowed(self.workspace());
        };
        let mut saved = self.workspace().clone();
        for id in &live.cues {
            if let Some(original) = live.base.find_cue(*id) {
                let _ = update_cue(&mut saved, original.clone());
            }
        }
        Cow::Owned(saved)
    }

    /// Whether `/live` messages have changed cues that the saved show does
    /// not have.
    pub fn has_live_changes(&self) -> bool {
        self.live.is_some()
    }

    /// Changes cues for the run only. This is not an edit: it is not undone,
    /// it does not make the show unsaved, and the saved show keeps the
    /// cues as they were. Editing one of these cues afterwards makes the
    /// change part of the show.
    pub fn edit_live(&mut self, cues: Vec<Cue>) -> Result<(), ShowError> {
        for cue in &cues {
            if self.workspace().find_cue(cue.id).is_none() {
                return Err(ShowError::UnknownCue(cue.id));
            }
        }
        let current = self.workspace().clone();
        let before = current.clone();
        let result = self.engine.edit_workspace(|workspace| {
            for cue in &cues {
                update_cue(workspace, cue.clone()).inspect_err(|_| *workspace = before.clone())?;
            }
            Ok::<(), ShowError>(())
        });
        result?;
        let live = self.live.get_or_insert_with(|| Live {
            base: current.clone(),
            cues: BTreeSet::new(),
        });
        for cue in &cues {
            if live.cues.insert(cue.id)
                && let Some(original) = current.find_cue(cue.id)
            {
                // From here on this is the cue the saved show has.
                let _ = update_cue(&mut live.base, original.clone());
            }
        }
        self.revision += 1;
        Ok(())
    }

    /// Takes cues that an edit has changed out of what `/live` changed:
    /// the edit made them part of the show.
    fn forget_live_of_edited(&mut self, before: &Workspace) {
        let Some(live) = &mut self.live else {
            return;
        };
        let workspace = self.engine.workspace();
        live.cues
            .retain(|id| before.find_cue(*id) == workspace.find_cue(*id));
        if live.cues.is_empty() {
            self.live = None;
        }
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn current_list(&self) -> CueId {
        self.current_list
    }

    pub fn selection(&self) -> Option<CueId> {
        self.selection
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether there are edits since the last save.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn mark_saved(&mut self) {
        if self.dirty {
            self.dirty = false;
            self.recovered = false;
            self.revision += 1;
        }
    }

    pub fn now(&self) -> Duration {
        self.engine.now()
    }

    pub fn advance_to(&mut self, now: Duration) {
        self.engine.advance_to(now);
        self.run_scripts();
    }

    pub fn next_deadline(&self) -> Option<Duration> {
        self.engine.next_deadline()
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        self.run_scripts();
        self.scripts.drained();
        self.engine.take_events()
    }

    /// Forwards a media backend's "this open-ended action has ended".
    pub fn action_finished(&mut self, cue: CueId) -> Result<bool, ShowError> {
        self.log(|| record::Input::ActionFinished { cue });
        let result = self.engine.action_finished(cue);
        self.run_scripts();
        Ok(result?)
    }

    pub fn execute(&mut self, command: Command) -> Result<(), ShowError> {
        self.log(|| record::Input::Command {
            command: Box::new(command.clone()),
        });
        let result = self.nested(|show| show.carry_out(command));
        self.run_scripts();
        result
    }

    fn carry_out(&mut self, command: Command) -> Result<(), ShowError> {
        match command {
            Command::Go { list } => {
                let list = list.unwrap_or(self.current_list);
                self.engine.go(list)?;
            }
            Command::Start { cue } => self.engine.start(cue)?,
            Command::Stop { cue } => self.engine.stop(cue)?,
            Command::Pause { cue } => self.engine.pause(cue)?,
            Command::FadeOut { cue, duration } => {
                let fade = match duration {
                    Some(seconds) => Duration::try_from_secs_f64(seconds)
                        .map_err(|_| ShowError::Invalid(format!("{seconds} is not a time")))?,
                    None => self.engine.workspace().settings.panic_duration,
                };
                self.engine.fade_out(cue, fade)?;
            }
            Command::Resume { cue } => self.engine.resume(cue)?,
            Command::Load { cue, time } => {
                let time = Duration::try_from_secs_f64(time)
                    .map_err(|_| ShowError::Invalid(format!("{time} is not a time")))?;
                self.engine.load(cue, time)?;
            }
            Command::StopAll => self.engine.stop_all(),
            Command::PauseAll => self.engine.pause_all(),
            Command::ResumeAll => self.engine.resume_all(),
            Command::Panic => self.engine.panic(),
            Command::Reset => self.engine.reset(),
            Command::SetPlayhead { list, cue } => {
                let list = match (list, cue) {
                    (Some(list), _) => list,
                    (None, Some(cue)) => self.list_of(cue)?,
                    (None, None) => self.current_list,
                };
                self.engine.set_playhead(list, cue)?;
            }
            Command::PlayheadNext { list } => {
                self.engine
                    .playhead_next(list.unwrap_or(self.current_list))?;
            }
            Command::PlayheadPrevious { list } => {
                self.engine
                    .playhead_previous(list.unwrap_or(self.current_list))?;
            }
            Command::Select { cue } => {
                if let Some(cue) = cue {
                    self.list_of(cue)?;
                }
                self.selection = cue;
            }
            Command::SetCurrentList { list } => {
                if self.workspace().cue_list(list).is_none() {
                    return Err(ShowError::UnknownCueList(list));
                }
                self.current_list = list;
            }
            Command::Batch { commands } => self.edit(|workspace| {
                commands
                    .into_iter()
                    .try_for_each(|command| apply_edit(workspace, command))
            })?,
            edit @ (Command::UpdateCue { .. }
            | Command::InsertCue { .. }
            | Command::DeleteCue { .. }
            | Command::MoveCue { .. }
            | Command::AddCueList { .. }
            | Command::RenameCueList { .. }
            | Command::DeleteCueList { .. }
            | Command::RenameWorkspace { .. }
            | Command::UpdateSettings { .. }
            | Command::SetNumbers { .. }) => self.edit(|workspace| apply_edit(workspace, edit))?,
            Command::Undo => {
                let previous = self.undo.pop().ok_or(ShowError::NothingToUndo)?;
                let current = self.replace_workspace(previous);
                self.redo.push(current);
            }
            Command::Redo => {
                let next = self.redo.pop().ok_or(ShowError::NothingToRedo)?;
                let current = self.replace_workspace(next);
                self.undo.push(current);
            }
        }
        Ok(())
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            revision: self.revision,
            dirty: self.dirty,
            recovered: self.recovered,
            can_undo: !self.undo.is_empty(),
            can_redo: !self.redo.is_empty(),
            current_list: self.current_list,
            selection: self.selection,
            workspace: self.workspace().clone(),
        }
    }

    pub fn status(&self) -> Status {
        let playheads = self
            .workspace()
            .cue_lists
            .iter()
            .map(|list| Playhead {
                list: list.id,
                cue: self.engine.playhead(list.id),
            })
            .collect();
        let running = self
            .engine
            .running_cues()
            .filter_map(|cue| {
                let info = self.engine.run_info(cue)?;
                let definition = self.workspace().find_cue(cue)?;
                let (phase, length) = match info.phase {
                    RunPhase::PreWait => (Phase::PreWait, Some(definition.pre_wait)),
                    RunPhase::Action => (
                        Phase::Action,
                        match definition.kind.action_length() {
                            ActionLength::Fixed(length) => Some(length),
                            _ => None,
                        },
                    ),
                };
                Some(RunningCue {
                    cue,
                    phase,
                    elapsed: info.elapsed.as_secs_f64(),
                    length: length.map(|length| length.as_secs_f64()),
                    paused: info.paused,
                })
            })
            .collect();
        Status {
            now: self.engine.now().as_secs_f64(),
            panicking: self.engine.is_panicking(),
            playheads,
            running,
            loaded: self
                .engine
                .loaded_cues()
                .map(|(cue, time)| LoadedCue {
                    cue,
                    time: time.as_secs_f64(),
                })
                .collect(),
        }
    }

    /// Records what the media layer found out about an audio cue's file.
    /// This is not an edit: it leaves undo history and the saved state alone.
    /// Returns whether anything changed.
    pub fn set_media_info(
        &mut self,
        cue: CueId,
        duration: Option<Duration>,
        channels: Option<u8>,
    ) -> bool {
        self.log(|| record::Input::MediaInfo {
            cue,
            duration: duration.and_then(|duration| u64::try_from(duration.as_nanos()).ok()),
            channels,
        });
        let changed = self.engine.edit_workspace(|workspace| {
            match workspace.find_cue_mut(cue).map(|cue| &mut cue.kind) {
                Some(CueKind::Audio(audio)) => {
                    let duration = duration.or(audio.media_duration);
                    let changed =
                        audio.media_duration != duration || audio.media_channels != channels;
                    audio.media_duration = duration;
                    audio.media_channels = channels;
                    changed
                }
                // A MIDI file has no channels to count: only its length.
                Some(CueKind::MidiFile(midi)) => {
                    let duration = duration.or(midi.media_duration);
                    let changed = midi.media_duration != duration;
                    midi.media_duration = duration;
                    changed
                }
                _ => false,
            }
        });
        if changed {
            self.revision += 1;
        }
        changed
    }

    /// Records the measured loudness of an audio cue's file, in LUFS. Like
    /// [`set_media_info`](Self::set_media_info), not an edit. Returns
    /// whether anything changed.
    pub fn set_media_loudness(&mut self, cue: CueId, lufs: f64) -> bool {
        self.log(|| record::Input::MediaLoudness { cue, lufs });
        let changed = self.engine.edit_workspace(|workspace| {
            let Some(CueKind::Audio(audio)) = workspace.find_cue_mut(cue).map(|cue| &mut cue.kind)
            else {
                return false;
            };
            let changed = audio.media_lufs != Some(lufs);
            audio.media_lufs = Some(lufs);
            changed
        });
        if changed {
            self.revision += 1;
        }
        changed
    }

    /// Forgets the measured loudness of an audio cue's file, because the
    /// file changed. Like [`set_media_loudness`](Self::set_media_loudness),
    /// not an edit.
    pub fn forget_media_loudness(&mut self, cue: CueId) {
        let changed = self.engine.edit_workspace(|workspace| {
            let Some(CueKind::Audio(audio)) = workspace.find_cue_mut(cue).map(|cue| &mut cue.kind)
            else {
                return false;
            };
            audio.media_lufs.take().is_some()
        });
        if changed {
            self.revision += 1;
        }
    }

    /// Rewrites the workspace, and every version undo and redo would bring
    /// back, the same way: for media paths that must start from another
    /// folder once the show is saved somewhere else. This is not an edit:
    /// it leaves undo history and the saved state alone.
    pub fn rewrite_all(&mut self, rewrite: impl Fn(&mut Workspace)) {
        self.engine.edit_workspace(&rewrite);
        for workspace in self
            .undo
            .iter_mut()
            .chain(self.redo.iter_mut())
            .chain(self.live.iter_mut().map(|live| &mut live.base))
        {
            rewrite(workspace);
        }
        self.revision += 1;
    }

    fn list_of(&self, cue: CueId) -> Result<CueId, ShowError> {
        self.workspace()
            .list_of(cue)
            .map(|list| list.id)
            .ok_or(ShowError::UnknownCue(cue))
    }

    /// Applies an undoable edit. A failed edit leaves the workspace as it was.
    fn edit<R>(
        &mut self,
        edit: impl FnOnce(&mut Workspace) -> Result<R, ShowError>,
    ) -> Result<R, ShowError> {
        let before = self.workspace().clone();
        let result = self.engine.edit_workspace(|workspace| {
            let result = edit(workspace);
            if result.is_err() {
                *workspace = before.clone();
            }
            result
        });
        if result.is_ok() {
            self.forget_live_of_edited(&before);
            self.undo.push(before);
            if self.undo.len() > UNDO_LIMIT {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.changed();
        }
        result
    }

    fn replace_workspace(&mut self, workspace: Workspace) -> Workspace {
        // Undo and redo go by what was edited, which a live change was not.
        self.live = None;
        let current = self
            .engine
            .edit_workspace(|current| std::mem::replace(current, workspace));
        self.changed();
        current
    }

    fn changed(&mut self) {
        self.revision += 1;
        self.dirty = true;
        let workspace = self.engine.workspace();
        if workspace.cue_list(self.current_list).is_none() {
            self.current_list = workspace.cue_lists[0].id;
        }
        if self
            .selection
            .is_some_and(|cue| workspace.find_cue(cue).is_none())
        {
            self.selection = None;
        }
    }
}

/// Applies one editing command to the workspace.
fn apply_edit(workspace: &mut Workspace, command: Command) -> Result<(), ShowError> {
    match command {
        Command::UpdateCue { cue } => {
            // A locked cue is unlocked by an update that says so, and only by it.
            if cue.locked {
                refuse_if_locked(workspace, cue.id)?;
            }
            update_cue(workspace, cue)
        }
        Command::InsertCue {
            container,
            index,
            cue,
        } => {
            if let Container::Group(group) = container {
                refuse_if_locked(workspace, group)?;
            }
            insert_cue(workspace, container, index, cue)
        }
        Command::DeleteCue { cue } => {
            refuse_if_locked_within(workspace, cue)?;
            refuse_if_in_locked_group(workspace, cue)?;
            workspace
                .remove_cue(cue)
                .map(drop)
                .ok_or(ShowError::UnknownCue(cue))
        }
        Command::MoveCue {
            cue,
            container,
            index,
        } => {
            refuse_if_locked(workspace, cue)?;
            refuse_if_in_locked_group(workspace, cue)?;
            if let Container::Group(group) = container {
                refuse_if_locked(workspace, group)?;
            }
            move_cue(workspace, cue, container, index)
        }
        Command::AddCueList { name, cart } => {
            workspace.cue_lists.push(CueList::new(name).with_cart(cart));
            Ok(())
        }
        Command::RenameCueList { list, name } => workspace
            .cue_list_mut(list)
            .map(|cue_list| cue_list.name = name)
            .ok_or(ShowError::UnknownCueList(list)),
        Command::DeleteCueList { list } => {
            if workspace.cue_list(list).is_none() {
                return Err(ShowError::UnknownCueList(list));
            }
            if workspace.cue_lists.len() == 1 {
                return Err(ShowError::LastCueList);
            }
            workspace.cue_lists.retain(|cue_list| cue_list.id != list);
            Ok(())
        }
        Command::RenameWorkspace { name } => {
            workspace.name = name;
            Ok(())
        }
        Command::UpdateSettings { settings } => {
            workspace.settings = settings;
            Ok(())
        }
        Command::SetNumbers { numbers } => set_numbers(workspace, numbers),
        Command::Batch { commands } => commands
            .into_iter()
            .try_for_each(|command| apply_edit(workspace, command)),
        _ => Err(ShowError::NotAnEdit),
    }
}

/// An error if the cue is locked (an unknown cue is left to the command).
fn refuse_if_locked(workspace: &Workspace, cue: CueId) -> Result<(), ShowError> {
    match workspace.find_cue(cue) {
        Some(found) if found.locked => Err(ShowError::Locked(cue)),
        _ => Ok(()),
    }
}

/// An error if the cue stands inside a locked group, whose cues are then
/// neither taken out nor moved about.
fn refuse_if_in_locked_group(workspace: &Workspace, cue: CueId) -> Result<(), ShowError> {
    fn holds(group: &Cue, cue: CueId) -> bool {
        group
            .children()
            .iter()
            .any(|child| child.id == cue || holds(child, cue))
    }
    match workspace
        .cues()
        .find(|group| group.locked && holds(group, cue))
    {
        Some(group) => Err(ShowError::Locked(group.id)),
        None => Ok(()),
    }
}

/// An error if the cue, or any cue inside it, is locked.
fn refuse_if_locked_within(workspace: &Workspace, cue: CueId) -> Result<(), ShowError> {
    fn first_locked(cue: &Cue) -> Option<CueId> {
        if cue.locked {
            return Some(cue.id);
        }
        cue.children().iter().find_map(first_locked)
    }
    match workspace.find_cue(cue).and_then(first_locked) {
        Some(locked) => Err(ShowError::Locked(locked)),
        None => Ok(()),
    }
}

fn set_numbers(
    workspace: &mut Workspace,
    numbers: Vec<(CueId, Option<String>)>,
) -> Result<(), ShowError> {
    for (cue, _) in &numbers {
        refuse_if_locked(workspace, *cue)?;
    }
    // Clear first, so a cue can take the number another one is giving up.
    for (cue, _) in &numbers {
        workspace
            .find_cue_mut(*cue)
            .ok_or(ShowError::UnknownCue(*cue))?
            .number = None;
    }
    for (cue, number) in numbers {
        let number = number.filter(|number| !number.is_empty());
        if let Some(number) = &number
            && workspace.find_by_number(number).is_some()
        {
            return Err(ShowError::DuplicateNumber(number.clone()));
        }
        if let Some(target) = workspace.find_cue_mut(cue) {
            target.number = number;
        }
    }
    Ok(())
}

fn update_cue(workspace: &mut Workspace, mut cue: Cue) -> Result<(), ShowError> {
    if let Some(number) = &cue.number
        && workspace
            .cues()
            .any(|other| other.id != cue.id && other.number.as_ref() == Some(number))
    {
        return Err(ShowError::DuplicateNumber(number.clone()));
    }
    let existing = workspace
        .find_cue_mut(cue.id)
        .ok_or(ShowError::UnknownCue(cue.id))?;
    if let (Some(children), Some(old)) = (cue.children_mut(), existing.children_mut()) {
        *children = std::mem::take(old);
    }
    *existing = cue;
    Ok(())
}

fn insert_cue(
    workspace: &mut Workspace,
    container: Container,
    index: Option<usize>,
    cue: Cue,
) -> Result<(), ShowError> {
    let mut ids = Vec::new();
    collect_ids(&cue, &mut ids);
    if let Some(id) = ids
        .iter()
        .find(|id| workspace.find_cue(**id).is_some() || workspace.cue_list(**id).is_some())
    {
        return Err(ShowError::DuplicateId(*id));
    }
    let mut numbers = Vec::new();
    collect_numbers(&cue, &mut numbers);
    if let Some(number) = numbers
        .iter()
        .find(|number| workspace.find_by_number(number).is_some())
    {
        return Err(ShowError::DuplicateNumber((*number).clone()));
    }
    workspace
        .insert_cue(container, index, cue)
        .map_err(|_| container_error(workspace, container))
}

fn move_cue(
    workspace: &mut Workspace,
    cue: CueId,
    container: Container,
    index: Option<usize>,
) -> Result<(), ShowError> {
    let (_, _, removed) = workspace
        .remove_cue(cue)
        .ok_or(ShowError::UnknownCue(cue))?;
    let mut ids = Vec::new();
    collect_ids(&removed, &mut ids);
    if matches!(container, Container::Group(group) if ids.contains(&group)) {
        return Err(ShowError::InvalidMove);
    }
    workspace
        .insert_cue(container, index, removed)
        .map_err(|_| container_error(workspace, container))
}

fn container_error(workspace: &Workspace, container: Container) -> ShowError {
    match container {
        Container::List(list) => ShowError::UnknownCueList(list),
        Container::Group(cue) if workspace.find_cue(cue).is_some() => ShowError::NotAGroup(cue),
        Container::Group(cue) => ShowError::UnknownCue(cue),
    }
}

fn collect_ids(cue: &Cue, out: &mut Vec<CueId>) {
    out.push(cue.id);
    for child in cue.children() {
        collect_ids(child, out);
    }
}

fn collect_numbers<'a>(cue: &'a Cue, out: &mut Vec<&'a String>) {
    out.extend(cue.number.as_ref());
    for child in cue.children() {
        collect_numbers(child, out);
    }
}

/// Whether a cue kind's duration can be edited directly.
pub(crate) fn duration_mut(kind: &mut CueKind) -> Option<&mut Duration> {
    match kind {
        CueKind::Wait(cue) => Some(&mut cue.duration),
        CueKind::Fade(cue) => Some(&mut cue.duration),
        CueKind::Light(cue) => Some(&mut cue.duration),
        CueKind::Network(cue) => Some(&mut cue.duration),
        _ => None,
    }
}
