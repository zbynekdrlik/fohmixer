//! The warning before a trim is changed (#319, the owner's ruling of
//! 2026-12-25: only on purpose, through a clear warning that names what
//! changes behind the trim). It decides which value it opens on, what its
//! `−` and `+` give, what it says and what the hold may write.

use fohmixer_proto::trim::{
    MAX_TENTHS, MIN_TENTHS, STEP_TENTHS, TrimChange, TrimDevice, TrimItem, UNANSWERED, text,
};

use crate::store::CONNECTION_CLOSED;

use super::{NONE, Suggested, changes_of, suggestion_text, whole};

/// How long its key is held before it writes.
pub const CHANGE_HOLD_MS: f64 = 2000.0;

/// The value the warning opens on for the mic's trim `at`: what it was
/// before the set was reopened, else the suggestion (made for the last
/// trim) when it is worth a turn, else the value it has.
pub fn opens_on(trims: &[TrimDevice], at: usize, suggested: Option<Suggested>) -> Option<i16> {
    let trim = trims.get(at)?;
    let now = trim.tenths?;
    let last = at + 1 == trims.len();
    let turn = suggested.filter(|s| s.turn && last).map(|s| s.tenths);
    Some(whole(f64::from(trim.was.or(turn).unwrap_or(now))))
}

/// What the warning says as the suggestion while the mic's trim `at` is
/// picked, and where it comes from: it is made for the last trim, beside
/// another one it only names that one.
pub fn suggestion_for(
    trims: &[TrimDevice],
    at: usize,
    suggested: Option<Suggested>,
) -> (String, String) {
    match trims.get(at + 1..).and_then(<[TrimDevice]>::last) {
        Some(last) => (NONE.to_string(), format!("made for {}", last.name)),
        None => (suggestion_text(suggested), source_text(suggested)),
    }
}

/// What the warning says of a write that failed. Without an answer the
/// trim can have changed or change yet.
pub fn failed_text(why: &str) -> String {
    if why == UNANSWERED || why == CONNECTION_CLOSED {
        "NO ANSWER: THE TRIM CAN STILL CHANGE".to_string()
    } else {
        format!("NOT CHANGED: {why}")
    }
}

/// `new` a step up or down, inside the offered range.
pub fn stepped(new: i16, up: bool) -> i16 {
    let step = if up { STEP_TENTHS } else { -STEP_TENTHS };
    (new + step).clamp(MIN_TENTHS, MAX_TENTHS)
}

/// The way back: the value before the trim's last change, if another than
/// `new` shows.
pub fn way_back(
    changes: &[TrimChange],
    item: &TrimItem,
    device: &str,
    new: Option<i16>,
) -> Option<i16> {
    let last = changes_of(changes, item)
        .filter(|c| c.device == device)
        .last()?;
    let old = whole(f64::from(last.old));
    (Some(old) != new).then_some(old)
}

/// What a hold writes: `new`, when it changes the trim or accepts the value
/// a reopened set brought; none otherwise.
pub fn writes(trim: &TrimDevice, new: i16) -> Option<i16> {
    let now = trim.tenths?;
    (new != now || trim.was.is_some()).then_some(new)
}

/// The hold key's words.
pub fn key_text(trim: &TrimDevice, new: i16) -> &'static str {
    match writes(trim, new) {
        Some(new) if trim.tenths == Some(new) => "HOLD 2 S TO KEEP IT",
        _ => "HOLD 2 S TO CHANGE",
    }
}

/// What a change of `delta` tenths does behind the trim, a line each; the
/// strong words stand between `**` (`words`).
pub fn effects(delta: i16) -> [String; 3] {
    let db = text(delta.saturating_abs());
    let db = db.trim_start_matches('+').trim_end_matches(".0");
    let gets = |how: &str| {
        format!("**PA level:** this voice gets **{db} dB {how}** in the hall at the same fader")
    };
    let (level, work) = match delta {
        d if d > 0 => (
            gets("louder"),
            "**Gate and compressor** work harder, **reverb and delay** get more signal",
        ),
        d if d < 0 => (
            gets("quieter"),
            "**Gate and compressor** work less, **reverb and delay** get less signal",
        ),
        _ => (
            "**PA level:** stays as it is".to_string(),
            "**Gate and compressor** stay as they are",
        ),
    };
    [
        level,
        work.to_string(),
        "**Automation, lead and backing of every song** were set with the old level".to_string(),
    ]
}

/// A line's pieces in their order, each strong or not.
pub fn words(line: &str) -> Vec<(bool, String)> {
    line.split("**")
        .enumerate()
        .filter(|(_, text)| !text.is_empty())
        .map(|(at, text)| (at % 2 == 1, text.to_string()))
        .collect()
}

/// Where the suggestion comes from: `from the last 3 services`, and `with
/// this mic` where one between them had another.
pub fn source_text(suggested: Option<Suggested>) -> String {
    let Some(s) = suggested else {
        return "no service with this mic yet".to_string();
    };
    let with = if s.skipped { " with this mic" } else { "" };
    match s.services {
        _ if !s.turn => "the level fits".to_string(),
        1 => format!("from the last service{with}"),
        n => format!("from the last {n} services{with}"),
    }
}
