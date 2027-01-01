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
- **Not more than two modules on at once** in the hall until dfb says that its load came down.
- **In the tests** nothing has to ring: SimLive's `dfbdev <track> add <amount> <microphone>` puts a module and a Gate on a track, and the harness's `POST /dfb` writes what the modules say.
