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

# The voices recorded in a silent hall (#360): the key REC VOICE

One tap mutes the hall (`[voice]` `silence`) and records every microphone of `[voice]` `mics` raw, the preacher's and the singers', each into a file of its own; the next tap gives the hall back, and so do 20 minutes in which no microphone heard a voice, and an event that begins. The ears and the stream keep everything. What the code cannot show:

- **Two mutes make the hall silent, not one:** the return that feeds the PA, and the ceiling loudspeakers' own track, which is fed **before** the PA's mute. A new way to a loudspeaker needs its mute in `silence`.
- **The hall opens only by what the hub closed.** It keeps the mutes that were open before in `voice.json` of the data folder (a mixer's in `voice-mixer.json`, #390), from before the first one is written; a mute that was on stays on. Each mute is given back for itself, and one that was seen open again leaves the file at once: whoever mutes it after that means it. Somebody who opens one while it records ends it (`hall was opened`). A hub that stops gives the hall back **before** its way to Live ends (`HubInner::voice_stopped`); one that died does it at its next start, which the launcher makes after 2 s (`Start-FohmixerHub.ps1`); more than an hour after a hub last said that it holds them (it says so every 30 s) the next one touches nothing (`hall still muted`).
- **`silence` may hold a Live's tracks and a mixer's strips together (#385):** only those of what stands in the instance's place count, so master-mixer in the master's place and the way back need no change there. A recording under way ends when the other one comes (#390); mutes that the one that goes does not take any more wait in its own file and are given back when it is there again within the hour. A hub that finds none for what stands there, or fewer of a mixer than of the Live, does not start: a way of the hall would stay open. With a mixer the ceiling is a strip with a mute of its own.
- **`silence` names a device's parameter by its names** (`devices[name=Utility] parameters[name=Mute]`), never by places: a device put in before it would move them, and the hub would write another knob.
- **`TAP AGAIN`** is asked when a person has the set, something sounds in the hall or is heard on the way to a loudspeaker; the hub decides, the page only sends the second tap with `sure`. A server that does not answer refuses without a second word.
- **An event never costs the hall its PA (decided 31.12.2026):** while one runs the key refuses (`event is on`) as long as the PA is open. Behind a PA that somebody has muted already it records after `TAP AGAIN`: the band's rehearsal in its ears lies inside the plan's time of the service. For the same reason a recording that found the PA muted goes on when an event begins; one that muted the PA itself ends then. **The PA's mute is therefore the first of `silence`.**
- **Whether an event runs is asked of the plan (`[voice]` `events`, dcontroller's `GET /api/events`), never only of the locks:** a person's hold comes before an event's there, so while the engineer has LOCK on, the locks name the engineer all through a service. The plan also says when the next event begins; it is asked on every 30 s while it records, and the last answer counts.
- **A microphone's track** is a helper in the set, made by hand and saved: input the microphone's own card channel, output `Sends Only`, monitoring `In` (with `Off` its devices hear nothing), the `Listen` rack switched off (the hub switches it). A `Listen` device on a strip people mix with would hear the strip's plug-ins. The preacher's is `VOICE IN` in the master; the singers' are the band's `REC take` tracks (#299), for their microphones reach only the band's Live.
- **The files' names carry the microphone's number in `mics`, never its track's name** (`voice-<day>-<time>-1.wav`): a singer's track is named after the singer. All files of a recording begin at the same moment, that of the first sound after every microphone came, by the time each matrix arrived: right to a few hundredths of a second, not to the sample.
- **One microphone that is missing does not stop the others:** one that sends nothing in the first 5 s is left out of the whole recording; one that goes away meanwhile is waited for, but after a restart of its Live it does not come back (the set opens with its `Listen` rack off, and only a start switches it on). The key says `5/6 mics` in place of `hall silent`.
- **A file** is mono, 24 bits, at Live's rate: `.wav.part` while it is written, `.wav` when it is whole; a `.part` left behind is mended at the hub's start. With more than 200 ms of sound missing the key says `sound has gaps` (the `end` record has `missing_ms` and `lost`): record it again. Nothing deletes recordings.
- **An older hub refuses the whole `fohmixer-hub.toml` that has `[voice]`:** the table is written by hand after the install, and goes out before a step back. Every later install keeps it (`Resolve-FohVoice`).
