use fohmixer_proto::review::ReviewSong;
use fohmixer_proto::review::reads::DayPart;

use super::*;

const SONG: &str = "song-1";
const NEXT: &str = "song-2";
const LEN: u64 = 240_000;
const HERE: &str = "Band mix to the PA";
const SOON: &str = "Loading for the hall";
const THERE: &str = "In the hall now, not here";

fn song(file: &str) -> ReviewTake {
    ReviewTake {
        file: file.into(),
        song: ReviewSong {
            number: 1,
            name: "First Song".into(),
            start: 0.0,
        },
        part: DayPart::Service,
        clock_s: 36_000,
        len_ms: LEN,
        gaps: None,
        backing: None,
    }
}

fn state(phase: HallPhase, file: &str, at_ms: u64) -> HallState {
    HallState {
        phase,
        file: Some(file.into()),
        at_ms,
        mine: true,
        strip: None,
        why: None,
    }
}

/// The hall is not this page's, for `why`.
fn not_mine(why: Option<HallWhy>) -> HallState {
    HallState {
        phase: HallPhase::Off,
        file: None,
        at_ms: 0,
        mine: false,
        strip: None,
        why,
    }
}

fn open(file: &str, at_ms: u64, play: bool) -> HallAsk {
    HallAsk::Open {
        file: file.into(),
        at_ms,
        play,
    }
}

/// Pressed a minute into the song while it played here.
fn pressed() -> Pa {
    let mut pa = Pa::default();
    pa.press(&song(SONG), 60_000, true, 900.0);
    pa
}

/// And the hub was asked for it at 1 s of the page's clock.
fn asked() -> Pa {
    let mut pa = pressed();
    let ask = pa.told(&not_mine(None), 1_000.0);
    assert_eq!(ask, Some(open(SONG, 60_000, true)));
    pa
}

/// It plays in the hall since 2 s of the page's clock.
fn held() -> Pa {
    let mut pa = asked();
    let plays = state(HallPhase::Playing, SONG, 60_100);
    assert_eq!(pa.told(&plays, 2_000.0), None);
    pa
}

#[test]
fn a_press_asks_for_the_song_once_the_hub_is_heard() {
    let off = Pa::default();
    assert!(!off.on() && !off.plays());
    assert_eq!((off.place(0.0), off.sounds(false)), (None, HERE));
    let pa = pressed();
    assert!(pa.on() && pa.plays());
    assert_eq!((pa.place(5_000.0), pa.sounds(false)), (Some(60_000), SOON));
    let mut pa = asked();
    assert!(pa.on() && pa.plays());
    assert_eq!((pa.place(5_000.0), pa.sounds(false)), (Some(60_000), SOON));
    // Another page's news is no answer to it.
    assert_eq!(pa.told(&not_mine(None), 1_100.0), None);
    assert_eq!(pa.sounds(false), SOON);
    // Pressed while it stood here, it is loaded and stands there.
    let mut stands = Pa::default();
    stands.press(&song(SONG), 7, false, 0.0);
    assert!(!stands.plays());
    let ask = stands.told(&not_mine(None), 1.0);
    assert_eq!(ask, Some(open(SONG, 7, false)));
}

#[test]
fn the_place_goes_on_from_the_hubs_word_while_it_plays() {
    let mut pa = held();
    assert_eq!(pa.sounds(false), THERE);
    assert_eq!(pa.place(2_000.0), Some(60_100));
    assert_eq!(pa.place(3_500.9), Some(61_600));
    assert_eq!(pa.place(1_990.0), Some(60_100), "never back");
    assert_eq!(pa.place(1e9), Some(LEN), "never past its end");
    pa.told(&state(HallPhase::Paused, SONG, 61_000), 3_000.0);
    assert!(!pa.plays());
    assert_eq!((pa.place(9_000.0), pa.sounds(false)), (Some(61_000), THERE));
    // Loading says nothing of what it will do.
    let mut pa = asked();
    pa.told(&state(HallPhase::Loading, SONG, 5), 1_100.0);
    assert!(pa.plays());
    assert_eq!((pa.place(9_000.0), pa.sounds(false)), (Some(5), SOON));
}

#[test]
fn a_refusal_is_said_for_ten_seconds() {
    let words = [
        (HallWhy::Band, "The hall is in use: the band plays"),
        (HallWhy::Speech, "The hall is in use: somebody speaks"),
        (HallWhy::Music, "The hall is in use: music plays"),
        (
            HallWhy::BandUnknown,
            "Not in the hall: the band's Live is not heard",
        ),
        (
            HallWhy::Unheard,
            "Not in the hall: it is not known yet whether it is quiet there",
        ),
        (
            HallWhy::Master,
            "Not in the hall: the master Live does not answer",
        ),
        (
            HallWhy::File,
            "Not in the hall: this recording cannot be read",
        ),
        (
            HallWhy::Refused,
            "Not in the hall: the master Live does not take the song",
        ),
        (HallWhy::Taken, "Not in the hall: another page plays there"),
        (
            HallWhy::Gone,
            "Not in the hall: the hub did not hear this page",
        ),
    ];
    for (why, said) in words {
        let mut pa = asked();
        assert_eq!(pa.told(&not_mine(Some(why)), 2_000.0), None);
        assert!(!pa.on() && !pa.plays() && pa.refused());
        assert_eq!(pa.said(), Some(said));
        let last = 2_000.0 + REFUSED_MS - 0.5;
        assert!(!pa.due(last));
        pa.tick(last);
        assert!(pa.refused());
        assert!(pa.due(2_000.0 + REFUSED_MS));
        pa.tick(2_000.0 + REFUSED_MS);
        assert_eq!(pa, Pa::default());
    }
}

#[test]
fn an_end_is_said_until_the_next_press() {
    let mut pa = held();
    pa.told(&not_mine(Some(HallWhy::Band)), 3_000.0);
    assert!(!pa.on() && !pa.plays() && !pa.refused());
    assert_eq!(pa.said(), Some("Stopped in the hall: the band plays"));
    assert!(!pa.due(1e9));
    pa.press(&song(SONG), 0, true, 1e9);
    assert_eq!(pa.said(), None);
    // The song's end is no news, and the key's own release none either.
    let mut pa = held();
    pa.told(&not_mine(None), 3_000.0);
    assert!(!pa.on() && !pa.plays() && !pa.refused());
    assert_eq!((pa.said(), pa.place(3_000.0)), (None, None));
    let mut pa = held();
    assert_eq!(pa.release(), Some(HallAsk::Off));
    assert_eq!(pa, Pa::default());
    // What the hub says of the hall later is not this page's.
    assert_eq!(pa.told(&not_mine(Some(HallWhy::Band)), 4_000.0), None);
    assert_eq!(pa, Pa::default());
}

#[test]
fn a_muted_pa_is_said_while_the_song_is_there() {
    let pa = held();
    assert_eq!(pa.sounds(true), "PA is muted");
    assert!(pa.shut(true) && !pa.shut(false));
    // Before that there is nothing to open it for.
    for pa in [Pa::default(), pressed(), asked()] {
        assert_eq!(pa.sounds(true), pa.sounds(false));
        assert!(!pa.shut(true));
    }
}

#[test]
fn a_hub_that_never_answers_is_said() {
    let mut pa = Pa::default();
    pa.lost(1.0);
    assert_eq!(pa, Pa::default());
    // A socket that did not open at once is no loss: it is tried again.
    let mut pa = pressed();
    pa.lost(901.0);
    assert_eq!(pa, pressed());
    for (mut pa, since) in [(pressed(), 900.0), (asked(), 1_000.0)] {
        let last = since + NO_HUB_MS - 0.5;
        assert!(!pa.due(last));
        pa.tick(last);
        assert!(pa.on());
        assert!(pa.due(since + NO_HUB_MS));
        pa.tick(since + NO_HUB_MS);
        assert!(!pa.on() && pa.refused());
        assert_eq!(pa.said(), Some("Not in the hall: the hub does not answer"));
    }
    // A song may play for long.
    assert!(!held().due(1e9));
}

/// It plays since 2 s, and the socket went at 10 s.
fn lost() -> Pa {
    let mut pa = held();
    pa.lost(10_000.0);
    pa
}

fn back() -> Option<HallAsk> {
    Some(HallAsk::Back { file: SONG.into() })
}

/// The song goes on there, for another page or for none.
fn there() -> HallState {
    HallState {
        mine: false,
        ..state(HallPhase::Playing, SONG, 70_000)
    }
}

#[test]
fn a_page_whose_socket_went_asks_for_its_song_back() {
    let mut pa = lost();
    assert!(pa.on() && pa.plays() && pa.said().is_none());
    assert_eq!(pa.sounds(true), "Waiting for the hub");
    // The song goes on there, as far as the page knows.
    assert_eq!(pa.place(11_000.0), Some(69_100));
    assert_eq!(pa.told(&there(), 12_000.0), back());
    // Told to every page, it is no answer.
    assert_eq!(pa.told(&there(), 12_010.0), None);
    let mine = state(HallPhase::Playing, SONG, 70_200);
    assert_eq!(pa.told(&mine, 12_100.0), None);
    assert!(pa.on() && pa.plays());
    assert_eq!(
        (pa.place(12_200.0), pa.sounds(false)),
        (Some(70_300), THERE)
    );
    // One that had not begun yet too.
    let mut pa = asked();
    pa.lost(1_500.0);
    assert_eq!((pa.place(9_000.0), pa.plays()), (Some(60_000), true));
    assert_eq!(pa.told(&there(), 1_600.0), back());
}

#[test]
fn a_hub_that_stays_away_has_five_seconds() {
    let mut pa = lost();
    // A socket that goes again has no longer.
    pa.lost(12_000.0);
    assert!(!pa.due(10_000.0 + NO_HUB_MS - 0.5));
    assert!(pa.due(10_000.0 + NO_HUB_MS));
    pa.tick(10_000.0 + NO_HUB_MS);
    assert!(!pa.on() && !pa.refused());
    let words = "The hub does not answer: the song may still play in the hall";
    assert_eq!(pa.said(), Some(words));
    // A page nobody saw for ten minutes has it from then on.
    let mut pa = lost();
    pa.seen(600_000.0);
    assert!(!pa.due(600_000.0 + NO_HUB_MS - 0.5));
    assert!(pa.due(600_000.0 + NO_HUB_MS));
    // So has the question for the song.
    let mut pa = lost();
    pa.told(&there(), 14_000.0);
    assert!(!pa.due(14_000.0 + NO_HUB_MS - 0.5));
    assert!(pa.due(14_000.0 + NO_HUB_MS));
    let mut pa = held();
    pa.seen(5_000.0);
    assert_eq!(pa, held());
}

#[test]
fn a_song_that_is_gone_meanwhile_is_said_unless_it_was_over() {
    let over = 2_000.0 + (LEN - 60_100) as f64;
    for asked in [false, true] {
        let gone = not_mine(asked.then_some(HallWhy::Gone));
        let mut early = lost();
        let mut late = lost();
        if asked {
            assert_eq!(early.told(&there(), 11_000.0), back());
            assert_eq!(late.told(&there(), 11_000.0), back());
        }
        assert_eq!(early.told(&gone, over - 1.0), None);
        assert!(!early.on() && !early.refused());
        assert_eq!(early.said(), Some("It does not play in the hall any more"));
        let before = late.clone();
        assert_eq!(late.told(&gone, over), None);
        assert_eq!((late.on(), late.said()), (false, None));
        assert_eq!(late.left(&before, over), Some(LEN));
    }
    // Another page has the hall by now.
    let mut pa = lost();
    assert_eq!(pa.told(&there(), 11_000.0), back());
    pa.told(&not_mine(Some(HallWhy::Taken)), 11_100.0);
    let words = "Stopped in the hall: another page plays there";
    assert_eq!(pa.said(), Some(words));
}

#[test]
fn what_is_pressed_with_no_hub_counts_once_it_is_there() {
    let mine = state(HallPhase::Playing, SONG, 70_200);
    let mut pa = lost();
    assert_eq!(pa.toggle(), None);
    assert!(!pa.plays());
    assert_eq!(pa.told(&there(), 12_000.0), back());
    assert_eq!(pa.told(&mine, 12_100.0), Some(HallAsk::Pause));
    assert!(pa.on() && !pa.plays());
    // The key: on until the hub took it.
    let mut pa = lost();
    assert_eq!(pa.release(), None);
    assert!(pa.on() && !pa.plays());
    assert_eq!(pa.told(&there(), 12_000.0), back());
    assert_eq!(pa.told(&mine, 12_100.0), Some(HallAsk::Off));
    assert_eq!(pa, Pa::default());
    // With nothing there any more it is off, and nothing is said.
    let mut pa = lost();
    assert_eq!(pa.release(), None);
    assert_eq!(pa.told(&not_mine(None), 12_000.0), None);
    assert_eq!(pa, Pa::default());
    // Another song is asked for as after a press.
    let mut pa = lost();
    assert_eq!(pa.release(), None);
    assert_eq!(pa.open(&song(NEXT), true, 12_000.0), None);
    assert_eq!((pa.place(13_000.0), pa.sounds(false)), (Some(0), SOON));
    let ask = pa.told(&there(), 13_000.0);
    assert_eq!(ask, Some(open(NEXT, 0, true)));
    let next = state(HallPhase::Playing, NEXT, 0);
    assert_eq!(pa.told(&next, 13_100.0), None);
    assert!(pa.on() && pa.plays());
}

#[test]
fn the_page_goes_on_where_the_hall_left_the_song() {
    let before = held();
    assert_eq!(before.left(&before, 3_000.0), None, "it is on");
    let mut pa = before.clone();
    pa.release();
    assert_eq!(pa.left(&before, 3_000.0), Some(61_100));
    assert_eq!(pa.left(&pa, 3_000.0), None, "it was off");
    let mut pa = before.clone();
    pa.told(&not_mine(Some(HallWhy::Band)), 3_000.0);
    assert_eq!(pa.left(&before, 3_000.0), Some(61_100));
    // The hub's word of its end comes a little early or late.
    let mut pa = before.clone();
    pa.told(&not_mine(None), 3_000.0);
    assert_eq!(pa.left(&before, 3_000.0), Some(LEN));
    // The next one is not over.
    pa.press(&song(NEXT), 5, true, 4_000.0);
    let before = pa.clone();
    pa.release();
    assert_eq!(pa.left(&before, 4_000.0), Some(5));
}

#[test]
fn play_and_pause_are_the_halls() {
    let mut pa = held();
    assert_eq!(pa.toggle(), Some(HallAsk::Pause));
    assert!(!pa.plays());
    assert_eq!(pa.toggle(), Some(HallAsk::Play));
    assert!(pa.plays());
    assert_eq!(pa.pause(), Some(HallAsk::Pause));
    assert_eq!(pa.pause(), None, "it stands");
    assert!(!pa.plays());
    let mut pa = asked();
    assert_eq!(pa.toggle(), Some(HallAsk::Pause));
    // Before the hub is heard it is how the song will begin.
    let mut pa = pressed();
    assert_eq!(pa.toggle(), None);
    let ask = pa.told(&not_mine(None), 1_000.0);
    assert_eq!(ask, Some(open(SONG, 60_000, false)));
    let mut off = Pa::default();
    assert_eq!(off.toggle(), None);
    assert_eq!(off, Pa::default());
}

#[test]
fn a_play_that_is_refused_leaves_the_song_loaded() {
    let mut pa = held();
    pa.told(&state(HallPhase::Paused, SONG, 61_000), 3_000.0);
    assert_eq!(pa.toggle(), Some(HallAsk::Play));
    let mut refused = state(HallPhase::Paused, SONG, 61_000);
    refused.why = Some(HallWhy::Speech);
    pa.told(&refused, 4_000.0);
    assert!(pa.on() && !pa.plays() && !pa.refused());
    assert_eq!(pa.said(), Some("The hall is in use: somebody speaks"));
    assert!(pa.due(4_000.0 + REFUSED_MS));
    pa.tick(4_000.0 + REFUSED_MS);
    assert!(pa.on() && pa.said().is_none());
    // And a play that goes through clears it.
    pa.told(&refused, 15_000.0);
    pa.told(&state(HallPhase::Playing, SONG, 61_000), 15_500.0);
    assert_eq!(pa.said(), None);
}

#[test]
fn a_jump_stands_there_until_the_hub_says_more() {
    let mut pa = held();
    let ask = pa.seek(90_000, 4_000.0);
    assert_eq!(ask, Some(HallAsk::Place { at_ms: 90_000 }));
    assert_eq!(pa.place(4_000.0), Some(90_000));
    assert_eq!(pa.place(4_500.0), Some(90_500));
    let mut pa = asked();
    let ask = pa.seek(5, 4_000.0);
    assert_eq!(ask, Some(HallAsk::Place { at_ms: 5 }));
    assert_eq!(pa.place(9_000.0), Some(5));
    let mut pa = pressed();
    assert_eq!(pa.seek(5, 950.0), None);
    let ask = pa.told(&not_mine(None), 1_000.0);
    assert_eq!(ask, Some(open(SONG, 5, true)));
}

#[test]
fn another_song_goes_to_the_hall_too() {
    let next = song(NEXT);
    let mut pa = held();
    let ask = pa.open(&next, true, 3_000.0);
    assert_eq!(ask, Some(open(NEXT, 0, true)));
    assert_eq!((pa.place(4_000.0), pa.sounds(false)), (Some(0), SOON));
    // The hub's last word of the song before it.
    pa.told(&state(HallPhase::Paused, SONG, 61_000), 3_010.0);
    assert!(pa.plays());
    assert_eq!((pa.place(4_000.0), pa.sounds(false)), (Some(0), SOON));
    pa.told(&state(HallPhase::Playing, NEXT, 0), 5_000.0);
    assert_eq!((pa.place(6_000.0), pa.sounds(false)), (Some(1_000), THERE));
    let ask = pa.open(&song(SONG), false, 7_000.0);
    assert_eq!(ask, Some(open(SONG, 0, false)));
    assert!(!pa.plays());
    // Before the hub is heard only the song changes.
    let mut pa = pressed();
    assert_eq!(pa.open(&next, false, 950.0), None);
    assert!(!pa.plays());
    let ask = pa.told(&not_mine(None), 1_000.0);
    assert_eq!(ask, Some(open(NEXT, 0, false)));
    // With the key off it is nothing to the hall, but the old line goes.
    let mut pa = held();
    pa.told(&not_mine(Some(HallWhy::Taken)), 3_000.0);
    assert_eq!(pa.open(&next, true, 4_000.0), None);
    assert_eq!(pa, Pa::default());
}
