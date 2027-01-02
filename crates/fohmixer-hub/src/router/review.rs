//! The router's half of the recording of the band's mix (#320; the recording
//! itself: `review.rs`). Without `[review]` there is no [`ReviewIo`]: nothing
//! is followed or told.
//!
//! - The rule's own subscriber [`REVIEW_CLIENT`] (in the `Status` `own`
//!   lists) follows the volume and the mute of every strip's track of the
//!   served layout and of every track on the mix's way to the hall
//!   (`[review]` `path`), and the songs' Live set's `current_song_time`,
//!   `tempo` and `is_playing`. A key a page follows too costs Live no second
//!   listener. A key Live could not give is asked for again every
//!   [`AFRESH`]: a set still loading, a track named meanwhile.
//! - A track of the way has only a name in the config: which one it is
//!   ([`track_of`]: a track, a return track or the main track) comes from
//!   the lists the marker keeper follows and the main track's name as LUFS
//!   reads it.
//! - Whose a change is comes from the hub's own writes: every batch notes
//!   its keys with their client as it goes to Live ([`Router::write_next`]),
//!   STAGE AUT its own write. A track has two keys, by its name and by its
//!   place: both count as one ([`by_place`]).
//! - The songs' set's place becomes marks as it is heard (`review/marks.rs`).
//! - A tick every `review::TICK` hands the recording what is new.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use fohmixer_proto::client::{ValueItem, hub_key, set_key, write_key_of};
use fohmixer_proto::layout::{Anchor, Binding, ReviewStrip};
use fohmixer_proto::path::canonical_target;
use fohmixer_proto::review::{
    BY_LIVE, ReviewChange, ReviewPart, ReviewPlace, ReviewSong, ReviewState, ReviewTrack,
};
use fohmixer_proto::sectors::StripRef;
use fohmixer_proto::songmap::SongMap;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::claps::{SONG_TIME, TEMPO};
use super::lufs::{mute_of, track_name};
use super::markers::{RETURNS, TRACKS};
use super::reverb::{REVERB_CLIENT, REVERB_PEER, list_instance};
use super::scenes::{SCENES_CLIENT, SCENES_PEER};
use super::{Router, RouterMsg};
use crate::config::ReviewCfg;
use crate::live::subs::{Cached, ClientId, Subs};
use crate::review::faders::Authors;
use crate::review::marks::{self, Marks};
use crate::review::{Heard, Tick};
use crate::rules::takes::songs_of;

/// The recording's own subscriber.
pub const REVIEW_CLIENT: ClientId = ClientId::MAX - 11;
/// STAGE AUT as the author of a change.
pub(super) const STAGE_PEER: &str = "rule:stage_aut";
/// How often the keys Live could not give are asked for again.
const AFRESH: Duration = Duration::from_secs(10);
const SONG: &str = "live_set";
const PLAYING: &str = "is_playing";
const MUTE: &str = "mute";

/// A key to follow: its subscription and what it is.
struct Follow {
    instance: String,
    target: String,
    prop: &'static str,
    places: Vec<(ReviewPlace, ReviewPart)>,
}

/// What the router keeps for the recording.
pub(super) struct ReviewIo {
    cfg: ReviewCfg,
    to: mpsc::UnboundedSender<Heard>,
    strips: Vec<ReviewStrip>,
    /// The strips as last told.
    told: Vec<ReviewTrack>,
    /// The tracks of the way, by the config's order; none: no such track. A
    /// mixer's strip (#385) is known by its id from the start.
    ways: Vec<Option<Anchor>>,
    /// A track's write key by its name → the same by its place.
    placed: BTreeMap<String, String>,
    /// What each followed key is: a strip's, a way's, or both.
    watched: BTreeMap<String, Vec<(ReviewPlace, ReviewPart)>>,
    changes: BTreeMap<(ReviewPlace, ReviewPart), ReviewChange>,
    authors: Authors,
    marks: Marks,
    afresh: Instant,
}

/// The author of a client's writes.
pub(super) fn author(client: ClientId) -> String {
    match client {
        REVERB_CLIENT => REVERB_PEER.to_string(),
        SCENES_CLIENT => SCENES_PEER.to_string(),
        page => format!("page {page}"),
    }
}

/// The tracks of a set's list: each one's place and name.
fn tracks_in(list: &Value) -> impl Iterator<Item = (u32, &str)> {
    let items = list.as_array().map(Vec::as_slice).unwrap_or_default();
    (0..)
        .zip(items)
        .filter_map(|(index, item)| Some((index, item.get("name")?.as_str()?)))
}

/// The one track named `name` among a set's track list, its return tracks
/// and its main track; none: no such track, or more than one.
fn track_of(name: &str, tracks: &Value, returns: &Value, main: Option<&str>) -> Option<Anchor> {
    let mut found = tracks_in(tracks)
        .filter(|(_, n)| *n == name)
        .map(|(index, _)| Anchor::TrackAt { index })
        .chain(
            tracks_in(returns)
                .filter(|(_, n)| *n == name)
                .map(|(index, _)| Anchor::ReturnAt { index }),
        )
        .chain((main == Some(name)).then_some(Anchor::Master));
    let one = found.next()?;
    found.next().is_none().then_some(one)
}

/// The LOM target of a track.
fn target_of(anchor: &Anchor) -> Option<String> {
    let track = Binding {
        instance: String::new(),
        anchor: anchor.clone(),
        path: None,
    };
    track.target().ok().map(|target| canonical_target(&target))
}

/// The write keys of every track of the sets' `lists` by its name, each
/// with the same key by the track's place: a page may write the one while
/// the other is followed. (A name held twice is no key: Live refuses it.)
fn by_place(lists: &BTreeMap<String, Value>) -> BTreeMap<String, String> {
    let mut placed = BTreeMap::new();
    for (key, list) in lists {
        let Some(instance) = list_instance(key) else {
            continue;
        };
        let returns = *key == hub_key(&instance, SONG, RETURNS, false);
        for (index, name) in tracks_in(list) {
            let name = name.to_string();
            let (by_name, by_place) = if returns {
                (Anchor::Return { name }, Anchor::ReturnAt { index })
            } else {
                (Anchor::Track { name }, Anchor::TrackAt { index })
            };
            let (Some(from), Some(to)) = (target_of(&by_name), target_of(&by_place)) else {
                continue;
            };
            for ((from, prop, _), (to, _, _)) in parts(&from).zip(parts(&to)) {
                placed.insert(
                    set_key(&instance, &from, prop),
                    set_key(&instance, &to, prop),
                );
            }
        }
    }
    placed
}

/// The volume's and the mute's subscription of a track; the main track has
/// no mute in Live.
fn parts(target: &str) -> impl Iterator<Item = (String, &'static str, ReviewPart)> {
    let volume = (
        format!("{target} mixer_device volume"),
        "value",
        ReviewPart::Volume,
    );
    let mute = (target.to_string(), MUTE, ReviewPart::Mute);
    let has = target_of(&Anchor::Master).as_deref() != Some(target);
    std::iter::once(volume).chain(has.then_some(mute))
}

/// A value as the recording takes it: a mute's as a bool, no value as null.
fn taken(part: ReviewPart, value: Option<&Value>) -> Value {
    match part {
        ReviewPart::Volume => value.cloned().unwrap_or(Value::Null),
        ReviewPart::Mute => json!(value.and_then(mute_of)),
    }
}

/// The song that holds the arrangement's place `beat`; one the map never
/// ends lasts until the next one starts.
fn song_in(map: &SongMap, beat: f64) -> Option<ReviewSong> {
    let at = songs_of(map)
        .iter()
        .position(|song| song.start <= beat && beat < song.end)?;
    map.spans.get(at).map(|span| ReviewSong {
        number: span.number,
        name: span.name.clone(),
        start: span.start,
    })
}

/// Whether the keys Live could not give are asked for again, `since` the
/// last time.
fn afresh_due(since: Duration) -> bool {
    since >= AFRESH
}

/// The songs' set as the subscription table holds it.
fn place_of(subs: &Subs, songs: &str) -> marks::Place {
    let value = |prop| match subs.cached(&hub_key(songs, SONG, prop, false)) {
        Some(Cached::Value { value, .. }) => Some(value),
        _ => None,
    };
    marks::Place {
        beat: value(SONG_TIME).and_then(Value::as_f64),
        tempo: value(TEMPO).and_then(Value::as_f64),
        playing: value(PLAYING).and_then(Value::as_bool),
    }
}

impl ReviewIo {
    fn new(cfg: ReviewCfg, to: mpsc::UnboundedSender<Heard>) -> Self {
        Self {
            ways: (cfg.path.iter())
                .map(|way| way.strip.clone().map(|id| Anchor::Strip { id }))
                .collect(),
            cfg,
            to,
            strips: Vec::new(),
            told: Vec::new(),
            placed: BTreeMap::new(),
            watched: BTreeMap::new(),
            changes: BTreeMap::new(),
            authors: Authors::default(),
            marks: Marks::default(),
            afresh: Instant::now(),
        }
    }

    /// Every key to follow.
    fn wanted(&self) -> BTreeMap<String, Follow> {
        let ways = self.cfg.path.iter().zip(&self.ways).enumerate();
        let ways = ways.filter_map(|(at, (way, anchor))| {
            let target = target_of(anchor.as_ref()?)?;
            Some((ReviewPlace::Path(at), way.instance.clone(), target))
        });
        let strips = self
            .strips
            .iter()
            .enumerate()
            .map(|(at, s)| (ReviewPlace::Strip(at), s.instance.clone(), s.target.clone()));
        let mut wanted: BTreeMap<String, Follow> = BTreeMap::new();
        for (place, instance, target) in ways.chain(strips) {
            for (target, prop, part) in parts(&target) {
                wanted
                    .entry(hub_key(&instance, &target, prop, false))
                    .or_insert_with(|| Follow {
                        instance: instance.clone(),
                        target,
                        prop,
                        places: Vec::new(),
                    })
                    .places
                    .push((place, part));
            }
        }
        let songs = &self.cfg.songs;
        for prop in [SONG_TIME, TEMPO, PLAYING] {
            wanted.insert(
                hub_key(songs, SONG, prop, false),
                Follow {
                    instance: songs.clone(),
                    target: SONG.to_string(),
                    prop,
                    places: Vec::new(),
                },
            );
        }
        wanted
    }

    /// Finds the tracks of the way in the lists (of an instance whose lists
    /// are not known they stay as they were); whether one is another now.
    fn find_ways(
        &mut self,
        lists: &BTreeMap<String, Value>,
        mains: &BTreeMap<String, String>,
    ) -> bool {
        let list = |instance: &str, prop| lists.get(&hub_key(instance, SONG, prop, false));
        let mut other = false;
        for (at, (way, old)) in self.cfg.path.iter().zip(&mut self.ways).enumerate() {
            if way.strip.is_some() {
                continue;
            }
            let main = mains.get(&way.instance).map(String::as_str);
            let (Some(tracks), Some(returns)) =
                (list(&way.instance, TRACKS), list(&way.instance, RETURNS))
            else {
                continue;
            };
            let new = track_of(&way.track, tracks, returns, main);
            if new == *old {
                continue;
            }
            tracing::info!(instance = %way.instance, track = %way.track, found = ?new, "review: a track on the mix's way");
            let place = ReviewPlace::Path(at);
            self.changes.retain(|(at, _), _| *at != place);
            let mut say = |p, v| {
                let by = BY_LIVE.to_string();
                self.changes.insert(
                    (place, p),
                    ReviewChange {
                        at: place,
                        p,
                        v,
                        by,
                    },
                );
            };
            match &new {
                None => {
                    say(ReviewPart::Volume, Value::Null);
                    say(ReviewPart::Mute, Value::Null);
                }
                // It has no mute to follow: it is never muted.
                Some(Anchor::Master) => say(ReviewPart::Mute, json!(false)),
                Some(_) => {}
            }
            *old = new;
            other = true;
        }
        other
    }

    /// A write key as the authors are noted under: by the track's place
    /// where it is known.
    fn one_key<'a>(&'a self, key: &'a str) -> &'a str {
        self.placed.get(key).map_or(key, String::as_str)
    }

    /// The strip of the last track on the way: the PA's.
    fn pa(&self) -> Option<StripRef> {
        let way = self.cfg.path.last()?;
        let target = target_of(self.ways.last()?.as_ref()?)?;
        let mute = |instance: &str, target: &str| {
            let key = set_key(instance, target, MUTE);
            self.one_key(&key).to_string()
        };
        let pa = mute(&way.instance, &target);
        let strip = self
            .strips
            .iter()
            .find(|s| mute(&s.instance, &s.target) == pa)?;
        Some(StripRef {
            instance: strip.instance.clone(),
            label: strip.label.clone(),
        })
    }

    /// A value of a followed key, `by` its author.
    fn value(&mut self, sub: &str, value: Option<&Value>, by: &str) {
        let Some(places) = self.watched.get(sub) else {
            return;
        };
        for (at, part) in places {
            self.changes.insert(
                (*at, *part),
                ReviewChange {
                    at: *at,
                    p: *part,
                    v: taken(*part, value),
                    by: by.to_string(),
                },
            );
        }
    }

    /// The values the table holds already: what is followed now may be
    /// another place's. What was heard meanwhile stays.
    fn held(&mut self, subs: &Subs) {
        let mut heard = std::mem::take(&mut self.changes);
        let held: Vec<(String, Value)> = self
            .watched
            .keys()
            .filter_map(|key| match subs.cached(key) {
                Some(Cached::Value { value, .. }) => Some((key.clone(), value.clone())),
                _ => None,
            })
            .collect();
        for (key, value) in held {
            self.value(&key, Some(&value), BY_LIVE);
        }
        self.changes.append(&mut heard);
    }
}

/// The router's tick for the recording; it ends with the router's channel.
pub(crate) async fn review_ticks(router: mpsc::UnboundedSender<RouterMsg>, period: Duration) {
    let mut tick = tokio::time::interval(period);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        if router.send(RouterMsg::ReviewTick).is_err() {
            return;
        }
    }
}

impl Router {
    /// The recording of `[review]`, told through `to`: the songs' place is
    /// followed from here on, the way with its sets' lists, the strips with
    /// the layout.
    pub fn with_review(mut self, cfg: ReviewCfg, to: mpsc::UnboundedSender<Heard>) -> Self {
        self.review = Some(ReviewIo::new(cfg, to));
        self.review_follow();
        self
    }

    /// The layout's strips; the same ones as before change nothing.
    pub(super) fn review_layout(&mut self, strips: Vec<ReviewStrip>) {
        let Some(review) = &mut self.review else {
            return;
        };
        if review.strips != strips {
            review.strips = strips;
            self.review_follow();
            self.review_strips(true);
        }
    }

    /// The strip the hall is played through (#344); none: the layout has
    /// none, or the way's last track is not known.
    pub(super) fn review_pa(&self) -> Option<StripRef> {
        self.review.as_ref()?.pa()
    }

    /// The sets' lists or a main track's name were heard: the way's tracks
    /// are found and the strips named again.
    pub(super) fn review_lists(&mut self) {
        let Some(review) = &mut self.review else {
            return;
        };
        review.placed = by_place(&self.reverb.lists);
        if review.find_ways(&self.reverb.lists, &self.lufs.masters) {
            self.review_follow();
        }
        self.review_strips(false);
    }

    /// Follows what is wanted now: the keys no longer shown go, the new
    /// ones are subscribed.
    fn review_follow(&mut self) {
        let Some(review) = &mut self.review else {
            return;
        };
        let wanted = review.wanted();
        let gone: Vec<String> = review
            .watched
            .keys()
            .filter(|key| !wanted.contains_key(*key))
            .cloned()
            .collect();
        for key in &gone {
            self.subs.unsubscribe(REVIEW_CLIENT, key);
        }
        let had = std::mem::take(&mut review.watched);
        for (key, f) in wanted {
            if !had.contains_key(&key)
                && let Err((_, error)) =
                    self.subs
                        .subscribe(REVIEW_CLIENT, &f.instance, &f.target, f.prop, false)
            {
                tracing::warn!(instance = %f.instance, target = %f.target, error = %error, "review: cannot follow a fader");
                continue;
            }
            review.watched.insert(key, f.places);
        }
        review.held(&self.subs);
    }

    /// Tells the strips with their tracks' names, when they are other ones
    /// (or `anew`), and their values as the table holds them.
    fn review_strips(&mut self, anew: bool) {
        let Some(review) = &mut self.review else {
            return;
        };
        let strips: Vec<ReviewTrack> = review
            .strips
            .iter()
            .map(|s| ReviewTrack {
                instance: s.instance.clone(),
                track: track_name(
                    &self.reverb.lists,
                    &self.lufs.masters,
                    &s.instance,
                    &s.anchor,
                ),
                label: s.label.clone(),
                kind: s.kind,
                state: ReviewState::default(),
            })
            .collect();
        if !anew && strips == review.told {
            return;
        }
        review.told.clone_from(&strips);
        // The recording's task ends only with the hub.
        let _ = review.to.send(Heard::Strips(strips));
        // What was heard of the old strips counts for no new one.
        review
            .changes
            .retain(|(at, _), _| matches!(at, ReviewPlace::Path(_)));
        review.held(&self.subs);
    }

    /// An instance's Live went away: what it had is not known until it
    /// comes again.
    pub(super) fn review_offline(&mut self, instance: &str) {
        let Some(review) = &mut self.review else {
            return;
        };
        let its = format!("{instance}|");
        let keys: Vec<String> = review
            .watched
            .keys()
            .filter(|key| key.starts_with(&its))
            .cloned()
            .collect();
        for key in &keys {
            review.value(key, None, BY_LIVE);
        }
    }

    /// The followed keys' values, heard now.
    pub(super) fn review_values(&mut self, items: Vec<ValueItem>) {
        let Some(review) = self.review.as_mut().filter(|_| !items.is_empty()) else {
            return;
        };
        let now = Instant::now();
        let songs = &review.cfg.songs;
        let place = hub_key(songs, SONG, SONG_TIME, false);
        let fresh = items.iter().any(|i| i.sub == place && i.value.is_some());
        review.marks.hear(now, place_of(&self.subs, songs), fresh);
        for item in items {
            let key = review.one_key(write_key_of(&item.sub));
            let by = review.authors.of(key, now).to_string();
            review.value(&item.sub, item.value.as_ref(), &by);
        }
    }

    /// The hub writes `keys` of `instance` now, each for its author.
    pub(super) fn review_wrote(&mut self, keys: impl IntoIterator<Item = (String, String)>) {
        let Some(review) = &mut self.review else {
            return;
        };
        let now = Instant::now();
        for (key, by) in keys {
            let key = review.one_key(&key).to_string();
            review.authors.wrote(key, by, now);
        }
    }

    /// STAGE AUT writes the mute of `target`.
    pub(super) fn review_stage_wrote(&mut self, instance: &str, target: &str) {
        let key = set_key(instance, target, MUTE);
        self.review_wrote([(key, STAGE_PEER.to_string())]);
    }

    /// Hands the recording what is new, with the song that plays.
    pub(super) fn review_tick(&mut self) {
        self.review_afresh();
        let Some(review) = &mut self.review else {
            return;
        };
        let at = Instant::now();
        let songs = &review.cfg.songs;
        let place = place_of(&self.subs, songs);
        // A set gone since, or playing on.
        review.marks.hear(at, place, false);
        // A map from before the set's connect may be another set's.
        let playing = place.playing == Some(true);
        let map = self
            .songmap
            .maps
            .get(songs)
            .filter(|_| playing && self.autotune.current_maps.contains(songs));
        let song = map
            .zip(place.beat)
            .and_then(|(read, beat)| song_in(&read.map, beat));
        let changes = std::mem::take(&mut review.changes).into_values().collect();
        let _ = review.to.send(Heard::Tick(Tick {
            at,
            utc_ms: u64::try_from(crate::events::now_ms()).unwrap_or(0),
            song,
            mark: review.marks.now(at),
            marks: review.marks.take(),
            changes,
        }));
    }

    /// Follows the keys Live could not give afresh, every [`AFRESH`].
    fn review_afresh(&mut self) {
        let Some(review) = &mut self.review else {
            return;
        };
        if !afresh_due(review.afresh.elapsed()) {
            return;
        }
        review.afresh = Instant::now();
        for (key, f) in review.wanted() {
            if matches!(self.subs.cached(&key), Some(Cached::Error(_))) {
                // A key in error resolves again at a new subscription.
                let _ = self
                    .subs
                    .subscribe(REVIEW_CLIENT, &f.instance, &f.target, f.prop, false);
            }
        }
    }
}

#[cfg(test)]
#[path = "review/tests.rs"]
mod tests;
