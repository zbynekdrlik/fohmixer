//! Under the strips: what the engineer changed in this song, a line a fader,
//! and the few sentences on what else made its sound. A tap on a line plays
//! from there.

use std::sync::Arc;

use leptos::html;
use leptos::prelude::*;

use super::hall::Hall;
use crate::behave::review::changed::{CURVE, Line};
use crate::behave::review::show;
use crate::behave::review::song::Song;
use crate::dom;

#[component]
pub fn Notes(song: Arc<Song>, hall: Hall, at: Memo<u64>) -> impl IntoView {
    let len_ms = song.take.len_ms;
    let lines = song
        .changed
        .iter()
        .map(|line| view! { <Change line=line.clone() len_ms=len_ms hall=hall at=at /> })
        .collect_view();
    let hint = (!song.changed.is_empty()).then(|| view! { <span>"tap = play from there"</span> });
    let said = song
        .said
        .iter()
        .map(|words| view! { <p data-testid="said">{words.clone()}</p> })
        .collect_view();
    view! {
        <section class="eng" data-testid="changed">
            <h4>"WHAT THE ENGINEER CHANGED" {hint}</h4>
            {lines}
            {said}
        </section>
    }
}

/// A fader's line: its name, its way through the song against its home, and
/// the words. On the way a tap plays from the place under it, anywhere else
/// from where the change in words begins.
#[component]
fn Change(line: Line, len_ms: u64, hall: Hall, at: Memo<u64>) -> impl IntoView {
    let begins = line.at;
    let way = NodeRef::<html::Span>::new();
    let play = move |ev: web_sys::MouseEvent| {
        let way = way.try_get_untracked().flatten();
        let at = (f64::from(ev.client_x()), f64::from(ev.client_y()));
        let on_way = way.and_then(|way| show::tapped(dom::edges(&way), at, ev.detail()));
        let there = on_way.map(|(x, width)| show::seek(x, width, len_ms));
        hall.play_from(there.unwrap_or(begins));
    };
    let (wide, high) = CURVE;
    let points = line.points();
    let home = high / 2;
    let area = format!("0,{home} {points} {wide},{home}");
    let cursor = move || show::left(show::along(at.try_get().unwrap_or(0), len_ms));
    view! {
        <button type="button" class="er" data-testid="change" on:click=play>
            <b>{line.label}</b>
            <span class="way" data-testid="way" node_ref=way>
                <svg viewBox=format!("0 0 {wide} {high}") preserveAspectRatio="none">
                    <path class="home" d=format!("M0 {home}H{wide}")></path>
                    <polygon points=area></polygon>
                    <polyline points=points></polyline>
                </svg>
                <u style=cursor></u>
            </span>
            <em>
                <b>{line.what}</b>
                " "
                {line.when}
            </em>
        </button>
    }
}
