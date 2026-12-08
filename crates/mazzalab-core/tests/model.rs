use std::time::Duration;

use mazzalab_core::{
    ActionLength, AudioCue, ContinueMode, Cue, CueId, CueKind, CueList, FadeCue, GroupCue,
    GroupMode, Issue, MidiCue, MidiMessage, VideoCue, WaitCue, Workspace, validate,
};

fn secs(value: f64) -> Duration {
    Duration::from_secs_f64(value)
}

fn sample_workspace() -> Workspace {
    let music = Cue::new(CueKind::Audio(AudioCue {
        file: Some("audio/overture.wav".into()),
        media_duration: Some(secs(90.0)),
        ..AudioCue::default()
    }))
    .with_id(CueId::from_u128(1))
    .with_number("1")
    .with_name("Overture")
    .with_post_wait(secs(2.5))
    .with_continue(ContinueMode::AutoContinue);

    let fade = Cue::new(CueKind::Fade(FadeCue {
        duration: secs(5.0),
        level_db: Some(-60.0),
        stop_target_when_done: true,
        ..FadeCue::default()
    }))
    .with_number("2")
    .with_target(music.id);

    let group = Cue::new(CueKind::Group(GroupCue {
        mode: GroupMode::Timeline,
        children: vec![
            Cue::new(CueKind::Midi(MidiCue {
                patch: None,
                message: MidiMessage::ProgramChange {
                    channel: 1,
                    program: 12,
                },
            })),
            Cue::new(CueKind::Memo).with_pre_wait(secs(1.0)),
        ],
    }))
    .with_number("3");

    let mut workspace = Workspace::new("Test show");
    workspace.cue_lists[0].cues = vec![music, fade, group];
    workspace
}

#[test]
fn workspace_round_trips_through_json() {
    let workspace = sample_workspace();
    let json = serde_json::to_string_pretty(&workspace).unwrap();
    let back: Workspace = serde_json::from_str(&json).unwrap();
    assert_eq!(back, workspace);
}

#[test]
fn cue_json_is_flat_and_uses_seconds() {
    let cue = Cue::new(CueKind::Wait(WaitCue {
        duration: secs(1.5),
    }))
    .with_id(CueId::from_u128(7))
    .with_number("7")
    .with_pre_wait(secs(0.25));

    let value = serde_json::to_value(&cue).unwrap();
    assert_eq!(value["type"], "wait");
    assert_eq!(value["duration"], 1.5);
    assert_eq!(value["pre_wait"], 0.25);
    assert_eq!(value["armed"], true);
    // Default values are omitted to keep files small and diffs readable.
    assert!(value.get("post_wait").is_none());
    assert!(value.get("flagged").is_none());
}

#[test]
fn minimal_cue_json_gets_defaults() {
    let id = CueId::from_u128(42);
    let cue: Cue = serde_json::from_str(&format!(r#"{{"id":"{id}","type":"memo"}}"#)).unwrap();
    assert!(cue.armed);
    assert_eq!(cue.continue_mode, ContinueMode::DoNotContinue);
    assert_eq!(cue.kind, CueKind::Memo);
}

#[test]
fn negative_times_are_rejected() {
    let id = CueId::from_u128(42);
    let json = format!(r#"{{"id":"{id}","type":"memo","pre_wait":-1.0}}"#);
    assert!(serde_json::from_str::<Cue>(&json).is_err());
}

#[test]
fn audio_length_accounts_for_trim_loops_and_rate() {
    let audio = |cue: AudioCue| CueKind::Audio(cue).action_length();

    assert_eq!(audio(AudioCue::default()), ActionLength::UntilReported);
    assert_eq!(
        audio(AudioCue {
            media_duration: Some(secs(10.0)),
            start_time: secs(2.0),
            play_count: 2,
            rate: 2.0,
            ..AudioCue::default()
        }),
        ActionLength::Fixed(secs(8.0))
    );
    assert_eq!(
        audio(AudioCue {
            media_duration: Some(secs(10.0)),
            infinite_loop: true,
            ..AudioCue::default()
        }),
        ActionLength::UntilStopped
    );
}

#[test]
fn held_video_runs_until_stopped() {
    let video = CueKind::Video(VideoCue {
        media_duration: Some(secs(3.0)),
        hold_at_end: true,
        ..VideoCue::default()
    });
    assert_eq!(video.action_length(), ActionLength::UntilStopped);
}

#[test]
fn zero_length_actions_are_instant() {
    assert_eq!(
        CueKind::Wait(WaitCue::default()).action_length(),
        ActionLength::Instant
    );
    assert_eq!(CueKind::Memo.action_length(), ActionLength::Instant);
    assert_eq!(
        CueKind::Group(GroupCue::default()).action_length(),
        ActionLength::UntilChildrenComplete
    );
}

#[test]
fn find_helpers_reach_nested_cues() {
    let mut workspace = sample_workspace();
    let nested = workspace.cue_lists[0].cues[2].children()[1].id;

    assert_eq!(workspace.cues().count(), 5);
    assert_eq!(workspace.find_cue(nested).unwrap().type_name(), "Memo");
    assert_eq!(workspace.find_by_number("2").unwrap().type_name(), "Fade");

    workspace.find_cue_mut(nested).unwrap().name = "Renamed".into();
    assert_eq!(
        workspace.find_cue(nested).unwrap().display_name(),
        "Renamed"
    );
}

#[test]
fn valid_workspace_has_no_issues() {
    assert_eq!(validate(&sample_workspace()), Vec::new());
}

#[test]
fn validate_reports_structural_problems() {
    let missing = CueId::from_u128(99);
    let stop_without_target = Cue::new(CueKind::Stop).with_number("5");
    let stop_id = stop_without_target.id;
    let dangling = Cue::new(CueKind::Start).with_target(missing);
    let dangling_id = dangling.id;
    let bad_rate = Cue::new(CueKind::Audio(AudioCue {
        rate: 0.0,
        ..AudioCue::default()
    }))
    .with_number("5");
    let bad_rate_id = bad_rate.id;

    let mut workspace = Workspace::new("Broken");
    workspace
        .cue_lists
        .push(CueList::new("Second").with_cues(vec![stop_without_target, dangling, bad_rate]));

    let issues = validate(&workspace);
    assert!(issues.contains(&Issue::DuplicateNumber("5".into())));
    assert!(issues.contains(&Issue::MissingTarget {
        cue: stop_id,
        kind: "Stop"
    }));
    assert!(issues.contains(&Issue::DanglingTarget {
        cue: dangling_id,
        target: missing
    }));
    assert!(issues.contains(&Issue::InvalidRate(bad_rate_id)));
}

#[test]
fn tree_edits_insert_remove_and_locate() {
    use mazzalab_core::Container;

    let mut workspace = sample_workspace();
    let list = workspace.cue_lists[0].id;
    let group = workspace.cue_lists[0].cues[2].id;
    let first = workspace.cue_lists[0].cues[0].id;

    assert_eq!(workspace.locate(first), Some((Container::List(list), 0)));
    assert_eq!(workspace.list_of(first).map(|l| l.id), Some(list));

    // Move the first cue into the group, at the front.
    let (_, _, cue) = workspace.remove_cue(first).unwrap();
    workspace
        .insert_cue(Container::Group(group), Some(0), cue)
        .unwrap();
    assert_eq!(workspace.locate(first), Some((Container::Group(group), 0)));
    assert_eq!(workspace.cue_lists[0].cues.len(), 2);

    // A group cannot be moved into itself: once removed it no longer exists.
    let (container, index, removed) = workspace.remove_cue(group).unwrap();
    let back = workspace
        .insert_cue(Container::Group(group), None, removed)
        .unwrap_err();
    workspace.insert_cue(container, Some(index), *back).unwrap();
    assert!(workspace.find_cue(group).is_some());
    assert_eq!(workspace.cues().count(), 5);
}

#[test]
fn wall_clock_triggers_read_their_time_and_days() {
    use mazzalab_core::{WallClockTrigger, Weekday};
    let at = |time: &str| WallClockTrigger {
        time: time.into(),
        ..WallClockTrigger::default()
    };
    assert_eq!(at("19:30").seconds(), Some(19 * 3600 + 30 * 60));
    assert_eq!(at("07:05:09").seconds(), Some(7 * 3600 + 5 * 60 + 9));
    assert_eq!(at(" 0:00 ").seconds(), Some(0));
    for wrong in ["24:00", "12:60", "12", "12:30:5", "1:2:3:4", "ab:cd", ""] {
        assert_eq!(at(wrong).seconds(), None, "{wrong}");
    }
    assert!(at("10:00").on(Weekday::Sunday));
    let weekend = WallClockTrigger {
        time: "10:00".into(),
        days: vec![Weekday::Saturday, Weekday::Sunday],
        ..WallClockTrigger::default()
    };
    assert!(weekend.on(Weekday::Sunday) && !weekend.on(Weekday::Monday));
    assert_eq!(Weekday::from_monday(6), Weekday::Sunday);
    let json = serde_json::to_value(&weekend).unwrap();
    assert_eq!(
        json,
        serde_json::json!({ "time": "10:00", "days": ["saturday", "sunday"] })
    );
}

#[test]
fn wall_clock_triggers_can_be_limited_to_a_run_of_dates() {
    use mazzalab_core::{WallClockTrigger, parse_date};
    let run = |from: Option<&str>, until: Option<&str>| WallClockTrigger {
        time: "20:00".into(),
        from: from.map(Into::into),
        until: until.map(Into::into),
        ..WallClockTrigger::default()
    };
    let season = run(Some("2026-12-10"), Some("2027-01-05"));
    assert!(!season.within((2026, 12, 9)));
    assert!(season.within((2026, 12, 10)) && season.within((2027, 1, 5)));
    assert!(!season.within((2027, 1, 6)));
    assert!(run(None, None).within((1999, 1, 1)));
    assert!(run(Some("2026-12-10"), None).within((2030, 1, 1)));
    assert!(run(None, Some("2026-12-10")).within((2020, 1, 1)));
    // A date that does not read makes it never fire.
    assert!(!run(Some("soon"), None).within((2026, 12, 10)));
    assert!(!run(None, Some("2026-02-30")).within((2026, 1, 1)));
    for wrong in [
        "2026-13-01",
        "2026-02-29",
        "2026-2-1",
        "26-02-01",
        "2026-02",
        "2026-02-01-1",
        "",
        "2026/02/01",
    ] {
        assert_eq!(parse_date(wrong), None, "{wrong}");
    }
    assert_eq!(parse_date("2028-02-29"), Some((2028, 2, 29)));
    assert_eq!(parse_date(" 2026-12-07 "), Some((2026, 12, 7)));
    // Kept in the file only when set.
    let json = serde_json::to_value(run(None, Some("2027-01-05"))).unwrap();
    assert_eq!(
        json,
        serde_json::json!({ "time": "20:00", "until": "2027-01-05" })
    );
}

#[test]
fn a_cue_kind_can_be_made_from_its_name() {
    use mazzalab_core::CueKind;
    for kind in [
        CueKind::Audio(Default::default()),
        CueKind::Start,
        CueKind::Goto,
        CueKind::Memo,
    ] {
        let made = CueKind::from_type_name(kind.type_name())
            .unwrap_or_else(|| panic!("{}", kind.type_name()));
        assert_eq!(made.type_name(), kind.type_name());
    }
    assert_eq!(
        CueKind::from_type_name("  midi_file ").unwrap().type_name(),
        "MIDI File"
    );
    assert_eq!(
        CueKind::from_type_name("GO TO").unwrap().type_name(),
        "Go To"
    );
    assert!(CueKind::from_type_name("hologram").is_none());
    assert!(CueKind::from_type_name("").is_none());
}

#[test]
fn the_msc_device_id_is_kept_only_when_set() {
    use mazzalab_core::WorkspaceSettings;
    let mut settings = WorkspaceSettings::default();
    assert!(
        serde_json::to_value(&settings)
            .unwrap()
            .get("msc_device_id")
            .is_none()
    );
    settings.msc_device_id = Some(5);
    let json = serde_json::to_string(&settings).unwrap();
    let back: WorkspaceSettings = serde_json::from_str(&json).unwrap();
    assert_eq!(back.msc_device_id, Some(5));
    // Shows saved before the setting existed still load.
    let old: WorkspaceSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(old.msc_device_id, None);
}

#[test]
fn templates_round_trip_with_their_cue() {
    use mazzalab_core::{Cue, CueKind, CueTemplate, WorkspaceSettings};
    let mut settings = WorkspaceSettings::default();
    assert!(
        serde_json::to_value(&settings)
            .unwrap()
            .get("cue_templates")
            .is_none()
    );
    settings.cue_templates.push(CueTemplate {
        name: "Blackout".into(),
        cue: Cue::new(CueKind::Memo).with_name("Blackout"),
    });
    let back: WorkspaceSettings =
        serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
    assert_eq!(back.cue_templates, settings.cue_templates);
    let old: WorkspaceSettings = serde_json::from_str("{}").unwrap();
    assert!(old.cue_templates.is_empty());
}

#[test]
fn normalization_brings_files_to_the_target_within_limits() {
    let mut audio = mazzalab_core::AudioSettings::default();
    assert_eq!(audio.normalize_gain(Some(-30.0)), 0.0);
    audio.normalize_lufs = Some(-23.0);
    assert_eq!(audio.normalize_gain(Some(-30.0)), 7.0);
    assert_eq!(audio.normalize_gain(Some(-14.0)), -9.0);
    assert_eq!(audio.normalize_gain(None), 0.0);
    // A nearly silent file is not pushed up without bound.
    assert_eq!(
        audio.normalize_gain(Some(-80.0)),
        mazzalab_core::MAX_NORMALIZE_DB
    );
}

#[test]
fn output_channels_are_optional_and_keep_their_settings() {
    // A show saved before there were output channels still opens, with none.
    let old: mazzalab_core::AudioSettings = serde_json::from_str(r#"{"master_db": -3.0}"#).unwrap();
    assert!(old.channels.is_empty());
    assert!(!serde_json::to_string(&old).unwrap().contains("channels"));

    let audio = mazzalab_core::AudioSettings {
        channels: vec![
            mazzalab_core::OutputChannel {
                name: "Front left".into(),
                delay_ms: 12.5,
                ..Default::default()
            },
            mazzalab_core::OutputChannel {
                mute: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let json = serde_json::to_string(&audio).unwrap();
    let back: mazzalab_core::AudioSettings = serde_json::from_str(&json).unwrap();
    assert_eq!(back, audio);
    // A channel only has to say what is not neutral.
    let sparse: mazzalab_core::AudioSettings =
        serde_json::from_str(r#"{"channels": [{"mute": true}, {}]}"#).unwrap();
    assert!(!sparse.channels[0].is_neutral());
    assert!(sparse.channels[1].is_neutral());
}

#[test]
fn output_effects_round_trip_and_fill_in_what_is_missing() {
    use mazzalab_core::{AudioSettings, EffectKind, EqShape};
    let audio: AudioSettings = serde_json::from_str(
        r#"{"effects": [
            {"type": "limiter", "ceiling_db": -3.0},
            {"type": "compressor", "bypass": true},
            {"type": "eq", "bands": [{"shape": "high_pass", "frequency": 80.0}]}
        ]}"#,
    )
    .unwrap();
    assert_eq!(audio.effects.len(), 3);
    assert!(matches!(
        audio.effects[0].kind,
        EffectKind::Limiter { ceiling_db, release_ms } if ceiling_db == -3.0 && release_ms == 80.0
    ));
    assert!(audio.effects[1].bypass);
    assert!(matches!(
        audio.effects[1].kind,
        EffectKind::Compressor { ratio, .. } if ratio == 3.0
    ));
    let EffectKind::Eq { bands } = &audio.effects[2].kind else {
        panic!("not an EQ")
    };
    assert_eq!(bands[0].shape, EqShape::HighPass);
    assert_eq!(bands[0].q, 1.0);
    let again: AudioSettings =
        serde_json::from_str(&serde_json::to_string(&audio).unwrap()).unwrap();
    assert_eq!(again, audio);
    // Shows from before there were effects have none.
    assert!(
        serde_json::from_str::<AudioSettings>("{}")
            .unwrap()
            .effects
            .is_empty()
    );
}
