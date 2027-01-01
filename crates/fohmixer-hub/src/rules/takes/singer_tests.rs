use fohmixer_proto::takes::TakesWatch;

use super::super::tests::*;
use super::super::*;

/// One pair's read: the helper's input, then its vocal track's.
fn on(helper: &str, vocal: &str) -> Checked {
    Checked {
        mic: Ok(mic(helper)),
        vocal: Ok(mic(vocal)),
        ..read(-2, None)
    }
}

/// Two pairs whose vocal tracks have these inputs; the helpers have 3 and 4.
fn on_mics(first: &str, second: &str) -> Takes {
    let mut takes = ready();
    takes.checked(Ok(vec![on("3", first), on("4", second)]));
    takes
}

/// What the takes' closing record says each helper's take is of.
fn sung(acts: &[Act]) -> Vec<(Value, Value)> {
    let takes = logged(acts, "ended").unwrap().0["takes"].clone();
    let of = |take: &Value| (take["track"].clone(), take["singers"].clone());
    takes.as_array().unwrap().iter().map(of).collect()
}

fn tracks(acts: &[Act]) -> Vec<u32> {
    let fired = fires(acts);
    assert_eq!(fired.len(), 1, "{acts:?}");
    fired[0].1.iter().map(|(track, _)| *track).collect()
}

#[test]
fn singers_that_changed_microphones_are_recorded_by_each_others_helper() {
    let mut takes = on_mics("4", "3");
    for track in takes.status("band").tracks {
        assert_eq!(track.problem, None);
    }
    assert_eq!(tracks(&takes.transport(Some(true), 1000.0)), [184, 185]);
    let status = takes.status("band");
    let helpers: Vec<&str> = status.tracks.iter().map(|t| t.helper.as_str()).collect();
    assert_eq!(helpers, ["Vox 2 REC take", "Vox 1 REC take"]);
    assert!(status.tracks.iter().all(|t| t.slot == Some(0)));
    assert_eq!(
        sung(&takes.transport(Some(false), 9000.0)),
        [
            (json!("Vox 1 REC take"), json!(["Vox 2"])),
            (json!("Vox 2 REC take"), json!(["Vox 1"])),
        ]
    );
}

#[test]
fn a_take_of_its_own_pair_names_no_singer() {
    let mut takes = playing();
    assert_eq!(
        sung(&takes.transport(Some(false), 9000.0)),
        [
            (json!("Vox 1 REC take"), Value::Null),
            (json!("Vox 2 REC take"), Value::Null),
        ]
    );
}

#[test]
fn a_microphone_nobody_has_is_not_recorded_and_one_no_helper_has_is_said() {
    // Nobody sings on 4, and no helper has 9.
    let why = "its input Ext. In 4 is not the vocal track's Ext. In 9";
    let mut takes = on_mics("3", "9");
    let status = takes.status("band");
    assert_eq!(status.tracks[0].problem, None);
    assert_eq!(status.tracks[1].problem.as_deref(), Some(why));
    let acts = takes.transport(Some(true), 1000.0);
    assert_eq!(tracks(&acts), [184]);
    assert_eq!(
        logged(&acts, "fire").unwrap().0["refused"],
        json!([{"track": "Vox 2 REC take", "why": why}])
    );
    let status = takes.status("band");
    assert_eq!(status.tracks[1].problem.as_deref(), Some(why));
    assert_eq!(status.tracks[1].slot, None);
    assert_eq!(takes.watch(), TakesWatch::NotRec, "a singer is missing");
}

#[test]
fn two_vocal_tracks_on_one_microphone_are_one_take_of_the_open_one() {
    let both = |first: bool, second: bool| {
        let mut takes = on_mics("3", "3");
        takes.vocal_mute(0, &Ok(first));
        takes.vocal_mute(1, &Ok(second));
        assert_eq!(tracks(&takes.transport(Some(true), 1000.0)), [184]);
        assert_eq!(takes.watch(), TakesWatch::Ready, "nobody is missing");
        takes
    };
    let end = |mut takes: Takes| sung(&takes.transport(Some(false), 9000.0))[0].1.clone();
    assert_eq!(end(both(true, false)), json!(["Vox 2"]));
    assert_eq!(end(both(false, true)), Value::Null, "its own pair's");
    assert_eq!(end(both(false, false)), json!(["Vox 1", "Vox 2"]));
    assert_eq!(end(both(true, true)), json!(["Vox 1", "Vox 2"]));
    // Opened in the song, and muted again: it was open.
    let mut takes = both(false, true);
    takes.vocal_mute(1, &Ok(false));
    takes.vocal_mute(1, &Ok(true));
    takes.vocal_mute(0, &Ok(true));
    assert_eq!(end(takes), json!(["Vox 1", "Vox 2"]));
    // Nobody else is made open by it.
    let mut takes = both(false, true);
    takes.vocal_mute(0, &Ok(true));
    takes.vocal_mute(1, &Ok(true));
    assert_eq!(end(takes), Value::Null, "only the first was ever open");
    // A mute nobody knows counts as open.
    let mut takes = both(false, true);
    takes.vocal_mute(1, &Err("no listener".into()));
    assert_eq!(end(takes), json!(["Vox 1", "Vox 2"]));
}

#[test]
fn a_microphone_changed_in_a_song_counts_for_the_next_one() {
    let mut takes = on_mics("3", "4");
    assert_eq!(tracks(&takes.transport(Some(true), 1000.0)), [184, 185]);
    takes.fired(
        1,
        &takes.looks(1),
        Some(true),
        &[Ok(false), Ok(false)],
        9,
        1100.0,
    );
    let acts = takes.input_changed(1);
    assert_eq!(acts, vec![Act::Check { after_ms: 0 }]);
    // The running takes stay as they are, and no song begins before the read.
    let acts = takes.checked(Ok(vec![on("3", "3"), on("4", "3")]));
    assert!(fires(&acts).is_empty() && stops(&acts).is_empty());
    takes.input_changed(0);
    takes.position(Some(450.0), 2000.0);
    let acts = takes.position(Some(451.0), 2500.0);
    assert!(fires(&acts).is_empty(), "the inputs are not read yet");
    let acts = takes.checked(Ok(vec![on("3", "9"), on("4", "3")]));
    assert_eq!(tracks(&acts), [184], "the second singer has the first's");
    assert_eq!(
        sung(&takes.transport(Some(false), 9000.0)),
        [(json!("Vox 1 REC take"), json!(["Vox 2"]))]
    );
}

#[test]
fn a_helper_with_a_microphone_of_no_vocal_track_is_named() {
    // Somebody else may sing into 4: no pair would record that voice.
    let spare = |takes: &Takes| json!(takes.status("band"))["spare"].clone();
    let mut takes = on_mics("3", "3");
    let named = json!(["Vox 2 REC take: Ext. In 4"]);
    assert_eq!(spare(&takes), named);
    let acts = takes.transport(Some(true), 1000.0);
    let (fields, warn) = logged(&acts, "fire").unwrap();
    assert_eq!(fields["spare"], named);
    assert!(!warn, "it may be meant");
    // Each has its singer, its own or the other's.
    assert_eq!(spare(&on_mics("3", "4")), json!([]));
    assert_eq!(spare(&on_mics("4", "3")), json!([]));
    // Not while an input is not read.
    let mut takes = on_mics("3", "3");
    takes.input_changed(0);
    assert_eq!(spare(&takes), json!([]));
}

#[test]
fn a_take_whose_microphone_changed_says_so() {
    let moved = |first: Checked, second: Checked| {
        let mut takes = on_mics("3", "4");
        takes.transport(Some(true), 1000.0);
        takes.checked(Ok(vec![first, second]));
        let acts = takes.transport(Some(false), 9000.0);
        let ended = logged(&acts, "ended").unwrap().0["takes"].clone();
        [ended[0]["moved"].clone(), ended[1]["moved"].clone()]
    };
    let (yes, no) = (json!(true), Value::Null);
    assert_eq!(moved(on("3", "3"), on("4", "4")), [no.clone(), no.clone()]);
    assert_eq!(moved(on("3", "9"), on("4", "4")), [yes.clone(), no.clone()]);
    // The helper track got another one.
    assert_eq!(moved(on("3", "3"), on("9", "4")), [no.clone(), yes.clone()]);
    // The end came before the changed input was read.
    let unread = |pair: usize, read: Option<Vec<Checked>>| {
        let mut takes = on_mics("4", "3");
        takes.transport(Some(true), 1000.0);
        takes.input_changed(pair);
        if let Some(read) = read {
            takes.checked(Ok(read));
        }
        let acts = takes.transport(Some(false), 9000.0);
        let ended = logged(&acts, "ended").unwrap().0["takes"].clone();
        [ended[0]["moved"].clone(), ended[1]["moved"].clone()]
    };
    // A pair's input is its vocal track's or its helper's: each singer is on
    // the other's helper here, so both takes may be of two microphones.
    assert_eq!(unread(0, None), [yes.clone(), yes.clone()]);
    let same = vec![on("3", "4"), on("4", "3")];
    assert_eq!(unread(0, Some(same)), [no.clone(), no.clone()]);
    let mut takes = on_mics("3", "4");
    takes.transport(Some(true), 1000.0);
    takes.input_changed(1);
    let acts = takes.transport(Some(false), 9000.0);
    let ended = logged(&acts, "ended").unwrap().0["takes"].clone();
    assert_eq!(ended[0]["moved"], no);
    assert_eq!(ended[1]["moved"], yes);
    // It was changed and changed back: what was sung meanwhile is not its own.
    let mut takes = on_mics("3", "4");
    takes.transport(Some(true), 1000.0);
    takes.checked(Ok(vec![on("3", "9"), on("4", "4")]));
    takes.checked(Ok(vec![on("3", "3"), on("4", "4")]));
    let acts = takes.transport(Some(false), 9000.0);
    assert_eq!(logged(&acts, "ended").unwrap().0["takes"][0]["moved"], yes);
}

#[test]
fn what_is_wrong_names_the_helper_that_would_record() {
    let mut takes = on_mics("4", "3");
    takes.set_arm(1, Ok(false));
    let acts = takes.transport(Some(true), 1000.0);
    assert_eq!(
        logged(&acts, "fire").unwrap().0["refused"],
        json!([{"track": "Vox 2 REC take", "why": "not armed"}])
    );
}

#[test]
fn a_helper_whose_input_is_not_read_yet_holds_the_others_choice_back() {
    let mut takes = on_mics("4", "3");
    // The first vocal's microphone may be the one that is not read.
    takes.helpers[1].mic = None;
    assert_eq!(takes.status("band").tracks[0].problem, None);
    let acts = takes.transport(Some(true), 1000.0);
    assert!(fires(&acts).is_empty());
    assert_eq!(why(&acts, "idle"), "the helper tracks are not read yet");
    // A helper that is not in the set is not waited for.
    takes.set_tracks(vec![Ok(184), Err("no track".into())], Ok(()));
    let acts = takes.checked(Ok(vec![
        Checked {
            empty: Some(slots(&[0])),
            ..on("3", "3")
        },
        read(-2, None),
    ]));
    assert_eq!(tracks(&acts), [184]);
}

#[test]
fn an_early_end_says_whose_take_it_was() {
    let mut takes = on_mics("4", "3");
    takes.transport(Some(true), 1000.0);
    let shots = takes.looks(1);
    let gone = Seen {
        recording: Some(false),
        ..Seen::default()
    };
    let epoch = takes.epoch();
    let acts = takes.looked(1, epoch, &shots[..1], Some(true), None, &[gone]);
    assert_eq!(
        logged(&acts, "early_end").unwrap().0["singers"],
        json!(["Vox 2"])
    );
}
