//! What the surface subscribes (spec §2.5, S4 design note §4–§5; schema 2,
//! #21): each control's Live properties through the general binding form,
//! and the set of the controls on screen: the page's rail and rows with the
//! selected sub-page, and the global controls, with an open channel
//! detail's strip and its pan (#71). Switching a page changes the set, and
//! the store subscribes the difference, so hidden pages hold no Live
//! listeners.

use std::collections::BTreeMap;
use std::mem::discriminant;

use fohmixer_proto::client::{METER_PROPS, REC_INSTANCE, hub_key, set_key};
use fohmixer_proto::layout::{
    Anchor, Binding, Control, Layout, MeterSource, Page, ParamTarget, Section, Strip, StripMark,
};
use fohmixer_proto::markers::has_placeholder_label;

pub mod channels;
pub mod detail_layouts;
pub mod sectors;

/// One subscription: an instance, a LOM target, a property and whether
/// Live's display string comes with the value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SubSpec {
    pub instance: String,
    pub target: String,
    pub prop: String,
    pub display: bool,
}

impl SubSpec {
    pub fn new(instance: &str, target: String, prop: &str, display: bool) -> Self {
        Self {
            instance: instance.to_string(),
            target,
            prop: prop.to_string(),
            display,
        }
    }

    /// The hub's key of this subscription (the `sub` of its values).
    pub fn key(&self) -> String {
        hub_key(&self.instance, &self.target, &self.prop, self.display)
    }
}

/// The LOM target of `binding` followed by `suffix` (a path relative to it,
/// may be empty); `None` when the binding's path does not parse.
pub fn target_of(binding: &Binding, suffix: &str) -> Option<String> {
    let base = binding.target().ok()?;
    Some(if suffix.is_empty() {
        base
    } else {
        format!("{base} {suffix}")
    })
}

/// `prop` of `binding`'s target followed by `suffix`.
fn spec(binding: &Binding, suffix: &str, prop: &str, display: bool) -> Option<SubSpec> {
    target_of(binding, suffix).map(|t| SubSpec::new(&binding.instance, t, prop, display))
}

/// A strip's subscriptions, by part.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StripSubs {
    /// The volume with its display string (the fader and the dB text).
    pub volume: Option<SubSpec>,
    pub pan: Option<SubSpec>,
    pub mute: Option<SubSpec>,
    /// One meter bar (`level`) or two (`lr`).
    pub meters: Vec<SubSpec>,
    /// The linked mute's other tracks' mutes (#127), in the strip's order:
    /// its mute reads and writes them with its own.
    pub linked: Vec<SubSpec>,
    /// A fader link's partners' volumes (#130, D18): a leader's fader
    /// writes them with its own by the same dB while its link is on; each
    /// with the display string (the partner strip's own key).
    pub fader_partners: Vec<SubSpec>,
    /// The `Amount` of dfb's module on a microphone's track (#364): its key
    /// shows by it whether the module is on, and writes it.
    pub dfb: Option<SubSpec>,
}

impl StripSubs {
    /// Every subscription of the strip.
    pub fn all(&self) -> Vec<SubSpec> {
        let mut out: Vec<SubSpec> = [&self.volume, &self.pan, &self.mute]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        out.extend(self.meters.iter().cloned());
        out.extend(self.linked.iter().cloned());
        out.extend(self.fader_partners.iter().cloned());
        out.extend(self.dfb.iter().cloned());
        out
    }

    /// What a strip on the page subscribes (#71): every part but the pan,
    /// which left the strip for the channel detail; the hub follows fewer
    /// listeners.
    pub fn shown(&self) -> Vec<SubSpec> {
        let mut out: Vec<SubSpec> = [&self.volume, &self.mute]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        out.extend(self.meters.iter().cloned());
        out.extend(self.linked.iter().cloned());
        out.extend(self.fader_partners.iter().cloned());
        out.extend(self.dfb.iter().cloned());
        out
    }
}

/// The meter properties of a meter source (spec X2), from the proto's one
/// list (the hub paces them, #51).
pub fn meter_props(source: MeterSource) -> &'static [&'static str] {
    let props: &'static [&'static str] = &METER_PROPS;
    match source {
        MeterSource::Level => &props[..1],
        MeterSource::Lr => &props[1..],
    }
}

/// The subscriptions of a strip, by part (schema 2): the strip on the page
/// subscribes [`StripSubs::shown`], its channel detail [`detail_subs`].
pub fn strip_subs(strip: &Strip, source: MeterSource) -> StripSubs {
    let b = &strip.binding;
    StripSubs {
        volume: spec(b, "mixer_device volume", "value", true),
        pan: spec(b, "mixer_device panning", "value", false),
        mute: spec(b, "", "mute", false),
        meters: meter_props(source)
            .iter()
            .filter_map(|prop| spec(b, "", prop, false))
            .collect(),
        linked: strip.mute_links.iter().filter_map(mute_sub).collect(),
        fader_partners: strip
            .fader_link
            .iter()
            .flat_map(|l| &l.partners)
            .filter_map(|p| spec(&p.binding, "mixer_device volume", "value", true))
            .collect(),
        dfb: strip
            .dfb_amount()
            .and_then(|b| spec(&b, "", "value", false)),
    }
}

/// The subscriptions of a strip's channel detail (#71, F27): every part of
/// the strip, its pan with Live's display string.
pub fn detail_subs(strip: &Strip, source: MeterSource) -> StripSubs {
    let mut subs = strip_subs(strip, source);
    if let Some(pan) = subs.pan.as_mut() {
        pan.display = true;
    }
    subs
}

/// Whether a layout's `strip` is the strip an open detail holds (`held`,
/// #71). A marker strip (a label on an index anchor, #68: bound by the
/// index of the track its marker sits on) is its marker: the same
/// instance, the same kind of anchor (a track or a return) and the same
/// label, wherever the track order put it, never another marker at its old
/// index. Any other strip, a labelled one bound by name too, is its
/// binding; so is a strip that shows a placeholder (`#<index + 1>`, a Tuner
/// without a label) on either side: a real label `"#3"` is never the
/// placeholder `#3` of another track.
fn same_strip(strip: &Strip, held: &Strip) -> bool {
    if has_placeholder_label(held) || has_placeholder_label(strip) {
        return strip.binding == held.binding;
    }
    match (&held.label, &held.binding.anchor) {
        (Some(label), Anchor::TrackAt { .. } | Anchor::ReturnAt { .. }) => {
            strip.label.as_ref() == Some(label)
                && strip.binding.instance == held.binding.instance
                && discriminant(&strip.binding.anchor) == discriminant(&held.binding.anchor)
        }
        _ => strip.binding == held.binding,
    }
}

/// Whether `layout` holds the strip an open detail holds only in conflict
/// (#68): a strip that is the held one, marked `Conflict`.
fn in_conflict(layout: &Layout, held: &Strip) -> bool {
    layout.controls().into_iter().any(|control| {
        matches!(control, Control::Strip(strip)
            if same_strip(strip, held) && strip.mark == Some(StripMark::Conflict))
    })
}

/// The strip an open detail shows in `layout` (#71): the layout's strip
/// that is the held one (`same_strip`: a marker strip follows its marker),
/// with its binding, label, guard and mark as the layout has them now; none
/// when the layout has no such strip, or only in conflict (#68: a conflict
/// disables the strip, so its detail closes).
pub fn detail_strip(layout: &Layout, held: &Strip) -> Option<Strip> {
    layout
        .controls()
        .into_iter()
        .find_map(|control| match control {
            Control::Strip(strip)
                if same_strip(strip, held) && strip.mark != Some(StripMark::Conflict) =>
            {
                Some((**strip).clone())
            }
            _ => None,
        })
}

/// What an open detail's held strip becomes in a layout (#71).
#[derive(Debug, Clone, PartialEq)]
pub enum DetailChange {
    /// The layout's strip it resolves to (a marker moved to another index,
    /// its label, guard or mark changed): written back, so the wanted set
    /// subscribes the keys the detail's slots read.
    /// Boxed: a strip is large beside a close's reason (#225 grew it).
    Follow(Box<Strip>),
    /// It closes, and why (the flight recorder's `close`): `layout` (the
    /// layout has no such strip), `placeholder` (a placeholder-labelled
    /// marker carried into a new layout) or `conflict` (the layout holds it
    /// only in conflict).
    Close(&'static str),
}

/// What an open detail's held strip (`held`) becomes in `layout` (#71):
/// nothing while it stays as it is; else [`DetailChange`]. `carried`: the
/// strip was held when this layout came (a detail carried over from the
/// previous one); a carried marker strip that shows its placeholder label
/// (`markers::has_placeholder_label`: no identity to follow) closes. A
/// detail opened within a layout is never carried.
pub fn detail_update(layout: &Layout, held: Option<&Strip>, carried: bool) -> Option<DetailChange> {
    let held = held?;
    if carried && has_placeholder_label(held) {
        return Some(DetailChange::Close(CLOSE_PLACEHOLDER));
    }
    match detail_strip(layout, held) {
        Some(found) if found == *held => None,
        Some(found) => Some(DetailChange::Follow(Box::new(found))),
        None if in_conflict(layout, held) => Some(DetailChange::Close(CLOSE_CONFLICT)),
        None => Some(DetailChange::Close(CLOSE_LAYOUT)),
    }
}

/// Why a detail closed (the flight recorder's `close`, #71): its exit, a
/// new layout without its strip, a placeholder-labelled marker carried into
/// a new layout, its strip in conflict.
pub const CLOSE_EXIT: &str = "exit";
pub const CLOSE_LAYOUT: &str = "layout";
pub const CLOSE_CONFLICT: &str = "conflict";
pub const CLOSE_PLACEHOLDER: &str = "placeholder";

/// The keys a channel detail's events name (#71, the flight recorder): its
/// strip's volume and mute write keys, as those controls name theirs.
pub fn detail_keys(strip: &Strip) -> Vec<String> {
    let subs = strip_subs(strip, MeterSource::Level);
    [subs.volume, subs.mute]
        .iter()
        .flatten()
        .map(|s| set_key(&s.instance, &s.target, &s.prop))
        .collect()
}

/// The title of a group that holds a strip bound as `binding` (the
/// detail's bar, #71): the first titled one in the layout's order.
pub fn group_title(layout: &Layout, binding: &Binding) -> Option<String> {
    layout
        .pages
        .iter()
        .flat_map(|page| page.rows.iter())
        .flat_map(|row| row.sections.iter())
        .flat_map(Section::groups)
        .filter(|group| {
            group
                .controls
                .iter()
                .any(|c| matches!(c, Control::Strip(s) if s.binding == *binding))
        })
        .find_map(|group| group.title.clone())
}

/// The subscription of a solo button: its group track's solo.
pub fn solo_sub(binding: &Binding) -> Option<SubSpec> {
    spec(binding, "", "solo", false)
}

/// The subscription of the stage-mic button and TechAlert: the track's
/// mute.
pub fn mute_sub(binding: &Binding) -> Option<SubSpec> {
    spec(binding, "", "mute", false)
}

/// The transport of an instance (#104, D18): the merged STAGE button's
/// second line follows it.
pub fn transport_sub(instance: &str) -> SubSpec {
    SubSpec::new(instance, "live_set".into(), "is_playing", false)
}

/// Live's record button (#172): what the foot's REC key writes.
pub fn record_spec() -> SubSpec {
    SubSpec::new(REC_INSTANCE, "live_set".into(), "record_mode", false)
}

/// A strip's track's `arm` (#172): what its ARM key writes.
pub fn arm_spec(binding: &Binding) -> Option<SubSpec> {
    spec(binding, "", "arm", false)
}

/// The subscriptions of a former MIDI control's targets, in target order
/// (`None` where a path does not parse); a fader's first target brings
/// Live's display string.
pub fn param_subs(targets: &[ParamTarget], fader: bool) -> Vec<Option<SubSpec>> {
    targets
        .iter()
        .enumerate()
        .map(|(i, t)| spec(&t.binding, "", &t.prop, fader && i == 0))
        .collect()
}

/// The subscriptions of one control: what its component subscribes (both
/// use the functions above, so the two cannot drift apart).
pub fn control_subs(control: &Control, source: MeterSource) -> Vec<SubSpec> {
    match control {
        Control::Strip(strip) => strip_subs(strip, source).shown(),
        Control::Solo { binding, .. } => solo_sub(binding).into_iter().collect(),
        Control::Stage { binding, aut, .. } => {
            let mut subs: Vec<SubSpec> = mute_sub(binding).into_iter().collect();
            if *aut {
                subs.push(transport_sub(&binding.instance));
            }
            subs
        }
        Control::Alert { binding, .. } => mute_sub(binding).into_iter().collect(),
        Control::ParamToggle { targets, .. } => {
            param_subs(targets, false).into_iter().flatten().collect()
        }
        Control::ParamFader { targets, .. } => {
            param_subs(targets, true).into_iter().flatten().collect()
        }
        // REVERB (#130): its state is the hub's `reverb` message, no sub.
        Control::Reverb { .. } => Vec::new(),
        // AUTOTUNE (#104): its state is the hub's `autotune` message, no sub.
        Control::Autotune { .. } => Vec::new(),
        // A loudness readout (#184): the hub's `lufs` message, no sub.
        Control::LufsReadout { .. } => Vec::new(),
    }
}

/// The controls on screen for a selection `path` (from [`selected_path`]:
/// the page, then its pager's sub-page): the page's rail, its rows with the
/// selected sub-page and the pinned controls of the pager's other sub-pages
/// (#63: they never leave the screen), then the global controls.
pub fn visible_controls<'a>(layout: &'a Layout, path: &[usize]) -> Vec<&'a Control> {
    let mut out: Vec<&Control> = Vec::new();
    if let Some(page) = path.first().and_then(|i| layout.pages.get(*i)) {
        out.extend(page.rail.iter());
        let sub = path.get(1).copied();
        for section in page.rows.iter().flat_map(|row| &row.sections) {
            match section {
                Section::Group(group) => out.extend(group.controls.iter()),
                Section::Pager(pager) => {
                    for (index, shown) in pager.pages.iter().enumerate() {
                        let all = Some(index) == sub;
                        for group in shown.sections.iter().flat_map(Section::groups) {
                            out.extend(group.controls.iter().filter(|c| all || c.pinned()));
                        }
                    }
                }
            }
        }
    }
    out.extend(layout.global.iter());
    out
}

/// Every subscription on screen, each key once.
pub fn visible_subs(layout: &Layout, path: &[usize]) -> Vec<SubSpec> {
    let source = layout.config.meter_source.unwrap_or_default();
    let unique: BTreeMap<String, SubSpec> = visible_controls(layout, path)
        .into_iter()
        .flat_map(|c| control_subs(c, source))
        .map(|s| (s.key(), s))
        .collect();
    unique.into_values().collect()
}

/// Every subscription the surface wants (#71): the controls on screen
/// ([`visible_controls`]; while the sectors replace the default page's rows,
/// #148, its rail, the picked layouts' controls and the global controls:
/// [`sectors::sectored_controls`]) and, while a channel detail is open, its
/// strip's ([`detail_subs`]: its pan with Live's display string), each key
/// once.
pub fn wanted_subs(
    layout: &Layout,
    path: &[usize],
    detail: Option<&Strip>,
    sectors: Option<sectors::Sectored<'_>>,
) -> Vec<SubSpec> {
    let source = layout.config.meter_source.unwrap_or_default();
    let shown = match sectors.filter(|s| sectors::sectors_on(layout, path, Some(s.doc))) {
        Some(sectored) => sectors::sectored_controls(layout, path, sectored),
        None => visible_controls(layout, path),
    };
    let detail = detail
        .map(|strip| detail_subs(strip, source).all())
        .unwrap_or_default();
    let unique: BTreeMap<String, SubSpec> = shown
        .into_iter()
        .flat_map(|c| control_subs(c, source))
        .chain(detail)
        .map(|s| (s.key(), s))
        .collect();
    unique.into_values().collect()
}

/// The solos of a page (its rail and every group, every sub-page): what the
/// SOLO ✕ pill clears.
pub fn page_solos(page: &Page) -> Vec<Binding> {
    page.controls()
        .into_iter()
        .filter_map(|c| match c {
            Control::Solo { binding, .. } => Some(binding.clone()),
            _ => None,
        })
        .collect()
}

/// The index of the page with id `id` among `ids`.
fn index_of<'a>(mut ids: impl Iterator<Item = &'a String>, id: &str) -> Option<usize> {
    ids.position(|p| p == id)
}

/// The page shown and its pager's sub-page: the page remembered for the root
/// (key `""`) and for the page's pager (key: the page's id) while they still
/// exist, else the defaults.
pub fn selected_path(layout: &Layout, remembered: &BTreeMap<String, String>) -> Vec<usize> {
    let ids = || layout.pages.iter().map(|p| &p.id);
    let Some(page) = remembered
        .get("")
        .and_then(|id| index_of(ids(), id))
        .or_else(|| index_of(ids(), &layout.default_page))
        .or_else(|| (!layout.pages.is_empty()).then_some(0))
    else {
        return Vec::new();
    };
    let mut path = vec![page];
    let holder = &layout.pages[page];
    if let Some(pager) = holder.pager().filter(|p| !p.pages.is_empty()) {
        let ids = || pager.pages.iter().map(|p| &p.id);
        let sub = remembered
            .get(&holder.id)
            .and_then(|id| index_of(ids(), id))
            .or_else(|| index_of(ids(), &pager.default_page))
            .unwrap_or(0);
        path.push(sub);
    }
    path
}

/// What a tap on view `view`'s button shows (#68): the view, remembering
/// the page shown when that is no view; or, when the view is already shown
/// (and not under an extra tab, `deck`: the Stream Deck's or AbleSet's,
/// #90), the page remembered before
/// it (else the layout's default page). The page's index, and the page to
/// remember from now on.
pub fn view_tap(
    layout: &Layout,
    shown: Option<usize>,
    deck: bool,
    view: usize,
    before: Option<&str>,
) -> (usize, Option<String>) {
    let ids = || layout.pages.iter().map(|p| &p.id);
    if shown == Some(view) && !deck {
        let back = before
            .and_then(|id| index_of(ids(), id))
            .filter(|&i| layout.pages.get(i).is_some_and(|p| !p.view))
            .or_else(|| index_of(ids(), &layout.default_page))
            .unwrap_or(0);
        return (back, None);
    }
    let remember = match shown.and_then(|i| layout.pages.get(i)) {
        Some(page) if !page.view => Some(page.id.clone()),
        _ => before.map(str::to_string),
    };
    (view, remember)
}

/// The selection as the device stores it (#68): a view shown is never
/// stored, the page before it is (nothing when there was none), so a reload
/// opens a page with its tabs.
pub fn stored_pages(
    layout: &Layout,
    remembered: &BTreeMap<String, String>,
    before: Option<&str>,
) -> BTreeMap<String, String> {
    let mut stored = remembered.clone();
    let shows_view = remembered
        .get("")
        .is_some_and(|id| layout.pages.iter().any(|p| p.view && p.id == *id));
    if shows_view {
        match before {
            Some(id) => stored.insert(String::new(), id.to_string()),
            None => stored.remove(""),
        };
    }
    stored
}

/// Remembers page `index` of level `level` (0: the pages; 1: the sub-pages of
/// the pager of the page `path[0]`).
pub fn choose(
    layout: &Layout,
    remembered: &mut BTreeMap<String, String>,
    path: &[usize],
    level: usize,
    index: usize,
) {
    if level == 0 {
        if let Some(page) = layout.pages.get(index) {
            remembered.insert(String::new(), page.id.clone());
        }
        return;
    }
    let Some(holder) = path.first().and_then(|i| layout.pages.get(*i)) else {
        return;
    };
    if let Some(sub) = holder.pager().and_then(|p| p.pages.get(index)) {
        remembered.insert(holder.id.clone(), sub.id.clone());
    }
}

#[cfg(test)]
mod tests;
