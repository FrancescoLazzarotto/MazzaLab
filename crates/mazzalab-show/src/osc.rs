//! Executes parsed OSC requests (QLab-compatible addresses) on a [`Show`].

use std::time::Duration;

use mazzalab_core::{ActionLength, ContinueMode, Cue, CueColor, CueId, CueKind};
use mazzalab_engine::RunPhase;
use mazzalab_osc::{Arg, Command as Osc, CueMethod, CueSelector, PropertyOp, ReplyStatus, Request};
use serde_json::{Value, json};

use crate::{Command, Show, ShowError, duration_mut};

/// Per-connection requests the server handles itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionRequest {
    Updates(bool),
    AlwaysReply(bool),
    /// Replies to this client's UDP messages go to this port from now on.
    UdpReplyPort(u16),
    Connect {
        passcode: Option<String>,
    },
    Disconnect,
    Thump,
}

/// The result of an OSC request.
#[derive(Debug, Clone, PartialEq)]
pub struct OscOutcome {
    pub status: ReplyStatus,
    pub data: Option<Value>,
    /// The request asked for information: a reply is always sent. Pure
    /// actions are only answered when the client asked for all replies.
    pub is_query: bool,
    pub session: Option<SessionRequest>,
    /// The request was `preview`: the cue to play by itself on the audition
    /// output, which belongs to the server and not to the show.
    pub audition: Option<CueId>,
    /// The request was `save`: the show's file belongs to the server.
    pub save: bool,
}

impl OscOutcome {
    fn ok() -> Self {
        Self {
            status: ReplyStatus::Ok,
            data: None,
            is_query: false,
            session: None,
            audition: None,
            save: false,
        }
    }

    fn data(data: Value) -> Self {
        Self {
            data: Some(data),
            is_query: true,
            ..Self::ok()
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            status: ReplyStatus::Error,
            data: Some(Value::String(message.into())),
            ..Self::ok()
        }
    }

    fn session(request: SessionRequest) -> Self {
        Self {
            session: Some(request),
            ..Self::ok()
        }
    }
}

impl From<Result<(), ShowError>> for OscOutcome {
    fn from(result: Result<(), ShowError>) -> Self {
        match result {
            Ok(()) => Self::ok(),
            Err(error) => Self::error(error.to_string()),
        }
    }
}

impl Show {
    /// Starts every cue whose OSC trigger matches `address`, a message's
    /// address as it arrived. Returns how many it started: a disarmed or
    /// otherwise unstartable cue does not count.
    pub fn osc_trigger(&mut self, address: &str) -> usize {
        let starts = self.osc_listeners(address);
        if starts.is_empty() {
            // Most messages start nothing; they need no place in the record.
            return 0;
        }
        self.log(|| crate::Input::OscTrigger {
            address: address.to_owned(),
        });
        let started = self.nested(|show| {
            starts
                .into_iter()
                .filter(|&cue| show.execute(Command::Start { cue }).is_ok())
                .count()
        });
        self.run_scripts();
        started
    }

    /// The cues that start when the show opens, in the order of the show.
    pub fn open_cues(&self) -> Vec<CueId> {
        self.workspace()
            .cues()
            .filter(|cue| cue.triggers.on_open)
            .map(|cue| cue.id)
            .collect()
    }

    /// The cues that start when the server closes in good order.
    pub fn close_cues(&self) -> Vec<CueId> {
        self.workspace()
            .cues()
            .filter(|cue| cue.triggers.on_close)
            .map(|cue| cue.id)
            .collect()
    }

    /// The cues whose OSC trigger matches `address`.
    fn osc_listeners(&self, address: &str) -> Vec<CueId> {
        self.workspace()
            .cues()
            .filter(|cue| {
                cue.triggers
                    .osc
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|pattern| !pattern.is_empty() && osc_match(pattern, address))
            })
            .map(|cue| cue.id)
            .collect()
    }

    /// Handles one OSC request. Returns `None` when the request is
    /// addressed to a different workspace.
    pub fn handle_osc(&mut self, request: &Request) -> Option<OscOutcome> {
        self.log(|| crate::Input::Osc {
            request: request.clone(),
        });
        let outcome = self.nested(|show| show.answer_osc(request));
        self.run_scripts();
        outcome
    }

    pub(crate) fn answer_osc(&mut self, request: &Request) -> Option<OscOutcome> {
        if let Some(target) = &request.workspace {
            let workspace = self.workspace();
            let matches =
                target.eq_ignore_ascii_case(&workspace.id.to_string()) || *target == workspace.name;
            if !matches {
                return None;
            }
        }
        let list = self.current_list();
        Some(match &request.command {
            Osc::Go { cue: None } => self.execute(Command::Go { list: None }).into(),
            Osc::Go { cue: Some(number) } => match self.workspace().find_by_number(number) {
                Some(cue) => {
                    let cue = cue.id;
                    self.execute(Command::SetPlayhead {
                        list: None,
                        cue: Some(cue),
                    })
                    .and_then(|()| {
                        let list = self.list_of(cue)?;
                        self.execute(Command::Go { list: Some(list) })
                    })
                    .into()
                }
                None => OscOutcome::error(format!("no cue numbered {number:?}")),
            },
            Osc::Stop | Osc::HardStop => self.execute(Command::StopAll).into(),
            Osc::Pause => self.execute(Command::PauseAll).into(),
            Osc::Resume => self.execute(Command::ResumeAll).into(),
            Osc::Panic => self.execute(Command::Panic).into(),
            Osc::Reset => self.execute(Command::Reset).into(),
            Osc::PlayheadNext => self.execute(Command::PlayheadNext { list: None }).into(),
            Osc::PlayheadPrevious => self
                .execute(Command::PlayheadPrevious { list: None })
                .into(),
            Osc::PlayheadNextSequence => self
                .engine
                .playhead_next_sequence(list)
                .map_err(ShowError::from)
                .into(),
            Osc::PlayheadPreviousSequence => self
                .engine
                .playhead_previous_sequence(list)
                .map_err(ShowError::from)
                .into(),
            Osc::Playhead(selector) => match self.resolve(selector).first() {
                Some(&cue) => self
                    .execute(Command::SetPlayhead {
                        list: None,
                        cue: Some(cue),
                    })
                    .into(),
                None => OscOutcome::error("no matching cue"),
            },
            Osc::SelectNext => self.step_selection(1),
            Osc::SelectPrevious => self.step_selection(-1),
            Osc::Select(selector) => match self.resolve(selector).first() {
                Some(&cue) => self.execute(Command::Select { cue: Some(cue) }).into(),
                None => OscOutcome::error("no matching cue"),
            },
            Osc::Cue { cue, method } => self.cue_method(cue, method),
            Osc::Updates(on) => OscOutcome::session(SessionRequest::Updates(*on)),
            Osc::AlwaysReply(on) => OscOutcome::session(SessionRequest::AlwaysReply(*on)),
            Osc::UdpReplyPort(port) => OscOutcome::session(SessionRequest::UdpReplyPort(*port)),
            Osc::Connect { passcode } => OscOutcome::session(SessionRequest::Connect {
                passcode: passcode.clone(),
            }),
            Osc::Disconnect => OscOutcome::session(SessionRequest::Disconnect),
            Osc::Undo => self.execute(Command::Undo).into(),
            Osc::Redo => self.execute(Command::Redo).into(),
            Osc::Save => OscOutcome {
                save: true,
                ..OscOutcome::ok()
            },
            Osc::New { kind } => self.new_cue(kind),
            Osc::Delete(selector) => {
                let cues = self.resolve(selector);
                if cues.is_empty() {
                    return Some(OscOutcome::error("no matching cue"));
                }
                self.execute(Command::Batch {
                    commands: cues
                        .into_iter()
                        .map(|cue| Command::DeleteCue { cue })
                        .collect(),
                })
                .into()
            }
            Osc::Thump => OscOutcome {
                data: Some(json!("thump")),
                ..OscOutcome::session(SessionRequest::Thump)
            },
            Osc::Version => {
                OscOutcome::data(json!(concat!("MazzaLab ", env!("CARGO_PKG_VERSION"))))
            }
            Osc::Workspaces => {
                let workspace = self.workspace();
                OscOutcome::data(json!([{
                    "uniqueID": workspace.id.to_string(),
                    "displayName": workspace.name,
                    "hasPasscode": false,
                    "version": env!("CARGO_PKG_VERSION"),
                }]))
            }
            Osc::CueLists => OscOutcome::data(self.cue_lists_json()),
        })
    }

    /// Cues matched by a selector, in workspace order.
    fn resolve(&self, selector: &CueSelector) -> Vec<CueId> {
        let workspace = self.workspace();
        match selector {
            CueSelector::Number(pattern) => workspace
                .cues()
                .filter(|cue| {
                    cue.number
                        .as_deref()
                        .is_some_and(|number| osc_match(pattern, number))
                })
                .map(|cue| cue.id)
                .collect(),
            CueSelector::Id(id) => workspace
                .cues()
                .filter(|cue| id.eq_ignore_ascii_case(&cue.id.to_string()))
                .map(|cue| cue.id)
                .collect(),
            CueSelector::Selected => self.selection().into_iter().collect(),
            CueSelector::Active => self.engine.running_cues().collect(),
            CueSelector::Playhead => self
                .engine
                .playhead(self.current_list())
                .into_iter()
                .collect(),
        }
    }

    /// `/new {type}`: a cue of the type, after the selected cue in its
    /// container, or at the end of the current list; it becomes the
    /// selection. Replies with its id.
    fn new_cue(&mut self, kind: &str) -> OscOutcome {
        let Some(kind) = CueKind::from_type_name(kind) else {
            return OscOutcome::error(format!("unknown cue type {kind:?}"));
        };
        let (container, index) = match self
            .selection()
            .and_then(|selected| self.workspace().locate(selected))
        {
            Some((container, index)) => (container, Some(index + 1)),
            None => (mazzalab_core::Container::List(self.current_list()), None),
        };
        let cue = Cue::new(kind);
        let id = cue.id;
        match self.execute(Command::InsertCue {
            container,
            index,
            cue,
        }) {
            Ok(_) => {
                let _ = self.execute(Command::Select { cue: Some(id) });
                OscOutcome::data(json!(id.to_string()))
            }
            Err(error) => OscOutcome::error(error.to_string()),
        }
    }

    fn step_selection(&mut self, step: isize) -> OscOutcome {
        let Some(list) = self.workspace().cue_list(self.current_list()) else {
            return OscOutcome::error("no current cue list");
        };
        let mut order = Vec::new();
        flatten(&list.cues, &mut order);
        let position = self
            .selection()
            .and_then(|cue| order.iter().position(|id| *id == cue));
        let next = match position {
            Some(index) => index.checked_add_signed(step).filter(|i| *i < order.len()),
            None => (!order.is_empty()).then_some(0),
        };
        match next {
            Some(index) => self
                .execute(Command::Select {
                    cue: Some(order[index]),
                })
                .into(),
            None => OscOutcome::ok(),
        }
    }

    fn cue_method(&mut self, selector: &CueSelector, method: &CueMethod) -> OscOutcome {
        let cues = self.resolve(selector);
        if cues.is_empty() {
            return OscOutcome::error("no matching cue");
        }
        let action = |cue| match method {
            CueMethod::Start => Some(Command::Start { cue }),
            CueMethod::Stop | CueMethod::HardStop | CueMethod::Reset => Some(Command::Stop { cue }),
            // A cue's panic fades it out, as the show's panic does everything.
            CueMethod::Panic => Some(Command::FadeOut {
                cue,
                duration: None,
            }),
            CueMethod::Load { time } => Some(Command::Load { cue, time: *time }),
            CueMethod::Pause => Some(Command::Pause { cue }),
            CueMethod::Resume => Some(Command::Resume { cue }),
            CueMethod::Preview | CueMethod::Property { .. } => None,
        };
        if let CueMethod::Property { name, op, live } = method {
            return self.property(&cues, name, op, *live);
        }
        if matches!(method, CueMethod::Preview) {
            return OscOutcome {
                audition: Some(cues[0]),
                ..OscOutcome::ok()
            };
        }
        if action(cues[0]).is_none() {
            return OscOutcome::error("not supported yet");
        }
        for cue in cues {
            if let Some(command) = action(cue)
                && let Err(error) = self.execute(command)
            {
                return OscOutcome::error(error.to_string());
            }
        }
        OscOutcome::ok()
    }

    fn property(&mut self, cues: &[CueId], name: &str, op: &PropertyOp, live: bool) -> OscOutcome {
        if *op == PropertyOp::Get {
            let values: Option<Vec<Value>> = cues
                .iter()
                .map(|cue| self.get_property(*cue, name))
                .collect();
            return match values {
                Some(mut values) if values.len() == 1 => OscOutcome::data(values.remove(0)),
                Some(values) => OscOutcome::data(Value::Array(values)),
                None => OscOutcome::error(format!("unknown property {name:?}")),
            };
        }

        // A target given by number is stored as the cue it names.
        let by_number;
        let (name, op) = match (name, op) {
            ("cueTargetNumber", PropertyOp::Set(arg)) => {
                let number = arg_text(arg);
                let target = if number.is_empty() {
                    String::new()
                } else {
                    let Some(target) = self.workspace().find_by_number(&number) else {
                        return OscOutcome::error(format!("no cue is numbered {number:?}"));
                    };
                    target.id.to_string()
                };
                by_number = PropertyOp::Set(Arg::String(target));
                ("cueTargetID", &by_number)
            }
            _ => (name, op),
        };
        let mut updated = Vec::new();
        for cue in cues {
            let Some(mut cue) = self.workspace().find_cue(*cue).cloned() else {
                continue;
            };
            if let Err(message) = set_property(&mut cue, name, op) {
                return OscOutcome::error(message);
            }
            updated.push(cue);
        }
        // `/live` changes the run and leaves the show as it is.
        if live {
            return self.edit_live(updated).into();
        }
        let result = self.edit(|workspace| {
            for cue in updated {
                crate::update_cue(workspace, cue)?;
            }
            Ok(())
        });
        result.into()
    }

    fn get_property(&self, id: CueId, name: &str) -> Option<Value> {
        let cue = self.workspace().find_cue(id)?;
        let run = self.engine.run_info(id);
        let elapsed_in = |phase| {
            run.filter(|run| run.phase == phase)
                .map_or(0.0, |run| run.elapsed.as_secs_f64())
        };
        Some(match name {
            "uniqueID" => json!(cue.id.to_string()),
            "number" => json!(cue.number.clone().unwrap_or_default()),
            "name" => json!(cue.name),
            "listName" | "displayName" => json!(cue.display_name()),
            "notes" => json!(cue.notes),
            "type" => json!(cue.type_name()),
            "preWait" => json!(cue.pre_wait.as_secs_f64()),
            "postWait" => json!(cue.post_wait.as_secs_f64()),
            "duration" => json!(match cue.kind.action_length() {
                ActionLength::Fixed(length) => length.as_secs_f64(),
                _ => 0.0,
            }),
            "continueMode" => json!(continue_index(cue.continue_mode)),
            "armed" => json!(cue.armed),
            "flagged" => json!(cue.flagged),
            "colorName" => json!(color_name(cue.color)),
            "isRunning" => json!(run.is_some_and(|run| !run.paused)),
            "isPaused" => json!(run.is_some_and(|run| run.paused)),
            "isBroken" => json!(false),
            "isLoaded" => json!(self.engine.loaded(id).is_some()),
            "isPanicking" => json!(run.is_some() && self.engine.is_panicking()),
            "isTailingOut" => json!(false),
            "preWaitElapsed" => json!(elapsed_in(RunPhase::PreWait)),
            "actionElapsed" => json!(elapsed_in(RunPhase::Action)),
            "percentPreWaitElapsed" => json!(percent(
                elapsed_in(RunPhase::PreWait),
                cue.pre_wait.as_secs_f64()
            )),
            "percentActionElapsed" => json!(percent(
                elapsed_in(RunPhase::Action),
                match cue.kind.action_length() {
                    ActionLength::Fixed(length) => length.as_secs_f64(),
                    _ => 0.0,
                }
            )),
            "cueTargetID" => json!(
                cue.target
                    .map(|target| target.to_string())
                    .unwrap_or_default()
            ),
            "cueTargetNumber" => json!(
                cue.target
                    .and_then(|target| self.workspace().find_cue(target))
                    .and_then(|target| target.number.clone())
                    .unwrap_or_default()
            ),
            "hasCueTargets" => json!(cue.kind.requires_target()),
            "fileTarget" => json!(
                media_file(&cue.kind)
                    .map(|file| file.display().to_string())
                    .unwrap_or_default()
            ),
            "hasFileTargets" => json!(media_file(&cue.kind).is_some()),
            "startTime" | "endTime" | "rate" | "infiniteLoop" | "playCount" => {
                match (name, &cue.kind) {
                    ("startTime", CueKind::Audio(c)) => json!(c.start_time.as_secs_f64()),
                    ("startTime", CueKind::Video(c)) => json!(c.start_time.as_secs_f64()),
                    ("endTime", CueKind::Audio(c)) => {
                        json!(c.end_time.map_or(0.0, |end| end.as_secs_f64()))
                    }
                    ("endTime", CueKind::Video(c)) => {
                        json!(c.end_time.map_or(0.0, |end| end.as_secs_f64()))
                    }
                    ("rate", CueKind::Audio(c)) => json!(c.rate),
                    ("rate", CueKind::Video(c)) => json!(c.rate),
                    ("rate", CueKind::MidiFile(c)) => json!(c.rate),
                    ("infiniteLoop", CueKind::Audio(c)) => json!(c.infinite_loop),
                    ("infiniteLoop", CueKind::Video(c)) => json!(c.infinite_loop),
                    ("playCount", CueKind::Audio(c)) => json!(c.play_count),
                    ("playCount", CueKind::Video(c)) => json!(c.play_count),
                    _ => return None,
                }
            }
            "layer" => match &cue.kind {
                CueKind::Video(c) => json!(c.layer),
                CueKind::Text(c) => json!(c.layer),
                _ => return None,
            },
            "opacity" => match &cue.kind {
                CueKind::Video(c) => json!(c.opacity),
                CueKind::Text(c) => json!(c.opacity),
                _ => return None,
            },
            "text" | "stage" | "patch" | "holdLook" | "commands" => name_property(&cue.kind, name)?,
            name if name.starts_with("level/") => match (&cue.kind, crosspoint(name)) {
                (CueKind::Audio(audio), Some(point)) => json!(crosspoint_level(audio, point)),
                _ => return None,
            },
            "parent" => json!(
                self.workspace()
                    .locate(id)
                    .map(|(container, _)| match container {
                        mazzalab_core::Container::List(id)
                        | mazzalab_core::Container::Group(id) => id.to_string(),
                    })
                    .unwrap_or_default()
            ),
            _ => return None,
        })
    }

    fn cue_lists_json(&self) -> Value {
        fn cue_json(cue: &Cue) -> Value {
            let mut value = json!({
                "uniqueID": cue.id.to_string(),
                "number": cue.number.clone().unwrap_or_default(),
                "name": cue.name,
                "listName": cue.display_name(),
                "type": cue.type_name(),
                "colorName": color_name(cue.color),
                "flagged": cue.flagged,
                "armed": cue.armed,
            });
            if matches!(cue.kind, CueKind::Group(_)) {
                value["cues"] = cue.children().iter().map(cue_json).collect();
            }
            value
        }
        self.workspace()
            .cue_lists
            .iter()
            .map(|list| {
                json!({
                    "uniqueID": list.id.to_string(),
                    "number": "",
                    "name": list.name,
                    "listName": list.name,
                    "type": "Cue List",
                    "colorName": "none",
                    "flagged": false,
                    "armed": true,
                    "cues": list.cues.iter().map(cue_json).collect::<Vec<_>>(),
                })
            })
            .collect()
    }
}

fn flatten(cues: &[Cue], out: &mut Vec<CueId>) {
    for cue in cues {
        out.push(cue.id);
        flatten(cue.children(), out);
    }
}

/// Applies a write to a playback property of an Audio, Video, Text or MIDI
/// File cue: where it starts and ends, its rate, loops, layer and opacity.
fn set_playback(kind: &mut CueKind, name: &str, op: &PropertyOp) -> Result<(), String> {
    let wrong = || format!("a {} cue has no {name}", kind.type_name());
    let current = match (name, &*kind) {
        ("startTime", CueKind::Audio(c)) => c.start_time.as_secs_f64(),
        ("startTime", CueKind::Video(c)) => c.start_time.as_secs_f64(),
        ("endTime", CueKind::Audio(c)) => c.end_time.map_or(0.0, |end| end.as_secs_f64()),
        ("endTime", CueKind::Video(c)) => c.end_time.map_or(0.0, |end| end.as_secs_f64()),
        ("rate", CueKind::Audio(c)) => c.rate,
        ("rate", CueKind::Video(c)) => c.rate,
        ("rate", CueKind::MidiFile(c)) => c.rate,
        ("playCount", CueKind::Audio(c)) => f64::from(c.play_count),
        ("playCount", CueKind::Video(c)) => f64::from(c.play_count),
        ("layer", CueKind::Video(c)) => f64::from(c.layer),
        ("layer", CueKind::Text(c)) => f64::from(c.layer),
        ("opacity", CueKind::Video(c)) => c.opacity,
        ("opacity", CueKind::Text(c)) => c.opacity,
        ("infiniteLoop", CueKind::Audio(_) | CueKind::Video(_)) => 0.0,
        _ => return Err(wrong()),
    };
    if name == "infiniteLoop" {
        let PropertyOp::Set(arg) = op else {
            return Err("infiniteLoop cannot be incremented".to_owned());
        };
        let on = arg
            .as_bool()
            .ok_or_else(|| "infiniteLoop expects a boolean".to_owned())?;
        match kind {
            CueKind::Audio(c) => c.infinite_loop = on,
            CueKind::Video(c) => c.infinite_loop = on,
            _ => {}
        }
        return Ok(());
    }
    let value = match op {
        PropertyOp::Set(arg) => arg_number(arg),
        PropertyOp::Add(arg) => arg_number(arg).map(|delta| current + delta),
        PropertyOp::Subtract(arg) => arg_number(arg).map(|delta| current - delta),
        PropertyOp::Get => None,
    }
    .filter(|value| value.is_finite())
    .ok_or_else(|| format!("{name} expects a number"))?;
    let time = || Duration::try_from_secs_f64(value.max(0.0)).map_err(|error| error.to_string());
    let rate = || {
        if value > 0.0 {
            Ok(value)
        } else {
            Err("the rate must be above zero".to_owned())
        }
    };
    let end = || time().map(|end| (!end.is_zero()).then_some(end));
    let count = || value.round().clamp(1.0, f64::from(u32::MAX)) as u32;
    match (name, kind) {
        ("startTime", CueKind::Audio(c)) => c.start_time = time()?,
        ("startTime", CueKind::Video(c)) => c.start_time = time()?,
        ("endTime", CueKind::Audio(c)) => c.end_time = end()?,
        ("endTime", CueKind::Video(c)) => c.end_time = end()?,
        ("rate", CueKind::Audio(c)) => c.rate = rate()?,
        ("rate", CueKind::Video(c)) => c.rate = rate()?,
        ("rate", CueKind::MidiFile(c)) => c.rate = rate()?,
        ("playCount", CueKind::Audio(c)) => c.play_count = count(),
        ("playCount", CueKind::Video(c)) => c.play_count = count(),
        ("layer", CueKind::Video(c)) => c.layer = value.round() as i32,
        ("layer", CueKind::Text(c)) => c.layer = value.round() as i32,
        ("opacity", CueKind::Video(c)) => c.opacity = value.clamp(0.0, 1.0),
        ("opacity", CueKind::Text(c)) => c.opacity = value.clamp(0.0, 1.0),
        _ => {}
    }
    Ok(())
}

/// The optional name a cue kind keeps under `stage` or `patch`.
fn name_slot<'a>(kind: &'a mut CueKind, name: &str) -> Option<&'a mut Option<String>> {
    match (name, kind) {
        ("stage", CueKind::Video(c)) => Some(&mut c.stage),
        ("stage", CueKind::Text(c)) => Some(&mut c.stage),
        ("stage", CueKind::Camera(c)) => Some(&mut c.stage),
        ("patch", CueKind::Audio(c)) => Some(&mut c.output_patch),
        ("patch", CueKind::Network(c)) => Some(&mut c.patch),
        ("patch", CueKind::Midi(c)) => Some(&mut c.patch),
        ("patch", CueKind::MidiFile(c)) => Some(&mut c.patch),
        ("patch", CueKind::Timecode(c)) => Some(&mut c.patch),
        _ => None,
    }
}

/// `text` of a Text cue, `stage` and `patch` of the cues that have them,
/// `holdLook` and `commands` (one a line) of a Light cue; `None` for a cue
/// that has no such property.
fn name_property(kind: &CueKind, name: &str) -> Option<Value> {
    match (name, kind) {
        ("text", CueKind::Text(c)) => Some(json!(c.text)),
        ("holdLook", CueKind::Light(c)) => Some(json!(c.hold)),
        ("commands", CueKind::Light(c)) => Some(json!(c.commands.join(
            "
"
        ))),
        _ => {
            let mut copy = kind.clone();
            name_slot(&mut copy, name).map(|slot| json!(slot.clone().unwrap_or_default()))
        }
    }
}

fn set_name_property(cue: &mut Cue, name: &str, arg: &Arg) -> Result<(), String> {
    let type_name = cue.type_name();
    let wrong = || format!("a {type_name} cue has no {name}");
    match (name, &mut cue.kind) {
        ("text", CueKind::Text(c)) => c.text = arg_text(arg),
        ("holdLook", CueKind::Light(c)) => {
            c.hold = arg
                .as_bool()
                .ok_or_else(|| "holdLook expects a boolean".to_owned())?;
        }
        ("commands", CueKind::Light(c)) => {
            c.commands = arg_text(arg).lines().map(str::to_owned).collect();
        }
        (_, kind) => {
            let text = arg_text(arg);
            *name_slot(kind, name).ok_or_else(wrong)? = (!text.is_empty()).then_some(text);
        }
    }
    Ok(())
}

/// What a level in the matrix at or under this reads as silent.
const SILENT_DB: f64 = -120.0;

/// The crosspoint `level/{row}/{column}` names: `(0, 0)` is the cue's main
/// level; from 1, row is a channel of the file and column an output.
fn crosspoint(name: &str) -> Option<(usize, usize)> {
    let mut parts = name.strip_prefix("level/")?.split('/');
    let row = parts.next()?.parse().ok()?;
    let column = parts.next()?.parse().ok()?;
    // Rows and columns past a mixer's size are not worth a matrix.
    (parts.next().is_none() && row <= 64 && column <= 64 && (row == 0) == (column == 0))
        .then_some((row, column))
}

/// The routing a cue with no matrix has: mono to both of the first two
/// outputs, otherwise channel for channel.
fn default_matrix(channels: usize) -> Vec<Vec<Option<f64>>> {
    if channels <= 1 {
        vec![vec![Some(0.0), Some(0.0)]]
    } else {
        (0..channels)
            .map(|row| {
                (0..channels)
                    .map(|column| (row == column).then_some(0.0))
                    .collect()
            })
            .collect()
    }
}

fn crosspoint_level(audio: &mazzalab_core::AudioCue, (row, column): (usize, usize)) -> f64 {
    if row == 0 {
        return audio.level_db;
    }
    let channels = usize::from(audio.media_channels.unwrap_or(2));
    let default;
    let matrix = match &audio.matrix {
        Some(matrix) => matrix,
        None => {
            default = default_matrix(channels);
            &default
        }
    };
    matrix
        .get(row - 1)
        .and_then(|cells| cells.get(column - 1))
        .copied()
        .flatten()
        .unwrap_or(SILENT_DB)
}

fn set_crosspoint(audio: &mut mazzalab_core::AudioCue, (row, column): (usize, usize), db: f64) {
    if row == 0 {
        audio.level_db = db;
        return;
    }
    let channels = usize::from(audio.media_channels.unwrap_or(2));
    let matrix = audio.matrix.get_or_insert_with(|| default_matrix(channels));
    if matrix.len() < row {
        matrix.resize(row, Vec::new());
    }
    let cells = &mut matrix[row - 1];
    if cells.len() < column {
        cells.resize(column, None);
    }
    cells[column - 1] = (db > SILENT_DB).then_some(db.min(24.0));
}

/// How far along, from 0 to 100; 0 when the length is not known.
fn percent(elapsed: f64, length: f64) -> f64 {
    if length > 0.0 {
        (elapsed / length * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    }
}

/// The file an Audio, Video or MIDI File cue plays.
fn media_file(kind: &CueKind) -> Option<&std::path::Path> {
    match kind {
        CueKind::Audio(audio) => audio.file.as_deref(),
        CueKind::Video(video) => video.file.as_deref(),
        CueKind::MidiFile(midi) => midi.file.as_deref(),
        _ => None,
    }
}

fn continue_index(mode: ContinueMode) -> i64 {
    match mode {
        ContinueMode::DoNotContinue => 0,
        ContinueMode::AutoContinue => 1,
        ContinueMode::AutoFollow => 2,
    }
}

fn continue_from_index(index: i64) -> ContinueMode {
    match index.rem_euclid(3) {
        1 => ContinueMode::AutoContinue,
        2 => ContinueMode::AutoFollow,
        _ => ContinueMode::DoNotContinue,
    }
}

const COLORS: [(CueColor, &str); 7] = [
    (CueColor::Red, "red"),
    (CueColor::Orange, "orange"),
    (CueColor::Yellow, "yellow"),
    (CueColor::Green, "green"),
    (CueColor::Blue, "blue"),
    (CueColor::Purple, "purple"),
    (CueColor::Grey, "grey"),
];

fn color_name(color: Option<CueColor>) -> &'static str {
    color
        .and_then(|color| COLORS.iter().find(|(c, _)| *c == color))
        .map_or("none", |(_, name)| name)
}

fn arg_number(arg: &Arg) -> Option<f64> {
    match arg {
        Arg::Int(v) => Some(*v as f64),
        Arg::Float(v) => Some(*v),
        Arg::String(s) => s.trim().parse().ok(),
        Arg::Bool(v) => Some(f64::from(u8::from(*v))),
    }
}

fn arg_text(arg: &Arg) -> String {
    match arg {
        Arg::String(s) => s.clone(),
        Arg::Int(v) => v.to_string(),
        Arg::Float(v) if v.fract() == 0.0 && v.abs() < 1e15 => format!("{}", *v as i64),
        Arg::Float(v) => v.to_string(),
        Arg::Bool(v) => v.to_string(),
    }
}

/// Applies a write, increment or decrement to a cue property.
fn set_property(cue: &mut Cue, name: &str, op: &PropertyOp) -> Result<(), String> {
    let number = |current: f64| -> Result<f64, String> {
        match op {
            PropertyOp::Set(arg) => arg_number(arg),
            PropertyOp::Add(arg) => arg_number(arg).map(|delta| current + delta),
            PropertyOp::Subtract(arg) => arg_number(arg).map(|delta| current - delta),
            PropertyOp::Get => None,
        }
        .ok_or_else(|| format!("{name} expects a number"))
    };
    let seconds = |current: Duration| -> Result<Duration, String> {
        let value = number(current.as_secs_f64())?.max(0.0);
        Duration::try_from_secs_f64(value).map_err(|error| error.to_string())
    };
    let set_arg = || match op {
        PropertyOp::Set(arg) => Ok(arg),
        _ => Err(format!("{name} cannot be incremented")),
    };

    match name {
        "preWait" => cue.pre_wait = seconds(cue.pre_wait)?,
        "postWait" => cue.post_wait = seconds(cue.post_wait)?,
        "duration" => {
            let type_name = cue.type_name();
            let duration = duration_mut(&mut cue.kind)
                .ok_or_else(|| format!("the duration of a {type_name} cue is not editable"))?;
            *duration = seconds(*duration)?;
        }
        "continueMode" => {
            let value = number(continue_index(cue.continue_mode) as f64)?;
            cue.continue_mode = continue_from_index(value.round() as i64);
        }
        "number" => {
            let text = arg_text(set_arg()?);
            cue.number = (!text.is_empty()).then_some(text);
        }
        "name" => cue.name = arg_text(set_arg()?),
        "cueTargetID" => {
            let text = arg_text(set_arg()?);
            cue.target = if text.is_empty() {
                None
            } else {
                Some(
                    text.parse::<CueId>()
                        .map_err(|_| format!("{text:?} is not a cue id"))?,
                )
            };
        }
        "startTime" | "endTime" | "rate" | "infiniteLoop" | "playCount" | "layer" | "opacity" => {
            set_playback(&mut cue.kind, name, op)?;
        }
        "text" | "stage" | "patch" | "holdLook" | "commands" => {
            let value = set_arg()?;
            set_name_property(cue, name, value)?;
        }
        name if name.starts_with("level/") => {
            let point =
                crosspoint(name).ok_or_else(|| format!("{name:?} is not level/row/column"))?;
            let CueKind::Audio(audio) = &mut cue.kind else {
                return Err(format!("a {} cue has no {name}", cue.type_name()));
            };
            let db = number(crosspoint_level(audio, point))?;
            if !db.is_finite() {
                return Err(format!("{name} expects a number"));
            }
            set_crosspoint(audio, point, db);
        }
        "fileTarget" => {
            let text = arg_text(set_arg()?);
            let file = (!text.is_empty()).then(|| std::path::PathBuf::from(text));
            match &mut cue.kind {
                // Another file has a length of its own, to be read again.
                CueKind::Audio(audio) => {
                    audio.file = file;
                    audio.media_duration = None;
                    audio.media_channels = None;
                }
                CueKind::Video(video) => {
                    video.file = file;
                    video.media_duration = None;
                }
                CueKind::MidiFile(midi) => {
                    midi.file = file;
                    midi.media_duration = None;
                }
                _ => return Err("this cue has no file".to_owned()),
            }
        }
        "notes" => cue.notes = arg_text(set_arg()?),
        "armed" | "flagged" => {
            let value = set_arg()?
                .as_bool()
                .ok_or_else(|| format!("{name} expects a boolean"))?;
            if name == "armed" {
                cue.armed = value;
            } else {
                cue.flagged = value;
            }
        }
        "colorName" => {
            let text = arg_text(set_arg()?).to_ascii_lowercase();
            cue.color = if text == "none" {
                None
            } else {
                Some(
                    COLORS
                        .iter()
                        .find(|(_, name)| *name == text)
                        .map(|(color, _)| *color)
                        .ok_or_else(|| format!("unknown colour {text:?}"))?,
                )
            };
        }
        _ => return Err(format!("property {name:?} is read-only or unknown")),
    }
    Ok(())
}

/// OSC address pattern matching for cue numbers: `*` and `?` wildcards.
fn osc_match(pattern: &str, text: &str) -> bool {
    fn matches(pattern: &[char], text: &[char]) -> bool {
        match (pattern.split_first(), text.split_first()) {
            (None, None) => true,
            (Some(('*', rest)), _) => {
                matches(rest, text) || (!text.is_empty() && matches(pattern, &text[1..]))
            }
            (Some(('?', rest)), Some((_, text_rest))) => matches(rest, text_rest),
            (Some((p, rest)), Some((t, text_rest))) => p == t && matches(rest, text_rest),
            _ => false,
        }
    }
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    matches(&pattern, &text)
}

#[cfg(test)]
mod tests {
    use super::osc_match;

    #[test]
    fn wildcards() {
        assert!(osc_match("1", "1"));
        assert!(osc_match("*", "12.5"));
        assert!(osc_match("1*", "12"));
        assert!(osc_match("1?", "12"));
        assert!(!osc_match("1?", "1"));
        assert!(!osc_match("2*", "12"));
    }
}
