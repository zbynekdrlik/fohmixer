---
paths:
  - "crates/fohmixer-hub/src/rules/takes*"
  - "crates/fohmixer-hub/src/rules/takes/**"
  - "crates/fohmixer-hub/src/router/takes*"
  - "crates/fohmixer-hub/src/router/takes/**"
  - "crates/fohmixer-hub/tests/it/takes.rs"
  - "crates/fohmixer-proto/src/takes.rs"
  - "crates/fohmixer-hub/src/r*/rec.rs"
  - "crates/fohmixer-ui/src/behave/rec.rs"
  - "sim/Live/_session.py"
  - "tools/place-takes/**"
---

# Vocal takes in Session slots (#299)

The rule (`rules/takes.rs`) and its glue (`router/takes.rs`) say themselves what they do; here is only what the code cannot show.

- **Why not the arrangement:** a take recorded there costs missed audio blocks at the next start (dasio#22). The hub therefore never creates, deletes or moves a clip or a track; a script places the takes afterwards.
- **`[takes]` is written by hand on the PC** (it holds real track names, so never a copy here) and the installer keeps it (`Resolve-FohTakes`). Without it the rule does not exist.
- **Arrangement record stays the master switch** until the owner's trial passed: `record_mode` on means no takes, also in the middle of a song.
- **Live's facts the rule rests on** (measured on 12.4.16): firing an empty slot of an armed track starts a recording on a whole sample; firing any slot while Live stands starts the transport; a slot left recording at a stop plays back at the next start, so every end is `stop_all_clips(false)`. `ClipSlot.stop()` takes no quantization argument and would follow the set's.
- **A take is one straight piece** of the arrangement: position 0 of the clip lies at the beat in its name. A take ended by a jump runs on for about one round trip after it: that tail belongs to the place jumped to, so the placing must cut it (the `jump` record's `from`).
- **Red only while the takes are on** (#347, the owner found the arms lit on an ordinary day): the rule arms the helper tracks when the switch goes on and disarms them when it goes off, so nobody leaves them armed, and the set is saved with them off. The vocal tracks themselves need no arm: their monitoring is In. The rule sets an arm at the switch's change and at the first arm it hears after a connect; a change by hand after that stays and reads `not armed`.
- **The set itself switches the takes off at its beginning** (#355, 29.12.2026): the part `START` (beats 0 to 8) holds the clip `MODE Control Rec OFF`, and it works while Live stands too, within 0.13 s of the place going there. A stop while Live already stands puts the place at beat 0 (Live's own second stop), so it switches the takes off as well; a script therefore stops Live only while it plays.
- **`unsure` in a name** means: do not place it by its number.
- **A small jump** (forward up to 2 beats, back up to 0.25) is no `jump` for the rule. The looks find one of any size, but only 2 s apart; between them the playhead heard against the tempo raises a doubt (`doubt` record), which the next look decides. A take that ends with a doubt open is `unsure`. A last look after the end is not possible: a stopped clip's `playing_position` is 0. What still leaves no trace, when the take ends before the next look: a jump under about 0.1 beat (forward: plus what the playhead was told late just then), one back by up to about 0.2 beat in the last 0.2 s, and a jump of any size that Live tells only after the stop (in one tick of the script the playhead goes first).
- **The helper tracks belong to the rule:** a clip found running there with no take of its own (left by a hub that went) is stopped at the next check.
- **The script may run one batch over several of Live's ticks** (`Drain`), so every shot reads `is_playing` before its fire (a fire after a stop starts Live: the rule halts it; that start can be heard before the fire's answer, so after such a stop a start waits for the answer, `Takes::overtaken`) and a look reads the song time before and after the position.
- **Live tells no list change for a rename** (as for the markers): a track renamed into place is found at the next list change or connect.
- **`pairs` is written as the inline list**, never as `[[takes.pairs]]`: the installer keeps a table only up to the next line that starts with `[`.
- **A take belongs to a microphone (#374):** the sound engineer gives a singer another microphone by the vocal track's input alone, and the helper track that has that input records them, whichever pair it is of; so there is a helper for each microphone a singer may take. Nothing sets an input by itself: one change of a track's input channel holds the whole Live for 4.85 s, no fader works meanwhile (measured on the PC, 1.1.2027, a helper track like a vocal one; a person's own change in an event cost the same). Before that, the helper whose input differed was refused, and one singer's voice was missing from three songs of an event.

## REC and the recording watch (#172)

- **With `[takes]` the takes say what REC shows** while arrangement record is off (`rules/takes/watch.rs`, `RecState::watch`): a helper track that cannot record turns REC to `NOT REC` only once a song plays; before it, its problem is in `/api/status` and the `takes` records (`checked`, a warning).
- **REC's hold only turns arrangement record off then.** It does not switch the switch track's mute: until track 47's output is changed, an unmuted track 47 is what presses arrangement record, and a mute does not end running takes.
- **A new song shows REC without its pulse for a moment** (about 0.1 s, until a look saw the new takes record), with two `rec` records.
- **The E2E's set and the hub test's** is `sim/fixtures/takes-site.json`; the harness's `/hub/takes` writes the table.

## Placing them afterwards (`tools/place-takes/`)

`place_takes.py`'s docstring says what it does and how to run it. What the code cannot show:

- **On the PC** the five files, `tools/live-probe/probe.py` and `tools/live-lock/live_lock.py` lie in one folder, run with the PC's Python: `python place_takes.py --config <data folder>\fohmixer-hub.toml`, read the plan, then the same with `--write` (it holds the band's lock meanwhile, `live-lock.md`). Its output and its log hold real track names: never on a ticket.
- **The hub's log is needed**, not only the names: only it tells where a jump cut a take, and a take without a closing record there stays in its slot. The log keeps 60 days.
- **The `takes` records are an interface now:** the tool reads `fire`, `jump` (`from`), `measured` (`track`, `slot`, `song`, `start`), `drifted`, `early_end` (`jump`, `sure`, `singers`) and `ended` (`jump`, `takes`: `track`, `slot`, `beats`, `sure`, `singers`), the `vocals` of `tracks`, and the `ts` of `fire` and of the closing record; of the `lufs` records it reads what a point showed (`what: "state"`). The closing record's `jump` counts; the `jump` record only speaks when a closing record has no such field. `it takes::the_placing_tool_puts_the_hubs_takes_into_the_arrangement` runs the tool on the real hub's records: keep it when one changes, a renamed `jump` would place tails.
- **A song that was recorded at an earlier event has clips on the vocal track:** the new take stays in its slot then, on purpose. With `--replace-old` it replaces what lies in its range, as arrangement record does (owner's decision on #299). Writing then needs `--set-copy <file>`: save the set with the takes in its slots, then copy that file (a dated copy beside it), read the plan (`REPLACES …` names each clip), then add `--write`. "Something else than the plan says": start it again and read the new plan. A rehearsal and the event give two takes of a song: with `--replace-old` the later one goes over the earlier, where it ran, also when the later one is only a short try (arrangement record did the same). Which is later: a take goes by its fire in the hub's log (a helper that recorded nothing for a while has an old file waiting, #374), a clip that lies there by the time of its audio file, never by its name: one laid by hand has a file too, and the log ends after 60 days. A file's time is when Live made it, and Live makes a track's next file as the recording before it starts (the first one as the track is armed): it tells the order on a track, never when a file was recorded, and never which take it is (its length does). Measured on 165 takes of 27.12.2026 and 600 older recordings. So a clip recorded straight into the arrangement after a take, on a track armed long before, counts as the earlier one: read the plan's `REPLACES` lines. To keep the earlier one, empty the later one's slot first.
- **A loop in a prayer gives a take a round** (27.12.2026: 20 rounds of the last song, no one singing in any of them). The tool leaves such a take by the hub's loudness history of its vocal track (no second above −40 LUFS, the trims' line) and never lays it over a sung one; run it with `--empty-silent` after a service, else the slots fill up and the next service has none. The history leaves out a minute in silence and one with no reading at all alike, so a minute that is missing counts as silence only when the log says that the point showed `silent` all the time. What is not known (the hub was restarted in that minute, no `+LUFS` meter on the track, something loud only in the take's first 3 s, a file made only after the take began) the plan says (`whether anybody sang in it is not known`), and such a take goes over nothing: listen to it, then `--unheard-too`. On the takes of that day it marked the same 20 of the service as sung as a person did.
- **A recording's file has two times and neither is the right one alone:** its last write stood at the take's beginning on 27.12.2026 and at its end on 31.12.2026 (then every take read as unknown). Live makes the file when the recording before it starts, or at the arming.
- **Save with Save As** afterwards: Live does not mark the set as changed.
- **Proven on the real Live 12.4.16 (22.12.2026):** a copy from the helper track onto the vocal track lands at the start in its name; Live gives the set's path; a copy replaces what lies in its range and leaves the rest of an old clip where it was (each read back by the tool, an older clip around it split in two); a take ended by an ordinary stop is sure. After the recording the loop ended where the end marker did, not on a whole beat; the tool still reads the length again with the loop off.
- **A clip without a loop ends at `loop_end`**, for a copy too. Setting `end_marker` does not move it.
- **Not proven yet:** that the part of an old clip that stays sounds where it did (the tool reads its place and file, not its content), and that a stop right after a jump never arrives before the jump's place.
