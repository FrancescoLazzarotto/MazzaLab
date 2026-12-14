//! A long show, run faster than real time: eight hours of the engine's own
//! clock with a cue sequence pressed over and over. The engine is
//! deterministic, so what this proves is exact: after every run nothing is
//! left running, scheduled or loaded, and the events are all taken, so
//! nothing grows with the length of the show.

use std::time::{Duration, Instant};

use mazzalab_core::{
    ContinueMode, Cue, CueId, CueKind, CueList, GroupCue, GroupMode, WaitCue, Workspace,
};
use mazzalab_engine::Engine;

const LIST: CueId = CueId::from_u128(1000);

fn secs(value: u64) -> Duration {
    Duration::from_secs(value)
}

fn wait(n: u128, seconds: u64) -> Cue {
    Cue::new(CueKind::Wait(WaitCue {
        duration: secs(seconds),
    }))
    .with_id(CueId::from_u128(n))
    .with_number(n.to_string())
}

/// A scene: waits chained by auto-follow, then a group of waits side by side
/// whose own children chain, then a last wait.
fn scene(first: u128) -> Vec<Cue> {
    let chain = |from: u128| {
        vec![
            wait(from, 3).with_continue(ContinueMode::AutoFollow),
            wait(from + 1, 2)
                .with_continue(ContinueMode::AutoContinue)
                .with_post_wait(secs(1)),
            wait(from + 2, 4),
        ]
    };
    vec![
        wait(first, 5).with_continue(ContinueMode::AutoFollow),
        Cue::new(CueKind::Group(GroupCue {
            mode: GroupMode::Timeline,
            children: chain(first + 100),
        }))
        .with_id(CueId::from_u128(first + 1))
        .with_number((first + 1).to_string())
        .with_continue(ContinueMode::AutoFollow),
        wait(first + 2, 6),
    ]
}

#[test]
fn eight_hours_of_a_show_leave_nothing_behind() {
    let mut cues = Vec::new();
    for scene_number in 0..10 {
        cues.extend(scene(1 + scene_number * 1000));
    }
    let first = cues[0].id;
    let mut workspace = Workspace::new("soak");
    workspace.cue_lists = vec![CueList::new("Main").with_id(LIST).with_cues(cues)];
    let mut engine = Engine::new(workspace);

    let started = Instant::now();
    let mut presses = 0_u64;
    let mut events = 0_usize;
    // A run is ten scenes; each GO starts the next scene's first cue, which
    // chains by itself. A run takes a few minutes of the show's own time.
    while engine.now() < Duration::from_secs(8 * 3600) {
        engine.set_playhead(LIST, Some(first)).unwrap();
        for _ in 0..10 {
            engine.go(LIST).unwrap();
            presses += 1;
            // The operator waits a minute before the next GO.
            let next = engine.now() + secs(60);
            engine.advance_to(next);
        }
        // And a few minutes of quiet before the next run.
        let quiet = engine.now() + secs(120);
        engine.advance_to(quiet);

        assert_eq!(engine.running_cues().count(), 0, "after {presses} GOs");
        assert_eq!(engine.loaded_cues().count(), 0);
        assert!(engine.next_deadline().is_none(), "a timer is left over");
        // What the outputs have not yet taken stays small if they take it.
        events += engine.take_events().len();
        assert!(engine.pending_events().is_empty());
    }
    assert!(presses >= 400, "{presses} GOs in eight hours");
    assert!(events > 4000, "{events} events");
    // Faster than real time by a very wide margin, even in a debug build.
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn the_same_show_run_twice_ends_the_same() {
    let run = || {
        let mut cues = scene(1);
        cues.extend(scene(2000));
        let mut workspace = Workspace::new("same");
        workspace.cue_lists = vec![CueList::new("Main").with_id(LIST).with_cues(cues)];
        let mut engine = Engine::new(workspace);
        let mut log = Vec::new();
        for _ in 0..6 {
            let _ = engine.go(LIST);
            let next = engine.now() + secs(7);
            engine.advance_to(next);
            log.extend(engine.take_events().into_iter().map(|e| format!("{e:?}")));
        }
        log
    };
    assert_eq!(run(), run());
}
