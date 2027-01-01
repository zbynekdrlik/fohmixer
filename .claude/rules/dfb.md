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
- **The plug-in must write its state file and have `Microphone` and `Muted`** (its version from 1.1.2027 on). `Microphone` is the number in the file's name (`now-3.json`), 0 is `now.json`, so two modules with the same number tell the page the same. Set it at every new module, and save the set.
- **The track's Gates go the other way by themselves:** the hub switches every Gate of the track off while the module is on, and back on with it off (a Gate in front of the module hides the ringing from it). So nobody keeps a Gate on beside a module that works; a Gate meant to stay off must not stand on such a track.
- **Off is `Amount` 0, not the device's own switch:** the plug-in stays in the path, so the microphone's delay does not change in the middle of a word. Do not "save" processor time by switching the device off.
- **Not more than two modules on at once** in the hall until dfb says that its load came down.
- **In the tests** nothing has to ring: SimLive's `dfbdev <track> add <amount> <microphone>` puts a module and a Gate on a track, and the harness's `POST /dfb` writes what the modules say.
