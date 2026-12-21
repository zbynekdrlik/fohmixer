---
paths:
  - "crates/fohmixer-hub/src/plugwin/**"
  - "crates/fohmixer-hub/src/plugwin.rs"
  - "crates/fohmixer-hub/src/eq.rs"
  - "crates/fohmixer-hub/src/eq/**"
  - "crates/fohmixer-hub/src/router/eq.rs"
  - "crates/fohmixer-hub/src/router/eq/**"
  - "crates/fohmixer-hub/tests/it/eq*.rs"
  - "crates/fohmixer-proto/src/eq.rs"
  - "crates/fohmixer-ui/src/behave/eq.rs"
  - "crates/fohmixer-ui/src/store/eq.rs"
  - "crates/fohmixer-ui/src/store/live/eq.rs"
  - "crates/fohmixer-ui/src/components/eq*.rs"
  - "crates/fohmixer-ui/eq.css"
  - "e2e/tests/eq.spec.ts"
---

# A plug-in's editor window on the surface (#71, D17, F28)

What the PC tests of 2026-10-09 established (details and evidence on #71). Read this before touching the Pro-Q 4 screen.

The full text of this rule is in `.claude/rules-reference/plugin-window.md`, which is not loaded automatically: before you change this area, grep that file for the topic, or take the line number from the index, and read that section there.

## Index of the full text (line number: section)

- 7: Never in a running Live first
- 19: What Live gives
- 27: Capture
  - 29: **Why it changed (#215):** the PA crackled while the EQ screen was open (2026-11-15). dasio's per-second sampler, reproduced outside a…
  - 30: `[eq] capture = "wgc" | "wgc-display" | "blt"`
  - 31: The display capture (`wgc-display`, #215 option B; the design on #215):
  - 39: **Windows Graphics Capture** (`plugwin/wgc.rs`, `cfg(windows)`, out of the mutation gate like `win.rs`; the `windows` CI job lints it and…
  - 47: The worker's rate (#215, `plugwin.rs`, pure):
  - 48: **The sim (#215):** `SimHandle::change_driven(true)` makes `changed` (else always true) tell a change of the counter, the ↶ or the size…
  - 49: **The PC check (#215):** announced first, with dasio's sampler, outside a service: (d) the EQ screen on the master Live's Pro-Q 4 with…
  - 50: `PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT)` gives the whole editor even behind other windows, in about 17 ms per 1365×848 frame.
  - 51: JPEG q75 of a frame: about 5 ms and 62 KB (System.Drawing), so about 2 MB/s at 30 fps.
- 53: Input
- 68: The Pro-Q 4 screen (#71 PR E)
  - 72: The page's zoom (PR F) never reaches the hub:
  - 73: The device's shape (PR G, the owner's ask of 2026-10-10; the design comment on #71):
  - 78: **Protocol** (`fohmixer-proto` `client.rs`, `eq.rs`): - The page sends `eq_list {binding}`, `eq_open {instance, path, area: {w, h}}` (PR G…
  - 84: **Discovery** (`eq/walk.rs`): the strip's track is walked through the script's `get_prop`, one batch per level.
  - 88: **The state** (`eq.rs`, pure, tested): - **One editor on the PC's screen at a time** (round-3 ruling; the owner allowed it on 2026-10-09)…
  - 95: **The open's read** (`eq/open.rs`, pure, tested; `open_editor`): before `is_editor_open = true`, one batch reads the device at the listed…
  - 99: **The close sequence** (`router/eq.rs` `close_editor`), in this order: 1.
  - 108: **The inert spot:** `plugwin::INERT_X` = 0.405 of the picture's width and `INERT_Y` = 15 px from its top: (546, 15) at 1349 px, valid at…
  - 109: **The window worker** (`plugwin.rs`): a std thread owning the `Backend`; the router talks to it over a channel. - **Open:** list Live's…
  - 117: **The Windows backend** (`plugwin/win.rs`, `cfg(windows)`, out of the mutation gate): - Calls run per-monitor aware…
  - 124: **Configuration:** `[eq] backend = "windows" | "sim" | "off"` and `capture = "wgc" | "wgc-display" | "blt"` (#215, Capture above).
  - 125: **The simulated backend** (`plugwin/sim.rs`): the hub's backend off Windows, in the tests and in the E2E harness. - Its windows follow…
  - 132: **`eq-probe`** (`plugwin/probe.rs`; `fohmixer-hub eq-probe`): the isolated check on the PC, run against Carla's bridge (above) before any…
- 147: PR I: the owner's first iPad session (2026-10-11)
  - 151: One frame in flight per page
  - 152: The PR I review (fresh context, 1 high, 3 medium, 4 low, all fixed before the merge):
  - 153: **Smaller frames:** q60 (`QUALITY`): a real Pro-Q 4 screenshot re-encoded at 60 is about 15 % smaller than at 70 (42.7 → 36.4 KB, 44.6 →…
  - 154: The records to read the next session back:
  - 155: The PC check (on the real iPad over Wi-Fi):
- 157: PR J: which input a picture shows (latency measured, an old picture never acts)
  - 161: **The numbers:** the page numbers its inputs of the open editor (`eq_input`'s `n`, from 1 per session, every phase…
  - 162: An old picture never acts:
  - 163: The first finger after a lone lost finger on the editor is refused, by design (#124, ruled on PR #126's review, M1, 2026-10-16: keep it, no…
  - 164: **The latency:** the page draws a frame and asks the store for the latency of every input it is the first to show (`Inputs::drawn`: draw…
  - 165: **The degraded link:** `impair.py`'s down rate (`/link/down_rate`, `impair.downRate`) slows the hub's bytes to the page; `eq.spec.ts` "The…
- 167: PR M: Pro-Q's paint time, measured in Carla's bridge
- 176: PR N: what Windows makes of a held contact (press-and-hold), measured in Carla's bridge
  - 180: **`eq-probe --hold`** (after the drag, before `--paint`): - The still holds `HOLDS` (400, 800, 1200, 1600, 2400 ms) in turn, each lifted…
  - 189: **`--paint`** now drags past the threshold first (`enter_points`: `PAINT_ENTER` 24 px up and back in 4 updates each way, never through a…
  - 190: **The sim** models the gestures: `SIM_DRAG_PX` 10 (`drags`, either axis).
  - 191: **Then:** the hold time, the threshold and whether the property works decide the fix in the hub (the property at the take, or the page and…
- 193: PR O: press-and-hold off for the editor, `PAINT_MS` 20 ms (measured in Carla's bridge)
- 209: PR P: Pro-Q's own undo, the spot and the read (measured in Carla's bridge)
  - 213: **The data** (Carla's bridge, 0.1.0-dev.59's `eq-probe --size`; nothing in Live): the ↶ is 12 × 7 px, rows 15 to 21 at every size.
  - 220: **The read** (`plugwin/undo.rs`, pure, tested): `spot(width)` is linear between the table's points (exact at each), x rounded…
  - 221: **The sim:** `SimHandle::undo_history(n)` gives the simulated Pro-Q an undo history of `n` changes (none by default: no ↶ drawn, nothing…
  - 222: **`eq-probe --undo`** (right after `after-drag.jpg`): up to `UNDO_TAPS` (4) rounds, each a grab and `undo::read`.
  - 223: **The PC check:** start Carla's bridge (above), then `fohmixer-hub.exe eq-probe --pid <bridge pid> --size <WxH> --undo --out <folder…
  - 224: `eq-probe --undo` never runs in the band Live:
- 226: PR P2a: the hub's undo and the read at open
  - 230: **Protocol** (`fohmixer-proto`): the page sends `eq_undo {n}` (`ClientMsg::EqUndo`), `n` the next number of its inputs of the open session…
  - 231: **The router** (`Eqs::undo`, pure): an open editor's undo is `Act::Undo` (with the state's picture size) → `Plugwin::undo(session, n)`…
  - 232: **The worker** (`Worker::undo`), in this order: no editor of the session (`NO_EDITOR`); busy (`UNDO_BUSY`): ANY contact down (the PC…
  - 233: The read at open (the band Live's check, read-only):
  - 234: **Tests:** the worker's (`plugwin/tests.rs`, the sim: lit → one tap at (570, 18) and the sim's `undo` record, grey and missing → no touch…
  - 235: The band Live check (read-only, after a deploy):
- 237: PR P2b: the page's ↶ UNDO
  - 241: **The control** (`components/eq.rs`, `eq-undo` in the bar after the name and the zoom group, before `eq-mine` and `?`; `eq.css`, the…
  - 242: **The rule** (`behave::eq::undo_ready`, pure): no press while `Finger::busy` (a finger on the picture, or a quick tap's up still to go: the…
  - 243: **The send** (`LiveStore::eq_undo`): numbered as the open editor's next input (`Inputs::number`, the fingers' numbering), so `caught_up`…
  - 244: **The answer** (`LiveStore::on_eq_undo`): the page's `eq_undo` event (`diag::trace::fingers::eq_undo`: at the press's page time, `n`…
  - 245: The hub's 700 ms count from its tap
  - 246: **The hub's read line** (`a Pro-Q 4 editor's undo reads`) prints `x` as the number, `-` when the ↶ read grey or missing (it printed…
  - 247: **E2E** (`eq.spec.ts`, "The Pro-Q 4 screen's ↶ UNDO"): the simulated Pro-Q keeps its undo history through the hub's whole run, so a test…
- 249: PR L: at 2× and more, only the part in sight goes
  - 253: **The page:** `behave/eq_view.rs` (pure): `part_of(picture, look)` is the part in sight (`Look::seen`) with `CROP_MARGIN` (a quarter of its…
  - 254: **The hub:** `Eqs::view` → `Act::View` → `Plugwin::view` → the worker's `Editor::part`; each grab of the part's `picture` size is cut to…
  - 255: **The header** is 28 bytes: session, `seq`, `shown`, `x`, `y`, `width`, `height` (each a big-endian `u32`; the design's `u16` fields would…
  - 256: The PR L review (1 critical pair, 3 major, 3 minor, 2 nits, all fixed before the push):
  - 257: The PR L re-review (3 minor, 4 nits, fixed in one commit):
  - 258: **E2E:** "The Pro-Q 4 screen's part in sight": at 3× the frames' corners lie inside the picture and their bytes are fewer than a whole…
- 260: PR #74 final review (its two notes, done in PR H)
- 264: PR #74 review round 2 (fixed before the merge)
- 270: PR #74 review round 1 (fixed before the merge)
- 276: PR #73 review round 3 (fixed before the merge)
- 282: PR #73 review round 2 (fixed before the merge)
  - 286: Round 4 (review of round 3): an open also compares the `$ref` the read finds with the one its list saw (`open::ready` takes the listed…
  - 288: On the PC (0.1.0-dev.48, 2026-10-10):
  - 290: On the PC (0.1.0-dev.49, 2026-10-11), PR F + G:

<!-- rules-split 785a1aa5 dab10c1b 4887395e 9ce6bc9e ea242e06 da935cdb 660510e2 50c68157 7035acb6 daa3435d 44818592 5435a8a6 779fbce5 d7212a44 ab36ce58 c4890326 c4d56cd4 af117858 5eaaf1e9 e5f170d2 9996db4c -->

## Newest sections, in full

## PR L: at 2× and more, only the part in sight goes

[… the earlier parts of this section are in the reference file]

- **E2E:** "The Pro-Q 4 screen's part in sight": at 3× the frames' corners lie inside the picture and their bytes are fewer than a whole frame's; the part drawn (`data-part`) has the last part frame's corner and holds the zoom point; a tap lands where the picture shows; FULL EQ brings whole frames back. Another pans past the margin with two fingers and taps at once (inside the pan's own `evaluate`, so before the view's 150 ms rest): the tap on the strip waits (`eq-stale`, `eq_touch` `uncovered`, nothing to the editor), the one on the part drawn reaches the editor, and once the strip's part is drawn a tap there does too. The first test's hub records include the zoom's `view`.

## PR #74 final review (its two notes, done in PR H)

The final scoped review found nothing of Minor or higher and kept two notes for the next change of the window worker. **The release did not wait out the quiet:** it ended a contact and posted the take's rectangle at once (a stop, or a failed guard, with a finger down); the ruling: within `QUIET_MS` of a contact's end the release posts nothing and logs why (`plugwin::repost`, pure; the worker test `a_release_within_100_ms_of_a_contacts_end_leaves_the_editor_where_it_is`). **The aside can leave the work area by a pixel:** documented (above and on `plugwin::aside`), harmless.

## PR #74 review round 2 (fixed before the merge)

The guard places the editor in two steps, each seen to land, before its tap (N1, N2): the known rectangle a pixel aside, read back (every rectangle posted before it landed), then the known rectangle, read back with the picture at exactly 1349 × 809. The round-1 doubt went: it cleared at the first read that moved (which could be an earlier rectangle still ahead of the guard's own in Live's queue) and never cleared when nothing moved (every close then left open in Live). A down on an editor whose resize is on its way is refused `busy` (N3). The handle's resize and guard reach the worker in call order whatever is awaited first, proven on the worker thread (N4: the router's order test cannot fail on the current-thread runtime). The Pro-Q 4 overview's line is drawn over it, so WebKit keeps its shape (the iPad E2E).

**For the PC check:** `eq-probe` prints `restore=ok client=1349x809 ms=` before every `guard=ok at=546,15` now, also when the picture was at that size already. In the band Live, a close's `closed` with no `problem`. A `problem` with "its first placement did not land (the window is …, … posted)" means Live's thread took no posted move within 1 s (busy), or the window keeps another size than the known one (Live's window passing no size on: the open question of the PR G check); "its placement did not land (the window is … with a WxH picture, … posted for 1349x809)" means the move landed but the window is not exactly at the known rectangle, or Pro-Q's picture is not exactly 1349 × 809 there (Live adjusting the rectangle or the frame). Either leaves the editor open in Live (close it on the PC); read the record's numbers before changing anything.

## PR #74 review round 1 (fixed before the merge)

The inert spot is valid only at 1349 × 809 (`KNOWN_SIZE`): the guard puts the editor at exactly that size, from whatever size it has, and taps only once the picture reads it (no tap otherwise; `eq-probe` likewise), and the release of an editor Live keeps open puts the take's rectangle back; the router sends a resize and the close's guard to the worker in its own order, and the worker refuses every resize once a guard began; a resize may move the window into the work area (`inside`), and the take's rectangle, place and size, is what goes back; a resize waits for a finger on its editor to lift; one that never lands posts the rectangle before it back (the doubt this round added until a read saw the window move went in round 2, below); the page's next tap waits for the last tap's up (40 ms); the zoom's overview takes the picture's shape; the screen re-reads its area's box on every size change (`ResizeObserver`); `eq-probe --min-probe` keeps the size changed until a restore landed.

**For the PC check:** `eq-probe` against Carla's bridge as before; then, in the band Live, an open from an upright phone and its close: the `resize` record's `ok` and `reverted`, the `closed` with no `problem`, Pro-Q at 1349 × 809 after the close (round 2, below, says how to read a failed guard).

## PR #73 review round 3 (fixed before the merge)

One Pro-Q 4 editor on the PC's screen at a time (the ruling: another client's open is refused `in use`, every card reads LOCKED; the open queue and the state's `busy` went with it); a ref the script answers `StaleRef` leaves Live alone with nothing open, and only `UnknownRef` (or no ref) falls back to the held path; a close tells "left open in Live" from "nothing open" (`close::Shut`); the take answers only once its posted z-order change landed (`Backend::on_top`; `eq-probe` waits the same way); a list's reasons read in Slovak through the card notes' table; each listed device carries its `$ref`, and a card's picture is kept only while its path names its device; the real-thread keep-alive test takes the integration test's tolerance.

**For the PC check:** `eq-probe` against Carla's bridge now waits for the window on top before `frame-00` (its first frame must show the editor, never what was over it); a `NOT_ON_TOP` failure there or in the band Live means the window's thread did not land the posted change within 3 s: read why before raising the wait (the review's case was Live's thread busy building the editor, which takes a few ms).

## PR #73 review round 2 (fixed before the merge)

The keep-alive looks again after each grab on a fresh clock; z-order changes are posted (`SWP_ASYNCWINDOWPOS`); a path belongs to the newest list that names it, and a path listed for another device drops its card's picture; a close checks the held path only when its ref is gone (or none is held), never on a timeout, Live offline or a refusal; the guard looks its editor up first; a failed update keeps the saved cursor for the cancel that follows; a new window is awaited until Pro-Q's picture is there; every reason a page reads is the protocol's, in Slovak, and a close that left the editor open in Live says so to its holder; an open's ref from an older connection is dropped; a down dropped for a contact still down ends with `busy`; a frame encoded after its session's frames stopped never reaches the sink; the stop's wait keeps the worker's handle under its lock. Ruled to stay: the close check's sequential walk of the set (it only runs as the ref's fallback).

Round 4 (review of round 3): an open also compares the `$ref` the read finds with the one its list saw (`open::ready` takes the listed `Device`), so another Pro-Q 4 of the same default name at the path after a track moved is refused `moved`; a path check that finds no open Pro-Q 4 tells the holder "left open" (the safe side); the switch to a held client's next editor uses `btree_map::Entry` (clippy `map_entry`). Not done (ruled): an idle release of a held editor; the owner chose the lock, and an engineer may watch the curve without touching. For the PC check: log `was_topmost` on the take (a window topmost before its take answers at once).

**On the PC (0.1.0-dev.48, 2026-10-10):** `eq-probe` passed against Carla's bridge (grab 16.6 ms mean, 25.9 max; encode 5.8 ms; 25.2 fps; the guard's tap at (546, 15) closes an open frequency field; `was_topmost=false`). Then `[eq] backend = "windows"` went on and the first open in the band Live passed: `take` → `opened` in about 400 ms, the picture the 1349 × 809 `FF_UIWindow` of Live's 1365 × 848 `Vst3PlugWindow`, an inert tap's down and up injected, the close `exit` → `closed` with no `problem`, Live up. The hub runs in the desktop session (session 1, the band user, `Limited`), as Live does: injection and the screen's BitBlt need that. Until PR H every install rewrote `fohmixer-hub.toml` without `[eq]`, so after each deploy the screen was off until the two lines were written again (0.1.0-dev.49, .50 and .51 each needed it); from the 0.1.0-dev.52 installer on an update keeps the table (`.claude/rules/deploy-pc.md`). To read what an open did on the PC, keep the day file's `"ev":"eq"` lines and print `what`, `why` and the numbers only.

**On the PC (0.1.0-dev.49, 2026-10-11), PR F + G:** against Carla's bridge, `eq-probe --min-probe` read Pro-Q 4's minimum, 760 × 335 (so `--size 667x1361` did not land: the editor took 760 × 1361); `--size 760x1361` landed in 10 ms, Pro-Q laid itself out upright, the scaled band, drag and the open frequency field worked there, the two-step placement put it back at 1349 × 809 in 21 ms and the guard's tap at (546, 15) closed the field (`restore=ok`, `guard=ok`, `release=ok`).
