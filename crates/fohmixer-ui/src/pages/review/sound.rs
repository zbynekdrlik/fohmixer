//! A recording's sound: the browser's own player, and behind it the gain
//! that makes it as loud as it was in the hall (iPadOS ignores the player's
//! own volume). Its place is the page's one clock.

use fohmixer_proto::review::reads;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AudioContext, GainNode, HtmlAudioElement, MediaError};

use crate::behave::review::show;
use crate::dom;

/// How fast the gain follows, seconds: a mute without a click.
const FOLLOW_S: f64 = 0.015;
const OGG_OPUS: &str = "audio/ogg; codecs=opus";
/// What the page hears of the player.
const EVENTS: [&str; 5] = ["play", "pause", "ended", "error", "loadstart"];

struct Inner {
    audio: HtmlAudioElement,
    /// From the first press of play on: a browser lets a page sound only in
    /// a user's gesture.
    out: Option<(AudioContext, GainNode)>,
    gain: f64,
}

/// The page's player.
#[derive(Clone, Copy)]
pub struct Sound {
    inner: StoredValue<Option<Inner>, LocalStorage>,
    pub playing: RwSignal<bool>,
    /// Why it does not sound.
    pub trouble: RwSignal<Option<&'static str>>,
}

impl Sound {
    pub fn new() -> Self {
        let sound = Self {
            inner: StoredValue::new_local(None),
            playing: RwSignal::new(false),
            trouble: RwSignal::new(None),
        };
        // The player is never in the page and its events outlive the view
        // (`leptos-view-macro.md`): their handler belongs to the browser.
        if let Ok(audio) = HtmlAudioElement::new() {
            audio.set_preload("auto");
            let hear = Closure::<dyn FnMut()>::new(move || sound.hear()).into_js_value();
            for event in EVENTS {
                let _ = audio.add_event_listener_with_callback(event, hear.unchecked_ref());
            }
            let _ = sound.inner.try_set_value(Some(Inner {
                audio,
                out: None,
                gain: 1.0,
            }));
        }
        on_cleanup(move || sound.close());
        sound
    }

    /// Something happened to the player.
    fn hear(self) {
        let now = self.inner.try_with_value(|inner| {
            let audio = &inner.as_ref()?.audio;
            Some((!audio.paused(), trouble(audio)))
        });
        if let Some(Some((playing, trouble))) = now {
            let _ = self.playing.try_set(playing);
            let _ = self.trouble.try_set(trouble);
        }
    }

    /// Opens a recording's sound at its beginning; `play`: and plays it.
    pub fn open(self, file: &str, play: bool) {
        let url = format!("{}?file={file}", reads::SOUND);
        let _ = self.inner.try_with_value(|inner| {
            if let Some(inner) = inner {
                inner.audio.set_src(&url);
            }
        });
        if play {
            self.play();
        }
    }

    /// Play or pause, in the press itself.
    pub fn toggle(self) {
        let paused = self
            .inner
            .try_with_value(|inner| inner.as_ref().is_some_and(|inner| inner.audio.paused()));
        if paused == Some(true) {
            let _ = self.inner.try_update_value(|inner| {
                if let Some(inner) = inner {
                    inner.wake();
                }
            });
            self.play();
        } else {
            self.pause();
        }
    }

    pub fn pause(self) {
        let _ = self.inner.try_with_value(|inner| {
            if let Some(inner) = inner {
                let _ = inner.audio.pause();
            }
        });
    }

    fn play(self) {
        let asked = self.inner.try_with_value(|inner| {
            let audio = &inner.as_ref()?.audio;
            // A file that failed is asked for again.
            if audio.error().is_some() {
                audio.load();
            }
            audio.play().ok()
        });
        let Some(Some(asked)) = asked else { return };
        // It is refused when the file fails (the `error` event says so) and
        // when another song or a pause comes before it began.
        leptos::task::spawn_local(async move {
            if let Err(why) = JsFuture::from(asked).await {
                dom::log(&format!("the recording did not start: {why:?}"));
            }
        });
    }

    /// Where the player is, ms.
    pub fn now(self) -> u64 {
        self.inner
            .try_with_value(|inner| {
                let at = inner
                    .as_ref()
                    .map_or(0.0, |inner| inner.audio.current_time());
                (at * 1000.0) as u64
            })
            .unwrap_or(0)
    }

    pub fn seek(self, t: u64) {
        let _ = self.inner.try_with_value(|inner| {
            if let Some(inner) = inner {
                inner.audio.set_current_time(t as f64 / 1000.0);
            }
        });
    }

    /// How loud it is now, 0 to 1.
    pub fn gain(self, gain: f64) {
        let _ = self.inner.try_update_value(|inner| {
            if let Some(inner) = inner {
                inner.follow(gain);
            }
        });
    }

    fn close(self) {
        let _ = self.inner.try_update_value(|inner| {
            if let Some(inner) = inner.take() {
                let _ = inner.audio.pause();
                let _ = inner.audio.remove_attribute("src");
                if let Some((context, _)) = inner.out {
                    let _ = context.close();
                }
            }
        });
    }
}

impl Inner {
    /// Makes the way out at the first press, and wakes it at every other (a
    /// phone call stops it).
    fn wake(&mut self) {
        if self.out.is_none() {
            self.out = way_out(&self.audio, self.gain)
                .map_err(|why| dom::error(&format!("no sound for the recording: {why:?}")))
                .ok();
        }
        if let Some((context, _)) = &self.out {
            let _ = context.resume();
        }
    }

    fn follow(&mut self, gain: f64) {
        if self.gain == gain {
            return;
        }
        self.gain = gain;
        if let Some((context, node)) = &self.out {
            let now = context.current_time();
            let _ = node.gain().set_target_at_time(gain as f32, now, FOLLOW_S);
        }
    }
}

fn way_out(
    audio: &HtmlAudioElement,
    gain: f64,
) -> Result<(AudioContext, GainNode), wasm_bindgen::JsValue> {
    let context = AudioContext::new()?;
    let node = context.create_gain()?;
    node.gain().set_value(gain as f32);
    context
        .create_media_element_source(audio)?
        .connect_with_audio_node(&node)?;
    node.connect_with_audio_node(&context.destination())?;
    Ok((context, node))
}

fn trouble(audio: &HtmlAudioElement) -> Option<&'static str> {
    let error = audio.error()?;
    let unknown = error.code() == MediaError::MEDIA_ERR_SRC_NOT_SUPPORTED
        && audio.can_play_type(OGG_OPUS).is_empty();
    Some(show::silent(unknown))
}
