---
paths:
  - "crates/fohmixer-proto/src/happening.rs"
  - "crates/fohmixer-hub/src/rules/happening.rs"
  - "crates/fohmixer-hub/src/rules/happening/**"
  - "crates/fohmixer-hub/src/router/happening.rs"
  - "crates/fohmixer-hub/src/router/happening/**"
  - "crates/fohmixer-hub/src/routes/happening.rs"
  - "crates/fohmixer-hub/tests/it/happening.rs"
---

# What goes on in the hall (#334): speech, music or neither, for the program that mixes the stream

The module headers say how the rule, the router's half and `GET /api/happening` work. What the code cannot show:

- **The transport of the band's set says nothing.** On 13.12.2026 it ran on inside one song through the whole sermon: a rule by the transport changed 59 times in that service, the one by loudness 9 times (20.12.: 3 times). Its limit may lie anywhere from -40 to -55 LUFS on both days. Before a number of the rule changes, try it on those two services: `rules/happening/tests.rs` has them.
- **On the FOH PC, once:** `[happening]` by hand into `fohmixer-hub.toml` (the example is in `config.rs`; an install keeps it), then `fohmixer-hub happening set-token` as `stream-proof set-token` is done (`deploy-pc.md`), then a restart of the hub. Readers are on the LAN: the door is shut to whatever comes through the tunnel.
- **`/api/status` `happening`** says whether the token is set, how many read, which strips of the table the served layout has no loudness point for (`missing`; a point whose device is silent or gone is in `lufs.strips`) and what was told last. Each change is a `happening` record of the event log.
- **The engineer sees the kind** as one calm line under the scene's in the column's foot (`now speech · 10:42`; the owner's approved `docs/mockups/happening-v1.html`). Neither: the line is empty and keeps its place, so no key above it moves; a phone on its side has no line, its rail needs the pixels. A page is told by `ServerMsg::Happening`; the MBC operator's page is not.
- The reader's side of the agreement: five seconds without a word is "neither"; it holds its gain then.
