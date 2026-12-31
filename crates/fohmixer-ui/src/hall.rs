//! HALL's glue (#366): the tablet's own microphone, the browser's filters
//! behind it and what they give, twice a second. It decides nothing:
//! [`crate::behave::hall`] does. One per surface (a context of `Surface`), so
//! it measures on whatever page is open. Sound is never kept and never sent.
//!
//! The parts of a start live on it alone (iemmixer's talkback, whose way this
//! is): a stop while the browser still asks for the microphone frees what
//! that start gets later.

use std::time::Duration;

use js_sys::Reflect;
use leptos::leptos_dom::helpers::IntervalHandle;
use leptos::prelude::*;
use serde_json::{Value, json};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AnalyserNode, AudioContext, AudioContextState, MediaStream, MediaStreamConstraints,
    MediaStreamTrack, MediaStreamTrackState, MediaTrackConstraints,
};

use crate::behave::hall::{KEPT, Level, Mic, READ_MS, a_curve, gone, refused, told, went};
use crate::{diag, dom};

/// What a start made.
struct Parts {
    context: AudioContext,
    track: Option<MediaStreamTrack>,
    /// Whether the browser corrected echoes at the start.
    echo: Option<bool>,
    level: Option<AnalyserNode>,
    reads: Option<IntervalHandle>,
}

impl Parts {
    fn free(self) {
        if let Some(reads) = self.reads {
            reads.clear();
        }
        if let Some(track) = self.track {
            track.stop();
        }
        quiet(self.context.close());
    }
}

struct Inner {
    /// Each start's number: what an older one gets is freed.
    turn: u32,
    parts: Option<Parts>,
    level: Level,
    /// The browser's audio clock at the last read, seconds.
    read: f64,
    samples: Vec<f32>,
    touches: Option<WindowListenerHandle>,
}

/// The page's hall level (a context of `Surface`).
#[derive(Clone, Copy)]
pub struct Hall {
    inner: StoredValue<Inner, LocalStorage>,
    pub mic: RwSignal<Mic>,
    /// The mean of the last ten seconds, dB.
    pub mean: RwSignal<Option<f64>>,
}

/// The browser's own words of `error`: its name and its message.
fn words(error: &JsValue) -> (String, String) {
    let word = |key: &str| {
        Reflect::get(error, &key.into())
            .ok()
            .and_then(|word| word.as_string())
            .unwrap_or_default()
    };
    (word("name"), word("message"))
}

/// Waits for `asked` and drops what comes of it: a refusal nobody hears is a
/// page error.
fn quiet(asked: Result<js_sys::Promise, JsValue>) {
    if let Ok(asked) = asked {
        leptos::task::spawn_local(async move {
            let _ = JsFuture::from(asked).await;
        });
    }
}

/// What the tablet says of `track` under `key`.
fn setting(track: &MediaStreamTrack, key: &str) -> JsValue {
    Reflect::get(&track.get_settings(), &key.into()).unwrap_or(JsValue::UNDEFINED)
}

/// Whether the browser corrects echoes in `track`'s sound now.
fn echo(track: &MediaStreamTrack) -> Option<bool> {
    setting(track, "echoCancellation").as_bool()
}

/// What the tablet says it does to the sound.
fn does(track: &MediaStreamTrack) -> Value {
    let said = |key: &str| setting(track, key);
    json!({
        "echo": echo(track),
        "noise": said("noiseSuppression").as_bool(),
        "gain": said("autoGainControl").as_bool(),
        "rate": said("sampleRate").as_f64(),
    })
}

/// Asks for the plain microphone: nothing that levels or cleans a voice.
async fn microphone() -> Result<MediaStream, (Mic, String)> {
    let insecure = || (Mic::Insecure, "no media devices".to_string());
    let window = web_sys::window().ok_or_else(insecure)?;
    // A page without https has none; the typed getter would not say so.
    let devices = Reflect::get(&window.navigator(), &"mediaDevices".into())
        .ok()
        .filter(JsValue::is_object)
        .map(JsCast::unchecked_into::<web_sys::MediaDevices>)
        .ok_or_else(insecure)?;
    let plain = MediaTrackConstraints::new();
    plain.set_echo_cancellation_bool(false);
    plain.set_noise_suppression_bool(false);
    plain.set_auto_gain_control_bool(false);
    let wanted = MediaStreamConstraints::new();
    wanted.set_audio_media_track_constraints(&plain);
    let told = |error: JsValue| {
        let (name, message) = words(&error);
        (refused(&name), format!("{name}: {message}"))
    };
    let asked = devices
        .get_user_media_with_constraints(&wanted)
        .map_err(told)?;
    let stream = JsFuture::from(asked).await.map_err(told)?;
    stream
        .dyn_into()
        .map_err(|_| (Mic::Failed, "no stream".to_string()))
}

/// The filters and the level behind `stream`. The way ends in a silent gain:
/// an older Safari runs only what leads to the loudspeaker.
fn behind(context: &AudioContext, stream: &MediaStream) -> Result<AnalyserNode, JsValue> {
    let source = context.create_media_stream_source(stream)?;
    let mut last: web_sys::AudioNode = source.into();
    for part in a_curve(f64::from(context.sample_rate())) {
        let list = |numbers: [f64; 3]| -> js_sys::Array {
            numbers.into_iter().map(JsValue::from_f64).collect()
        };
        let filter = context.create_iir_filter(&list(part.b), &list(part.a))?;
        last.connect_with_audio_node(&filter)?;
        last = filter.into();
    }
    let level = context.create_analyser()?;
    level.set_fft_size(KEPT);
    last.connect_with_audio_node(&level)?;
    let silent = context.create_gain()?;
    silent.gain().set_value(0.0);
    level.connect_with_audio_node(&silent)?;
    silent.connect_with_audio_node(&context.destination())?;
    Ok(level)
}

impl Hall {
    pub fn start() -> Self {
        let me = Self {
            inner: StoredValue::new_local(Inner {
                turn: 0,
                parts: None,
                level: Level::default(),
                read: 0.0,
                samples: vec![0.0; KEPT as usize],
                touches: None,
            }),
            mic: RwSignal::new(Mic::Off),
            mean: RwSignal::new(None),
        };
        // Once iOS stood the page's audio still, it runs again only from a
        // user's gesture on: the lift of any finger.
        let touches = window_event_listener_untyped("pointerup", move |_| me.touched());
        let _ = me.inner.try_update_value(|i| i.touches = Some(touches));
        me
    }

    /// The surface goes.
    pub fn stop(self) {
        let touches = self.inner.try_update_value(|i| i.touches.take()).flatten();
        if let Some(touches) = touches {
            touches.remove();
        }
        self.free();
    }

    /// The key's tap: the only way the microphone comes on. Never by itself
    /// after a reload: iOS may ask again, over the faders.
    pub fn tap(self) {
        if self.mic.try_get_untracked().is_some_and(Mic::is_on) {
            self.free();
            self.goes(Mic::Off, None, &Value::Null);
        } else {
            self.begin();
        }
    }

    fn touched(self) {
        let _ = self.inner.try_with_value(|i| {
            if let Some(parts) = &i.parts
                && parts.context.state() != AudioContextState::Running
            {
                quiet(parts.context.resume());
            }
        });
    }

    /// Lets go of the microphone, and of one that is still asked for.
    fn free(self) {
        let parts = self.inner.try_update_value(|i| {
            i.turn += 1;
            i.level = Level::default();
            i.parts.take()
        });
        if let Some(parts) = parts.flatten() {
            parts.free();
        }
    }

    fn goes(self, mic: Mic, why: Option<&str>, did: &Value) {
        diag::record(&went(dom::epoch_now(), mic, why, did));
        let _ = self.mean.try_set(None);
        let _ = self.mic.try_set(mic);
    }

    fn begin(self) {
        self.free();
        self.goes(Mic::Starting, None, &Value::Null);
        let context = match AudioContext::new() {
            Ok(context) => context,
            Err(error) => {
                self.goes(Mic::Failed, Some(&words(&error).1), &Value::Null);
                return;
            }
        };
        quiet(context.resume());
        let turn = self.inner.try_update_value(|i| {
            i.parts = Some(Parts {
                context,
                track: None,
                echo: None,
                level: None,
                reads: None,
            });
            i.turn
        });
        let Some(turn) = turn else { return };
        leptos::task::spawn_local(async move {
            match microphone().await {
                Ok(stream) => self.came(turn, &stream),
                Err((mic, why)) => self.fails(turn, mic, &why),
            }
        });
    }

    fn fails(self, turn: u32, mic: Mic, why: &str) {
        if self.is_turn(turn) {
            self.free();
            self.goes(mic, Some(why), &Value::Null);
        }
    }

    fn is_turn(self, turn: u32) -> bool {
        self.inner.try_with_value(|i| i.turn == turn) == Some(true)
    }

    fn came(self, turn: u32, stream: &MediaStream) {
        let track = stream.get_audio_tracks().get(0);
        let Ok(track) = track.dyn_into::<MediaStreamTrack>() else {
            self.fails(turn, Mic::Failed, "no track");
            return;
        };
        if !self.is_turn(turn) {
            track.stop();
            return;
        }
        let did = does(&track);
        let reads = set_interval_with_handle(
            move || self.read(turn),
            Duration::from_millis(READ_MS.into()),
        )
        .ok();
        let made = self.inner.try_update_value(|i| {
            let parts = i.parts.as_mut()?;
            parts.echo = echo(&track);
            parts.track = Some(track);
            parts.reads = reads;
            let level = behind(&parts.context, stream);
            i.read = parts.context.current_time();
            Some(level.map(|level| parts.level = Some(level)))
        });
        match made.flatten() {
            Some(Err(error)) => self.fails(turn, Mic::Failed, &words(&error).1),
            Some(Ok(())) => self.goes(Mic::On, None, &did),
            None => {}
        }
    }

    /// Twice a second: what the microphone gave since the last read.
    fn read(self, turn: u32) {
        if !self.is_turn(turn) {
            return;
        }
        let (mut ended, mut why) = (false, None);
        let (mut mean, mut ten) = (None, None);
        let _ = self.inner.try_update_value(|i| {
            let Some(parts) = &i.parts else { return };
            let (Some(track), Some(level)) = (&parts.track, &parts.level) else {
                return;
            };
            ended = track.ready_state() == MediaStreamTrackState::Ended;
            why = gone(ended, track.muted(), (parts.echo, echo(track)));
            let now = parts.context.current_time();
            if why.is_some() {
                i.level = Level::default();
            } else {
                level.get_float_time_domain_data(&mut i.samples);
                let rate = f64::from(parts.context.sample_rate());
                i.level.read(&i.samples, i.read, now, rate);
            }
            i.read = now;
            mean = i.level.mean();
            ten = i.level.told();
        });
        if let Some(ten) = ten {
            diag::record(&told(dom::epoch_now(), ten));
        }
        if ended {
            self.free();
        }
        let found = self
            .mic
            .try_get_untracked()
            .and_then(|mic| mic.found(why.is_some()));
        if let Some(mic) = found {
            self.goes(mic, why, &Value::Null);
        }
        if self.mean.try_get_untracked() != Some(mean) {
            let _ = self.mean.try_set(mean);
        }
    }
}
