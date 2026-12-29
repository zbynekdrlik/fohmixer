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

/// The page's asks count from here; its first ones.
const FIRST: u64 = 5 << 20;
const ONE: u64 = FIRST + 1;
const TWO: u64 = FIRST + 2;
const THREE: u64 = FIRST + 3;
/// The hub's clock is ahead by this.
const AHEAD: i64 = 7_000;

fn new() -> Pa {
    Pa::new(FIRST)
}

/// Nothing is held, asked for or said.
fn is_off(pa: &Pa) -> bool {
    *pa == Pa::new(pa.count)
}

fn state(phase: HallPhase, hold: u64, at_ms: u64) -> HallState {
    HallState {
        phase,
        now_ms: 0,
        hold: Some(hold),
        file: Some(SONG.into()),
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
        now_ms: 0,
        hold: None,
        file: None,
        at_ms: 0,
        mine: false,
        strip: None,
        why,
    }
}

/// What the hub says at `now` of the page's clock, with its own.
fn at(state: HallState, now: f64) -> HallState {
    let now_ms = now as u64 + AHEAD as u64;
    HallState { now_ms, ..state }
}

/// Whether `ask` is this one, whenever it was asked for.
#[track_caller]
fn opens(ask: Option<HallAsk>, n: u64, file: &str, at_ms: u64, play: bool) {
    let Some(HallAsk::Open { asked_ms, .. }) = ask else {
        panic!("{ask:?}");
    };
    let file = file.into();
    let open = HallAsk::Open {
        n,
        file,
        at_ms,
        play,
        asked_ms,
    };
    assert_eq!(ask, Some(open));
}

#[track_caller]
fn plays(ask: Option<HallAsk>, n: u64) {
    assert!(
        matches!(&ask, Some(HallAsk::Play { n: of, .. }) if *of == n),
        "{ask:?}"
    );
}

fn pause(n: u64) -> Option<HallAsk> {
    Some(HallAsk::Pause { n })
}

fn off(n: u64) -> Option<HallAsk> {
    Some(HallAsk::Off { n })
}

/// Pressed a minute into the song while it played here.
fn pressed() -> Pa {
    let mut pa = new();
    assert_eq!(pa.press(&song(SONG), 60_000, true, 900.0), None);
    pa
}

/// And the hub was asked for it at 1 s of the page's clock.
fn asked() -> Pa {
    let mut pa = pressed();
    let ask = pa.told(&not_mine(None), 1_000.0);
    opens(ask, ONE, SONG, 60_000, true);
    pa
}

/// It plays in the hall since 2 s of the page's clock.
fn held() -> Pa {
    let mut pa = asked();
    let plays = state(HallPhase::Playing, ONE, 60_100);
    assert_eq!(pa.told(&plays, 2_000.0), None);
    pa
}

#[test]
fn a_press_asks_for_the_song_once_the_hub_is_heard() {
    let off = new();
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
    let mut stands = new();
    stands.press(&song(SONG), 7, false, 0.0);
    assert!(!stands.plays());
    let ask = stands.told(&not_mine(None), 1.0);
    opens(ask, ONE, SONG, 7, false);
}

#[test]
fn the_place_goes_on_from_the_hubs_word_while_it_plays() {
    let mut pa = held();
    assert_eq!(pa.sounds(false), THERE);
    assert_eq!(pa.place(2_000.0), Some(60_100));
    assert_eq!(pa.place(3_500.9), Some(61_600));
    assert_eq!(pa.place(1_990.0), Some(60_100), "never back");
    assert_eq!(pa.place(1e9), Some(LEN), "never past its end");
    pa.told(&state(HallPhase::Paused, ONE, 61_000), 3_000.0);
    assert!(!pa.plays());
    assert_eq!((pa.place(9_000.0), pa.sounds(false)), (Some(61_000), THERE));
    // Loading says nothing of what it will do.
    let mut pa = asked();
    pa.told(&state(HallPhase::Loading, ONE, 5), 1_100.0);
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
        // It may be why the song before it ended: this one is taken back.
        assert_eq!(pa.told(&not_mine(Some(why)), 2_000.0), off(ONE));
        assert!(!pa.on() && !pa.plays() && pa.refused());
        assert_eq!(pa.said(), Some(said));
        let last = 2_000.0 + REFUSED_MS - 0.5;
        assert!(!pa.due(last));
        pa.tick(last);
        assert!(pa.refused());
        assert!(pa.due(2_000.0 + REFUSED_MS));
        pa.tick(2_000.0 + REFUSED_MS);
        assert!(is_off(&pa));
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
    let mut pa = new();
    assert_eq!(pa.told(&not_mine(Some(HallWhy::Band)), 4_000.0), None);
    assert!(is_off(&pa), "not this page's");
}

#[test]
fn a_muted_pa_is_said_while_the_song_is_there() {
    let pa = held();
    assert_eq!(pa.sounds(true), "PA is muted");
    assert!(pa.shut(true) && !pa.shut(false));
    // Before that there is nothing to open it for.
    for pa in [new(), pressed(), asked()] {
        assert_eq!(pa.sounds(true), pa.sounds(false));
        assert!(!pa.shut(true));
    }
}

#[test]
fn the_key_is_off_at_once_and_the_socket_stays_until_the_hub_says_so() {
    let mine = state(HallPhase::Playing, ONE, 61_000);
    let mut pa = held();
    assert_eq!(pa.release(3_000.0), off(TWO));
    assert!(!pa.on() && pa.holds() && !pa.plays() && !pa.refused());
    assert_eq!((pa.place(3_000.0), pa.sounds(true)), (None, HERE));
    // A word from before it was taken, and what the page's own keys do.
    assert_eq!(pa.told(&mine, 3_000.0), None);
    assert_eq!((pa.toggle(3_000.0), pa.pause(3_000.0)), (None, None));
    assert_eq!(pa.open(&song(NEXT), true, 3_000.0, 3_000.0), None);
    assert!(pa.holds() && !pa.on() && !pa.due(3_000.0 + NO_HUB_MS - 0.5));
    let mut dead = pa.clone();
    assert_eq!(dead.tick(3_000.0 + NO_HUB_MS), None);
    let words = "The hub does not answer: the song may still play in the hall";
    assert_eq!((dead.said(), dead.hush()), (Some(words), off(TWO)));
    assert_eq!(pa.told(&not_mine(None), 3_100.0), None);
    assert!(is_off(&pa));
    // One that the hub was only asked for has no number yet.
    let mut pa = asked();
    assert_eq!(pa.release(3_000.0), off(TWO));
    let taken = state(HallPhase::Loading, ONE, 60_000);
    assert_eq!(pa.told(&taken, 1_100.0), None);
    assert!(pa.holds());
    pa.told(&not_mine(None), 1_200.0);
    assert!(is_off(&pa));
    // One that no hub was asked for is over at once.
    let mut pa = pressed();
    assert_eq!(pa.release(3_000.0), None);
    assert!(is_off(&pa));
    // Pressed again before the hub's word, it is a press like any other.
    let mut pa = held();
    pa.release(3_000.0);
    let ask = pa.press(&song(SONG), 5, true, 3_000.0);
    opens(ask, THREE, SONG, 5, true);
    assert!(pa.on() && pa.plays());
    pa.told(&not_mine(None), 3_050.0);
    assert!(pa.on(), "of the song before");
}

#[test]
fn a_hub_that_never_answers_is_said() {
    let mut pa = new();
    pa.lost(1.0);
    assert!(is_off(&pa));
    // A socket that did not open at once is no loss: it is tried again.
    let mut pa = pressed();
    pa.lost(901.0);
    assert_eq!(pa, pressed());
    for (mut pa, since, ask) in [(pressed(), 900.0, None), (asked(), 1_000.0, off(TWO))] {
        let last = since + NO_HUB_MS - 0.5;
        assert!(!pa.due(last));
        assert_eq!(pa.tick(last), None);
        assert!(pa.on());
        assert!(pa.due(since + NO_HUB_MS));
        // Asked, it may play all the same: the hub is told.
        assert_eq!(pa.tick(since + NO_HUB_MS), ask);
        assert!(!pa.on() && pa.refused());
        assert_eq!(pa.holds(), ask.is_some());
        let words = Some("Not in the hall: the hub does not answer");
        assert_eq!(pa.said(), words);
        pa.told(&not_mine(None), since + NO_HUB_MS + 1.0);
        assert!(!pa.holds());
        assert_eq!(pa.said(), words, "for ten seconds");
        pa.tick(since + NO_HUB_MS + REFUSED_MS);
        assert!(is_off(&pa));
    }
    // A song may play for long.
    assert!(!held().due(1e9));
    // A page that slept in between has its time from then on.
    let mut pa = asked();
    pa.seen(60_000.0);
    assert!(!pa.due(60_000.0 + NO_HUB_MS - 0.5));
    assert!(pa.due(60_000.0 + NO_HUB_MS));
    let mut pa = pressed();
    pa.seen(60_000.0);
    assert!(!pa.due(60_000.0 + NO_HUB_MS - 0.5));
    let ask = pa.told(&not_mine(None), 60_100.0);
    // Nothing begins so long after a press.
    opens(ask, ONE, SONG, 60_000, false);
    // Nor with a hub that is heard late.
    let mut pa = pressed();
    let ask = pa.told(&not_mine(None), 900.0 + NO_HUB_MS);
    opens(ask, ONE, SONG, 60_000, false);
    assert!(pa.on() && !pa.plays());
}

/// It plays since 2 s, and the socket went at 10 s.
fn lost() -> Pa {
    let mut pa = held();
    pa.lost(10_000.0);
    pa
}

const BACK: Option<HallAsk> = Some(HallAsk::Back { hold: ONE });

/// The song goes on there, for another page or for none.
fn there() -> HallState {
    HallState {
        mine: false,
        ..state(HallPhase::Playing, ONE, 70_000)
    }
}

/// The same recording, opened by another page.
fn others() -> HallState {
    HallState {
        hold: Some((6 << 20) + 1),
        ..there()
    }
}

#[test]
fn a_page_whose_socket_went_asks_for_its_song_back() {
    let mut pa = lost();
    assert!(pa.on() && pa.plays() && pa.waits() && pa.said().is_none());
    assert!(!held().waits());
    assert_eq!(pa.sounds(true), "Waiting for the hub");
    // The song goes on there, as far as the page knows.
    assert_eq!(pa.place(11_000.0), Some(69_100));
    assert_eq!(pa.told(&there(), 12_000.0), BACK);
    // Told to every page, it is no answer.
    assert_eq!(pa.told(&there(), 12_010.0), None);
    let mine = state(HallPhase::Playing, ONE, 70_200);
    assert_eq!(pa.told(&mine, 12_100.0), None);
    assert!(pa.on() && pa.plays());
    assert_eq!(
        (pa.place(12_200.0), pa.sounds(false)),
        (Some(70_300), THERE)
    );
    // The answer lost too, it asks again.
    let mut pa = lost();
    assert_eq!(pa.told(&there(), 12_000.0), BACK);
    pa.lost(12_050.0);
    assert_eq!(pa.told(&there(), 12_300.0), BACK);
}

#[test]
fn a_song_asked_for_a_moment_before_the_loss_is_asked_for_again() {
    let late = 900.0 + NO_HUB_MS;
    for state in [not_mine(None), others()] {
        let mut pa = asked();
        pa.lost(1_500.0);
        assert_eq!((pa.place(9_000.0), pa.plays()), (Some(60_000), true));
        let ask = pa.told(&state, late - 0.5);
        opens(ask, TWO, SONG, 60_000, true);
        assert_eq!(pa.sounds(false), SOON);
        // Later nothing begins by itself.
        let mut pa = asked();
        pa.lost(1_500.0);
        let ask = pa.told(&state, late);
        opens(ask, TWO, SONG, 60_000, false);
        assert!(pa.on() && !pa.plays());
    }
    // The hub heard it: it is there, and taken up whenever it is.
    let mut pa = asked();
    pa.lost(1_500.0);
    assert_eq!(pa.told(&there(), 1e6), BACK);
    let mine = state(HallPhase::Playing, ONE, 70_000);
    assert_eq!(pa.told(&mine, 1e6), None);
    assert!(pa.on() && pa.plays());
    // Or it is over in between.
    let mut pa = asked();
    pa.lost(1_500.0);
    assert_eq!(pa.told(&there(), 9_000.0), BACK);
    pa.told(&not_mine(Some(HallWhy::Gone)), 9_100.0);
    assert!(!pa.on() && pa.refused());
    let words = "Not in the hall: the hub did not hear this page";
    assert_eq!(pa.said(), Some(words));
    // The song before it still plays there: it gives way to silence.
    let mut pa = held();
    pa.open(&song(NEXT), true, 3_000.0, 3_000.0);
    pa.lost(3_100.0);
    let ask = pa.told(&there(), 600_000.0);
    opens(ask, THREE, NEXT, 0, false);
}

#[test]
fn a_hub_that_stays_away_is_said_and_waited_for() {
    let mut pa = lost();
    // A socket that goes again has no longer.
    pa.lost(12_000.0);
    assert!(!pa.due(10_000.0 + NO_HUB_MS - 0.5));
    assert!(pa.due(10_000.0 + NO_HUB_MS));
    assert_eq!(pa.tick(10_000.0 + NO_HUB_MS), None);
    assert!(pa.on() && !pa.refused());
    let words = "The hub does not answer: the song may still play in the hall";
    assert_eq!(pa.said(), Some(words));
    assert!(!pa.due(1e9), "once");
    // There again, it goes on.
    assert_eq!(pa.told(&there(), 60_000.0), BACK);
    pa.told(&state(HallPhase::Playing, ONE, 100_000), 60_100.0);
    assert!(pa.on() && pa.said().is_none());
    // A page nobody saw for ten minutes counts from then on.
    let mut pa = lost();
    pa.seen(600_000.0);
    assert!(!pa.due(600_000.0 + NO_HUB_MS - 0.5));
    assert!(pa.due(600_000.0 + NO_HUB_MS));
    // So does the question for the song.
    let mut pa = lost();
    pa.told(&there(), 14_000.0);
    assert!(!pa.due(14_000.0 + NO_HUB_MS - 0.5));
    assert!(pa.due(14_000.0 + NO_HUB_MS));
    let mut pa = held();
    // One with a socket asks where its song is by now.
    assert_eq!(pa.seen(5_000.0), BACK);
    assert!(pa.on() && pa.plays() && pa.waits());
    // Slept again before the answer: that one is of long ago by now.
    assert_eq!(pa.seen(5_050.0), BACK);
    pa.told(&state(HallPhase::Playing, ONE, 90_000), 5_100.0);
    assert_eq!((pa.waits(), pa.place(5_200.0)), (false, Some(90_100)));
    assert!(!pa.due(1e9));
    pa.release(6_000.0);
    assert_eq!(pa.seen(7_000.0), None, "its end is told already");
}

#[test]
fn a_song_that_is_gone_meanwhile_is_said_unless_it_was_over() {
    let over = 2_000.0 + (LEN - 60_100) as f64;
    for asked in [false, true] {
        let gone = not_mine(asked.then_some(HallWhy::Gone));
        let mut early = lost();
        let mut late = lost();
        if asked {
            assert_eq!(early.told(&there(), 11_000.0), BACK);
            assert_eq!(late.told(&there(), 11_000.0), BACK);
        }
        assert_eq!(early.told(&gone, over - 1.0), None);
        assert!(!early.on() && !early.refused());
        assert_eq!(early.said(), Some("It does not play in the hall any more"));
        let before = late.clone();
        assert_eq!(late.told(&gone, over), None);
        assert_eq!((late.on(), late.said()), (false, None));
        assert_eq!(late.left(&before, over), Some(LEN));
    }
    // Another page plays the same recording there.
    let mut pa = lost();
    assert_eq!(pa.told(&others(), 11_000.0), None);
    assert_eq!(pa.said(), Some("It does not play in the hall any more"));
    let mut pa = lost();
    assert_eq!(pa.told(&there(), 11_000.0), BACK);
    pa.told(&not_mine(Some(HallWhy::Taken)), 11_100.0);
    let words = "Stopped in the hall: another page plays there";
    assert_eq!(pa.said(), Some(words));
}

#[test]
fn with_no_hub_only_what_makes_silence_is_kept() {
    for (phase, asks) in [
        (HallPhase::Playing, pause(TWO)),
        (HallPhase::Loading, pause(TWO)),
        (HallPhase::Paused, None),
    ] {
        let mut pa = lost();
        assert_eq!(pa.toggle(3_000.0), None);
        assert!(!pa.plays());
        // No play and no jump: they would come by themselves later.
        assert_eq!((pa.toggle(3_000.0), pa.seek(5, 11_000.0)), (None, None));
        assert!(!pa.plays());
        assert_eq!(pa.place(11_000.0), Some(69_100));
        assert_eq!(pa.told(&there(), 12_000.0), BACK);
        let mine = state(phase, ONE, 70_200);
        assert_eq!(pa.told(&mine, 12_100.0), asks, "{phase:?}");
        assert!(pa.on() && !pa.plays());
    }
    // Heard again, the hub is told at once.
    let mut pa = lost();
    pa.told(&there(), 12_000.0);
    let ask = pa.seek(90_000, 12_010.0);
    assert_eq!(ask, Some(HallAsk::Place { at_ms: 90_000 }));
    assert_eq!(pa.place(12_110.0), Some(90_100));
    assert_eq!(pa.toggle(3_000.0), pause(TWO));
    // The key: off here, and there with the hub's next word.
    let mut pa = lost();
    assert_eq!(pa.release(3_000.0), None);
    assert!(!pa.on() && pa.holds() && !pa.plays());
    let words = "The hub does not answer: the song may still play in the hall";
    pa.tick(10_000.0 + NO_HUB_MS);
    assert_eq!(pa.said(), Some(words));
    assert_eq!(pa.told(&there(), 16_000.0), off(TWO));
    assert_eq!(pa.told(&there(), 16_010.0), None, "once");
    // Lost again before it was taken.
    pa.lost(16_020.0);
    assert_eq!(pa.told(&there(), 16_500.0), off(TWO));
    assert_eq!(pa.told(&not_mine(None), 16_600.0), None);
    assert!(is_off(&pa));
    // Pressed on a socket that was dead already.
    let mut pa = held();
    assert_eq!(pa.release(3_000.0), off(TWO));
    pa.lost(5_000.0);
    assert_eq!(pa.told(&there(), 6_000.0), off(TWO));
    // With nothing of it there any more it is off, and nothing is said.
    for state in [not_mine(None), others()] {
        let mut pa = lost();
        pa.release(3_000.0);
        assert_eq!(pa.told(&state, 12_000.0), None);
        assert!(is_off(&pa));
    }
    // Pressed again it is a press: what plays there gives way to it. It
    // stands there: nobody knows when the hub is heard.
    let mut pa = lost();
    pa.release(3_000.0);
    assert_eq!(pa.open(&song(NEXT), true, 12_000.0, 12_000.0), None);
    assert!(!pa.on(), "another song is no press of the key");
    assert_eq!(pa.press(&song(NEXT), 5, true, 12_000.0), None);
    assert_eq!((pa.on(), pa.place(13_000.0)), (true, Some(5)));
    assert!(!pa.due(12_000.0 + NO_HUB_MS - 0.5));
    let ask = pa.told(&there(), 13_000.0);
    opens(ask, THREE, NEXT, 5, false);
    let next = state(HallPhase::Paused, THREE, 5);
    assert_eq!(pa.told(&next, 13_100.0), None);
    assert!(pa.on() && !pa.plays());
    plays(pa.toggle(3_000.0), FIRST + 4);
}

#[test]
fn what_has_to_be_silent_is_kept_until_the_hub_says_that_it_is() {
    assert_eq!((new().hush(), held().hush()), (None, None));
    // The key's end, whether the hub has the song or was only asked for it.
    for mut pa in [held(), asked(), lost()] {
        pa.release(3_000.0);
        assert_eq!(pa.hush(), off(TWO));
        pa.lost(3_100.0);
        assert_eq!(pa.hush(), off(TWO));
        pa.told(&not_mine(None), 3_200.0);
        assert_eq!(pa.hush(), None);
    }
    // A pause: Live's own last word of before it changes nothing.
    let mut pa = held();
    assert_eq!((pa.toggle(3_000.0), pa.hush()), (pause(TWO), pause(TWO)));
    let sounds = state(HallPhase::Playing, ONE, 61_000);
    assert_eq!(pa.told(&sounds, 3_000.0), None);
    assert_eq!((pa.plays(), pa.hush()), (false, pause(TWO)));
    pa.told(&state(HallPhase::Paused, ONE, 61_100), 3_100.0);
    assert_eq!((pa.plays(), pa.hush()), (false, None));
    // That was of before a play and a pause at once, and the pause is lost.
    pa.told(&sounds, 3_200.0);
    assert_eq!((pa.plays(), pa.hush()), (false, pause(TWO)));
    // Play again right after it.
    let mut pa = held();
    pa.toggle(3_000.0);
    plays(pa.toggle(3_000.0), THREE);
    assert_eq!(pa.hush(), None);
    // No hub was asked for the song: nothing can sound there.
    let mut pa = pressed();
    pa.toggle(3_000.0);
    assert_eq!((pa.plays(), pa.hush()), (false, None));
}

#[test]
fn a_song_picked_for_long_or_with_no_hub_heard_stands_in_the_hall() {
    // Its day was read again and again for so long.
    let mut pa = held();
    let ask = pa.open(&song(NEXT), true, 3_000.0, 3_000.0 + NO_HUB_MS);
    opens(ask, TWO, NEXT, 0, false);
    let mut pa = held();
    let ask = pa.open(&song(NEXT), true, 3_000.0, 3_000.0 + NO_HUB_MS - 0.5);
    opens(ask, TWO, NEXT, 0, true);
    let mut pa = lost();
    assert_eq!(pa.open(&song(NEXT), true, 11_000.0, 11_000.0), None);
    assert!(pa.on() && !pa.plays());
    let ask = pa.told(&there(), 11_100.0);
    opens(ask, TWO, NEXT, 0, false);
}

#[test]
fn the_page_goes_on_where_the_hall_left_the_song() {
    let before = held();
    assert_eq!(before.left(&before, 3_000.0), None, "it is on");
    let mut pa = before.clone();
    pa.release(3_000.0);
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
    pa.release(3_000.0);
    assert_eq!(pa.left(&before, 4_000.0), Some(5));
}

#[test]
fn play_and_pause_are_the_halls() {
    let mut pa = held();
    assert_eq!(pa.toggle(3_000.0), pause(TWO));
    assert!(!pa.plays());
    plays(pa.toggle(3_000.0), THREE);
    assert!(pa.plays());
    assert_eq!(pa.pause(3_000.0), pause(FIRST + 4));
    assert!(!pa.plays());
    // Played, and the hub's word is of before that: it will play yet.
    let mut pa = held();
    pa.told(&state(HallPhase::Paused, ONE, 5), 3_000.0);
    plays(pa.toggle(3_100.0), TWO);
    pa.told(&state(HallPhase::Paused, ONE, 5), 3_110.0);
    assert_eq!(pa.pause(3_120.0), pause(THREE));
    pa.told(&state(HallPhase::Playing, ONE, 5), 3_130.0);
    assert_eq!((pa.plays(), pa.hush()), (false, pause(THREE)));
    assert_eq!(new().pause(3_000.0), None);
    let mut pa = asked();
    assert_eq!(pa.toggle(3_000.0), pause(TWO));
    // Before the hub is heard it is how the song will begin.
    let mut pa = pressed();
    assert_eq!(pa.toggle(3_000.0), None);
    let ask = pa.told(&not_mine(None), 1_000.0);
    opens(ask, ONE, SONG, 60_000, false);
    let mut off = new();
    assert_eq!(off.toggle(3_000.0), None);
    assert!(is_off(&off));
}

#[test]
fn a_play_that_is_refused_leaves_the_song_loaded() {
    let mut pa = held();
    pa.told(&state(HallPhase::Paused, ONE, 61_000), 3_000.0);
    plays(pa.toggle(3_000.0), TWO);
    let mut refused = state(HallPhase::Paused, ONE, 61_000);
    refused.why = Some(HallWhy::Speech);
    pa.told(&refused, 4_000.0);
    assert!(pa.on() && !pa.plays() && !pa.refused());
    assert_eq!(pa.said(), Some("The hall is in use: somebody speaks"));
    assert!(pa.due(4_000.0 + REFUSED_MS));
    pa.tick(4_000.0 + REFUSED_MS);
    assert!(pa.on() && pa.said().is_none());
    // And a play that goes through clears it.
    pa.told(&refused, 15_000.0);
    pa.told(&state(HallPhase::Playing, ONE, 61_000), 15_500.0);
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
    opens(ask, ONE, SONG, 5, true);
}

#[test]
fn another_song_goes_to_the_hall_too() {
    let next = song(NEXT);
    let mut pa = held();
    let ask = pa.open(&next, true, 3_000.0, 3_000.0);
    opens(ask, TWO, NEXT, 0, true);
    assert_eq!((pa.place(4_000.0), pa.sounds(false)), (Some(0), SOON));
    // The hub's last word of the song before it.
    let before = state(HallPhase::Paused, ONE, 61_000);
    assert_eq!(pa.told(&before, 3_010.0), None);
    // Why that one does not play is nothing to this one.
    let why = Some(HallWhy::Late);
    assert_eq!(pa.told(&HallState { why, ..before }, 3_020.0), None);
    assert!(pa.plays() && pa.said().is_none());
    assert_eq!((pa.place(4_000.0), pa.sounds(false)), (Some(0), SOON));
    pa.told(&state(HallPhase::Playing, TWO, 0), 5_000.0);
    assert_eq!((pa.place(6_000.0), pa.sounds(false)), (Some(1_000), THERE));
    let ask = pa.open(&song(SONG), false, 7_000.0, 7_000.0);
    opens(ask, FIRST + 3, SONG, 0, false);
    assert!(!pa.plays());
    // The same recording again is another song to the hub.
    let mut pa = held();
    pa.open(&song(SONG), true, 3_000.0, 3_000.0);
    pa.told(&state(HallPhase::Playing, ONE, 61_000), 3_010.0);
    assert_eq!((pa.place(4_000.0), pa.sounds(false)), (Some(0), SOON));
    // Before the hub is heard only the song changes.
    let mut pa = pressed();
    assert_eq!(pa.open(&next, false, 950.0, 950.0), None);
    assert!(!pa.plays());
    let ask = pa.told(&not_mine(None), 1_000.0);
    opens(ask, ONE, NEXT, 0, false);
    // With the key off it is nothing to the hall, but the old line goes.
    let mut pa = held();
    pa.told(&not_mine(Some(HallWhy::Taken)), 3_000.0);
    assert_eq!(pa.open(&next, true, 4_000.0, 4_000.0), None);
    assert!(is_off(&pa));
}

/// When it was asked for.
#[track_caller]
fn when(ask: Option<HallAsk>) -> i64 {
    match ask {
        Some(HallAsk::Open { asked_ms, .. } | HallAsk::Play { asked_ms, .. }) => asked_ms,
        ask => panic!("{ask:?}"),
    }
}

#[test]
fn what_makes_sound_says_when_it_was_asked_for_on_the_hubs_clock() {
    // Pressed at 0.9 s, asked for at 1 s.
    let mut pa = pressed();
    let ask = pa.told(&at(not_mine(None), 1_000.0), 1_000.0);
    assert_eq!(when(ask), 900 + AHEAD);
    // One that only stands says so too: it takes the hall from nobody then.
    let stands = pa.open(&song(NEXT), false, 1_500.0, 9_000.0);
    assert_eq!(when(stands), 1_500 + AHEAD);
    let late = pa.open(&song(NEXT), true, 1_500.0, 9_000.0);
    assert_eq!(when(late), 1_500 + AHEAD);
    let soon = pa.open(&song(NEXT), true, 6_500.0, 9_000.0);
    assert_eq!(when(soon), 6_500 + AHEAD);
    pa.toggle(9_500.0);
    assert_eq!(when(pa.toggle(9_900.0)), 9_900 + AHEAD);
    // A word that was long on its way changes nothing.
    pa.told(
        &at(state(HallPhase::Paused, FIRST + 4, 0), 10_000.0),
        14_000.0,
    );
    assert_eq!(when(pa.toggle(14_500.0)), 14_500 + AHEAD);
    // The page's clock was put back by a minute.
    let mut pa = held();
    pa.told(&at(state(HallPhase::Paused, ONE, 5), 3_000.0), 3_000.0);
    pa.told(&at(state(HallPhase::Paused, ONE, 5), 64_000.0), 4_000.0);
    assert_eq!(when(pa.toggle(4_500.0)), 64_500 + AHEAD);
    // Another hub has another clock, also one that is behind.
    pa.lost(5_000.0);
    let ask = pa.open(&song(NEXT), false, 5_100.0, 5_100.0);
    assert_eq!(ask, None);
    let new = HallState {
        now_ms: 100,
        ..not_mine(None)
    };
    assert_eq!(when(pa.told(&new, 5_200.0)), 0, "before that one began");
}

#[test]
fn a_page_that_slept_asks_for_sound_once_it_knows_the_hubs_clock_again() {
    let mut pa = held();
    assert_eq!(pa.seen(5_000.0), BACK);
    assert_eq!(pa.open(&song(NEXT), true, 5_010.0, 5_010.0), None);
    assert!(pa.on() && pa.plays() && pa.waits());
    let mine = at(state(HallPhase::Playing, ONE, 90_000), 65_050.0);
    let ask = pa.told(&mine, 5_050.0);
    assert_eq!(when(ask.clone()), 65_010 + AHEAD);
    opens(ask, TWO, NEXT, 0, true);
    // A play is none yet then, as with no hub at all; a pause is.
    let mut pa = held();
    pa.told(&state(HallPhase::Paused, ONE, 61_000), 3_000.0);
    pa.seen(5_000.0);
    assert_eq!((pa.toggle(5_010.0), pa.plays()), (None, false));
    let mut pa = held();
    pa.seen(5_000.0);
    assert_eq!((pa.toggle(5_010.0), pa.plays()), (pause(TWO), false));
}

#[test]
fn a_press_that_came_too_late_is_said() {
    let mut pa = asked();
    pa.told(&not_mine(Some(HallWhy::Late)), 7_000.0);
    let words = "Not in the hall: the press came too late";
    assert_eq!((pa.said(), pa.refused()), (Some(words), true));
}

#[test]
fn a_song_that_gives_way_with_no_hub_heard_is_silenced_all_the_same() {
    // As the glue opens another song: the one before pauses first.
    let mut pa = lost();
    assert_eq!(pa.pause(11_000.0), None);
    pa.open(&song(NEXT), true, 11_000.0, 11_000.0);
    assert_eq!(pa.hush(), pause(TWO));
    let ask = pa.told(&there(), 12_000.0);
    opens(ask, THREE, NEXT, 0, false);
    assert_eq!(pa.hush(), None, "it is over with that");
    // Paused before the loss, and asked for again as it stands.
    let mut pa = asked();
    pa.toggle(1_100.0);
    pa.lost(1_200.0);
    assert_eq!(pa.hush(), pause(TWO));
    let ask = pa.told(&not_mine(None), 1_300.0);
    opens(ask, THREE, SONG, 60_000, false);
    assert_eq!(pa.hush(), None);
}

#[test]
fn a_pause_is_asked_for_until_a_play_and_an_end_for_ever() {
    let mut pa = held();
    let ask = pa.toggle(3_000.0).unwrap();
    assert!(pa.wants(&ask) && !held().wants(&ask));
    assert!(!pa.wants(&HallAsk::Pause { n: THREE }));
    pa.toggle(3_100.0);
    assert!(!pa.wants(&ask));
    assert!(pa.wants(&HallAsk::Off { n: ONE }));
}

#[test]
fn what_ends_its_songs_is_kept_for_the_page_after_it() {
    assert_eq!((new().kept(true), pressed().kept(true)), (None, None));
    let mut pa = held();
    assert_eq!((asked().kept(true), pa.kept(true)), (Some(ONE), Some(ONE)));
    // A tab made as a copy of one in use must not end its song.
    assert_eq!((asked().kept(false), pa.kept(false)), (None, None));
    pa.toggle(3_000.0);
    assert_eq!((pa.kept(true), pa.kept(false)), (Some(TWO), None));
    // Seen again, and the hub may take it for hidden still.
    pa.seen(3_010.0);
    assert_eq!(pa.kept(false), Some(TWO));
    pa.told(&state(HallPhase::Paused, ONE, 5), 3_020.0);
    assert_eq!(pa.kept(false), None);
    pa.lost(3_100.0);
    pa.release(3_200.0);
    assert_eq!((pa.kept(true), pa.kept(false)), (Some(THREE), Some(THREE)));
    // A press before the hub's word: it may have the one before still.
    pa.press(&song(NEXT), 0, true, 3_300.0);
    assert_eq!(pa.kept(true), Some(THREE));
    pa.release(3_400.0);
    pa.told(&not_mine(None), 3_500.0);
    assert_eq!(pa.kept(true), None);
    // Given back in use, but not confirmed yet.
    let mut pa = held();
    pa.release(3_000.0);
    assert_eq!(pa.kept(false), Some(TWO));
}
