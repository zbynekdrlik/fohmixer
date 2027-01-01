# fohmixer — Project Instructions

## Overview

fohmixer is a custom touch FOH mixer for our two Ableton Live instances: a thin FohMixer remote script exposing Live's native LOM, a Rust hub, a Leptos PWA. Program spec: `docs/superpowers/specs/2026-09-28-fohmixer-program.md`; tickets #3 (program) and #4–#10 (S0–S6). **Public repository** — site data never enters it (spec §5.2).

## Branch policy

Two branches: `master` (production) and `dev`. Work on `dev`; open a PR `dev` → `master` and merge with a merge commit (no squash, no rebase, no force push).

## Playbook router

- Playwright E2E (console guard, Chromium + WebKit iPad projects, base URL) → `.claude/rules/e2e.md` (auto-loads on `e2e/**`)
- Leptos `view!` gotchas and disposal safety → `.claude/rules/leptos-view-macro.md` (auto-loads on `crates/fohmixer-ui/**`)
- UI architecture (pure decisions vs browser glue), mutation-proof patterns, Trunk preload → `.claude/rules/ui-rust.md` (auto-loads on `crates/fohmixer-ui/**`, `.cargo/mutants.toml`)
- Public-repo hygiene (what never enters this repo, the private denylist scan) → `.claude/rules/public-repo-hygiene.md` (auto-loads everywhere); the scan's internals → `.claude/rules/denylist-scan.md` (auto-loads on `scripts/denylist*`, `scripts/*denylist*`, `scripts/allowed-identities.txt`)
- Remote access (#17: HTTPS of the public names, their certificates by the shared crate `wstack-https` (#321), the Access check, the tunnel, the PWA bits, the Cloudflare script; #26: the LAN DNS entry and its check) → `.claude/rules/remote-access.md` (auto-loads on those files)
- CI, toolchain, placeholder dist, coverage floor, mutation gate, the Windows-only tray crate → `.claude/rules/ci.md` (auto-loads on workflows, `.cargo/mutants.toml`, `.config/nextest.toml`, crates)
- Hub/proto code the mutation gate can judge, the hub test harness, subscription/outbox invariants, the login by the shared crate `wstack-login` (#321) → `.claude/rules/hub-rust.md` (auto-loads on `crates/fohmixer-hub/**`, `crates/fohmixer-proto/**`)
- PC deploy (bundle, Install-Fohmixer.ps1, scheduled tasks, graceful stop, the tray (#39; its icon is the shared crate `wstack-tray`, #323) and its app window (#280), PIN as the band user, Live's User Library check, the post-deploy links (`scripts/check_links.py`, #339), LAN DNS and client-report checks; the automation token of the pushed scene, #207; the stream proof's read-only token, #274; the MBC PC's install, `-MbcLink` and `script missing`, #184) → `.claude/rules/deploy-pc.md` (auto-loads on `scripts/fohmixer-pc/**`)
- FohMixer script transport, heartbeat, SimLive's Live-like strings → `.claude/rules/live-script.md` (auto-loads on `live-script/**`, `sim/**`)
- TouchOSC import tool and its synthetic fixtures → `.claude/rules/import-tosc.md` (auto-loads on `tools/import-tosc/**`)
- Live probe (K1/K2 timing of a FohMixer script on the Ableton PC, the PC's clocks, safe read rates) → `.claude/rules/live-probe.md` (auto-loads on `tools/live-probe/**`)
- Forensics timeline (#43: reading the event log and the page's flight recorder back for a time window, its CLI, its summary, running it on the Ableton PC) → `.claude/rules/forensics.md` (auto-loads on `tools/forensics/**`)
- Presenter's stage tab (#90: Presenter's stage page on fohmixer's origin, reads only, the link, the switch, the tab, the column's miniature and its rail fit, the fake Presenter) → `.claude/rules/presenter.md` (auto-loads on its files)
- Listen (#210: the silent `FohMixer Listen` device, its memory of 2 s → `jit.net.send` to the hub, the selects, Opus on `/ws/audio`, the page's 🎧 key; the player, the encoder and the rules of a connection by the shared crate `wstack-listen`, #325; the PC checks) → `.claude/rules/listen.md` (auto-loads on its files)
- Claps from the surface (#220: the `+CLAPS` track, the `FohMixer Claps` MIDI effect and its UDP words, the hub's rule, the strip's TAP column, `[claps]`) → `.claude/rules/claps.md` (auto-loads on its files)
- Vocal takes in Session slots (#299: the hub's rule, `[takes]`, a take's name; `tools/place-takes` that puts them into the arrangement after an event) → `.claude/rules/takes.md` (auto-loads on its files)
- The recording of the band's mix with its faders (#320: `[review]`, a file a song in Ogg Opus, the history of every fader and mute with who moved it and of the band set's place, the files' format, Listen's second slot; the page `/review` that plays it back, the way to it from the mixer and its test recordings) → `.claude/rules/review.md` (auto-loads on its files)
- The mics' input trims (#319: the verdict against the target, the change through a warning, the kept services, `trim-day` for past ones) → `.claude/rules/trim.md` (auto-loads on its files)
- What goes on in the hall: speech, music or neither, told to other programs (#334: the rule by loudness, `[happening]`, `GET /api/happening` and its token) → `.claude/rules/happening.md` (auto-loads on its files)
- smixer in the MBC Live's place (#314: the switch, its command, both hubs' versions) → `.claude/rules/smixer.md` (auto-loads on its files)
- A mixer that is no Live, by the shared crate `wstack-mixer` (#379: the setting `mixer`, its key, its strips' places, the way back to the link) → `.claude/rules/mixer.md` (auto-loads on its files)
- Who works in the Ableton sets (#346: dcontroller's locks, `[lock]`, the page's key LOCK, `tools/live-lock` that our tools and a session take them with) → `.claude/rules/live-lock.md` (auto-loads on its files)
- The preacher's and the singers' voices recorded in a silent hall (#360: the key REC VOICE, `[voice]`, its microphones and the hall's mutes, what gives the hall back, the helper tracks) → `.claude/rules/voice.md` (auto-loads on its files)
- The per-control UI usage log (#291: the generic capture by `data-testid`, automation's uses marked, `/api/ui-usage` and its summary, the day files) → `.claude/rules/ui-usage.md` (auto-loads on its files)
- dfb's module on a microphone, the key DFB above SEL (#364: `+DFB`, its state file and the track's Gates) → `.claude/rules/dfb.md` (auto-loads on its files)
- How loud the hall is, by the tablet's own microphone (#366: the key HALL, the browser's filters, what iOS does to it, the recorder's numbers) → `.claude/rules/hall.md` (auto-loads on its files)
- A plug-in's editor on the surface (#71: Live's `is_editor_open`, the window, capture, injected touch, the isolated Carla host, never in a running Live first; PR E's Pro-Q 4 screen: the protocol and binary frames, the close guard and its inert spot, the window backends, `eq-probe`) → `.claude/rules/plugin-window.md` (auto-loads on the hub's, proto's and UI's eq and plug-in-window files)

## Always-apply rules

**The Ableton sets have one worker (#346).** Before you play, change, measure or restart anything in the band's or the master's Live (AbleSet included), take its lock (`.claude/rules/live-lock.md`); a person's hold means hands off.

**Versions.** One version for the workspace: `[workspace.package].version` in `Cargo.toml`, mirrored in `live-script/FohMixer/version.py` and the devices' `version.txt` (`live-device/FohMixer-LUFS/`, `live-device/FohMixer-Meter/`, `live-device/FohMixer-Listen/`, `live-device/FohMixer-Claps/`, `live-device/FohMixer-Pilot/`; the `v<version>` on each face and in each `pack`, which `scripts/check_lufs_device.py`, `scripts/check_listen_device.py`, `scripts/check_claps_device.py` and `scripts/check_pilot_device.py` check). SemVer releases from 1.0.0 (owner, 2026-10-13, #3): a fix +0.0.1, a feature +0.1.0, no `-dev` suffix, and `master` is tagged `v<version>` at each merge. `scripts/check_version.py` enforces consistency (crates, `Cargo.lock`, `version.py`) and, on PRs to `master`, head > base. Bump it as the first commit after every merge to `master`.

**CI.** `.github/workflows/ci.yml` is the iemmixer baseline (copied from iemmixer @ `22372bc`): every `uses:` pinned to a full SHA with a `# vX.Y.Z` comment, no `continue-on-error`, GitHub-hosted runners only. `scripts/check_integrity.py` (the `integrity` job) enforces the pins, no skipped/focused tests, no force-kill verbs (spec I7) and a `use:owns_touches` on every surface tap target, with no mouse event (`on:click` and the like) there (#43 PR G).
