use fohmixer_proto::lufs::HistoryDay;
use fohmixer_proto::trim::{
    ChangeBy, MicLine, TrimChange, TrimDays, TrimDevice, TrimItem, Unsaved,
};

use super::when::{Moment, next_chance, wrong_time};
use super::*;

const DAY: i64 = 86_400_000;
const HOUR: i64 = 3_600_000;
/// Friday 25.12.2026, in days since 1970-01-01.
const TODAY: i64 = 20_812;
/// Its noon, UTC ms.
const NOW: i64 = TODAY * DAY + 12 * HOUR;

fn device(name: &str, tenths: Option<i16>) -> TrimDevice {
    TrimDevice {
        name: name.into(),
        tenths,
        was: None,
        unsaved: None,
    }
}

/// `Vox 1` with one trim at `tenths`, nothing sung today.
fn mic(tenths: i16) -> TrimItem {
    TrimItem {
        instance: "band".into(),
        target: "live_set tracks 1".into(),
        label: "Vox 1".into(),
        goal: -25,
        level: None,
        off: None,
        hint: None,
        minutes: 0,
        first: None,
        trims: vec![device("Trim IN 1", Some(tenths))],
        changed: None,
        input: None,
    }
}

/// `Vox 1`'s service on `day` (10:00 to 11:00 UTC), 23.5 minutes sung at
/// `level` with the trim `trim`.
fn sung(day: i64, level: i16, trim: Option<i16>) -> MicLine {
    let missing = f64::from(-250 - level) / 10.0;
    MicLine {
        day: String::new(),
        instance: "band".into(),
        target: "live_set tracks 1".into(),
        label: "Vox 1".into(),
        goal: -25,
        first: day * DAY + 10 * HOUR,
        last: day * DAY + 11 * HOUR,
        secs: 1410,
        level: Some(level),
        off: Some(missing.round() as i8),
        trim,
        input: None,
        parts: Vec::new(),
    }
}

/// `line`, sung into the microphone `input`.
fn into(mut line: MicLine, input: &str) -> MicLine {
    line.input = Some(input.into());
    line
}

fn change(ms: i64, old: i16, new: i16) -> TrimChange {
    TrimChange {
        ms,
        instance: "band".into(),
        label: "Vox 1".into(),
        device: "Trim IN 1".into(),
        old,
        new,
        by: ChangeBy::Page,
    }
}

/// The services of 20.12., 17.12. and 13.12. at −4 dB of trim.
fn three() -> TrimDays {
    TrimDays {
        lines: vec![
            sung(TODAY - 5, -293, Some(-40)),
            sung(TODAY - 8, -287, Some(-40)),
            sung(TODAY - 12, -296, Some(-40)),
        ],
        changes: Vec::new(),
    }
}

#[test]
fn a_mic_fits_to_under_three_db_either_way() {
    let fits = [-4, -3, -2, 0, 2, 3, 4].map(Fit::of);
    use Fit::{High, Low, Ok};
    assert_eq!(fits, [High, High, Ok, Ok, Ok, Low, Low]);
    assert_eq!(
        fits.map(Fit::turn),
        [true, true, false, false, false, true, true]
    );
    assert_eq!([Low, High, Ok].map(Fit::name), ["low", "high", "ok"]);
}

#[test]
fn the_running_verdict_reads_as_the_strip_hints_it() {
    let at = |off: Option<i8>, hint: Option<i8>| {
        let mut item = mic(0);
        item.off = off;
        item.hint = hint;
        Fit::now(&item)
    };
    assert_eq!(at(None, None), None);
    assert_eq!(at(Some(4), Some(4)), Some(Fit::Low));
    assert_eq!(
        at(Some(2), Some(2)),
        Some(Fit::Low),
        "the hint lasts to 2 dB"
    );
    assert_eq!(at(Some(-2), Some(-2)), Some(Fit::High));
    assert_eq!(at(Some(2), None), Some(Fit::Ok));
}

#[test]
fn the_texts_carry_their_signs() {
    let away = [Some(4), Some(-3), Some(0), None].map(away_text);
    assert_eq!(away, ["\u{2212}4", "+3", "0", "\u{2014}"]);
    assert_eq!([4, -3, 2].map(result_text), ["4 LOW", "3 HIGH", "OK"]);
    assert_eq!(db_text(Some(-40)), "\u{2212}4.0 dB");
    assert_eq!(db_text(None), "\u{2014}");
}

#[test]
fn the_running_service_says_how_far_off_it_is_and_for_how_long() {
    let mut item = mic(-40);
    item.level = Some(-293);
    item.off = Some(4);
    item.hint = Some(4);
    item.minutes = 23;
    let mut days = three();
    let now = verdict(Some(&item), &days, None, TODAY);
    assert_eq!(now.when, "THIS SERVICE");
    assert_eq!(now.number(), "\u{2212}29.3");
    assert_eq!(
        (now.fit, now.say.as_str()),
        (Some(Fit::Low), "4 dB TOO LOW")
    );
    assert_eq!(now.note, "23 min sung \u{b7} low at 4 services in a row");
    // Today's own kept line is not counted twice.
    days.lines.insert(0, sung(TODAY, -293, Some(-40)));
    assert_eq!(verdict(Some(&item), &days, None, TODAY), now);
    // One that fit ends the row, and one service alone is no row.
    days.lines[2].off = Some(1);
    let two = verdict(Some(&item), &days, None, TODAY);
    assert_eq!(two.note, "23 min sung \u{b7} low at 2 services in a row");
    days.lines[1].off = Some(-3);
    let alone = verdict(Some(&item), &days, None, TODAY);
    assert_eq!(alone.note, "23 min sung");
    // A fit has no row either.
    item.off = Some(1);
    item.hint = None;
    days.lines[1].off = Some(0);
    let fits = verdict(Some(&item), &days, None, TODAY);
    assert_eq!(
        (fits.say.as_str(), fits.note.as_str()),
        ("OK", "23 min sung")
    );
}

#[test]
fn without_a_running_service_the_last_one_or_the_chosen_one_shows() {
    let item = mic(-40);
    let mut days = three();
    let last = verdict(Some(&item), &days, None, TODAY);
    assert_eq!((last.when.as_str(), last.level), ("SUN 20.12", Some(-293)));
    assert_eq!(last.note, "23 min sung \u{b7} low at 3 services in a row");
    let picked = verdict(Some(&item), &days, Some(TODAY - 8), TODAY);
    assert_eq!(
        (picked.when.as_str(), picked.level),
        ("THU 17.12", Some(-287))
    );
    assert_eq!(picked.note, "23 min sung \u{b7} low at 2 services in a row");
    // A trim turned since says so instead.
    days.changes = vec![change((TODAY - 8) * DAY + 15 * HOUR, -40, 0)];
    let older = verdict(Some(&item), &days, Some(TODAY - 8), TODAY);
    assert_eq!(
        older.note,
        "23 min sung \u{b7} trim changed since, THU 17.12"
    );
    let newer = verdict(Some(&item), &days, None, TODAY);
    assert_eq!(newer.note, last.note, "the change came before that service");
    // At its last sung second: still that service's.
    days.changes = vec![change(days.lines[1].last, -40, 0)];
    let at_its_end = verdict(Some(&item), &days, Some(TODAY - 8), TODAY);
    assert_eq!(at_its_end.note, picked.note);
    // Too high reads as such.
    days.lines = vec![sung(TODAY - 5, -210, Some(-40))];
    assert_eq!(
        verdict(Some(&item), &days, None, TODAY).say,
        "4 dB TOO HIGH"
    );
}

#[test]
fn a_mic_the_hub_has_not_told_of_shows_an_empty_box() {
    let none = verdict(None, &three(), None, TODAY);
    assert_eq!(none.when, "THIS SERVICE");
    assert_eq!((none.number().as_str(), none.fit), (NONE, None));
    assert_eq!((none.say.as_str(), none.note.as_str()), ("", ""));
}

#[test]
fn a_trim_can_be_written_once_its_value_is_known() {
    assert!(!writable(&[]));
    assert!(!writable(&[device("Trim IN", None)]));
    assert!(writable(&[
        device("Trim IN a", None),
        device("Trim IN b", Some(0))
    ]));
}

#[test]
fn no_verdict_is_said_and_never_guessed() {
    let item = mic(-40);
    let none = verdict(Some(&item), &TrimDays::default(), None, TODAY);
    assert_eq!(
        (none.when.as_str(), none.say.as_str()),
        ("THIS SERVICE", "NO VERDICT YET")
    );
    assert_eq!((none.number().as_str(), none.fit), ("\u{2014}", None));
    assert_eq!(none.note, "needs 2 min of singing with the band");
    let past = verdict(Some(&item), &three(), Some(TODAY - 1), TODAY);
    assert_eq!(
        (past.when.as_str(), past.say.as_str()),
        ("THU 24.12", "NO VERDICT")
    );
    assert_eq!(past.note, "under 2 min of singing with the band");
    // A line without a verdict is no service, another mic's neither.
    let mut days = three();
    days.lines.truncate(2);
    days.lines[0].off = None;
    days.lines[1].label = "Vox 2".into();
    assert_eq!(verdict(Some(&item), &days, None, TODAY), none);
    days.lines[1].label = "Vox 1".into();
    days.lines[1].instance = "mbc".into();
    assert_eq!(verdict(Some(&item), &days, None, TODAY), none);
}

#[test]
fn the_suggestion_is_the_mean_of_the_last_three_services_in_whole_db() {
    // 4.3, 3.7 and 4.6 dB missing under −4 dB of trim: 4.2, so 0.2 → 0.
    let mut days = three();
    let to = |item: &TrimItem, days: &TrimDays| suggested(item, days).unwrap();
    let s = to(&mic(-40), &days);
    assert_eq!((s.tenths, s.turn, s.services), (0, true, 3));
    // A fourth, older one does not count.
    days.lines.push(sung(TODAY - 19, -400, Some(-40)));
    assert_eq!(to(&mic(-40), &days), s);
    // The trim turned since: the same value is asked for, no turn left.
    let after = to(&mic(0), &days);
    assert_eq!((after.tenths, after.turn), (0, false));
    // Two are enough.
    days.lines.truncate(2);
    assert_eq!(to(&mic(-40), &days).services, 2);
    // Never past what a page may write.
    for line in &mut days.lines {
        line.level = Some(-399);
    }
    assert_eq!(to(&mic(200), &days).tenths, 110);
    for line in &mut days.lines {
        line.trim = Some(200);
    }
    assert_eq!(to(&mic(200), &days).tenths, 240);
}

#[test]
fn one_service_alone_is_no_advice() {
    // #378: one sound check, 5 dB under the goal at a trim of +8.
    let mut days = three();
    days.lines = vec![sung(TODAY - 1, -301, Some(80))];
    assert_eq!(suggested(&mic(80), &days), None);
    assert_eq!(advice(&mic(80), &days), None);
    days.lines.push(sung(TODAY - 5, -301, Some(80)));
    assert_eq!(advice(&mic(80), &days).as_deref(), Some("+5"));
}

#[test]
fn a_trim_between_two_db_that_fits_is_left_alone() {
    let mut days = three();
    days.lines = vec![
        sung(TODAY - 1, -250, Some(5)),
        sung(TODAY - 5, -250, Some(5)),
    ];
    let s = suggested(&mic(5), &days).unwrap();
    assert_eq!((s.tenths, s.turn, s.by), (10, false, None));
}

#[test]
fn only_services_sung_into_the_same_microphone_count() {
    // 31.12.: the singer got another microphone; the three before it were
    // sung into the old one.
    let mut days = three();
    let old: Vec<_> = days.lines.drain(..).map(|l| into(l, "4")).collect();
    days.lines = vec![
        into(sung(TODAY - 1, -250, Some(-40)), "6"),
        into(sung(TODAY - 2, -250, Some(-40)), "6"),
    ];
    days.lines.extend(old);
    let mut item = mic(-40);
    item.input = Some("6".into());
    let s = suggested(&item, &days).unwrap();
    assert_eq!((s.tenths, s.turn, s.services), (-40, false, 2));
    assert!(!s.skipped, "the last ones are the last ones");
    // The old one back: its last three, the newest days left out.
    item.input = Some("4".into());
    let s = suggested(&item, &days).unwrap();
    assert_eq!((s.tenths, s.turn, s.services), (0, true, 3));
    assert!(s.skipped);
    item.input = Some("8".into());
    assert_eq!(suggested(&item, &days), None, "never sung into");
    // A day from before the hub kept the microphone counts, and so does
    // every day until Live told the track's.
    days.lines[2].input = None;
    item.input = Some("6".into());
    assert_eq!(suggested(&item, &days).unwrap().services, 3);
    item.input = None;
    assert_eq!(suggested(&item, &days).unwrap().services, 3);
}

#[test]
fn a_service_that_ended_with_a_spare_counts_for_both_microphones() {
    let part = |from: i64, secs: u32, level: i16, trim: i16, input: &str| Part {
        first: from,
        last: from + i64::from(secs) * 1000,
        secs,
        level,
        off: (secs >= 120).then(|| (f64::from(-250 - level) / 10.0).round() as i8),
        trim: Some(trim),
        input: Some(input.into()),
        songs: Vec::new(),
    };
    let day = TODAY - 1;
    let from = day * DAY + 10 * HOUR;
    let mut line = into(sung(day, -250, Some(0)), "9");
    line.parts = vec![
        part(from, 1200, -350, 0, "4"),
        part(from, 900, -310, -20, "4"),
        // Too short for a verdict.
        part(from, 60, -450, 0, "4"),
        part(from, 300, -250, 0, "9"),
    ];
    let days = TrimDays {
        lines: vec![line.clone(), line],
        changes: Vec::new(),
    };
    let mut item = mic(0);
    let asks = |item: &TrimItem| suggested(item, &days).map(|s| (s.tenths, s.skipped));
    item.input = Some("9".into());
    assert_eq!(asks(&item), Some((0, false)));
    // 6 dB under the target with its trim at -2.
    item.input = Some("4".into());
    assert_eq!(asks(&item), Some((40, false)));
    item.input = Some("6".into());
    assert_eq!(asks(&item), None);
}

#[test]
fn a_part_from_before_a_turned_trim_is_taken_back_from_its_own_end() {
    let day = TODAY - 1;
    let from = day * DAY + 10 * HOUR;
    let mut line = into(sung(day, -250, Some(0)), "9");
    line.parts = vec![Part {
        first: from,
        last: from + 1000,
        secs: 600,
        level: -290,
        off: Some(4),
        trim: None,
        input: Some("4".into()),
        songs: Vec::new(),
    }];
    let mut days = TrimDays {
        lines: vec![line.clone(), line],
        changes: vec![change(from + 2000, -30, 0)],
    };
    let mut item = mic(0);
    item.input = Some("4".into());
    // Sung at -3, 4 dB missing.
    assert_eq!(suggested(&item, &days).unwrap().tenths, 10);
    days.changes.clear();
    assert_eq!(suggested(&item, &days).unwrap().tenths, 40);
}

#[test]
fn a_row_of_services_is_one_microphones() {
    let mut days = three();
    days.lines[1] = into(days.lines[1].clone(), "6");
    days.lines[0] = into(days.lines[0].clone(), "4");
    days.lines[2] = into(days.lines[2].clone(), "4");
    let mut item = mic(-40);
    let note = |item: &TrimItem| verdict(Some(item), &days, None, TODAY).note;
    assert_eq!(
        note(&item),
        "23 min sung \u{b7} low at 2 services in a row",
        "the last one's"
    );
    // The running one: into the microphone of one of them.
    item.off = Some(4);
    item.minutes = 23;
    item.input = Some("6".into());
    assert_eq!(note(&item), "23 min sung \u{b7} low at 2 services in a row");
    item.input = Some("8".into());
    assert_eq!(note(&item), "23 min sung");
    // A service between them that ended with a spare one counts by what was
    // sung into theirs.
    let with = |off: i8| {
        let (mut days, mut item) = (days.clone(), item.clone());
        let line = &mut days.lines[1];
        line.input = Some("9".into());
        line.parts = vec![Part {
            first: line.first,
            last: line.first + 1000,
            secs: 600,
            level: -250 - i16::from(off) * 10,
            off: Some(off),
            trim: Some(-40),
            input: Some("4".into()),
            songs: Vec::new(),
        }];
        item.input = Some("4".into());
        let running = verdict(Some(&item), &days, None, TODAY).note;
        (item.off, item.minutes) = (None, 0);
        (running, verdict(Some(&item), &days, None, TODAY).note)
    };
    let low = |n: u8| format!("23 min sung \u{b7} low at {n} services in a row");
    assert_eq!(with(4), (low(4), low(3)));
    let one = "23 min sung".to_string();
    assert_eq!(with(0), (low(2), one), "nobody's row");
}

#[test]
fn a_turn_is_worth_three_rounded_db() {
    let at = |level: i16| {
        let days = TrimDays {
            lines: [5, 9].map(|ago| sung(TODAY - ago, level, Some(0))).into(),
            changes: Vec::new(),
        };
        suggested(&mic(0), &days).unwrap()
    };
    assert_eq!((at(-274).tenths, at(-274).turn), (20, false));
    assert_eq!((at(-275).tenths, at(-275).turn), (30, true));
    assert_eq!((at(-225).tenths, at(-225).turn), (-30, true));
    assert!(!at(-226).turn);
}

#[test]
fn a_day_that_did_not_know_its_trim_takes_the_changes_since_back() {
    let line = sung(TODAY - 5, -293, None);
    let item = mic(0);
    let before = change(line.last, -90, -40);
    let after = [
        change(line.last + 1, -40, -20),
        change(line.last + 2, -20, 0),
    ];
    let changes = [vec![before], after.to_vec()].concat();
    assert_eq!(trim_then(&line, &item, &changes, 0), Some(-40));
    let mut other = changes.clone();
    for c in &mut other {
        c.label = "Vox 2".into();
    }
    assert_eq!(trim_then(&line, &item, &other, 0), Some(0));
    let known = sung(TODAY - 5, -293, Some(-70));
    assert_eq!(trim_then(&known, &item, &changes, 0), Some(-70));
}

#[test]
fn a_change_the_days_do_not_know_yet_makes_no_suggestion() {
    // Built afterwards, so without their trim: 4.2 dB missing under −4 dB.
    let mut days = three();
    for line in &mut days.lines {
        line.trim = None;
    }
    let last = days.lines[0].last;
    assert_eq!(suggested(&mic(-40), &days).unwrap().tenths, 0);
    // Turned to 0 dB; the list of changes was read before that.
    let mut item = mic(0);
    item.changed = Some(last + 1);
    assert_eq!(suggested(&item, &days), None);
    days.changes = vec![change(last + 1, -40, 0)];
    let s = suggested(&item, &days).unwrap();
    assert_eq!((s.tenths, s.turn), (0, false), "asked for no second time");
    // A second turn, read again only for the first.
    item.changed = Some(last + 2);
    assert_eq!(suggested(&item, &days), None);
    // A change before the service, too old for the list, is none it lacks.
    item.changed = Some(days.lines[2].last);
    assert!(trim_then(&days.lines[2], &item, &[], 0).is_some());
    item.changed = Some(days.lines[2].last + 1);
    assert_eq!(trim_then(&days.lines[2], &item, &[], 0), None);
    // A service that knows its trim needs no change.
    days.lines[2].trim = Some(-40);
    assert_eq!(trim_then(&days.lines[2], &item, &[], 0), Some(-40));
}

#[test]
fn beside_another_trim_the_suggestion_only_names_its_own() {
    let trims = vec![
        device("Trim IN a", Some(-40)),
        device("Trim IN b", Some(0)),
        device("Trim IN c", Some(0)),
    ];
    let hint = Some(Suggested {
        tenths: 40,
        turn: true,
        by: None,
        services: 3,
        skipped: false,
    });
    let said = |at| suggestion_for(&trims, at, hint);
    let other = ("\u{2014}".to_string(), "made for Trim IN c".to_string());
    assert_eq!((said(0), said(1)), (other.clone(), other));
    let own = (
        "+4.0 dB".to_string(),
        "from the last 3 services".to_string(),
    );
    assert_eq!(said(2), own);
}

#[test]
fn the_kept_days_are_read_when_something_they_know_moved() {
    let one = mic(0);
    let with = |change: fn(&mut TrimItem)| {
        let mut item = one.clone();
        change(&mut item);
        [item]
    };
    let before = std::slice::from_ref(&one);
    assert!(days_due(&[], before), "the first list after a connect");
    assert!(!days_due(before, before));
    assert!(!days_due(&[], &[]), "no mic, nothing to read");
    assert!(days_due(before, &with(|i| i.changed = Some(5))));
    assert!(days_due(before, &with(|i| i.first = Some(5))));
    assert!(days_due(before, &with(|i| i.off = Some(4))));
    // A minute more is no news; the tenth is.
    assert!(!days_due(before, &with(|i| i.minutes = 9)));
    assert!(days_due(before, &with(|i| i.minutes = 10)));
    assert!(!days_due(before, &with(|i| i.level = Some(-290))));
}

#[test]
fn the_strip_says_by_how_much_while_a_turn_is_worth_it() {
    // The three services of −4 dB miss 4.2 dB; nobody sings today.
    let days = three();
    assert_eq!(advice(&mic(-40), &days).as_deref(), Some("+4"));
    let two = |trim: i16, level: i16| {
        let lines = vec![
            sung(TODAY - 5, level, Some(trim)),
            sung(TODAY - 9, level, Some(trim)),
        ];
        let days = TrimDays {
            lines,
            changes: Vec::new(),
        };
        advice(&mic(trim), &days)
    };
    assert_eq!(two(-10, -294).as_deref(), Some("+4"));
    assert_eq!(two(80, -206).as_deref(), Some("\u{2212}4"));
    // At a trim that is no whole dB the table's value is, and the strip
    // rounds the way to it: +8.4 → +3.0, 5.4 dB less.
    assert_eq!(two(84, -198).as_deref(), Some("\u{2212}5"));
    assert_eq!(suggested_text(suggested(&mic(-40), &days)), "\u{2192} 0.0");
    // At the end of what may be set there is nothing left to turn, and a
    // trim beyond it is never told the wrong way.
    assert_eq!(two(230, -294).as_deref(), Some("+1"));
    assert_eq!(two(240, -294), None);
    assert_eq!(two(300, -294), None);
    assert_eq!(two(300, -190).as_deref(), Some("\u{2212}6"));
    // Turned to −2: 2.2 dB are missing, that is no turn.
    assert_eq!(advice(&mic(-20), &days), None);
    assert_eq!(advice(&mic(-40), &TrimDays::default()), None);
}

#[test]
fn a_track_with_two_trims_is_suggested_at_the_last() {
    let mut item = mic(0);
    item.trims = vec![
        device("Trim IN a", Some(-30)),
        device("Trim IN b", Some(-10)),
    ];
    let days = three();
    // Both together −4 dB, as then: 4.2 dB more go to the last.
    assert_eq!(suggested(&item, &days).unwrap().tenths, 30);
    assert_eq!(advice(&item, &days).as_deref(), Some("+4"));
    item.trims[0].tenths = None;
    assert_eq!(suggested(&item, &days), None, "one is not known");
    item.trims.clear();
    assert_eq!(suggested(&item, &days), None);
    assert_eq!(suggested(&mic(0), &TrimDays::default()), None);
}

#[test]
fn the_notes_say_a_reopened_set_and_an_unsaved_change() {
    let mut trims = vec![device("Trim IN a", Some(0)), device("Trim IN b", Some(-40))];
    assert_eq!(reopened(&trims), None);
    assert_eq!(save_note(&trims, TODAY), None);
    trims[1].was = Some(0);
    assert_eq!(
        reopened(&trims).unwrap(),
        "SET REOPENED: TRIM IS \u{2212}4.0, WAS 0.0"
    );
    let at = |ms| Some(Unsaved { ms, old: Some(-40) });
    trims[1].unsaved = at(TODAY * DAY);
    let note = "SAVE THE SET IN LIVE, ELSE \u{2212}4.0 COMES BACK";
    assert_eq!(save_note(&trims, TODAY).unwrap(), note);
    let both = told_lines(&trims, TODAY);
    assert_eq!(both, ["SET REOPENED: TRIM IS \u{2212}4.0, WAS 0.0", note]);
    trims[1].was = None;
    assert_eq!(told_lines(&trims, TODAY), [note]);
    trims[1].unsaved = at(TODAY * DAY - 1);
    assert_eq!(save_note(&trims, TODAY), None, "yesterday's change");
    trims[1].unsaved = Some(Unsaved { ms: NOW, old: None });
    assert_eq!(
        save_note(&trims, TODAY).unwrap(),
        "SAVE THE SET IN LIVE, ELSE AN OLDER TRIM CAN COME BACK"
    );
}

#[test]
fn the_chips_are_the_services_and_all_shows_every_day() {
    let days: Vec<MicLine> = (0..6).map(|n| sung(TODAY - 5 - n, -293, None)).collect();
    let kept: Vec<&MicLine> = days.iter().collect();
    let read = |day: i64| HistoryDay {
        first_ms: day * DAY,
        last_ms: day * DAY + HOUR,
    };
    let history = [read(TODAY), read(TODAY - 5), read(TODAY - 13)];
    let labels = |chips: &[Chip]| chips.iter().map(|c| c.label.clone()).collect::<Vec<_>>();
    let (few, more) = service_chips(&kept, &history, false, NOW);
    assert!(more);
    assert_eq!(
        labels(&few),
        [
            "SUN 20.12",
            "SAT 19.12",
            "FRI 18.12",
            "THU 17.12",
            "WED 16.12"
        ]
    );
    assert_eq!(few[0].result, Some(("4 LOW".to_string(), Fit::Low)));
    assert_eq!(
        few[0].day.first_ms, days[0].first,
        "the service, not its day"
    );
    let (all, more) = service_chips(&kept, &history, true, NOW);
    assert!(!more);
    assert_eq!(all.len(), 8, "each day once");
    assert_eq!(
        (all[0].label.as_str(), all[0].today, all[0].result.clone()),
        ("TODAY", true, None)
    );
    assert_eq!(all[7].label, "SAT 12.12");
    assert_eq!(all.iter().filter(|c| c.today).count(), 1);
    // Exactly as many services as chips, and no other day: nothing more.
    let (five, more) = service_chips(&kept[..5], &history[1..2], false, NOW);
    assert_eq!((five.len(), more), (5, false));
    let (five, more) = service_chips(&kept[..5], &history[..1], false, NOW);
    assert_eq!((five.len(), more), (5, true), "today has readings only");
    // One service more than chips, and no other day.
    let (five, more) = service_chips(&kept, &history[1..2], false, NOW);
    assert_eq!((five.len(), more), (5, true));
    // No service yet: every day, as an output point shows them.
    let (plain, more) = service_chips(&[], &history, false, NOW);
    assert_eq!((plain.len(), more), (3, false));
}

#[test]
fn the_service_window_runs_or_is_the_last_kept_one() {
    let days = three();
    let mut item = mic(0);
    let last = HistoryDay {
        first_ms: days.lines[0].first,
        last_ms: days.lines[0].last,
    };
    assert_eq!(service(Some(&item), &days), Some(Service::Past(last)));
    item.first = Some(77);
    assert_eq!(service(Some(&item), &days), Some(Service::Since(77)));
    item.first = None;
    assert_eq!(service(Some(&item), &TrimDays::default()), None);
    assert_eq!(service(None, &days), None);
}

#[test]
fn all_mics_show_the_last_three_days_of_any_of_them() {
    let mut second = mic(-10);
    second.label = "Vox 2".into();
    second.target = "live_set tracks 2".into();
    second.trims[0].was = Some(0);
    let mut days = three();
    // Vox 2 sang on 20.12. and on Christmas Eve only.
    for (day, level) in [(TODAY - 1, -252), (TODAY - 5, -249)] {
        let mut line = sung(day, level, Some(-10));
        line.label = "Vox 2".into();
        days.lines.push(line);
    }
    let items = [mic(-40), second];
    let table = all_mics(&items, &days, TODAY);
    assert_eq!(table.days, ["THU 17.12", "SUN 20.12", "THU 24.12"]);
    let cells = |row: &MicRow| row.cells.clone();
    let cell = |text: &str, turn: bool| (text.to_string(), turn);
    let first = &table.rows[0];
    assert_eq!(
        cells(first),
        [
            cell("\u{2212}4", true),
            cell("\u{2212}4", true),
            cell("\u{2014}", false)
        ]
    );
    assert_eq!(
        (first.trim.as_str(), first.suggested.as_str()),
        ("\u{2212}4.0", "\u{2192} 0.0")
    );
    assert_eq!((first.turn, first.told.clone()), (true, None));
    let second = &table.rows[1];
    assert_eq!(
        cells(second),
        [cell("\u{2014}", false), cell("0", false), cell("0", false)]
    );
    assert_eq!((second.suggested.as_str(), second.turn), ("OK", false));
    assert_eq!(second.target, "live_set tracks 2");
    assert_eq!(
        second.told.as_deref(),
        Some("SET REOPENED: TRIM IS \u{2212}1.0, WAS 0.0")
    );
    assert_eq!(
        need_text(&table),
        "1 mic needs a change. Tap a mic to open it."
    );
    assert_eq!(
        goal_text(&items),
        "dB from the target \u{2212}25, average of each service"
    );
    let again = AllMics {
        days: Vec::new(),
        rows: vec![first.clone(), first.clone()],
    };
    assert_eq!(
        need_text(&again),
        "2 mics need a change. Tap a mic to open it."
    );
    assert_eq!(
        need_text(&all_mics(&[], &days, TODAY)),
        "No mic needs a change."
    );
    assert_eq!(goal_text(&[]), "No mic has a target.");
}

#[test]
fn a_trim_cell_shows_every_trim() {
    let both = [device("Trim IN a", Some(-40)), device("Trim IN b", None)];
    assert_eq!(trims_text(&both), "\u{2212}4.0 / \u{2014}");
    assert_eq!(trims_text(&[]), "\u{2014}");
    assert_eq!(suggested_text(None), "\u{2014}");
}

#[test]
fn the_average_is_the_shown_services_own() {
    let mut item = mic(-40);
    let days = three();
    assert_eq!(average(&item, &days, None), None, "no line of another day");
    assert_eq!(average(&item, &days, Some(TODAY - 8)), Some(-287));
    assert_eq!(average(&item, &days, Some(TODAY - 9)), None);
    item.level = Some(-301);
    assert_eq!(average(&item, &days, None), None, "no verdict yet");
    item.off = Some(5);
    assert_eq!(average(&item, &days, None), Some(-301));
    assert_eq!(average_text(-293), "AVERAGE \u{2212}29.3");
    assert_eq!(goal_number(-25), "\u{2212}25");
}

#[test]
fn a_trim_is_turned_on_a_thursday_before_the_rehearsal() {
    let offset = HOUR;
    let at = |day: i64, minute: i64| Moment::at(day * DAY + minute * 60_000 - offset, offset);
    let thursday = TODAY + 6;
    assert_eq!(wrong_time(at(thursday, 0)), None);
    assert_eq!(wrong_time(at(thursday, 16 * 60 + 59)), None);
    let begun = wrong_time(at(thursday, 17 * 60)).unwrap();
    assert_eq!(begun, "THE REHEARSAL HAS BEGUN.");
    assert_eq!(wrong_time(at(TODAY, 0)).unwrap(), "TODAY IS FRIDAY.");
    assert_eq!(wrong_time(at(TODAY + 2, 600)).unwrap(), "TODAY IS SUNDAY.");
    // Past midnight here is the next day, whatever UTC says.
    assert_eq!(
        wrong_time(at(thursday + 1, 30)).unwrap(),
        "TODAY IS FRIDAY."
    );
    let next = |day: i64, minute: i64| next_chance(at(day, minute));
    let named = |day: &str| format!("NEXT CHANCE: {day}, BEFORE THE REHEARSAL AT 17:00");
    assert_eq!(next(TODAY, 600), named("THU 31.12"));
    assert_eq!(next(thursday - 1, 600), named("THU 31.12"));
    assert_eq!(next(thursday, 600), named("TODAY"));
    assert_eq!(next(thursday, 17 * 60), named("THU 7.1"));
}

#[test]
fn the_warning_opens_on_the_old_value_the_suggestion_or_the_trim() {
    let ask = |tenths: i16, turn: bool| {
        Some(Suggested {
            tenths,
            turn,
            by: None,
            services: 3,
            skipped: false,
        })
    };
    let mut trims = vec![
        device("Trim IN a", Some(-30)),
        device("Trim IN b", Some(-43)),
    ];
    assert_eq!(opens_on(&trims, 1, ask(0, true)), Some(0));
    assert_eq!(
        opens_on(&trims, 0, ask(0, true)),
        Some(-30),
        "made for the last"
    );
    assert_eq!(opens_on(&trims, 1, ask(0, false)), Some(-40), "a whole dB");
    assert_eq!(opens_on(&trims, 1, None), Some(-40));
    trims[1].was = Some(20);
    assert_eq!(opens_on(&trims, 1, ask(0, true)), Some(20));
    trims[1].tenths = None;
    assert_eq!(opens_on(&trims, 1, ask(0, true)), None);
    assert_eq!(opens_on(&trims, 2, None), None);
}

#[test]
fn a_write_without_an_answer_is_not_called_undone() {
    let open = "NO ANSWER: THE TRIM CAN STILL CHANGE";
    assert_eq!(failed_text(fohmixer_proto::trim::UNANSWERED), open);
    assert_eq!(failed_text(crate::store::CONNECTION_CLOSED), open);
    assert_eq!(failed_text("Live is busy"), "NOT CHANGED: Live is busy");
}

#[test]
fn a_step_is_one_db_inside_the_range() {
    assert_eq!((stepped(0, true), stepped(0, false)), (10, -10));
    assert_eq!((stepped(240, true), stepped(-180, false)), (240, -180));
}

#[test]
fn the_way_back_is_the_last_change_of_that_trim() {
    let item = mic(0);
    let mut other = change(3, -90, 50);
    other.device = "Trim IN 2".into();
    let changes = [change(1, -70, -43), change(2, -43, 0), other];
    let back = |new: Option<i16>| way_back(&changes, &item, "Trim IN 1", new);
    assert_eq!(back(Some(0)), Some(-40));
    assert_eq!(back(Some(-40)), None, "it shows already");
    assert_eq!(way_back(&changes[2..], &item, "Trim IN 1", Some(0)), None);
}

#[test]
fn a_hold_writes_a_change_or_keeps_what_a_reopened_set_brought() {
    let mut trim = device("Trim IN 1", Some(-40));
    assert_eq!(writes(&trim, 0), Some(0));
    assert_eq!(writes(&trim, -40), None);
    assert_eq!(key_text(&trim, -40), "HOLD 2 S TO CHANGE");
    assert_eq!(key_text(&trim, 0), "HOLD 2 S TO CHANGE");
    trim.was = Some(0);
    assert_eq!(writes(&trim, -40), Some(-40));
    assert_eq!(key_text(&trim, -40), "HOLD 2 S TO KEEP IT");
    assert_eq!(key_text(&trim, 0), "HOLD 2 S TO CHANGE");
    trim.tenths = None;
    assert_eq!(writes(&trim, 0), None, "Live has not told it");
}

#[test]
fn the_warning_names_what_a_change_does() {
    assert_eq!(
        effects(40),
        [
            "**PA level:** this voice gets **4 dB louder** in the hall at the same fader",
            "**Gate and compressor** work harder, **reverb and delay** get more signal",
            "**Automation, lead and backing of every song** were set with the old level",
        ]
    );
    let down = effects(-33);
    assert_eq!(
        down[0],
        "**PA level:** this voice gets **3.3 dB quieter** in the hall at the same fader"
    );
    assert_eq!(
        down[1],
        "**Gate and compressor** work less, **reverb and delay** get less signal"
    );
    assert_eq!(effects(0)[0], "**PA level:** stays as it is");
    assert_eq!(effects(0)[1], "**Gate and compressor** stay as they are");
}

#[test]
fn a_lines_strong_words_stand_between_stars() {
    let piece = |strong: bool, text: &str| (strong, text.to_string());
    assert_eq!(
        words("**Gate** work harder, **reverb** get more, **delay** too"),
        [
            piece(true, "Gate"),
            piece(false, " work harder, "),
            piece(true, "reverb"),
            piece(false, " get more, "),
            piece(true, "delay"),
            piece(false, " too"),
        ]
    );
    assert_eq!(words("plain"), [piece(false, "plain")]);
}

#[test]
fn the_suggestions_source_is_named() {
    let of = |turn: bool, services: usize, skipped: bool| {
        source_text(Some(Suggested {
            tenths: 0,
            turn,
            by: None,
            services,
            skipped,
        }))
    };
    assert_eq!(of(true, 3, false), "from the last 3 services");
    assert_eq!(of(true, 3, true), "from the last 3 services with this mic");
    assert_eq!(of(false, 3, true), "the level fits");
    assert_eq!(source_text(None), "none for this mic yet");
    let text = |turn: bool| {
        suggestion_text(Some(Suggested {
            tenths: 0,
            turn,
            by: None,
            services: 3,
            skipped: false,
        }))
    };
    assert_eq!(
        (text(true).as_str(), text(false).as_str()),
        ("0.0 dB", "OK")
    );
    assert_eq!(suggestion_text(None), "\u{2014}");
}

#[test]
fn the_kept_days_answer_is_read_or_says_why_not() {
    let body = serde_json::to_string(&three()).unwrap();
    assert_eq!(days_answer(200, &body), Ok(three()));
    assert!(days_answer(200, "{").unwrap_err().starts_with("unreadable"));
    assert!(days_answer(403, "{}").unwrap_err().starts_with("HTTP 403"));
}
