# FohMixer Pilot (Max for Live audio effect, #289)

A steady pilot tone for dasio's miss watch (dasio#207): a 440 Hz sine at
-70 dBFS on both outputs, whether Live's transport runs or not. It sits
first on the master set's `PILOT` track (input No Input, fader 0 dB, output
the card pair that carries nothing else); the watch on the far side counts
every break of the tone as a master audio-callback miss, also during a
service. No parameters.

- **The patch:** `cycle~ 440` → `*~ 0.000316` (10^(-70/20), six decimals:
  -70.003 dBFS) → both `plugout~` inlets. Nothing else: no `plugin~` (the
  track's input is ignored), no clock, no LOM object, no network object, no
  number box. The face shows its name, `440 Hz -70 dBFS` and `v<version>`.
- **Why a device:** Live has no built-in device that sounds without notes or
  input, and a clip stops with the transport.
- **Its threads:** MSP alone. Nothing in it runs on Max's scheduler or posts
  to Live's main thread, so it adds nothing to the audio thread but the two
  signal objects.

`scripts/check_pilot_device.py` (CI's `python` job) holds the patch to this
box by box and line by line: the tone, the gain from -70 dBFS, the two lines
into `plugout~`, no other box or line, no input/clock/LOM/network object, no
parameter, the face's version. Nothing in CI runs the patch: its sound is
proven only on the PC (the watch reads it at about -70 dBFS).

Built like the other devices (never committed as `.amxd`), as an audio
effect, with no port to rewrite (`--port` is refused for it):

    python3 live-device/FohMixer-LUFS/build_amxd.py --patch "live-device/FohMixer-Pilot/FohMixer Pilot.maxpat"

`version.txt` is the workspace version (`scripts/check_version.py`). The
install writes it into each Live user's
`Presets\Audio Effects\Max Audio Effect\`.
