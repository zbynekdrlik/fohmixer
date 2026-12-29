//! The review of the recordings (#320; the owner's approved mockup
//! `docs/mockups/service-review-v2.html`): somebody who leads the worship
//! picks a day and a song, hears the band's mix as it went to the hall and
//! sees where the faders stood. The page only reads: it asks the hub's
//! `/api/review/*` (GET), opens no socket and has no store that could write.
//! With its PA key (#344, `hall`) the song plays in the hall instead; for as
//! long as the key is on, the page has the mixer's socket and one live
//! strip, the PA's. The one thing it sends beside that is which strips
//! somebody does not want to see (`PUT /api/review/view`): one choice for
//! every page and recording.
//!
//! One clock: `at`, the place in the song, here or in the hall, or the
//! moment under a finger that drags on the wave. The strips, the bar and the
//! waves all read it, and the gain follows it. The decisions are
//! `behave::review`.
//!
//! It is no mixing surface: its lists scroll and its keys are plain buttons
//! with their `click` (`scripts/check_integrity.py` `TAP_EXEMPT`).

use std::sync::Arc;
use std::time::Duration;

use fohmixer_proto::VersionInfo;
use fohmixer_proto::review::history::History;
use fohmixer_proto::review::reads::{self, ReviewDays, ReviewLooks, ReviewSongs, ReviewTake};
use fohmixer_proto::review::view::{ReviewView, VIEW};
use leptos::html;
use leptos::prelude::*;
use serde::de::DeserializeOwned;

use self::hall::{Hall, Now};
use self::notes::Notes;
use self::player::Player;
use self::sound::Sound;
use self::strips::Strips;
use crate::app::{Place, Turn, version_text};
use crate::auth::{self, Session};
use crate::behave::review::asks::{Answer, Asks, What};
use crate::behave::review::show;
use crate::behave::review::song::Song;
use crate::behave::review::view::Choice;
use crate::{dom, net, raf};

pub mod hall;
mod notes;
mod player;
mod sound;
mod strips;

/// How soon a hub that gave no answer is asked again.
const ASK_AGAIN: Duration = Duration::from_secs(2);

/// What the page has open.
#[derive(Clone, Copy)]
struct Shown {
    session: RwSignal<Session>,
    days: RwSignal<Option<Vec<String>>>,
    day: RwSignal<Option<String>>,
    songs: RwSignal<Option<Arc<ReviewSongs>>>,
    /// Whether somebody opened the rehearsal's songs, or folded them.
    unfolded: RwSignal<Option<bool>>,
    /// The file picked, and its song once it is here.
    file: RwSignal<Option<String>>,
    song: RwSignal<Option<Arc<Song>>>,
    /// What the hub did not answer, in words.
    note: RwSignal<Option<&'static str>>,
    /// The moment under a finger that drags along the wave.
    scrub: RwSignal<Option<u64>>,
    /// The strips somebody hid.
    choice: RwSignal<Choice>,
    asks: StoredValue<Asks>,
    sound: Sound,
    /// The hub can play in the hall: the page has its PA key.
    pa: RwSignal<bool>,
    hall: Hall,
}

impl Shown {
    fn new(session: RwSignal<Session>) -> Self {
        let sound = Sound::new();
        Self {
            session,
            days: RwSignal::new(None),
            day: RwSignal::new(None),
            songs: RwSignal::new(None),
            unfolded: RwSignal::new(None),
            file: RwSignal::new(None),
            song: RwSignal::new(None),
            note: RwSignal::new(None),
            scrub: RwSignal::new(None),
            choice: RwSignal::new(Choice::default()),
            asks: StoredValue::new(Asks::default()),
            sound,
            pa: RwSignal::new(false),
            hall: Hall::new(sound),
        }
    }

    /// Asks the hub; a login that is over goes back to the PIN.
    async fn ask<T>(self, url: &str, read: impl FnOnce(&str) -> Option<T>) -> Answer<T> {
        let got = net::get_text(url).await;
        match &got {
            Ok((200, _)) => {}
            Ok((status, body)) => {
                let why = net::api_message(body);
                dom::log(&format!("review: HTTP {status}: {why}"));
            }
            Err(why) => dom::log(&format!("review: no answer: {why}")),
        }
        let answer = Answer::of(got, read);
        if matches!(answer, Answer::Out) {
            auth::ask(self.session);
        }
        answer
    }

    /// The answer to question `nth`, if the page still wants it: it says
    /// what does not come, and asks `again` for what may.
    fn take<T>(
        self,
        nth: u64,
        what: What,
        answer: Answer<T>,
        again: impl Fn() + 'static,
    ) -> Option<T> {
        if !self.wants(nth) {
            return None;
        }
        let _ = self.note.try_set(answer.note(what));
        match answer {
            Answer::Here(it) => return Some(it),
            Answer::Later => self.later(nth, again),
            Answer::Out | Answer::Never => {}
        }
        None
    }

    fn wants(self, nth: u64) -> bool {
        self.asks.try_with_value(|asks| asks.wants(nth)) == Some(true)
    }

    /// Asks `again` soon, unless something else was asked for meanwhile.
    fn later(self, nth: u64, again: impl Fn() + 'static) {
        set_timeout(
            move || {
                let here = matches!(self.session.try_get_untracked(), Some(Session::In(_)));
                if here && self.wants(nth) {
                    again();
                }
            },
            ASK_AGAIN,
        );
    }

    fn load_days(self) {
        let Some(nth) = self.asks.try_update_value(Asks::day) else {
            return;
        };
        leptos::task::spawn_local(async move {
            let answer = self.ask(reads::DAYS, parsed::<ReviewDays>).await;
            if let Some(told) = self.take(nth, What::List, answer, move || self.load_days()) {
                self.told_days(told);
            }
        });
    }

    fn told_days(self, told: ReviewDays) {
        let ReviewDays { days, hall } = told;
        if self.pa.try_get_untracked() != Some(hall) {
            let _ = self.pa.try_set(hall);
        }
        let open = self.day.try_get_untracked().flatten();
        let first = show::first_day(&days, open.as_deref());
        let _ = self.days.try_set(Some(days));
        if let Some(day) = first {
            self.open_day(day);
        }
    }

    fn open_day(self, day: String) {
        let Some(nth) = self.asks.try_update_value(Asks::day) else {
            return;
        };
        let _ = self.day.try_set(Some(day.clone()));
        let _ = self.songs.try_set(None);
        let _ = self.unfolded.try_set(None);
        self.shut();
        let _ = self.file.try_set(None);
        self.load_songs(nth, day);
    }

    /// Nothing is open: no song, no finger on its wave.
    fn shut(self) {
        self.hall.pause();
        let _ = self.scrub.try_set(None);
        let _ = self.song.try_set(None);
        let _ = self.note.try_set(None);
    }

    fn load_songs(self, nth: u64, day: String) {
        leptos::task::spawn_local(async move {
            let url = format!("{}?day={day}", reads::SONGS);
            let answer = self.ask(&url, parsed::<ReviewSongs>).await;
            let again = move || self.load_songs(nth, day.clone());
            let Some(songs) = self.take(nth, What::List, answer, again) else {
                return;
            };
            let first = show::first_song(&songs.songs).cloned();
            let songs = Arc::new(songs);
            let _ = self.songs.try_set(Some(songs.clone()));
            if let Some(take) = first {
                self.open_song(songs, take);
            }
        });
    }

    /// Opens a song; one picked while another plays goes on playing, where
    /// that one did.
    fn open_song(self, day: Arc<ReviewSongs>, take: ReviewTake) {
        let plays = self.hall.plays_now();
        let Some(nth) = self.asks.try_update_value(|asks| asks.song(plays)) else {
            return;
        };
        self.shut();
        let _ = self.file.try_set(Some(take.file.clone()));
        self.load_song(nth, day, take, dom::wall_now());
    }

    fn load_song(self, nth: u64, day: Arc<ReviewSongs>, take: ReviewTake, picked: f64) {
        leptos::task::spawn_local(async move {
            let again = {
                let (day, take) = (day.clone(), take.clone());
                move || self.load_song(nth, day.clone(), take.clone(), picked)
            };
            let history = format!("{}?file={}", reads::HISTORY, take.file);
            let history = self.ask(&history, History::read).await;
            let Some(history) = self.take(nth, What::Song, history, again.clone()) else {
                return;
            };
            let looks = format!("{}?file={}", reads::LOOKS, take.file);
            let looks = self.ask(&looks, parsed::<ReviewLooks>).await;
            let Some(looks) = self.take(nth, What::Song, looks, again.clone()) else {
                return;
            };
            let view = self.ask(VIEW, parsed::<ReviewView>).await;
            let Some(view) = self.take(nth, What::Song, view, again) else {
                return;
            };
            let _ = self.choice.try_update(|choice| choice.told(view));
            let song = Song::of(&day, &take, history, &looks);
            let play = self.asks.try_update_value(Asks::opened) == Some(true);
            let there = self.hall.open(&take, play, picked);
            self.sound
                .open(&take.file, song.heard.clone(), play && !there);
            let _ = self.song.try_set(Some(Arc::new(song)));
        });
    }

    /// FADERS and DONE: somebody begins to choose, or is done with it. What
    /// the hub does not take stays on the page, still to be sent.
    fn choose(self) {
        if self.choice.try_with_untracked(Choice::choosing) != Some(true) {
            let _ = self.choice.try_update(Choice::open);
            return;
        }
        let Some(Some(sent)) = self.choice.try_update(Choice::done) else {
            return;
        };
        leptos::task::spawn_local(async move {
            let body = serde_json::to_string(&sent).unwrap_or_default();
            let got = net::put_json(VIEW, &body).await;
            let kept = matches!(got, Ok((204, _)));
            match got {
                Ok((204, _)) => {}
                Ok((status, body)) => {
                    let why = net::api_message(&body);
                    dom::log(&format!("review: the choice: HTTP {status}: {why}"));
                    if matches!(status, 401 | 403) {
                        auth::ask(self.session);
                    }
                }
                Err(why) => dom::log(&format!("review: the choice: no answer: {why}")),
            }
            let _ = self.choice.try_update(|choice| choice.answered(sent, kept));
        });
    }

    /// The page is seen again, after a night or a week in the background: a
    /// hub of another build reloads it, and what was recorded meanwhile is
    /// in its lists. The day and the song that are open stay open.
    fn come_back(self) {
        self.sound.wake();
        leptos::task::spawn_local(async move {
            let build = self.ask("/api/version", parsed::<VersionInfo>).await;
            let plays = self.sound.playing.try_get_untracked() != Some(false) || self.hall.on_now();
            let now = dom::wall_now();
            if let Answer::Here(build) = build
                && net::on_build(&build.version, plays, now, net::last_reload())
                    == net::Decision::Reload
            {
                net::reload(now, "the hub runs another build");
                return;
            }
            if let Answer::Here(told) = self.ask(reads::DAYS, parsed::<ReviewDays>).await {
                self.told_days(told);
            }
            let Some(Some(day)) = self.day.try_get_untracked() else {
                return;
            };
            let url = format!("{}?day={day}", reads::SONGS);
            let songs = self.ask(&url, parsed::<ReviewSongs>).await;
            let here = self.day.try_get_untracked().flatten() == Some(day);
            if let (true, Answer::Here(songs)) = (here, songs) {
                let _ = self.songs.try_set(Some(Arc::new(songs)));
            }
        });
    }
}

fn parsed<T: DeserializeOwned>(body: &str) -> Option<T> {
    serde_json::from_str(body).ok()
}

#[component]
pub fn Review(session: RwSignal<Session>) -> impl IntoView {
    let shown = Shown::new(session);
    let (sound, hall) = (shown.sound, shown.hall);
    let scrub = shown.scrub;
    let place = RwSignal::new(0_u64);
    let at = Memo::new(move |_| {
        let dragged = scrub.try_get().flatten();
        dragged.unwrap_or_else(|| place.try_get().unwrap_or(0))
    });
    let root = NodeRef::<html::Div>::new();
    raf::animate(root, move |_| {
        Box::new(move |_, _| {
            let now = hall.now();
            if place.try_get_untracked() != Some(now) {
                let _ = place.try_set(now);
            }
            sound.follow();
        })
    });
    shown.load_days();
    let seen = window_event_listener_untyped("visibilitychange", move |_| {
        if !dom::hidden() {
            shown.come_back();
        }
    });
    on_cleanup(move || seen.remove());
    let song = shown.song;
    let player = move || {
        let song = song.try_get().flatten()?;
        Some(view! { <Player song=song hall=hall pa=shown.pa at=at scrub=scrub /> })
    };
    let strips = move || {
        let song = song.try_get().flatten()?;
        Some(view! { <Strips song=song at=at session=session choice=shown.choice /> })
    };
    // It outlives the song: with it goes the page's hold on the hall.
    let holds = Memo::new(move |_| hall.holds());
    let now = move || {
        let holds = holds.try_get().unwrap_or(false);
        holds.then(|| view! { <Now hall=hall session=session song=song day=shown.day at=at /> })
    };
    let notes = move || {
        let song = song.try_get().flatten()?;
        Some(view! { <Notes song=song hall=hall at=at /> })
    };
    let note = move || {
        let days = shown.days.try_with(|days| days.as_ref().map(Vec::len));
        let empty = (days.flatten() == Some(0)).then_some("Nothing is recorded yet");
        let refused = shown.choice.try_with(Choice::refused) == Some(true);
        let refused = refused.then_some("The choice could not be kept, press DONE again");
        let words = shown.note.try_get().flatten().or(refused).or(empty)?;
        Some(view! { <p class="rv-note" data-testid="review-note">{words}</p> })
    };
    view! {
        <div class="rv" data-testid="review" node_ref=root>
            <Bar shown=shown />
            <div class="rv-body">
                <Songs shown=shown />
                <div class="rv-main">
                    {note}
                    {player}
                    <div class="desk">{strips} {now}</div>
                    {notes}
                </div>
                <span class="rv-version" data-testid="version">{version_text()}</span>
            </div>
        </div>
    }
}

/// The days, the choice of the strips and the way back to the mixer.
#[component]
fn Bar(shown: Shown) -> impl IntoView {
    let turn = expect_context::<Turn>();
    let next = move |older: bool| {
        shown
            .days
            .try_with(|days| {
                shown.day.try_with(|day| {
                    let days = days.as_deref()?;
                    show::next_day(days, day.as_deref()?, older).map(str::to_string)
                })
            })
            .flatten()
            .flatten()
    };
    let go = move |older: bool| {
        if let Some(day) = next(older) {
            shown.open_day(day);
        }
    };
    let day = move || {
        let day = shown.day.try_get().flatten();
        day.map_or_else(|| "—".to_string(), |day| show::day(&day))
    };
    let choosing = Memo::new(move |_| shown.choice.try_with(Choice::choosing) == Some(true));
    let choose = move || {
        if choosing.try_get() == Some(true) {
            "DONE"
        } else {
            "FADERS"
        }
    };
    view! {
        <header class="rv-bar">
            <b>
                <span class="long">"SERVICE "</span>
                "REVIEW"
            </b>
            <button
                type="button"
                class="day"
                data-testid="day-older"
                aria-label="The day before"
                disabled=move || next(true).is_none()
                on:click=move |_| go(true)
            >
                "‹"
            </button>
            <span class="day on" data-testid="day">{day}</span>
            <button
                type="button"
                class="day"
                data-testid="day-newer"
                aria-label="The day after"
                disabled=move || next(false).is_none()
                on:click=move |_| go(false)
            >
                "›"
            </button>
            <span class="ro">"READ ONLY"</span>
            <button
                type="button"
                class="day key"
                class:lit=move || choosing.try_get() == Some(true)
                data-testid="choose"
                disabled=move || shown.song.try_with(Option::is_none) != Some(false)
                on:click=move |_| shown.choose()
            >
                {choose}
            </button>
            <button
                type="button"
                class="day out"
                data-testid="to-mixer"
                on:click=move |_| turn.to(Place::Mixer)
            >
                "MIXER"
            </button>
        </header>
    }
}

/// The day's songs in their parts, the rehearsal's behind one line.
#[component]
fn Songs(shown: Shown) -> impl IntoView {
    let list = move || {
        let day = shown.songs.try_get().flatten()?;
        let picked = Memo::new({
            let day = day.clone();
            move |_| {
                let file = shown.file.try_get().flatten()?;
                day.songs.iter().position(|take| take.file == file)
            }
        });
        let blocks = show::blocks(&day.songs)
            .into_iter()
            .map(|block| {
                if block.folds {
                    return part_key(shown, day.clone(), block, picked).into_any();
                }
                let songs = block
                    .songs
                    .iter()
                    .filter_map(|at| day.songs.get(*at))
                    .map(|take| song_key(shown, day.clone(), take.clone()))
                    .collect_view();
                view! {
                    <h3 data-testid="part">{block.part}<span>{block.from}</span></h3>
                    {songs}
                }
                .into_any()
            })
            .collect_view();
        Some(blocks)
    };
    // The open song is seen in a list longer than its box: on a phone the
    // service's first one stands behind the rehearsal's.
    let nav = NodeRef::<html::Nav>::new();
    Effect::new(move |_| {
        shown.songs.track();
        shown.file.track();
        // Once the list is drawn.
        request_animation_frame(move || {
            let Some(nav) = nav.try_get_untracked().flatten() else {
                return;
            };
            if let Some(key) = dom::child(&nav, ".song.on") {
                dom::centre(&nav, &key);
            }
        });
    });
    view! { <nav class="songs" data-testid="songs" node_ref=nav>{list}</nav> }
}

/// A part that folds: its line, and its songs while it is open.
fn part_key(
    shown: Shown,
    day: Arc<ReviewSongs>,
    block: show::Block,
    picked: Memo<Option<usize>>,
) -> impl IntoView {
    let (line, from) = (block.line(), block.from.clone());
    let takes: Vec<ReviewTake> = block
        .songs
        .iter()
        .filter_map(|at| day.songs.get(*at))
        .cloned()
        .collect();
    let folded = Memo::new(move |_| {
        let open = shown.unfolded.try_get().flatten();
        block.folded(open, picked.try_get().flatten())
    });
    let is_folded = move || folded.try_get() != Some(false);
    let arrow = move || if is_folded() { " ▸" } else { " ▾" };
    let turn = move |_| {
        let _ = shown.unfolded.try_set(folded.try_get_untracked());
    };
    let songs = move || {
        (!is_folded()).then(|| {
            takes
                .iter()
                .map(|take| song_key(shown, day.clone(), take.clone()))
                .collect_view()
        })
    };
    view! {
        <button
            type="button"
            class="fold"
            data-testid="fold"
            aria-expanded=move || (!is_folded()).to_string()
            on:click=turn
        >
            <span>{line}</span>
            <i>{from}{arrow}</i>
        </button>
        {songs}
    }
}

fn song_key(shown: Shown, day: Arc<ReviewSongs>, take: ReviewTake) -> impl IntoView {
    let file = take.file.clone();
    let on = move || shown.file.try_with(|open| open.as_ref() == Some(&file)) == Some(true);
    let title = take.song.title();
    let length = show::length(take.len_ms);
    let from = show::hour(take.clock_s);
    let pick = move |_| shown.open_song(day.clone(), take.clone());
    view! {
        <button type="button" class="song" class:on=on data-testid="song" on:click=pick>
            <span class="nm">
                <b>{title}</b>
                <time data-testid="song-from">{from}</time>
            </span>
            <span class="len">{length}</span>
        </button>
    }
}
