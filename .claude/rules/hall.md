---
paths:
  - "crates/fohmixer-ui/src/behave/hall.rs"
  - "crates/fohmixer-ui/src/hall.rs"
  - "crates/fohmixer-ui/src/components/hall.rs"
  - "crates/fohmixer-ui/hall.css"
  - "e2e/tests/hall.spec.ts"
---

# How loud the hall is, by the tablet's microphone (#366): the key HALL

A tap switches the tablet's own microphone on; the key then shows the mean of the last ten seconds, A-weighted, in dB of the microphone's full scale (so always under 0, and only comparable on the same tablet in the same place). It is no dB SPL: nothing is calibrated and there is no target yet, so it has no colour. The page keeps no sound and sends none; the recorder gets a mean and a loudest half second every ten seconds (`ev: "hall"`), beside the event log's fader moves and the hub's minutes of loudness. What the code cannot show:

- **It stands in the column on and off**, under LOCK (#367: a control that hides behind MORE when it is off is taken for gone).
- **The three corrections are asked off** (`echoCancellation`, `noiseSuppression`, `autoGainControl`): any of them would level out what is measured. The browser may refuse without a word; the `on` event's `did` says what it really does. On iOS `echoCancellation: false` is what gives the plain input (WebKit's source, not measured here).
- **On iOS one capture at a time:** iemmixer's talkback in the IEM tab takes the microphone from HALL, never the other way round before a tap: the key says `mic taken`, and a tap takes it back. A page that records also changes the way iOS plays sound (WebKit bugs 236219, 282939): that is why HALL is off until somebody taps it.
- **It is remembered on the tablet and comes on with the first touch after a reload** (`touch to start`): a browser starts a page's audio only in a gesture.
- **Only over https:** `navigator.mediaDevices` is missing on a plain address (`needs https`), like 🎧's sound.
- **WebKit on Linux tears a tone between two audio contexts** (jumps a hundred times the wave's own step; 1 kHz hides it, 100 Hz reads 4 dB too much): a test of the curve gives the filters a tone of their own context.
