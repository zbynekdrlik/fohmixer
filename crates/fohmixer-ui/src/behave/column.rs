//! The control column by use (#348, the owner's approved
//! `docs/mockups/column-use-v1.html`): what is touched at every service
//! stands in it, what runs by itself is a small row of marks, and what is
//! needed now and then lies behind MORE. Here: the place of each of the
//! rail's controls ([`rank`]) and when one from MORE stands in the column by
//! itself ([`stands`]), what is open over the column and when it closes
//! ([`Fold`]), the rows of the head's keys ([`whole_rows`]), what the key
//! MORE shows of the keys behind it ([`more_lit`], [`more_dot`]), and whether
//! a pick in the head changes anything (the recorder's `tab` event counts
//! every press, a touch being a use, and says `same` for one that changed
//! nothing, #212). The words of the marks: [`marks`]. Pure.

pub mod marks;

use fohmixer_proto::layout::Control;
use wstack_look::finger::{Down, Pointer};

use super::hold::guard_left;
use super::rail::stale_press;
use super::toggle::ToggleState;
use crate::store::Readiness;

/// The words of the head's keys beside the mixer pages' tabs. ABLESET and
/// DECK are short names of pages the hub titles itself (their tooltip): a
/// key is half a column wide.
pub const ABLESET: &str = "ABLESET";
pub const DECK: &str = "DECK";
pub const MORE: &str = "MORE";

/// The most characters of a mixer page's title that a half of the head holds
/// in the page tab's face.
const HALF_CHARS: usize = 4;

/// Whether a mixer page's `title` is too long for a half of the head.
pub fn is_wide(title: &str) -> bool {
    title.chars().count() > HALF_CHARS
}

/// Which of the head's keys take a whole row: a `wide` one, and one that
/// would stand alone in its row. The rest go two by two.
pub fn whole_rows(wide: &[bool]) -> Vec<bool> {
    let mut whole = wide.to_vec();
    let mut alone = None;
    for (at, wide) in wide.iter().enumerate() {
        match (wide, alone.take()) {
            (true, Some(before)) => whole[before] = true,
            (false, None) => alone = Some(at),
            (true, None) | (false, Some(_)) => {}
        }
    }
    if let Some(last) = alone {
        whole[last] = true;
    }
    whole
}

/// Where a control of the rail (the page's own, and the layout's global
/// ones) has its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rank {
    /// It runs by itself: a row of the marks, whose tap opens its button.
    Rule,
    /// Always in the column, under the marks.
    Column,
    /// Behind MORE, and in the column while it is on ([`stands`]).
    More,
}

/// The place of `control`. A fader or a readout is no key, and the stage
/// mics without their automatic mode are nobody's but the finger's: they stay.
pub fn rank(control: &Control) -> Rank {
    match control {
        Control::Stage { aut: true, .. } | Control::Reverb { .. } | Control::Autotune { .. } => {
            Rank::Rule
        }
        Control::Solo { .. } | Control::ParamToggle { .. } | Control::Alert { .. } => Rank::More,
        Control::Stage { aut: false, .. }
        | Control::Strip(_)
        | Control::ParamFader { .. }
        | Control::LufsReadout { .. } => Rank::Column,
    }
}

/// Whether a control from MORE stands in the column by itself: while it is
/// `on` (off again at one touch), and while its track is not in the set
/// (what is red stays seen).
pub fn stands(on: bool, ready: Readiness) -> bool {
    on || ready == Readiness::Unresolved
}

/// Whether `control`, a key over one flag of its track, is on: a solo that is
/// set, a TECHALERT whose track is not muted. An unknown flag is neither.
pub fn flag_on(control: &Control, flag: Option<bool>) -> bool {
    match control {
        Control::Solo { .. } => flag == Some(true),
        Control::Alert { .. } => flag == Some(false),
        _ => false,
    }
}

/// Whether a toggle over many targets is on, for some of them too.
pub fn toggle_on(state: ToggleState) -> bool {
    matches!(state, ToggleState::On | ToggleState::Mixed)
}

/// What is open over the column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Opened {
    #[default]
    Nothing,
    /// The rules' buttons, in the marks' place.
    Rules,
    /// MORE's keys, over the layouts and the rail.
    More,
}

/// How long the rules' buttons stay without a touch.
pub const RULES_STAY_MS: f64 = 5000.0;

/// How long MORE's keys stay without a touch.
pub const MORE_STAYS_MS: f64 = 15000.0;

impl Opened {
    /// The column's `data-opened`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::Rules => "rules",
            Self::More => "more",
        }
    }

    /// How long it stays open without a touch; none: nothing is open.
    fn stays(self) -> Option<f64> {
        match self {
            Self::Nothing => None,
            Self::Rules => Some(RULES_STAY_MS),
            Self::More => Some(MORE_STAYS_MS),
        }
    }
}

/// Where a finger came down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    /// In the rail: the marks or their buttons, and the keys under them,
    /// which move when the buttons close.
    Rail,
    /// Elsewhere in the column.
    Column,
    /// Off the column.
    Outside,
}

impl Spot {
    /// The spot of a down inside the rail or not, inside the column or not.
    pub fn of(in_rail: bool, in_column: bool) -> Spot {
        match (in_rail, in_column) {
            (true, _) => Spot::Rail,
            (false, true) => Spot::Column,
            (false, false) => Spot::Outside,
        }
    }
}

/// What is open over the column, and what decides when it closes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fold {
    opened: Opened,
    /// The last touch that counts (the page clock).
    touched: f64,
    /// The presses under way in the column, each with its pointer's type.
    presses: Vec<(i32, Option<Pointer>)>,
    /// When other keys last came under the finger that is down.
    turned: Option<f64>,
}

impl Fold {
    /// The marks were tapped at `now`: their buttons.
    pub fn open_rules(&mut self, now: f64) {
        self.opened = Opened::Rules;
        self.touched = now;
        self.turned = Some(now);
    }

    /// The key MORE was tapped at `now`: its keys, or away with them.
    pub fn tap_more(&mut self, now: f64) {
        self.opened = match self.opened {
            Opened::More => Opened::Nothing,
            Opened::Nothing | Opened::Rules => Opened::More,
        };
        self.touched = now;
    }

    /// A key of MORE's came to stand in the column at `now`, or left it: the
    /// keys after it moved under the finger. While MORE is open none moves.
    pub fn key_moved(&mut self, now: f64) {
        if self.opened != Opened::More {
            self.turned = Some(now);
        }
    }

    /// What was open is done with at `now`: a page was chosen, ARRANGE was
    /// turned, the phone's column closed, or a finger touched beside the
    /// rules (`down`). A page and a tap on MORE are choices of their own: a
    /// rule that another finger holds meanwhile goes on out of sight and acts
    /// as it would.
    pub fn close(&mut self, now: f64) {
        if self.opened != Opened::Nothing {
            self.opened = Opened::Nothing;
            self.turned = Some(now);
        }
    }

    /// A finger came down at `spot`. Off the rail it closes the rules'
    /// buttons, unless another finger holds one of them; elsewhere in the
    /// column it is a touch and a press under way. A press whose end never
    /// came is over at the next finger of its type. While the guard runs, a
    /// down that finds the column alone came through keys that take no touch
    /// yet (a double tap on the marks): it closes nothing.
    pub fn down(&mut self, by: Down, spot: Spot, now: f64) {
        self.presses
            .retain(|(id, kind)| stale_press(Some(*id), *kind, by).is_none());
        match (self.opened, spot) {
            (Opened::Nothing, _) | (Opened::More, Spot::Outside) => {}
            (Opened::Rules, Spot::Column) if self.guard(now).is_some() => {}
            (Opened::Rules, Spot::Column | Spot::Outside) => {
                if self.presses.is_empty() {
                    self.close(now);
                }
            }
            (Opened::Rules, Spot::Rail) | (Opened::More, Spot::Rail | Spot::Column) => {
                self.presses.push((by.id, by.kind));
                self.touched = now;
            }
        }
    }

    /// Pointer `id` lifted (or was cancelled) at `now`: its press ends, and
    /// what is open stays its whole time from here.
    pub fn up(&mut self, id: i32, now: f64) {
        let before = self.presses.len();
        self.presses.retain(|(pressing, _)| *pressing != id);
        if self.presses.len() != before {
            self.touched = now;
        }
    }

    /// The page went hidden: no press goes on.
    pub fn hidden(&mut self) {
        self.presses.clear();
    }

    /// What stands at `now`, after a touch or a timer: closes what no finger
    /// touched for its time. While a press goes on, or something it opened is
    /// `held` (AUTOTUNE's panel), nothing closes.
    pub fn settle(&mut self, now: f64, held: bool) -> Settled {
        let stays = self.open_for(now, held);
        let guard = self.guard(now);
        Settled {
            opened: self.opened,
            guarded: guard.is_some(),
            again: stays.into_iter().chain(guard).reduce(f64::min),
        }
    }

    /// How long what is open still stays at `now` (ms); none: nothing is
    /// open, or its time was over and it closed.
    fn open_for(&mut self, now: f64, held: bool) -> Option<f64> {
        let stays = self.opened.stays()?;
        if held || !self.presses.is_empty() {
            self.touched = now;
        }
        let left = stays - (now - self.touched);
        if is_over(left) {
            self.close(now);
            return None;
        }
        Some(left)
    }

    /// How long the column's keys still take no touch at `now` (ms): other
    /// keys came under the finger, and the second tap of a double tap would
    /// land on one of them.
    fn guard(&self, now: f64) -> Option<f64> {
        let left = guard_left(self.turned?, now);
        (!is_over(left)).then_some(left)
    }
}

/// How the column stands ([`Fold::settle`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settled {
    pub opened: Opened,
    /// Its keys take no touch yet.
    pub guarded: bool,
    /// When to look again (ms from now); none: nothing changes by itself.
    pub again: Option<f64>,
}

/// Whether no time is `left`.
fn is_over(left: f64) -> bool {
    left <= 0.0
}

/// Whether the key MORE is lit: its keys are open, or a page chosen there is
/// shown (`behind`).
pub fn more_lit(opened: Opened, behind: bool) -> bool {
    behind || opened == Opened::More
}

/// The dot on the key MORE, for the pages behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoreDot {
    None,
    /// Red: a page is away.
    Away,
    /// Green: a page goes on out of sight (its audio with it).
    Alive,
}

impl MoreDot {
    /// Its `data-dot`; none: no dot.
    pub fn name(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Away => Some("away"),
            Self::Alive => Some("alive"),
        }
    }
}

/// The dot of MORE while Presenter is `away` and iemmixer's frame is `alive`
/// behind another page: the red one is told first.
pub fn more_dot(away: bool, alive: bool) -> MoreDot {
    match (away, alive) {
        (true, _) => MoreDot::Away,
        (false, true) => MoreDot::Alive,
        (false, false) => MoreDot::None,
    }
}

/// Whether a page tab's pick changes nothing: its page (`picked`, the
/// layout's page index) is the one shown (`shown`) and no extra tab lies
/// over the page (`extra_open`; a pick that closes one changes what shows).
/// It is about the page shown, not the phone's ☰ column, which every page
/// tab's pick closes too.
pub fn page_pick_same(shown: Option<usize>, extra_open: bool, picked: usize) -> bool {
    !extra_open && shown == Some(picked)
}

/// Whether a layout tab's pick changes nothing: its sector shows that
/// layout (`shown`, the sector's shown layout id) already.
pub fn layout_pick_same(shown: Option<&str>, picked: &str) -> bool {
    shown == Some(picked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn control(value: serde_json::Value) -> Control {
        serde_json::from_value(value).expect("a control")
    }

    fn binding() -> serde_json::Value {
        json!({"instance": "band", "anchor": {"kind": "track", "name": "T"}})
    }

    #[test]
    fn the_rules_are_marks_keys_lie_behind_more_and_the_rest_stays() {
        let targets = json!([{"binding": binding(), "prop": "mute", "on": false, "off": true}]);
        for (value, place) in [
            (
                json!({"kind": "stage", "binding": binding(), "aut": true}),
                Rank::Rule,
            ),
            (json!({"kind": "reverb"}), Rank::Rule),
            (json!({"kind": "autotune"}), Rank::Rule),
            (json!({"kind": "stage", "binding": binding()}), Rank::Column),
            (json!({"kind": "solo", "binding": binding()}), Rank::More),
            (
                json!({"kind": "param_toggle", "label": "TALKBACK", "press": "toggle", "targets": targets}),
                Rank::More,
            ),
            (
                json!({"kind": "alert", "binding": binding(), "period_ms": 500}),
                Rank::More,
            ),
            (
                json!({"kind": "param_fader", "label": "F", "targets": targets}),
                Rank::Column,
            ),
            (
                json!({"kind": "strip", "binding": binding(), "strip_kind": "standard"}),
                Rank::Column,
            ),
        ] {
            assert_eq!(rank(&control(value.clone())), place, "{value}");
        }
    }

    #[test]
    fn a_control_from_more_stands_in_the_column_while_it_is_on_or_broken() {
        assert!(!stands(false, Readiness::Ready));
        assert!(!stands(false, Readiness::Waiting));
        assert!(stands(false, Readiness::Unresolved));
        assert!(stands(true, Readiness::Ready));
        assert!(stands(true, Readiness::Waiting));
    }

    #[test]
    fn a_solo_is_on_while_set_and_techalert_while_its_track_is_heard() {
        let solo = control(json!({"kind": "solo", "binding": binding()}));
        let alert = control(json!({"kind": "alert", "binding": binding(), "period_ms": 500}));
        let reverb = control(json!({"kind": "reverb"}));
        for (control, on, off) in [(&solo, true, false), (&alert, false, true)] {
            assert!(flag_on(control, Some(on)));
            assert!(!flag_on(control, Some(off)));
            assert!(!flag_on(control, None));
        }
        assert!(!flag_on(&reverb, Some(true)));
        assert!(!flag_on(&reverb, Some(false)));
    }

    #[test]
    fn a_toggle_is_on_for_some_of_its_targets_too() {
        assert!(toggle_on(ToggleState::On));
        assert!(toggle_on(ToggleState::Mixed));
        assert!(!toggle_on(ToggleState::Off));
        assert!(!toggle_on(ToggleState::Unknown));
    }

    #[test]
    fn the_heads_keys_go_two_by_two_and_a_long_or_lone_one_takes_a_row() {
        assert!(!is_wide("FOH"));
        assert!(!is_wide("CUES"));
        assert!(is_wide("TALKS"));
        assert!(!is_wide("ŽĽŤČ"), "characters, not bytes");
        // FOH, ABLESET, DECK, MORE.
        assert_eq!(whole_rows(&[false; 4]), vec![false; 4]);
        // A hub without AbleSet: MORE ends alone.
        assert_eq!(whole_rows(&[false; 3]), vec![false, false, true]);
        assert_eq!(whole_rows(&[false; 1]), vec![true]);
        assert_eq!(whole_rows(&[]), Vec::<bool>::new());
        // A long title leaves the key before it alone.
        assert_eq!(whole_rows(&[true, false, false]), vec![true, false, false]);
        assert_eq!(
            whole_rows(&[false, true, false, false, false]),
            vec![true, true, false, false, true]
        );
        assert_eq!(
            whole_rows(&[false, false, true, true]),
            vec![false, false, true, true]
        );
    }

    #[test]
    fn a_down_is_in_the_rail_elsewhere_in_the_column_or_off_it() {
        assert_eq!(Spot::of(true, true), Spot::Rail);
        assert_eq!(Spot::of(false, true), Spot::Column);
        assert_eq!(Spot::of(false, false), Spot::Outside);
    }

    fn finger(id: i32) -> Down {
        Down {
            id,
            kind: Some(Pointer::Touch),
            primary: true,
        }
    }

    fn second_finger(id: i32) -> Down {
        Down {
            id,
            kind: Some(Pointer::Touch),
            primary: false,
        }
    }

    /// The rules open at `at`, the guard of the opening over.
    fn rules_open(at: f64) -> Fold {
        let mut fold = Fold::default();
        fold.open_rules(at);
        fold.turned = None;
        fold
    }

    fn more_open(at: f64) -> Fold {
        let mut fold = Fold::default();
        fold.tap_more(at);
        fold
    }

    /// Open, its next look in `again` ms.
    fn open(opened: Opened, again: f64) -> Settled {
        Settled {
            opened,
            guarded: false,
            again: Some(again),
        }
    }

    /// Closed by its time: the keys under it are guarded.
    const OVER: Settled = Settled {
        opened: Opened::Nothing,
        guarded: true,
        again: Some(400.0),
    };

    #[test]
    fn a_tap_opens_and_names_what_is_open() {
        let mut fold = Fold::default();
        let nothing = Settled {
            opened: Opened::Nothing,
            guarded: false,
            again: None,
        };
        assert_eq!(fold.settle(0.0, false), nothing);
        assert_eq!(fold.settle(0.0, true), nothing);
        fold.open_rules(10.0);
        assert_eq!(fold.opened, Opened::Rules);
        fold.tap_more(20.0);
        assert_eq!(fold.opened, Opened::More, "in the rules' place");
        fold.tap_more(30.0);
        assert_eq!(fold.opened, Opened::Nothing);
        assert_eq!(
            [Opened::Nothing, Opened::Rules, Opened::More].map(Opened::name),
            ["nothing", "rules", "more"]
        );
    }

    #[test]
    fn the_rules_close_five_seconds_after_the_last_touch() {
        let mut fold = rules_open(1000.0);
        assert_eq!(fold.settle(1000.0, false), open(Opened::Rules, 5000.0));
        assert_eq!(fold.settle(5999.0, false), open(Opened::Rules, 1.0));
        assert_eq!(fold.settle(6000.0, false), OVER);
    }

    #[test]
    fn more_closes_fifteen_seconds_after_the_last_touch() {
        let mut fold = more_open(1000.0);
        assert_eq!(fold.settle(1000.0, false), open(Opened::More, 15000.0));
        assert_eq!(fold.settle(15999.0, false), open(Opened::More, 1.0));
        assert_eq!(fold.settle(16000.0, false), OVER);
    }

    #[test]
    fn a_press_under_way_is_never_cut_off() {
        for (mut fold, what, stays) in [
            (rules_open(0.0), Opened::Rules, 5000.0),
            (more_open(0.0), Opened::More, 15000.0),
        ] {
            fold.down(finger(3), Spot::Rail, stays - 1.0);
            // Due by now, the finger still down: the whole time from here.
            assert_eq!(fold.settle(stays, false), open(what, stays));
            assert_eq!(fold.settle(stays * 3.0, false), open(what, stays));
            // And from the lift.
            fold.up(3, stays * 3.0 + 500.0);
            assert_eq!(fold.settle(stays * 4.0, false), open(what, 500.0));
            assert_eq!(fold.settle(stays * 4.0 + 500.0, false), OVER);
        }
    }

    #[test]
    fn a_tap_off_the_rail_closes_the_rules_and_leaves_more() {
        for spot in [Spot::Column, Spot::Outside] {
            let mut fold = rules_open(0.0);
            fold.down(finger(1), spot, 100.0);
            assert_eq!(fold.opened, Opened::Nothing, "{spot:?}");
            // The keys that came back under the finger take no second tap.
            assert_eq!(fold.settle(200.0, false).again, Some(300.0), "{spot:?}");
            assert!(fold.settle(200.0, false).guarded, "{spot:?}");
            // No press of the column's: MORE opened next closes in its time.
            fold.tap_more(200.0);
            assert_eq!(fold.settle(15200.0, false), OVER, "{spot:?}");
        }
        let mut fold = rules_open(0.0);
        fold.down(finger(1), Spot::Rail, 100.0);
        assert_eq!(fold.opened, Opened::Rules);
        for spot in [Spot::Rail, Spot::Column, Spot::Outside] {
            let mut fold = more_open(0.0);
            fold.down(finger(1), spot, 100.0);
            assert_eq!(fold.opened, Opened::More, "{spot:?}");
        }
    }

    #[test]
    fn the_second_tap_of_a_double_tap_on_the_marks_closes_nothing() {
        for (spot, at, opened) in [
            (Spot::Column, 100.0, Opened::Rules),
            (Spot::Column, 399.0, Opened::Rules),
            (Spot::Column, 400.0, Opened::Nothing),
            (Spot::Outside, 100.0, Opened::Nothing),
        ] {
            let mut fold = Fold::default();
            fold.open_rules(0.0);
            fold.down(finger(1), spot, at);
            assert_eq!(fold.opened, opened, "{spot:?} at {at}");
        }
    }

    #[test]
    fn a_fader_moved_with_the_other_hand_closes_no_held_rule() {
        let mut fold = rules_open(0.0);
        fold.down(finger(1), Spot::Rail, 100.0);
        fold.down(second_finger(2), Spot::Outside, 200.0);
        assert_eq!(fold.opened, Opened::Rules);
        fold.up(1, 1200.0);
        fold.down(second_finger(4), Spot::Outside, 1300.0);
        assert_eq!(fold.opened, Opened::Nothing, "nobody holds a rule now");
    }

    #[test]
    fn a_touch_off_the_column_is_none_of_mores() {
        let mut fold = more_open(0.0);
        fold.down(finger(1), Spot::Outside, 14000.0);
        fold.up(1, 14500.0);
        assert_eq!(fold.settle(15000.0, false), OVER);
        // One in the head or among its keys is.
        for spot in [Spot::Rail, Spot::Column] {
            let mut fold = more_open(0.0);
            fold.down(finger(1), spot, 14000.0);
            fold.up(1, 14500.0);
            assert_eq!(
                fold.settle(15000.0, false),
                open(Opened::More, 14500.0),
                "{spot:?}"
            );
        }
    }

    #[test]
    fn every_press_must_end_before_it_closes_and_a_lost_one_ends_at_the_next() {
        let mut fold = rules_open(0.0);
        fold.down(finger(1), Spot::Rail, 100.0);
        fold.down(second_finger(2), Spot::Rail, 200.0);
        fold.up(1, 300.0);
        assert_eq!(
            fold.settle(9000.0, false),
            open(Opened::Rules, 5000.0),
            "finger 2 is down"
        );
        // Its end never comes; the next first finger says so, anywhere.
        fold.down(finger(3), Spot::Rail, 9100.0);
        fold.up(3, 9200.0);
        assert_eq!(fold.settle(14200.0, false), OVER);
        let mut fold = rules_open(0.0);
        fold.down(finger(1), Spot::Rail, 100.0);
        fold.down(finger(2), Spot::Outside, 200.0);
        assert_eq!(fold.opened, Opened::Nothing, "finger 1 is gone");
        // A pointer the column does not know lifts: no touch.
        let mut fold = rules_open(0.0);
        fold.up(9, 4000.0);
        assert_eq!(fold.settle(5000.0, false), OVER);
    }

    #[test]
    fn a_hidden_page_has_no_press_under_way() {
        let mut fold = rules_open(0.0);
        fold.down(finger(1), Spot::Rail, 100.0);
        fold.hidden();
        assert_eq!(fold.settle(5100.0, false), OVER);
    }

    #[test]
    fn what_a_rule_opened_holds_the_rules_open() {
        let mut fold = rules_open(0.0);
        assert_eq!(fold.settle(5000.0, true), open(Opened::Rules, 5000.0));
        assert_eq!(fold.settle(9999.0, false), open(Opened::Rules, 1.0));
        assert_eq!(fold.settle(10000.0, false), OVER);
    }

    #[test]
    fn keys_that_came_under_a_finger_take_no_touch_for_a_moment() {
        let mut fold = Fold::default();
        fold.open_rules(1000.0);
        let guarded = |again| Settled {
            opened: Opened::Rules,
            guarded: true,
            again: Some(again),
        };
        assert_eq!(fold.settle(1000.0, false), guarded(400.0));
        assert_eq!(fold.settle(1399.0, false), guarded(1.0));
        assert_eq!(fold.settle(1400.0, false), open(Opened::Rules, 4600.0));
        // MORE's own key is in the head: nothing comes under the finger.
        let mut fold = more_open(1000.0);
        assert!(!fold.settle(1000.0, false).guarded);
        // A key behind it is chosen: the layouts come back under it.
        fold.close(2000.0);
        assert_eq!(
            fold.settle(2100.0, false),
            Settled {
                opened: Opened::Nothing,
                guarded: true,
                again: Some(300.0)
            }
        );
        // Nothing was open: nothing turned.
        let mut fold = Fold::default();
        fold.close(2000.0);
        assert!(!fold.settle(2000.0, false).guarded);
    }

    #[test]
    fn a_key_that_comes_or_goes_by_itself_guards_what_it_moved() {
        for (mut fold, opened) in [
            (Fold::default(), Opened::Nothing),
            (rules_open(0.0), Opened::Rules),
        ] {
            fold.key_moved(1000.0);
            let after = fold.settle(1100.0, false);
            assert!(after.guarded, "{opened:?}");
            assert_eq!((after.opened, after.again), (opened, Some(300.0)));
            assert!(!fold.settle(1400.0, false).guarded, "{opened:?}");
        }
        // Behind MORE no key moves, and TALKBACK's double tap goes on.
        let mut fold = more_open(0.0);
        fold.key_moved(1000.0);
        assert!(!fold.settle(1100.0, false).guarded);
    }

    #[test]
    fn more_is_lit_while_it_is_open_or_a_page_behind_it_is_shown() {
        assert!(!more_lit(Opened::Nothing, false));
        assert!(!more_lit(Opened::Rules, false));
        assert!(more_lit(Opened::More, false));
        assert!(more_lit(Opened::Nothing, true));
        assert!(more_lit(Opened::More, true));
    }

    #[test]
    fn mores_dot_tells_the_page_that_is_away_before_the_one_that_goes_on() {
        assert_eq!(more_dot(false, false).name(), None);
        assert_eq!(more_dot(true, false).name(), Some("away"));
        assert_eq!(more_dot(true, true).name(), Some("away"));
        assert_eq!(more_dot(false, true).name(), Some("alive"));
    }

    #[test]
    fn a_page_tabs_pick_is_the_same_only_on_the_page_shown_with_no_extra_tab() {
        assert!(page_pick_same(Some(1), false, 1));
        assert!(!page_pick_same(Some(0), false, 1));
        // A pick that closes STREAM DECK (or any extra tab) shows the page.
        assert!(!page_pick_same(Some(1), true, 1));
        assert!(!page_pick_same(Some(0), true, 1));
        // Nothing shown yet (a disposed selection): no pick is the same.
        assert!(!page_pick_same(None, false, 1));
    }

    #[test]
    fn a_layout_tabs_pick_is_the_same_only_on_the_layout_shown() {
        assert!(layout_pick_same(Some("lu-2"), "lu-2"));
        assert!(!layout_pick_same(Some("lu-1"), "lu-2"));
        assert!(!layout_pick_same(None, "lu-2"));
    }
}
