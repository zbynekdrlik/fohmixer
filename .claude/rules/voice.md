---
paths:
  - "crates/fohmixer-proto/src/voice.rs"
  - "crates/fohmixer-hub/src/voice.rs"
  - "crates/fohmixer-hub/src/voice/**"
  - "crates/fohmixer-hub/src/router/voice.rs"
  - "crates/fohmixer-hub/src/routes/voice.rs"
  - "crates/fohmixer-hub/tests/it/voice.rs"
  - "crates/fohmixer-ui/src/behave/voice.rs"
  - "crates/fohmixer-ui/src/components/voice.rs"
  - "crates/fohmixer-ui/voice.css"
  - "e2e/tests/voice.spec.ts"
---

# The preacher's voice recorded in a silent hall (#360): the key REC VOICE

One tap mutes the hall (`[voice]` `silence`), records the microphone raw and gives the hall back at the next tap, after 20 minutes, or when an event begins. The ears and the stream keep everything. What the code cannot show:

- **Two mutes make the hall silent, not one:** the return that feeds the PA, and the ceiling loudspeakers' own track, which is fed **before** the PA's mute. A new way to a loudspeaker needs its mute in `silence`.
- **The hall opens only by what the hub closed.** It keeps the mutes that were open before in `voice.json` of the data folder, from before the first one is written; a mute that was on stays on. Each mute is given back for itself, and one that was seen open again leaves the file at once: whoever mutes it after that means it. Somebody who opens one while it records ends it (`hall was opened`). A hub that stops gives the hall back **before** its way to Live ends (`HubInner::voice_stopped`); one that died does it at its next start, which the launcher makes after 2 s (`Start-FohmixerHub.ps1`); more than an hour later it touches nothing (`hall still muted`).
- **`silence` names a device's parameter by its names** (`devices[name=Utility] parameters[name=Mute]`), never by places: a device put in before it would move them, and the hub would write another knob.
- **`TAP AGAIN`** is asked when a person has the set, something sounds in the hall or is heard on the way to a loudspeaker; the hub decides, the page only sends the second tap with `sure`. An event refuses without a second word, and so does a server that does not answer.
- **Whether an event runs is asked of the plan (`[voice]` `events`, dcontroller's `GET /api/events`), never only of the locks:** a person's hold comes before an event's there, so while the engineer has LOCK on, the locks name the engineer all through a service. The plan also says when the next event begins; it is asked on every 30 s while it records, and the last answer counts.
- **The microphone's track** is a helper in the set, made by hand and saved: input the microphone's own card channel, output `Sends Only`, no arm, the `Listen` rack switched off (the hub switches it). A `Listen` device on the preacher's own strip would hear the strip's plug-ins.
- **The file** is mono, 24 bits, at Live's rate: `.wav.part` while it is written, `.wav` when it is whole; a `.part` left behind is mended at the hub's start. With more than 200 ms of sound missing the key says `sound has gaps` (the `end` record has `missing_ms` and `lost`): record it again. Nothing deletes recordings.
- **An older hub refuses the whole `fohmixer-hub.toml` that has `[voice]`:** the table is written by hand after the install, and goes out before a step back. Every later install keeps it (`Resolve-FohVoice`).
