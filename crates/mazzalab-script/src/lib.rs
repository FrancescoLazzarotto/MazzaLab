//! mazzalab-script
//!
//! What a Script cue runs: a Lua chunk in a sandbox. It sees the show's cues
//! as they were when it started, and asks the show to do things (GO, start,
//! stop, OSC messages); the show does them when the script has ended, in the
//! order asked. Nothing else is reachable: no files, no network, no clock,
//! no random numbers, no loading of other code. So that a backup machine and
//! a replay come to the same state, a script's work is limited by counting
//! instructions and memory, never by time.
//!
//! The functions a script has, in the `mazzalab` table:
//!
//! * actions: `go()`, `start(cue)`, `stop(cue)`, `pause(cue)`, `resume(cue)`,
//!   `load(cue, seconds)`, `stop_all()`, `pause_all()`, `resume_all()`,
//!   `panic()`, `osc(address, ...)`;
//! * questions: `exists(cue)`, `running(cue)`, `paused(cue)`, `armed(cue)`,
//!   `name(cue)`, `number(cue)`, `type(cue)` (`"audio"`, `"light"`…),
//!   `phase(cue)` (`"pre_wait"` or `"action"` while it runs, else `""`),
//!   `elapsed(cue)` (seconds spent in that phase, 0 when it does not run),
//!   `duration(cue)` (the action's length, 0 when it has none or does not
//!   end by itself), `playhead()` (the number of the cue the playhead is
//!   on, `""` for none) and `now()` (the show's time in seconds);
//! * messages: `log(...)` (also `print`), `notify(text)`.
//!
//! A `cue` is a cue number (`"12.5"`), failing that a cue's id, failing that
//! its name.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use mazzalab_core::CueId;
use mazzalab_osc::Arg;
use mlua::{Lua, LuaOptions, MultiValue, StdLib, Value, VmState};
use thiserror::Error;

/// How much instructions a script may run (counted, not timed).
pub const MAX_INSTRUCTIONS: u64 = 5_000_000;
/// How much memory a script may hold, in bytes.
pub const MAX_MEMORY: usize = 16 * 1024 * 1024;
/// How many actions a script may ask for.
pub const MAX_ACTIONS: usize = 10_000;
/// The longest a script's source may be, in bytes.
pub const MAX_SOURCE: usize = 256 * 1024;

/// An action on one cue.
type Targeted = fn(CueId) -> Action;

/// The language that is run.
pub const LANGUAGE: &str = "lua";

/// A cue as a script sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct CueView {
    pub id: CueId,
    pub number: String,
    pub name: String,
    pub running: bool,
    pub paused: bool,
    pub armed: bool,
    /// The cue's type: `audio`, `light`…
    pub kind: String,
    /// `pre_wait` or `action` while it runs, else empty.
    pub phase: String,
    /// Seconds spent in that phase, pauses left out.
    pub elapsed: f64,
    /// The action's length in seconds, 0 for none.
    pub duration: f64,
}

/// What a script can read: the show as it stands.
#[derive(Debug, Clone, Default)]
pub struct Environment {
    /// The show's time, in seconds.
    pub now: f64,
    /// The number of the cue the playhead is on, empty for none.
    pub playhead: String,
    pub cues: Vec<CueView>,
}

/// Something a script asks the show to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Go,
    Start(CueId),
    Stop(CueId),
    Pause(CueId),
    Resume(CueId),
    Load(CueId, f64),
    StopAll,
    PauseAll,
    ResumeAll,
    Panic,
    Osc { address: String, args: Vec<Arg> },
}

/// What a script said it wanted, and what it had to say.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    pub actions: Vec<Action>,
    /// What `log` and `print` were given, a line each.
    pub log: Vec<String>,
    /// What `notify` was given: for the operators.
    pub notices: Vec<String>,
}

#[derive(Debug, Error)]
pub enum ScriptError {
    #[error("the language {0:?} is not supported (only \"lua\")")]
    Language(String),
    #[error("the script is too long ({0} bytes)")]
    TooLong(usize),
    #[error("the script used up its work budget")]
    Budget,
    #[error("the script used too much memory")]
    Memory,
    #[error("{0}")]
    Lua(String),
}

/// Whether `source` is a script that can run: right language, short enough
/// and well formed. Nothing of it is run.
pub fn check(language: &str, source: &str) -> Result<(), ScriptError> {
    let language = language.trim();
    if !(language.is_empty() || language.eq_ignore_ascii_case(LANGUAGE)) {
        return Err(ScriptError::Language(language.to_owned()));
    }
    if source.len() > MAX_SOURCE {
        return Err(ScriptError::TooLong(source.len()));
    }
    let lua = sandbox()?;
    lua.load(source)
        .set_name("script")
        .into_function()
        .map(drop)
        .map_err(|error| ScriptError::Lua(clean(&error.to_string())))
}

/// Runs `source` against `environment`. On an error nothing it asked for is
/// done: it is all or nothing.
pub fn run(source: &str, environment: &Environment) -> Result<Outcome, ScriptError> {
    if source.len() > MAX_SOURCE {
        return Err(ScriptError::TooLong(source.len()));
    }
    let lua = sandbox()?;
    let outcome = Rc::new(RefCell::new(Outcome::default()));
    install(&lua, environment, &outcome).map_err(|error| ScriptError::Lua(error.to_string()))?;

    // Work is counted in instructions, a thousand at a time.
    let used = Rc::new(RefCell::new(0_u64));
    let counted = Rc::clone(&used);
    lua.set_hook(
        mlua::HookTriggers::new().every_nth_instruction(1000),
        move |_, _| {
            let mut used = counted.borrow_mut();
            *used += 1000;
            if *used > MAX_INSTRUCTIONS {
                Err(mlua::Error::runtime("work budget used up"))
            } else {
                Ok(VmState::Continue)
            }
        },
    )
    .map_err(|error| ScriptError::Lua(error.to_string()))?;

    let result = lua.load(source).set_name("script").exec();
    if let Err(error) = result {
        return Err(if *used.borrow() > MAX_INSTRUCTIONS {
            ScriptError::Budget
        } else if matches!(error, mlua::Error::MemoryError(_)) {
            ScriptError::Memory
        } else {
            ScriptError::Lua(clean(&error.to_string()))
        });
    }
    drop(lua);
    Ok(Rc::try_unwrap(outcome)
        .map(RefCell::into_inner)
        .unwrap_or_default())
}

/// A Lua state with the safe libraries only, and no way to load code,
/// read the clock or draw random numbers.
fn sandbox() -> Result<Lua, ScriptError> {
    let lua = Lua::new_with(
        StdLib::STRING | StdLib::TABLE | StdLib::MATH | StdLib::UTF8,
        LuaOptions::new(),
    )
    .map_err(|error| ScriptError::Lua(error.to_string()))?;
    lua.set_memory_limit(MAX_MEMORY)
        .map_err(|error| ScriptError::Lua(error.to_string()))?;
    let removed = (|| -> mlua::Result<()> {
        let globals = lua.globals();
        for name in [
            "dofile",
            "loadfile",
            "load",
            "loadstring",
            "require",
            "collectgarbage",
            "rawset",
            "rawget",
        ] {
            globals.set(name, Value::Nil)?;
        }
        let math: mlua::Table = globals.get("math")?;
        math.set("random", Value::Nil)?;
        math.set("randomseed", Value::Nil)?;
        Ok(())
    })();
    removed.map_err(|error| ScriptError::Lua(error.to_string()))?;
    Ok(lua)
}

/// Takes the position out of a Lua error: `script:3: boom` becomes
/// `line 3: boom`.
fn clean(message: &str) -> String {
    const MARK: &str = "[string \"script\"]:";
    let first = message.lines().next().unwrap_or(message);
    let Some(at) = first.find(MARK) else {
        return first.trim_start_matches("runtime error: ").to_owned();
    };
    let rest = &first[at + MARK.len()..];
    match rest.split_once(':') {
        Some((line, text)) if !line.is_empty() && line.chars().all(|c| c.is_ascii_digit()) => {
            format!("line {line}:{text}")
        }
        _ => rest.to_owned(),
    }
}

fn install(
    lua: &Lua,
    environment: &Environment,
    outcome: &Rc<RefCell<Outcome>>,
) -> mlua::Result<()> {
    let by_number: Rc<HashMap<String, usize>> = Rc::new(index(environment, |cue| &cue.number));
    let by_id: Rc<HashMap<String, usize>> = Rc::new(
        environment
            .cues
            .iter()
            .enumerate()
            .map(|(at, cue)| (cue.id.to_string(), at))
            .collect(),
    );
    let by_name: Rc<HashMap<String, usize>> = Rc::new(index(environment, |cue| &cue.name));
    let cues: Rc<Vec<CueView>> = Rc::new(environment.cues.clone());
    let now = environment.now;

    // Finds the cue a script means.
    let find = {
        let (cues, by_number, by_id, by_name) = (
            Rc::clone(&cues),
            Rc::clone(&by_number),
            Rc::clone(&by_id),
            Rc::clone(&by_name),
        );
        Rc::new(move |key: &str| -> Option<CueView> {
            let at = by_number
                .get(key)
                .or_else(|| by_id.get(key))
                .or_else(|| by_name.get(key))?;
            cues.get(*at).cloned()
        })
    };
    let resolve = {
        let find = Rc::clone(&find);
        Rc::new(move |value: Value| -> mlua::Result<CueView> {
            let key = match &value {
                Value::String(text) => text.to_str()?.to_string(),
                Value::Integer(number) => number.to_string(),
                Value::Number(number) => number.to_string(),
                _ => {
                    return Err(mlua::Error::runtime(
                        "a cue is given by its number, its id or its name",
                    ));
                }
            };
            find(&key).ok_or_else(|| mlua::Error::runtime(format!("there is no cue {key:?}")))
        })
    };

    let table = lua.create_table()?;
    let push = {
        let outcome = Rc::clone(outcome);
        Rc::new(move |action: Action| -> mlua::Result<()> {
            let mut outcome = outcome.borrow_mut();
            if outcome.actions.len() >= MAX_ACTIONS {
                return Err(mlua::Error::runtime("too many actions"));
            }
            outcome.actions.push(action);
            Ok(())
        })
    };

    let simple: [(&str, Action); 5] = [
        ("go", Action::Go),
        ("stop_all", Action::StopAll),
        ("pause_all", Action::PauseAll),
        ("resume_all", Action::ResumeAll),
        ("panic", Action::Panic),
    ];
    for (name, action) in simple {
        let push = Rc::clone(&push);
        table.set(
            name,
            lua.create_function(move |_, ()| push(action.clone()))?,
        )?;
    }
    let targeted: [(&str, Targeted); 4] = [
        ("start", Action::Start),
        ("stop", Action::Stop),
        ("pause", Action::Pause),
        ("resume", Action::Resume),
    ];
    for (name, make) in targeted {
        let (push, resolve) = (Rc::clone(&push), Rc::clone(&resolve));
        table.set(
            name,
            lua.create_function(move |_, cue: Value| push(make(resolve(cue)?.id)))?,
        )?;
    }
    {
        let (push, resolve) = (Rc::clone(&push), Rc::clone(&resolve));
        table.set(
            "load",
            lua.create_function(move |_, (cue, seconds): (Value, Option<f64>)| {
                push(Action::Load(resolve(cue)?.id, seconds.unwrap_or(0.0)))
            })?,
        )?;
    }
    {
        let push = Rc::clone(&push);
        table.set(
            "osc",
            lua.create_function(move |_, mut values: MultiValue| {
                let address = match values.pop_front() {
                    Some(Value::String(text)) => text.to_str()?.to_string(),
                    _ => return Err(mlua::Error::runtime("osc needs an address first")),
                };
                let mut args = Vec::new();
                for value in values {
                    args.push(match value {
                        Value::Integer(number) => Arg::Int(number),
                        Value::Number(number) => Arg::Float(number),
                        Value::Boolean(flag) => Arg::Bool(flag),
                        Value::String(text) => Arg::String(text.to_str()?.to_string()),
                        _ => {
                            return Err(mlua::Error::runtime(
                                "osc takes numbers, text and booleans",
                            ));
                        }
                    });
                }
                push(Action::Osc { address, args })
            })?,
        )?;
    }

    // Questions.
    let ask = |name: &str, answer: fn(&CueView) -> Value| -> mlua::Result<()> {
        let resolve = Rc::clone(&resolve);
        table.set(
            name,
            lua.create_function(move |_, cue: Value| Ok(answer(&resolve(cue)?)))?,
        )
    };
    ask("running", |cue| Value::Boolean(cue.running))?;
    ask("paused", |cue| Value::Boolean(cue.paused))?;
    ask("armed", |cue| Value::Boolean(cue.armed))?;
    ask("elapsed", |cue| Value::Number(cue.elapsed))?;
    ask("duration", |cue| Value::Number(cue.duration))?;
    {
        let find = Rc::clone(&find);
        table.set(
            "exists",
            lua.create_function(move |_, cue: Value| {
                Ok(match cue {
                    Value::String(text) => find(&text.to_str()?).is_some(),
                    Value::Integer(number) => find(&number.to_string()).is_some(),
                    Value::Number(number) => find(&number.to_string()).is_some(),
                    _ => false,
                })
            })?,
        )?;
    }
    for (name, pick) in [
        (
            "name",
            (|cue: &CueView| cue.name.clone()) as fn(&CueView) -> String,
        ),
        ("number", |cue: &CueView| cue.number.clone()),
        ("type", |cue: &CueView| cue.kind.clone()),
        ("phase", |cue: &CueView| cue.phase.clone()),
    ] {
        let resolve = Rc::clone(&resolve);
        table.set(
            name,
            lua.create_function(move |lua, cue: Value| lua.create_string(pick(&resolve(cue)?)))?,
        )?;
    }
    table.set("now", lua.create_function(move |_, ()| Ok(now))?)?;
    {
        let playhead = environment.playhead.clone();
        table.set(
            "playhead",
            lua.create_function(move |lua, ()| lua.create_string(&playhead))?,
        )?;
    }

    // Messages.
    let log = {
        let outcome = Rc::clone(outcome);
        lua.create_function(move |lua, values: MultiValue| {
            let line = values
                .iter()
                .map(|value| show(lua, value))
                .collect::<Vec<_>>()
                .join("\t");
            let mut outcome = outcome.borrow_mut();
            if outcome.log.len() < 1000 {
                outcome.log.push(line);
            }
            Ok(())
        })?
    };
    table.set("log", log.clone())?;
    lua.globals().set("print", log)?;
    {
        let outcome = Rc::clone(outcome);
        table.set(
            "notify",
            lua.create_function(move |_, text: String| {
                let mut outcome = outcome.borrow_mut();
                if outcome.notices.len() < 100 {
                    outcome.notices.push(text);
                }
                Ok(())
            })?,
        )?;
    }
    lua.globals().set("mazzalab", table)?;
    Ok(())
}

fn index(environment: &Environment, key: impl Fn(&CueView) -> &String) -> HashMap<String, usize> {
    let mut map = HashMap::new();
    for (at, cue) in environment.cues.iter().enumerate() {
        let key = key(cue);
        if !key.is_empty() {
            // The first of two with the same number or name is the one meant.
            map.entry(key.clone()).or_insert(at);
        }
    }
    map
}

/// A value as `print` shows it.
fn show(lua: &Lua, value: &Value) -> String {
    match value {
        Value::Nil => "nil".to_owned(),
        Value::Boolean(flag) => flag.to_string(),
        Value::Integer(number) => number.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.to_string_lossy().to_string(),
        other => lua
            .globals()
            .get::<mlua::Function>("tostring")
            .ok()
            .and_then(|tostring| tostring.call::<String>(other.clone()).ok())
            .unwrap_or_else(|| other.type_name().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(number: &str, name: &str, running: bool) -> CueView {
        CueView {
            id: CueId::new(),
            number: number.to_owned(),
            name: name.to_owned(),
            running,
            paused: false,
            armed: true,
            kind: "audio".to_owned(),
            phase: if running { "action" } else { "" }.to_owned(),
            elapsed: if running { 3.5 } else { 0.0 },
            duration: 10.0,
        }
    }

    fn environment() -> Environment {
        Environment {
            now: 12.5,
            playhead: "2".to_owned(),
            cues: vec![cue("1", "Intro", true), cue("2", "Scene", false)],
        }
    }

    #[test]
    fn a_script_asks_for_actions_in_order() {
        let environment = environment();
        let outcome = run(
            r#"
            mazzalab.start("2")
            if mazzalab.running("1") then mazzalab.stop("Intro") end
            mazzalab.go()
            mazzalab.osc("/cue/2/preWait", 1.5, "x", true, 3)
            mazzalab.log("at", mazzalab.now(), mazzalab.name(2))
            mazzalab.notify("done")
            "#,
            &environment,
        )
        .unwrap();
        assert_eq!(
            outcome.actions,
            vec![
                Action::Start(environment.cues[1].id),
                Action::Stop(environment.cues[0].id),
                Action::Go,
                Action::Osc {
                    address: "/cue/2/preWait".into(),
                    args: vec![
                        Arg::Float(1.5),
                        Arg::String("x".into()),
                        Arg::Bool(true),
                        Arg::Int(3)
                    ],
                },
            ]
        );
        assert_eq!(outcome.log, vec!["at\t12.5\tScene"]);
        assert_eq!(outcome.notices, vec!["done"]);
    }

    #[test]
    fn a_script_can_ask_how_far_a_cue_has_got() {
        let outcome = run(
            r#"
            mazzalab.log(mazzalab.type("1"), mazzalab.phase("1"), mazzalab.elapsed("1"),
                         mazzalab.duration("1"), mazzalab.paused("1"))
            mazzalab.log(mazzalab.phase("2") == "", mazzalab.elapsed("2"), mazzalab.playhead())
            if mazzalab.duration("1") - mazzalab.elapsed("1") < 7 then mazzalab.stop("1") end
            "#,
            &environment(),
        )
        .unwrap();
        assert_eq!(
            outcome.log,
            vec!["audio\taction\t3.5\t10\tfalse", "true\t0\t2"]
        );
        assert_eq!(outcome.actions.len(), 1);
    }

    #[test]
    fn a_cue_is_found_by_number_id_or_name() {
        let environment = environment();
        let id = environment.cues[1].id.to_string();
        let outcome = run(
            &format!(
                r#"mazzalab.start("{id}") mazzalab.start("Scene") mazzalab.start(2)
                   assert(mazzalab.exists(1) and not mazzalab.exists("nothing"))"#
            ),
            &environment,
        )
        .unwrap();
        assert_eq!(outcome.actions.len(), 3);
        let error = run(r#"mazzalab.start("nothing")"#, &environment).unwrap_err();
        assert!(error.to_string().contains("there is no cue"), "{error}");
    }

    #[test]
    fn nothing_outside_the_show_is_reachable() {
        let environment = Environment::default();
        for source in [
            "os.execute('x')",
            "io.open('x')",
            "require('os')",
            "dofile('x')",
            "load('return 1')()",
            "return math.random()",
            "debug.traceback()",
            "package.loaded",
            "string.dump(print)",
        ] {
            let error = run(source, &environment);
            assert!(error.is_err(), "{source} ran");
        }
        // The pure parts work.
        let outcome = run(
            "mazzalab.log(string.format('%05.1f', math.sqrt(2) * 10), #table.pack(1,2))",
            &environment,
        )
        .unwrap();
        assert_eq!(outcome.log, vec!["014.1\t2"]);
    }

    #[test]
    fn a_script_that_runs_away_is_stopped_by_counting_not_by_time() {
        let environment = Environment::default();
        let error = run("while true do end", &environment).unwrap_err();
        assert!(matches!(error, ScriptError::Budget), "{error}");
        let error = run(
            "local t = {} while true do t[#t+1] = ('x'):rep(1000) end",
            &environment,
        )
        .unwrap_err();
        assert!(
            matches!(error, ScriptError::Memory | ScriptError::Budget),
            "{error}"
        );
        let error = run("for i = 1, 20000 do mazzalab.go() end", &environment).unwrap_err();
        assert!(error.to_string().contains("too many actions"), "{error}");
    }

    #[test]
    fn a_script_is_checked_without_being_run() {
        assert!(check("lua", "mazzalab.go()").is_ok());
        assert!(check("", "x = 1").is_ok());
        assert!(matches!(
            check("python", "x"),
            Err(ScriptError::Language(_))
        ));
        let error = check("lua", "x = = 1").unwrap_err().to_string();
        assert!(error.starts_with("line 1:"), "{error}");
    }

    #[test]
    fn errors_say_which_line() {
        let error = run("\n\nerror('boom')", &Environment::default()).unwrap_err();
        assert_eq!(error.to_string(), "line 3: boom");
        let error = run("x = = 1", &Environment::default()).unwrap_err();
        assert!(!error.to_string().is_empty());
    }
}
