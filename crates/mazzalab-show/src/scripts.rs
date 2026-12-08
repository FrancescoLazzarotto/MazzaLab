//! Script cues. The engine says a Script cue's action began; the show runs
//! its Lua right then (see `mazzalab-script`) and carries out what it asked,
//! as part of the input that set it off, so that it is not recorded again:
//! a replay and a backup run the same scripts and come to the same state.

use std::collections::HashSet;

use mazzalab_core::{ActionLength, CueId, CueKind};
use mazzalab_engine::{EventKind, RunPhase};
use mazzalab_script::{Action, CueView, Environment, Outcome};

use crate::{Command, Show};

/// Scripts started by scripts, one after another, go no further than this
/// many rounds in one input.
const MAX_ROUNDS: usize = 64;

/// What a script cue said, for the operators.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptMessage {
    pub cue: CueId,
    pub kind: ScriptMessageKind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptMessageKind {
    /// What `log` or `print` was given.
    Log,
    /// What `notify` was given.
    Notice,
    /// The script failed, and none of what it asked for was done.
    Error,
}

#[derive(Debug, Default)]
pub(crate) struct Scripts {
    /// How many of the engine's pending events have been looked at.
    seen: usize,
    running: bool,
    messages: Vec<ScriptMessage>,
}

impl Scripts {
    /// The engine's pending events were taken: counting starts again.
    pub(crate) fn drained(&mut self) {
        self.seen = 0;
    }
}

impl Show {
    /// What script cues have said since the last call.
    pub fn take_script_messages(&mut self) -> Vec<ScriptMessage> {
        std::mem::take(&mut self.scripts.messages)
    }

    /// Runs the scripts of Script cues whose action has begun since the last
    /// look, and what they set off in turn.
    pub(crate) fn run_scripts(&mut self) {
        if self.scripts.running || self.nesting > 0 {
            return;
        }
        self.scripts.running = true;
        for _ in 0..MAX_ROUNDS {
            let pending = self.engine.pending_events();
            let new = &pending[self.scripts.seen.min(pending.len())..];
            let started: Vec<CueId> = new
                .iter()
                .filter_map(|event| match event.kind {
                    EventKind::ActionStarted { cue, armed: true } => Some(cue),
                    _ => None,
                })
                .filter(|cue| {
                    matches!(
                        self.workspace().find_cue(*cue).map(|cue| &cue.kind),
                        Some(CueKind::Script(_))
                    )
                })
                .collect();
            self.scripts.seen = pending.len();
            if started.is_empty() {
                break;
            }
            for cue in started {
                self.run_script(cue);
            }
        }
        self.scripts.running = false;
    }

    fn run_script(&mut self, cue: CueId) {
        let Some(CueKind::Script(script)) = self.workspace().find_cue(cue).map(|cue| &cue.kind)
        else {
            return;
        };
        let language = script.language.trim().to_owned();
        let source = script.source.clone();
        let say = |show: &mut Self, kind, text: String| {
            show.scripts
                .messages
                .push(ScriptMessage { cue, kind, text });
        };
        if !(language.is_empty() || language.eq_ignore_ascii_case(mazzalab_script::LANGUAGE)) {
            say(
                self,
                ScriptMessageKind::Error,
                format!("the language {language:?} is not supported (only \"lua\")"),
            );
            return;
        }
        let environment = self.script_environment();
        match mazzalab_script::run(&source, &environment) {
            Ok(Outcome {
                actions,
                log,
                notices,
            }) => {
                for text in log {
                    say(self, ScriptMessageKind::Log, text);
                }
                for text in notices {
                    say(self, ScriptMessageKind::Notice, text);
                }
                for action in actions {
                    self.nested(|show| show.carry_out_action(action));
                }
            }
            Err(error) => say(self, ScriptMessageKind::Error, error.to_string()),
        }
    }

    fn script_environment(&self) -> Environment {
        let running: HashSet<CueId> = self.engine.running_cues().collect();
        let playhead = self
            .engine
            .playhead(self.current_list())
            .and_then(|cue| self.workspace().find_cue(cue))
            .and_then(|cue| cue.number.clone())
            .unwrap_or_default();
        Environment {
            now: self.now().as_secs_f64(),
            playhead,
            cues: self
                .workspace()
                .cues()
                .map(|cue| {
                    let run = self.engine.run_info(cue.id);
                    CueView {
                        id: cue.id,
                        number: cue.number.clone().unwrap_or_default(),
                        name: cue.name.clone(),
                        running: running.contains(&cue.id),
                        paused: run.is_some_and(|run| run.paused),
                        armed: cue.armed,
                        kind: cue.type_name().to_ascii_lowercase(),
                        phase: run
                            .map_or("", |run| match run.phase {
                                RunPhase::PreWait => "pre_wait",
                                RunPhase::Action => "action",
                            })
                            .to_owned(),
                        elapsed: run.map_or(0.0, |run| run.elapsed.as_secs_f64()),
                        duration: match cue.kind.action_length() {
                            ActionLength::Fixed(length) => length.as_secs_f64(),
                            _ => 0.0,
                        },
                    }
                })
                .collect(),
        }
    }

    /// What a script asked for. A request that cannot be done (a cue that
    /// is disarmed, an address that means nothing) is passed over, as it is
    /// when it comes from outside.
    fn carry_out_action(&mut self, action: Action) {
        let command = match action {
            Action::Go => Command::Go { list: None },
            Action::Start(cue) => Command::Start { cue },
            Action::Stop(cue) => Command::Stop { cue },
            Action::Pause(cue) => Command::Pause { cue },
            Action::Resume(cue) => Command::Resume { cue },
            Action::Load(cue, time) => Command::Load { cue, time },
            Action::StopAll => Command::StopAll,
            Action::PauseAll => Command::PauseAll,
            Action::ResumeAll => Command::ResumeAll,
            Action::Panic => Command::Panic,
            Action::Osc { address, args } => {
                if let Ok(request) = mazzalab_osc::parse(&address, &args) {
                    let _ = self.answer_osc(&request);
                }
                return;
            }
        };
        let _ = self.carry_out(command);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use mazzalab_core::{Cue, CueList, ScriptCue, WaitCue, Workspace};

    use super::*;

    fn script(number: &str, source: &str) -> Cue {
        Cue::new(CueKind::Script(ScriptCue {
            language: "lua".into(),
            source: source.into(),
        }))
        .with_number(number)
    }

    fn wait(number: &str, seconds: u64) -> Cue {
        Cue::new(CueKind::Wait(WaitCue {
            duration: Duration::from_secs(seconds),
        }))
        .with_number(number)
    }

    fn show(cues: Vec<Cue>) -> Show {
        let mut workspace = Workspace::new("Scripts");
        workspace.cue_lists = vec![CueList::new("Main").with_cues(cues)];
        Show::new(workspace)
    }

    fn running_numbers(show: &Show) -> Vec<String> {
        let mut numbers: Vec<String> = show
            .status()
            .running
            .iter()
            .filter_map(|run| show.workspace().find_cue(run.cue)?.number.clone())
            .collect();
        numbers.sort();
        numbers
    }

    #[test]
    fn a_script_cue_starts_and_stops_other_cues() {
        let mut show = show(vec![
            script("1", r#"mazzalab.start("2") mazzalab.start("3")"#),
            wait("2", 60),
            wait("3", 60),
            script("4", r#"mazzalab.stop("2") mazzalab.notify("two stopped")"#),
        ]);
        show.execute(Command::Go { list: None }).unwrap();
        assert_eq!(running_numbers(&show), ["2", "3"]);
        // GO on the script that stops 2 (the playhead is on 2 now: start 4 by hand).
        let four = show
            .workspace()
            .cues()
            .find(|cue| cue.number.as_deref() == Some("4"))
            .unwrap()
            .id;
        show.execute(Command::Start { cue: four }).unwrap();
        assert_eq!(running_numbers(&show), ["3"]);
        let messages = show.take_script_messages();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].kind, ScriptMessageKind::Notice);
        assert_eq!(messages[0].text, "two stopped");
    }

    #[test]
    fn a_script_reads_how_far_a_running_cue_has_got() {
        let mut show = show(vec![
            wait("1", 60),
            wait("2", 60),
            script(
                "3",
                r#"mazzalab.log(mazzalab.type("1"), mazzalab.phase("1"), mazzalab.elapsed("1"),
                              mazzalab.duration("1"), mazzalab.paused("1"), mazzalab.phase("2") == "",
                              mazzalab.playhead())"#,
            ),
        ]);
        show.execute(Command::Go { list: None }).unwrap();
        show.advance_to(Duration::from_secs(5));
        let three = show
            .workspace()
            .cues()
            .find(|c| c.number.as_deref() == Some("3"))
            .unwrap()
            .id;
        show.execute(Command::Start { cue: three }).unwrap();
        let messages = show.take_script_messages();
        assert_eq!(messages.len(), 1, "{messages:?}");
        // Cue 1 has run for 5 s of its 60; the playhead moved on to 2.
        assert_eq!(messages[0].text, "wait	action	5	60	false	true	2");
    }

    #[test]
    fn a_script_that_fails_does_nothing_and_says_why() {
        let mut show = show(vec![
            script("1", "mazzalab.start('2') error('boom')"),
            wait("2", 60),
        ]);
        show.execute(Command::Go { list: None }).unwrap();
        assert!(running_numbers(&show).is_empty());
        let messages = show.take_script_messages();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].kind, ScriptMessageKind::Error);
        assert_eq!(messages[0].text, "line 1: boom");
    }

    #[test]
    fn a_script_set_off_by_a_timer_runs_when_time_gets_there() {
        let mut first = wait("1", 2);
        first.continue_mode = mazzalab_core::ContinueMode::AutoFollow;
        let mut show = show(vec![
            first,
            script("2", "mazzalab.start('3')"),
            wait("3", 60),
        ]);
        show.execute(Command::Go { list: None }).unwrap();
        assert!(!running_numbers(&show).contains(&"3".to_owned()));
        show.advance_to(Duration::from_secs(3));
        assert_eq!(running_numbers(&show), ["3"]);
    }

    #[test]
    fn scripts_that_start_each_other_are_cut_off() {
        let mut show = show(vec![
            script("1", "mazzalab.start('2')"),
            script("2", "mazzalab.start('1')"),
        ]);
        show.execute(Command::Go { list: None }).unwrap();
        // It returns: the rounds are limited.
        assert!(show.take_script_messages().is_empty());
    }

    #[test]
    fn a_replay_runs_the_same_scripts() {
        use std::sync::{Arc, Mutex};
        struct Sink(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Sink {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let record = Arc::new(Mutex::new(Vec::new()));
        let mut live = show(vec![script("1", "mazzalab.start('2')"), wait("2", 60)]);
        live.record_to(Box::new(Sink(Arc::clone(&record))), "")
            .unwrap();
        live.execute(Command::Go { list: None }).unwrap();
        assert_eq!(running_numbers(&live), ["2"]);

        let bytes = record.lock().unwrap().clone();
        let replayed = crate::replay(std::io::Cursor::new(bytes), |_, _| {}).unwrap();
        assert_eq!(running_numbers(&replayed), ["2"]);
    }
}
