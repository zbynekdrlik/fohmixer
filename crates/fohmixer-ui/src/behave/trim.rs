//! The input trims on the surface (#319, the design on the ticket; the
//! owner's approved mockup `docs/mockups/trim-v1.html`). Every decision
//! the strip's hint, the detail's `INPUT` and `ALL MICS` tabs and the
//! warning make, pure and tested:
//!
//! - how far off a mic is and in which word (`Fit`, `away_text`), the
//!   verdict box (`verdict`), a service's chip (`service_chips`);
//! - the suggested trim from the last services (`suggested`): each
//!   service's level less the trim it was sung with is the mic itself, so
//!   a trim changed since does not spoil the older services
//!   (`trim_then` rewinds the kept changes where a day did not know it);
//! - the table of all mics (`all_mics`), and the strip's `advice`: by how
//!   much to turn the trim (#378) to the table's own suggestion (#369), from
//!   kept days that a page reads when `days_due` says so;
//! - when a trim may be turned ([`when`]: on a Thursday before the
//!   rehearsal) and what the warning says (`warning`).
//!
//! A service is a kept day with a verdict (`fohmixer_proto::trim::MicLine`);
//! a mic is told apart by its Live set and label, as the hub keeps it.

use fohmixer_proto::lufs::{HistoryDay, text as lufs_text};
use fohmixer_proto::trim::{
    MAX_TENTHS, MIN_TENTHS, MicLine, Part, STEP_TENTHS, TURN_DB, TrimChange, TrimDays, TrimDevice,
    TrimItem, text,
};

use crate::behave::lufs_history::{Service, day_chip_at, day_label, tick_label, utc_day};
use crate::net::api_message;

mod warn;
pub mod when;
pub use warn::*;

/// The services a suggestion is made from and `ALL MICS` shows.
pub const LAST: usize = 3;
/// The services a suggestion takes at least (#378): one evening, a sound
/// check among them, can lie dB beside the others.
const LEAST: usize = 2;
/// The minutes sung after which the kept days are read again.
const READ_AGAIN_MIN: u32 = 10;
/// The services `INPUT` shows a chip of; the rest behind `ALL ›`.
pub const CHIPS: usize = 5;
/// A dash: nothing is known.
pub const NONE: &str = "\u{2014}";

/// How a mic's level fits its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Low,
    High,
    Ok,
}

impl Fit {
    /// The fit of a mic `off` dB under its target: past [`TURN_DB`] it
    /// wants its trim turned.
    pub fn of(off: i8) -> Self {
        match off {
            o if o >= TURN_DB => Self::Low,
            o if o <= -TURN_DB => Self::High,
            _ => Self::Ok,
        }
    }

    /// The running verdict's: the hub's hint comes at 3 dB and lasts to 2.
    pub fn now(item: &TrimItem) -> Option<Self> {
        let off = item.off?;
        Some(match item.hint {
            Some(hint) if hint.is_negative() => Self::High,
            Some(_) => Self::Low,
            None => Self::of(off),
        })
    }

    /// Its `data-fit`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::High => "high",
            Self::Ok => "ok",
        }
    }

    /// Whether the trim wants turning.
    pub fn turn(self) -> bool {
        self != Self::Ok
    }
}

/// Whole dB with a sign: `+4`, `−3`, `0`.
fn signed(db: i16) -> String {
    let sign = match db {
        d if d > 0 => "+",
        d if d < 0 => "\u{2212}",
        _ => "",
    };
    format!("{sign}{}", db.unsigned_abs())
}

/// A service in `ALL MICS`: where the mic was against its target (`−4`:
/// 4 dB under it).
pub fn away_text(off: Option<i8>) -> String {
    off.map_or_else(|| NONE.to_string(), |off| signed(-i16::from(off)))
}

/// The verdict in words: `4 dB TOO LOW`, `OK`.
fn say(fit: Fit, off: i8) -> String {
    let db = off.unsigned_abs();
    match fit {
        Fit::Low => format!("{db} dB TOO LOW"),
        Fit::High => format!("{db} dB TOO HIGH"),
        Fit::Ok => "OK".to_string(),
    }
}

/// A service's result on its chip: `4 LOW`, `3 HIGH`, `OK`.
pub fn result_text(off: i8) -> String {
    let db = off.unsigned_abs();
    match Fit::of(off) {
        Fit::Low => format!("{db} LOW"),
        Fit::High => format!("{db} HIGH"),
        Fit::Ok => "OK".to_string(),
    }
}

/// A trim's text: `−4.0 dB`, a dash while unknown.
pub fn db_text(tenths: Option<i16>) -> String {
    tenths.map_or_else(|| NONE.to_string(), |t| format!("{} dB", text(t)))
}

/// `item`'s kept services, newest first.
pub fn services<'a>(lines: &'a [MicLine], item: &TrimItem) -> Vec<&'a MicLine> {
    lines
        .iter()
        .filter(|l| l.off.is_some())
        .filter(|l| l.instance == item.instance && l.label == item.label)
        .collect()
}

/// `item`'s trim changes, oldest first.
pub fn changes_of<'a>(
    changes: &'a [TrimChange],
    item: &'a TrimItem,
) -> impl Iterator<Item = &'a TrimChange> {
    changes
        .iter()
        .filter(|c| c.instance == item.instance && c.label == item.label)
}

/// What `INPUT`'s verdict box says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// Whose: `THIS SERVICE`, `SUN 20.12`.
    pub when: String,
    /// Its loudness, tenths.
    pub level: Option<i16>,
    pub fit: Option<Fit>,
    /// `4 dB TOO LOW`.
    pub say: String,
    /// `23 min sung · low at 3 services in a row`.
    pub note: String,
}

impl Verdict {
    /// Its number, a dash without one.
    pub fn number(&self) -> String {
        self.level.map_or_else(|| NONE.to_string(), lufs_text)
    }
}

/// The verdict box: the kept service of the UTC day `day` (a day's chip is
/// on), else the running service's once it has a verdict, else the last
/// kept one's; empty while the hub has not told of the mic.
pub fn verdict(item: Option<&TrimItem>, days: &TrimDays, day: Option<i64>, today: i64) -> Verdict {
    let Some(item) = item else {
        return Verdict {
            when: "THIS SERVICE".to_string(),
            level: None,
            fit: None,
            say: String::new(),
            note: String::new(),
        };
    };
    let kept = services(&days.lines, item);
    let of_day = |d: i64| kept.iter().position(|l| utc_day(l.first) == d);
    let at = match (day, item.off) {
        (Some(day), _) => of_day(day),
        (None, Some(_)) => return running(item, &kept, today),
        (None, None) => (!kept.is_empty()).then_some(0),
    };
    let Some(at) = at else {
        let (when, say, note) = match day {
            Some(day) => (
                day_label(day, today),
                "NO VERDICT",
                "under 2 min of singing with the band",
            ),
            None => (
                "THIS SERVICE".to_string(),
                "NO VERDICT YET",
                "needs 2 min of singing with the band",
            ),
        };
        return Verdict {
            when,
            level: None,
            fit: None,
            say: say.to_string(),
            note: note.to_string(),
        };
    };
    let line = kept[at];
    let off = line.off.unwrap_or_default();
    let fits = kept[at..]
        .iter()
        .filter_map(|l| of_input(l, &line.input)?.off)
        .map(Fit::of);
    let changed = changes_of(&days.changes, item).find(|c| c.ms > line.last);
    Verdict {
        when: day_label(utc_day(line.first), today),
        level: line.level,
        fit: Some(Fit::of(off)),
        say: say(Fit::of(off), off),
        note: note(
            line.secs / 60,
            changed.map_or_else(
                || row_text(fits),
                |c| {
                    let on = day_label(utc_day(c.ms), today);
                    Some(format!("trim changed since, {on}"))
                },
            ),
        ),
    }
}

/// The level the graph draws as `AVERAGE`: the verdict of the service it
/// shows (a picked day's, else the running one's; another day's never lies
/// over today's line).
pub fn average(item: &TrimItem, days: &TrimDays, day: Option<i64>) -> Option<i16> {
    let Some(day) = day else {
        return item.off.and(item.level);
    };
    services(&days.lines, item)
        .into_iter()
        .find(|l| utc_day(l.first) == day)?
        .level
}

/// Its label: `AVERAGE −29.3`.
pub fn average_text(level: i16) -> String {
    format!("AVERAGE {}", lufs_text(level))
}

/// The target in the verdict box: `−25`.
pub fn goal_number(goal: i8) -> String {
    tick_label(i32::from(goal) * 10)
}

/// The running service's verdict.
fn running(item: &TrimItem, kept: &[&MicLine], today: i64) -> Verdict {
    let fit = Fit::now(item);
    let earlier = kept
        .iter()
        .filter(|l| utc_day(l.first) != today)
        .filter_map(|l| of_input(l, &item.input)?.off)
        .map(Fit::of);
    Verdict {
        when: "THIS SERVICE".to_string(),
        level: item.level,
        fit,
        say: say(fit.unwrap_or(Fit::Ok), item.off.unwrap_or_default()),
        note: note(item.minutes, row_text(fit.into_iter().chain(earlier))),
    }
}

/// `23 min sung`, and what else there is to say.
fn note(minutes: u32, more: Option<String>) -> String {
    let sung = format!("{minutes} min sung");
    more.map_or(sung.clone(), |more| format!("{sung} \u{b7} {more}"))
}

/// `low at 3 services in a row`: the services with one microphone (newest
/// first) that missed the target the same way as the newest; none for one alone or a fit.
fn row_text(fits: impl Iterator<Item = Fit>) -> Option<String> {
    let mut fits = fits.peekable();
    let first = fits.peek().copied().filter(|f| f.turn())?;
    let n = fits.take_while(|f| *f == first).count();
    (n > 1).then(|| format!("{} at {n} services in a row", first.name()))
}

/// The gain a service was sung with: the kept one, else today's `now` with
/// every change after the service taken back; none while the hub told of a
/// change that `changes`, read before it, do not know: `now` has it already.
pub fn trim_then(line: &MicLine, item: &TrimItem, changes: &[TrimChange], now: i16) -> Option<i16> {
    if line.trim.is_some() {
        return line.trim;
    }
    let mut known = item.changed.is_none_or(|ms| ms <= line.last);
    let mut then = now;
    for change in changes_of(changes, item).filter(|c| c.ms > line.last) {
        known |= Some(change.ms) == item.changed;
        then -= change.new - change.old;
    }
    known.then_some(then)
}

/// Whether a page has to read the kept days (again), now that the hub's
/// list `now` follows `before`: a trim changed, a mic's day began or ended,
/// its verdict moved, or it was sung for [`READ_AGAIN_MIN`] minutes more
/// (the hub keeps the running day a while after its verdict).
pub fn days_due(before: &[TrimItem], now: &[TrimItem]) -> bool {
    let marks = |items: &[TrimItem]| -> Vec<_> {
        items
            .iter()
            .map(|i| (i.changed, i.first, i.off, i.minutes / READ_AGAIN_MIN))
            .collect()
    };
    marks(before) != marks(now)
}

/// What the last services say about a mic's trim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Suggested {
    /// The value for the mic's last trim, whole dB in the offered range.
    pub tenths: i16,
    /// Whether that is worth a turn ([`TURN_DB`] or more from now).
    pub turn: bool,
    /// By how much to turn it, whole dB; none where its range leaves no way
    /// to go there.
    pub by: Option<i16>,
    /// From how many services.
    pub services: usize,
    /// Whether one among them was left out, sung into another microphone.
    pub skipped: bool,
}

/// Whether these are one microphone (#374); one that is not known is taken
/// for the other.
fn same_input(a: &Option<String>, b: &Option<String>) -> bool {
    a.is_none() || b.is_none() || a == b
}

/// What a service says of the microphone `input`: its verdict, else its
/// newest one sung into that microphone; none without one.
fn of_input(line: &MicLine, input: &Option<String>) -> Option<MicLine> {
    let mut of = line.clone();
    if !same_input(&line.input, input) {
        let sung = |p: &&Part| p.off.is_some() && p.input == *input;
        let part = line.parts.iter().rev().find(sung)?;
        (of.last, of.level, of.trim) = (part.last, Some(part.level), part.trim);
        of.off = part.off;
    }
    Some(of)
}

/// The trim the last [`LAST`] services sung into the track's microphone ask
/// for, set at the mic's last trim device; none under [`LEAST`] services or
/// while a trim, now's or a service's, is unknown.
pub fn suggested(item: &TrimItem, days: &TrimDays) -> Option<Suggested> {
    let now = item.sum()?;
    let last = item.trims.last()?.tenths?;
    let goal = i32::from(item.goal) * 10;
    let kept = services(&days.lines, item);
    let wanted: Vec<i32> = kept
        .iter()
        .filter_map(|l| of_input(l, &item.input))
        .take(LAST)
        .map(|l| {
            let then = trim_then(&l, item, &days.changes, now)?;
            Some(i32::from(then) + goal - i32::from(l.level?))
        })
        .collect::<Option<_>>()?;
    let count = i32::try_from(wanted.len())
        .ok()
        .filter(|_| wanted.len() >= LEAST)?;
    let missing = f64::from(wanted.iter().sum::<i32>()) / f64::from(count) - f64::from(now);
    let tenths = whole(f64::from(last) + missing);
    let by = (f64::from(tenths - last) / 10.0).round();
    Some(Suggested {
        tenths,
        turn: worth(missing),
        by: (by * missing > 0.0).then_some(by as i16),
        services: wanted.len(),
        skipped: kept[..wanted.len()]
            .iter()
            .any(|l| of_input(l, &item.input).is_none()),
    })
}

/// Whether `missing` tenths are worth a turn: [`TURN_DB`] rounded dB.
fn worth(missing: f64) -> bool {
    (missing / 10.0).round().abs() >= f64::from(TURN_DB)
}

/// The nearest value a page may write.
pub fn whole(tenths: f64) -> i16 {
    let db = (tenths / f64::from(STEP_TENTHS)).round() as i16 * STEP_TENTHS;
    db.clamp(MIN_TENTHS, MAX_TENTHS)
}

/// The strip's advice: by how much to turn the mic's last trim, whole dB,
/// while the last services ask for a turn. Never the value to set (#378):
/// beside `TRIM` a signed number is read as a change, and `+13` at a trim of
/// +8 was. `ALL MICS` has the value, beside the trim as it stands.
pub fn advice(item: &TrimItem, days: &TrimDays) -> Option<String> {
    let by = suggested(item, days).filter(|s| s.turn)?.by?;
    Some(signed(by))
}

/// A mic's suggestion in `ALL MICS`: `→ 0.0`, `OK`, a dash.
pub fn suggested_text(s: Option<Suggested>) -> String {
    match s {
        Some(s) if s.turn => format!("\u{2192} {}", text(s.tenths)),
        Some(_) => "OK".to_string(),
        None => NONE.to_string(),
    }
}

/// The warning's suggestion: `0.0 dB`, `OK`, a dash.
pub fn suggestion_text(s: Option<Suggested>) -> String {
    match s {
        Some(s) if !s.turn => "OK".to_string(),
        s => db_text(s.map(|s| s.tenths)),
    }
}

/// `SET REOPENED: TRIM IS −4.0, WAS 0.0`: the opened set brought another
/// value than the last one known.
pub fn reopened(trims: &[TrimDevice]) -> Option<String> {
    trims.iter().find_map(|t| {
        let (now, was) = (t.tenths?, t.was?);
        Some(format!(
            "SET REOPENED: TRIM IS {}, WAS {}",
            text(now),
            text(was)
        ))
    })
}

/// After a page's change of today: the set is not saved by it. After a
/// second one nobody knows which trim the set holds.
pub fn save_note(trims: &[TrimDevice], today: i64) -> Option<String> {
    trims.iter().find_map(|t| {
        let unsaved = t.unsaved.filter(|u| utc_day(u.ms) == today)?;
        Some(match unsaved.old {
            Some(old) => format!("SAVE THE SET IN LIVE, ELSE {} COMES BACK", text(old)),
            None => "SAVE THE SET IN LIVE, ELSE AN OLDER TRIM CAN COME BACK".to_string(),
        })
    })
}

/// What there is to say about a mic's trims under its verdict: a reopened
/// set's other value, and a change the set is not saved with.
pub fn told_lines(trims: &[TrimDevice], today: i64) -> Vec<String> {
    [reopened(trims), save_note(trims, today)]
        .into_iter()
        .flatten()
        .collect()
}

/// The trims a page can write: those whose value is known.
pub fn writable(trims: &[TrimDevice]) -> bool {
    trims.iter().any(|t| t.tenths.is_some())
}

/// A chip under `INPUT`'s graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chip {
    /// What a tap shows.
    pub day: HistoryDay,
    pub label: String,
    /// It is the running day: a tap follows it live.
    pub today: bool,
    /// `4 LOW`, and whether it wants a turn.
    pub result: Option<(String, Fit)>,
}

/// The chips under `INPUT`'s graph, newest first: the mic's services, each
/// with its result, [`CHIPS`] of them; with `all` every day that still has
/// readings too. And whether `ALL ›` has more to show.
pub fn service_chips(
    kept: &[&MicLine],
    history: &[HistoryDay],
    all: bool,
    now: i64,
) -> (Vec<Chip>, bool) {
    let mut chips: Vec<Chip> = kept
        .iter()
        .map(|l| {
            let day = HistoryDay {
                first_ms: l.first,
                last_ms: l.last,
            };
            let result = l.off.map(|off| (result_text(off), Fit::of(off)));
            chip(day, now, result)
        })
        .collect();
    let have = |day: &HistoryDay| {
        kept.iter()
            .any(|l| utc_day(l.first) == utc_day(day.first_ms))
    };
    let mut plain: Vec<Chip> = history
        .iter()
        .filter(|d| !have(d))
        .map(|d| chip(*d, now, None))
        .collect();
    let more = !chips.is_empty() && (chips.len() > CHIPS || !plain.is_empty());
    if more && !all {
        chips.truncate(CHIPS);
        return (chips, true);
    }
    chips.append(&mut plain);
    chips.sort_by_key(|c| std::cmp::Reverse(c.day.first_ms));
    (chips, false)
}

fn chip(day: HistoryDay, now: i64, result: Option<(String, Fit)>) -> Chip {
    let (label, today) = day_chip_at(day, now);
    Chip {
        day,
        label,
        today,
        result,
    }
}

/// The service `SERVICE` shows: the running one from its first counted
/// second, else the last kept one, if there is one.
pub fn service(item: Option<&TrimItem>, days: &TrimDays) -> Option<Service> {
    let item = item?;
    if let Some(first) = item.first {
        return Some(Service::Since(first));
    }
    let last = services(&days.lines, item).first().copied()?;
    Some(Service::Past(HistoryDay {
        first_ms: last.first,
        last_ms: last.last,
    }))
}

/// One mic of `ALL MICS` (its list keeps a row while nothing in it
/// changed, so a finger on it keeps its press).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MicRow {
    pub instance: String,
    pub target: String,
    pub label: String,
    /// One cell per shown day: its text and whether it wants a turn.
    pub cells: Vec<(String, bool)>,
    /// `−4.0`; with two trims both, `−4.0 / 0.0`.
    pub trim: String,
    pub suggested: String,
    pub turn: bool,
    /// The set was reopened with another trim.
    pub told: Option<String>,
}

/// `ALL MICS`: the last [`LAST`] services' days, oldest first, and every
/// mic.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllMics {
    pub days: Vec<String>,
    pub rows: Vec<MicRow>,
}

/// The table of all `items`.
pub fn all_mics(items: &[TrimItem], days: &TrimDays, today: i64) -> AllMics {
    let mut shown: Vec<i64> = items
        .iter()
        .flat_map(|item| services(&days.lines, item))
        .map(|l| utc_day(l.first))
        .collect();
    shown.sort_unstable();
    shown.dedup();
    let shown = shown.split_off(shown.len().saturating_sub(LAST));
    let rows = items.iter().map(|item| {
        let kept = services(&days.lines, item);
        let off_at = |day: &i64| {
            let line = kept.iter().find(|l| utc_day(l.first) == *day);
            line.and_then(|l| l.off)
        };
        let cells = shown.iter().map(off_at);
        let suggested = suggested(item, days);
        MicRow {
            instance: item.instance.clone(),
            target: item.target.clone(),
            label: item.label.clone(),
            cells: cells
                .map(|off| (away_text(off), off.is_some_and(|o| Fit::of(o).turn())))
                .collect(),
            trim: trims_text(&item.trims),
            suggested: suggested_text(suggested),
            turn: suggested.is_some_and(|s| s.turn),
            told: reopened(&item.trims),
        }
    });
    AllMics {
        days: shown.iter().map(|d| day_label(*d, today)).collect(),
        rows: rows.collect(),
    }
}

/// A mic's trims in one cell; a dash without a known one.
fn trims_text(trims: &[TrimDevice]) -> String {
    let known: Vec<String> = trims
        .iter()
        .map(|t| t.tenths.map_or_else(|| NONE.to_string(), text))
        .collect();
    if known.is_empty() {
        return NONE.to_string();
    }
    known.join(" / ")
}

/// `ALL MICS`' foot: how many mics want a turn.
pub fn need_text(table: &AllMics) -> String {
    match table.rows.iter().filter(|r| r.turn).count() {
        0 => "No mic needs a change.".to_string(),
        1 => "1 mic needs a change. Tap a mic to open it.".to_string(),
        n => format!("{n} mics need a change. Tap a mic to open it."),
    }
}

/// `ALL MICS`' head: the targets the services are measured from.
pub fn goal_text(items: &[TrimItem]) -> String {
    let mut goals: Vec<i8> = items.iter().map(|i| i.goal).collect();
    goals.sort_unstable();
    goals.dedup();
    let named: Vec<String> = goals.iter().map(|g| signed(i16::from(*g))).collect();
    match named.is_empty() {
        true => "No mic has a target.".to_string(),
        false => format!(
            "dB from the target {}, average of each service",
            named.join(" / ")
        ),
    }
}

/// `GET /api/trim/days`: enough days for the chips and "in a row".
pub const DAYS_URL: &str = "/api/trim/days?days=30";

/// Its answer, or why not.
pub fn days_answer(status: u16, body: &str) -> Result<TrimDays, String> {
    match status {
        200 => serde_json::from_str(body).map_err(|e| format!("unreadable trim days: {e}")),
        other => Err(format!("HTTP {other}: {}", api_message(body))),
    }
}

/// How often a card that shows them reads the kept days again.
pub const DAYS_EVERY_MS: u64 = 60_000;

#[cfg(test)]
mod tests;
