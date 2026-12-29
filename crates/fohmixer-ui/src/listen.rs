//! Listen's glue (#210 phase 2): the audio socket to the hub's `/ws/audio`,
//! the player (`wstack_listen::play`, #325) and the signals the 🎧 key and the
//! column foot read. It decides nothing: [`crate::behave::listen::Listen`]
//! does, and this carries its acts out. One per surface (a context of
//! `Surface`), so listening goes on while the detail closes and the foot says
//! so.

use std::time::Duration;

use fohmixer_proto::client::LiveCommand;
use fohmixer_proto::layout::Strip;
use fohmixer_proto::listen::AudioServerMsg;
use leptos::leptos_dom::helpers::IntervalHandle;
use leptos::prelude::*;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wstack_listen::play;
use wstack_listen::rules::{self, AGAIN_MS, Phase, SILENT_MS, VOLUME, gain};

use crate::behave::label::shown_label;
use crate::behave::listen::{
    Act, Listen, Target, TrackName, name_of, patience, state_name, track_name,
};
use crate::components::buttons::anchor_name;
use crate::store::LiveStore;
use crate::{diag, dom, net};

/// How often the flight recorder gets how the playing goes.
const REPORT: Duration = Duration::from_secs(10);

/// The label a strip's channel shows.
fn label_of(strip: &Strip) -> String {
    shown_label(strip.label.as_deref(), &anchor_name(&strip.binding))
}

/// What the key and the foot show.
#[derive(Debug, Clone, PartialEq)]
pub struct ListenView {
    pub phase: Phase,
    pub lit: bool,
    pub label: Option<String>,
}

fn view_of(machine: &Listen) -> ListenView {
    ListenView {
        phase: machine.phase().clone(),
        lit: machine.is_on(),
        label: machine.label().map(str::to_string),
    }
}

struct AudioSocket {
    ws: web_sys::WebSocket,
    /// When the hub last said something, and whether it ever did.
    last: f64,
    has_spoken: bool,
    _on_open: Closure<dyn FnMut()>,
    _on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
    _on_close: Closure<dyn FnMut(web_sys::CloseEvent)>,
}

impl AudioSocket {
    /// Closes it without its close handler (a close the page made is no
    /// lost socket).
    fn close(self) {
        self.ws.set_onclose(None);
        self.ws.set_onmessage(None);
        self.ws.set_onopen(None);
        let _ = self.ws.close();
    }
}

struct Inner {
    machine: Listen,
    socket: Option<AudioSocket>,
    /// Each socket's number: a late event of an older one does nothing.
    number: u64,
    stopped: bool,
    /// The window's listeners that resume a suspended player (removed at
    /// `stop`).
    resumers: Vec<WindowListenerHandle>,
    /// While the player runs.
    reports: Option<IntervalHandle>,
}

/// The page's listening (a context of `Surface`).
#[derive(Clone, Copy)]
pub struct Listener {
    inner: StoredValue<Inner, LocalStorage>,
    pub view: RwSignal<ListenView>,
    /// The volume's place, 0 to 1 (`wstack_listen::rules::gain`).
    pub volume: RwSignal<f64>,
}

impl Listener {
    pub fn start() -> Self {
        play::set_gain(gain(VOLUME));
        let me = Self {
            inner: StoredValue::new_local(Inner {
                machine: Listen::default(),
                socket: None,
                number: 0,
                stopped: false,
                resumers: Vec::new(),
                reports: None,
            }),
            view: RwSignal::new(view_of(&Listen::default())),
            volume: RwSignal::new(VOLUME),
        };
        // iOS suspends a page's audio when the page is hidden or the screen
        // locks, and only a user's gesture resumes it: the page shown again
        // and every lift of a finger ask the player to resume (it does
        // nothing while it plays or is stopped).
        let resumers = vec![
            window_event_listener_untyped("visibilitychange", |_| play::resume()),
            window_event_listener_untyped("pointerup", |_| play::resume()),
        ];
        let _ = me.inner.try_update_value(|i| i.resumers = resumers);
        me
    }

    /// The surface goes: the socket closes, the player stops.
    pub fn stop(self) {
        self.report(None);
        let Some((socket, resumers, reports)) = self.inner.try_update_value(|i| {
            i.stopped = true;
            (
                i.socket.take(),
                std::mem::take(&mut i.resumers),
                i.reports.take(),
            )
        }) else {
            return;
        };
        for handle in resumers {
            handle.remove();
        }
        if let Some(socket) = socket {
            socket.close();
        }
        if let Some(reports) = reports {
            reports.clear();
        }
        play::stop();
    }

    /// The volume moved.
    pub fn set_volume(self, pos: f64) {
        let _ = self.volume.try_set(pos);
        play::set_gain(gain(pos));
    }

    /// The 🎧 key's tap on the detail of `strip`: the machine decides
    /// (stop, or start: the player starts here, inside the gesture, the socket
    /// opens, and the strip's track is asked for).
    pub fn tap(self, store: LiveStore, strip: &Strip) {
        let label = label_of(strip);
        if let Some(Some(n)) = self.run("tap", move |m| m.tap(label, play::can())) {
            self.resolve(store, strip, n);
        }
    }

    /// The detail shows `strip` now: while listening, its track is asked
    /// for and followed.
    pub fn follow(self, store: LiveStore, strip: &Strip) {
        if self.inner.try_with_value(|i| i.machine.is_on()) != Some(true) {
            return;
        }
        let label = label_of(strip);
        if let Some(Some(n)) = self.run("follow", move |m| (Vec::new(), m.follow(label))) {
            self.resolve(store, strip, n);
        }
    }

    /// Answers ask `n` with `strip`'s target: at once for a track by name,
    /// after Live's answer for one by place (none: nothing to listen to).
    fn resolve(self, store: LiveStore, strip: &Strip, n: u64) {
        let instance = strip.binding.instance.clone();
        let label = label_of(strip);
        let make = move |track: Option<String>| {
            track.map(|track| Target {
                instance: instance.clone(),
                track,
                label,
            })
        };
        match track_name(&strip.binding) {
            TrackName::Known(name) => self.answer(n, make(Some(name))),
            TrackName::None => self.answer(n, None),
            TrackName::Read(path) => {
                let read = LiveCommand {
                    target: Value::String(path),
                    name: "get_prop".to_string(),
                    args: json!({ "prop": "name" }),
                };
                store.cmd(
                    &strip.binding.instance,
                    vec![read],
                    Some(Box::new(move |outcome: Result<Vec<Value>, String>| {
                        self.answer(n, make(name_of(&outcome)));
                    })),
                );
            }
        }
    }

    fn answer(self, n: u64, target: Option<Target>) {
        self.run("answer", move |m| (m.answer(n, target), ()));
    }

    /// Runs one step of the machine (its acts and whatever else it
    /// returns), records it, shows it and carries out its acts.
    fn run<R>(self, what: &str, step: impl FnOnce(&mut Listen) -> (Vec<Act>, R)) -> Option<R> {
        let (acts, out, view, before) = self.inner.try_update_value(|i| {
            let before = i.machine.want().cloned();
            let (acts, out) = step(&mut i.machine);
            (acts, out, view_of(&i.machine), before)
        })?;
        self.record(None, |phase, track| {
            diag::trace::listen(dom::epoch_now(), what, phase, track)
        });
        self.show(view);
        for act in acts {
            self.act(act, before.as_ref());
        }
        Some(out)
    }

    /// What comes fifty times a second: recorded, shown and carried out only
    /// when the phase is another one then.
    fn hear(self, step: impl FnOnce(&mut Listen) -> Vec<Act>) {
        let new = self.inner.try_update_value(|i| {
            let phase = i.machine.phase().clone();
            let before = i.machine.want().cloned();
            let acts = step(&mut i.machine);
            (*i.machine.phase() != phase).then(|| (acts, view_of(&i.machine), before))
        });
        if let Some(Some((acts, view, before))) = new {
            self.record(None, |phase, track| {
                diag::trace::listen(dom::epoch_now(), "sound", phase, track)
            });
            self.show(view);
            for act in acts {
                self.act(act, before.as_ref());
            }
        }
    }

    /// The hub said that it is there, and nothing more.
    fn is_there(self) {
        self.hear(|m| {
            m.heard();
            Vec::new()
        });
    }

    /// An event of `heard`, else of the track wanted.
    fn record(
        self,
        heard: Option<&Target>,
        event: impl FnOnce(&str, Option<(&str, &str)>) -> Value,
    ) {
        let _ = self.inner.try_with_value(|i| {
            let m = &i.machine;
            let track = heard
                .or(m.want())
                .map(|t| (t.instance.as_str(), t.track.as_str()));
            diag::record(&event(state_name(m.phase()), track));
        });
    }

    fn show(self, view: ListenView) {
        if self.view.try_with_untracked(|v| *v != view) == Some(true) {
            let _ = self.view.try_set(view);
        }
    }

    /// How the playing of `heard` went, else how that of the track wanted
    /// goes: for whoever reads afterwards why it was heard badly.
    fn report(self, heard: Option<&Target>) {
        if let Some(stats) = play::stats() {
            self.record(heard, |phase, track| {
                diag::trace::listen_stats(dom::epoch_now(), phase, track, &stats)
            });
        }
    }

    /// `before`: the track wanted before the step that said so.
    fn act(self, act: Act, before: Option<&Target>) {
        match act {
            Act::Line(rules::Act::Play) => {
                play::start();
                let reports = set_interval_with_handle(move || self.report(None), REPORT).ok();
                let _ = self.inner.try_update_value(|i| i.reports = reports);
            }
            Act::Line(rules::Act::Silence) => {
                self.report(before);
                let reports = self.inner.try_update_value(|i| i.reports.take()).flatten();
                if let Some(reports) = reports {
                    reports.clear();
                }
                play::stop();
            }
            Act::Line(rules::Act::Open) => self.open(),
            Act::Line(rules::Act::OpenAgain(turn)) => {
                set_timeout(
                    move || {
                        if self.is_due(turn) {
                            self.reopen(turn);
                        }
                    },
                    Duration::from_millis(AGAIN_MS.into()),
                );
            }
            Act::Line(rules::Act::Close) => {
                let socket = self.inner.try_update_value(|i| i.socket.take()).flatten();
                if let Some(socket) = socket {
                    socket.close();
                }
            }
            Act::Send(msg) => {
                let text = serde_json::to_string(&msg).unwrap_or_default();
                let sent = self
                    .inner
                    .try_with_value(|i| i.socket.as_ref().map(|s| s.ws.send_with_str(&text)))
                    .flatten();
                if let Some(Err(e)) = sent {
                    dom::log(&format!(
                        "listen: the audio socket refused a message: {e:?}"
                    ));
                }
            }
        }
    }

    fn is_due(self, turn: u32) -> bool {
        self.inner
            .try_with_value(|i| !i.stopped && i.machine.is_due(turn))
            .unwrap_or(false)
    }

    /// Opens the lost socket again, unless the login is over (#321): the
    /// hub would refuse it, an error on the console, and the surface goes
    /// as soon as the hub's own socket has asked too. An answer that does not
    /// come, over a connection that died too, is not waited for.
    fn reopen(self, turn: u32) {
        let open = move |is_in: bool| {
            let opens = self
                .inner
                .try_update_value(|i| !i.stopped && i.machine.opens_again(turn, is_in));
            if opens == Some(true) {
                self.open();
            }
        };
        set_timeout(move || open(true), Duration::from_millis(SILENT_MS.into()));
        leptos::task::spawn_local(async move {
            open(!matches!(wstack_login::page::who().await, Ok(None)));
        });
    }

    fn open(self) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let location = window.location();
        if self.inner.try_with_value(|i| i.stopped) != Some(false) {
            return;
        }
        let url = net::audio_url(
            &location.protocol().unwrap_or_default(),
            &location.host().unwrap_or_default(),
        );
        let ws = match web_sys::WebSocket::new(&url) {
            Ok(ws) => ws,
            Err(e) => {
                dom::log(&format!("listen: cannot open the audio socket: {e:?}"));
                self.run("close", |m| (m.closed(), ()));
                return;
            }
        };
        ws.set_binary_type(web_sys::BinaryType::Arraybuffer);
        let Some(number) = self.inner.try_update_value(|i| {
            i.number += 1;
            i.number
        }) else {
            return;
        };
        let on_open = Closure::wrap(Box::new(move || {
            if self.is_mine(number) {
                dom::log("listen: the audio socket opened");
                self.run("open", |m| (m.opened(), ()));
            }
        }) as Box<dyn FnMut()>);
        let on_message = Closure::wrap(Box::new(move |event: web_sys::MessageEvent| {
            if !self.is_mine(number) {
                return;
            }
            let _ = self.inner.try_update_value(|i| {
                if let Some(socket) = i.socket.as_mut() {
                    socket.last = dom::now();
                    socket.has_spoken = true;
                }
            });
            let data = event.data();
            if let Some(text) = data.as_string() {
                self.on_text(&text);
            } else if let Ok(buffer) = data.dyn_into::<js_sys::ArrayBuffer>() {
                play::feed(&js_sys::Uint8Array::new(&buffer).to_vec());
                self.hear(|m| m.packet(play::player()));
            }
        }) as Box<dyn FnMut(web_sys::MessageEvent)>);
        let on_close = Closure::wrap(Box::new(move |event: web_sys::CloseEvent| {
            if !self.is_mine(number) {
                return;
            }
            dom::log(&format!(
                "listen: the audio socket closed ({})",
                event.code()
            ));
            self.lost();
        }) as Box<dyn FnMut(web_sys::CloseEvent)>);
        ws.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        ws.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        let socket = AudioSocket {
            ws,
            last: dom::now(),
            has_spoken: false,
            _on_open: on_open,
            _on_message: on_message,
            _on_close: on_close,
        };
        let old = self
            .inner
            .try_update_value(|i| i.socket.replace(socket))
            .flatten();
        if let Some(old) = old {
            old.close();
        }
        self.watch(number);
    }

    fn is_mine(self, number: u64) -> bool {
        self.inner
            .try_with_value(|i| i.number == number && i.socket.is_some())
            .unwrap_or(false)
    }

    /// The socket is gone.
    fn lost(self) {
        let _ = self.inner.try_update_value(|i| i.socket = None);
        self.run("close", |m| (m.closed(), ()));
    }

    /// Gives socket `number` up once the hub has been silent on it for too
    /// long ([`patience`]).
    fn watch(self, number: u64) {
        let left = self.inner.try_with_value(|i| {
            let socket = i.socket.as_ref().filter(|_| i.number == number)?;
            Some(patience(socket.has_spoken, dom::now() - socket.last))
        });
        match left.flatten() {
            Some(Some(ms)) => {
                set_timeout(move || self.watch(number), Duration::from_millis(ms.into()))
            }
            Some(None) => {
                dom::log("listen: the hub says nothing on the audio socket: given up");
                let socket = self.inner.try_update_value(|i| i.socket.take()).flatten();
                if let Some(socket) = socket {
                    socket.close();
                }
                self.lost();
            }
            None => {}
        }
    }

    fn on_text(self, text: &str) {
        if text.is_empty() {
            // It is there, and nothing more.
            return self.is_there();
        }
        match serde_json::from_str::<AudioServerMsg>(text) {
            Ok(AudioServerMsg::AudioStatus {
                status,
                instance,
                track,
            }) => {
                if self.inner.try_with_value(|i| i.machine.knows(status)) == Some(true) {
                    return self.is_there();
                }
                dom::log(&format!("listen: the hub says {status:?}"));
                self.run("status", move |m| {
                    (m.status(status, instance.as_deref(), track.as_deref()), ())
                });
            }
            Err(e) => dom::log(&format!("listen: an audio message did not parse: {e}")),
        }
    }
}
