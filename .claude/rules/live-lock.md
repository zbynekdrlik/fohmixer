---
paths:
  - "tools/live-lock/**"
  - "tools/live-probe/**"
  - "tools/place-takes/**"
  - "crates/fohmixer-proto/src/lock.rs"
  - "crates/fohmixer-hub/src/lock.rs"
  - "crates/fohmixer-hub/src/lock/**"
  - "crates/fohmixer-hub/src/router/lock.rs"
  - "crates/fohmixer-hub/src/routes/lock.rs"
  - "crates/fohmixer-hub/tests/it/lock.rs"
  - "crates/fohmixer-ui/src/behave/lock.rs"
  - "crates/fohmixer-ui/src/components/lock.rs"
  - "crates/fohmixer-ui/lock.css"
  - "e2e/tests/lock.spec.ts"
---

# Who works in the Ableton sets (#346): one lock a set, kept by dcontroller

Its `docs/work-locks.md` is the contract, `tools/live-lock/locks_server.py` the server of it that every test here uses. `live_lock.py`'s docstring says how a tool and a session hold a lock. What the code cannot show:

- **Before anything in a running set** (a song played, a clip or a track written, a restart of Live, a measurement in it, AbleSet) a session takes that set's lock, looks at it before each step and gives it back: `band-live` also covers AbleSet, `master-live` the hall's set. Reading Live needs none. `person`: the sound engineer or the worship leader is there, nothing of ours starts.
- **Building in a running Live clicks, playing does not:** while two tracks, their clips and a plug-in were made in the master Live, dasio's tone from it broke 6 times in 50 s; in the 31 minutes the plug-in then ran, never (#350, 28.12.2026). So tracks, devices and clips are made before the hall needs sound.
- **A copy of a set is opened only with the band's program** (the band's starter, the band's own set closed; `band-live`). A double click on a set opens it in the master's program on the master's own processors: the hall's master broke 370 times in 16 minutes beside such a copy, and AbleSet, started then, waits for its Live for ever (#351, 28.12.2026).
- **The key LOCK lies behind MORE** (#383, the owner, 1.1.2027): it is for the rare hour in which the AI sessions must stop. Nobody needs it to learn of an event, mcontrol says that to everybody. It stands in the column only while a person holds the sets.
- **The hub's own writes need no lock:** they are the engineer's hands and the rules of the surface.
- **A person's hold is never ended for them.** When the owner says in the chat that somebody works there, or is done, a session writes or ends that hold itself (`POST .../person`), with the `since` it has just read.
- **`[lock]` on the FOH PC** is written by hand into `fohmixer-hub.toml` (the example is in `config.rs`; an install keeps it), only once the hub that knows the table runs there: an older one refuses the whole file. `who` is `<account>/<project>` and never stands in this repo.
- After a restart dcontroller answers with errors for about 15 seconds: "not known" on the key, no work for a tool.
