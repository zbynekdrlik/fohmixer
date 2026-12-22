use super::*;

pub(in super::super) fn song(name: &str, start: f64, end: f64) -> Song {
    Song {
        name: name.into(),
        start,
        end,
    }
}

pub(in super::super) fn songs() -> Vec<Song> {
    vec![
        song("001 One", 100.0, 200.0),
        song("002 Two", 200.0, 300.0),
        song("003 Three", 400.0, 500.0),
    ]
}

#[test]
fn a_song_begins_eight_beats_early_and_ends_at_its_end() {
    let songs = songs();
    let at = |pos| song_at(&songs, pos).map(|s| s.name.as_str());
    assert_eq!(at(91.9), None);
    assert_eq!(at(92.0), Some("001 One"));
    assert_eq!(at(100.0), Some("001 One"));
    assert_eq!(at(191.9), Some("001 One"));
    assert_eq!(
        at(192.0),
        Some("002 Two"),
        "a start just before the next song"
    );
    assert_eq!(at(299.9), Some("002 Two"));
    assert_eq!(at(300.0), None);
    assert!(songs[0].holds(92.0) && !songs[0].holds(91.9));
    assert!(songs[0].holds(199.9) && !songs[0].holds(200.0));
    // Two starts within the lead: the nearer one, whatever the list's order.
    let near = [song("B", 14.0, 20.0), song("A", 12.0, 14.0)];
    assert_eq!(song_at(&near, 10.0).unwrap().name, "A");
    assert_eq!(song_at(&near, 12.0).unwrap().name, "B", "the one to come");
}

#[test]
fn the_maps_songs_carry_number_and_name_and_an_open_one_lasts_to_the_next() {
    use fohmixer_proto::songmap::{Cue, build};
    let cue = |name: &str, time: f64| Cue {
        name: name.into(),
        time: Some(time),
    };
    let map = build(
        &[
            cue("001 One {C 120}", 10.0),
            cue("SONG END", 20.0),
            cue("012 Two {D 90}", 30.0),
            cue("013 Three {D 90}", 40.0),
        ],
        &[],
    );
    assert_eq!(
        songs_of(&map),
        vec![
            song("001 One", 10.0, 20.0),
            song("012 Two", 30.0, 40.0),
            song("013 Three", 40.0, f64::INFINITY),
        ]
    );
}

#[test]
fn a_jump_is_what_the_tempo_cannot_reach() {
    // 500 ms at 120 bpm is one beat.
    assert!(!jumped(10.0, 11.0, 500.0, Some(120.0)));
    assert!(!jumped(10.0, 13.0, 500.0, Some(120.0)));
    assert!(jumped(10.0, 13.1, 500.0, Some(120.0)));
    assert!(!jumped(10.0, 9.75, 500.0, Some(120.0)));
    assert!(jumped(10.0, 9.7, 500.0, Some(120.0)));
    assert!(!jumped(10.0, 12.0, -500.0, Some(120.0)), "a clock set back");
    // With no tempo Live's fastest counts: 500 ms are 8.325 beats.
    assert!(!jumped(10.0, 20.3, 500.0, None));
    assert!(jumped(10.0, 20.4, 500.0, None));
}

#[test]
fn a_place_before_the_line_or_long_behind_it_may_be_a_small_jump() {
    let steps = |moves: &[f64]| {
        let mut line = Line::default();
        moves.iter().map(|m| line.step(*m, 0.0)).collect::<Vec<_>>()
    };
    assert_eq!(steps(&[OFF_BEATS]), [None]);
    assert_eq!(steps(&[0.125]), [Some(0.125)]);
    assert_eq!(
        steps(&[0.0625, 0.0625]),
        [None, None],
        "from the most it was"
    );
    assert_eq!(steps(&[-0.0625, 0.25]), [None, Some(0.1875)]);
    assert_eq!(steps(&[-OFF_BEATS]), [None]);
    assert_eq!(steps(&[-OFF_BEATS, 0.0, 0.0, 0.0, 0.0]), [None; 5]);
    assert_eq!(steps(&[-0.125]), [Some(-0.125)], "a step back");
    // Behind the line: only the fifth in a row, and a place on it ends it.
    let mut line = Line::default();
    assert_eq!(line.step(0.0, 0.5), None);
    for _ in 2..LATE {
        assert_eq!(line.step(0.5, 0.5), None);
    }
    let mut back = line.clone();
    assert_eq!(back.step(1.0, 0.5), None, "told late, and there again");
    assert_eq!(back.step(0.0, 0.5), None);
    line.proved();
    assert_eq!(
        line.step(0.5, 0.5),
        Some(-0.5),
        "a look does not begin it anew"
    );
    // It begins anew where it was off, and at a look.
    assert_eq!(line.step(-0.0625, 0.0), None);
    line.proved();
    assert_eq!(line.step(0.125, 0.0), Some(0.125));
}
