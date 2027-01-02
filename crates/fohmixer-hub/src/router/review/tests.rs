use super::*;
use crate::config::ReviewWayCfg;
use fohmixer_proto::layout::StripKind;
use fohmixer_proto::songmap::{Cue, build};
use tokio::sync::mpsc::UnboundedReceiver;

use super::super::tests::offline_router;
use super::super::writes::SetMsg;
use crate::live::LiveValue;
use crate::live::client::LiveEvent;
use ReviewPlace::{Path, Strip};

const VOX_VOLUME: &str = "band|live_set tracks 1 mixer_device volume|value";
const VOX_MUTE: &str = "band|live_set tracks 1|mute";
const HALL: &str = "live_set return_tracks 1";

fn way(track: &str) -> ReviewWayCfg {
    ReviewWayCfg {
        instance: "band".into(),
        track: track.into(),
        strip: None,
    }
}

fn cfg() -> ReviewCfg {
    ReviewCfg {
        // The offline router's one Live holds it all here.
        instance: "band".into(),
        track: "Band In".into(),
        path: vec![way("To Hall"), way("Band In")],
        songs: "band".into(),
        folder: std::env::temp_dir().join("review"),
        keep_days: 365,
        max_gb: 60,
        min_free_gb: 20,
        services: Vec::new(),
        backing: None,
        hall: None,
        hall_strip: None,
        unheard: Vec::new(),
    }
}

fn strip(index: u32, label: &str) -> ReviewStrip {
    ReviewStrip {
        instance: "band".into(),
        anchor: Anchor::TrackAt { index },
        target: format!("live_set tracks {index}"),
        label: label.into(),
        kind: StripKind::Standard,
    }
}

/// A router with the recording told through a channel the test reads, and
/// Live's answer to each listener: a key of its own by the LOM path's end.
fn rig(dir: &std::path::Path) -> (Router, UnboundedReceiver<Heard>) {
    let (router, _rx, _records) = offline_router(dir);
    let (tx, heard) = tokio::sync::mpsc::unbounded_channel();
    (router.with_review(cfg(), tx), heard)
}

/// Live answers every listener asked for: its Live key is the hub's, its
/// value from `answer(target, prop)`.
fn answer(router: &mut Router, answer: impl Fn(&str, &str) -> Value) {
    loop {
        let out = router.subs.drain_outgoing();
        if out.is_empty() {
            return;
        }
        for o in out {
            let slots: Vec<Value> = o
                .commands
                .iter()
                .map(|c| {
                    let target = c["target"].as_str().unwrap_or("");
                    let prop = c["args"]["prop"].as_str().unwrap_or("");
                    match answer(target, prop) {
                        Value::Null => json!({"ok": false, "error": "no such"}),
                        value => json!({"ok": true,
                            "data": {"key": format!("{target}.{prop}"), "value": value}}),
                    }
                })
                .collect();
            router.subs.on_result(&o.instance, &o.uuid, &slots);
        }
    }
}

fn named(names: &[&str]) -> Value {
    names.iter().map(|name| json!({"name": name})).collect()
}

/// The set: every fader at 0.5, nothing muted, playing at 10 beats.
fn set(target: &str, prop: &str) -> Value {
    match (target, prop) {
        (_, TEMPO) => json!(120.0),
        (_, "value") => json!(0.5),
        (_, "mute") => json!(false),
        (_, SONG_TIME) => json!(10.0),
        (_, "is_playing") => json!(true),
        _ => json!([]),
    }
}

/// Live pushes `value` of the listener `target` `prop`.
fn push(router: &mut Router, target: &str, prop: &str, value: Value) {
    router.subs.on_values(
        "band",
        &[LiveValue {
            key: format!("{target}.{prop}"),
            value,
            display: None,
            error: None,
        }],
    );
    router.flush();
}

/// The next tick as told; the strips told before it are left out.
fn tick(router: &mut Router, heard: &mut UnboundedReceiver<Heard>) -> Tick {
    router.review_tick();
    loop {
        if let Heard::Tick(tick) = heard.try_recv().expect("a tick") {
            return tick;
        }
    }
}

fn strips(heard: &mut UnboundedReceiver<Heard>) -> Option<Vec<ReviewTrack>> {
    let mut last = None;
    while let Ok(heard) = heard.try_recv() {
        if let Heard::Strips(strips) = heard {
            last = Some(strips);
        }
    }
    last
}

fn change(at: ReviewPlace, p: ReviewPart, v: Value, by: &str) -> ReviewChange {
    ReviewChange {
        at,
        p,
        v,
        by: by.into(),
    }
}

/// The set's lists as the marker keeper has them.
fn lists(router: &mut Router, tracks: &[&str]) {
    let mut list = |prop, names| {
        let key = hub_key("band", SONG, prop, false);
        router.reverb.lists.insert(key, named(names));
    };
    list(TRACKS, tracks);
    list(RETURNS, &["Reverb", "To Hall"]);
    router.review_lists();
}

/// The set comes with its lists, and Live answers all that is asked for.
fn settle(router: &mut Router, with: impl Fn(&str, &str) -> Value) {
    lists(router, &["Drums", "Vox 1", "Keys", "Band In"]);
    answer(router, with);
    router.flush();
}

/// Two strips and the way followed, Live answering: the first tick taken.
async fn ready(dir: &std::path::Path) -> (Router, UnboundedReceiver<Heard>) {
    let (mut router, mut heard) = rig(dir);
    router.review_layout(vec![strip(1, "VOX"), strip(2, "KEYS")]);
    router.subs.connected("band");
    settle(&mut router, set);
    let first = tick(&mut router, &mut heard);
    let all = |at| {
        [
            change(at, ReviewPart::Volume, json!(0.5), "live"),
            change(at, ReviewPart::Mute, json!(false), "live"),
        ]
    };
    let places = [Path(0), Path(1), Strip(0), Strip(1)];
    assert_eq!(first.changes, places.map(all).concat());
    let (beat, tempo) = first.mark.place.unwrap();
    assert!((10.0..12.0).contains(&beat), "played on: {beat}");
    assert_eq!((tempo, first.mark.playing), (120.0, true));
    assert_eq!(first.marks.len(), 1, "the set's first place");
    (router, heard)
}

#[tokio::test]
async fn a_mixers_strip_on_the_way_is_followed_by_its_id_without_a_list() {
    let dir = tempfile::tempdir().unwrap();
    let (router, _rx, _records) = offline_router(dir.path());
    let (tx, mut heard) = tokio::sync::mpsc::unbounded_channel();
    let mut cfg = cfg();
    cfg.path[1].strip = Some("strip:band".into());
    let mut router = router.with_review(cfg, tx);
    router.subs.connected("band");
    answer(&mut router, set);
    router.flush();
    let of = |at| {
        [
            change(at, ReviewPart::Volume, json!(0.5), "live"),
            change(at, ReviewPart::Mute, json!(false), "live"),
        ]
    };
    // #385: a mixer has no lists of tracks.
    assert_eq!(tick(&mut router, &mut heard).changes, of(Path(1)));
    // A Live's lists say nothing of it: it stays that strip.
    lists(&mut router, &["Drums", "Band In"]);
    answer(&mut router, set);
    router.flush();
    let both = [of(Path(0)), of(Path(1))].concat();
    assert_eq!(tick(&mut router, &mut heard).changes, both);
}

#[test]
fn the_hubs_own_writers_have_names() {
    assert_eq!(REVIEW_CLIENT, ClientId::MAX - 11);
    assert_eq!(author(REVERB_CLIENT), "rule:reverb");
    assert_eq!(author(SCENES_CLIENT), "rule:scenes");
    assert_eq!(author(7), "page 7");
}

#[test]
fn a_mute_is_a_bool_and_a_value_gone_is_null() {
    assert_eq!(taken(ReviewPart::Mute, Some(&json!(1))), json!(true));
    assert_eq!(taken(ReviewPart::Mute, Some(&json!(false))), json!(false));
    assert_eq!(taken(ReviewPart::Mute, None), Value::Null);
    assert_eq!(taken(ReviewPart::Volume, Some(&json!(0.5))), json!(0.5));
    assert_eq!(taken(ReviewPart::Volume, None), Value::Null);
}

fn two_songs() -> SongMap {
    let cue = |name: &str, time: f64| Cue {
        name: name.into(),
        time: Some(time),
    };
    build(
        &[
            cue("031 Morning Light {C 120 4/4}", 8.0),
            cue("SONG END", 100.0),
            cue("057 Quiet Hill", 120.0),
        ],
        &[],
    )
}

#[test]
fn a_song_is_from_its_start_to_its_end_and_without_an_end_to_the_next() {
    let map = two_songs();
    let at = |beat| song_in(&map, beat).map(|s| (s.number, s.name, s.start));
    assert_eq!(at(7.99), None, "no lead: the song has not started");
    let light = Some((31, "Morning Light".to_string(), 8.0));
    assert_eq!(at(8.0), light);
    assert_eq!(at(99.9), light);
    assert_eq!(at(100.0), None);
    assert_eq!(at(9_999.0), Some((57, "Quiet Hill".to_string(), 120.0)));
}

#[tokio::test]
async fn the_song_is_told_while_the_transport_plays_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, mut heard) = ready(dir.path()).await;
    router.songmap.maps.insert(
        "band".into(),
        super::super::songmap::Read {
            map: two_songs(),
            sections: fohmixer_proto::songmap::SectionsState::None,
            at_ms: 0,
            read_no: 1,
        },
    );
    router.autotune.current_maps.remove("band");
    assert_eq!(
        tick(&mut router, &mut heard).song,
        None,
        "a map from before the connect"
    );
    router.autotune.current_maps.insert("band".into());
    let playing = tick(&mut router, &mut heard);
    assert_eq!(playing.song.map(|s| s.number), Some(31));
    assert!(playing.utc_ms > 1_700_000_000_000);
    push(&mut router, "live_set", PLAYING, json!(false));
    push(&mut router, "live_set", SONG_TIME, json!(12.0));
    let standing = tick(&mut router, &mut heard);
    assert_eq!(standing.song, None);
    assert_eq!(standing.mark.place, Some((12.0, 120.0)));
    assert!(!standing.marks.last().unwrap().playing);
    // Another place while it stands, then a jump on the way.
    push(&mut router, "live_set", SONG_TIME, json!(110.0));
    push(&mut router, "live_set", PLAYING, json!(true));
    push(&mut router, "live_set", SONG_TIME, json!(130.0));
    let jumped = tick(&mut router, &mut heard);
    assert_eq!(jumped.song.map(|s| s.number), Some(57));
    let marks: Vec<_> = jumped.marks.iter().map(|m| (m.playing, m.jump)).collect();
    assert_eq!(marks, [(false, true), (true, false), (true, true)]);
    assert_eq!(jumped.marks[2].place, Some((130.0, 120.0)));
    // A set that goes has no place.
    router.subs.disconnected("band");
    let gone = tick(&mut router, &mut heard);
    assert_eq!((gone.song, gone.mark.place), (None, None));
    assert_eq!(gone.marks.len(), 1);
}

#[tokio::test]
async fn a_change_is_told_once_with_who_made_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, mut heard) = ready(dir.path()).await;
    let vox = "live_set tracks 1 mixer_device volume";
    push(&mut router, vox, "value", json!(0.6));
    push(&mut router, vox, "value", json!(0.7));
    assert_eq!(
        tick(&mut router, &mut heard).changes,
        [change(Strip(0), ReviewPart::Volume, json!(0.7), "live")],
        "the last value of the tick"
    );
    assert_eq!(tick(&mut router, &mut heard).changes, []);

    router.review_wrote(vec![(VOX_VOLUME.to_string(), "page 3".to_string())]);
    push(&mut router, vox, "value", json!(0.8));
    router.review_stage_wrote("band", "live_set tracks 1");
    push(&mut router, "live_set tracks 1", "mute", json!(true));
    push(&mut router, "live_set tracks 2", "mute", json!(true));
    assert_eq!(
        tick(&mut router, &mut heard).changes,
        [
            change(Strip(0), ReviewPart::Volume, json!(0.8), "page 3"),
            change(Strip(0), ReviewPart::Mute, json!(true), "rule:stage_aut"),
            change(Strip(1), ReviewPart::Mute, json!(true), "live"),
        ]
    );
}

#[tokio::test]
async fn a_pages_batch_notes_its_author_as_it_goes_to_live() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, _heard) = ready(dir.path()).await;
    router.on_set(SetMsg {
        client: 4,
        instance: "band".into(),
        target: "live_set tracks 1 mixer_device volume".into(),
        prop: "value".into(),
        value: json!(0.6),
        seq: 1,
        t: 0.0,
        is_final: true,
        hub_ms: 0.0,
        offset_ms: None,
    });
    let review = router.review.as_ref().unwrap();
    assert_eq!(review.authors.of(VOX_VOLUME, Instant::now()), "page 4");
    assert_eq!(review.authors.of(VOX_MUTE, Instant::now()), "live");
}

#[tokio::test]
async fn another_layout_follows_its_strips_and_tells_their_values() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, mut heard) = ready(dir.path()).await;
    push(&mut router, "live_set tracks 2", "mute", json!(true));
    let other = vec![strip(2, "KEYS"), strip(4, "PAD")];
    router.review_layout(other.clone());
    let told = strips(&mut heard).unwrap();
    let labels: Vec<&str> = told.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, ["KEYS", "PAD"]);
    assert_eq!(router.subs.cached(&format!("{VOX_MUTE}|false")), None);
    let hall = hub_key("band", HALL, MUTE, false);
    assert!(router.subs.cached(&hall).is_some());
    // What is known comes at once: the kept strip's own values, on its new
    // place, and nothing of the strip that stood there.
    let changes = tick(&mut router, &mut heard).changes;
    let mutes: Vec<_> = changes
        .iter()
        .filter(|c| c.p == ReviewPart::Mute)
        .map(|c| (c.at, c.v.clone()))
        .collect();
    let ways = [Path(0), Path(1)].map(|at| (at, json!(false)));
    assert_eq!(mutes, [&ways[..], &[(Strip(0), json!(true))]].concat());
    answer(&mut router, set);
    router.flush();
    let changes = tick(&mut router, &mut heard).changes;
    assert!(changes.iter().all(|c| c.at == Strip(1)), "{changes:?}");
    assert_eq!(changes.len(), 2);
    // The same strips served again (another revision) say nothing.
    router.review_layout(other);
    assert_eq!(strips(&mut heard), None);
}

#[tokio::test]
async fn the_way_is_followed_before_any_layout() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, mut heard) = rig(dir.path());
    router.subs.connected("band");
    settle(&mut router, set);
    let changes = tick(&mut router, &mut heard).changes;
    let places: Vec<_> = changes.iter().map(|c| (c.at, c.p)).collect();
    let (volume, mute) = (ReviewPart::Volume, ReviewPart::Mute);
    assert_eq!(
        places,
        [
            (Path(0), volume),
            (Path(0), mute),
            (Path(1), volume),
            (Path(1), mute)
        ]
    );
}

#[test]
fn a_track_is_the_one_of_its_name_wherever_it_is() {
    let tracks = named(&["Drums", "Band In", "Twice"]);
    let returns = named(&["Twice", "To Hall"]);
    let at = |name| track_of(name, &tracks, &returns, Some("Main"));
    assert_eq!(at("Band In"), Some(Anchor::TrackAt { index: 1 }));
    assert_eq!(at("To Hall"), Some(Anchor::ReturnAt { index: 1 }));
    assert_eq!(at("Main"), Some(Anchor::Master));
    assert_eq!(at("Twice"), None, "which one?");
    assert_eq!(at("Band"), None);
    assert_eq!(track_of("Main", &tracks, &returns, None), None);
    assert_eq!(track_of("Drums", &Value::Null, &Value::Null, None), None);
}

#[test]
fn a_tracks_keys_by_name_and_by_place_are_one() {
    let list = |prop, names: &[&str]| (hub_key("band", SONG, prop, false), named(names));
    let lists = BTreeMap::from([
        list(TRACKS, &["Drums", "Keys"]),
        list(RETURNS, &["Drums"]),
        ("band|live_set|scenes|false".to_string(), named(&["Drums"])),
    ]);
    let placed = by_place(&lists);
    let pairs: Vec<_> = placed.iter().map(|(a, b)| (&**a, &**b)).collect();
    let (drums, keys) = ("live_set tracks[name=Drums]", "live_set tracks[name=Keys]");
    let back = "live_set return_tracks[name=Drums]";
    let (volume, mute) = (" mixer_device volume|value", "|mute");
    let key = |target: &str, part: &str| format!("band|{target}{part}");
    let mut wanted = Vec::new();
    for (by_name, by_place) in [
        (back, "live_set return_tracks 0"),
        (drums, "live_set tracks 0"),
        (keys, "live_set tracks 1"),
    ] {
        wanted.push((key(by_name, volume), key(by_place, volume)));
        wanted.push((key(by_name, mute), key(by_place, mute)));
    }
    let wanted: Vec<_> = wanted.iter().map(|(a, b)| (&**a, &**b)).collect();
    assert_eq!(pairs, wanted);
}

#[tokio::test]
async fn a_strip_bound_by_its_name_knows_a_write_by_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, mut heard) = ready(dir.path()).await;
    let target = "live_set tracks[name=Vox 1]";
    let anchor = Anchor::Track {
        name: "Vox 1".into(),
    };
    router.review_layout(vec![ReviewStrip {
        anchor,
        target: target.into(),
        ..strip(1, "VOX")
    }]);
    answer(&mut router, set);
    router.flush();
    tick(&mut router, &mut heard);
    router.review_wrote([(VOX_MUTE.to_string(), "page 3".to_string())]);
    push(&mut router, target, MUTE, json!(true));
    assert_eq!(
        tick(&mut router, &mut heard).changes,
        [change(Strip(0), ReviewPart::Mute, json!(true), "page 3")]
    );
}

#[tokio::test]
async fn a_page_may_write_a_track_of_the_way_by_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, mut heard) = ready(dir.path()).await;
    let named = target_of(&Anchor::Return {
        name: "To Hall".into(),
    });
    let key = set_key("band", &named.unwrap(), MUTE);
    router.review_wrote([(key, "page 3".to_string())]);
    push(&mut router, HALL, MUTE, json!(true));
    assert_eq!(
        tick(&mut router, &mut heard).changes,
        [change(Path(0), ReviewPart::Mute, json!(true), "page 3")]
    );
    let key = set_key("band", HALL, MUTE);
    router.review_wrote([(key, "page 4".to_string())]);
    push(&mut router, HALL, MUTE, json!(false));
    let by = tick(&mut router, &mut heard).changes[0].by.clone();
    assert_eq!(by, "page 4", "or by its place");
}

#[tokio::test]
async fn a_way_follows_its_track_and_one_that_is_gone_is_not_known() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, mut heard) = ready(dir.path()).await;
    let mut list = |router: &mut Router, names: &[&str]| {
        lists(router, names);
        answer(router, |target, prop| match (target, prop) {
            ("live_set tracks 0", MUTE) => json!(true),
            _ => set(target, prop),
        });
        router.flush();
        tick(router, &mut heard).changes
    };
    // Moved: the same track at another index.
    let moved = list(&mut router, &["Band In", "Vox 1", "Keys"]);
    assert_eq!(
        moved
            .iter()
            .find(|c| c.at == Path(1) && c.p == ReviewPart::Mute),
        Some(&change(Path(1), ReviewPart::Mute, json!(true), "live"))
    );
    let gone = list(&mut router, &["Drums", "Vox 1", "Keys"]);
    let gone: Vec<_> = gone.into_iter().filter(|c| c.at == Path(1)).collect();
    assert_eq!(
        gone,
        [ReviewPart::Volume, ReviewPart::Mute].map(|p| change(Path(1), p, Value::Null, "live"))
    );
    // Lists not known (the set is gone) say nothing of it.
    router.reverb.lists.clear();
    router.review_lists();
    let changes = tick(&mut router, &mut heard).changes;
    assert!(changes.iter().all(|c| c.at != Path(1)), "{changes:?}");
}

#[tokio::test]
async fn what_was_heard_of_the_track_before_is_not_the_new_ones() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, mut heard) = ready(dir.path()).await;
    router.review_wrote(vec![(VOX_VOLUME.to_string(), "page 3".to_string())]);
    let vox = "live_set tracks 1 mixer_device volume";
    push(&mut router, vox, "value", json!(0.8));
    push(&mut router, "live_set tracks 3", "mute", json!(true));
    // The way's track is another place now, Live has not answered yet.
    lists(&mut router, &["Band In", "Vox 1", "Keys"]);
    let changes = tick(&mut router, &mut heard).changes;
    assert!(changes.iter().all(|c| c.at != Path(1)), "{changes:?}");
    // The other tracks' stay, with their authors.
    let page = change(Strip(0), ReviewPart::Volume, json!(0.8), "page 3");
    assert!(changes.contains(&page), "{changes:?}");
}

#[tokio::test]
async fn a_faders_value_is_no_new_place() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, mut heard) = ready(dir.path()).await;
    // At 120 BPM the set is 0.8 beats on; the table still holds beat 10.
    tokio::time::sleep(Duration::from_millis(400)).await;
    push(&mut router, "live_set tracks 2", "mute", json!(true));
    let tick = tick(&mut router, &mut heard);
    assert!(tick.marks.iter().all(|m| !m.jump), "{:?}", tick.marks);
    let (beat, _) = tick.mark.place.unwrap();
    assert!(beat > 10.7, "{beat}");
}

#[tokio::test]
async fn a_live_that_went_away_leaves_nothing_known() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, mut heard) = ready(dir.path()).await;
    router.review_offline("master");
    assert_eq!(tick(&mut router, &mut heard).changes, []);
    router.handle(RouterMsg::Live {
        instance: "band".into(),
        event: LiveEvent::Disconnected,
    });
    let gone = tick(&mut router, &mut heard).changes;
    assert_eq!(gone.len(), 8, "{gone:?}");
    assert!(gone.iter().all(|c| c.v == Value::Null && c.by == "live"));
    // It comes again, with all its values.
    router.subs.connected("band");
    settle(&mut router, set);
    let back = tick(&mut router, &mut heard).changes;
    assert_eq!(back.len(), 8);
    assert!(back.iter().all(|c| c.v != Value::Null), "{back:?}");
}

#[tokio::test]
async fn the_main_track_on_the_way_is_never_muted() {
    let dir = tempfile::tempdir().unwrap();
    let (router, _rx, _records) = offline_router(dir.path());
    let (tx, mut heard) = tokio::sync::mpsc::unbounded_channel();
    let mut cfg = cfg();
    cfg.path = vec![way("Main")];
    let mut router = router.with_review(cfg, tx);
    router.subs.connected("band");
    settle(&mut router, set);
    let first = tick(&mut router, &mut heard).changes;
    assert_eq!(first, [], "its name is not read yet");
    router.lufs.masters.insert("band".into(), "Main".into());
    router.review_lists();
    settle(&mut router, set);
    assert_eq!(
        tick(&mut router, &mut heard).changes,
        [
            change(Path(0), ReviewPart::Volume, json!(0.5), "live"),
            change(Path(0), ReviewPart::Mute, json!(false), "live"),
        ]
    );
    let main = "live_set master_track";
    let props: Vec<_> = parts(main).map(|(target, ..)| target).collect();
    assert_eq!(props, ["live_set master_track mixer_device volume"]);
}

#[tokio::test]
async fn the_strips_are_named_by_the_sets_list_and_told_only_when_they_change() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, mut heard) = ready(dir.path()).await;
    router.review_lists();
    assert_eq!(strips(&mut heard), None);
    lists(&mut router, &["Drums", "Vox 2", "Keys", "Band In"]);
    let told = strips(&mut heard).unwrap();
    let names: Vec<Option<&str>> = told.iter().map(|s| s.track.as_deref()).collect();
    assert_eq!(names, [Some("Vox 2"), Some("Keys")]);
    router.review_lists();
    assert_eq!(strips(&mut heard), None);
}

#[tokio::test]
async fn a_fader_live_could_not_give_is_asked_for_again() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, mut heard) = rig(dir.path());
    router.review_layout(vec![strip(1, "VOX")]);
    router.subs.connected("band");
    settle(&mut router, |target, prop| match prop {
        "mute" => Value::Null,
        prop => set(target, prop),
    });
    let changes = tick(&mut router, &mut heard).changes;
    assert!(
        changes
            .iter()
            .all(|c| c.p == ReviewPart::Volume || c.v == Value::Null),
        "{changes:?}"
    );
    answer(&mut router, set);
    router.flush();
    tick(&mut router, &mut heard);
    assert!(
        matches!(
            router.subs.cached(&format!("{VOX_MUTE}|false")),
            Some(Cached::Error(_))
        ),
        "not before its time"
    );
    router.review.as_mut().unwrap().afresh = Instant::now() - AFRESH;
    tick(&mut router, &mut heard);
    answer(&mut router, set);
    router.flush();
    let changes = tick(&mut router, &mut heard).changes;
    assert_eq!(
        changes,
        [Path(0), Path(1), Strip(0)].map(|at| change(at, ReviewPart::Mute, json!(false), "live"))
    );
    let ms = Duration::from_millis;
    assert!(!afresh_due(ms(9_999)) && afresh_due(ms(10_000)));
}

#[tokio::test]
async fn a_router_without_a_recording_follows_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, _rx, _records) = offline_router(dir.path());
    router.review_layout(vec![strip(1, "VOX")]);
    router.review_lists();
    router.review_wrote(vec![(VOX_MUTE.to_string(), "page 3".to_string())]);
    router.review_tick();
    assert_eq!(router.subs.cached(&format!("{VOX_MUTE}|false")), None);
    assert!(router.review.is_none());
}

#[tokio::test]
async fn the_ticks_end_with_the_router() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let ticks = tokio::spawn(review_ticks(tx, Duration::from_millis(1)));
    assert!(matches!(rx.recv().await, Some(RouterMsg::ReviewTick)));
    drop(rx);
    let over = tokio::time::timeout(Duration::from_secs(10), ticks).await;
    over.expect("they end").unwrap();
}
