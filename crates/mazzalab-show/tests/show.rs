use std::time::Duration;

use mazzalab_core::{
    Container, ContinueMode, Cue, CueId, CueKind, CueList, GroupCue, GroupMode, WaitCue, Workspace,
};
use mazzalab_osc::{Arg, ReplyStatus, parse};
use mazzalab_show::{Command, Phase, SessionRequest, Show, ShowError};
use serde_json::json;

const LIST: CueId = CueId::from_u128(1000);

fn id(n: u128) -> CueId {
    CueId::from_u128(n)
}

fn wait(n: u128, seconds: u64) -> Cue {
    Cue::new(CueKind::Wait(WaitCue {
        duration: Duration::from_secs(seconds),
    }))
    .with_id(id(n))
    .with_number(n.to_string())
}

fn show() -> Show {
    let group = Cue::new(CueKind::Group(GroupCue {
        mode: GroupMode::Timeline,
        children: vec![wait(11, 1), wait(12, 2)],
    }))
    .with_id(id(10))
    .with_number("10");
    let mut workspace = Workspace::new("Test");
    workspace.cue_lists = vec![CueList::new("Main").with_id(LIST).with_cues(vec![
        wait(1, 5),
        wait(2, 5),
        group,
    ])];
    Show::new(workspace)
}

fn osc(show: &mut Show, address: &str, args: &[Arg]) -> mazzalab_show::OscOutcome {
    show.handle_osc(&parse(address, args).unwrap()).unwrap()
}

#[test]
fn transport_commands_drive_the_engine() {
    let mut show = show();
    show.execute(Command::Go { list: None }).unwrap();
    assert!(show.engine().is_active(id(1)));

    let status = show.status();
    assert_eq!(status.running.len(), 1);
    assert_eq!(status.running[0].phase, Phase::Action);
    assert_eq!(status.running[0].length, Some(5.0));
    assert_eq!(status.playheads[0].cue, Some(id(2)));

    show.execute(Command::Panic).unwrap();
    show.advance_to(Duration::from_secs(5));
    assert!(show.status().running.is_empty());
}

#[test]
fn set_playhead_finds_the_list_from_the_cue() {
    let mut show = show();
    show.execute(Command::SetPlayhead {
        list: None,
        cue: Some(id(10)),
    })
    .unwrap();
    assert_eq!(show.engine().playhead(LIST), Some(id(10)));
    assert_eq!(
        show.execute(Command::SetPlayhead {
            list: None,
            cue: Some(id(99))
        }),
        Err(ShowError::UnknownCue(id(99)))
    );
}

#[test]
fn edits_are_undoable_and_tracked() {
    let mut show = show();
    assert!(!show.is_dirty());
    let revision = show.revision();

    show.execute(Command::InsertCue {
        container: Container::List(LIST),
        index: Some(0),
        cue: wait(3, 1),
    })
    .unwrap();
    assert_eq!(show.workspace().cue_lists[0].cues[0].id, id(3));
    assert!(show.is_dirty());
    assert!(show.revision() > revision);

    let mut renamed = show.workspace().find_cue(id(1)).unwrap().clone();
    renamed.name = "Renamed".into();
    show.execute(Command::UpdateCue { cue: renamed }).unwrap();

    show.execute(Command::Undo).unwrap();
    assert_eq!(show.workspace().find_cue(id(1)).unwrap().name, "");
    show.execute(Command::Undo).unwrap();
    assert!(show.workspace().find_cue(id(3)).is_none());
    assert_eq!(show.execute(Command::Undo), Err(ShowError::NothingToUndo));

    show.execute(Command::Redo).unwrap();
    assert!(show.workspace().find_cue(id(3)).is_some());
    assert!(show.snapshot().can_redo);

    show.mark_saved();
    assert!(!show.is_dirty());
}

#[test]
fn invalid_edits_change_nothing() {
    let mut show = show();
    let before = show.workspace().clone();

    assert_eq!(
        show.execute(Command::InsertCue {
            container: Container::List(LIST),
            index: None,
            cue: wait(1, 1),
        }),
        Err(ShowError::DuplicateId(id(1)))
    );
    assert_eq!(
        show.execute(Command::InsertCue {
            container: Container::Group(id(1)),
            index: None,
            cue: wait(50, 1),
        }),
        Err(ShowError::NotAGroup(id(1)))
    );
    assert_eq!(
        show.execute(Command::MoveCue {
            cue: id(10),
            container: Container::Group(id(11)),
            index: None,
        }),
        Err(ShowError::InvalidMove)
    );
    let mut clash = show.workspace().find_cue(id(2)).unwrap().clone();
    clash.number = Some("1".into());
    assert_eq!(
        show.execute(Command::UpdateCue { cue: clash }),
        Err(ShowError::DuplicateNumber("1".into()))
    );
    assert_eq!(
        show.execute(Command::DeleteCueList { list: LIST }),
        Err(ShowError::LastCueList)
    );

    assert_eq!(show.workspace(), &before);
    assert!(!show.snapshot().can_undo);
}

#[test]
fn updating_a_group_keeps_its_children() {
    let mut show = show();
    let mut group = Cue::new(CueKind::Group(GroupCue::default()))
        .with_id(id(10))
        .with_number("10");
    group.name = "Storm".into();
    show.execute(Command::UpdateCue { cue: group }).unwrap();
    let group = show.workspace().find_cue(id(10)).unwrap();
    assert_eq!(group.name, "Storm");
    assert_eq!(group.children().len(), 2);
}

#[test]
fn move_cue_into_group() {
    let mut show = show();
    show.execute(Command::MoveCue {
        cue: id(1),
        container: Container::Group(id(10)),
        index: Some(1),
    })
    .unwrap();
    let group = show.workspace().find_cue(id(10)).unwrap();
    assert_eq!(group.children()[1].id, id(1));
    assert_eq!(show.workspace().cue_lists[0].cues.len(), 2);
}

#[test]
fn deleting_the_selection_clears_it() {
    let mut show = show();
    show.execute(Command::Select { cue: Some(id(2)) }).unwrap();
    show.execute(Command::DeleteCue { cue: id(2) }).unwrap();
    assert_eq!(show.selection(), None);
}

#[test]
fn snapshot_serializes_for_clients() {
    let value = serde_json::to_value(show().snapshot()).unwrap();
    assert_eq!(value["current_list"], json!(LIST.to_string()));
    assert_eq!(
        value["workspace"]["cue_lists"][0]["cues"][0]["type"],
        "wait"
    );
    let command: Command = serde_json::from_value(json!({"command": "go"})).unwrap();
    assert_eq!(command, Command::Go { list: None });
}

#[test]
fn osc_transport_and_cue_actions() {
    let mut show = show();
    let outcome = osc(&mut show, "/go", &[]);
    assert_eq!(outcome.status, ReplyStatus::Ok);
    assert!(!outcome.is_query);
    assert!(show.engine().is_active(id(1)));

    osc(&mut show, "/cue/2/start", &[]);
    assert!(show.engine().is_active(id(2)));
    osc(&mut show, "/cue/*/stop", &[]);
    assert_eq!(show.engine().running_cues().count(), 0);

    osc(&mut show, "/go/10", &[]);
    assert!(show.engine().is_active(id(10)));
    assert_eq!(show.engine().playhead(LIST), None);

    let error = osc(&mut show, "/cue/77/start", &[]);
    assert_eq!(error.status, ReplyStatus::Error);
}

#[test]
fn osc_load_undo_new_and_delete() {
    let mut show = show();
    // Load to a time: the next start picks up from there.
    osc(&mut show, "/cue/1/load", &[Arg::Float(2.0)]);
    assert_eq!(show.engine().loaded(id(1)), Some(Duration::from_secs(2)),);
    assert_eq!(
        osc(&mut show, "/cue/1/isLoaded", &[]).data,
        Some(json!(true))
    );

    // `/new` puts a cue after the selected one and selects it.
    osc(&mut show, "/select/1", &[]);
    let made = osc(&mut show, "/new", &[Arg::String("MIDI File".into())]);
    assert_eq!(made.status, ReplyStatus::Ok);
    let new_id: CueId = made.data.unwrap().as_str().unwrap().parse().unwrap();
    let list = &show.workspace().cue_lists[0];
    assert_eq!(list.cues[1].id, new_id);
    assert_eq!(list.cues[1].type_name(), "MIDI File");
    assert_eq!(show.selection(), Some(new_id));
    let refused = osc(&mut show, "/new", &[Arg::String("hologram".into())]);
    assert_eq!(refused.status, ReplyStatus::Error);

    // Delete by number, several at once with a pattern, and undo brings them back.
    osc(&mut show, "/delete/1", &[]);
    assert!(show.workspace().find_cue(id(1)).is_none());
    osc(&mut show, "/undo", &[]);
    assert!(show.workspace().find_cue(id(1)).is_some());
    osc(&mut show, "/redo", &[]);
    assert!(show.workspace().find_cue(id(1)).is_none());
    osc(&mut show, "/undo", &[]);
    assert_eq!(osc(&mut show, "/delete/77", &[]).status, ReplyStatus::Error);
}

#[test]
fn osc_targets_and_files_and_progress() {
    let mut show = show();
    let new_id = |show: &mut Show, kind: &str| -> CueId {
        osc(show, "/new", &[Arg::String(kind.into())])
            .data
            .unwrap()
            .as_str()
            .unwrap()
            .parse()
            .unwrap()
    };
    let fade = new_id(&mut show, "fade");
    let audio = new_id(&mut show, "audio");
    let by_id = |show: &mut Show, cue: CueId, property: &str| {
        osc(show, &format!("/cue_id/{cue}/{property}"), &[]).data
    };

    // A target by number or by id, read back either way.
    osc(
        &mut show,
        &format!("/cue_id/{fade}/cueTargetNumber"),
        &[Arg::Int(2)],
    );
    assert_eq!(
        by_id(&mut show, fade, "cueTargetID"),
        Some(json!(id(2).to_string()))
    );
    assert_eq!(by_id(&mut show, fade, "cueTargetNumber"), Some(json!("2")));
    assert_eq!(by_id(&mut show, fade, "hasCueTargets"), Some(json!(true)));
    let bad = osc(
        &mut show,
        &format!("/cue_id/{fade}/cueTargetNumber"),
        &[Arg::String("nope".into())],
    );
    assert_eq!(bad.status, ReplyStatus::Error);

    // A file, which forgets the length of the old one.
    osc(
        &mut show,
        &format!("/cue_id/{audio}/fileTarget"),
        &[Arg::String("media/rain.wav".into())],
    );
    assert_eq!(
        by_id(&mut show, audio, "fileTarget"),
        Some(json!("media/rain.wav"))
    );
    assert_eq!(by_id(&mut show, audio, "hasFileTargets"), Some(json!(true)));
    let none = osc(
        &mut show,
        &format!("/cue_id/{fade}/fileTarget"),
        &[Arg::String("x.wav".into())],
    );
    assert_eq!(none.status, ReplyStatus::Error);

    // Progress through a running cue, and where a cue sits.
    show.execute(Command::Start { cue: id(1) }).unwrap();
    show.advance_to(Duration::from_millis(2500));
    let percent = osc(&mut show, "/cue/1/percentActionElapsed", &[])
        .data
        .unwrap();
    assert!((percent.as_f64().unwrap() - 50.0).abs() < 1.0, "{percent}");
    assert_eq!(
        osc(&mut show, "/cue/11/parent", &[]).data,
        Some(json!(id(10).to_string()))
    );
    assert_eq!(
        osc(&mut show, "/cue/1/parent", &[]).data,
        Some(json!(LIST.to_string()))
    );
}

#[test]
fn osc_playback_properties_of_media_cues() {
    let mut show = show();
    let made = osc(&mut show, "/new", &[Arg::String("audio".into())]);
    let audio: CueId = made.data.unwrap().as_str().unwrap().parse().unwrap();
    let at = |property: &str| format!("/cue_id/{audio}/{property}");

    osc(&mut show, &at("startTime"), &[Arg::Float(1.5)]);
    osc(&mut show, &at("endTime"), &[Arg::Float(4.0)]);
    osc(&mut show, &at("rate"), &[Arg::Float(2.0)]);
    osc(&mut show, &at("playCount"), &[Arg::Int(3)]);
    osc(&mut show, &at("infiniteLoop"), &[Arg::Bool(true)]);
    for (property, value) in [
        ("startTime", json!(1.5)),
        ("endTime", json!(4.0)),
        ("rate", json!(2.0)),
        ("playCount", json!(3)),
        ("infiniteLoop", json!(true)),
    ] {
        assert_eq!(
            osc(&mut show, &at(property), &[]).data,
            Some(value),
            "{property}"
        );
    }
    // An increment, the end cleared by zero, and values that make no sense.
    osc(&mut show, &format!("{}/+", at("rate")), &[Arg::Float(0.5)]);
    assert_eq!(osc(&mut show, &at("rate"), &[]).data, Some(json!(2.5)));
    osc(&mut show, &at("endTime"), &[Arg::Float(0.0)]);
    assert_eq!(osc(&mut show, &at("endTime"), &[]).data, Some(json!(0.0)));
    assert_eq!(
        osc(&mut show, &at("rate"), &[Arg::Float(0.0)]).status,
        ReplyStatus::Error
    );
    assert_eq!(
        osc(&mut show, &at("playCount"), &[Arg::Float(f64::NAN)]).status,
        ReplyStatus::Error
    );
    // A cue that has no such property says so, and reads as unknown.
    let wait = osc(&mut show, "/cue/1/rate", &[Arg::Float(2.0)]);
    assert_eq!(wait.status, ReplyStatus::Error);
    assert_eq!(
        osc(&mut show, "/cue/1/rate", &[]).status,
        ReplyStatus::Error
    );
}

#[test]
fn osc_preview_asks_for_an_audition_and_changes_nothing() {
    let mut show = show();
    let made = osc(&mut show, "/new", &[Arg::String("audio".into())]);
    let audio: CueId = made.data.unwrap().as_str().unwrap().parse().unwrap();
    let revision = show.revision();
    let outcome = osc(&mut show, &format!("/cue_id/{audio}/preview"), &[]);
    assert_eq!(outcome.status, ReplyStatus::Ok);
    assert_eq!(outcome.audition, Some(audio));
    assert_eq!(show.revision(), revision);
    assert_eq!(
        osc(&mut show, "/cue/nonexistent/preview", &[]).status,
        ReplyStatus::Error
    );
}

#[test]
fn osc_text_stage_patch_and_light_properties() {
    let mut show = show();
    let new = |show: &mut Show, kind: &str| -> CueId {
        osc(show, "/new", &[Arg::String(kind.into())])
            .data
            .unwrap()
            .as_str()
            .unwrap()
            .parse()
            .unwrap()
    };
    let (text, light, network, wait) = (
        new(&mut show, "text"),
        new(&mut show, "light"),
        new(&mut show, "network"),
        new(&mut show, "wait"),
    );
    let at = |cue: CueId, property: &str| format!("/cue_id/{cue}/{property}");

    osc(
        &mut show,
        &at(text, "text"),
        &[Arg::String(
            "Hello
world"
                .into(),
        )],
    );
    assert_eq!(
        osc(&mut show, &at(text, "text"), &[]).data,
        Some(json!(
            "Hello
world"
        ))
    );
    // A stage and a patch are names; an empty one clears them.
    osc(&mut show, &at(text, "stage"), &[Arg::String("Side".into())]);
    assert_eq!(
        osc(&mut show, &at(text, "stage"), &[]).data,
        Some(json!("Side"))
    );
    osc(&mut show, &at(text, "stage"), &[Arg::String(String::new())]);
    assert_eq!(
        osc(&mut show, &at(text, "stage"), &[]).data,
        Some(json!(""))
    );
    osc(
        &mut show,
        &at(network, "patch"),
        &[Arg::String("desk".into())],
    );
    assert_eq!(
        osc(&mut show, &at(network, "patch"), &[]).data,
        Some(json!("desk"))
    );
    // A Light cue's lines, one a line, and whether it holds its look.
    osc(
        &mut show,
        &at(light, "commands"),
        &[Arg::String(
            "1 @ full
2 @ 50"
                .into(),
        )],
    );
    assert_eq!(
        osc(&mut show, &at(light, "commands"), &[]).data,
        Some(json!(
            "1 @ full
2 @ 50"
        ))
    );
    osc(&mut show, &at(light, "holdLook"), &[Arg::Bool(true)]);
    assert_eq!(
        osc(&mut show, &at(light, "holdLook"), &[]).data,
        Some(json!(true))
    );
    // Cues of another type have none of them.
    for property in ["text", "stage", "patch", "holdLook", "commands"] {
        assert_eq!(
            osc(&mut show, &at(wait, property), &[Arg::String("x".into())]).status,
            ReplyStatus::Error,
            "{property}"
        );
    }
}

#[test]
fn osc_levels_of_an_audio_cue_and_its_matrix() {
    let mut show = show();
    let made = osc(&mut show, "/new", &[Arg::String("audio".into())]);
    let audio: CueId = made.data.unwrap().as_str().unwrap().parse().unwrap();
    let at = |property: &str| format!("/cue_id/{audio}/{property}");

    // The main level is 0/0; with no matrix the routing is the default one.
    osc(&mut show, &at("level/0/0"), &[Arg::Float(-6.0)]);
    assert_eq!(
        osc(&mut show, &at("level/0/0"), &[]).data,
        Some(json!(-6.0))
    );
    assert_eq!(osc(&mut show, &at("level/1/1"), &[]).data, Some(json!(0.0)));
    assert_eq!(
        osc(&mut show, &at("level/1/2"), &[]).data,
        Some(json!(-120.0))
    );
    // Writing a crosspoint makes the matrix, keeping what the default had.
    osc(&mut show, &at("level/1/2"), &[Arg::Float(-3.0)]);
    osc(&mut show, &at("level/2/2"), &[Arg::Float(-120.0)]);
    assert_eq!(
        osc(&mut show, &at("level/1/2"), &[]).data,
        Some(json!(-3.0))
    );
    assert_eq!(osc(&mut show, &at("level/1/1"), &[]).data, Some(json!(0.0)));
    assert_eq!(
        osc(&mut show, &at("level/2/2"), &[]).data,
        Some(json!(-120.0))
    );
    osc(
        &mut show,
        &format!("{}/-", at("level/1/2")),
        &[Arg::Float(3.0)],
    );
    assert_eq!(
        osc(&mut show, &at("level/1/2"), &[]).data,
        Some(json!(-6.0))
    );
    // A matrix grows to reach a crosspoint beyond it.
    osc(&mut show, &at("level/3/4"), &[Arg::Float(0.0)]);
    assert_eq!(osc(&mut show, &at("level/3/4"), &[]).data, Some(json!(0.0)));
    // The master row and column are not separate levels here; and only
    // audio cues have them.
    for bad in ["level/0/1", "level/1/0", "level/x/1", "level/1/1/1"] {
        assert_eq!(
            osc(&mut show, &at(bad), &[Arg::Float(0.0)]).status,
            ReplyStatus::Error,
            "{bad}"
        );
    }
    assert_eq!(
        osc(&mut show, "/cue/1/level/0/0", &[Arg::Float(0.0)]).status,
        ReplyStatus::Error
    );
}

#[test]
fn live_properties_change_the_run_and_not_the_saved_show() {
    let mut show = show();
    osc(&mut show, "/cue/1/preWait", &[Arg::Float(1.0)]);
    osc(&mut show, "/cue/2/name", &[Arg::String("Saved".into())]);
    assert!(show.is_dirty());
    show.mark_saved();
    let revision = show.revision();

    // A live change is seen by the run and by clients, but it is not an
    // edit: the show is not unsaved, and the file would not have it.
    osc(&mut show, "/cue/1/preWait/live", &[Arg::Float(7.0)]);
    osc(&mut show, "/cue/2/name/live", &[Arg::String("Live".into())]);
    assert_eq!(
        show.workspace().find_cue(id(1)).unwrap().pre_wait,
        Duration::from_secs(7)
    );
    assert_eq!(show.workspace().find_cue(id(2)).unwrap().name, "Live");
    assert!(!show.is_dirty());
    assert!(show.revision() > revision);
    assert!(show.has_live_changes());
    let saved = show.saved_workspace();
    assert_eq!(
        saved.find_cue(id(1)).unwrap().pre_wait,
        Duration::from_secs(1)
    );
    assert_eq!(saved.find_cue(id(2)).unwrap().name, "Saved");
    drop(saved);

    // Live changes are not undone, and a second one keeps the first original.
    osc(&mut show, "/cue/1/preWait/live", &[Arg::Float(9.0)]);
    assert_eq!(
        show.saved_workspace().find_cue(id(1)).unwrap().pre_wait,
        Duration::from_secs(1)
    );

    // Editing a cue for real makes what it has the show's own; the others
    // stay live.
    osc(&mut show, "/cue/1/name", &[Arg::String("Edited".into())]);
    assert!(show.is_dirty());
    let saved = show.saved_workspace();
    assert_eq!(saved.find_cue(id(1)).unwrap().name, "Edited");
    assert_eq!(
        saved.find_cue(id(1)).unwrap().pre_wait,
        Duration::from_secs(9)
    );
    assert_eq!(saved.find_cue(id(2)).unwrap().name, "Saved");
    assert!(show.has_live_changes());
    drop(saved);

    // A cue that is not there is an error, and changes nothing.
    let outcome = osc(&mut show, "/cue/99/name/live", &[Arg::String("x".into())]);
    assert_ne!(outcome.status, ReplyStatus::Ok);
}

#[test]
fn osc_properties_read_and_write() {
    let mut show = show();
    let outcome = osc(&mut show, "/cue/1/preWait", &[]);
    assert!(outcome.is_query);
    assert_eq!(outcome.data, Some(json!(0.0)));

    osc(&mut show, "/cue/1/preWait", &[Arg::Float(1.5)]);
    osc(&mut show, "/cue/1/preWait/+", &[Arg::Int(1)]);
    assert_eq!(
        show.workspace().find_cue(id(1)).unwrap().pre_wait,
        Duration::from_secs_f64(2.5)
    );

    osc(&mut show, "/cue/1/name", &[Arg::String("Thunder".into())]);
    osc(&mut show, "/cue/1/flagged", &[Arg::String("yes".into())]);
    osc(&mut show, "/cue/1/continueMode/-", &[Arg::Int(1)]);
    osc(&mut show, "/cue/1/colorName", &[Arg::String("Red".into())]);
    let cue = show.workspace().find_cue(id(1)).unwrap();
    assert_eq!(cue.name, "Thunder");
    assert!(cue.flagged);
    assert_eq!(cue.continue_mode, ContinueMode::AutoFollow, "rolls over");
    assert_eq!(
        osc(&mut show, "/cue/1/colorName", &[]).data,
        Some(json!("red"))
    );

    osc(&mut show, "/cue/2/duration", &[Arg::Float(9.0)]);
    assert_eq!(
        osc(&mut show, "/cue/2/duration", &[]).data,
        Some(json!(9.0))
    );

    // Writes are undoable like any other edit.
    show.execute(Command::Undo).unwrap();
    assert_eq!(
        osc(&mut show, "/cue/2/duration", &[]).data,
        Some(json!(5.0))
    );

    assert_eq!(
        osc(&mut show, "/cue/1/type", &[Arg::String("x".into())]).status,
        ReplyStatus::Error
    );
    assert_eq!(
        osc(&mut show, "/cue/1/bogus", &[]).status,
        ReplyStatus::Error
    );
}

#[test]
fn osc_workspace_prefix_and_queries() {
    let mut show = show();
    let workspace_id = show.workspace().id.to_string();
    assert!(
        show.handle_osc(&parse("/workspace/other/go", &[]).unwrap())
            .is_none()
    );
    assert!(
        show.handle_osc(&parse(&format!("/workspace/{workspace_id}/go"), &[]).unwrap())
            .is_some()
    );
    assert!(
        show.handle_osc(&parse("/workspace/Test/stop", &[]).unwrap())
            .is_some()
    );

    let lists = osc(&mut show, "/cueLists", &[]).data.unwrap();
    assert_eq!(lists[0]["name"], "Main");
    assert_eq!(lists[0]["cues"][2]["type"], "Group");
    assert_eq!(lists[0]["cues"][2]["cues"][1]["number"], "12");

    let updates = osc(&mut show, "/updates", &[Arg::Int(1)]);
    assert_eq!(updates.session, Some(SessionRequest::Updates(true)));
}

#[test]
fn osc_selection_steps_through_the_list() {
    let mut show = show();
    osc(&mut show, "/select/next", &[]);
    assert_eq!(show.selection(), Some(id(1)));
    for _ in 0..3 {
        osc(&mut show, "/select/next", &[]);
    }
    assert_eq!(show.selection(), Some(id(11)), "descends into groups");
    osc(&mut show, "/select/previous", &[]);
    assert_eq!(show.selection(), Some(id(10)));
    assert_eq!(
        osc(&mut show, "/cue/selected/number", &[]).data,
        Some(json!("10"))
    );
}

#[test]
fn batch_is_one_undo_step_and_all_or_nothing() {
    let mut show = show();
    let before = show.workspace().clone();
    show.execute(Command::Batch {
        commands: vec![
            Command::DeleteCue { cue: id(1) },
            Command::InsertCue {
                container: Container::List(LIST),
                index: Some(0),
                cue: wait(20, 1),
            },
        ],
    })
    .unwrap();
    assert!(show.workspace().find_cue(id(1)).is_none());
    assert!(show.workspace().find_cue(id(20)).is_some());

    show.execute(Command::Undo).unwrap();
    assert_eq!(show.workspace(), &before);

    // The second edit fails (duplicate number), so the first is rolled back.
    let failed = show.execute(Command::Batch {
        commands: vec![
            Command::DeleteCue { cue: id(2) },
            Command::InsertCue {
                container: Container::List(LIST),
                index: None,
                cue: wait(21, 1).with_number("1"),
            },
        ],
    });
    assert_eq!(failed, Err(ShowError::DuplicateNumber("1".into())));
    assert_eq!(show.workspace(), &before);

    // Transport commands have no place in a batch.
    let failed = show.execute(Command::Batch {
        commands: vec![Command::Panic],
    });
    assert_eq!(failed, Err(ShowError::NotAnEdit));
}

#[test]
fn set_numbers_can_swap_and_shift_numbers() {
    let mut show = show();
    show.execute(Command::SetNumbers {
        numbers: vec![
            (id(1), Some("2".into())),
            (id(2), Some("1".into())),
            (id(10), None),
        ],
    })
    .unwrap();
    let number = |show: &Show, cue| show.workspace().find_cue(id(cue)).unwrap().number.clone();
    assert_eq!(number(&show, 1), Some("2".into()));
    assert_eq!(number(&show, 2), Some("1".into()));
    assert_eq!(number(&show, 10), None);

    // Colliding with a cue that keeps its number is refused.
    let failed = show.execute(Command::SetNumbers {
        numbers: vec![(id(1), Some("11".into()))],
    });
    assert_eq!(failed, Err(ShowError::DuplicateNumber("11".into())));
    assert_eq!(number(&show, 1), Some("2".into()));
}

#[test]
fn media_info_is_not_an_edit() {
    use mazzalab_core::AudioCue;

    let mut workspace = Workspace::new("Media");
    let cue = Cue::new(CueKind::Audio(AudioCue {
        file: Some("a.wav".into()),
        ..AudioCue::default()
    }))
    .with_id(id(1));
    workspace.cue_lists[0].cues.push(cue);
    let mut show = Show::new(workspace);
    let revision = show.revision();

    assert!(show.set_media_info(id(1), Some(Duration::from_secs(3)), Some(2)));
    assert!(!show.is_dirty());
    assert!(show.revision() > revision);
    assert!(show.execute(Command::Undo).is_err());
    let CueKind::Audio(audio) = &show.workspace().find_cue(id(1)).unwrap().kind else {
        panic!("not an audio cue");
    };
    assert_eq!(audio.media_duration, Some(Duration::from_secs(3)));
    assert_eq!(audio.media_channels, Some(2));
    // Telling it the same thing again changes nothing.
    assert!(!show.set_media_info(id(1), Some(Duration::from_secs(3)), Some(2)));
}

#[test]
fn load_command_shows_in_the_status_until_the_cue_starts() {
    let mut show = show();
    show.execute(Command::Load {
        cue: id(1),
        time: 2.5,
    })
    .unwrap();
    let status = show.status();
    assert_eq!(status.loaded.len(), 1);
    assert_eq!((status.loaded[0].cue, status.loaded[0].time), (id(1), 2.5));

    show.execute(Command::Start { cue: id(1) }).unwrap();
    let status = show.status();
    assert!(status.loaded.is_empty());
    assert_eq!(status.running[0].elapsed, 2.5);

    // Times that make no sense are refused, unknown cues too.
    assert!(
        show.execute(Command::Load {
            cue: id(2),
            time: -1.0
        })
        .is_err()
    );
    assert!(
        show.execute(Command::Load {
            cue: id(99),
            time: 1.0
        })
        .is_err()
    );
}

#[test]
fn carts_are_cue_lists_marked_as_such() {
    let mut show = show();
    show.execute(Command::AddCueList {
        name: "Spot effects".into(),
        cart: true,
    })
    .unwrap();
    // Older clients leave the flag out and get a plain list.
    let plain: Command =
        serde_json::from_value(json!({ "command": "add_cue_list", "name": "Act 2" })).unwrap();
    show.execute(plain).unwrap();

    let lists = &show.workspace().cue_lists;
    assert_eq!(
        lists
            .iter()
            .map(|list| (list.name.as_str(), list.cart))
            .collect::<Vec<_>>(),
        [("Main", false), ("Spot effects", true), ("Act 2", false)]
    );
    // The flag is only written when set.
    let saved = serde_json::to_value(show.workspace()).unwrap();
    assert!(saved["cue_lists"][0].get("cart").is_none());
    assert_eq!(saved["cue_lists"][1]["cart"], true);
}

#[test]
fn osc_triggers_start_the_cues_whose_address_matches() {
    let mut show = show();
    for (cue, address) in [(1, "/scene/*/go"), (2, "/scene/2/go")] {
        let mut cue = show.workspace().find_cue(id(cue)).unwrap().clone();
        cue.triggers.osc = Some(address.into());
        show.execute(Command::UpdateCue { cue }).unwrap();
    }

    assert_eq!(show.osc_trigger("/lights/1"), 0);
    assert_eq!(show.osc_trigger("/scene/2/go"), 2);
    assert!(show.engine().is_active(id(1)) && show.engine().is_active(id(2)));
    show.execute(Command::StopAll).unwrap();
    show.advance_to(Duration::from_secs(1));
    assert_eq!(show.osc_trigger("/scene/7/go"), 1);
    assert!(show.engine().is_active(id(1)) && !show.engine().is_active(id(2)));
}

#[test]
fn fading_a_cue_out_is_a_command_and_not_an_edit() {
    use mazzalab_core::AudioCue;

    let mut workspace = Workspace::new("Fade");
    workspace.settings.panic_duration = Duration::from_secs(4);
    workspace.cue_lists[0]
        .cues
        .push(Cue::new(CueKind::Audio(AudioCue::default())).with_id(id(1)));
    let mut show = Show::new(workspace);
    show.execute(Command::Start { cue: id(1) }).unwrap();
    show.take_events();

    // Without a duration it takes the show's panic fade.
    show.execute(Command::FadeOut {
        cue: id(1),
        duration: None,
    })
    .unwrap();
    assert!(show.take_events().iter().any(|event| matches!(
        event.kind,
        mazzalab_engine::EventKind::FadingOut { fade, .. } if fade == Duration::from_secs(4)
    )));
    assert!(!show.is_dirty() && show.execute(Command::Undo).is_err());
    // Nonsense is refused, and so is a cue that does not exist.
    assert!(
        show.execute(Command::FadeOut {
            cue: id(1),
            duration: Some(-1.0)
        })
        .is_err()
    );
    assert!(
        show.execute(Command::FadeOut {
            cue: id(99),
            duration: None
        })
        .is_err()
    );
    // As JSON, the way clients send it.
    let command: Command =
        serde_json::from_value(json!({"command": "fade_out", "cue": id(1)})).unwrap();
    assert!(matches!(command, Command::FadeOut { duration: None, .. }));
}

#[test]
fn a_locked_cue_cannot_be_changed_moved_or_deleted_but_still_runs() {
    let mut show = show();
    let mut locked = show.workspace().find_cue(id(1)).unwrap().clone();
    locked.locked = true;
    show.execute(Command::UpdateCue {
        cue: locked.clone(),
    })
    .unwrap();

    // Nothing that changes it goes through.
    let mut renamed = locked.clone();
    renamed.name = "Other".into();
    assert_eq!(
        show.execute(Command::UpdateCue { cue: renamed }),
        Err(ShowError::Locked(id(1)))
    );
    assert_eq!(
        show.execute(Command::DeleteCue { cue: id(1) }),
        Err(ShowError::Locked(id(1)))
    );
    assert_eq!(
        show.execute(Command::MoveCue {
            cue: id(1),
            container: Container::List(LIST),
            index: Some(2),
        }),
        Err(ShowError::Locked(id(1)))
    );
    assert_eq!(
        show.execute(Command::SetNumbers {
            numbers: vec![(id(1), Some("9".into()))],
        }),
        Err(ShowError::Locked(id(1)))
    );
    // A batch with it in is refused whole.
    let before = show.workspace().clone();
    assert!(
        show.execute(Command::Batch {
            commands: vec![
                Command::DeleteCue { cue: id(2) },
                Command::DeleteCue { cue: id(1) },
            ],
        })
        .is_err()
    );
    assert_eq!(show.workspace(), &before);

    // It still runs.
    show.execute(Command::Go { list: None }).unwrap();
    assert!(show.engine().is_active(id(1)));

    // An update that unlocks it is how it is let go.
    let mut open = locked;
    open.locked = false;
    open.name = "Other".into();
    show.execute(Command::UpdateCue { cue: open }).unwrap();
    show.execute(Command::DeleteCue { cue: id(1) }).unwrap();
}

#[test]
fn a_locked_group_keeps_its_cues_where_they_are() {
    let mut show = show();
    let mut group = show.workspace().find_cue(id(10)).unwrap().clone();
    group.locked = true;
    show.execute(Command::UpdateCue { cue: group }).unwrap();

    assert_eq!(
        show.execute(Command::DeleteCue { cue: id(11) }),
        Err(ShowError::Locked(id(10)))
    );
    assert_eq!(
        show.execute(Command::InsertCue {
            container: Container::Group(id(10)),
            index: None,
            cue: wait(30, 1),
        }),
        Err(ShowError::Locked(id(10)))
    );
    assert_eq!(
        show.execute(Command::MoveCue {
            cue: id(1),
            container: Container::Group(id(10)),
            index: None,
        }),
        Err(ShowError::Locked(id(10)))
    );
    // Deleting the whole group, with a locked one in it or being it, is refused too.
    assert_eq!(
        show.execute(Command::DeleteCue { cue: id(10) }),
        Err(ShowError::Locked(id(10)))
    );
    // A cue outside is free.
    show.execute(Command::DeleteCue { cue: id(2) }).unwrap();
}
