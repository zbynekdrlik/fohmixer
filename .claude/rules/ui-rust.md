---
paths:
  - "crates/fohmixer-ui/**"
  - ".cargo/mutants.toml"
---

# fohmixer-ui: where logic lives, and how it stays mutation-proof (#8)

The full text of this rule is in `.claude/rules-reference/ui-rust.md`, which is not loaded automatically: before you change this area, grep that file for the topic, or take the line number from the index, and read that section there.

## Index of the full text (line number: section)

- 5: Pure decisions, thin browser glue
  - 7: Every decision is a pure, natively tested function or state machine: `behave/*` (TouchOSC behaviour and the redesign's scale, dB readout…
  - 8: The glue carries decisions out and decides nothing: `store/live.rs` (socket, timers, signals), `store/live/idle.rs` (#51: a…
  - 9: A tablet's behaviour is a diagnostic report, not a console line (#26):
  - 10: A lost hub connection keeps the values (#43, L2):
  - 11: A fader shows its open write (#43, L3, §4.3):
  - 12: A touch's first pointer move only anchors the drag (#43 PR F):
  - 13: The flight recorder hears the page (#43 PR C, PR D):
  - 14: The controls own their touches (#43 PR G):
  - 15: The Stream Deck tab (#52, `pages/deck.rs`, `store/live/deck.rs`):
  - 16: AbleSet's tab (#90, `behave/ableset.rs`, `pages/ableset.rs`, `ableset.css`; the owner's variant A of `docs/mockups/ableset-tab-v1.html`):
  - 17: iemmixer's tab (#166, `behave/iem.rs`, `pages/iem.rs`, `iem.css`; the owner's approved `docs/mockups/iem-tab-v1.html`):
  - 18: The system's gestures go to the recorder (#43 PR G, `diag/trace/sys.rs`):
  - 19: The stylesheets (split from one file of 1161 lines, #43 PR C),
  - 20: A control writes through `LiveStore::set` (#43), never `cmd`:
  - 21: Every bound control: its subscriptions come from the `binding` functions `control_subs` uses (`strip_subs`, never Live's track colour since…
  - 22: Moving parts register with `raf::animate(root, |el| Box::new(|now, step| …))`; handlers that capture a pointer also handle…
  - 23: A held pointer whose end never comes (#124):
  - 24: A text never overflows its box (#9), and nothing measures text (#21):
  - 25: Style written from an effect stays off the reactive `style=`:
  - 26: Where the controls go is `arrange.rs` (#63, the owner's design D15; it replaced the stylesheet's rows and `flow.rs`'s shared width of #21):
  - 27: A strip held in the hands (#63):
  - 28: Marker strips (#68, D16):
  - 29: The linked mute (#127, D16; the approved mockup `docs/mockups/paired-mute-v3.html`, variant A):
  - 30: The guarded mute holds (#162, the owner's request of 2026-10-29; it replaced spec F12's double tap within 500 ms, which nobody knew was…
  - 31: The name button's marks line (#151, the owner's mockup v8; it was #127's corner line, review I1):
  - 32: The fader link (#130, D18; the approved mockup `docs/mockups/reverb-link-v2.html`, design v2 B.7/B.12):
  - 33: The channel detail (#71 PR D, D17, F27; the mockup `docs/mockups/channel-detail-v2.html`):
  - 34: The strips' colours (#164; the owner's approved mockup `docs/mockups/strip-color-v1.html`):
  - 35: The mute alarm (#188; the owner's approved mockup `docs/mockups/mute-alert-v1.html`):
  - 36: **The mute guard (#203):** `store.mute_guards` (`HubMuteGuards`, stale through an outage); `components/detail_guard.rs` `strip_guard_mark`…
  - 37: The scene automation (#207; mockup `docs/mockups/scenes-v3.html`):
  - 38: The rail buttons with an automatic mode (#104, #130, D18; the approved mockup `docs/mockups/reverb-link-v1.html`, screen 2; PR #132's…
  - 39: REVERB on the surface (#130, D18, PR 5; the approved mockup `docs/mockups/reverb-link-v2.html`, screens 1 and 3):
  - 40: AUTOTUNE on the surface (#140 PR 3c; the approved mockup `docs/mockups/autotune-v2.html`, the owner's approval of 2026-10-23; v1's look of…
  - 41: The Pro-Q 4 screen (#71 PR E, F28, D17; the mockup's EQ card and EQ screen; the hub's side and the protocol…
  - 42: **Who is in (#321):** the page keeps nothing of the login; `auth::ask` asks the hub at the start and until it answers (`Session`: `Asked`…
  - 43: STREAM LUFS (#184 PR C, mockup v3):
  - 44: A mixer in a Live's place (#184, #379, #385):
  - 45: The control column (#63, D15; its parts since #348: "The column by use" below):
  - 46: The recording watch (#172; the approved `docs/mockups/rec-watch-v3.html` with the owner's correction of 2026-11-01: no box, a 6 px muted…
  - 47: The fader sectors (#148, the approved look `docs/mockups/sectors-v1.html`):
  - 48: The column by use (#348, the owner's approved `docs/mockups/column-use-v1.html`; it took over #212's calmer column):
  - 49: The backing-tracks fader (#58 item 4; the owner's approval 6125310190 of `docs/mockups/podklady-fader-v1.html`):
  - 50: A Live that is down (#178, the owner's mockup `docs/mockups/live-down-v2.html`):
  - 51: Paint little per frame (#21):
- 53: Mutation-proof by design (cargo-mutants 27 mutates every comparison, `!`, arithmetic, match guard, and constants in const expressions)
- 62: web-sys 0.3.91 gaps
- 66: Trunk
- 72: A live check walks every state of the mockup's captions (#172)
- 76: The LUFS history's graph (#219, #253; mockup `docs/mockups/lufs-history-v3.html`)
  - 80: The Live set in the graph (#255, mockup `docs/mockups/lufs-history-v4.html`):

<!-- rules-split 5ee951e5 def9234e 9ce6bc9e 57f672e9 d6afa9ad 295b5113 447e5d67 f5e6f87e d02b5c81 4b8ea578 442299da 3a91f4e4 5fdf07bd 76f7a21e 8dae5e0c 20b0936a ba0efb16 f5b17ac5 b11ef243 7c9aaac4 db0c3070 8ba3c2df -->

## Newest sections, in full

## Pure decisions, thin browser glue

[… the earlier parts of this section are in the reference file]

- **A Live that is down (#178, the owner's mockup `docs/mockups/live-down-v2.html`):** `behave::live_down` decides each Live's word (`live_word`: none without a hub connection, `NotRunning` reported offline, `NoSet` when a binding by name (`judges_set`: `[name=` only; an empty Live resolves bindings by index, the song and the master track) does not resolve, none does and none still waits, else `On`), the foot's `hint` and `rejudges` (only a slot's class change, and a value only for a Live with no set: a meter value costs nothing); `store/live/live_down.rs` keeps `LiveStore.live` and turns the `Slot::Error` of a Live that has no set or is not running (`LiveWord::quiets`, #178: a hub started while the Lives were down drew the `+CTRL` rail buttons and TechAlert's frame red) into `Slot::NoSet` (readiness `Waiting`: dimmed, never red, TechAlert's frame included) and back once it is on. REVERB has no slot of its own: `behave::reverb::reverb_ready(state, down)` makes it waiting while every reverb fader's Live (the instance of its write key) quiets. A strip of a down Live: `data-live` `off`/`noset`, `.strip-why` in the marks line's place, `—` on the readout (`states.css`). The hint (`LiveWord::hint`) is the down strip's own, dim `--muted` text across its fader area (`.strip-hint`, no pill, no touch). The scale's numbers and a group's name on its first strip (`.group-side`) are hidden while the strip is down (`visibility: hidden`, the zone's layout untouched; the fader is dead): 1.38.0 on the PC drew the hint over the numbers ("Start Live on6", #178 reopened), and 1.38.2's review found it crossing the group's name; `live-down.spec.ts` checks the hint meets no visible text of its zone (the scale's labels, the group's name, the LUFS reading and caption) at 1194 × 834 and 844 × 390, and that only the down Live's strips lose them. A NO SET strip bound by index (a marker `#N`, the master track) can still resolve and drive its fader; it is dimmed and loses its numbers all the same, as the design's dimming already did. The foot: one short line per Live (`BAND not running` / `no set` / `on`) stacked beside the counter where the dots sat, no box and no hint, so it keeps its 32–34 px in every state (on a phone on its side a Live that is on shows its name alone, green): the main session's ruling on #178, the stage miniature must never hide because a Live is down (`live-down.spec.ts` `roomKept`: foot ≤ 34 px, every rail row 44 px, the miniature there).
- **Paint little per frame (#21):** the iPad is WebKit, and every meter moves every frame. On the CI runner's software WebKit the surface drew 2.5 fps until the stylesheet lost its endless animations (a pulsing dot, a pulsing pill), blurred `box-shadow`s (a lit mute's glow, the fader cap's) and rounded `overflow: hidden` clips around moving parts (strip, mute, meter bar); it now draws ~22 fps, and the meters are still the largest cost (63 fps without them). Moving layers carry `will-change: transform`. No blurred shadow on a moving part, no looping animation on a lasting state (the armed pulse lasts 500 ms). Without clips, every grid column that holds a text is `minmax(0, 1fr)` (an `auto` column grows to the text and spills over the next strip), and edge lines are borders of a strip-sized layer (`inset: 0`, `pointer-events: none`) so they follow the rounded corners. `e2e/tests/perf.spec.ts` bounds the first paint, every gap after it and the steady rate. To find the next culprit, measure frames per second with one stylesheet suspect switched off at a time (a `<style>` override per variant, 2 s of `requestAnimationFrame` counts each).

## Mutation-proof by design (cargo-mutants 27 mutates every comparison, `!`, arithmetic, match guard, and constants in const expressions)

- A threshold is a one-line helper (`is_emergency`, `short_of_step`, `near_centre`, `within_epsilon`) tested at the exact float boundary and the next float (`0.03` vs `0.030000000000000002`), so `<`/`<=` cannot survive.
- **A recorder test's first `upload` takes every event that fits a batch (#43 PR D):** push the events a check is about AFTER that first upload, unless they cannot fit beside the lead event (walk `batch_count`: 100 + 972 bytes leave the 972 behind), or the first batch swallows them (the comma test of c951403 pushed 100 + 500 + 471 bytes first, its first batch took 100 + 500, and its full-batch case never ran: CI red, and the RED had failed for that reason, not the missing commas). Walk `batch_count` for each upload in a new test.
- Prefer forms without equivalent mutants: `clamp`, `min`/`max`, `total_cmp`, `is_sign_positive`, `copysign` instead of hand-written comparisons that give the same result at the boundary.
- A constant built in a const expression (`FRAME_MS = 1000.0 / 60.0`) needs a test with a literal value (50 ms), not one that uses the constant on both sides.
- A window closed by a running sum of float steps (`diag/perf.rs`, 10 s of frame gaps): test with whole-ms gaps that reach the boundary exactly (625 × 16.0, 599 × 16.0 + 416.0 = 10 000), never 1000/60-ms steps whose float sum lands a hair under it and spills the next window's frames into this one; the boundary itself is tested on `window_full` with `10_000.0_f64.next_down()`.
- Fader-shaping traces come from the original `fader_script.lua` 2.5.4 run under Lua 5.4 (lupa; `math.pow = function(a, b) return a ^ b end`). Pick start levels far from 0 dB: near 0 dB, `a - b` and `a + b` of dB levels agree and a mutant survives (#8: the forcing check at start 0.7294 ≈ 0 dB).

## web-sys 0.3.91 gaps

- `RequestInit` has no `set_keepalive`: set it on the init object with `js_sys::Reflect::set(&init, &"keepalive".into(), &true.into())` (`diag::post`). Check `~/.cargo/registry/src/*/web-sys-0.3.91/src/features/gen_<Type>.rs` for a setter before writing one, and add the `<Type>` feature to `crates/fohmixer-ui/Cargo.toml`.

## Trunk

WebKit warns ("preloaded using link preload but not used within a few seconds") about Trunk's default `<link rel="preload">` of the WASM, which fails every iPad test on the console guard. `Trunk.toml` sets `pattern_preload` to a `modulepreload` of the JS only; the `wasm` CI job checks the built `index.html` has no WASM preload.

**The loader and the files (#361)** are the shared crate `wstack-page`'s: the hub answers every embedded file by `wstack_page::answer` (`routes.rs` `serve_spa_route`), which serves its own `/wstack-load.js` too; `pattern_script` names the two files to it, and it shows the ids `loading` and `failed` of `index.html`. A failed load is one `console.error` ("the page did not load:"), so a spec that breaks the load declares that line. `index.html` stays the hub's own answer without an ETag: the page policy's revision is written into it at each answer, and an ETag of the bare file would keep an old revision and reload the page for ever.

## A live check walks every state of the mockup's captions (#172)

A green E2E proves the states the spec named; the mockup's captions are what the owner approved. On the deployed page, drive each caption's state and compare the look. A hold or tap whose log says it worked but whose key does not change is a bug, not a timing issue: 1.33.0's foot `REC` showed `ready` from armed tracks while stopped, so holding it changed Live's record button and nothing on the surface (1.33.1 reads the button).

## The LUFS history's graph (#219, #253; mockup `docs/mockups/lufs-history-v3.html`)

The decisions are `behave/lufs_history/graph.rs` (re-exported by `behave/lufs_history.rs`), the glue `components/detail_lufs/graph.rs` (`LufsGraph`: the press and the layout; `GraphScales`, `GraphGrid`, `GraphLines`: the drawing), drawn in a `0 0 1000 1000` box stretched with `preserveAspectRatio="none"` (strokes `vector-effect: non-scaling-stroke`). 120 columns; a column's reading is the ONE bucket rule `fohmixer_proto::lufs::bucket_of` the hub's buckets use too (the silence rule, then `gated`: the energy mean rounded to a tenth, then the mean again of those at most `GATE_TENTHS` under it; whole tenths so the gate's boundary is a testable value, a float compare left `>=`/`>` an equivalent mutant), so a `1 H` / `3 H` column is the gated loudness of the hub's 4–5 s / 12–13 s gated buckets (`step_for`: `div_ceil(n, 900)`; the silence rule then counts silent buckets, so a column of half-silent buckets reads as silence: accepted on #253, a pause seldom reaches −70); then `glide` (1-2-1, never across silence or none). The line is `lines` (one `curve` per run: the mockup's Fritsch–Carlson, a flat segment's tangents zeroed explicitly, the rest scaled by `min(1, 3 / hypot)`: a `s > 9` branch made `>`/`>=` equivalent; a rise into a flat segment is the case that pins the sign test `w[0] * w[1] <= 0`); green is the SAME path again with `clip-path` to `lh-band-clip`, drawn only when `band()` gives one, so the e2e compares the two `d`s in one `evaluate` (the memo redraws each second). A circle in the stretched box would be an ellipse: the dot (`live_end(live, values)`, none off the live view) and every label are HTML in percent. The fader: `Sample`/`Column` carry `f` (dB tenths, `fohmixer_proto::lufs::fader_tenths`, `−700` = −∞ shown `−∞ dB`), `fader_zero`, `fader_y`, `fader_label` (the same 3 LU ticks), `fader_lines` (polylines cut where the fader is unknown, the main session's mockup joined over unknown columns: decided on #253); the head reads the volume slot as last heard (`Lh::fader_now`), the live edge only a fresh one (`Lh::edge_fader`). A spec checking a point's history in a shared run reads only the LIVE END of its fader line (`.last()` polyline, last point): an earlier spec's minutes of the same point can hold another fader.

**The Live set in the graph (#255, mockup `docs/mockups/lufs-history-v4.html`):** `Sample`/`Column` carry `p` (transport) and `s` (song); a column's are `play_of` of its known buckets and `song_of` of its playing buckets' songs (none unless it plays), the hub's rules. The decisions are `behave/lufs_history/transport.rs`: `known_runs`/`play_runs` (the lane), `song_spans`/`song_marks` (a faint `Line::Faint` and no name under `LABEL_MIN_PX` 40, `Line::None` for a span begun before the window, the name cut to the span less 2 × `LABEL_PAD_PX`), `cut_text`/`text_px` (nothing measures text: the letters' one table of advances, `behave::letters` (#352: Inter 700, U+0020 to U+017F, as it is up to 14 px; `letters.spec.ts` compares it with the letters the page draws), at 8 px; any other character the `W`'s, so the estimate never falls short; the CSS ellipsis is the last guard), `time_label_shows` (the corner time labels give way to `LUFS` / `FADER dB`, 10 px and 32 px), `transport_text` (the cursor's second line), `run_style`/`column_edge` (runs by column EDGES, the curve's points are column middles). The glue measures only the plot's width (`LufsGraph`'s `ResizeObserver` into `plot_px`); `GraphLane` and `GraphSongs` are components. The live edge's own seconds (the tail after the last answer; only a live window records one) take the set as the page hears it now, with no subscription of its own: `live_set` over AUTOTUNE's state for the set of the layout's first AUTOTUNE target (its `playing` and `song`; `LiveSet`'s both `Option<Option<_>>`: `None` not heard live, `Some(None)` heard live as unknown, so with Live offline a fresh state's no transport is no PLAY, never the series' last bucket) and the recording watch's `playing` (`REC_INSTANCE` only), both `HubTold::fresh`; `edge_set` falls back to the series' last bucket (`last_set`) only when nothing is heard live, so a start or a stop shows in the lane within a second or two. A song begun after the last answer has no name yet: `name_due` asks the series again, at most every `NAME_RETRY_TICKS` 5 s (`Lh.name_ask`). The glue is `Lh::live_now` (mutants-excluded). The plot's bottom inset is 27 px (18 + the 6 px lane + 3 px).
