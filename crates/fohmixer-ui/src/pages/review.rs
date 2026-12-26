//! The review of the recordings (#320; the owner's approved mockup
//! `docs/mockups/service-review-v2.html`): somebody who leads the worship
//! picks a day and a song, hears the band's mix as it went to the hall and
//! sees where every fader stood. The page only reads: it asks the hub's
//! `/api/review/*` (GET), opens no socket and has no store that could write.
//!
//! One clock: `at`, the player's place, or the moment under a finger that
//! drags on the wave. The strips, the moves, the bar and the wave all read
//! it, and the gain follows it. The decisions are `behave::review`.
//!
//! It is no mixing surface: its lists scroll and its keys are plain buttons
//! with their `click` (`scripts/check_integrity.py` `TAP_EXEMPT`).

use std::sync::Arc;
use std::time::Duration;

use fohmixer_proto::VersionInfo;
use fohmixer_proto::review::history::History;
use fohmixer_proto::review::reads::{self, ReviewDays, ReviewLooks, ReviewSongs, ReviewTake};
use fohmixer_proto::roles::Role;
use leptos::html;
use leptos::prelude::*;

use self::notes::Notes;
use self::player::Player;
use self::sound::Sound;
use self::strips::Strips;
use crate::app::version_text;
use crate::auth::{self, Session};
use crate::behave::review::show;
use crate::behave::review::song::Song;
use crate::{dom, net, raf};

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
    /// The file picked, and its song once it is here.
    file: RwSignal<Option<String>>,
    song: RwSignal<Option<Arc<Song>>>,
    /// The hub gave no answer to the last question.
    waiting: RwSignal<bool>,
    sound: Sound,
}

impl Shown {
    fn new(session: RwSignal<Session>) -> Self {
        Self {
            session,
            days: RwSignal::new(None),
            day: RwSignal::new(None),
            songs: RwSignal::new(None),
            file: RwSignal::new(None),
            song: RwSignal::new(None),
            waiting: RwSignal::new(false),
            sound: Sound::new(),
        }
    }

    /// The body of a read; none: no answer, or not this one. A login that is
    /// over goes back to the PIN.
    async fn ask(self, url: &str) -> Option<String> {
        match net::get_text(url).await {
            Ok((200, body)) => return Some(body),
            Ok((401 | 403, _)) => auth::ask(self.session),
            Ok((status, body)) => {
                dom::log(&format!(
                    "review: HTTP {status}: {}",
                    net::api_message(&body)
                ));
            }
            Err(why) => dom::log(&format!("review: no answer: {why}")),
        }
        None
    }

    /// A read the page waits for, which it says when it does not come.
    async fn read(self, url: String) -> Option<String> {
        let body = self.ask(&url).await;
        let _ = self.waiting.try_set(body.is_none());
        body
    }

    fn load_days(self) {
        leptos::task::spawn_local(async move {
            let body = self.read(reads::DAYS.to_string()).await;
            let Some(told) = body.and_then(|b| serde_json::from_str::<ReviewDays>(&b).ok()) else {
                self.again(move || self.load_days(), move || true);
                return;
            };
            let newest = told.days.first().cloned();
            let _ = self.days.try_set(Some(told.days));
            if let Some(day) = newest {
                self.open_day(day);
            }
        });
    }

    fn open_day(self, day: String) {
        self.sound.pause();
        let _ = self.day.try_set(Some(day.clone()));
        let _ = self.songs.try_set(None);
        let _ = self.file.try_set(None);
        let _ = self.song.try_set(None);
        self.load_songs(day);
    }

    fn load_songs(self, day: String) {
        leptos::task::spawn_local(async move {
            let body = self.read(format!("{}?day={day}", reads::SONGS)).await;
            // Another day may have been picked meanwhile.
            let of = day.clone();
            let wanted = move || self.day.try_get_untracked().flatten() == Some(of.clone());
            if !wanted() {
                return;
            }
            let Some(songs) = body.and_then(|b| serde_json::from_str::<ReviewSongs>(&b).ok())
            else {
                self.again(move || self.load_songs(day.clone()), wanted);
                return;
            };
            let first = show::first_song(&songs.songs).cloned();
            let songs = Arc::new(songs);
            let _ = self.songs.try_set(Some(songs.clone()));
            if let Some(take) = first {
                self.open_song(songs, take, false);
            }
        });
    }

    /// Opens a song; `play`: it plays once it is here.
    fn open_song(self, day: Arc<ReviewSongs>, take: ReviewTake, play: bool) {
        self.sound.pause();
        let _ = self.file.try_set(Some(take.file.clone()));
        let _ = self.song.try_set(None);
        self.load_song(day, take, play);
    }

    fn load_song(self, day: Arc<ReviewSongs>, take: ReviewTake, play: bool) {
        leptos::task::spawn_local(async move {
            let history = self.read(format!("{}?file={}", reads::HISTORY, take.file));
            let history = history.await.and_then(|text| History::read(&text));
            let looks = self.read(format!("{}?file={}", reads::LOOKS, take.file));
            let looks = looks
                .await
                .and_then(|b| serde_json::from_str::<ReviewLooks>(&b).ok());
            let of = take.file.clone();
            let wanted = move || self.file.try_get_untracked().flatten() == Some(of.clone());
            if !wanted() {
                return;
            }
            let Some((history, looks)) = history.zip(looks) else {
                let _ = self.waiting.try_set(true);
                self.again(
                    move || self.load_song(day.clone(), take.clone(), play),
                    wanted,
                );
                return;
            };
            let song = Song::of(&day, &take, history, &looks);
            self.sound.open(&take.file, song.heard.clone(), play);
            let _ = self.song.try_set(Some(Arc::new(song)));
        });
    }

    /// The page is seen again, after a night or a week in the background: a
    /// hub of another build reloads it, and what was recorded meanwhile is
    /// in its lists. The day and the song that are open stay open.
    fn come_back(self) {
        self.sound.wake();
        leptos::task::spawn_local(async move {
            let version = self.ask("/api/version").await;
            let build = version.and_then(|b| serde_json::from_str::<VersionInfo>(&b).ok());
            let playing = self.sound.playing.try_get_untracked() != Some(false);
            if let Some(build) = build.filter(|_| !playing)
                && net::on_build(&build.version, dom::wall_now(), net::last_reload())
                    == net::Decision::Reload
            {
                net::reload(dom::wall_now(), "the hub runs another build");
                return;
            }
            let days = self.ask(reads::DAYS).await;
            if let Some(told) = days.and_then(|b| serde_json::from_str::<ReviewDays>(&b).ok()) {
                let _ = self.days.try_set(Some(told.days));
            }
            let Some(Some(day)) = self.day.try_get_untracked() else {
                return;
            };
            let songs = self.ask(&format!("{}?day={day}", reads::SONGS)).await;
            let songs = songs.and_then(|b| serde_json::from_str::<ReviewSongs>(&b).ok());
            let here = self.day.try_get_untracked().flatten() == Some(day);
            if let Some(songs) = songs.filter(|_| here) {
                let _ = self.songs.try_set(Some(Arc::new(songs)));
            }
        });
    }

    fn again(self, ask: impl Fn() + 'static, wanted: impl Fn() -> bool + 'static) {
        set_timeout(
            move || {
                let here = matches!(self.session.try_get_untracked(), Some(Session::In(_)));
                if here && wanted() {
                    ask();
                }
            },
            ASK_AGAIN,
        );
    }
}

#[component]
pub fn Review(session: RwSignal<Session>, role: Role) -> impl IntoView {
    let shown = Shown::new(session);
    let sound = shown.sound;
    let scrub = RwSignal::new(None::<u64>);
    let place = RwSignal::new(0_u64);
    let at = Memo::new(move |_| {
        let dragged = scrub.try_get().flatten();
        dragged.unwrap_or_else(|| place.try_get().unwrap_or(0))
    });
    let root = NodeRef::<html::Div>::new();
    raf::animate(root, move |_| {
        Box::new(move |_, _| {
            let now = sound.now();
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
    let open = move || {
        let song = shown.song.try_get().flatten()?;
        let (strips, notes) = (song.clone(), song.clone());
        Some(view! {
            <Player song=song sound=sound at=at scrub=scrub />
            <Strips song=strips at=at session=session />
            <Notes song=notes at=at />
        })
    };
    let note = move || {
        let words = if shown.waiting.try_get().unwrap_or(false) {
            "The hub does not answer, asking again"
        } else if shown
            .days
            .try_with(|d| d.as_ref().is_some_and(Vec::is_empty))
            == Some(true)
        {
            "Nothing is recorded yet"
        } else {
            return None;
        };
        Some(view! { <p class="rv-note" data-testid="review-note">{words}</p> })
    };
    view! {
        <div class="rv" data-testid="review" node_ref=root>
            <Bar shown=shown role=role />
            <div class="rv-body">
                <Songs shown=shown />
                <div class="rv-main">
                    {note}
                    {open}
                </div>
                <span class="rv-version" data-testid="version">{version_text()}</span>
            </div>
        </div>
    }
}

/// The days, and the way out: the engineer's back to the mixer, the review
/// login's out of it.
#[component]
fn Bar(shown: Shown, role: Role) -> impl IntoView {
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
    let out = move |_| {
        leptos::task::spawn_local(async move {
            if wstack_login::page::leave().await {
                let _ = shown.session.try_set(Session::Out);
            }
        });
    };
    let way_out = match role {
        Role::Review | Role::Mbc => view! {
            <button type="button" class="day out" data-testid="logout" on:click=out>
                "LOG OUT"
            </button>
        }
        .into_any(),
        Role::Engineer => view! {
            <a class="day out" href="/" data-testid="to-mixer">"MIXER"</a>
        }
        .into_any(),
    };
    view! {
        <header class="rv-bar">
            <b>"SERVICE REVIEW"</b>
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
            {way_out}
        </header>
    }
}

/// The day's songs in their parts.
#[component]
fn Songs(shown: Shown) -> impl IntoView {
    let list = move || {
        let day = shown.songs.try_get().flatten()?;
        let blocks = show::blocks(&day.songs)
            .into_iter()
            .map(|block| {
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

fn song_key(shown: Shown, day: Arc<ReviewSongs>, take: ReviewTake) -> impl IntoView {
    let file = take.file.clone();
    let on = move || shown.file.try_with(|open| open.as_ref() == Some(&file)) == Some(true);
    let title = take.song.title();
    let length = show::length(take.len_ms);
    // A song picked while another plays goes on playing.
    let pick = move |_| {
        let play = shown.sound.playing.try_get_untracked().unwrap_or(false);
        shown.open_song(day.clone(), take.clone(), play);
    };
    view! {
        <button type="button" class="song" class:on=on data-testid="song" on:click=pick>
            <b>{title}</b>
            <span>{length}</span>
        </button>
    }
}
