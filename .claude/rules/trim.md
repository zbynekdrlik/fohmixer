---
paths:
  - "crates/fohmixer-proto/src/trim.rs"
  - "crates/fohmixer-proto/src/trim/**"
  - "crates/fohmixer-hub/src/rules/lufs/verdict*.rs"
  - "crates/fohmixer-hub/src/rules/lufs/known*.rs"
  - "crates/fohmixer-hub/src/router/trim.rs"
  - "crates/fohmixer-hub/src/router/trim/**"
  - "crates/fohmixer-hub/src/trims.rs"
  - "crates/fohmixer-hub/src/trims/**"
  - "crates/fohmixer-hub/src/routes/trim.rs"
  - "crates/fohmixer-hub/tests/it/trim.rs"
  - "crates/fohmixer-ui/src/behave/trim.rs"
  - "crates/fohmixer-ui/src/behave/trim/**"
  - "crates/fohmixer-ui/src/components/detail_trim.rs"
  - "crates/fohmixer-ui/src/components/trim_change.rs"
  - "crates/fohmixer-ui/src/store/live/trims.rs"
  - "crates/fohmixer-ui/trim.css"
  - "e2e/tests/trim.spec.ts"
---

# The mics' input trims (#319, the owner's approved `docs/mockups/trim-v1.html`)

The module headers say how the verdict, the write and the kept lines work. What the code cannot show:

- **A value written through the LOM does not mark Live's set as changed:** Live closes without asking and the old trim comes back. So the hub remembers what a page wrote (`known.json`), and the set has to be saved in Live after a change.
- **`trim-day` once per past day** (as any user that may write the data folder; the hub runs on): `FOHMIXER_DATA=<data folder>`, then `fohmixer-hub.exe trim-day 2026-12-20 08:00 11:30`, the service's window in **UTC**. It reads `lufs-<day>.jsonl` (gone after a year; `--readings <folder>` for a copy) and the labels from the same day's event log. A day that has lines is refused; to build it again with another window, move its `trim/trim-<day>.jsonl` away first. Those readings know no mute: leave out by hand a mic whose track was muted that day.
- **The day is the UTC day**, as the hub's other day files: a rehearsal and a service of one evening are one line.
- **A gate no mic passes** (`THIS SERVICE` stays a dash): the band's transport must play, the track must be open (not muted) and pass its input (In, or Auto and armed), and the reading lie over −40 LUFS. The mute counts because the device reads a muted track's microphone too: until 2.17.0 two singers' history held another singer's services, with the microphone both tracks had (#374). `/api/trim/days` and the `trim` records of the event log say what was counted.
- **The advice counts only services sung into the microphone the track has now (#374):** the hub follows each mic's input channel, another one begins a new part of the day like a turned trim, and the kept lines say `input`: the sound card's number alone (`6` of `6 Hand mic`), so no person's name is kept and a renamed channel stays the same one. A line without it (from before 2.17.0, or `trim-day`) counts for every microphone.
- **In the tests** nothing has to be sung: SimLive's `trimdev <track> add <tenths> <name>` puts a Utility on a track, the harness's `POST /hub/trim` starts the hub with a running day and kept services (`e2e/tests/trim.spec.ts` `kept`).
- **The strip and `ALL MICS` ask one rule (#369):** `behave::trim::suggested`, over the kept days of the last three services, never the hub's `hint` of the running day: that is gone after midnight UTC and after every start of the hub, and trims are turned days later. The strip says by how much to turn the trim (#378), the table the value to set beside the one now: the value on the strip (`+13` at a trim of +8) was read as 13 dB more. A page reads the kept days itself when `days_due` says so.
