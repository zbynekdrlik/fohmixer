---
paths:
  - "crates/fohmixer-proto/src/dfb.rs"
  - "crates/fohmixer-proto/src/dfb/**"
  - "crates/fohmixer-hub/src/router/dfb.rs"
  - "crates/fohmixer-hub/src/router/dfb/**"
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
- **Not more than two modules in the hall's master Live, and `Amount` 0 does not count as none** (measured 1.1.2027, #372): a module costs 5 to 9 % of Live as long as a voice goes through it, working or not; two had peaks up to 79 %, three 84 %, four over 100 %. It costs nothing with `Muted` 1, without sound, or with the device itself off. So the modules of Hand 2 and Hand 3 stand in the set with their devices off and without `+DFB`; the key would not switch the device on.
- **At a mixer that is no Live (#385)** `Amount` is the device's own switch (`mixer/words.rs`): the module works on while the mixer lets the sound past it, so its file never says `off`. The mixer says no values of a plug-in, so the number of the file stands in the strip's tag, `+DFB:4` in `mixer-strips.json`. The Gates are the strip's devices named `Gate`.
- **In the tests** nothing has to ring: SimLive's `dfbdev <track> add <amount> <microphone>` puts a module and a Gate on a track, and the harness's `POST /dfb` writes what the modules say.
