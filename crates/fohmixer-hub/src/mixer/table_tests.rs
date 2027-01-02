//! Tests of `table`: a mixer's values in a Live's words, what is told when,
//! and what a write becomes.

use super::*;
use wstack_mixer::{Can, Device, DeviceNow, MixerNow, Muting, Now, SetUp, Setting};

const VOX: &str = "strip:vox";

fn strips() -> Vec<Strip> {
    let all = Can {
        fader: Some(Range::new(-60.0, 6.0)),
        mute: Some(Muting {}),
        trim: None,
        pan: Some(Range::new(-1.0, 1.0)),
        play: None,
    };
    let strip = |id: &str, channels, can: &Can| Strip {
        id: id.into(),
        name: id.into(),
        channels,
        can: can.clone(),
        ..Strip::default()
    };
    vec![
        strip("one", 1, &all),
        strip(VOX, 2, &all),
        strip("stream", 2, &Can::default()),
    ]
}

fn now(db: f64, mute: bool, pan: f64) -> Now {
    Now {
        fader: Some(Value::is(Level::Db(db))),
        mute: Some(Value::is(mute)),
        pan: Some(Value::is(pan)),
        ..Now::default()
    }
}

fn state(vox: Now) -> State {
    State {
        mixer: MixerNow {
            ready: true,
            set_up: SetUp {
                name: "evening".into(),
                version: 7,
            },
            ..MixerNow::default()
        },
        strips: strips(),
        at: [
            ("one".to_string(), now(0.0, false, 0.0)),
            (VOX.to_string(), vox),
            ("stream".to_string(), Now::default()),
        ]
        .into(),
        ..State::default()
    }
}

fn table(vox: Now) -> Table {
    let mut table = Table::default();
    table.see(Arc::new(state(vox)));
    table
}

fn of(id: &str, part: Part) -> Word {
    Word::Of(id.into(), part)
}

fn vox(part: Part) -> Word {
    of(VOX, part)
}

fn told(value: impl Into<Json>, display: Option<&str>) -> Result<Told, String> {
    Ok(Told {
        value: value.into(),
        display: display.map(str::to_string),
    })
}

/// What `news` said, in short: key, value, display, error.
fn said(table: &mut Table) -> Vec<(String, Json, Option<String>, Option<String>)> {
    let news = table.news().into_iter();
    news.map(|n| (n.key, n.value, n.display, n.error)).collect()
}

#[test]
fn a_mixers_values_are_said_as_a_live_says_them() {
    let t = table(now(-6.0, true, -0.5));
    assert_eq!(t.value(&vox(Part::Id)), told(VOX, None));
    assert_eq!(t.value(&vox(Part::Mute)), told(true, None));
    assert_eq!(t.value(&vox(Part::Pan)), told(-0.5, Some("25L")));
    assert_eq!(t.value(&vox(Part::Fader)), told(0.7, Some("-6.00 dB")));
    assert_eq!(
        t.value(&of("one", Part::Fader)),
        told(0.85, Some("0.00 dB"))
    );
    assert_eq!(t.value(&Word::Name), told("evening", None));
    assert_eq!(
        t.value(&Word::Strips),
        told(vec!["one", VOX, "stream"], None)
    );
    assert_eq!(t.value(&Word::At(1)), told(VOX, None));
    let mut down = now(0.0, false, 0.0);
    down.fader = Some(Value::is(Level::Down));
    assert_eq!(
        table(down).value(&vox(Part::Fader)),
        told(0.0, Some("-inf dB"))
    );
}

#[test]
fn a_pan_reads_as_in_live() {
    for (pan, text) in [
        (0.0, "C"),
        (0.009, "C"),
        (-0.009, "C"),
        (0.01, "1R"),
        (-0.5, "25L"),
        (1.0, "50R"),
    ] {
        assert_eq!(pan_text(pan), text);
    }
}

#[test]
fn what_is_not_known_says_why() {
    let mut strange = now(0.0, false, 0.0);
    strange.fader = Some(Value::Unknown);
    strange.mute = Some(Value::Failed("the card is gone".into()));
    let t = table(strange);
    let why = |word| t.value(&word).unwrap_err();
    assert_eq!(why(vox(Part::Fader)), "its fader is not known yet");
    assert_eq!(
        why(vox(Part::Mute)),
        "its mute is not known: the card is gone"
    );
    assert_eq!(why(of("stream", Part::Fader)), "it has no fader");
    assert_eq!(why(of("no", Part::Id)), r#"the mixer has no strip "no""#);
    assert_eq!(why(Word::At(3)), "the mixer has no strip at 3");
}

#[test]
fn a_strip_without_a_pan_and_every_one_without_plug_ins_says_so() {
    let mut t = table(now(0.0, false, 0.5));
    let none = Told::plain(Json::Null);
    assert_eq!(t.value(&of("stream", Part::Pan)).unwrap(), none);
    assert_eq!(t.value(&vox(Part::Pan)).unwrap().value, json!(0.5));
    assert_eq!(t.value(&vox(Part::Devices)).unwrap().value, json!([]));
    assert!(t.value(&of("no", Part::Devices)).is_err());
    // One that can, and is not known yet, is no strip without one.
    t.see(Arc::new(state(Now::default())));
    assert_eq!(t.value(&vox(Part::Pan)).unwrap_err(), "it has no pan");
}

#[test]
fn a_strips_meters_are_its_channels_peaks() {
    let mut t = table(now(0.0, true, 0.0));
    let meters = |t: &Table, id: &str| {
        [Part::Left, Part::Right, Part::Loudest].map(|part| {
            let told = t.value(&of(id, part)).unwrap();
            (told.value.as_f64().unwrap() * 1000.0).round()
        })
    };
    assert_eq!(meters(&t, VOX), [0.0; 3], "nothing was heard yet");
    // 0 dBFS reads 0.921 in Live, −32 dBFS 0.5.
    t.hear(7, vec![-32.0, -70.0, 0.0, f32::NEG_INFINITY, 6.0]);
    assert_eq!(meters(&t, "one"), [500.0; 3], "one channel on both sides");
    assert_eq!(meters(&t, VOX), [0.0, 921.0, 921.0]);
    assert_eq!(meters(&t, "stream"), [0.0, 1000.0, 1000.0]);
    // Peaks of another list say nothing, and so do too few.
    t.hear(8, vec![0.0; 5]);
    assert_eq!(meters(&t, VOX), [0.0; 3]);
    t.hear(7, vec![0.0; 2]);
    assert_eq!(meters(&t, VOX), [0.0; 3]);
    assert_eq!(meters(&t, "one"), [921.0; 3]);
}

#[test]
fn a_listener_hears_what_changed_and_nothing_twice() {
    let mut t = table(now(-6.0, false, 0.0));
    assert_eq!(
        t.listen(vox(Part::Fader)),
        Ok(json!({"key": "fader strip:vox.value", "value": 0.7, "display": "-6.00 dB"}))
    );
    t.listen(vox(Part::Mute)).unwrap();
    t.listen(Word::Strips).unwrap();
    assert_eq!(said(&mut t), []);
    t.see(Arc::new(state(now(-2.0, false, 0.0))));
    let key = "fader strip:vox.value".to_string();
    assert_eq!(
        said(&mut t),
        [(key.clone(), json!(0.8), Some("-2.00 dB".into()), None)]
    );
    assert_eq!(said(&mut t), []);
    t.unlisten(&key);
    t.see(Arc::new(state(now(-6.0, true, 0.0))));
    assert_eq!(
        said(&mut t),
        [("strip strip:vox.mute".into(), json!(true), None, None)]
    );
    t.forget();
    t.see(Arc::new(state(now(-6.0, false, 0.0))));
    assert_eq!(said(&mut t), []);
}

#[test]
fn a_strip_that_goes_ends_its_listeners_and_the_list_says_it() {
    let mut t = table(now(0.0, false, 0.0));
    for word in [Word::Strips, vox(Part::Mute), of("one", Part::Mute)] {
        t.listen(word).unwrap();
    }
    let mut less = state(now(0.0, false, 0.0));
    less.strips.remove(1);
    less.at.remove(VOX);
    t.see(Arc::new(less));
    let gone = Some(r#"the mixer has no strip "strip:vox""#.to_string());
    assert_eq!(
        said(&mut t),
        [
            ("strip strip:vox.mute".into(), Json::Null, None, gone),
            ("set.strips".into(), json!(["one", "stream"]), None, None),
        ]
    );
    // Once: the listener is gone, and the strip is back with the list.
    assert_eq!(said(&mut t), []);
    t.see(Arc::new(state(now(0.0, false, 0.0))));
    let list = json!(["one", VOX, "stream"]);
    assert_eq!(said(&mut t), [("set.strips".into(), list, None, None)]);
}

#[test]
fn a_value_that_gets_known_has_the_strips_asked_for_again() {
    let mut early = now(0.0, false, 0.0);
    early.fader = Some(Value::Unknown);
    let mut t = table(early.clone());
    t.listen(Word::Strips).unwrap();
    t.listen(vox(Part::Fader)).unwrap_err();
    t.listen(of("no", Part::Fader)).unwrap_err();
    assert_eq!(said(&mut t), []);
    t.see(Arc::new(state(now(0.0, false, 0.0))));
    let list = json!(["one", VOX, "stream"]);
    let again = [("set.strips".to_string(), list, None, None)];
    assert_eq!(said(&mut t), again);
    assert_eq!(said(&mut t), [], "said once");
    // A listener whose value fails is missed in the same way.
    t.listen(vox(Part::Fader)).unwrap();
    t.see(Arc::new(state(early)));
    let why = Some("its fader is not known yet".to_string());
    let key = "fader strip:vox.value".to_string();
    assert_eq!(said(&mut t), [(key, Json::Null, None, why)]);
    t.see(Arc::new(state(now(0.0, false, 0.0))));
    assert_eq!(said(&mut t), again);
}

#[test]
fn the_strips_asked_for_again_come_beside_what_else_changed_and_once() {
    let mut early = state(now(0.0, false, 0.0));
    early.at.get_mut(VOX).unwrap().fader = Some(Value::Unknown);
    let early = Arc::new(early);
    let mut t = Table::default();
    t.see(Arc::clone(&early));
    t.listen(Word::Strips).unwrap();
    t.listen(of("one", Part::Mute)).unwrap();
    t.listen(vox(Part::Fader)).unwrap_err();
    // Known now, and the other strip was muted at the same moment.
    let mut muted = state(now(0.0, false, 0.0));
    muted.at.get_mut("one").unwrap().mute = Some(Value::is(true));
    t.see(Arc::new(muted));
    let list = json!(["one", VOX, "stream"]);
    assert_eq!(
        said(&mut t),
        [
            ("strip one.mute".into(), json!(true), None, None),
            ("set.strips".into(), list, None, None),
        ]
    );
    // Known with another list of strips: that list, one time.
    t.see(early);
    t.listen(vox(Part::Fader)).unwrap_err();
    said(&mut t);
    let mut less = state(now(0.0, false, 0.0));
    less.strips.pop();
    t.see(Arc::new(less));
    let list = json!(["one", VOX]);
    assert_eq!(said(&mut t), [("set.strips".into(), list, None, None)]);
}

#[test]
fn a_volume_asks_for_a_level_the_fader_has() {
    let range = Range::new(-60.0, 3.0);
    for (volume, level) in [
        (0.85, Level::Db(0.0)),
        (0.7, Level::Db(-6.0)),
        (0.70001, Level::Db(-6.0)),
        (0.7001, Level::Db(-5.996)),
        (1.0, Level::Db(3.0)),
        (2.0, Level::Db(3.0)),
        (0.0, Level::Down),
        (-1.0, Level::Down),
        (0.02, Level::Down),
    ] {
        assert_eq!(level_of(volume, range), level, "{volume}");
    }
    // The lowest level belongs to the fader.
    let lowest = Range::new(-6.0, 3.0);
    assert_eq!(level_of(0.7, lowest), Level::Db(-6.0));
    assert_eq!(level_of(0.699, lowest), Level::Down);
}

#[test]
fn a_write_is_one_of_a_strips_own() {
    let t = table(now(0.0, false, 0.0));
    let write = |word: Word, value: Json| {
        t.write(&word, &value).map(|writes| {
            let [write] = <[Write; 1]>::try_from(writes).expect("one write");
            (write.strip, write.what)
        })
    };
    let does = |what| Ok((VOX.to_string(), what));
    assert_eq!(
        write(vox(Part::Fader), json!(0.7)),
        does(What::Fader(Level::Db(-6.0)))
    );
    assert_eq!(write(vox(Part::Mute), json!(true)), does(What::Mute(true)));
    assert_eq!(write(vox(Part::Pan), json!(-0.5)), does(What::Pan(-0.5)));
    assert_eq!(write(vox(Part::Pan), json!(-3)), does(What::Pan(-1.0)));
    for (word, value, why) in [
        (vox(Part::Fader), json!("x"), r#""x" is no number"#),
        (vox(Part::Mute), json!(1), "1 is neither true nor false"),
        (
            of("stream", Part::Fader),
            json!(0.5),
            r#"the strip "stream" has no fader"#,
        ),
        (
            of("stream", Part::Mute),
            json!(true),
            r#"the strip "stream" has no mute"#,
        ),
        (
            of("stream", Part::Pan),
            json!(0),
            r#"the strip "stream" has no pan"#,
        ),
        (
            of("no", Part::Mute),
            json!(true),
            r#"the mixer has no strip "no""#,
        ),
        (
            vox(Part::Left),
            json!(0.5),
            "that cannot be written at a mixer",
        ),
        (Word::Strips, json!([]), "that cannot be written at a mixer"),
    ] {
        assert_eq!(write(word, value), Err(why.to_string()));
    }
}

/// The strip with dfb's module, two Gates and something else, each on or off.
fn with_devices(each: [Value<bool>; 4]) -> Table {
    let mut state = state(now(0.0, false, 0.0));
    let devices = [
        ("d1", "dfb"),
        ("d2", "Gate"),
        ("d3", "Level"),
        ("d4", "Gate"),
    ];
    state.strips[1].devices = devices
        .map(|(id, name)| Device {
            id: id.into(),
            name: name.into(),
            ..Device::default()
        })
        .into();
    let on = devices.iter().zip(each).map(|((id, _), on)| {
        let now = DeviceNow {
            on,
            ..DeviceNow::default()
        };
        (id.to_string(), now)
    });
    state.at.get_mut(VOX).unwrap().devices = on.collect();
    let mut table = Table::default();
    table.see(Arc::new(state));
    table
}

#[test]
fn dfbs_module_and_the_gates_are_on_or_off() {
    let [on, off] = [true, false].map(Value::is);
    let t = with_devices([on.clone(), on.clone(), off.clone(), off.clone()]);
    assert_eq!(t.value(&vox(Part::Dfb)), told(1.0, None));
    assert_eq!(t.value(&vox(Part::Gates)), told(0.0, None), "not all");
    let names = json!([{"name": "dfb"}, {"name": "Gate"}, {"name": "Level"}, {"name": "Gate"}]);
    assert_eq!(t.value(&vox(Part::Devices)), told(names, None));
    let t = with_devices([off.clone(), on.clone(), off.clone(), on.clone()]);
    assert_eq!(t.value(&vox(Part::Dfb)), told(0.0, None));
    assert_eq!(t.value(&vox(Part::Gates)), told(1.0, None));
    let t = with_devices([
        Value::Unknown,
        on.clone(),
        off,
        Value::Failed("gone".into()),
    ]);
    let why = |word| t.value(&word).unwrap_err();
    assert_eq!(why(vox(Part::Dfb)), "its dfb is not known yet");
    assert_eq!(why(vox(Part::Gates)), "its Gate is not known: gone");
    assert_eq!(
        why(of("one", Part::Dfb)),
        r#"the strip "one" has no device "dfb""#
    );
    assert_eq!(
        why(of("one", Part::Gates)),
        r#"the strip "one" has no device "Gate""#
    );
}

/// The strip with a dfb that is a part of the mixer, as it is now.
fn with_dfb(dfb: DeviceNow) -> State {
    let mut state = state(now(0.0, false, 0.0));
    state.strips[1].devices = vec![Device {
        id: "d1".into(),
        name: "dfb".into(),
        values: vec![Setting {
            id: "takes_db".into(),
            name: "Takes".into(),
            unit: "dB".into(),
            min: None,
            max: None,
            writable: false,
        }],
        ..Device::default()
    }];
    let devices = [("d1".to_string(), dfb)].into();
    state.at.get_mut(VOX).unwrap().devices = devices;
    state
}

fn dfb(state: DeviceState, does: Option<&str>, takes_db: Value<f64>) -> DeviceNow {
    DeviceNow {
        on: Value::is(true),
        state,
        does: does.map(str::to_string),
        values: [("takes_db".to_string(), takes_db)].into(),
    }
}

#[test]
fn a_dfb_of_the_mixer_says_what_it_does_and_a_plug_in_does_not() {
    let said = |now: DeviceNow| {
        let mut table = Table::default();
        table.see(Arc::new(with_dfb(now)));
        table.value(&vox(Part::Does)).unwrap().value
    };
    let in_mixer = |does: Json, takes_db: Json, passed_by: Json| json!({"does": does, "takes_db": takes_db, "passed_by": passed_by});
    let nothing = || in_mixer(Json::Null, Json::Null, Json::Null);
    let works = dfb(DeviceState::Runs, Some("knows"), Value::is(3.2));
    assert_eq!(
        said(works),
        in_mixer(json!("knows"), json!(3.2), Json::Null)
    );
    let waits = dfb(DeviceState::Runs, Some("waits"), Value::Unknown);
    assert_eq!(
        said(waits),
        in_mixer(json!("waits"), Json::Null, Json::Null)
    );
    // Until it runs its words of before stand for nothing.
    let why = DeviceState::PassedBy("it takes too long".into());
    assert_eq!(
        said(dfb(why, Some("knows"), Value::is(3.2))),
        in_mixer(Json::Null, Json::Null, json!("it takes too long"))
    );
    for state in [DeviceState::Starts, DeviceState::Other] {
        assert_eq!(said(dfb(state, Some("knows"), Value::is(3.2))), nothing());
    }
    let mut early = with_dfb(DeviceNow::default());
    early.at.get_mut(VOX).unwrap().devices.clear();
    let mut table = Table::default();
    table.see(Arc::new(early));
    assert_eq!(table.value(&vox(Part::Does)).unwrap().value, nothing());

    let plug_in = with_devices([true, true, true, true].map(Value::is));
    assert_eq!(plug_in.value(&vox(Part::Does)), told(Json::Null, None));
    assert_eq!(
        plug_in.value(&of("one", Part::Does)).unwrap_err(),
        r#"the strip "one" has no device "dfb""#
    );
    assert!(plug_in.write(&vox(Part::Does), &json!("knows")).is_err());
}

#[test]
fn what_a_dfb_does_is_news_when_it_changes() {
    let mut table = Table::default();
    let works = |db| {
        Arc::new(with_dfb(dfb(
            DeviceState::Runs,
            Some("knows"),
            Value::is(db),
        )))
    };
    table.see(works(3.2));
    table.listen(vox(Part::Does)).unwrap();
    table.see(works(3.2));
    assert!(table.news().is_empty());
    table.see(works(4.0));
    let news = table.news();
    assert_eq!(news.len(), 1);
    assert_eq!(news[0].key, "dfb strip:vox.does");
    assert_eq!(news[0].value["takes_db"], json!(4.0));
}

#[test]
fn a_switch_is_a_write_to_each_device_of_its_name() {
    let t = with_devices([true, true, true, true].map(Value::is));
    let device = |device: &str, on| Write {
        strip: VOX.into(),
        what: What::Device {
            device: device.into(),
            on,
        },
    };
    let write = |word: Word, value: Json| t.write(&word, &value);
    assert_eq!(
        write(vox(Part::Dfb), json!(1.0)),
        Ok(vec![device("d1", true)])
    );
    assert_eq!(
        write(vox(Part::Dfb), json!(0)),
        Ok(vec![device("d1", false)])
    );
    let gates = Ok(vec![device("d2", false), device("d4", false)]);
    assert_eq!(write(vox(Part::Gates), json!(0.0)), gates);
    assert!(write(vox(Part::Gates), json!("x")).is_err());
    // Without a Gate there is nothing to switch; without the module nothing
    // has been switched.
    assert_eq!(write(of("one", Part::Gates), json!(0.0)), Ok(Vec::new()));
    let why = r#"the strip "one" has no device "dfb""#;
    assert_eq!(write(of("one", Part::Dfb), json!(1.0)), Err(why.into()));
}
