---
paths:
  - "crates/fohmixer-ui/**"
---

# Leptos `view!` macro gotchas (fohmixer-ui; from iemmixer @ 22372bc)

## Never put a bare comparison inline in a `view!` attribute or `when=`

The `view!` macro tokenizes `>` / `>=` / `<` as tag boundaries. An inline comparison such as `<Show when=move || snapshots.get().len() >= 50>` does not fail to parse — it mis-tokenizes and surfaces as an unrelated `E0308 mismatched types` deep in the expansion (an iemmixer incident). Bind the predicate to a named closure first (`let at_limit = move || snapshots.get().len() >= MAX_SNAPSHOTS;`), then write `<Show when=at_limit>`. Same for `class:=`, `style:=` and any attribute expression with `<`, `>`, `>=`, `<=`.

## Signal writes after an await or in a JS callback use `try_*`

`scripts/check_disposal_safety.py` (the `integrity` CI job) rejects `.set()` / `.update()` inside `spawn_local` blocks and `Closure::wrap` callbacks — the component may already be disposed. Use `try_set` / `try_update`.

## An `on_cleanup` never touches the component's own signals

A component's `on_cleanup` runs while a view that a `move ||` or a `Show` takes away still exists (Leptos 0.8 drops it right after; an item of a `For` goes the other way round, its view first). A write there to a signal the component bound itself (`let held = RwSignal::new(..)`), even through a helper, wakes the dying view's render effects, which then read the signal after the owner disposed it: "Tried to access a reactive value that has already been disposed" at `With::with` (#52 checkpoint C: the deck page's cleanup lifted the held keys through `leave_keys`, whose `show_held` wrote `held`; three panics on every tab leave with a key held). Do the cleanup's work with stored values and the store, and leave the view's own state alone (`pages/deck.rs` `lift_keys`). `scripts/check_disposal_safety.py` flags an `on_cleanup(` call that names such a signal (`// disposal-safe: <reason>` for a proven read).

## Never name a component prop `slot`

`<FaderView slot=… />` makes Leptos treat the attribute as a slot and fails with "slots cannot be used inside HTML elements" deep in the expansion (#8). The fohmixer controls call their slot prop `state` (`let slot = state;` inside).

## A value used by a child and by an attribute: clone it first

`view!` may move a value into a child expression before an attribute on the same element reads it (E0382 on `label`/`name`, #8). Bind the attribute's copy to its own variable before the macro (`let label_attr = label.clone();`, `data-label=label_attr`).

## A control's reactive reads are `try_*`: a dying view's effects run once more

With Leptos 0.7 a replaced view's state, and every effect inside it, lived until its effect's task was next polled, in nested `For`s a poll for each level. Since 0.8 (#321) it goes with the view, but its owner is still cleaned first, and an effect that was already woken runs once more: its signals and handles are disposed then. If a source that is still alive changes in that window (a store slot that `set_wanted` turns `Pending` after a layout change), the dying view's effects that subscribed to it run and read their disposed handles: "Tried to access a reactive value that has already been disposed" (CI of 5cb4d83..09ebde4; the reactive_graph debug build named `MuteView`'s `slot.with` reading a `store.slot` handle). So every read in a control and in the surface's view closures and memos is a `try_*` with a harmless default (`slot.try_with(Slot::flag).flatten()`, `state.try_get().map_or("waiting", |s| s.name())`, `failed.try_get().unwrap_or(false)`). A disposed-value panic in a release build names nothing: a one-off `[profile.release.package.reactive_graph] debug-assertions = true` in the workspace `Cargo.toml` makes it name the signal's definition and its reader (`--cfg leptos_debuginfo` did not compile with reactive_graph 0.1.8); remove it again before the merge.

## An event that can come after the view is gone needs a handler the view does not own

A `view!` element's `on:<event>` closure lives in the element's view state. Since Leptos 0.8 the listener is removed with it, so an event the browser still fires on the detached element is lost; 0.7 left the listener, and the call of the dropped closure was a page error ("closure invoked recursively or after being dropped"). An `<img>` (and media) keeps loading after it leaves the page and fires `load`/`error` then (Chrome, checked locally; #90 C2: AbleSet's probe answering after its 8 s bound, or after the tab closed). For such an element make it outside the view (`HtmlImageElement::new()`, never put in the page) and hand its one handler to the JS GC (`Closure::into_js_value`); the handler's reads and writes are `try_*`, so after the owner is gone it does nothing. A user's tap (`on:pointerup`) on an element that is gone never fires, and a removed iframe's browsing context is gone, so those keep `on:`. **But a key that captured its pointer and removes itself in its own `pointerup` handler** (a sheet's pick that closes the sheet, #208) still gets the lift's `lostpointercapture` right after the `pointerup`, after the microtasks in which Leptos drops the view: close a task later (`components::sheet::close_later`, a zero `set_timeout`), never in the handler, or the key never hears it.

## A signal made in an `on:` handler dies with the element's view

Since Leptos 0.8 a handler runs inside the owner of the view its element stands in (`tachys` `html/event.rs`), so an `RwSignal::new` or `StoredValue::new` in a handler is disposed when that view goes, also when it was handed to something that lives on. Make it in the component, or keep it in the store.
