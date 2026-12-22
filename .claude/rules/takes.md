---
paths:
  - "crates/fohmixer-hub/src/rules/takes*"
  - "crates/fohmixer-hub/src/rules/takes/**"
  - "crates/fohmixer-hub/src/router/takes*"
  - "crates/fohmixer-hub/src/router/takes/**"
  - "crates/fohmixer-hub/tests/it/takes.rs"
  - "crates/fohmixer-proto/src/takes.rs"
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
- **`unsure` in a name** means: do not place it by its number.
- **The helper tracks belong to the rule:** a clip found running there with no take of its own (left by a hub that went) is stopped at the next check.
- **The script may run one batch over several of Live's ticks** (`Drain`), so every shot reads `is_playing` before its fire (a fire after a stop starts Live: the rule halts it) and a look reads the song time before and after the position.
- **Live tells no list change for a rename** (as for the markers): a track renamed into place is found at the next list change or connect.
- **`pairs` is written as the inline list**, never as `[[takes.pairs]]`: the installer keeps a table only up to the next line that starts with `[`.

## Placing them afterwards (`tools/place-takes/`)

`place_takes.py`'s docstring says what it does and how to run it. What the code cannot show:

- **On the PC** the four files and `tools/live-probe/probe.py` lie in one folder, run with the PC's Python: `python place_takes.py --config <data folder>\fohmixer-hub.toml`, read the plan, then the same with `--write`. Its output and its log hold real track names: never on a ticket.
- **The hub's log is needed**, not only the names: only its `jump` records tell where a take must be cut, and a take without a closing record there stays in its slot. The log keeps 60 days.
- **The `takes` records are an interface now:** the tool reads `fire`, `jump` (`from`), `measured` (`track`, `slot`, `song`, `start`), `drifted`, `early_end` and `ended` (`takes`: `track`, `slot`, `beats`). `it takes::the_placing_tool_puts_the_hubs_takes_into_the_arrangement` runs the tool on the real hub's records: keep it when one changes, a renamed `jump` would place tails.
- **A song that was recorded at an earlier event has clips on the vocal track:** the new take stays in its slot then, on purpose. Clear the place in Live by hand and run it again.
- **Save with Save As** afterwards: Live does not mark the set as changed.
- **Not proven yet on the real Live** (SimLive assumes it): a copy from the helper track to another track, and that the end marker of a take is the recording's end once its loop is off (a take that ends on a whole beat stays in its slot, because that could be the loop's end).
- **A small jump the rule does not see** (forward under 2 beats, back under 0.25) in the last seconds of a take is in no record: `drifted` needs two looks 2 s apart. That tail then lies off by the size of the jump.
