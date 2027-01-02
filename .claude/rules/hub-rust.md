---
paths:
  - "crates/fohmixer-hub/**"
  - "crates/fohmixer-proto/**"
---

# Hub and protocol crates (learned on S3, #7)

The full text of this rule is in `.claude/rules-reference/hub-rust.md`, which is not loaded automatically: before you change this area, grep that file for the topic, or take the line number from the index, and read that section there.

## Index of the full text (line number: section)

- 5: Code the mutation gate can judge
  - 7: Never scan with a hand-stepped index
  - 8: Join a helper thread bounded
  - 9: A branch that only logs survives mutation.
  - 10: One counter per kind of id.
  - 11: A fast `tokio::time::interval` on the PC uses `MissedTickBehavior::Skip`, never `Delay` (#264):
  - 12: The LUFS listener's start sweep sends each kind's poll (`POLLED_KINDS`, since 1.60.3 the LUFS device's too: it sends only when polled) and…
  - 13: A shared poll port is moved, never only counted (#264, the design comment 7228766032):
  - 14: Mind trait bounds in tests:
  - 15: No struct-update base (`..X::default()`) in a literal the diff adds:
- 17: Test harness (`crates/fohmixer-hub/tests/`)
  - 19: One test binary, `it` (#137):
  - 20: A loaded loop runs a COPY of the head's `it` binary
  - 21: Splitting a unit-test module or a glue file by topic (#234):
  - 22: Host-backed tests start real `sim/host.py` processes: take `support::serial()`, mark the file `#![cfg(unix)]`, and add `test(/^<name>::/)`…
  - 23: `support::Host` lives in `support/host.rs` (Unix only: it stops hosts with `kill -s TERM`).
  - 24: `Client::next_message` reads in arrival order (pending first) — use it to assert ORDER (offline → online → fresh value); `wait` searches…
  - 25: A client that "never reads" only blocks the hub's writer when the kernel buffers are full: open it on a `TcpSocket` with…
  - 26: A page is not attached when it has its `hello` (#246):
  - 27: Time the hub's own timing on the hub's records, never on a client stopwatch (#186):
  - 28: Expected `values` items come sorted by hub key: `bandx|…` sorts before `band|…` (`x` < `|`).
  - 29: Asserting a log line (#9):
  - 30: A watched file rewritten in place (#5):
  - 31: A LAN peer in a test is a private address
  - 32: The Stream Deck's tests (#52) use the scripted fake Companion `tests/it/support/companion.rs` (a tokio listener; `Script` sets the API…
- 34: Design facts to keep
  - 36: Who is in (#321, #379; `login.rs`, the shared crate `wstack-login`, whose documents say how it keeps PINs, tries and logins):
  - 37: A mixer that is no Live is a label domain of its own (#184, #379; `markers::compose_with`, `LayoutStore::with_mixers`, `Config::mixers`):
  - 38: After every connect the pages wait for the strips' places (#329, `router/places.rs`, the page's `store/places.rs`):
  - 39: Subscription table (`live/subs.rs`): a guard is its own entry, key `hub_key(..)|guard` (never a client's key, those end in…
  - 40: A push ahead of its batch's result (#243, `live/subs/kept.rs`, pure; glue in `Subs::on_values` and `live/subs/replay.rs`, `replay_kept`…
  - 41: The rules' transport (#104, #130, D18, `router.rs`):
  - 42: REVERB and REVERB AUT, and the fader links' switches (#130, D18, PR 2 and PR 4):
  - 43: AUTOTUNE and AUTOTUNE AUT (#104, D19; the owner's ruling of 2026-10-21):
  - 44: The autotune keys, read only (#140 PR 2a; spec §5, §6; plan `docs/superpowers/plans/2026-10-24-autotune-keys.md` Tasks 1–5):
  - 45: The autotune keys written and read back (#140 PR 2b; spec §5, §6, §7's hold; plan Tasks 6–8; the main session's rulings on #140 of…
  - 46: The fall back to DRY (#140 PR 3a, spec §8; `router/autotune/safe.rs`, tests `safe_tests.rs`):
  - 47: The rule (#140 PR 3b, spec §2.2, §7, §9; plan `docs/superpowers/plans/2026-10-24-autotune-switch.md` Tasks 5–9):
  - 48: A transport decision's spread: a stop's DRY (#140, 1.38.3; dasio measured band Live's audio callback at 5.8-11.5 ms at every stop while…
  - 49: The walks paced (#235, the design of 2026-11-17; the 1.53.2 restart's walk burst cost band Live 10 audio blocks):
  - 50: A play start's switch-on wait (#190, 1.40.0; `fohmixer-hub.toml` `[autotune] engage_delay_ms`, `config::AutotuneCfg`, 0 to…
  - 51: The key writes paced by the transport (#190, the design of 2026-11-20, issuecomment-7034513994; dasio#22: four batches of every Auto-Tune's…
  - 52: The song map (#140 PR 1; spec `docs/superpowers/specs/2026-10-23-autotune-key-design.md` §4, Appendix A; PR #142's review round):
  - 53: The connect-time retries (#140, `router/retries.rs`; PR #145 review I1, M1, M2, M3, M10, the main session's rulings):
  - 54: The frame controls on Tuners (#104; the design on the ticket, 30.10.2026):
  - 55: The recording watch (#172; `rules/rec.rs`, pure, `router/rec.rs`, `REC_CLIENT` = `ClientId::MAX - 6`, in the `Status` `own` lists):
  - 56: The fader sectors (#148; spec `docs/superpowers/specs/2026-10-28-sectors-design.md`, plan `docs/superpowers/plans/2026-10-28-sectors.md`):
  - 57: The strips' colours (#164; the owner's approved mockup `docs/mockups/strip-color-v1.html`):
  - 58: The mute alarm's marks (#188; the owner's approved mockup `docs/mockups/mute-alert-v1.html`, the mark set through SEL, ruled 2026-11-13):
  - 59: The mute guard's marks (#203, the owner's request of 2026-11-14: the guard set through SEL):
  - 60: The scene automation (#207; the owner's rulings of 2026-11-14, mockup `docs/mockups/scenes-v3.html`):
  - 61: Outbox: instance states are ORDERED with the replies (not coalesced); `offline` drops the instance's pending values.
  - 62: Live client: no request goes out before the script's `connect` names this instance; while connecting or offline a request is dropped (the…
  - 63: Live client (#9): requests are written by a writer task of their own (`write_requests`); the session's `select!` loop only reads frames…
  - 64: Busy (#9): `busy_reason` is the one decision (150 ms tick age, 300 ms heartbeat overdue — never raise the 300 ms); the session logs it on…
  - 65: Layout schema 2 (#21): every struct and the `Control` enum have `deny_unknown_fields`; the internally tagged `Section` has none of its own…
  - 66: `/api/status` carries `connect_failures`, `last_error` per instance and `layout.unresolved` (checked on layout accept and on connect…
  - 67: Client reports (#26, `client_report.rs`): `POST /api/client-report` is public (before a login; Access guards the internet path), 10 KiB…
  - 68: Writes (#43, protocol 2): a page's control write is a `set` (`seq`, page `t`, `final`), never a `cmd`; the router hands it to the…
  - 69: The event log (#43, `events.rs`): `EventLog::record(ev, fields)` never waits (a bounded channel; a full one counts `dropped`), one writer…
  - 70: Socket lines (#9, `ws.rs`): `client connected` / `client disconnected` carry `client` (the socket number, as on every `ws` line), `peer`…
  - 77: Idle pacing (#51, `outbox.rs`, `ws.rs`):
  - 78: The unfold keeper (#58, `router/unfold.rs`, `UNFOLD_CLIENT` = `ClientId::MAX`):
  - 79: The marker keeper (#68, spec D16, `router/markers.rs`, `MARKERS_CLIENT` = `ClientId::MAX - 1`; glue `router/markers_io.rs`):
  - 80: The Stream Deck (#52, `companion.rs`, `companion/client.rs`, `deck.rs`, `deck/holders.rs`, `router/deck.rs`): one Companion task like a…
  - 81: The Pro-Q 4 screen (#71 PR E; the whole design in `.claude/rules/plugin-window.md`):
  - 82: LUFS (#151 PR 2; spec `docs/superpowers/specs/2026-10-26-lufs-design.md` §4.4, §5, §3.4; plan…
- 84: The LUFS history keeps the fader (#253)
- 88: The LUFS history keeps the Live set (#255)

<!-- rules-split 616152fa 2c8586c8 9ce6bc9e 4857c6ed d04a0f51 1eb313b2 12bdfbc5 27b04ee6 -->

## Newest sections, in full

## Design facts to keep

[… the earlier parts of this section are in the reference file]

- **LUFS (#151 PR 2; spec `docs/superpowers/specs/2026-10-26-lufs-design.md` §4.4, §5, §3.4; plan `docs/superpowers/plans/2026-10-27-lufs-pr2.md`):** the devices send OSC datagrams to `127.0.0.1:<[lufs] port>` (39110 by default, `port = 0` off). **The listener** (`lufs_udp.rs`) binds 127.0.0.1 only (no config widens it), parses with the pure `fohmixer_proto::lufs::wire::parse` (`,iisssssii`, 512 bytes at most, every refusal a counted reason) and passes the per-key bound (`rules/lufs/bound.rs`: 10/s per `/lufs` key, 60/s per `/meter` key, 64 keys, a key that starts dropping one warn record): only counts reach `/api/status` `lufs.listener`, never a record per datagram. **The rule** (`rules/lufs.rs`, pure, tests `rules/lufs/tests.rs`): a key is (kind, Max id, four parents' names); its candidates are the served loudness points whose track name (a frame strip's anchor name, a marker strip's item of the marker keeper's list, the master's name read at the connect) and set name (read at the connect with `retries.rs`) match the key's; each candidate Live is asked once with the confirming walk (`rules/lufs/confirm.rs`, `MAX_READS` 4: the track's devices, the rack `parents[1]`, its chain `parents[0]`, a `MxDeviceAudioEffect` named `FohMixer LUFS`/`FohMixer Meter`): one Live answering ours matches, two is `two LUFS meters`, none is asked again after 10 s or a track-list change. Stale: 1000 ms (`/lufs`), 500 ms (`/meter`), `>=`. An input point (`+LUFS:<n>`) shows `S` (the owner's ruling of 27.10 evening, like trueLevel; `V` is still sent, never shown); an output point (`+LUFS`) `S` plus its fader's dB, silence when muted. A point's `state` record carries its `text` (`fohmixer_proto::lufs::text`: one decimal, `−∞` in silence). **The armed tracks' levels (Task 13):** `LEVELS_CLIENT` (`ClientId::MAX - 5`, in `Status`'s `own` lists) follows every point's `mixer_device volume` and `panning` `value` and `mute`, and an input point's `arm` (`router/lufs.rs` `follows`); a point with exactly one matched, fresh meter device gets `Act::Levels` (`fohmixer_proto::meter::post_fader`: Live's meter scale `(dB + 70) / 76` and its constant-power pan law, measured by probe P2; `rules::lufs::levels_of` needs mute, volume and pan known) on every change and `Act::LevelsGone` when that ends (stale, unmatched, offline, the point gone). The router puts the levels on the strip's own meter keys (`meter_keys`: the three `METER_PROPS`, with and without display) for every page subscribed (`Subs::clients_of`) and keeps them in `LufsIo::substituted`: the flush drops Live's own deliveries on those keys and a `sub` of one is answered with the levels, so a page never sees the two sources interleave; `LevelsGone` sends Live's cached value at once. The meter devices match only the served loudness points' strips (the PA singers carry `+LUFS:<n>`), not every strip. An armed input point with no meter device is `no meter device` after the 3 s grace; a LUFS problem wins over it, and it never hides the LUFS reading. A key with no candidate point asks for every online Live's set and master names again (`Act::ReadNames`, at most once per `NAMES_AGAIN_MS` 5 s per Live, counted from the last read: a Save As or a renamed master track is read at the connect only). A levels' start or end reaches a paced page through `Outbox::replace_value` (`router/lufs.rs` `replaces`), never the louder of the two sources. A point new to the layout (or back in it) is told its state once, `none` too (`Shown.told`); a Live that goes offline while a walk is out has its answers dropped. **The peaks in the event log:** `rules/lufs/peaks.rs` (pure, tests `peaks_tests.rs`) holds each `FohMixer Meter` key's loudest L and R over `PERIOD_MS` (10 s, from the first value above silence), and `Lufs::tick` gives out one record `{what: "meter_peak", ms, meters: [{device, parents, matched, left_db, right_db, level_left, level_right, muted}]}` (bulk, never warn; `left_db`/`right_db` the device's raw peaks; `level_*` the loudest `Act::Levels` the hub put on the strip's meter keys for those readings, Live's 0..1, per side, `null` when it sent none, 0 while muted; `muted` at any reading above silence of the period, so levels above 0 beside it mean a part of the period was open; `matched` at the key's latest value above silence: only a matched device reaches the bars), so an armed strip's output, and that its bars follow the fader, pan and mute, can be proved from an event's log; silence holds nothing, so an idle hub adds no line, and a period can end after its device went stale. The pages' path and its timing are untouched: the rule only updates a map. Host tests: `tests/it/lufs.rs` (`hub-hosts`), `Host::start_lufs` / `start_lufs_meters` (SimLive's meters moving). **The polls (#264, 1.58.0):** a polled-form datagram (wire version 2, `,iisssssiii`, the device's poll port 40000-49999, `wire::poll_port`) teaches `lufs_udp::Polls` its key's port (only when the bound kept the key, so at most `MAX_KEYS`); the listener's task (`tokio::select!` on its receive and a 200 ms `interval`, `MissedTickBehavior::Delay`) sends `wire::poll_datagram` to each port once per round (`poll_round`, ports deduplicated: a moved device's old and new key share one) from a second, never-read, non-blocking std socket (an ICMP reset of a closed port lands there, not in the listener's `recv`); a key lost (`poll_ports::PortKey::kept`: `rules::lufs::is_stale`, 1 s) drops its port (`PortTable::due`). Wire version 1 still parses with no port (the Meter, SimLive, a LUFS device before 1.58.0). `/api/status` `lufs.listener` `polled`, `poll_failed`, `polling`. Tests: `lufs_udp` unit tests (the windows' edges), `tests/it/lufs_listener.rs` (a device socket on a port of the range answering polls, then silent: one stale window of polls, then none; in the `windows` job's list).

## The LUFS history keeps the fader (#253)

`rules/lufs/history.rs` rings hold `(reading, fader)` per second (`Sample`, `slots_of`; `at` / `fader_at` over one `pair_at`); a minute line's point carries `f` (base64 like `v`, `faders_text`: left out when the whole minute is `HOLE`) with `serde(default, skip_serializing_if)`, so an older hub's line reads as no fader and an older hub ignores `f` (no `deny_unknown_fields` on `PointMinute`: never add one, it would break the newer hub's rollback). `bucket` takes the fader slots beside the readings (`fader_value`: the median of the known ones); a bucket's reading is `fohmixer_proto::lufs::bucket_of`, since #253 the gated energy mean (the page's column rule, so `1 H` / `3 H` buckets drop a breath as the page's columns do; #219 took the median). A point-minute is still written only when it sounds: a whole silent minute keeps no fader on disk (the last hour in RAM shows it), decided on #253. The fader comes from the LUFS rule's own `LEVELS_CLIENT` follow of `mixer_device volume` (`LufsIo.faders`, `router/lufs.rs` `samples_of`): no subscriber of its own, so `/api/status` counts and Live's listeners are unchanged.

## The LUFS history keeps the Live set (#255)

The recorder's second ring per Live set of a served point (`Recorder.sets`, `(play, song)` slots: `play_slot` 1/0/`HOLE`, `song_slot` the number or `HOLE`; `sample_with(ms, points, sets)`, `sample` passes none) writes a minute's `x` (`SetMinute {i, p, s, n}`: base64 like `v`, `n` the names of the songs the minute holds, `names_in`); a set-minute with no known second is left out, and a minute where only a set is known IS a line with `p` empty (decided on #255: a stop between songs, everything silent, stays on disk; ~1440 small lines a day while Live is open). `MinuteLine.sets` has `serde(default, skip_serializing_if)` and no `deny_unknown_fields`, as `f`. A window's buckets (`bucket_with`, `SetSlots`): `set_value` judges a bucket's `play_value` (`fohmixer_proto::lufs::play_of` of the KNOWN seconds: half or more play) once and its song, `song_of` of the playing seconds' songs, none for a bucket that does not play (the page's columns use the same two functions; `song_of` is linear); a window whose set is never known (`SetSlots::known`) sends `play` and `song` EMPTY, never a null per bucket; the series' `songs` only names songs a bucket holds, and the hour's names (the newest, a rename in Live) are added only when the window reaches the hour (`end > covers`). A second allocates nothing per set: `SetSample<'a>` borrows the instance (the served points') and the song's name (the router's song map), and `keep_name` writes a name only when it is new or changed. The router's glue is `router/lufs.rs` `sets_of` (each point's instance once) with `history_set`: `transport_now` and `history_song` (AUTOTUNE's `positions[set].time` on `songmap.maps[set]` only while `autotune.current_maps` holds the set, `songmap::song_name_at`): a set without AUTOTUNE targets records the transport only. `Span.name` (`songmap::song_name`, `serde(skip)`: `/api/songmap` and the map's own JSON are unchanged).
