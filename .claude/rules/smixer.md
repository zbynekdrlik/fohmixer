---
paths:
  - "crates/fohmixer-hub/src/smixer.rs"
  - "crates/fohmixer-hub/tests/it/smixer.rs"
  - "crates/fohmixer-hub/src/link/server.rs"
---

# smixer in the MBC Live's place (#314)

`smixer.rs` says how the switch works. What the code cannot show:

- **The switch on the PC** (as any user that may write the data folder; the hub runs on): `FOHMIXER_DATA=<data folder>`, then `fohmixer-hub.exe smixer on` / `smixer off`; `smixer` alone says which it is. `/api/status` `instances[].smixer` on both hubs tells that it is done, a `smixer` record stands in both event logs.
- **Never `-MbcPort` for it:** that is the port of Live's own control script, in the toml and in the script's copy. The installer never touches `smixer.json`.
- **Both hubs from 2.0.0.** An older FOH hub works through the link but says "start Live" and logs one unreadable frame a link; an older MBC hub does not know the file: a rollback below 2.0.0 is back on Live by itself, whatever the file says.
- **Live's own LUFS devices go on sending to the hub beside smixer:** in a rehearsal the readings are Live's, by agreement with smixer (#314).
- **The FOH hub comes back a little later:** about 0.3 s when the mixer it leaves answered; when that one was down, up to 2 s more (the FOH hub's own retry wait runs out first).
