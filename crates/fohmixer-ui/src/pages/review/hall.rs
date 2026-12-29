//! The open song in the hall instead of here (#344): the PA key's glue. The
//! decisions are `behave::review::hall`.
//!
//! The page has no socket until the key is pressed: [`Now`], which stands
//! for as long as the key is on and until the hub knows that it is off,
//! opens the mixer's own and closes it as it goes. A page that is left gives
//! the hall back over that socket, and with a request of its own besides:
//! the socket of a page that slept may be dead. Over the same socket goes
//! the one live strip of the page, the PA's, with a line where it stood in
//! the recording.

use std::sync::Arc;

use fohmixer_proto::layout::Strip;
use fohmixer_proto::review::hall::{HallAsk, HallEnd, HallState, OFF};
use fohmixer_proto::review::reads::ReviewTake;
use fohmixer_proto::sectors::StripRef;
use leptos::prelude::*;

use super::sound::Sound;
use crate::auth::Session;
use crate::behave::review::hall::Pa;
use crate::behave::review::song::Song;
use crate::behave::review::strips::{Stood, stood};
use crate::binding::strip_subs;
use crate::components::Settings;
use crate::components::strip::StripView;
use crate::store::{LiveStore, Slot};
use crate::{dom, net};

/// Where the open song plays: with the key off on this page, with it on in
/// the hall. One of the two at a time, and one place in the song for both.
#[derive(Clone, Copy)]
pub struct Hall {
    pub pa: RwSignal<Pa>,
    /// The real PA is muted; false while the key is off.
    pub muted: RwSignal<bool>,
    /// The mixer's store while the key is on.
    store: StoredValue<Option<LiveStore>>,
    pub sound: Sound,
}

impl Hall {
    pub fn new(sound: Sound) -> Self {
        Self {
            pa: RwSignal::new(Pa::default()),
            muted: RwSignal::new(false),
            store: StoredValue::new(None),
            sound,
        }
    }

    /// Whether the page needs its socket (tracked).
    pub fn holds(self) -> bool {
        self.pa.try_with(Pa::holds).unwrap_or(false)
    }

    /// Whether the key is on (tracked).
    pub fn on(self) -> bool {
        self.pa.try_with(Pa::on).unwrap_or(false)
    }

    /// The same without tracking.
    pub fn on_now(self) -> bool {
        self.pa.try_with_untracked(Pa::on).unwrap_or(false)
    }

    /// Whether the song plays, here or there.
    pub fn plays_now(self) -> bool {
        self.sound.playing.try_get_untracked() == Some(true)
            || self.pa.try_with_untracked(Pa::plays) == Some(true)
    }

    /// Where the open song is, ms; also what is due with the key.
    pub fn now(self) -> u64 {
        let now = dom::now();
        // Nobody waits in front of a hidden page, and its song plays on.
        if !dom::hidden() && self.pa.try_with_untracked(|pa| pa.due(now)) == Some(true) {
            self.change(Pa::tick);
        }
        let there = self.pa.try_with_untracked(|pa| pa.place(now)).flatten();
        there.unwrap_or_else(|| self.sound.now())
    }

    /// The PA key of `song`.
    pub fn press(self, song: &ReviewTake) {
        if self.on_now() {
            self.change(|pa, _| pa.release());
            return;
        }
        let (at, plays) = (self.sound.now(), self.plays_now());
        self.sound.pause();
        self.change(|pa, now| pa.press(song, at, plays, now));
    }

    /// Play or pause, in the press itself.
    pub fn toggle(self) {
        if self.on_now() {
            self.change(|pa, _| pa.toggle());
        } else {
            self.sound.toggle();
        }
    }

    pub fn seek(self, t: u64) {
        if self.on_now() {
            self.change(|pa, now| pa.seek(t, now));
        } else {
            self.sound.seek(t);
        }
    }

    /// Plays from `t`, in the press itself.
    pub fn play_from(self, t: u64) {
        if !self.on_now() {
            self.sound.play_from(t);
            return;
        }
        self.seek(t);
        if !self.plays_now() {
            self.toggle();
        }
    }

    /// The open song goes: silence in both places.
    pub fn pause(self) {
        self.sound.pause();
        self.change(|pa, _| pa.pause());
    }

    /// Another song is open; whether it is the hall's to play.
    pub fn open(self, song: &ReviewTake, play: bool) -> bool {
        self.change(|pa, now| pa.open(song, play, now));
        self.on_now()
    }

    /// The page is left.
    fn leave(self) {
        let held = self.pa.try_with_untracked(|pa| (pa.holds(), pa.run()));
        let Some((true, run)) = held else { return };
        self.change(|pa, _| pa.release());
        if let Some(run) = run {
            let end = serde_json::to_string(&HallEnd { run });
            net::tell(OFF, &end.unwrap_or_default());
        }
    }

    fn told(self, state: &HallState) {
        self.change(|pa, now| pa.told(state, now));
    }

    fn lost(self) {
        self.change(|pa, now| {
            pa.lost(now);
            None
        });
    }

    fn seen(self) {
        self.change(|pa, now| {
            pa.seen(now);
            None
        });
    }

    /// Changes the key and asks the hub for what that needs. A key that went
    /// off leaves the page's own player where the song was in the hall.
    fn change(self, make: impl FnOnce(&mut Pa, f64) -> Option<HallAsk>) {
        let now = dom::now();
        let Some(before) = self.pa.try_get_untracked() else {
            return;
        };
        let mut pa = before.clone();
        let ask = make(&mut pa, now);
        if let Some(at) = pa.left(&before, now) {
            self.sound.seek(at);
        }
        if let (Some(ask), Some(Some(store))) = (ask, self.store.try_get_value()) {
            store.ask_hall(ask);
        }
        if pa != before {
            let _ = self.pa.try_set(pa);
        }
    }
}

/// The key's socket, and the PA's strip as it stands now: the only one here
/// that can be touched. The line on it is where it stood in `song`, of
/// `day`, at `at`.
#[component]
pub fn Now(
    hall: Hall,
    session: RwSignal<Session>,
    song: RwSignal<Option<Arc<Song>>>,
    day: RwSignal<Option<String>>,
    at: Memo<u64>,
) -> impl IntoView {
    let store = LiveStore::new(session);
    provide_context(store);
    let _ = hall.store.try_set_value(Some(store));
    store.start();
    // A page that is closed says so: hidden, it would only be away.
    let left = window_event_listener_untyped("pagehide", move |_| hall.leave());
    let seen = window_event_listener_untyped("visibilitychange", move |_| {
        if !dom::hidden() {
            hall.seen();
        }
    });
    on_cleanup(move || {
        hall.leave();
        left.remove();
        seen.remove();
        let _ = hall.store.try_set_value(None);
        let _ = hall.muted.try_set(false);
        store.stop();
    });
    Effect::new(move |_| match store.hall.try_get() {
        Some(Some(state)) => hall.told(&state),
        Some(None) => hall.lost(),
        None => {}
    });
    // It stays while the hub is lost.
    let pa = Memo::new(move |before: Option<&Option<StripRef>>| {
        let told = store.hall.try_with(Option::clone).flatten();
        told.map_or_else(|| before.cloned().flatten(), |hall| hall.strip)
    });
    let strip = Memo::new(move |_| -> Option<(Strip, Settings)> {
        let pa = pa.try_get().flatten()?;
        let layout = store.layout.try_get().flatten()?;
        let (_, strip) = layout
            .strips_by_track()
            .into_iter()
            .find(|(of, _)| of.instance == pa.instance && of.label == pa.label)?;
        let mut strip = strip.clone();
        // This page scrolls: a finger that only lands on the PA's mute
        // changes nothing, a held one does.
        strip.mute_guard = true;
        Some((strip, Settings::of(&layout)))
    });
    Effect::new(move |_| {
        let subs = strip
            .try_get()
            .flatten()
            .map(|(strip, settings)| strip_subs(&strip, settings.meter_source).shown());
        store.set_wanted(subs.unwrap_or_default());
    });
    let muted = Memo::new(move |_| {
        let (strip, settings) = strip.try_get().flatten()?;
        let mute = strip_subs(&strip, settings.meter_source).mute?;
        store.slot(&mute).try_with(Slot::flag).flatten()
    });
    Effect::new(move |_| {
        let _ = hall.muted.try_set(muted.try_get().flatten() == Some(true));
    });
    let that_day = Memo::new(move |_| -> Option<Stood> {
        let (pa, day, at) = (
            pa.try_get().flatten()?,
            day.try_get().flatten()?,
            at.try_get()?,
        );
        let stood = song.try_with(|song| stood(&song.as_ref()?.history, &pa, &day, at));
        stood.flatten()
    });
    let level = Signal::derive(move || that_day.try_get().flatten().map(|stood| stood.volume));
    let text = move || that_day.try_get().flatten().map(|stood| stood.text);
    let on = Memo::new(move |_| hall.on());
    move || {
        let (strip, settings) = strip.try_get().flatten()?;
        if on.try_get() != Some(true) {
            return None;
        }
        Some(view! {
            <div class="nowp" data-testid="pa-strip">
                <div class="slot">
                    <StripView strip=strip settings=settings stood=level />
                    <div class="foot">
                        <span class="who">"NOW"</span>
                        <span class="that" data-testid="that-day">{text}</span>
                    </div>
                </div>
            </div>
        })
    }
}
