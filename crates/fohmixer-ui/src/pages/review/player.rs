//! The player: play, the PA key, the song's name, the bar and the time, and
//! the wave with the beginnings of the engineer's changes over it, which a
//! finger seeks on.

use std::sync::Arc;

use fohmixer_proto::review::reads::ReviewTake;
use leptos::html;
use leptos::prelude::*;

use super::hall::Hall;
use crate::behave::review::hall::Pa;
use crate::behave::review::scrub::Scrub;
use crate::behave::review::show;
use crate::behave::review::song::Song;
use crate::dom;

/// `pa`: the page has its PA key; `scrub`: the moment under a finger that
/// drags along the wave.
#[component]
pub fn Player(
    song: Arc<Song>,
    hall: Hall,
    pa: RwSignal<bool>,
    at: Memo<u64>,
    scrub: RwSignal<Option<u64>>,
) -> impl IntoView {
    let len_ms = song.take.len_ms;
    let clock_s = song.take.clock_s;
    let title = song.take.song.title();
    let t = move || at.try_get().unwrap_or(0);
    let playing = move || {
        let plays = |pa: &Pa| pa.on().then(|| pa.plays());
        let there = hall.pa.try_with(plays).flatten();
        there.unwrap_or_else(|| hall.sound.playing.try_get().unwrap_or(false))
    };
    let label = move || if playing() { "Pause" } else { "Play" };
    let shape = move || {
        if playing() {
            "M6 4h4v16H6zM14 4h4v16h-4z"
        } else {
            "M7 4l13 8-13 8z"
        }
    };
    let wall = Memo::new(move |_| show::wall(clock_s, t()));
    let time = Memo::new(move |_| show::length(t()));
    let of = song.clone();
    let bar = Memo::new(move |_| show::bar_text(show::bar(&of.history, t())));
    let muted = move || hall.muted.try_get().unwrap_or(false);
    let sounds = move || hall.pa.try_with(|pa| pa.sounds(muted()));
    let shut = Memo::new(move |_| hall.pa.try_with(|pa| pa.shut(muted())) == Some(true));
    let waits = Memo::new(move |_| hall.pa.try_with(Pa::waits) == Some(true));
    let more = move || {
        if shut.try_get() == Some(true) {
            " · hold MUTED to open it".to_string()
        } else {
            format!(" · {}", wall.try_get().unwrap_or_default())
        }
    };
    let take = song.take.clone();
    let key = move || {
        let there = pa.try_get().unwrap_or(false);
        there.then(|| view! { <PaKey hall=hall take=take.clone() /> })
    };
    let said = move || {
        let words = hall.pa.try_with(|pa| pa.said().map(str::to_string));
        words.flatten().map(|words| {
            view! { <p class="rv-note said" data-testid="pa-said">{words}</p> }
        })
    };
    // In the hall nothing of it is heard, so nothing is wrong with it.
    let trouble = move || {
        if hall.on() {
            return None;
        }
        hall.sound.trouble.try_get().flatten().map(|why| {
            view! { <p class="rv-note" data-testid="sound-trouble">{why}</p> }
        })
    };
    let missing = show::missing(&song.take)
        .map(|text| view! { <p class="rv-note" data-testid="missing">{text}</p> });
    view! {
        <div class="pl">
            <div class="pl-h">
                <button
                    type="button"
                    class="play"
                    data-testid="play"
                    data-playing=move || playing().to_string()
                    aria-label=label
                    on:click=move |_| hall.toggle()
                >
                    <svg viewBox="0 0 24 24" width="26" height="26">
                        <path fill="currentColor" d=shape></path>
                    </svg>
                </button>
                {key}
                <div class="ti">
                    <b data-testid="song-title">{title}</b>
                    <span
                        class:hall=move || hall.on()
                        class:shut=move || shut.try_get() == Some(true)
                        class:waits=move || waits.try_get() == Some(true)
                        data-testid="wall"
                    >
                        {sounds}
                        <i>{more}</i>
                    </span>
                </div>
                <div class="bar">
                    <b data-testid="bar">{bar}</b>
                    <span>"in the Live set"</span>
                </div>
                <div class="cl">
                    <span data-testid="time">{time}</span>
                    <small>" / " {show::length(len_ms)}</small>
                </div>
            </div>
            <Wave song=song at=at scrub=scrub hall=hall />
            {said}
            {missing}
            {trouble}
        </div>
    }
}

/// PA: the song in the hall instead of here, and back.
#[component]
fn PaKey(hall: Hall, take: ReviewTake) -> impl IntoView {
    let refused = move || hall.pa.try_with(Pa::refused).unwrap_or(false);
    view! {
        <button
            type="button"
            class="pakey"
            class:on=move || hall.on()
            class:no=refused
            data-testid="pa-key"
            aria-label="Play in the hall"
            aria-pressed=move || hall.on().to_string()
            on:click=move |_| hall.press(&take)
        >
            "PA"
        </button>
    }
}

#[component]
fn Wave(song: Arc<Song>, at: Memo<u64>, scrub: RwSignal<Option<u64>>, hall: Hall) -> impl IntoView {
    let len_ms = song.take.len_ms;
    let root = NodeRef::<html::Div>::new();
    let finger = StoredValue::new(Scrub::default());
    let place = move |x: f64| {
        let edges = root
            .try_get_untracked()
            .flatten()?
            .get_bounding_client_rect();
        Some(show::seek(x - edges.left(), edges.width(), len_ms))
    };
    let on_down = move |ev: web_sys::PointerEvent| {
        if !ev.is_primary() {
            return;
        }
        let id = ev.pointer_id();
        let _ = finger.try_update_value(|f| f.down(id, f64::from(ev.client_x())));
        // A finger is captured by the browser itself, a mouse is not.
        if let Some(el) = dom::current_element(&ev) {
            let _ = el.set_pointer_capture(id);
        }
    };
    let on_move = move |ev: web_sys::PointerEvent| {
        let x = f64::from(ev.client_x());
        let there = finger.try_update_value(|f| f.moved(ev.pointer_id(), x));
        if let Some(t) = there.flatten().and_then(place) {
            let _ = scrub.try_set(Some(t));
        }
    };
    let on_up = move |ev: web_sys::PointerEvent| {
        let x = f64::from(ev.client_x());
        let there = finger.try_update_value(|f| f.up(ev.pointer_id(), x));
        if let Some(t) = there.flatten().and_then(place) {
            hall.seek(t);
            let _ = scrub.try_set(None);
        }
    };
    let on_cancel = move |ev: web_sys::PointerEvent| {
        if finger.try_update_value(|f| f.end(ev.pointer_id())) == Some(true) {
            let _ = scrub.try_set(None);
        }
    };
    let played = Memo::new(move |_| show::played(at.try_get().unwrap_or(0), len_ms));
    let bars = song
        .wave
        .iter()
        .enumerate()
        .map(|(nth, height)| {
            let style = format!("height:{:.1}%", height * 100.0);
            let past = move || played.try_get().is_some_and(|played| nth < played);
            view! { <i class:p=past style=style></i> }
        })
        .collect_view();
    let dots = song
        .marks
        .iter()
        .map(|t| {
            let style = show::left(show::along(*t, len_ms));
            view! { <span class="mv" data-testid="dot" style=style></span> }
        })
        .collect_view();
    let cursor = move || show::left(show::along(at.try_get().unwrap_or(0), len_ms));
    view! {
        <div
            class="wave"
            data-testid="wave"
            node_ref=root
            on:pointerdown=on_down
            on:pointermove=on_move
            on:pointerup=on_up
            on:pointercancel=on_cancel
            on:lostpointercapture=on_cancel
        >
            {bars}
            <u data-testid="cursor" style=cursor></u>
            {dots}
        </div>
    }
}
