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
//! An input, a select or a textarea counts its `change` only, never its
//! `pointerdown` ([`counts`]): one edit is one use.
//!
//! The uses wait in a [`Queue`]: a batch goes [`SEND_AFTER_MS`] after the
//! first unsent use, one at a time (the login page's uses wait
//! until somebody is in); it stays the queue's until
//! the hub answers 2xx, and a send that fails (the hub restarting, a Wi-Fi
//! blip, the tunnel down, a login that is over) puts it back at the front and
//! is tried again later ([`Queue::sent`], [`Queue::retry_ms`]); the next
//! batch tells the hub the failed sends and the dropped uses. One send is
//! armed at a time ([`Queue::arm`]). Every send is `keepalive`, so the one
//! on its way survives the page being left, within [`BATCH_MAX_BYTES`]
//! (a browser keeps at most 64 KiB of keepalive bodies in flight, every
//! request of the page together; each field is [`cut`] to the hub's 64
//! characters), and aborted after [`SEND_DEADLINE_MS`]; when the page is
//! hidden or left at most one batch goes. Each use says whether the band Live set played then (the FOH
//! hub's `ServerMsg::Rec` `playing`, the store calls [`note_live`]; the MBC
//! hub's pages hear none, so their uses carry none); a page under
//! automation (`navigator.webdriver`) marks its batches, which the hub
//! keeps and leaves out of its summary unless asked.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

use fohmixer_proto::usage::{Action, FIELD_MAX_CHARS, MAX_USES, USAGE_PATH, UsageBatch, Use};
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
/// The longest wait before a failed send is tried again, in ms.
pub const RETRY_MAX_MS: u32 = 60_000;
/// The wait before the next batch when more waits after one the hub took,
/// in ms: 200 uses per 20 s is the hub's budget of 600 a minute.
pub const BACKLOG_MS: u32 = 20_000;
/// The longest a send may take before it counts as failed, in ms (a
/// half-open connection after a Wi-Fi drop never answers).
pub const SEND_DEADLINE_MS: u32 = 20_000;
/// The most bytes a batch's body holds: every send is `keepalive`, and a
/// browser keeps at most 64 KiB of keepalive bodies in flight, the
/// page's diagnostic reports' too; the hub takes 64 KiB.
pub const BATCH_MAX_BYTES: usize = 48 * 1024;
/// Room kept in [`BATCH_MAX_BYTES`] for the batch's own fields.
const ENVELOPE_BYTES: usize = 128;

/// A use's field as the page keeps it: at most [`FIELD_MAX_CHARS`]
/// characters (the hub keeps no more).
pub fn cut(text: &str) -> String {
    text.chars().take(FIELD_MAX_CHARS).collect()
}

/// What an event is as a use; none for any other event.
pub fn action_of(event: &str) -> Option<Action> {
    match event {
        "pointerdown" => Some(Action::Press),
        "change" => Some(Action::Change),
        "submit" => Some(Action::Submit),
        _ => None,
    }
}

/// Whether an `action` on a control with `tag` (and an input's `type`) is
/// a use: a form field's `change` is, its `pointerdown` is not (one edit
/// would count twice), but for an input that fires no `change` (a button,
/// submit, reset or image input) the press is the use.
pub fn counts(action: Action, tag: &str, input_type: Option<&str>) -> bool {
    if action != Action::Press {
        return true;
    }
    match tag.to_ascii_lowercase().as_str() {
        "select" | "textarea" => false,
        "input" => matches!(
            input_type.map(str::to_ascii_lowercase).as_deref(),
            Some("button" | "submit" | "reset" | "image")
        ),
        _ => true,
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

/// The uses not sent yet, the batch on its way and what the page lost.
#[derive(Debug, Default)]
pub struct Queue {
    pending: Vec<Pending>,
    /// The batch on its way: the queue's until the hub took it.
    flying: Vec<Pending>,
    /// What the batch on its way reports: failed sends, dropped uses.
    flying_report: (u64, u64),
    /// Uses dropped since the page started.
    dropped: u64,
    /// Failed sends and dropped uses no batch the hub took reported yet.
    unreported_failed: u64,
    unreported_dropped: u64,
    /// Sends that failed in a row.
    failures: u32,
    /// A send is armed (one timer at a time).
    armed: bool,
}

impl Queue {
    /// Holds a use, its fields [`cut`]; whether it is the first unsent one
    /// while none is on its way (the send is to be armed: an answer arms
    /// the next itself). Past [`MAX_PENDING`] it is dropped and counted.
    pub fn push(&mut self, used: Pending) -> bool {
        if self.pending.len() >= MAX_PENDING {
            self.drop_uses(1);
            return false;
        }
        self.pending.push(Pending {
            page: cut(&used.page),
            control: cut(&used.control),
            label: used.label.as_deref().map(cut),
            action: used.action,
            live: used.live,
            at: used.at,
        });
        self.pending.len() == 1 && self.flying.is_empty()
    }

    /// Whether a send is to be armed now: not when one is armed already.
    pub fn arm(&mut self) -> bool {
        !std::mem::replace(&mut self.armed, true)
    }

    /// The armed send fired: another may be armed.
    pub fn fired(&mut self) {
        self.armed = false;
    }

    fn drop_uses(&mut self, n: u64) {
        self.dropped += n;
        self.unreported_dropped += n;
    }

    /// The batch to send at `now` (page clock): the oldest uses, at most
    /// [`MAX_USES`] and at least one, while its body stays within
    /// [`BATCH_MAX_BYTES`], each with its age, and the losses not reported
    /// yet; the batch stays the queue's until [`Queue::sent`]. None when
    /// nothing waits or a batch is still on its way.
    pub fn take(&mut self, now: f64, automation: bool) -> Option<UsageBatch> {
        if self.pending.is_empty() || !self.flying.is_empty() {
            return None;
        }
        let mut uses = Vec::new();
        let mut bytes = ENVELOPE_BYTES;
        for p in self.pending.iter().take(MAX_USES) {
            let used = Use {
                page: p.page.clone(),
                control: p.control.clone(),
                label: p.label.clone(),
                action: p.action,
                age_ms: (now - p.at).max(0.0),
                live: p.live,
            };
            // Its text and a comma.
            let size = serde_json::to_string(&used).map_or(0, |t| t.len()) + 1;
            if !uses.is_empty() && bytes + size > BATCH_MAX_BYTES {
                break;
            }
            bytes += size;
            uses.push(used);
        }
        self.flying = self.pending.drain(..uses.len()).collect();
        self.flying_report = (self.unreported_failed, self.unreported_dropped);
        Some(UsageBatch {
            automation,
            uses,
            failed: self.flying_report.0,
            dropped: self.flying_report.1,
        })
    }

    /// The batch on its way was answered: `ok` the hub took it (its
    /// reported losses are reported), else it goes back to the front, the
    /// newest past [`MAX_PENDING`] dropped and counted, and the failed send
    /// counted. Whether more waits.
    pub fn sent(&mut self, ok: bool) -> bool {
        let flown = std::mem::take(&mut self.flying);
        let (failed, dropped) = std::mem::take(&mut self.flying_report);
        if ok {
            self.unreported_failed -= failed;
            self.unreported_dropped -= dropped;
            self.failures = 0;
        } else {
            let newer = std::mem::replace(&mut self.pending, flown);
            self.pending.extend(newer);
            let over = self.pending.len().saturating_sub(MAX_PENDING);
            self.pending.truncate(MAX_PENDING);
            self.drop_uses(over as u64);
            self.unreported_failed += 1;
            self.failures += 1;
        }
        !self.pending.is_empty()
    }

    /// The wait before the next send, in ms: [`SEND_AFTER_MS`] after no
    /// failure, then doubling with each failure in a row up to
    /// [`RETRY_MAX_MS`].
    pub fn retry_ms(&self) -> u32 {
        let doublings = self.failures.saturating_sub(1).min(5);
        (SEND_AFTER_MS << doublings).min(RETRY_MAX_MS)
    }

    /// The wait before the next send after an answer: none when nothing
    /// waits, [`BACKLOG_MS`] after a batch the hub took, else
    /// [`Queue::retry_ms`].
    pub fn next_ms(&self, ok: bool) -> Option<u32> {
        if self.pending.is_empty() {
            None
        } else if ok {
            Some(BACKLOG_MS)
        } else {
            Some(self.retry_ms())
        }
    }

    /// Uses waiting (the batch on its way not counted).
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Whether none waits.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Uses dropped since the page started.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Whether a batch is on its way.
    pub fn flying(&self) -> bool {
        !self.flying.is_empty()
    }
}

thread_local! {
    static QUEUE: RefCell<Queue> = RefCell::new(Queue::default());
    /// The band Live set plays (`ServerMsg::Rec`); none: not known.
    static LIVE: Cell<Option<bool>> = const { Cell::new(None) };
    /// Whether somebody is logged in here.
    static LOGGED_IN: Cell<bool> = const { Cell::new(false) };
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
            flush(true);
        }
    }) as Box<dyn FnMut()>);
    if let Some(document) = window.document() {
        let _ = document.add_event_listener_with_callback(
            "visibilitychange",
            on_leave.as_ref().unchecked_ref(),
        );
    }
    on_leave.forget();
    let on_hide = Closure::wrap(Box::new(|| flush(true)) as Box<dyn FnMut()>);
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
    if !counts(
        action,
        &control.tag_name(),
        control.get_attribute("type").as_deref(),
    ) {
        return;
    }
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
        arm(SEND_AFTER_MS);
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

/// Sends what waits `ms` from now, unless a send is armed already.
fn arm(ms: u32) {
    let due = QUEUE.try_with(|q| q.borrow_mut().arm()).unwrap_or(false);
    if !due {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    let send = Closure::once_into_js(|| {
        let _ = QUEUE.try_with(|q| q.borrow_mut().fired());
        flush(false);
    });
    let _ = window
        .set_timeout_with_callback_and_timeout_and_arguments_0(send.unchecked_ref(), ms as i32);
}

/// The page runs under automation (`navigator.webdriver`).
fn automation() -> bool {
    web_sys::window()
        .and_then(|w| js_sys::Reflect::get(&w.navigator(), &"webdriver".into()).ok())
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Whether somebody is logged in here (the app says it).
pub fn note_login(is_in: bool) {
    let _ = LOGGED_IN.try_with(|l| l.set(is_in));
}

/// Sends the next batch (`leaving`: the page is hidden or left, so at most
/// this one batch goes); while nobody is logged in the uses wait for the
/// login (armed again, unless leaving).
fn flush(leaving: bool) {
    if !LOGGED_IN.try_with(Cell::get).unwrap_or(false) {
        if !leaving {
            arm(SEND_AFTER_MS);
        }
        return;
    }
    let now = crate::dom::epoch_now();
    let automation = automation();
    let batch = QUEUE
        .try_with(|q| q.borrow_mut().take(now, automation))
        .ok()
        .flatten();
    let Some(batch) = batch else {
        return;
    };
    post(&serde_json::to_string(&batch).unwrap_or_default());
}

/// POSTs a batch, `keepalive` (one batch in flight, within
/// [`BATCH_MAX_BYTES`]: it survives the page being left), aborted after
/// [`SEND_DEADLINE_MS`]; then tells the queue whether the hub took it (a
/// 2xx) and arms the next send when more waits.
fn post(body: &str) {
    let request = web_sys::window().and_then(|window| {
        let init = web_sys::RequestInit::new();
        init.set_method("POST");
        init.set_body(&wasm_bindgen::JsValue::from_str(body));
        // web-sys 0.3.91's RequestInit has no keepalive setter.
        let _ = js_sys::Reflect::set(&init, &"keepalive".into(), &true.into());
        let abort = web_sys::AbortController::new().ok()?;
        init.set_signal(Some(&abort.signal()));
        let headers = web_sys::Headers::new().ok()?;
        let _ = headers.set("content-type", "application/json");
        init.set_headers(&headers);
        let request = web_sys::Request::new_with_str_and_init(USAGE_PATH, &init).ok()?;
        let answer = wasm_bindgen_futures::JsFuture::from(window.fetch_with_request(&request));
        let deadline = Closure::once_into_js(move || abort.abort());
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
            deadline.unchecked_ref(),
            SEND_DEADLINE_MS as i32,
        );
        Some(answer)
    });
    let Some(answer) = request else {
        answered(false);
        return;
    };
    wasm_bindgen_futures::spawn_local(async move {
        let ok = answer
            .await
            .ok()
            .and_then(|r| r.dyn_into::<web_sys::Response>().ok())
            .is_some_and(|r| r.ok());
        answered(ok);
    });
}

/// The hub's answer to the batch on its way: the queue told, the next send
/// armed when more waits.
fn answered(ok: bool) {
    let next = QUEUE
        .try_with(|q| {
            let mut q = q.borrow_mut();
            q.sent(ok);
            q.next_ms(ok)
        })
        .ok()
        .flatten();
    if let Some(ms) = next {
        arm(ms);
    }
}

#[cfg(test)]
#[path = "usage/tests.rs"]
mod tests;
