//! The per-control UI usage log (#291, the fleet rule of airuleset#1450):
//! every control the page's user touches, sent to the hub
//! (`POST /api/ui-usage`), which keeps it and serves its summary.
//!
//! Generic, no code in any control: capture-phase listeners on the window
//! ([`EVENTS`]) see every `pointerdown` (the surface's tap targets take
//! pointers and prevent the touch's default, so no `click` fires on the
//! iPad), every `change` (an input, a select) and every `submit` before any
//! control does, and no control can stop them. The control is the closest
//! element [`CONTROL`] matches (a `use:owns_touches` root, a button, a
//! link, a form field, an ARIA button or tab); its id is its own
//! `data-testid` ([`control_id`]), its label the nearest `data-label` or
//! `data-track` ([`label_of`]: which strip), its page the path and the
//! surface page it lies on ([`page_of`]). A control without an id is sent
//! as `?<tag>` and the page warns once on the console ([`missing_text`]):
//! every E2E test's console guard then fails a test that uses it.
//!
//! The uses wait in a [`Queue`]: sent [`SEND_AFTER_MS`] after the first
//! unsent one, and when the page is hidden or left (`keepalive`). Each use
//! says whether the band Live set played then (`ServerMsg::Rec`, the store
//! calls [`note_live`]); a page under automation (`navigator.webdriver`)
//! marks its batches, which the hub keeps and leaves out of its summary
//! unless asked.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

use fohmixer_proto::usage::{Action, MAX_USES, USAGE_PATH, UsageBatch, Use};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

/// The events that are uses, listened to in the capture phase.
pub const EVENTS: [&str; 3] = ["pointerdown", "change", "submit"];
/// The elements that are controls: the closest one an event lies in.
pub const CONTROL: &str = "[data-keys], button, a[href], input, select, textarea, \
    [role=button], [role=tab], [role=switch], [role=option], [role=menuitem]";
/// How long after the first unsent use the batch goes, in ms.
pub const SEND_AFTER_MS: u32 = 2000;
/// The most uses the page holds unsent (a page that cannot send drops the
/// newer ones, counted).
pub const MAX_PENDING: usize = 1000;

/// What an event is as a use; none for any other event.
pub fn action_of(event: &str) -> Option<Action> {
    match event {
        "pointerdown" => Some(Action::Press),
        "change" => Some(Action::Change),
        "submit" => Some(Action::Submit),
        _ => None,
    }
}

/// A control's id: its own `data-testid` (trimmed), or `?` and its tag in
/// lower case when it has none (or an empty one).
pub fn control_id(testid: Option<&str>, tag: &str) -> String {
    match testid.map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => id.to_string(),
        None => format!(
            "{}{}",
            fohmixer_proto::usage::MISSING,
            tag.to_ascii_lowercase()
        ),
    }
}

/// Whether an id is one [`control_id`] made for a control without one.
pub fn is_missing(id: &str) -> bool {
    id.starts_with(fohmixer_proto::usage::MISSING)
}

/// The console's warning for a control without an id: its tag and class,
/// so the control can be found.
pub fn missing_text(id: &str, class: &str) -> String {
    let class = class.trim();
    if class.is_empty() {
        format!("UI usage: a control has no data-testid ({id})")
    } else {
        format!("UI usage: a control has no data-testid ({id}, class \"{class}\")")
    }
}

/// A use's page: the path (`/` when empty), and `#<id>` of the surface page
/// it lies on.
pub fn page_of(path: &str, surface_page: Option<&str>) -> String {
    let path = if path.is_empty() { "/" } else { path };
    match surface_page.map(str::trim).filter(|p| !p.is_empty()) {
        Some(page) => format!("{path}#{page}"),
        None => path.to_string(),
    }
}

/// A use's label: the nearest `data-label`, else `data-track` (which strip
/// or track the control belongs to); none when neither says one.
pub fn label_of(label: Option<&str>, track: Option<&str>) -> Option<String> {
    [label, track]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|text| !text.is_empty())
        .map(str::to_string)
}

/// One use waiting to be sent, with the page clock's time it happened.
#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    pub page: String,
    pub control: String,
    pub label: Option<String>,
    pub action: Action,
    pub live: Option<bool>,
    pub at: f64,
}

/// The uses not sent yet.
#[derive(Debug, Default)]
pub struct Queue {
    pending: Vec<Pending>,
    dropped: u64,
}

impl Queue {
    /// Holds a use; whether it is the first unsent one (the send is to be
    /// armed). Past [`MAX_PENDING`] it is dropped and counted.
    pub fn push(&mut self, used: Pending) -> bool {
        if self.pending.len() >= MAX_PENDING {
            self.dropped += 1;
            return false;
        }
        self.pending.push(used);
        self.pending.len() == 1
    }

    /// The batch to send at `now` (page clock): the oldest [`MAX_USES`]
    /// uses, each with its age; the rest stays. None when nothing waits.
    pub fn take(&mut self, now: f64, automation: bool) -> Option<UsageBatch> {
        if self.pending.is_empty() {
            return None;
        }
        let n = self.pending.len().min(MAX_USES);
        let uses = self
            .pending
            .drain(..n)
            .map(|p| Use {
                page: p.page,
                control: p.control,
                label: p.label,
                action: p.action,
                age_ms: (now - p.at).max(0.0),
                live: p.live,
            })
            .collect();
        Some(UsageBatch { automation, uses })
    }

    /// Uses waiting.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Whether none waits.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Uses dropped while [`MAX_PENDING`] waited.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

thread_local! {
    static QUEUE: RefCell<Queue> = RefCell::new(Queue::default());
    /// The band Live set plays (`ServerMsg::Rec`); none: not known.
    static LIVE: Cell<Option<bool>> = const { Cell::new(None) };
    /// The ids warned about (once each).
    static WARNED: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

/// The band Live set's transport as the page last heard it.
pub fn note_live(playing: Option<bool>) {
    let _ = LIVE.try_with(|live| live.set(playing));
}

/// Listens for the uses (capture phase, on the window) and sends what
/// waits when the page is hidden or left.
pub fn install() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let on_use = Closure::wrap(Box::new(|event: web_sys::Event| {
        used(&event);
    }) as Box<dyn FnMut(web_sys::Event)>);
    for name in EVENTS {
        let _ = window.add_event_listener_with_callback_and_bool(
            name,
            on_use.as_ref().unchecked_ref(),
            true,
        );
    }
    on_use.forget();
    let on_leave = Closure::wrap(Box::new(|| {
        if crate::dom::hidden() {
            flush();
        }
    }) as Box<dyn FnMut()>);
    if let Some(document) = window.document() {
        let _ = document.add_event_listener_with_callback(
            "visibilitychange",
            on_leave.as_ref().unchecked_ref(),
        );
    }
    on_leave.forget();
    let on_hide = Closure::wrap(Box::new(flush) as Box<dyn FnMut()>);
    let _ = window.add_event_listener_with_callback("pagehide", on_hide.as_ref().unchecked_ref());
    on_hide.forget();
}

/// The control an event lies in: the closest [`CONTROL`]; a `submit`'s own
/// form.
fn control_of(event: &web_sys::Event, action: Action) -> Option<web_sys::Element> {
    let element = crate::dom::event_element(event)?;
    if action == Action::Submit {
        return Some(element);
    }
    element.closest(CONTROL).ok().flatten()
}

/// An event that may be a use: held in the queue, the send armed.
fn used(event: &web_sys::Event) {
    let Some(action) = action_of(&event.type_()) else {
        return;
    };
    let Some(control) = control_of(event, action) else {
        return;
    };
    let near = |selector: &str, name: &str| {
        control
            .closest(selector)
            .ok()
            .flatten()
            .and_then(|e| e.get_attribute(name))
    };
    let id = control_id(
        control.get_attribute("data-testid").as_deref(),
        &control.tag_name(),
    );
    if is_missing(&id) {
        warn_missing(&id, &control.class_name());
    }
    let path = web_sys::window()
        .and_then(|w| w.location().pathname().ok())
        .unwrap_or_default();
    let used = Pending {
        page: page_of(&path, near("[data-page]", "data-page").as_deref()),
        control: id,
        label: label_of(
            near("[data-label]", "data-label").as_deref(),
            near("[data-track]", "data-track").as_deref(),
        ),
        action,
        live: LIVE.try_with(Cell::get).ok().flatten(),
        at: crate::dom::epoch_now(),
    };
    let first = QUEUE
        .try_with(|q| q.borrow_mut().push(used))
        .unwrap_or(false);
    if first {
        arm();
    }
}

/// One console warning per control id without a `data-testid`.
fn warn_missing(id: &str, class: &str) {
    let new = WARNED
        .try_with(|w| w.borrow_mut().insert(id.to_string()))
        .unwrap_or(false);
    if new {
        web_sys::console::warn_1(&missing_text(id, class).into());
    }
}

/// Sends what waits [`SEND_AFTER_MS`] from now.
fn arm() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let send = Closure::once_into_js(flush);
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
        send.unchecked_ref(),
        SEND_AFTER_MS as i32,
    );
}

/// The page runs under automation (`navigator.webdriver`).
fn automation() -> bool {
    web_sys::window()
        .and_then(|w| js_sys::Reflect::get(&w.navigator(), &"webdriver".into()).ok())
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Sends every batch that waits (more than one past [`MAX_USES`]).
fn flush() {
    let automation = automation();
    for _ in 0..=MAX_PENDING / MAX_USES {
        let now = crate::dom::epoch_now();
        let batch = QUEUE
            .try_with(|q| q.borrow_mut().take(now, automation))
            .ok()
            .flatten();
        let Some(batch) = batch else {
            return;
        };
        post(&serde_json::to_string(&batch).unwrap_or_default());
    }
}

/// POSTs a batch (`keepalive`: it survives the page being left). The
/// answer is awaited only so a failed request is no unhandled rejection.
fn post(body: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let init = web_sys::RequestInit::new();
    init.set_method("POST");
    init.set_body(&wasm_bindgen::JsValue::from_str(body));
    // web-sys 0.3.91's RequestInit has no keepalive setter.
    let _ = js_sys::Reflect::set(&init, &"keepalive".into(), &true.into());
    let Ok(headers) = web_sys::Headers::new() else {
        return;
    };
    let _ = headers.set("content-type", "application/json");
    init.set_headers(&headers);
    let Ok(request) = web_sys::Request::new_with_str_and_init(USAGE_PATH, &init) else {
        return;
    };
    let answer = wasm_bindgen_futures::JsFuture::from(window.fetch_with_request(&request));
    wasm_bindgen_futures::spawn_local(async move {
        let _ = answer.await;
    });
}

#[cfg(test)]
#[path = "usage/tests.rs"]
mod tests;
