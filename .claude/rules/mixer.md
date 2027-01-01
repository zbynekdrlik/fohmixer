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

- **On the PC:** `Install-Fohmixer.ps1 -MbcLink http://<address>:<port>` writes it in the link's place and a later install keeps it; `-MbcLink ws://...` puts the link back (the way back, no build needed). The key as the band user: `fohmixer-hub mixer set-key` (stdin). Without a key the instance stays offline and `/api/status` says so.
- **One key for all mixers** until a second one is there.
- **A strip is known by its id, never by its place:** a mixer that lists its strips in another order moves nothing on the surface. A Live's strips have no id, so `places.rs` holds its pages back after each connect; a mixer's pages wait only for the strips it gives with the connect.
- **`mixer-strips.json`** (data folder) is the Tuners of such a mixer: `{"mbc": {"strip:vox": "+G:MBC:1 +LUFS", "stream": "+CTRL:stream"}}`. Read at the start of the hub. A strip that is not in it and has a fader stands in the group named as the instance.
- **Loudness comes from the mixer itself** (before its fader, `STREAM LUFS` as sent): none of our LUFS devices is missed there, so a strip never says `no LUFS meter`; nothing for a second shows no number.
- **The tests' mixer is `crates/fohmixer-desk`** (#379), the mixer's side of the shared crate: a library for the hub's tests and a program for the browser tests (`--mixer` of the harness, which puts it in the link's place with `POST /hub/mixer`). It is in no bundle and not mutated. Against the real smixer: its repo's `cargo run -p sx-mixer --example rehearsal -- <port> <port>` (build `-p sx-mixer -p sx-server --bins` first), its key made at least 32 characters long, which our hub asks for.
