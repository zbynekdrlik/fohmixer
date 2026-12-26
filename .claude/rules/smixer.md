---
paths:
  - "crates/fohmixer-hub/src/smixer.rs"
  - "crates/fohmixer-hub/src/smixer/**"
  - "crates/fohmixer-hub/tests/it/smixer.rs"
  - "crates/fohmixer-hub/src/link/server.rs"
---

# smixer in the MBC Live's place (#314)

`smixer.rs` says how the switch works. What the code cannot show:

- **The switch on the PC** (as any user that may write the data folder; the hub runs on): `FOHMIXER_DATA=<data folder>`, then `fohmixer-hub.exe smixer on` / `smixer off`; `smixer` alone says which it is. `/api/status` `instances[].smixer` on both hubs tells that it is done, a `smixer` record stands in both event logs.
- **The hub goes with the stream by itself (`smixer/follow.rs`)** once `fohmixer-hub.exe smixer follow <address of dcontroller's last scene>` was run on the MBC PC (the address stands in `smixer.json`, so an install keeps it). `on` and `off` by hand are refused meanwhile: `smixer follow off` first, for a trial with the stream and the hub apart. `/api/status` `follow` has the last scene and the last fault, the event log a `follow` record for each move, loss and end of a loss. The task `follow-stream` on the MBC PC (a Python stand-in for the service of 27.12.2026) goes with the install that brings this, before the command is run: two that write the file hide each other's faults.
- **Never `-MbcPort` for it:** that is the port of Live's own control script, in the toml and in the script's copy. The installer never touches `smixer.json`.
- **Both hubs from 2.0.0.** An older FOH hub works through the link but says "start Live" and logs one unreadable frame a link; an older MBC hub does not know the file: a rollback below 2.0.0 is back on Live by itself, whatever the file says.
- **Loudness is the mixer's own:** Live's LUFS devices go on sending to the hub, but their readings are not taken for smixer's channels. smixer sends its own on the same port (39110) since its 0.11.0; without them `STREAM LUFS` says `no LUFS meter` and every strip has its `!`.
- **The FOH hub comes back a little later:** about 0.3 s when the mixer it leaves answered; when that one was down, up to 2 s more (the FOH hub's own retry wait runs out first).
- **smixer follows Live's faders and mutes while the hubs are on Live**, over 39103. A fader moved on smixer (hubs on it) does not go back to Live, so after a trial smixer's moved strips stand beside Live's until they are put back.
- **After every connect the pages wait for the strips' places (#329, `router/places.rs`, the page's `store/places.rs`):** an instance reads offline on them until its Tuner markers are read, about 1 s, also for the same set; the event log's `places` record says how long (`late`: no read came within 5 s, the pages went on with the layout as it was). A write is refused until its page says `shows` with the layout the instance came back with. A client that never says it is not checked, so a test page that writes across a reconnect sends it itself.
- **Changing an input route on the running MBC Live costs missed audio blocks** (seen at the trials of 26.12.2026): set the routes before the service, never during it.
