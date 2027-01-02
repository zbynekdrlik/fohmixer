//! Tests of `words`: which paths a mixer knows, and the listeners' keys.

use super::*;

const VOX: &str = "live_set strips[name=strip:vox]";

fn of(part: Part) -> Option<Word> {
    Some(Word::Of("strip:vox".into(), part))
}

#[test]
fn a_strips_values_have_the_paths_of_a_tracks() {
    for (path, prop, part) in [
        ("", "name", Part::Id),
        ("", "mute", Part::Mute),
        ("", "output_meter_left", Part::Left),
        ("", "output_meter_right", Part::Right),
        ("", "output_meter_level", Part::Loudest),
        ("", "devices", Part::Devices),
        (" mixer_device volume", "value", Part::Fader),
        (" mixer_device panning", "value", Part::Pan),
        (
            " devices[name=dfb] parameters[name=Amount]",
            "value",
            Part::Dfb,
        ),
        (" devices[name=dfb]", "does", Part::Does),
        (
            " devices[name=Gate] parameters[name=Device On]",
            "value",
            Part::Gates,
        ),
    ] {
        assert_eq!(Word::parse(&format!("{VOX}{path}"), prop), of(part));
    }
    assert_eq!(Word::parse("live_set", "strips"), Some(Word::Strips));
    assert_eq!(Word::parse("live_set", "name"), Some(Word::Name));
    assert_eq!(Word::parse("live_set strips 2", "name"), Some(Word::At(2)));
}

#[test]
fn what_only_a_live_has_is_no_word() {
    for (target, prop) in [
        ("live_set", "tracks"),
        ("live_set", "tempo"),
        ("live_app", "strips"),
        ("live_set tracks 1", "mute"),
        ("live_set tracks[name=A]", "mute"),
        ("live_set strips", "name"),
        ("live_set strips 2", "mute"),
        (VOX, "value"),
        (VOX, "solo"),
        ("live_set strips[name=a] mixer_device volume", "name"),
        ("live_set strips[name=a] mixer_device sends 1", "value"),
        ("live_set strips[name=a] mixer_device", "value"),
        ("live_set strips[name=a] mixer_device 1 volume", "value"),
        ("live_set strips[name=a] mixer_device volume 1", "value"),
        (
            "live_set strips[name=a] mixer_device[name=b] volume",
            "value",
        ),
        ("live_set strips[name=a] devices 1", "name"),
        ("live_set strips[name=a] devices 1", "mute"),
        ("live_set strips[name=a] devices[name=dfb]", "value"),
        ("live_set strips[name=a] devices[name=Gate]", "does"),
        ("live_set strips[name=a] devices 0", "does"),
        ("live_set strips[name=a]", "does"),
        (
            "live_set strips[name=a] devices[name=dfb] parameters[name=Muted]",
            "value",
        ),
        (
            "live_set strips[name=a] devices[name=dfb] parameters[name=Device On]",
            "value",
        ),
        (
            "live_set strips[name=a] devices[name=Gate] parameters[name=Amount]",
            "value",
        ),
        (
            "live_set strips[name=a] devices[name=dfb] parameters[name=Amount]",
            "name",
        ),
        (
            "live_set strips[name=a] devices 0 parameters[name=Amount]",
            "value",
        ),
        ("live_set strips[name=", "mute"),
    ] {
        assert_eq!(Word::parse(target, prop), None, "{target} {prop}");
    }
}

#[test]
fn a_key_is_an_object_and_a_property() {
    let mut keys = std::collections::BTreeSet::new();
    for (part, key) in [
        (Part::Id, "strip strip:vox.name"),
        (Part::Fader, "fader strip:vox.value"),
        (Part::Mute, "strip strip:vox.mute"),
        (Part::Pan, "pan strip:vox.value"),
        (Part::Left, "strip strip:vox.output_meter_left"),
        (Part::Right, "strip strip:vox.output_meter_right"),
        (Part::Loudest, "strip strip:vox.output_meter_level"),
        (Part::Devices, "strip strip:vox.devices"),
        (Part::Dfb, "dfb strip:vox.value"),
        (Part::Does, "dfb strip:vox.does"),
        (Part::Gates, "gates strip:vox.value"),
    ] {
        let word = of(part).unwrap();
        assert_eq!(word.key(), key);
        keys.insert(word.key());
    }
    keys.insert(Word::Name.key());
    keys.insert(Word::Strips.key());
    keys.insert(Word::At(0).key());
    keys.insert(Word::At(1).key());
    assert_eq!(keys.len(), 15);
    assert_eq!(Word::Strips.key(), "set.strips");
    assert_eq!(Word::At(1).key(), "place 1.name");
}
