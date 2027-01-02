---
paths:
  - "crates/fohmixer-proto/src/dfb.rs"
  - "crates/fohmixer-proto/src/dfb/**"
  - "crates/fohmixer-hub/src/router/dfb.rs"
  - "crates/fohmixer-hub/src/router/dfb/**"
  - "crates/fohmixer-hub/src/mixer/table.rs"
  - "crates/fohmixer-ui/src/behave/dfb.rs"
  - "crates/fohmixer-ui/src/components/dfb.rs"
  - "crates/fohmixer-ui/src/components/detail_dfb.rs"
  - "crates/fohmixer-ui/dfb.css"
  - "e2e/tests/dfb.spec.ts"
---

# dfb's module on a microphone: the key DFB above SEL (#364, #372; mockups `docs/mockups/dfb-key-v2.html` and, for the channel's page, `dfb-key-v1.html`)

dfb is the project that takes the ringing out of a microphone; its module is a plug-in named `dfb` on the microphone's track. What the code cannot show:

- **A microphone gets its key by `+DFB` in its Tuner,** and only once the module is on that track: with the tag and no module the key says `FAIL`.
- **The plug-in must write its state file** (dfb's version from 1.1.2027 on, with `Microphone` and `Muted`): an older one is switched all the same, but the key says `FAIL`. `Microphone` is the number in the file's name (`now-3.json`), 0 is `now.json`, so two modules with the same number tell the page the same. Set it at every new module, and save the set.
- **A new version of the plug-in shows its new settings only on a module put in anew:** Live keeps the list of settings in the set, so the module out of a saved set has the old list (1.1.2027). Load a second one (`live_app browser load_item`), move it before the old one, give it the old values, choose its sidechain by hand (`To PA`, `Post FX`), then delete the old one.
- **The track's Gates go the other way by themselves:** the hub switches every Gate of the track off when the module is switched on, and on again when it is switched off (agreed for Hand 1 on #359). How somebody left them before the first switch stays, so a module just put into a set needs its Gate switched off by hand once.
- **Off is `Amount` 0; the device stays on in Live** (agreed with dfb on #359). The file's `off` also means the plug-in's own Bypass: with `Amount` on for more than 3 s it is that, and the key says `FAIL`, the channel's page `BYPASSED`.
- **After a Live that crashed the Gates may move once:** the hub takes a connection that dropped without the script's word for the same set, so an `Amount` that came back otherwise from the saved set counts as a switch.
- **Three modules of one Live at work, and any number at rest** (measured in a copy of the master set, 1. and 2.1.2027, #372): a module at work costs about 7 % of Live, two had peaks up to 85 %, three 92 %, four over 100 %. One with `Amount` 0 costs nothing since `dfb-six` (before that as much as at work), so it stays switched on in Live and the key moves the `Amount` alone. The hub refuses the fourth and its key says `MAX 3` (`AT_ONCE`); what somebody switches on in Live itself is not held back. A track whose module's device is off must not have `+DFB`: the key would not switch the device on.
- **In the band's Ableton six singers' modules at once lose sound** (measured in a copy of its set, 2.1.2027, #372, comment 8306858823): none lost up to three, but the first one alone costs 22 points of Live's load. Judge by the lost blocks the card counts, not by Live's peak: that is over 100 % long before a block is lost. In such a trial move the song first and launch the voices' clips after it: a jump back leaves a launched clip silent, and a module without a voice rests and costs nothing.
- **A module that is switched off as a device still makes its track later**: 1.33 ms at the master's 128 samples, and 2.67 ms when it is on, with any `Amount` (same trial). So a module that nobody uses stands in no microphone of a saved set.
- **At a mixer that is no Live (#385)** `Amount` is the device's own switch (`mixer/words.rs`): the module works on while the mixer lets the sound past it, so its file never says `off`. The mixer says no values of a plug-in, so the number of the file stands in the strip's tag, `+DFB:4` in `mixer-strips.json`. The Gates are the strip's devices named `Gate`.
- **A dfb that is a part of the mixer (#393, master-mixer from 0.4.0)** writes no file: the mixer says what it does, and the hub takes its word at once (no number in the tag needed). The hub tells it from a plug-in by the value `takes_db` in the strip's list, which stands there also while the mixer starts; without it the key would read the file of a plug-in that is not there and say `FAIL`. A word the hub does not know, none yet, or `off` while it is on is `—`, never one that means it works.
- **In the tests** nothing has to ring: SimLive's `dfbdev <track> add <amount> <microphone>` puts a module and a Gate on a track, and the harness's `POST /dfb` writes what the modules say. At the tests' mixer `POST /mixer/strip` with `{"does": …, "takes_db": …}` makes the strip's dfb the mixer's own.
