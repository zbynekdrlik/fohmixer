---
paths:
  - "crates/fohmixer-hub/src/mixer.rs"
  - "crates/fohmixer-hub/src/mixer/**"
  - "crates/fohmixer-hub/tests/it/mixer.rs"
  - "crates/fohmixer-desk/**"
  - "e2e/tests/mixer.spec.ts"
---

# A mixer that is no Live (#379)

An instance with `mixer = "http://<address>:<port>"` is followed by the shared crate `wstack-mixer` (`mixer.rs`): smixer first, master-mixer with the same code. The rest of the hub and the pages see it as an instance like a Live, in a Live's own words (`mixer/words.rs`), so nothing behind the client knows two kinds. What the code cannot show:

- **On the PC:** `Install-Fohmixer.ps1 -MbcLink http://<address>:<port>` writes it in the link's place and a later install keeps it; `-MbcLink ws://...` puts the link back (the way back, no build needed). In the master Live's place (#385) the same with `-MasterMixer http://<address>:<port>` and `-MasterMixer live`.
- **Each mixer has its own key**, as the band user: `fohmixer-hub mixer set-key <instance>` (stdin). Without one the instance stays offline and `/api/status` says so. The key of a hub up to 2.20.0 had no name and is not read any more.
- **A strip is known by its id, never by its place:** a mixer that lists its strips in another order moves nothing on the surface. A Live's strips have no id, so `places.rs` holds its pages back after each connect; a mixer's pages wait only for the strips it gives with the connect.
- **`mixer-strips.json`** (data folder) is the Tuners of such a mixer: `{"mbc": {"strip:vox": "\"Vox\" +G:MBC:1 +LUFS", "stream": "+CTRL:stream"}}`. Read at the start of the hub; one that cannot be read is a warning in the log, and every strip has the default group then. **Every strip gets its label there:** the layouts, colours, mute alarms, guards and scenes keep a strip by its label, so one that takes the mixer's name as its label loses them all when somebody renames it at the mixer. A strip that is not in it and has a fader stands in the group named as the instance.
- **Loudness comes from the mixer itself** (before its fader, `STREAM LUFS` as sent): none of our LUFS devices is missed there, so a strip never says `no LUFS meter`; nothing for a second shows no number.
- **Its sound (#385)** comes on the same connection, without a `Listen` device or a rack: 🎧 and the band's recording hear a strip at the place its loudness is measured first (before its fader), a microphone's recording at the first of its places (master-mixer: `in`, behind the trim, so the trim is in the file; a Live's helper track has none). smixer gives no sound of its strips (1.1.2027): 🎧 says `no source` there.
- **The recordings' tables hold both names (#385):** beside `track` a track of `[review]` `path` and a microphone of `[voice]` `mics` have `strip = "<id>"`. Only that of what stands in the instance's place counts (`ReviewCfg::at`, `VoiceCfg::at`, where the config is read), so the mixer and the way back to the Live need no change there. A mixer without the strip's id is an error of the config, which the installer finds before it changes anything. `[review]` `hall` is a Live's track: with a mixer there the review's page has no PA key yet.
- **The tests' mixer is `crates/fohmixer-desk`** (#379), the mixer's side of the shared crate: a library for the hub's tests and a program for the browser tests (`--mixer` of the harness, which puts it in the link's place with `POST /hub/mixer`). It is in no bundle and not mutated. Against the real smixer: its repo's `cargo run -p sx-mixer --example rehearsal -- <port> <port>` (build `-p sx-mixer -p sx-server --bins` first), its key made at least 32 characters long, which our hub asks for.
