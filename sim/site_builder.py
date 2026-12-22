"""Builds a SimLive Song from a JSON site fixture.

(Named ``site_builder``, not ``site``: Python pre-imports its stdlib ``site``
module, which would shadow a ``sim/site.py``.)

Fixture shape::

    {"name": str, "live_version": [12, 2, 5],
     "tracks": [TRACK...], "returns": [TRACK...], "master": TRACK,
     "cue_points"?: [{"name", "time"}...] (locators, #140; kept in time order),
     "current_song_time"?: beats, "root_note"?: 0..11, "scale_name"?: str (#140),
     "signature"?: [numerator, denominator] (#220; 4/4 by default),
     "scenes"?: the clip slots of each track, "file_path"?: the set's file
     (#299; 8 and "" by default)}

    TRACK  = {"name", "color"?, "mute"?, "solo"?, "volume"?, "panning"?,
              "devices"?: [DEVICE...], "children"?: [TRACK...] (makes a group),
              "fold_state"?: 0|1 (groups),
              "output"?: {"type", "channel"?} (the output routing's display
                         names, #267; Main, or Group inside a group, by default),
              "input"?: {"type", "channel"?} (the input routing's display
                        names, #267, #299; Ext. In by default, No Input for a
                        group),
              "arm"?: bool (#299),
              "clip_slots"?: [{"slot", "name", "beats"? (its length),
                               "file"?}...] (the filled ones, #299),
              "arrangement_clips"?: [{"name", "start_time", "end_time",
                                      "muted"? (#220), "file"? (an audio
                                      clip, #299)}...] (#140)}
    DEVICE = {"template": "plain"|"eq8"|"rack"|"plugin", "name", "class_name"?,
              "parameters"?: [PARAM...], "chains"?: [{"name", "devices"?}],
              "product"?: str (a plugin's class_display_name, #71),
              "macros"?: [values] (a rack's Macro 1, 2, ... at the start, #140)}
    PARAM  = {"name", "value"?, "min"?, "max"?, "display"?, "items"?,
              "enabled"?: false (held as a Max map holds it: writes refused, #140)}

``display`` is one of volume, pan, items, db, hz, percent, int, plain.
"""

import json

import Live

EQ8_FILTER_TYPES = (
    "Low Cut 48",
    "Low Cut 12",
    "Low Shelf",
    "Bell",
    "Notch",
    "High Shelf",
    "High Cut 12",
    "High Cut 48",
)
EQ8_BAND_FREQUENCIES = (30.0, 100.0, 250.0, 800.0, 2000.0, 5000.0, 10000.0, 18000.0)


def build(path):
    """Load the fixture at ``path`` and return the Song (also the app's document)."""
    with open(path, encoding="utf-8") as f:
        spec = json.load(f)
    return build_from_spec(spec)


def build_from_spec(spec):
    song = Live.Song.Song(spec.get("name", ""))
    song._scene_count = int(spec.get("scenes", 8))
    return_names = [r["name"] for r in spec.get("returns", ())]
    for track_spec in spec.get("tracks", ()):
        _add_track(song, track_spec, None, return_names)
    song._returns = [_make_track(song, r, None, return_names) for r in spec.get("returns", ())]
    # A real main track goes to the external output 1/2 (#267).
    master = {"output": {"type": "Ext. Out", "channel": "1/2"}}
    master.update(spec.get("master", {"name": "Main"}))
    song._master = _make_track(song, master, None, ())
    for track in [*song._returns, song._master]:
        track._v["can_be_armed"] = False
        track._sim_slots(0)
    song._cue_points = [
        Live.Song.CuePoint(song, c["name"], c["time"]) for c in spec.get("cue_points", ())
    ]
    song._sim_sort_cue_points()
    song._v["current_song_time"] = float(spec.get("current_song_time", 0.0))
    song._v["file_path"] = str(spec.get("file_path", ""))
    song._v["root_note"] = int(spec.get("root_note", 0))
    song._v["scale_name"] = str(spec.get("scale_name", "Major"))
    numerator, denominator = spec.get("signature", (4, 4))
    song._v["signature_numerator"] = int(numerator)
    song._v["signature_denominator"] = int(denominator)
    Live.Application.get_application()._sim_configure(song, spec.get("live_version", (12, 2, 5)))
    return song


def _add_track(song, spec, group, return_names):
    track = _make_track(song, spec, group, return_names)
    song._tracks.append(track)
    for child in spec.get("children", ()):
        _add_track(song, child, track, return_names)


def _make_track(song, spec, group, return_names):
    sends = [(name, 0.0) for name in return_names]
    mixer = Live.MixerDevice.MixerDevice(
        volume=spec.get("volume", 0.85), panning=spec.get("panning", 0.0), sends=sends
    )
    track = Live.Track.Track(
        song,
        spec["name"],
        foldable="children" in spec,
        group=group,
        mixer=mixer,
        color=spec.get("color", 0x5480E4),
    )
    track._v["mute"] = bool(spec.get("mute", False))
    track._v["solo"] = bool(spec.get("solo", False))
    track._v["fold_state"] = int(spec.get("fold_state", 0))
    if "output" in spec:
        track._v["output_routing_type"] = Live.Track.RoutingType(spec["output"]["type"])
        track._v["output_routing_channel"] = Live.Track.RoutingChannel(
            spec["output"].get("channel", "")
        )
    if "input" in spec:
        track._v["input_routing_type"] = Live.Track.RoutingType(spec["input"]["type"])
        track._v["input_routing_channel"] = Live.Track.RoutingChannel(
            spec["input"].get("channel", "")
        )
    track._v["arm"] = bool(spec.get("arm", False))
    for clip in spec.get("clip_slots", ()):
        track._clip_slots[clip["slot"]]._sim_fill(
            clip["name"], clip.get("beats", 0.0), clip.get("file")
        )
    track._devices = [_make_device(d) for d in spec.get("devices", ())]
    track._arrangement_clips = sorted(
        (
            Live.Clip.Clip(
                c["name"], c["start_time"], c["end_time"], c.get("muted", False), c.get("file")
            )
            for c in spec.get("arrangement_clips", ())
        ),
        key=lambda clip: clip.start_time,
    )
    return track


def _make_param(spec):
    param = Live.DeviceParameter.DeviceParameter(
        spec["name"],
        value=spec.get("value", 0.0),
        lo=spec.get("min", 0.0),
        hi=spec.get("max", 1.0),
        display=spec.get("display", "plain"),
        items=spec.get("items", ()),
    )
    if not spec.get("enabled", True):
        param._sim_enable(False)
    return param


def _make_device(spec):
    template = spec.get("template", "plain")
    params = [_make_param(p) for p in spec.get("parameters", ())]
    if template == "eq8":
        params = _eq8_parameters() + params
        return Live.Device.Device(
            spec["name"], spec.get("class_name", "Eq8"), params, display_name="EQ Eight"
        )
    if template == "rack":
        chains = [
            Live.Chain.Chain(c["name"], [_make_device(d) for d in c.get("devices", ())])
            for c in spec.get("chains", ())
        ]
        return Live.RackDevice.RackDevice(
            spec["name"],
            spec.get("class_name", "AudioEffectGroupDevice"),
            chains,
            params,
            macros=spec.get("macros", ()),
        )
    if template == "plain":
        return Live.Device.Device(spec["name"], spec.get("class_name", spec["name"]), params)
    if template == "plugin":
        return Live.PluginDevice.PluginDevice(
            spec["name"], spec.get("product", spec["name"]), params
        )
    raise ValueError(f"unknown device template {template!r}")


def _eq8_parameters():
    params = []
    for band, freq in enumerate(EQ8_BAND_FREQUENCIES, start=1):
        on = band <= 4
        params += [
            _make_param(
                {
                    "name": f"{band} Filter On A",
                    "value": 1.0 if on else 0.0,
                    "display": "items",
                    "items": ["Off", "On"],
                }
            ),
            _make_param(
                {
                    "name": f"{band} Filter Type A",
                    "value": 3.0,
                    "display": "items",
                    "items": list(EQ8_FILTER_TYPES),
                }
            ),
            _make_param(
                {
                    "name": f"{band} Frequency A",
                    "value": freq,
                    "min": 10.0,
                    "max": 22000.0,
                    "display": "hz",
                }
            ),
            _make_param(
                {"name": f"{band} Gain A", "value": 0.0, "min": -15.0, "max": 15.0, "display": "db"}
            ),
            _make_param({"name": f"{band} Resonance A", "value": 0.71, "min": 0.1, "max": 18.0}),
        ]
    params += [
        _make_param(
            {"name": "Scale", "value": 100.0, "min": -200.0, "max": 200.0, "display": "percent"}
        ),
        _make_param(
            {"name": "Output Gain", "value": 0.0, "min": -12.0, "max": 12.0, "display": "db"}
        ),
    ]
    return params
