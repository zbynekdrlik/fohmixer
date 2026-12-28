//! The scene automation on the mixer (#207; the owner's approved mockup
//! `docs/mockups/scenes-v3.html`, frame 2): the column foot's calm line
//! `scene <name> · HH:MM` (the last scene the hub told and when it came, the
//! page's local time) and the mixer's edge flashing green once for a scene
//! that came while the page was open and moved a fader (`scene-flash`, a
//! layer over the surface that takes no touch; `scenes.css`). The texts and
//! the flash's decision are `behave::scenes`. Under the scene's line the one
//! of what goes on (#334, the owner's approved mockup
//! `docs/mockups/happening-v1.html`): `now speech · HH:MM`, or that the
//! review plays a recording in the hall (#344).

use fohmixer_proto::review::hall::{HallPhase, HallState};
use leptos::prelude::*;

use crate::behave::scenes::{foot_text, now_text};
use crate::store::LiveStore;

/// The page's local hours and minutes of a hub UTC ms.
pub(super) fn local_hours_minutes(utc_ms: f64) -> (u32, u32) {
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(utc_ms));
    (date.get_hours(), date.get_minutes())
}

/// The foot's line, once a scene came.
#[component]
pub fn SceneLine() -> impl IntoView {
    let store = expect_context::<LiveStore>();
    move || {
        store
            .scene
            .try_with(|s| {
                s.as_ref().map(|news| {
                    let (h, m) = local_hours_minutes(news.at_ms);
                    foot_text(&news.name, h, m)
                })
            })
            .flatten()
            .map(|text| {
                view! {
                    <div class="scene-line" data-testid="scene-line">
                        {text}
                    </div>
                }
            })
    }
}

/// The foot's line of what goes on, for a hub that says it: empty while
/// neither goes on, its place kept, so no key above it ever moves. While a
/// recording sounds in the hall (#344), whichever page plays it there, it
/// says that: a hub that can play one says this line too, and what it hears
/// meanwhile is the recording.
#[component]
pub fn NowLine() -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let recording = Memo::new(move |_| {
        let phase = |hall: &Option<HallState>| hall.as_ref().map(|hall| hall.phase);
        store.hall.try_with(phase).flatten() == Some(HallPhase::Playing)
    });
    move || {
        if recording.try_get() == Some(true) {
            let line = view! {
                <div class="scene-line now-line hall-line" data-testid="hall-line">
                    "review plays in PA"
                </div>
            };
            return Some(line.into_any());
        }
        store.happening.try_get().flatten().map(|(kind, since_ms)| {
            let (h, m) = local_hours_minutes(since_ms as f64);
            let line = view! {
                <div class="scene-line now-line" data-testid="now-line">
                    {now_text(kind, h, m)}
                </div>
            };
            line.into_any()
        })
    }
}

/// The edge's flash: a new layer for each scene that moved a fader, so its
/// one-time animation starts again.
#[component]
pub fn SceneFlash() -> impl IntoView {
    let store = expect_context::<LiveStore>();
    move || {
        let n = store.scene_flashes.try_get().unwrap_or(0);
        let shown = n > 0;
        shown.then(|| {
            view! { <div class="scene-flash" data-testid="scene-flash" data-flash=n.to_string()></div> }
        })
    }
}
