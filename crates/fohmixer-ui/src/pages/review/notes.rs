//! Under the strips: the faders' moves in this song and the three cards of
//! what may have made its sound.

use std::sync::Arc;

use leptos::html;
use leptos::prelude::*;

use crate::behave::review::causes::{Card, Off};
use crate::behave::review::moves::current;
use crate::behave::review::show;
use crate::behave::review::song::Song;
use crate::dom;

#[component]
pub fn Notes(song: Arc<Song>, at: Memo<u64>) -> impl IntoView {
    let cards = song
        .causes
        .iter()
        .map(|(title, card)| cause(title, card))
        .collect_view();
    view! {
        <div class="lower">
            <Moves song=song at=at />
            <div class="why">{cards}</div>
        </div>
    }
}

#[component]
fn Moves(song: Arc<Song>, at: Memo<u64>) -> impl IntoView {
    let of = song.clone();
    let now = Memo::new(move |_| current(&of.moves, at.try_get()?));
    let list = NodeRef::<html::Div>::new();
    // A list longer than its box follows the song.
    Effect::new(move |_| {
        let Some((Some(nth), Some(list))) = now.try_get().zip(list.try_get()) else {
            return;
        };
        if let Some(row) = dom::child(&list, &format!("li:nth-child({})", nth + 1)) {
            let middle = (list.client_height() - row.offset_height()) / 2;
            list.set_scroll_top(row.offset_top() - middle);
        }
    });
    let rows = song
        .moves
        .iter()
        .enumerate()
        .map(|(nth, one)| {
            let lit = move || now.try_get().flatten() == Some(nth);
            let way = format!("{} → {}", show::level(one.from), show::level(one.to));
            view! {
                <li class:now=lit data-testid="move">
                    <span>{show::length(one.t)}</span>
                    <b>{one.label.clone()}</b>
                    <em>{way}</em>
                    <small>{one.by.text()}</small>
                </li>
            }
        })
        .collect_view();
    let none = song
        .moves
        .is_empty()
        .then(|| view! { <p data-testid="no-moves">"nobody moved a fader"</p> });
    view! {
        <div class="mvs" data-testid="moves" node_ref=list>
            <h4>"FADER MOVES IN THIS SONG"</h4>
            <ul>{rows}</ul>
            {none}
        </div>
    }
}

fn cause(title: &'static str, card: &Card) -> impl IntoView + use<> {
    let off = card
        .off
        .iter()
        .enumerate()
        .map(|(nth, one)| {
            let Off {
                before,
                bold,
                after,
            } = one.clone();
            let between = if nth == 0 { "" } else { " · " };
            view! {
                {between}
                {before}
                " "
                <b>{bold}</b>
                " "
                {after}
            }
        })
        .collect_view();
    let off = (!card.off.is_empty()).then(|| view! { <p class="off">{off}</p> });
    let calm = card
        .calm
        .iter()
        .map(|line| view! { <p>{line.clone()}</p> })
        .collect_view();
    view! {
        <div data-testid="cause">
            <h4>{title}</h4>
            {off}
            {calm}
        </div>
    }
}
