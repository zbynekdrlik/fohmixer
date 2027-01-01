use super::*;

fn spec(instance: &str, track: &str, prop: &str) -> SubSpec {
    SubSpec::new(
        instance,
        format!("live_set tracks[name={track}]"),
        prop,
        false,
    )
}

#[test]
fn a_hub_item_leaves_a_value_an_error_or_nothing() {
    assert_eq!(
        Slot::from_item(Some(json!(0.85)), Some("0.0 dB".into()), None, 12.0),
        Some(Slot::Value {
            value: json!(0.85),
            display: Some("0.0 dB".into()),
            at: 12.0
        })
    );
    assert_eq!(
        Slot::from_item(None, None, Some("not found".into()), 1.0),
        Some(Slot::Error("not found".into()))
    );
    assert_eq!(
        Slot::from_item(Some(json!(1)), None, Some("gone".into()), 1.0),
        Some(Slot::Error("gone".into())),
        "an error wins"
    );
    assert_eq!(Slot::from_item(None, None, None, 1.0), None);
    // A null from Live is a value (the hub keeps `null` apart from absent).
    assert!(
        Slot::from_item(Some(Value::Null), None, None, 1.0)
            .unwrap()
            .is_ready()
    );
}

#[test]
fn a_slot_reads_as_a_number_a_flag_or_a_display_string() {
    let volume = Slot::Value {
        value: json!(0.7),
        display: Some("-6.0 dB".into()),
        at: 5.0,
    };
    assert!(volume.is_ready() && !volume.is_error());
    assert_eq!(volume.number(), Some(0.7));
    assert_eq!(volume.flag(), None);
    assert_eq!(volume.display(), Some("-6.0 dB"));
    assert_eq!(volume.at(), Some(5.0));
    assert_eq!(volume.value(), Some(&json!(0.7)));
    let mute = Slot::Value {
        value: json!(true),
        display: None,
        at: 1.0,
    };
    assert_eq!(
        (mute.flag(), mute.number(), mute.display()),
        (Some(true), None, None)
    );
    for other in [Slot::Pending, Slot::Error("x".into())] {
        assert!(!other.is_ready());
        assert_eq!(other.is_error(), matches!(other, Slot::Error(_)));
        assert_eq!(
            (
                other.value(),
                other.number(),
                other.flag(),
                other.display(),
                other.at()
            ),
            (None, None, None, None, None)
        );
    }
}

#[test]
fn a_lost_connection_keeps_a_slots_value_as_stale() {
    let fresh = Slot::Value {
        value: json!(0.7),
        display: Some("-6.0 dB".into()),
        at: 5.0,
    };
    let stale = fresh.clone().into_stale();
    assert_eq!(
        stale,
        Slot::Stale {
            value: json!(0.7),
            display: Some("-6.0 dB".into()),
            at: 5.0
        }
    );
    // Shown and touched as before (L2)...
    assert!(stale.is_ready() && !stale.is_error());
    assert_eq!(Readiness::of_slot(&stale), Readiness::Ready);
    assert_eq!(
        (stale.number(), stale.display(), stale.at(), stale.value()),
        (Some(0.7), Some("-6.0 dB"), Some(5.0), Some(&json!(0.7)))
    );
    assert_eq!(
        Slot::Value {
            value: json!(true),
            display: None,
            at: 1.0
        }
        .into_stale()
        .flag(),
        Some(true)
    );
    // ...but not fresh: a meter and the status light take only a fresh one.
    assert!(fresh.is_fresh() && !stale.is_fresh());
    assert_eq!(fresh.fresh_number(), Some(0.7));
    assert_eq!(stale.fresh_number(), None);
    assert_eq!(stale.clone().into_stale(), stale, "stale stays stale");
    // Without a value there is nothing to keep.
    for other in [Slot::Pending, Slot::Error("gone".into())] {
        assert_eq!(other.clone().into_stale(), other);
        assert!(!other.is_fresh());
        assert_eq!(other.fresh_number(), None);
    }
    assert_eq!(
        Slot::Value {
            value: json!("text"),
            display: None,
            at: 1.0
        }
        .fresh_number(),
        None,
        "a fresh value that is no number"
    );
}

#[test]
fn a_page_switch_waits_while_connected_and_keeps_a_known_value_during_an_outage() {
    let fresh = Slot::Value {
        value: json!(0.7),
        display: Some("-6.0 dB".into()),
        at: 5.0,
    };
    let stale = fresh.clone().into_stale();
    // The hub connected: a key subscribed now waits for its fresh value
    // (I8), one unsubscribed has nothing to keep it current.
    for slot in [fresh.clone(), stale.clone(), Slot::Error("gone".into())] {
        assert_eq!(slot.rewanted(true), Slot::Pending);
    }
    // During an outage, added or removed: a known value is kept (L2).
    assert_eq!(fresh.clone().rewanted(false), stale);
    assert_eq!(stale.clone().rewanted(false), stale);
    assert!(fresh.rewanted(false).is_ready(), "it still takes touches");
    assert_eq!(
        Slot::Pending.rewanted(false),
        Slot::Pending,
        "nothing known"
    );
    assert_eq!(
        Slot::Error("gone".into()).rewanted(false),
        Slot::Error("gone".into())
    );
}

#[test]
fn a_subscriptions_write_key_drops_its_display_flag() {
    let volume = SubSpec::new(
        "band",
        "live_set  tracks[name=Hand1 #] mixer_device volume".into(),
        "value",
        true,
    );
    assert_eq!(
        write_key(&volume.key()),
        fohmixer_proto::client::set_key(&volume.instance, &volume.target, &volume.prop)
    );
    assert_eq!(
        write_key("band|live_set tracks 1|mute|false"),
        "band|live_set tracks 1|mute"
    );
    assert_eq!(write_key("no-bar"), "no-bar");
}

#[test]
fn the_wanted_set_subscribes_each_key_once_and_releases_the_rest() {
    let mut wanted = Wanted::default();
    assert!(wanted.is_empty());
    let mute = spec("band", "A", "mute");
    let change = wanted.replace(vec![mute.clone(), mute.clone(), spec("band", "B", "solo")]);
    assert_eq!(change.removed, Vec::<String>::new());
    assert_eq!(change.added, [mute.clone(), spec("band", "B", "solo")]);
    assert_eq!(wanted.len(), 2, "two binds of one key are one subscription");
    assert!(!wanted.is_empty());
    // The same set again changes nothing.
    assert_eq!(
        wanted.replace(vec![spec("band", "B", "solo"), mute.clone()]),
        Change::default()
    );
    // A new page: B leaves (one unsub), C comes.
    let change = wanted.replace(vec![mute.clone(), spec("master", "C", "mute")]);
    assert_eq!(change.removed, [spec("band", "B", "solo").key()]);
    assert_eq!(change.added, [spec("master", "C", "mute")]);
    assert_eq!(wanted.specs(), [mute.clone(), spec("master", "C", "mute")]);
    // Everything leaves.
    let change = wanted.replace(Vec::new());
    assert_eq!(
        change.removed,
        [mute.key(), spec("master", "C", "mute").key()]
    );
    assert!(change.added.is_empty() && wanted.is_empty());
}

#[test]
fn a_key_is_wanted_until_its_page_goes() {
    let mut wanted = Wanted::default();
    let mute = spec("band", "A", "mute");
    assert!(!wanted.contains(&mute.key()), "nothing wanted yet");
    wanted.replace(vec![mute.clone()]);
    assert!(wanted.contains(&mute.key()));
    assert!(!wanted.contains(&spec("band", "B", "mute").key()));
    wanted.replace(vec![spec("band", "B", "mute")]);
    assert!(!wanted.contains(&mute.key()), "its page went");
}

#[test]
fn the_wanted_keys_of_one_instance() {
    let mut wanted = Wanted::default();
    wanted.replace(vec![
        spec("band", "A", "mute"),
        spec("master", "C", "mute"),
        spec("band", "B", "solo"),
    ]);
    assert_eq!(
        wanted.keys_of(Some("band")),
        [
            spec("band", "A", "mute").key(),
            spec("band", "B", "solo").key()
        ]
    );
    assert_eq!(
        wanted.keys_of(Some("master")),
        [spec("master", "C", "mute").key()]
    );
    assert!(wanted.keys_of(Some("other")).is_empty());
    assert_eq!(wanted.keys_of(None).len(), 3);
}

#[test]
fn badges_are_offline_busy_or_online() {
    let view = |online, busy| InstanceView {
        online,
        busy,
        set_name: String::new(),
        linked: false,
        script_missing: false,
        smixer: false,
        not_playing: None,
    };
    assert_eq!(Badge::of(&view(false, false)), Badge::Offline);
    assert_eq!(Badge::of(&view(false, true)), Badge::Offline);
    assert_eq!(Badge::of(&view(true, true)), Badge::Busy);
    assert_eq!(Badge::of(&view(true, false)), Badge::Online);
    assert_eq!(
        [Badge::Online, Badge::Busy, Badge::Offline].map(Badge::name),
        ["online", "busy", "offline"]
    );
}

#[test]
fn a_parameter_range_needs_two_numbers_in_order() {
    let ok = |v: Value| json!({"ok": true, "data": v});
    assert_eq!(
        range_from(&Ok(vec![ok(json!(0.0)), ok(json!(1.0))])),
        Some((0.0, 1.0))
    );
    assert_eq!(
        range_from(&Ok(vec![ok(json!(-15)), ok(json!(15))])),
        Some((-15.0, 15.0))
    );
    assert_eq!(
        range_from(&Ok(vec![ok(json!(1.0)), ok(json!(1.0))])),
        None,
        "empty"
    );
    assert_eq!(range_from(&Ok(vec![ok(json!(2.0)), ok(json!(1.0))])), None);
    assert_eq!(range_from(&Ok(vec![ok(json!(0.0))])), None);
    assert_eq!(range_from(&Ok(vec![ok(json!("a")), ok(json!(1.0))])), None);
    assert_eq!(
        range_from(&Ok(vec![json!({"ok": false, "data": 0.0}), ok(json!(1.0))])),
        None
    );
    assert_eq!(range_from(&Err("offline".into())), None);
}

#[test]
fn a_control_is_ready_with_every_value_and_red_with_any_unresolved_binding() {
    let value = Slot::Value {
        value: json!(0.5),
        display: None,
        at: 0.0,
    };
    let error = Slot::Error("no track named Hand9".into());
    let of = |slots: &[&Slot]| Readiness::all(slots.iter().map(|s| Readiness::of_slot(s)));
    assert_eq!(of(&[&value, &value]), Readiness::Ready);
    assert_eq!(of(&[&value, &Slot::Pending]), Readiness::Waiting);
    assert_eq!(
        of(&[&Slot::Pending, &error, &value]),
        Readiness::Unresolved,
        "an unresolved binding outranks a missing value"
    );
    assert_eq!(of(&[&value, &error]), Readiness::Unresolved);
    assert_eq!(of(&[]), Readiness::Ready, "nothing to wait for");
    assert_eq!(
        [Readiness::Ready, Readiness::Waiting, Readiness::Unresolved].map(Readiness::name),
        ["ready", "waiting", "unresolved"]
    );
    assert_eq!(
        [Readiness::Ready, Readiness::Waiting, Readiness::Unresolved].map(Readiness::disabled),
        ["false", "true", "true"]
    );
}

#[test]
fn a_range_read_without_an_answer_keeps_the_range_before() {
    let range = |min: f64, max: f64| -> Result<Vec<Value>, String> {
        Ok(vec![
            json!({"ok": true, "data": min}),
            json!({"ok": true, "data": max}),
        ])
    };
    let before = Some((0.0, 1.0));
    assert_eq!(next_range(before, &range(-15.0, 15.0)), Some((-15.0, 15.0)));
    assert_eq!(
        next_range(before, &Err("no result within 3 s".into())),
        before,
        "a stalled Live: keep it"
    );
    let gone: Result<Vec<Value>, String> = Ok(vec![
        json!({"ok": false, "error": "no parameter"}),
        json!({"ok": false, "error": "no parameter"}),
    ]);
    assert_eq!(next_range(before, &gone), None, "Live says it is gone");
    assert_eq!(next_range(None, &Err("offline".into())), None);
}

#[test]
fn the_hub_values_stay_through_an_outage_stale_until_the_next_connection_sends_them() {
    let mut hub = HubValues::default();
    assert_eq!(
        (hub.flag("stage_aut"), hub.fresh_flag("stage_aut")),
        (None, None)
    );
    hub.put("stage_aut".into(), json!(true));
    hub.put("other".into(), json!(false));
    assert_eq!(hub.flag("stage_aut"), Some(true));
    assert_eq!(hub.fresh_flag("stage_aut"), Some(true));
    assert_eq!(hub.fresh_flag("other"), Some(false));
    // A close keeps them, stale: shown, not acted on.
    hub.closed();
    assert_eq!(hub.flag("stage_aut"), Some(true));
    assert_eq!(hub.fresh_flag("stage_aut"), None);
    assert_eq!(hub.flag("other"), Some(false));
    // The next connection's first value replaces them all: a key the hub no
    // longer sends goes.
    hub.put("stage_aut".into(), json!(false));
    assert_eq!(hub.fresh_flag("stage_aut"), Some(false));
    assert_eq!(hub.flag("other"), None);
    // Further values of the same connection add to them.
    hub.put("other".into(), json!(true));
    assert_eq!(hub.fresh_flag("other"), Some(true));
    assert_eq!(hub.fresh_flag("stage_aut"), Some(false));
    // A value that is no flag reads as none.
    hub.put("stage_aut".into(), json!("yes"));
    assert_eq!(hub.flag("stage_aut"), None);
}

#[test]
fn reverbs_state_stays_through_an_outage_stale_until_the_hub_tells_it_again() {
    use fohmixer_proto::client::{Low, ReverbFader};
    let told = |aut: bool, low: Option<Low>| ReverbState {
        aut,
        low,
        playing: Some(false),
        waiting: false,
        faders: vec![ReverbFader {
            key: "band|live_set tracks 2 mixer_device volume|value".into(),
            label: "Rev ST".into(),
            back: low.map(|_| 0.85),
            hand: false,
        }],
    };
    let mut reverb = HubReverb::default();
    assert_eq!((reverb.shown(), reverb.fresh()), (None, None));
    // A close before any state keeps nothing to show.
    reverb.closed();
    assert_eq!((reverb.shown(), reverb.fresh()), (None, None));
    let first = told(true, Some(Low::Stop));
    reverb.put(first.clone());
    assert_eq!(reverb.shown(), Some(&first));
    assert_eq!(reverb.fresh(), Some(&first));
    // A close keeps it, stale: shown, not acted on.
    reverb.closed();
    assert_eq!(reverb.shown(), Some(&first));
    assert_eq!(reverb.fresh(), None);
    // The next connection's state replaces it, fresh.
    let next = told(false, None);
    reverb.put(next.clone());
    assert_eq!(reverb.shown(), Some(&next));
    assert_eq!(reverb.fresh(), Some(&next));
}

#[test]
fn autotunes_state_stays_through_an_outage_stale_until_the_hub_tells_it_again() {
    use fohmixer_proto::client::{AutotuneTargetState, TargetState};
    let told = |aut: bool, state: TargetState| AutotuneState {
        aut,
        playing: Some(true),
        targets: vec![AutotuneTargetState {
            label: "#7".into(),
            state,
        }],
        song: None,
        key: None,
        checking: false,
        singers: Vec::new(),
        map_problems: 0,
        map_changes: 0,
        map_keyed: 0,
        bar: None,
        change: None,
        map_texts: Vec::new(),
    };
    let mut autotune = HubAutotune::default();
    assert_eq!((autotune.shown(), autotune.fresh()), (None, None));
    // A close before any state keeps nothing to show.
    autotune.closed();
    assert_eq!((autotune.shown(), autotune.fresh()), (None, None));
    let first = told(true, TargetState::On);
    autotune.put(first.clone());
    assert_eq!(autotune.shown(), Some(&first));
    assert_eq!(autotune.fresh(), Some(&first));
    // A close keeps it, stale: shown, not acted on.
    autotune.closed();
    assert_eq!(autotune.shown(), Some(&first));
    assert_eq!(autotune.fresh(), None);
    // The next connection's state replaces it, fresh.
    let next = told(false, TargetState::Off);
    autotune.put(next.clone());
    assert_eq!(autotune.shown(), Some(&next));
    assert_eq!(autotune.fresh(), Some(&next));
}

#[test]
fn the_trims_are_the_hubs_last_list_and_a_close_forgets_them() {
    use super::HubTrims;
    use fohmixer_proto::trim::TrimItem;
    let item = |instance: &str, target: &str, hint: Option<i8>| TrimItem {
        instance: instance.into(),
        target: target.into(),
        label: "Vox 1".into(),
        goal: -25,
        level: None,
        off: None,
        hint,
        minutes: 0,
        first: None,
        trims: Vec::new(),
        changed: None,
        input: None,
    };
    let mut trims = HubTrims::default();
    assert_eq!(trims.mic("band", "a"), None);
    let all = vec![
        item("band", "a", Some(4)),
        item("mbc", "a", None),
        item("band", "b", Some(-3)),
    ];
    assert!(trims.put(all.clone()), "the kept days are not read yet");
    assert_eq!(trims.items(), all);
    assert!(!trims.put(all.clone()), "nothing they know moved");
    let hint = |i: &str, t: &str| trims.mic(i, t).map(|m| m.hint);
    assert_eq!(hint("band", "a"), Some(Some(4)));
    assert_eq!(hint("mbc", "a"), Some(None));
    assert_eq!(hint("band", "b"), Some(Some(-3)));
    assert_eq!(hint("mbc", "b"), None);
    assert!(trims.put(all[2..].to_vec()));
    assert_eq!(trims.items().len(), 1, "the list, not a change");
    trims.closed();
    assert_eq!(trims, HubTrims::default());
}

#[test]
fn the_modules_are_the_hubs_last_list_and_a_close_forgets_them() {
    use super::HubDfb;
    use fohmixer_proto::dfb::{DfbDoes, DfbItem};
    let item = |instance: &str, target: &str, does: DfbDoes| DfbItem {
        instance: instance.into(),
        target: target.into(),
        does,
        full: false,
    };
    let does = |dfb: &HubDfb, instance: &str, target: &str| {
        let module = dfb.module(instance, target);
        module.map(|i| i.does)
    };
    let mut dfb = HubDfb::default();
    assert_eq!(does(&dfb, "master", "a"), None);
    dfb.put(vec![
        item("master", "a", DfbDoes::Waits),
        item("band", "a", DfbDoes::Off),
        item("master", "b", DfbDoes::Knows { tenths: 42 }),
    ]);
    assert_eq!(does(&dfb, "master", "a"), Some(DfbDoes::Waits));
    assert_eq!(does(&dfb, "band", "a"), Some(DfbDoes::Off));
    let b = Some(DfbDoes::Knows { tenths: 42 });
    assert_eq!(does(&dfb, "master", "b"), b);
    assert_eq!(does(&dfb, "band", "b"), None);
    dfb.put(vec![item("band", "b", DfbDoes::Fails)]);
    assert_eq!(does(&dfb, "master", "a"), None, "the list, not a change");
    dfb.closed();
    assert_eq!(dfb, HubDfb::default());
}

#[test]
fn lufs_points_take_each_item_and_a_close_forgets_them() {
    use fohmixer_proto::client::LufsItem;
    use fohmixer_proto::lufs::LufsProblem;
    let item = |instance: &str, target: &str, tenths, problem| LufsItem {
        instance: instance.into(),
        target: target.into(),
        tenths,
        voice: tenths.map(|t: i16| t - 1),
        problem,
    };
    let mut lufs = HubLufs::default();
    assert_eq!(
        lufs.point("band", "live_set tracks 1"),
        LufsPoint::default()
    );
    lufs.put(vec![
        item("band", "live_set tracks 1", Some(-253), None),
        item(
            "master",
            "live_set tracks 1",
            None,
            Some(LufsProblem::NoLufsMeter),
        ),
    ]);
    assert_eq!(
        lufs.point("band", "live_set tracks 1"),
        LufsPoint {
            tenths: Some(-253),
            voice: Some(-254),
            problem: None
        }
    );
    // The same target in the other set is its own point.
    assert_eq!(
        lufs.point("master", "live_set tracks 1"),
        LufsPoint {
            tenths: None,
            voice: None,
            problem: Some(LufsProblem::NoLufsMeter)
        }
    );
    assert_eq!(
        lufs.point("band", "live_set tracks 2"),
        LufsPoint::default()
    );
    // A change replaces only its point.
    lufs.put(vec![item("band", "live_set tracks 1", None, None)]);
    assert_eq!(
        lufs.point("band", "live_set tracks 1"),
        LufsPoint::default()
    );
    assert_eq!(
        lufs.point("master", "live_set tracks 1").problem,
        Some(LufsProblem::NoLufsMeter)
    );
    lufs.put(vec![item("band", "live_set tracks 1", Some(-210), None)]);
    lufs.closed();
    assert_eq!(
        lufs.point("band", "live_set tracks 1"),
        LufsPoint::default()
    );
    assert_eq!(
        lufs.point("master", "live_set tracks 1"),
        LufsPoint::default()
    );
}

#[test]
fn the_sectors_stay_through_a_close_stale_until_the_next_document() {
    let mut told = HubSectors::default();
    assert_eq!(told.shown(), None);
    let first = SectorsDoc::empty();
    told.put(first.clone());
    assert_eq!(told.fresh(), Some(&first));
    told.closed();
    assert_eq!(told.shown(), Some(&first));
    assert_eq!(told.fresh(), None);
    let next = SectorsDoc {
        rev: 4,
        sectors: std::collections::BTreeMap::new(),
    };
    told.put(next.clone());
    assert_eq!(told.fresh(), Some(&next));
}

#[test]
fn a_refusal_is_heard_and_a_result_is_not() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let heard: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = heard.clone();
    on_refusal(Box::new(move |why| sink.borrow_mut().push(why)))(Err("FULL".to_string()));
    let sink = heard.clone();
    on_refusal(Box::new(move |why| sink.borrow_mut().push(why)))(Ok(Vec::new()));
    assert_eq!(*heard.borrow(), vec!["FULL".to_string()]);
}

#[test]
fn a_quiet_error_waits_never_red_and_turns_red_again_once_its_live_has_a_set() {
    let error = Slot::Error("no track".into());
    let quiet = error.clone().quieted(true);
    assert_eq!(quiet, Slot::NoSet("no track".into()));
    assert_eq!(Readiness::of_slot(&quiet), Readiness::Waiting);
    assert_eq!(Readiness::of_slot(&error), Readiness::Unresolved);
    assert!(!quiet.is_error() && !quiet.is_ready());
    assert_eq!(quiet.clone().quieted(true), quiet);
    assert_eq!(quiet.quieted(false), error);
    assert_eq!(error.clone().quieted(false), error);
    // Only an error turns quiet.
    let value = Slot::Value {
        value: json!(1),
        display: None,
        at: 1.0,
    };
    for other in [Slot::Pending, value.clone(), value.into_stale()] {
        assert_eq!(other.clone().quieted(true), other);
        assert_eq!(other.clone().quieted(false), other);
    }
    // A quiet error stays quiet through an outage.
    assert_eq!(
        Slot::NoSet("x".into()).into_stale(),
        Slot::NoSet("x".into())
    );
}

#[test]
fn a_slots_class_for_its_lives_word() {
    let value = Slot::Value {
        value: json!(1),
        display: None,
        at: 1.0,
    };
    assert_eq!(Slot::Pending.class(), SlotClass::Waiting);
    assert_eq!(value.clone().class(), SlotClass::Resolved);
    assert_eq!(value.into_stale().class(), SlotClass::Resolved);
    assert_eq!(Slot::Error("x".into()).class(), SlotClass::Unresolved);
    assert_eq!(Slot::NoSet("x".into()).class(), SlotClass::Unresolved);
}

#[test]
fn a_wanted_key_names_its_instance() {
    let mut wanted = Wanted::default();
    let band = spec("band", "Vox 1", "mute");
    let master = spec("master", "Main", "mute");
    wanted.replace(vec![band.clone(), master.clone()]);
    assert_eq!(wanted.instance_of(&band.key()), Some("band"));
    assert_eq!(wanted.instance_of(&master.key()), Some("master"));
    assert_eq!(wanted.instance_of("band|x|y|false"), None);
    assert_eq!(
        wanted.target_of(&band.key()),
        Some("live_set tracks[name=Vox 1]")
    );
    assert_eq!(wanted.target_of("band|x|y|false"), None);
}
