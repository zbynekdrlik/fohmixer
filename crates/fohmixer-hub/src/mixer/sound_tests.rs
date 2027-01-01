use super::*;
use fohmixer_desk::strip;
use serde_json::json;
use wstack_mixer::{Place, Wanted};

fn places(ids: &[&str]) -> Vec<Place> {
    let place = |id: &&str| Place {
        id: (*id).into(),
        ..Place::default()
    };
    ids.iter().map(place).collect()
}

/// A strip that is heard as it comes in, before its fader and after its
/// mute, and whose loudness is measured at the last two.
fn heard(id: &str) -> Strip {
    Strip {
        sound: places(&["in", "before", "after"]),
        loudness: vec!["before".into(), "after".into()],
        ..strip(id, id)
    }
}

fn state() -> State {
    let silent = Strip {
        sound: places(&["after"]),
        ..strip("silent", "Silent")
    };
    State {
        strips: vec![heard("vox"), heard("band"), silent, strip("none", "None")],
        ..State::default()
    }
}

fn tapped(slot: Slot, strip: &str) -> Tapped {
    Tapped {
        slot,
        instance: "master".into(),
        strip: strip.into(),
    }
}

fn wish(strip: &str, place: &str, to: Use) -> Wish {
    Wish {
        strip: strip.into(),
        place: place.into(),
        to,
    }
}

fn wanted(wish: Wish, number: Option<u16>) -> Wanted {
    Wanted {
        wish,
        number,
        from: None,
        failed: None,
    }
}

#[test]
fn a_page_hears_before_the_fader_and_a_microphone_what_comes_in() {
    let mut sounds = Sounds::default();
    let all = vec![
        tapped(Slot::Voice(0), "vox"),
        tapped(Slot::Review, "band"),
        tapped(Slot::Pages, "band"),
    ];
    let wishes = [
        wish("band", "before", Use::Listening),
        wish("band", "before", Use::Recording),
        wish("vox", "in", Use::Recording),
    ];
    assert_eq!(sounds.want(&state(), all), wishes);
    assert_eq!(sounds.want(&state(), Vec::new()), []);
}

#[test]
fn a_strip_that_is_not_there_or_gives_no_sound_is_not_asked_for() {
    let mut sounds = Sounds::default();
    for (slot, strip) in [
        (Slot::Pages, "gone"),
        (Slot::Pages, "none"),
        // It can be heard, but not where its loudness is measured.
        (Slot::Pages, "silent"),
        (Slot::Voice(1), "none"),
    ] {
        let asked = sounds.want(&state(), vec![tapped(slot, strip)]);
        assert_eq!(asked, [], "{slot:?} {strip}");
    }
    let asked = sounds.want(&state(), vec![tapped(Slot::Voice(1), "silent")]);
    assert_eq!(asked, [wish("silent", "after", Use::Recording)]);
}

#[test]
fn a_sound_is_of_those_whose_wish_has_its_number() {
    let mut sounds = Sounds::default();
    let (page, band) = (tapped(Slot::Pages, "band"), tapped(Slot::Review, "band"));
    sounds.want(&state(), vec![page.clone(), band.clone()]);
    let sound = |number| Sound {
        number,
        rate: 96_000,
        channels: 2,
        first: 7,
        samples: vec![0.1, 0.2],
    };
    let at = Instant::now();
    let given = |wishes: Vec<Wanted>| Given {
        sound: wishes,
        ..Given::default()
    };
    assert_eq!(sounds.came(&sound(4), at), []);
    let failed = json!({"strip": "vox", "place": "in", "for": "recording",
        "failed": {"code": "failed", "message": "no such place"}});
    let failed: Wanted = serde_json::from_value(failed).unwrap();
    let both = given(vec![
        wanted(wish("band", "before", Use::Listening), Some(4)),
        wanted(wish("band", "before", Use::Recording), Some(5)),
        failed,
    ]);
    let why = ("vox".to_string(), "no such place".to_string());
    assert_eq!(sounds.given(both), [why]);
    for (number, tapped) in [(4, &page), (5, &band)] {
        let came = Came {
            tapped: tapped.clone(),
            at,
            rate: 96_000,
            first: 7,
            channels: 2,
            samples: vec![0.1, 0.2],
        };
        assert_eq!(sounds.came(&sound(number), at), [came]);
    }
    assert_eq!(sounds.came(&sound(6), at), []);
    // Another connection has other numbers.
    sounds.lost();
    assert_eq!(sounds.came(&sound(4), at), []);
    let other = given(vec![wanted(
        wish("band", "before", Use::Recording),
        Some(4),
    )]);
    assert_eq!(sounds.given(other), []);
    let came = sounds.came(&sound(4), at);
    assert_eq!(came.len(), 1);
    assert_eq!(came[0].tapped, band);
    // What nobody listens to any more is nobody's.
    sounds.want(&state(), vec![page]);
    assert_eq!(sounds.came(&sound(4), at), []);
}
