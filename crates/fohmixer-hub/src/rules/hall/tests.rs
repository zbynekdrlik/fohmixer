use super::*;

const SONG: &str = "song-2026-12-27-091500123";
const PAGE: ClientId = 7;
const OTHER: ClientId = 8;
/// Five minutes.
const LEN: u64 = 300_000;
const T: u64 = 100_000;
/// The number of [`PAGE`]'s song, and of one of [`OTHER`].
const HOLD: u64 = (3 << 20) + 5;
const NEXT: u64 = (4 << 20) + 9;
const OFF: HallAsk = HallAsk::Off { n: HOLD + 9 };
const PAUSE: HallAsk = HallAsk::Pause { n: HOLD + 1 };
/// Never late.
const PLAY: HallAsk = HallAsk::Play {
    n: HOLD + 2,
    asked_ms: i64::MAX,
};

fn quiet(now: u64) -> Facts {
    Facts {
        now,
        band: Some(false),
        quiet: Ok(()),
    }
}

fn busy(now: u64, why: HallWhy) -> Facts {
    Facts {
        now,
        band: Some(false),
        quiet: Err(why),
    }
}

fn open(at_ms: u64, play: bool) -> HallAsk {
    asks(HOLD, at_ms, play)
}

/// The next song of that page.
fn next(play: bool) -> HallAsk {
    asks(HOLD + 20, 0, play)
}

fn asks(n: u64, at_ms: u64, play: bool) -> HallAsk {
    HallAsk::Open {
        n,
        asked_ms: i64::MAX,
        file: SONG.into(),
        at_ms,
        play,
    }
}

fn ready() -> Ready {
    Ready {
        path: PathBuf::from("/data/hall/hall-1.wav"),
        len_ms: LEN,
    }
}

const NOTHING: Found = Found {
    clip: Some(false),
    ran: false,
};
/// What a sweep finds of a song that played.
const OURS: Found = Found {
    clip: Some(true),
    ran: true,
};

fn plays(at_ms: u64) -> Option<Look> {
    Some(Look { plays: true, at_ms })
}

/// The master connected, its track clean.
fn clean() -> Hall {
    let mut hall = Hall::default();
    assert_eq!(hall.connected(), [Act::Sweep]);
    assert_eq!(hall.swept(Some(NOTHING), T), []);
    hall
}

/// [`PAGE`] opened the song at 1 minute at `T`, and Live has it.
fn loaded(play: bool) -> Hall {
    let mut hall = clean();
    let acts = hall.ask(PAGE, open(60_000, play), &quiet(T));
    let make = Act::Make {
        run: 1,
        file: SONG.into(),
    };
    assert_eq!(acts, [make, Act::Tell(None)]);
    let load = Act::Load {
        run: 1,
        path: ready().path,
    };
    assert_eq!(hall.made(1, Ok(ready()), T), [load]);
    hall
}

/// It plays since `T`.
fn playing() -> Hall {
    let mut hall = loaded(true);
    let acts = hall.loaded(1, Ok(()), &quiet(T));
    let fire = Act::Fire {
        turn: 1,
        at_ms: 60_000,
    };
    assert_eq!(acts, [fire, Act::Tell(None)]);
    assert_eq!(hall.fired(1, Ok(false), T), [Act::Tell(None)]);
    hall
}

/// It stands at 1 minute since `T`, with nothing played.
fn paused() -> Hall {
    let mut hall = loaded(false);
    assert_eq!(hall.loaded(1, Ok(()), &quiet(T)), [Act::Tell(None)]);
    hall
}

/// What an end of a clip that is in Live asks for.
fn ended(why: Option<HallWhy>) -> [Act; 3] {
    [
        Act::Forget,
        Act::Sweep,
        Act::Tell(why.map(|why| (PAGE, why))),
    ]
}

fn phase(hall: &Hall) -> HallPhase {
    hall.state(PAGE, T).phase
}

#[test]
fn a_song_is_made_loaded_and_played_from_its_place() {
    let hall = playing();
    assert_eq!(
        hall.state(PAGE, T + 1_500),
        HallState {
            phase: HallPhase::Playing,
            now_ms: T + 1_500,
            hold: Some(HOLD),
            file: Some(SONG.into()),
            at_ms: 61_500,
            mine: true,
            strip: None,
            why: None,
        }
    );
    assert!(!hall.state(OTHER, T).mine);
    assert_eq!(hall.state(PAGE, T + LEN).at_ms, LEN, "never past its end");
    let off = HallState {
        now_ms: T,
        ..HallState::default()
    };
    assert_eq!(clean().state(PAGE, T), off);
}

#[test]
fn it_is_loading_until_live_has_it() {
    let mut hall = clean();
    hall.ask(PAGE, open(5, true), &quiet(T));
    assert_eq!(phase(&hall), HallPhase::Loading);
    assert_eq!(hall.state(PAGE, T + 900).at_ms, 5);
    hall.made(1, Ok(ready()), T);
    assert_eq!(phase(&hall), HallPhase::Loading);
    hall.loaded(1, Ok(()), &quiet(T));
    assert_eq!(phase(&hall), HallPhase::Playing, "fired");
    assert_eq!(hall.state(PAGE, T + 900).at_ms, 5, "not running yet");
}

#[test]
fn opened_paused_it_waits_for_play() {
    let mut hall = paused();
    assert_eq!(phase(&hall), HallPhase::Paused);
    assert_eq!(hall.state(PAGE, T + 900).at_ms, 60_000);
    let fire = Act::Fire {
        turn: 1,
        at_ms: 60_000,
    };
    assert_eq!(hall.ask(PAGE, PLAY, &quiet(T)), [fire, Act::Tell(None)]);
    assert_eq!(hall.ask(PAGE, PLAY, &quiet(T)), [], "it plays");
}

#[test]
fn play_and_pause_while_it_loads_say_how_it_begins() {
    let mut hall = loaded(false);
    assert_eq!(hall.ask(PAGE, PLAY, &quiet(T)), []);
    assert_eq!(hall.loaded(1, Ok(()), &quiet(T)).len(), 2);
    assert_eq!(phase(&hall), HallPhase::Playing);
    let mut hall = loaded(true);
    assert_eq!(hall.ask(PAGE, PAUSE, &quiet(T)), []);
    assert_eq!(hall.loaded(1, Ok(()), &quiet(T)), [Act::Tell(None)]);
    assert_eq!(phase(&hall), HallPhase::Paused);
}

#[test]
fn every_reason_not_to_start_is_said_to_who_asked_and_nothing_else_happens() {
    let mut n = NEXT;
    let mut refused = |hall: &mut Hall, facts: Facts, why: HallWhy| {
        n += 1;
        assert_eq!(
            hall.ask(OTHER, asks(n, 0, true), &facts),
            [Act::Refuse(OTHER, why)]
        );
        assert_eq!(hall.state(OTHER, facts.now).phase, HallPhase::Off);
    };
    let mut hall = clean();
    let band = |band| Facts { band, ..quiet(T) };
    refused(&mut hall, band(Some(true)), HallWhy::Band);
    refused(&mut hall, band(None), HallWhy::BandUnknown);
    for why in [HallWhy::Speech, HallWhy::Music, HallWhy::Unheard] {
        refused(&mut hall, busy(T, why), why);
    }
    refused(&mut Hall::default(), quiet(T), HallWhy::Master);
    hall.offline(T);
    refused(&mut hall, quiet(T), HallWhy::Master);
}

#[test]
fn a_resume_is_a_start() {
    for (facts, why) in [
        (busy(T, HallWhy::Speech), HallWhy::Speech),
        (
            Facts {
                band: Some(true),
                ..quiet(T)
            },
            HallWhy::Band,
        ),
    ] {
        let mut hall = paused();
        assert_eq!(hall.ask(PAGE, PLAY, &facts), [Act::Refuse(PAGE, why)]);
        assert_eq!(phase(&hall), HallPhase::Paused, "the page still holds it");
        assert_eq!(hall.ask(PAGE, PLAY, &quiet(T)).len(), 2);
    }
}

#[test]
fn a_hall_in_use_by_the_time_it_is_loaded_gives_it_back() {
    let mut hall = loaded(true);
    assert_eq!(
        hall.loaded(1, Ok(()), &busy(T, HallWhy::Speech)),
        ended(Some(HallWhy::Speech))
    );
    assert_eq!(phase(&hall), HallPhase::Off);
    // Not to be played yet: it is asked at the start.
    let mut hall = loaded(false);
    assert_eq!(
        hall.loaded(1, Ok(()), &busy(T, HallWhy::Speech)),
        [Act::Tell(None)]
    );
}

#[test]
fn our_own_sound_is_no_reason_not_to_go_on() {
    let speech = |now| busy(now, HallWhy::Speech);
    // A jump while it plays asks nothing.
    let mut hall = playing();
    assert_eq!(
        hall.ask(PAGE, HallAsk::Place { at_ms: 9 }, &speech(T))[0],
        Act::Fire { turn: 2, at_ms: 9 }
    );
    // A way back from a pause, up to 12 s.
    for (after, ok) in [(OWN_MS - 1, true), (OWN_MS, false)] {
        let mut hall = playing();
        hall.ask(PAGE, PAUSE, &quiet(T + 500));
        let acts = hall.ask(PAGE, PLAY, &speech(T + 500 + after));
        assert_eq!(acts.len() == 2, ok, "{acts:?}");
    }
    // The next song, while one plays and after its end.
    let mut hall = playing();
    assert_eq!(hall.ask(PAGE, next(true), &speech(T)).len(), 4);
    for (after, ok) in [(OWN_MS - 1, true), (OWN_MS, false)] {
        let mut hall = playing();
        hall.ask(PAGE, OFF, &quiet(T + 500));
        hall.ask(PAGE, next(true), &speech(T + 500 + after));
        let phase = phase(&hall);
        assert_eq!(phase == HallPhase::Loading, ok, "{phase:?}");
    }
    // What never sounded gives no such time.
    let mut hall = paused();
    hall.ask(PAGE, OFF, &quiet(T));
    assert_eq!(
        hall.ask(PAGE, next(true), &speech(T)),
        [Act::Refuse(PAGE, HallWhy::Speech)]
    );
    // The band ends it all the same.
    let facts = Facts {
        band: Some(true),
        ..quiet(T)
    };
    let mut hall = playing();
    assert_eq!(
        hall.ask(OTHER, asks(NEXT, 0, true), &facts),
        [Act::Refuse(OTHER, HallWhy::Band)]
    );
}

#[test]
fn every_reason_to_stop_ends_it_and_is_said() {
    type End = fn(&mut Hall) -> Vec<Act>;
    let ends: [(End, Option<HallWhy>); 9] = [
        (|h| h.band(Some(true), T), Some(HallWhy::Band)),
        (|h| h.band(None, T), Some(HallWhy::BandUnknown)),
        (|h| h.tick(T + SILENT_MS), Some(HallWhy::Gone)),
        (|h| h.ask(PAGE, OFF, &quiet(T)), None),
        // From a page without a socket, or with another one.
        (|h| h.ask(OTHER, OFF, &quiet(T)), None),
        (
            |h| {
                let look = Look {
                    plays: false,
                    at_ms: LEN,
                };
                h.looked(1, Some(look), T)
            },
            None,
        ),
        (
            |h| {
                h.ask(PAGE, HallAsk::Place { at_ms: 0 }, &quiet(T));
                h.fired(2, Err(HallWhy::Refused), T)
            },
            Some(HallWhy::Refused),
        ),
        (
            |h| {
                h.ask(PAGE, PAUSE, &quiet(T));
                h.paused(2, Err(HallWhy::Master), T)
            },
            Some(HallWhy::Master),
        ),
        (
            |h| {
                h.heard(PAGE, T + 60 * LEN);
                h.tick(T + LEN - 60_000 + END_MS)
            },
            None,
        ),
    ];
    for (n, (end, why)) in ends.into_iter().enumerate() {
        let mut hall = playing();
        assert_eq!(end(&mut hall), ended(why), "{n}");
        assert_eq!(phase(&hall), HallPhase::Off, "{n}");
        assert_eq!(hall.swept(Some(OURS), T), [Act::Halt], "{n}");
    }
}

#[test]
fn a_master_that_goes_ends_it_and_the_next_connection_sweeps() {
    let mut hall = playing();
    let told = Act::Tell(Some((PAGE, HallWhy::Master)));
    assert_eq!(hall.offline(T), [Act::Forget, told]);
    assert_eq!(hall.tick(T), [], "nobody to ask");
    assert_eq!(hall.connected(), [Act::Sweep]);
    // The clip ran out meanwhile, the transport did not.
    let found = Found {
        clip: Some(false),
        ran: true,
    };
    assert_eq!(hall.swept(Some(found), T), [Act::Halt]);
    assert_eq!(clean().offline(T), []);
}

#[test]
fn a_band_that_stands_or_a_page_that_holds_nothing_ends_nothing() {
    let mut hall = playing();
    assert_eq!(hall.band(Some(false), T), []);
    hall.gone(OTHER);
    for ask in [
        HallAsk::Pause { n: NEXT },
        PLAY,
        HallAsk::Place { at_ms: 0 },
    ] {
        assert_eq!(hall.ask(OTHER, ask, &quiet(T)), []);
    }
    // An end is confirmed all the same.
    let off = HallAsk::Off { n: NEXT };
    assert_eq!(hall.ask(OTHER, off, &quiet(T)), [Act::Tell(None)]);
    assert_eq!(phase(&hall), HallPhase::Playing);
    assert_eq!(clean().band(Some(true), T), []);
    assert_eq!(clean().band(None, T), []);
}

#[test]
fn a_page_is_silent_after_two_seconds_without_a_word() {
    let mut hall = paused();
    assert_eq!(hall.tick(T + SILENT_MS - 1), []);
    hall.heard(OTHER, T + SILENT_MS);
    hall.heard(PAGE, T + 500);
    assert_eq!(hall.tick(T + 500 + SILENT_MS - 1), []);
    assert_eq!(hall.tick(T + 500 + SILENT_MS), ended(Some(HallWhy::Gone)));
    assert_eq!(SILENT_MS as f64, crate::deck::SILENT_MS);
}

fn back(hold: u64) -> HallAsk {
    HallAsk::Back { hold }
}

/// More than three minutes, with the song not at its end yet.
const LONG: u64 = 200_000;

/// Nothing ended by then: a look at Live at most.
fn goes_on(hall: &mut Hall, now: u64) {
    let acts = hall.tick(now);
    let look = |act: &Act| matches!(act, Act::Look { .. });
    assert!(acts.iter().all(look), "{acts:?}");
    assert_eq!(phase(hall), HallPhase::Playing);
}

#[test]
fn a_hidden_pages_song_plays_on_heard_or_not() {
    let mut hall = playing();
    hall.seen(OTHER, true, T);
    hall.seen(PAGE, true, T);
    goes_on(&mut hall, T + LONG);
    // Seen again it was heard then, and has to be from then on.
    hall.seen(PAGE, false, T + LONG);
    goes_on(&mut hall, T + LONG + SILENT_MS - 1);
    let acts = hall.tick(T + LONG + SILENT_MS);
    assert_eq!(acts, ended(Some(HallWhy::Gone)));
}

#[test]
fn a_page_whose_socket_goes_has_two_seconds_for_the_next_one() {
    let mut hall = playing();
    hall.heard(PAGE, T + 500);
    hall.gone(PAGE);
    goes_on(&mut hall, T + 500 + SILENT_MS - 1);
    let again = hall.ask(OTHER, back(HOLD), &quiet(T + 500 + SILENT_MS - 1));
    assert_eq!(again, [Act::Tell(None)]);
    // The first socket's last words are nobody's any more.
    hall.seen(PAGE, true, T + 3_000);
    hall.gone(PAGE);
    goes_on(&mut hall, T + 500 + 2 * SILENT_MS - 2);
    let acts = hall.tick(T + 500 + 2 * SILENT_MS - 1);
    let told = Act::Tell(Some((OTHER, HallWhy::Gone)));
    assert_eq!(acts, [Act::Forget, Act::Sweep, told]);
    // One that has none in time.
    let mut hall = playing();
    hall.gone(PAGE);
    assert_eq!(hall.tick(T + SILENT_MS), ended(Some(HallWhy::Gone)));
    let refused = hall.ask(OTHER, back(HOLD), &quiet(T + SILENT_MS));
    assert_eq!(refused, [Act::Refuse(OTHER, HallWhy::Gone)]);
}

#[test]
fn a_page_of_an_old_number_is_not_taken_for_a_hidden_one() {
    let mut hall = clean();
    hall.seen(PAGE, true, T);
    hall.gone(PAGE);
    hall.ask(PAGE, open(0, true), &quiet(T));
    assert_ne!(hall.tick(T + SILENT_MS), []);
    assert_eq!(phase(&hall), HallPhase::Off);
}

#[test]
fn a_hidden_page_that_goes_leaves_its_song_and_takes_it_up_again() {
    let mut hall = playing();
    hall.seen(PAGE, true, T);
    hall.gone(PAGE);
    goes_on(&mut hall, T + LONG);
    // The same recording, but not what is held.
    let refused = hall.ask(OTHER, back(NEXT), &quiet(T + LONG));
    assert_eq!(refused, [Act::Refuse(OTHER, HallWhy::Taken)]);
    let again = hall.ask(OTHER, back(HOLD), &busy(T + LONG, HallWhy::Music));
    assert_eq!(again, [Act::Tell(None)]);
    let state = hall.state(OTHER, T + LONG);
    assert_eq!((state.mine, state.at_ms), (true, 60_000 + LONG));
    // It is a page like any other from now on.
    goes_on(&mut hall, T + LONG + SILENT_MS - 1);
    assert_ne!(hall.tick(T + LONG + SILENT_MS), []);
    assert_eq!(phase(&hall), HallPhase::Off);
}

#[test]
fn a_song_whose_page_is_away_is_any_other_pages_to_end() {
    let mut hall = playing();
    hall.seen(PAGE, true, T);
    hall.gone(PAGE);
    let acts = hall.ask(OTHER, asks(NEXT, 0, true), &busy(T + 5, HallWhy::Music));
    assert_eq!(acts.len(), 4);
    let state = hall.state(OTHER, T + 5);
    assert_eq!((state.mine, state.hold), (true, Some(NEXT)));
    // It is looked at, so it is not away.
    assert_ne!(hall.tick(T + 5 + SILENT_MS), []);
    assert_eq!(phase(&hall), HallPhase::Off);
}

#[test]
fn a_song_that_stands_is_given_back_ten_minutes_after_its_page_was_hidden() {
    for left in [false, true] {
        let mut hall = paused();
        hall.seen(PAGE, true, T + 100);
        if left {
            hall.gone(PAGE);
        }
        // Heard once a minute, or said again with the next socket.
        hall.heard(PAGE, T + 60_000);
        hall.seen(PAGE, true, T + 90_000);
        assert_eq!(hall.tick(T + 100 + AWAY_MS - 1), []);
        let acts = hall.tick(T + 100 + AWAY_MS);
        assert_eq!(acts, ended(Some(HallWhy::Gone)));
    }
    // One that a hidden page opened or took up again.
    for again in [false, true] {
        let mut hall = if again { paused() } else { clean() };
        hall.seen(OTHER, true, T);
        let ask = if again { back(HOLD) } else { next(false) };
        hall.ask(OTHER, ask, &quiet(T + 100));
        assert_eq!(hall.tick(T + 100 + AWAY_MS - 1), []);
        assert_ne!(hall.tick(T + 100 + AWAY_MS), []);
        assert_eq!(phase(&hall), HallPhase::Off);
    }
}

#[test]
fn a_song_that_stops_while_its_page_is_away_has_ten_minutes_from_then_on() {
    let mut hall = playing();
    hall.seen(PAGE, true, T);
    goes_on(&mut hall, T + LONG);
    hall.ask(PAGE, PAUSE, &quiet(T + LONG + 5));
    assert_eq!(hall.tick(T + LONG + AWAY_MS - 1), []);
    let acts = hall.tick(T + LONG + AWAY_MS);
    assert_eq!(acts, ended(Some(HallWhy::Gone)));
}

#[test]
fn what_comes_late_of_a_hold_before_reaches_no_other_one() {
    let mut hall = playing();
    hall.ask(PAGE, next(true), &quiet(T));
    for ask in [OFF, PAUSE, back(HOLD), open(0, true)] {
        let nothing = hall.ask(OTHER, ask, &quiet(T));
        let told = [Act::Tell(None)];
        assert!(nothing == told || matches!(nothing[..], [] | [Act::Refuse(OTHER, _)]));
    }
    let state = hall.state(PAGE, T);
    assert_eq!((state.mine, state.hold), (true, Some(HOLD + 20)));
    // The end of one that never came here is of the one before it too.
    let never = HallAsk::Off { n: HOLD + 21 };
    // Nothing of it was in Live yet: no sweep.
    let ended = hall.ask(PAGE, never, &quiet(T));
    assert_eq!(ended, [Act::Forget, Act::Tell(None)]);
    assert_eq!(phase(&hall), HallPhase::Off);
    // A pause without a socket: the page that holds it still does.
    let mut hall = playing();
    let acts = hall.ask(OTHER, PAUSE, &quiet(T + 500));
    assert_eq!(acts, [Act::Pause { turn: 2 }, Act::Tell(None)]);
    let state = hall.state(PAGE, T + 900);
    assert_eq!((state.mine, state.at_ms), (true, 60_500));
}

/// The same, asked for at `at`.
fn asked(ask: HallAsk, at: u64) -> HallAsk {
    let at = at as i64;
    match ask {
        HallAsk::Open {
            n,
            file,
            at_ms,
            play,
            ..
        } => HallAsk::Open {
            n,
            file,
            at_ms,
            play,
            asked_ms: at,
        },
        HallAsk::Play { n, .. } => HallAsk::Play { n, asked_ms: at },
        ask => ask,
    }
}

#[test]
fn a_press_that_was_on_its_way_for_over_five_seconds_is_void() {
    let last = quiet(T + LATE_MS as u64);
    let past = quiet(T + LATE_MS as u64 + 1);
    // It neither sounds nor ends what another page plays.
    let mut hall = playing();
    let other = asked(asks(NEXT, 0, true), T);
    let refused = hall.ask(OTHER, other, &past);
    assert_eq!(refused, [Act::Refuse(OTHER, HallWhy::Late)]);
    assert_eq!(phase(&hall), HallPhase::Playing);
    let other = asked(asks(NEXT + 1, 0, false), T);
    assert_eq!(hall.ask(OTHER, other, &last).len(), 4);
    // Pressed before the hub started.
    let old = HallAsk::Play {
        n: HOLD + 2,
        asked_ms: 1 - LATE_MS,
    };
    let acts = paused().ask(PAGE, old, &quiet(2));
    assert_eq!(acts, [Act::Refuse(PAGE, HallWhy::Late)]);
    // Its own page shows that song already, so the one before ends.
    let mut hall = playing();
    let acts = hall.ask(PAGE, asked(next(true), T), &past);
    assert_eq!(acts, ended(Some(HallWhy::Late)));
    // A play: the song stands on.
    let mut hall = paused();
    let acts = hall.ask(PAGE, asked(PLAY, T), &past);
    assert_eq!(acts, [Act::Refuse(PAGE, HallWhy::Late)]);
    assert_eq!(phase(&hall), HallPhase::Paused);
    assert_eq!(hall.ask(PAGE, asked(PLAY, T), &last).len(), 2);
    let mut hall = loaded(false);
    assert_eq!(hall.ask(PAGE, asked(PLAY, T), &past), []);
    assert_eq!(hall.loaded(1, Ok(()), &past), [Act::Tell(None)]);
}

#[test]
fn a_page_heard_again_takes_the_hall_from_nobody() {
    let last = quiet(T + LATE_MS as u64);
    let past = quiet(T + LATE_MS as u64 + 1);
    // Its song was picked long ago, and stands now.
    let mut hall = playing();
    let old = asked(asks(NEXT, 0, false), T);
    let taken = [Act::Refuse(OTHER, HallWhy::Taken)];
    assert_eq!(hall.ask(OTHER, old, &past), taken);
    assert_eq!(phase(&hall), HallPhase::Playing);
    // Picked now, it ends the other one's.
    let new = asked(asks(NEXT + 1, 0, false), T);
    assert_eq!(hall.ask(OTHER, new, &last).len(), 4);
    // An empty hall takes it, and its own page's song goes for it.
    let own = || asked(next(false), T);
    assert_eq!(clean().ask(PAGE, own(), &past).len(), 2);
    assert_eq!(playing().ask(PAGE, own(), &past).len(), 4);
    let refused = [Act::Refuse(PAGE, HallWhy::Speech)];
    let speech = Facts {
        quiet: Err(HallWhy::Speech),
        ..past
    };
    assert_eq!(clean().ask(PAGE, own(), &speech), refused);
}

#[test]
fn of_two_words_of_a_page_the_later_one_counts_whichever_comes_first() {
    // The end, then the song it is of.
    let mut hall = clean();
    assert_eq!(hall.ask(OTHER, OFF, &quiet(T)), [Act::Tell(None)]);
    assert_eq!(hall.ask(PAGE, open(0, true), &quiet(T)), []);
    assert_eq!(phase(&hall), HallPhase::Off);
    assert_eq!(hall.ask(PAGE, next(true), &quiet(T)).len(), 2);
    // The song once more: it was opened.
    let mut hall = playing();
    assert_eq!(hall.ask(PAGE, open(0, true), &quiet(T)), []);
    assert_eq!(phase(&hall), HallPhase::Playing);
    // The pause, then the song: it stands.
    let mut hall = clean();
    assert_eq!(hall.ask(OTHER, PAUSE, &quiet(T)), []);
    hall.ask(PAGE, open(0, true), &quiet(T));
    hall.made(1, Ok(ready()), T);
    assert_eq!(hall.loaded(1, Ok(()), &quiet(T)), [Act::Tell(None)]);
    // A play, then the pause before it.
    let mut hall = playing();
    hall.ask(PAGE, PLAY, &quiet(T));
    assert_eq!(hall.ask(OTHER, PAUSE, &quiet(T)), []);
    assert_eq!(phase(&hall), HallPhase::Playing);
    // The pause, then a play before it, and the pause again.
    let after = HallAsk::Pause { n: HOLD + 3 };
    assert_eq!(hall.ask(OTHER, after.clone(), &quiet(T)).len(), 2);
    assert_eq!(hall.ask(PAGE, PLAY, &quiet(T)), []);
    assert_eq!(hall.ask(OTHER, after, &quiet(T)), []);
    assert_eq!(phase(&hall), HallPhase::Paused);
}

#[test]
fn the_words_of_so_many_pages_are_kept_and_no_more() {
    let mut hall = clean();
    hall.ask(PAGE, OFF, &quiet(T));
    let end = |page: u64| HallAsk::Off { n: page << 20 };
    for other in 1..PAGES as u64 {
        hall.ask(OTHER, end(1_000 + other), &quiet(T));
    }
    assert_eq!(hall.ask(PAGE, open(0, true), &quiet(T)), []);
    hall.ask(OTHER, end(2_000), &quiet(T));
    assert_eq!(hall.words.len(), PAGES);
    assert_eq!(hall.ask(PAGE, open(0, true), &quiet(T)).len(), 2);
}

#[test]
fn an_old_socket_never_gets_its_song_back() {
    let mut hall = playing();
    let facts = quiet(T);
    assert_eq!(hall.ask(OTHER, back(HOLD), &facts), [Act::Tell(None)]);
    assert_eq!(hall.ask(PAGE, back(HOLD), &facts), []);
    assert!(hall.state(OTHER, T).mine);
    // The same one asks again after a sleep.
    assert_eq!(hall.ask(OTHER, back(HOLD), &facts), [Act::Tell(None)]);
}

#[test]
fn a_page_whose_login_ends_has_the_hall_no_more() {
    let mut hall = playing();
    hall.seen(PAGE, true, T);
    assert_eq!(hall.barred(OTHER, T), []);
    assert_eq!(hall.barred(PAGE, T), ended(None));
    assert_eq!(hall.barred(PAGE, T), []);
}

#[test]
fn a_hidden_pages_song_ends_as_any_other() {
    let mut hall = playing();
    hall.seen(PAGE, true, T);
    hall.gone(PAGE);
    assert_eq!(hall.band(Some(true), T + 5), ended(Some(HallWhy::Band)));
    let mut hall = playing();
    hall.seen(PAGE, true, T);
    let over = Some(Look {
        plays: false,
        at_ms: 0,
    });
    assert_eq!(hall.looked(1, over, T + LEN), ended(None));
    let mut hall = playing();
    hall.seen(PAGE, true, T);
    let acts = hall.ask(PAGE, OFF, &quiet(T + 5));
    assert_eq!(acts, ended(None));
}

#[test]
fn a_hub_that_starts_ends_what_the_one_before_left() {
    for (found, acts) in [
        (OURS, vec![Act::Halt]),
        (NOTHING, vec![]),
        // The transport somebody else started; there may be no such track.
        (
            Found {
                clip: Some(false),
                ran: true,
            },
            vec![],
        ),
        (
            Found {
                clip: None,
                ran: true,
            },
            vec![],
        ),
        (
            Found {
                clip: Some(true),
                ran: false,
            },
            vec![],
        ),
    ] {
        let mut hall = Hall::default();
        assert_eq!(hall.tick(T), [], "not connected");
        assert_eq!(hall.connected(), [Act::Sweep]);
        assert_eq!(hall.swept(Some(found), T), acts, "{found:?}");
    }
}

#[test]
fn a_transport_that_ran_before_us_runs_on() {
    let mut hall = loaded(true);
    hall.loaded(1, Ok(()), &quiet(T));
    hall.fired(1, Ok(true), T);
    hall.ask(PAGE, OFF, &quiet(T));
    assert_eq!(hall.swept(Some(OURS), T), []);
    // One that nobody here fired since is not ours either.
    assert_eq!(hall.swept(Some(OURS), T), []);
}

#[test]
fn a_song_that_only_stood_there_stops_nobodys_transport() {
    let mut hall = loaded(false);
    hall.loaded(1, Ok(()), &quiet(T));
    hall.ask(PAGE, OFF, &quiet(T));
    assert_eq!(hall.swept(Some(OURS), T), []);
    // Nor one whose Live went and came back.
    let mut hall = loaded(false);
    hall.loaded(1, Ok(()), &quiet(T));
    hall.offline(T);
    hall.connected();
    assert_eq!(hall.swept(Some(OURS), T), []);
}

#[test]
fn a_song_whose_track_is_not_there_any_more_ends_with_the_transport() {
    // Renamed while it played: a sweep reaches nothing of it.
    let lost = Found {
        clip: None,
        ran: true,
    };
    for ran in [false, true] {
        let mut hall = loaded(true);
        hall.loaded(1, Ok(()), &quiet(T));
        hall.fired(1, Ok(ran), T);
        hall.ask(PAGE, OFF, &quiet(T));
        assert_eq!(hall.swept(Some(lost), T), [Act::Halt], "{ran}");
        assert_eq!(hall.swept(Some(lost), T), [], "once");
    }
}

#[test]
fn the_first_fires_answer_says_whether_the_transport_is_ours() {
    let mut hall = loaded(true);
    hall.loaded(1, Ok(()), &quiet(T));
    // A jump before the first answer: that one is void for the place.
    let acts = hall.ask(PAGE, HallAsk::Place { at_ms: 9_000 }, &quiet(T));
    assert_eq!(
        acts,
        [
            Act::Fire {
                turn: 2,
                at_ms: 9_000
            },
            Act::Tell(None)
        ]
    );
    assert_eq!(hall.fired(1, Ok(false), T + 30), []);
    assert_eq!(hall.state(PAGE, T + 100).at_ms, 9_000);
    assert_eq!(hall.fired(2, Ok(true), T + 60), [Act::Tell(None)]);
    assert_eq!(hall.state(PAGE, T + 100).at_ms, 9_040);
    hall.ask(PAGE, OFF, &quiet(T));
    assert_eq!(hall.swept(Some(OURS), T), [Act::Halt]);
}

#[test]
fn a_fires_answer_after_the_end_says_only_whose_the_transport_is() {
    for (answer, acts) in [
        (Some(Ok(true)), vec![]),
        (Some(Ok(false)), vec![Act::Halt]),
        // Live did not say: the clip that is there was fired by us.
        (Some(Err(HallWhy::Master)), vec![Act::Halt]),
        (None, vec![Act::Halt]),
    ] {
        let mut hall = loaded(true);
        hall.loaded(1, Ok(()), &quiet(T));
        hall.ask(PAGE, OFF, &quiet(T));
        if let Some(ran) = answer {
            assert_eq!(hall.fired(1, ran, T), []);
        }
        assert_eq!(hall.swept(Some(OURS), T), acts, "{answer:?}");
    }
    // One that comes after the sweep is of no use any more.
    let mut hall = loaded(true);
    hall.loaded(1, Ok(()), &quiet(T));
    hall.ask(PAGE, OFF, &quiet(T));
    hall.swept(Some(NOTHING), T);
    hall.fired(1, Ok(false), T);
    assert_eq!(hall.swept(Some(OURS), T), []);
}

#[test]
fn a_pause_keeps_the_place_and_play_goes_on_from_it() {
    let mut hall = playing();
    assert_eq!(
        hall.ask(PAGE, PAUSE, &quiet(T + 2_500)),
        [Act::Pause { turn: 2 }, Act::Tell(None)]
    );
    assert_eq!(hall.paused(2, Ok(()), T), []);
    assert_eq!(hall.state(PAGE, T + 9_000).at_ms, 62_500);
    assert_eq!(hall.ask(PAGE, PAUSE, &quiet(T)), [], "it stands");
    assert_eq!(
        hall.ask(PAGE, PLAY, &quiet(T + 9_000))[0],
        Act::Fire {
            turn: 3,
            at_ms: 62_500
        }
    );
    // The answer of a pause that is over by then says nothing.
    assert_eq!(hall.paused(2, Err(HallWhy::Master), T), []);
}

#[test]
fn a_place_set_while_it_stands_or_loads_is_where_it_begins() {
    let mut hall = paused();
    let place = HallAsk::Place { at_ms: 90_000 };
    assert_eq!(hall.ask(PAGE, place, &quiet(T)), [Act::Tell(None)]);
    assert_eq!(hall.state(PAGE, T).at_ms, 90_000);
    let mut hall = loaded(true);
    let past = HallAsk::Place { at_ms: LEN + 5 };
    assert_eq!(hall.ask(PAGE, past, &quiet(T)), [Act::Tell(None)]);
    // At most its last moment: Live takes no start at a clip's end.
    assert_eq!(
        hall.loaded(1, Ok(()), &quiet(T))[0],
        Act::Fire {
            turn: 1,
            at_ms: LEN - 1
        }
    );
}

#[test]
fn a_second_page_takes_it_over_and_the_first_is_told() {
    let mut hall = playing();
    let acts = hall.ask(OTHER, asks(NEXT, 0, true), &quiet(T));
    let make = Act::Make {
        run: 2,
        file: SONG.into(),
    };
    let told = Act::Tell(Some((PAGE, HallWhy::Taken)));
    assert_eq!(acts, [Act::Forget, Act::Sweep, make, told]);
    assert!(hall.state(OTHER, T).mine);
    hall.gone(PAGE);
    assert!(hall.state(OTHER, T).mine, "it held nothing any more");
    // The first song's answers are void.
    assert_eq!(hall.made(1, Ok(ready()), T), []);
    assert_eq!(hall.looked(1, plays(0), T), []);
    // The file waits for the sweep, which stops what still ran.
    assert_eq!(hall.made(2, Ok(ready()), T), []);
    let load = Act::Load {
        run: 2,
        path: ready().path,
    };
    assert_eq!(hall.swept(Some(OURS), T), [Act::Halt, load]);
    assert_eq!(hall.loaded(1, Ok(()), &quiet(T)), []);
    assert_eq!(hall.loaded(2, Ok(()), &quiet(T)).len(), 2);
}

#[test]
fn the_same_page_opens_the_next_song() {
    let mut hall = playing();
    let acts = hall.ask(PAGE, next(true), &quiet(T));
    assert_eq!(acts[3], Act::Tell(None), "nobody took it from it");
    // Refused, it holds nothing: the page shows the new song already.
    let mut hall = paused();
    assert_eq!(
        hall.ask(PAGE, next(true), &busy(T, HallWhy::Speech)),
        ended(Some(HallWhy::Speech))
    );
    // Before the file is made Live has nothing to be cleaned of.
    let mut hall = clean();
    hall.ask(PAGE, open(0, true), &quiet(T));
    let acts = hall.ask(PAGE, OFF, &quiet(T));
    assert_eq!(acts, [Act::Forget, Act::Tell(None)]);
}

#[test]
fn a_refused_pause_of_the_song_before_leaves_the_next_one_alone() {
    let mut hall = playing();
    let acts = hall.ask(PAGE, PAUSE, &quiet(T));
    assert_eq!(acts, [Act::Pause { turn: 2 }, Act::Tell(None)]);
    hall.ask(PAGE, next(true), &quiet(T));
    assert_eq!(hall.paused(2, Err(HallWhy::Refused), T), []);
    assert_eq!(phase(&hall), HallPhase::Loading);
}

#[test]
fn a_file_that_cannot_be_made_or_loaded_gives_the_hall_back() {
    let mut hall = clean();
    hall.ask(PAGE, open(0, true), &quiet(T));
    assert_eq!(
        hall.made(1, Err(HallWhy::File), T),
        [Act::Forget, Act::Tell(Some((PAGE, HallWhy::File)))]
    );
    let mut hall = loaded(true);
    assert_eq!(
        hall.loaded(1, Err(HallWhy::Refused), &quiet(T)),
        ended(Some(HallWhy::Refused))
    );
    // A second answer finds nothing that loads.
    let mut hall = playing();
    assert_eq!(hall.loaded(1, Err(HallWhy::Refused), &quiet(T)), []);
}

#[test]
fn a_sweep_that_failed_comes_again_and_nothing_is_loaded_before_it() {
    let mut hall = Hall::default();
    hall.connected();
    hall.ask(PAGE, open(0, true), &quiet(T));
    assert_eq!(hall.swept(None, T), [], "the file is being made");
    hall.heard(PAGE, T + RETRY_MS);
    assert_eq!(hall.tick(T + RETRY_MS - 1), []);
    assert_eq!(hall.tick(T + RETRY_MS), [Act::Sweep]);
    assert_eq!(hall.tick(T + RETRY_MS), [], "asked already");
    assert_eq!(hall.made(1, Ok(ready()), T), []);
    // The file waits and Live does not answer again: the page is told.
    assert_eq!(
        hall.swept(None, T + 1_000),
        [Act::Forget, Act::Tell(Some((PAGE, HallWhy::Master)))]
    );
    assert_eq!(hall.tick(T + 1_000 + RETRY_MS), [Act::Sweep]);
}

#[test]
fn it_is_looked_at_every_second_and_at_its_end() {
    let mut hall = playing();
    let look = |turn| [Act::Look { turn }];
    let tick = |hall: &mut Hall, now| {
        hall.heard(PAGE, now);
        hall.tick(now)
    };
    assert_eq!(tick(&mut hall, T + LOOK_MS - 1), []);
    assert_eq!(tick(&mut hall, T + LOOK_MS), look(1));
    assert_eq!(tick(&mut hall, T + LOOK_MS + 100), [], "asked already");
    // No answer: it is asked again a second later.
    assert_eq!(hall.looked(1, None, T + 4_000), []);
    assert_eq!(tick(&mut hall, T + 4_000 + LOOK_MS - 1), []);
    assert_eq!(tick(&mut hall, T + 4_000 + LOOK_MS), look(1));
    // At the end it does not wait for the second: 4 minutes after `T`.
    let end = T + 240_000;
    assert_eq!(hall.looked(1, plays(299_500), end - 500), []);
    assert_eq!(tick(&mut hall, end - 1), []);
    assert_eq!(tick(&mut hall, end), look(1));
    assert_eq!(hall.looked(1, plays(299_990), end + 10), []);
    assert_eq!(tick(&mut hall, end + 100), look(1));
    assert_eq!(tick(&mut hall, end + END_MS - 1), []);
    assert_eq!(tick(&mut hall, end + END_MS), ended(None));
}

#[test]
fn a_place_live_tells_otherwise_is_told_again() {
    let mut hall = playing();
    // 61,000 is where the hub thinks it is.
    assert_eq!(hall.looked(1, plays(60_801), T + 1_000), []);
    assert_eq!(hall.state(PAGE, T + 1_000).at_ms, 61_000);
    assert_eq!(hall.looked(1, plays(60_800), T + 1_000), [Act::Tell(None)]);
    assert_eq!(hall.state(PAGE, T + 1_500).at_ms, 61_300);
    assert_eq!(hall.looked(1, plays(61_500), T + 1_500), [Act::Tell(None)]);
    // A look asked before a pause says nothing after it.
    hall.ask(PAGE, PAUSE, &quiet(T + 1_500));
    assert_eq!(hall.looked(1, plays(0), T + 1_500), []);
    assert_eq!(hall.looked(2, plays(0), T + 1_500), []);
    assert_eq!(hall.state(PAGE, T).at_ms, 61_500);
}
