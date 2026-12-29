//! A recording's sound: the browser's own player, and behind it the gain
//! that makes it as loud as it was in the hall (iPadOS ignores the player's
//! own volume). Its place is the page's one clock.

use fohmixer_proto::review::reads;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AudioContext, GainNode, HtmlAudioElement, HtmlMediaElement, MediaError};

use crate::behave::review::show;
use crate::dom;
use fohmixer_proto::review::heard::Heard;

/// How fast the gain follows, seconds: a mute without a click.
const FOLLOW_S: f64 = 0.015;
const OGG_OPUS: &str = "audio/ogg; codecs=opus";
/// What the page hears of the player; `timeupdate` comes some four times a
/// second while it plays, in the background too, where no frame does.
const EVENTS: [&str; 7] = [
    "loadstart",
    "loadedmetadata",
    "play",
    "pause",
    "ended",
    "error",
    "timeupdate",
];

struct Inner {
    audio: HtmlAudioElement,
    /// From the first press of play on: a browser lets a page sound only in
    /// a user's gesture.
    out: Option<(AudioContext, GainNode)>,
    /// Where it is to begin, seconds, until the browser knows the file: a
    /// place set before that keeps WebKit's player there for good
    /// (`show::begin`).
    begin: Option<f64>,
    /// How loud the recording was in the hall, and is now.
    heard: Option<Heard>,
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
                begin: None,
                heard: None,
                gain: 1.0,
            }));
        }
        on_cleanup(move || sound.close());
        sound
    }

    /// Something happened to the player.
    fn hear(self) {
        let _ = self.inner.try_update_value(|inner| {
            if let Some(inner) = inner {
                inner.goes_to_begin();
            }
        });
        self.follow();
        let now = self.inner.try_with_value(|inner| {
            let inner = inner.as_ref()?;
            Some((inner.plays(), trouble(&inner.audio)))
        });
        if let Some(Some((playing, trouble))) = now {
            if self.playing.try_get_untracked() != Some(playing) {
                let _ = self.playing.try_set(playing);
            }
            if self.trouble.try_get_untracked() != Some(trouble) {
                let _ = self.trouble.try_set(trouble);
            }
        }
    }

    /// Opens a recording's sound at its beginning, as loud as it was
    /// `heard`; `play`: and plays it.
    pub fn open(self, file: &str, heard: Heard, play: bool) {
        let url = format!("{}?file={file}", reads::SOUND);
        let _ = self.inner.try_update_value(|inner| {
            if let Some(inner) = inner {
                inner.audio.set_src(&url);
                inner.begin = None;
                inner.heard = Some(heard);
            }
        });
        self.follow();
        if play {
            self.play();
        }
    }

    /// Play or pause, in the press itself.
    pub fn toggle(self) {
        let plays = self
            .inner
            .try_with_value(|inner| inner.as_ref().is_some_and(Inner::plays));
        if plays == Some(false) {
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

    /// The page is seen again: what stopped its way out (a call, the
    /// background) is over.
    pub fn wake(self) {
        let _ = self.inner.try_with_value(|inner| {
            if let Some((context, _)) = inner.as_ref().and_then(|inner| inner.out.as_ref()) {
                let _ = context.resume();
            }
        });
    }

    pub fn pause(self) {
        let _ = self.inner.try_with_value(|inner| {
            if let Some(inner) = inner {
                let _ = inner.audio.pause();
            }
        });
    }

    fn play(self) {
        let asked = self.inner.try_update_value(|inner| {
            let inner = inner.as_mut()?;
            // A file that failed is asked for again, from where it stood.
            if inner.audio.error().is_some() {
                inner.begin = show::begin(inner.place());
                inner.audio.load();
            }
            inner.audio.play().ok()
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
        let at = self
            .inner
            .try_with_value(|inner| inner.as_ref().map_or(0.0, Inner::place));
        (at.unwrap_or(0.0) * 1000.0) as u64
    }

    pub fn seek(self, t: u64) {
        let _ = self.inner.try_update_value(|inner| {
            if let Some(inner) = inner {
                let at = t as f64 / 1000.0;
                if inner.knows() {
                    inner.begin = None;
                    inner.audio.set_current_time(at);
                } else {
                    inner.begin = show::begin(at);
                }
            }
        });
    }

    /// Plays from `t`, in the press itself.
    pub fn play_from(self, t: u64) {
        self.seek(t);
        let plays = self
            .inner
            .try_with_value(|inner| inner.as_ref().is_some_and(Inner::plays));
        if plays == Some(false) {
            self.toggle();
        }
    }

    /// As loud as it was in the hall at the player's place.
    pub fn follow(self) {
        let now = self.now();
        let _ = self.inner.try_update_value(|inner| {
            if let Some(inner) = inner {
                let gain = inner.heard.as_ref().map(|heard| heard.at(now));
                inner.goes(gain.unwrap_or(1.0));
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
    fn plays(&self) -> bool {
        show::plays(self.audio.paused(), self.audio.error().is_some())
    }

    /// Where the player is, seconds.
    fn place(&self) -> f64 {
        self.begin.unwrap_or_else(|| self.audio.current_time())
    }

    /// Whether the browser knows the file.
    fn knows(&self) -> bool {
        self.audio.ready_state() != HtmlMediaElement::HAVE_NOTHING
    }

    fn goes_to_begin(&mut self) {
        if !self.knows() {
            return;
        }
        if let Some(at) = self.begin.take() {
            self.audio.set_current_time(at);
        }
    }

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

    fn goes(&mut self, gain: f64) {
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
