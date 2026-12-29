---
paths:
  - "scripts/fohmixer-pc/**"
---

# Deploy on the Ableton PC (S5, `docs/superpowers/specs/2026-09-28-s5-deploy-design.md`)

The full text of this rule is in `.claude/rules-reference/deploy-pc.md`, which is not loaded automatically: before you change this area, grep that file for the topic, or take the line number from the index, and read that section there.

## Index of the full text (line number: section)

- 5: Nothing on the PC while band Live plays (dasio#22, measured 2026-11-24):
- 6: Only a hosted-CI build of `master` is installed.
- 7: **Install** (elevated Windows PowerShell 5.1 on the PC, e.g. over MCP): unzip the bundle to a temp folder, then `powershell -NoProfile…
- 8: **What it writes** (`-DataDir`, default `C:\ProgramData\fohmixer`, protected DACL: SYSTEM, Administrators, the band user Modify)…
- 9: The hub has no `--config`; it reads `FOHMIXER_DATA`
- 10: Stop = Ctrl-Break, never Task Scheduler's End (spec I7).
- 11: The tray (#39, `crates/fohmixer-tray`, `FohmixerTray.ps1`):
- 12: The tray's icon after an update (#280):
- 13: The MBC mixer stays in front at logon (#280):
- 14: Restarting the MBC notebook (#280):
- 15: **Not automatic:** Task Scheduler restarts only a failed start, so a crashed hub stays down until the next logon or `Start-ScheduledTask…
- 16: **PIN:** the pepper is DPAPI for the hub's user, so `fohmixer-hub pin set-engineer` must run **as the band user** with…
- 17: The automation token (#207):
- 18: The stream proof's read-only token (#274):
- 19: Remote access (#17, `FohmixerRemote.ps1`, only with `-PublicName`):
- 20: AbleSet's name (#90, `-AbleSetName <name> [-AbleSetAccessAud <aud[,aud]>] [-AbleSetTitle <title>]`, only with `-PublicName`):
- 26: iemmixer's page (#166, `-IemUrl <https address> [-IemTitle <title>]`, only with `-PublicName`):
- 27: Presenter's stage tab (#90, `-PresenterUrl http://<LAN name>[:port]`):
- 28: The Stream Deck tab (#52, `-CompanionHost <host[:port]>`):
- 29: The Pro-Q 4 screen (#71 PR E, `.claude/rules/plugin-window.md`): off on the PC until it is turned on by hand.
- 35: Post-deploy check on the live hub (#9):
- 36: The event log (#43) is where a move's path is read:
- 37: From the `fohmixer` dev account (#43, 0.1.0-dev.27 deploy):
- 38: Keep the deployed build's `wasm-dist` (#43, PR #92):
- 39: The band Live waiting at "Can't access file database: No Database file found" (#5, 2026-10-12):
- 40: The elevated install over MCP (#43, 0.1.0-dev.28 deploy):
- 41: No engineer PIN on the dev account (#43):
- 42: A deploy check that drags a live fader puts it back (#43):
- 43: The forensics timeline on the PC (#43 PR C, `.claude/rules/forensics.md`):
- 44: The touch-diagnosis check (#43 PR D, `verify-d.cjs` in the dev box's work-products):
- 45: The no-lost-moves check (#43 PR E, `verify-e.cjs`):
- 46: The touch-start check (#43 PR F, `verify-f.cjs`):
- 47: The touch-guard check (#43 PR G, `verify-g.cjs`):
- 48: The dev box's Playwright has no browsers of its own any more
- 49: The layout lost its `refresh` and `text` controls and its `config.unfold` (#58):
- 50: The layout lost `hub_toggle` (#104, D18, from 1.3.0):
- 51: `hub-state.json` and REVERB AUT (#130, D18, from 1.6.0):
- 52: A FohMixer script change reaches Live only with a Live restart
- 53: The song map check (#140 PR 1, from 1.9.0):
- 54: A frame edit goes into both layout files (#51, 1.31.0 deploy):
- 55: The MCP `Shell` can answer `Structured content does not match the tool's output schema` while the command ran (1.31.0 deploy, after the MCP…
- 56: Each version's `install.cmd` is the last one's with the version swapped
- 57: #140's deployment steps, as done on 24.10.2026
- 63: A degraded-link check of the deployed page (#43 PR B):
- 64: After every deploy, two more checks (#26):
- 69: Pinned strips (#63, from 0.1.0-dev.44):
- 70: Before an install, no probe may run on the PC, and the one Python that always runs is the MCP server
- 71: A Playwright WebKit check from the dev box can lose its page when the dev box is short of memory
- 72: Starting the band Live again after a crash (#71, 2026-10-09):
- 76: AbleSet's lock after a deploy or an AbleSet upgrade (#90, PR #123):
- 77: The REVERB rail button (#130, D18, from 1.7.0):
- 78: Rollback below 1.7.0 with REVERB in use (#130 PR 5 review M3):
- 79: The fall back to DRY (#140 PR 3a, from 1.13.0):
- 80: The AUTOTUNE rail button (#104, D19, from 1.8.0):
- 81: Rollback below 1.8.0 with AUTOTUNE in use (#104):
- 82: The MBC PC (#184 PR D, spec §6.5, `FohmixerMbc.ps1`):
- 83: The FOH install's link (#184 PR D):
- 84: `script missing` (#184 PR D):
- 85: Check PowerShell on the dev box before a CI cycle (#184 PR D):
- 86: **Rollback of the MBC PC:** deselect `FohMixer` in the MBC Live's slot 2 (TouchOSC's slot 1 untouched), `Disable-ScheduledTask -TaskPath…
- 87: **Rollback:** deselect `FohMixer` in the Live slot; `Disable-ScheduledTask -TaskPath \fohmixer\ -TaskName fohmixer-hub`; the tray: its…
- 88: **Self-test:** `Test-Fohmixer.ps1 -HubExe target\debug\fohmixer-hub.exe -TrayExe target\debug\fohmixer-tray.exe`, the last step of the…
- 89: `fohmixer-hub layout check` prints its `OK` on stderr
- 90: Choose `bitmap_px` at about the tablet's key size in device pixels
- 91: The Tuner-marker migration on the PC (#68, 2026-10-09):
- 99: Live on the PC (12.4.6 since 2026-10-09):
- 105: The Max for Live devices (#151, from 1.19.0; #210's `FohMixer Listen.amxd` from its phase 2, written like the others and placed on tracks…
- 106: `FohMixer Pilot.amxd` (#289, from 1.61.0):
- 107: Renaming a strip on the surface (#141, 2026-10-30):
- 108: A hand edit of the toml (#220, 2026-11-17):
- 109: Saving a set a `cmd` changed (#141, 2026-10-30):
- 110: Clicks on the PC follow the Snapshot's scale (#104, 2026-10-31):
- 111: The frame controls on Tuners (#104, from 1.29.0):
- 112: The MBC hub's frame (#184 PR B, `scripts/fohmixer-pc/mbc-frame.json`):
- 113: STREAM LUFS in the frames (#184 PR C):
- 114: Upgrading Live on the Ableton PC (7.12.2026, 12.4.6 -> 12.4.16, owner-approved).

<!-- rules-split e8015b1c 40add8ea 59b3dd21 91c8711a 3e66d267 ff067058 e481c1a7 462dbae2 dc6451f9 d1d99596 57db9de5 ffeaeffd 2ec270c0 -->

## Newest sections, in full

- **The Tuner-marker migration on the PC (#68, 2026-10-09):** what worked, in order.
  - `GET /api/markers/migration` with the engineer's login: every row found once, 0 problems.
  - The Tuners went in through the hub's `cmd` (`live_set tracks N` + `insert_device ["Tuner", <chain length>]`; Live 12.3+, the script calls any object-model function), each read back, switched off (`… devices M parameters 0` value 0). One insert holds Live's main thread longer than the hub's 3 s request timeout: the call answers `no result within 3 s` although it completes, so read the chain back with retries, never trust the call's answer.
  - `POST` named them all.
  - `fohmixer-hub markers frame <data layout.json> <new file>` → `layout check`.
  - The import output was replaced (dated backup `.2026-10-09-before-markers` beside it) and the same version's `install.cmd` re-run, elevated: the install copies the layout into the data folder; never write the data folder by hand.
  - Compare the served layout before and after, group by group.
  - The owner saves both sets.
- **Live on the PC (12.4.6 since 2026-10-09):**
  - Live refuses a plain save of a set an older Live made ("save your Set as a new file"). Only the owner decides how a set is saved; the 2026-10-09 sets were saved with Save As under the same name, the previous files in Live's Backup folder.
  - A window title ending in `*` is unsaved. `Get-ChildItem -Recurse -Filter '*.als'` with `LastWriteTime` across the drives shows when a set file was written; print names and times only.
  - A synthetic Ctrl+S reaches Live only when Live is the foreground window: the Dante Controller window can sit in front, and `FocusWindow` alone did not move the keyboard focus. Clicking Live's empty title bar did.
  - The Live API has no save.
  - **Only the first Live on the PC owns its browser database (#5, 2026-10-20).** Each Live logs `Live App: Start as first instance: yes|no`. A first instance migrates the previous version's `Live-files-<old>.db` to `Live-files-<new>.db` (through `temp.db`, then a schema upgrade) and starts its own `Ableton Index`. A second instance only loads an existing database: with none it says "Can't access file database: No Database file found", and with an un-migrated file it says "Database is not usable"; either way its browser stays empty. A plain file copy of the old database is never the fix (2026-10-12's was rejected). After any Live version upgrade, start each Live once while the other is closed, so both migrate; the one started first keeps its index current. The band Live missed this on 2026-10-09 and was fixed on 2026-10-20: both sets saved, both Lives closed, the band started first, then the master.
- **The Max for Live devices (#151, from 1.19.0; #210's `FohMixer Listen.amxd` from its phase 2, written like the others and placed on tracks only after its PC probe, `.claude/rules/listen.md`):** the bundle carries `live-device\FohMixer LUFS.amxd`, `live-device\FohMixer Meter.amxd` and `live-device\FohMixer Listen.amxd` (unfrozen, built by CI with `build_amxd.py`; `New-FohBundle -DeviceDir`, `Test-FohAmxd` checks the `ampf`/`aaaa`/`meta`/`ptch` header and length, `Test-FohBundle` refuses a bundle without them). The install (`Install-FohUserDevices`, after each user's FohMixer copy) writes both into each Live user's `<User Library>\Presets\Audio Effects\Max Audio Effect\` (where Live's browser lists them), only when the content differs (a temp file moved over it; a device frozen there by hand is replaced by the bundle's at the next install that differs), and prints `the <instance> user's Max devices in Presets\Audio Effects\Max Audio Effect (written: …)` (names only); the result's `copies[].devices`. **While any Live runs (`Test-FohLiveRunning`) a device already there that differs is held, never replaced** (`… Max devices held while a Live runs: …`, `copies[].devices_held`): Max reloads every loaded instance of a replaced `.amxd` at once, and the band Live (15 instances) crashed doing so on the 1.20.0 install (27.10); a missing device is still written. To update held devices: save both sets, close both Lives, re-run the same `install.cmd`, start both Lives (the master through the owner's launcher, it runs Live as the master user). **Live's browser indexer is one process for both Lives** (`Ableton Index.exe`, owned by the Live user that started first): the other Live's User Library is not re-indexed, so a folder new there (the installer's first `Presets`) stays invisible to `load_item` until that Live starts while no indexer runs (27.10: close the band Live, restart the master, start the band again). **A device whose identity changed is proved on the PC before this install** (a test-named copy in one chain beside the old device, its announced `parents` read from the hub, then removed with the set unsaved: `.claude/rules/listen.md`, "The identity's format is proved only on the PC"; #240's rollout without it left all 17 LUFS and Meter devices unmatched). **The rollout (the main session's, spec §10 steps 5–7):** open each device once in Live's Max editor (no Max error, the face, `v<version>`); then place them through the LOM, never a GUI drag (the owner's ruling of 27.10): select the target track (`live_set view selected_track`), find the device's browser item in the User Library (`browser user_library` → its children `Presets` › `Audio Effects` › `Max Audio Effect` › the item named `FohMixer LUFS` / `FohMixer Meter`, without the extension), `browser load_item <item>` (appends the device at the end of the selected track's chain), then `live_set move_device(<device>, <chain>, <position>)` into its rack's chain: a mic's `FohMixer LUFS` into a new chain `LUFS` of its `CORE Effects` beside trueLevel; an output point's `FohMixer LUFS` and an armed PA singer's `FohMixer Meter` (last on the track) each into a rack of its own, an empty dry chain plus the device's chain; never in series. Read back each rack's and track's `latency_in_samples` (unchanged), `/api/status` `lufs.devices` (`matched`), and save each set yourself. **Through the hub's `cmd` (#220, 2026-11-17):** the browser's root is `live_app browser` (`browser …` is `bad root`), its items are not encoded (`<TPythonBrowserItem …>`), so walk them by index (`live_app browser user_library children 5 children 2 children 2 children 0` was `Presets` › `MIDI Effects` › `Max MIDI Effect` › `FohMixer Claps`) and pass the item as `{"path": "<that path>"}` in `load_item`'s list args; the load's `cmd` answers `no result within 3 s` while Live loads the device, and the device is there seconds later (read the track's `devices`).
- **`FohMixer Pilot.amxd` (#289, from 1.61.0):** the bundle's fifth device, an audio effect (`Test-FohAmxd` wants `aaaa`), written by `Install-FohUserDevices` beside the others into each Live user's `Presets\Audio Effects\Max Audio Effect\` (the CI install check and `Test-Fohmixer.ps1` count four files there now). It has no port (`build_amxd.py` copies its JSON as it is and refuses `--port`) and sends nothing to the hub, so `/api/status` never shows it: it is proven by dasio's tone watch reading about -70 dBFS. Its placement is the main session's, on the PC: a new audio track `PILOT` in the master set (input No Input, the device first, fader 0 dB, output the card pair the master's Main already uses and no track feeds), the master set saved; read back that every other track's routing is unchanged. Patch and checks: `live-device/FohMixer-Pilot/README.md`.
- **Renaming a strip on the surface (#141, 2026-10-30):** a strip's label is the quoted first word of its Tuner's name, so the rename is one `cmd` `set_prop name` on the Tuner's `$ref`, read back; the track's own name, the `+ID:` and any `+MUTE:`/`+FADER:` that points at it stay. A ref in `sectors.json`, `colors.json`, `mute_alarms.json` (#188) or `mute_guards.json` (#203) is the label, and an unmatched ref shows nowhere, so edit those files in the same step (dated backup, UTF-8 without BOM); `sstatus.ps1`'s `unknown` must read 0 after the hub's next poll. Then save that Live yourself. While Live saves, the hub's `cmd` answers `no result within 3 s`, and `FOH.als` is missing: wait for the file before the next write. A surface layout tab is the page's own choice, so a check that taps one changes nothing for the iPad. Look at which set a Live has open first: a set under another name is someone's test, and a rename saved there does not reach the normal set.
- **A hand edit of the toml (#220, 2026-11-17):** dated backup, write the new text to a check file, run the new bundle's `fohmixer-hub config check <file>` (it prints `…: OK` on stderr: in an elevated `$ErrorActionPreference = "Stop"` script, `2>&1` of a native command's stderr throws, so set `Continue` around that call and test `$LASTEXITCODE`), move it over the toml, then the graceful restart (`\fohmixer\fohmixer-hub-stop`, wait for the process to go, `\fohmixer\fohmixer-hub`).
- **Saving a set a `cmd` changed (#141, 2026-10-30):** a Tuner's `set_prop name` and a track's `color_index` do not mark the set changed: the title keeps no `*`, File › Save Live Set is greyed and Ctrl+S writes nothing, so a rename is lost at the next close. Moving a real device parameter out and back does mark it (a Tuner's `Device On`, the only parameter it has; it is off in the site's sets). Then read the `.als`, not the title: its write time and the new text. On the master Live a Ctrl+S sent through the MCP `Shortcut` did nothing, though its window was the foreground one: use File › Save Live Set with the MCP `Click` (the menu at about 16,36, the item at about 68,256 on the PC's 2560 × 1440).
- **Clicks on the PC follow the Snapshot's scale (#104, 2026-10-31):** the MCP's Click takes image pixels, and the desktop now reports scale 2.000: File is at (8,18) and Save Live Set at (34,128). An old recipe's coordinates land in the mixer, so take a Snapshot before a menu click. A master set that keeps its `*` was not saved: diff `master.als` against the newest file in `Backup\` after a stray click.
- **The frame controls on Tuners (#104, from 1.29.0):** the hub first, then each control on its own, in this order: the Tuner tagged `+CTRL:<id>` (`stage`, `alert`, `talkback`; a Tuner of nothing else makes no strip; an existing marker appends the tag) and the set saved, then in the data folder's `layout.json` and the import output (`v2\layout-final3.json`, not the `layout.json` beside it; dated backups of each) that control's `binding` becomes `{"instance": "<its set>", "anchor": {"kind": "ctrl", "id": "<id>"}}`, a `param_toggle`'s in its target, checked with the new bundle's `fohmixer-hub layout check`. A hub before 1.29.0 refuses the `ctrl` anchor (`unknown variant`): undo the frame edit before a rollback. The checks, per control: `/api/status` `layout.markers.ctrls` says `tuners: 1`, `layout.markers.problems` nothing new, the button no longer red, and its target read back by index.
- **The MBC hub's frame (#184 PR B, `scripts/fohmixer-pc/mbc-frame.json`):** one page `main` titled `MBC` with one group `mbc` showing the `MBC` tag group; pages, groups and pagers share ONE id namespace (a page `mbc` beside a group `mbc` is `duplicate id`, and the hub then serves nothing and never seeds its sectors). Check a frame with `fohmixer-hub layout check <frame> <config>` before it ships; `layout.rs` `the_mbc_hubs_frame_is_a_frame_the_hub_serves` pins this one. The link secret goes to both PCs with `fohmixer-hub link set-secret` (stdin, as the hub's user; main-session step M2).
- **STREAM LUFS in the frames (#184 PR C):** the MBC frame's `global` holds `{"kind": "lufs_readout", "label": "STREAM LUFS", "target": -14, "binding": {"instance": "mbc", "anchor": {"kind": "ctrl", "id": "stream"}}}`; the FOH frame gets the same entry at the deploy that links `mbc`, in BOTH layout files (the import output and `<DataDir>\layout.json`, #51's rule above), else the next install drops it. The stream group's Tuner carries `+CTRL:stream` (lower case, as every `+CTRL` id; `+CTRL:STREAM` is refused), on its own or beside the strip marker's tags, never after `""` (an empty label). Until the Tuner exists the readout names no track: no point, nothing shown but `no LUFS meter` once one exists without a device.
- **Upgrading Live on the Ableton PC (7.12.2026, 12.4.6 -> 12.4.16, owner-approved).** Live's own updater can be stuck on a stale `_autoupdates` folder (an old `prepared` state with no files) and only checks at start, and its "Get Automatic Updates" change applies only after a restart; the reliable path is Ableton's full installer from its public CDN (`cdn-downloads.ableton.com/channels/<version>/ableton_live_suite_<version>_64.zip`; check the size, unzip, check the installer's Authenticode signer is Ableton AG), both Lives closed, run `Ableton Live 12 Suite Installer.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /LOG=<file>` elevated. The licence carried over. The FohMixer script lives in the User Library and survives the install; the master Live's renamed exe is copied fresh from Live's own exe by its start script on every start. **The new version's preferences start both Lives at 44100 Hz**: set the sample rate back by hand in each Live (Settings > Audio: band 96000 with 256 samples, master 96000 with 128), read it back in each user's `Live <version>\Preferences\Log.txt` (`Audio In Out: Sample Rate`), and set "Get Automatic Updates" to Never in both. Until that, the master's paths are silent at 96 kHz receivers (the stream lost its sync marker).
- **AbleSet can come up without a single song (#355, 29.12.2026).** Started right after Live it asks once for the songs and at the same moment hangs its listeners on every clip of the `+LYRICS` tracks (4212 of them); the answer gets lost, it never asks again, and the words are there all the same. So after every start check the songs (`GET /api/setlist` on the PC), not only the words. `Start FOH.ahk` on the desktop does it itself: no song for 15 s after the first answer, or no answer for 60 s, and it closes AbleSet and starts it again, three starts at most, each a line in `%TEMP%\start-foh-ableset.log`; an AbleSet that ran already is left alone. The starter before it lies in the set's `Backup` folder.
- **Restarting the Ableton PC (#296, 22.12.2026): never a warm restart** (`Restart-Computer`, `shutdown /r`): it can hang in memory training until someone on site powers it off (dasio#26). The owner's yes first, a time agreed with camera-box and dasio; save and close both Lives through their windows, then dasio does the shutdown and the Wake-on-LAN. After the boot wait for `dasio-1` Running and PTP LOCKED, then start `Start FOH.ahk` (confirm Yes) and `Master ABL.ahk` from the desktop; the hub and the tray start by themselves. About 12 minutes in all. Compare the routing before and after with `C:\Tools\lom297\lomio.py <port> <file>`.
