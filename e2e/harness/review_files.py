"""The recordings the review's page is tested on (#320), all names invented:
the approved mockup's service (``docs/mockups/service-review-v2.html``), its
rehearsal, and a day before it that has no service.

``write`` puts into the hub's data folder what the hub itself keeps there
(the format: ``.claude/rules/review.md``): ``review/`` (the index, and a
recording's sound and history), ``lufs/`` (the day's loudness), ``trim/``
(the mics' verdict). A sound is one steady tone from the first to the last
moment, so whatever changes in what a page plays, the page itself did.

The song a test opens is ``River Song``: every fader, mute and place in it
is written down in ``river``.
"""

import base64
import datetime
import json
import os
import shutil
import struct

# 20 ms of a steady 1000 Hz tone, -25 dBFS, stereo, 48 kHz: one packet
# of libopus (24 kb/s) which, played again and again, goes on without a seam.
TONE = base64.b64decode(
    "/NPM01X0jb0yzFSNuDR6N58zW3EFxLQSzAUY7yN7j2jqVppNAbdam5tNZRJ+PsNVPDHSVjmLv7/FD1MR"
)
PACKETS_S = 50
PRE_SKIP = 312
SAMPLES = 960

# The mix's way to the hall: what is recorded is tapped at BAND MIX, so
# BAND BUS is in the sound already and BAND MIX and PA are not.
PATH = (("band", "BAND BUS"), ("band", "BAND MIX"), ("master", "PA"))
# The strips, left to right, by their label and their Live set.
STRIPS = (
    ("VOX 1", "band"),
    ("VOX 2", "band"),
    ("VOX 3", "band"),
    ("VOX 4", "band"),
    ("VOX 5", "band"),
    ("VOCALS", "band"),
    ("BAND", "band"),
    ("BACKING", "band"),
    ("REVERB", "band"),
    ("PA", "master"),
    # Nobody hears these two on a recording: one goes to the stream alone,
    # the other is a speaker's.
    ("REVERB STREAM", "band"),
    ("HAND 1", "master"),
)
UNHEARD = "REVERB STREAM"
# The mics: their level at the input over the day, tenths of LUFS, and by
# how much it misses the target.
MICS = (
    ("VOX 1", -261, 0),
    ("VOX 2", -302, 5),
    ("VOX 3", -294, 4),
    ("VOX 4", -256, 0),
    ("VOX 5", -308, 6),
)
GOAL = -25
# The master Live's track a recording is played from in the hall (#344), on
# the site ``hall`` (``sim/fixtures/hall-site.json``).
HALL = "Hall Play"
CONFIG = """[review]
instance = "{tap[0]}"
track = "{tap[1]}"
path = [{path}]
songs = "band"
folder = "{folder}"
min_free_gb = 0
services = ["sun 10:00"]
backing = "BACKING"
unheard = ["{unheard}"]
"""


def config(data, hall=False):
    """The hub's ``[review]`` table on the recordings in ``data``; ``hall``:
    they can be played in the hall too (#344)."""
    path = ", ".join(f'{{ instance = "{i}", track = "{t}" }}' for i, t in PATH)
    # The hall's track is in the tap's Live, which is not the songs'.
    tap = PATH[2] if hall else PATH[1]
    folder = os.path.join(data, "review")
    text = CONFIG.format(tap=tap, path=path, folder=folder, unheard=UNHEARD)
    return text + (f'hall = "{HALL}"\n' if hall else "")


def volume(db):
    """Live's 0 to 1 for a level between -18 and +6 dB."""
    return round((db + 34) / 40, 6)


def target(label):
    """A strip's track as the hub names a point of the loudness."""
    return f"live_set tracks[name={label}]"


def _crc_table():
    table = []
    for n in range(256):
        crc = n << 24
        for _ in range(8):
            crc = (crc << 1) ^ (0x04C11DB7 if crc & 0x80000000 else 0)
        table.append(crc & 0xFFFFFFFF)
    return table


CRC = _crc_table()


def _page(kind, granule, number, packets):
    """One page of an Ogg stream with these whole packets (each under 255
    bytes)."""
    lacing = bytes(len(p) for p in packets)
    head = struct.pack("<4sBBqIII", b"OggS", 0, kind, granule, 320, number, 0)
    page = bytearray(head + bytes([len(packets)]) + lacing + b"".join(packets))
    crc = 0
    for byte in page:
        crc = ((crc << 8) & 0xFFFFFFFF) ^ CRC[(crc >> 24) ^ byte]
    page[22:26] = struct.pack("<I", crc)
    return bytes(page)


def ogg(secs):
    """``secs`` of the tone as the hub writes a sound: Ogg Opus, a page a
    second."""
    head = b"OpusHead\x01\x02" + struct.pack("<HI", PRE_SKIP, 48_000) + bytes(3)
    tags = b"OpusTags" + struct.pack("<I", 4) + b"test" + struct.pack("<I", 0)
    pages = [_page(2, 0, 0, [head]), _page(0, 0, 1, [tags])]
    for second in range(secs):
        last = 4 if second == secs - 1 else 0
        granule = (second + 1) * PACKETS_S * SAMPLES
        pages.append(_page(last, granule, second + 2, [TONE] * PACKETS_S))
    return b"".join(pages)


def _loudness(secs):
    """A song's seconds in dBFS: it builds, falls back and ends."""
    parts = ((0.1, -34), (0.35, -29), (0.5, -23), (0.68, -28), (0.86, -22), (0.95, -29), (1, -36))
    lines = []
    for second in range(1, secs + 1):
        base = next(db for end, db in parts if second / secs <= end)
        lines.append({"t": second * 1000, "rms": round(base + (second * 7 % 5 - 2) * 0.8, 1)})
    return lines


def _strip(label, instance, db=0.0):
    return {
        "instance": instance,
        "track": label,
        "label": label,
        "kind": "standard",
        "volume": 0.0 if db is None else volume(db),
        "mute": False,
    }


def _head(started_ms, number, name, tempo):
    beat = number * 64.0
    return {
        "v": 1,
        "hub": "2.2.0",
        "started_ms": started_ms,
        "song": {"number": number, "name": name, "start": beat},
        "mark": {"t": 0, "beat": beat, "tempo": tempo, "playing": True},
        "path": [
            {
                "instance": i,
                "track": t,
                "volume": volume(-3 if t == "BAND BUS" else 0),
                "mute": False,
            }
            for i, t in PATH
        ],
        "tap": 1,
        "strips": [_strip(label, instance) for label, instance in STRIPS],
    }


def _way(label, t, start, end, by):
    """A fader drawn from ``start`` to ``end`` dB in four steps of 200 ms
    that begin at ``t``; from none: out of nothing."""
    strip = [name for name, _ in STRIPS].index(label)
    a, b = 0.0 if start is None else volume(start), volume(end)
    return [
        {
            "t": t + step * 200,
            "c": [
                {
                    "strip": strip,
                    "p": "volume",
                    "v": round(a + (b - a) * (step + 1) / 4, 6),
                    "by": by,
                }
            ],
        }
        for step in range(4)
    ]


def _path(t, track, prop, value):
    """A track of the way to the hall, moved by Live; its strip with it."""
    changes = [
        {"path": [name for _, name in PATH].index(track), "p": prop, "v": value, "by": "live"}
    ]
    labels = [name for name, _ in STRIPS]
    if track in labels:
        changes.append({"strip": labels.index(track), "p": prop, "v": value, "by": "live"})
    return [{"t": t, "c": changes}]


def river(started_ms):
    """``118 River Song``: 3:37 at 103 BPM."""
    head = _head(started_ms, 118, "River Song", 103.0)
    labels = [name for name, _ in STRIPS]
    # The reverb is down until its rule opens it.
    head["strips"][labels.index("REVERB")]["volume"] = 0.0
    beats_s = 103 / 60
    start = head["song"]["start"]
    vox_5 = labels.index("VOX 5")
    lines = [
        *_way("VOX 4", 13_000, 0, -2, "page 4"),
        *_way("REVERB", 45_000, None, -6, "rule:reverb"),
        *_way("VOX 2", 82_000, 0, -8, "page 4"),
        *_way("BACKING", 101_000, 0, 3, "page 4"),
        # What Live's own automation does moves the strips and is no move.
        *_way("VOX 3", 120_000, 0, -4, "live"),
        *_way("VOX 3", 135_000, -4, 0, "live"),
        {"t": 150_000, "c": [{"strip": vox_5, "p": "mute", "v": True, "by": "page 4"}]},
        {"t": 160_000, "c": [{"strip": vox_5, "p": "mute", "v": False, "by": "page 4"}]},
        *_way("VOX 2", 169_000, -8, -3, "page 4"),
        # A hand on what nobody hears.
        *_way("HAND 1", 90_000, 0, -9, "page 4"),
        *_way("REVERB STREAM", 91_000, 0, -9, "page 4"),
        # The hall: the PA 6 dB down from 1:00 to 1:10, the band's mix muted
        # from 3:00 to 3:10.
        *_path(60_000, "PA", "volume", volume(-6)),
        *_path(70_000, "PA", "volume", volume(0)),
        *_path(180_000, "BAND MIX", "mute", True),
        *_path(190_000, "BAND MIX", "mute", False),
        # What is in the sound already is no change of it.
        *_path(75_000, "BAND BUS", "volume", volume(-12)),
        # The set jumps back to bar 33 at 3:15.
        {
            "t": 195_000,
            "marks": [
                {
                    "t": 195_000,
                    "beat": start + 128.0,
                    "tempo": 103.0,
                    "playing": True,
                    "jump": True,
                }
            ],
        },
        *(
            {
                "t": t,
                "marks": [
                    {"t": t, "beat": start + t / 1000 * beats_s, "tempo": 103.0, "playing": True}
                ],
            }
            for t in range(10_000, 195_000, 10_000)
        ),
    ]
    return head, lines


def _utc_day(ms):
    return datetime.datetime.fromtimestamp(ms / 1000, datetime.UTC).strftime("%Y-%m-%d")


def _name(ms):
    at = datetime.datetime.fromtimestamp(ms / 1000, datetime.UTC)
    return f"song-{at:%Y-%m-%d-%H%M%S}{ms % 1000:03}"


def service_day(today):
    """The newest Sunday before ``today``."""
    return today - datetime.timedelta(days=today.weekday() + 1)


def days(today):
    """The test's days, the newest first: the service's Sunday and the Friday
    before it."""
    sunday = service_day(today)
    return [sunday, sunday - datetime.timedelta(days=2)]


# The Sunday's recordings: when (local time), the song, its seconds.
SUNDAY = (
    ("08:56:10", 31, "Morning Light", 199),
    ("09:01:00", 118, "River Song", 208),
    ("09:05:30", 72, "Open Sky", 256),
    # Started and stopped: too short to be listed.
    ("09:11:00", 205, "Quiet Water", 12),
    ("10:01:02", 31, "Morning Light", 200),
    ("10:04:33", 118, "River Song", 217),
    ("10:08:20", 72, "Open Sky", 257),
    ("10:12:47", 205, "Quiet Water", 257),
    ("10:17:10", 144, "New Day", 182),
)
FRIDAY = (("18:30:00", 72, "Open Sky", 40),)
# The one whose sound is a second short in one place.
HOLED = "10:12:47"
RIVER = "10:04:33"


def _ms(day, clock):
    at = datetime.datetime.combine(day, datetime.time.fromisoformat(clock))
    return int(at.timestamp()) * 1000


def _recording(folder, day, clock, number, name, secs):
    """Writes a recording's two files; its line in the index and its head."""
    started = _ms(day, clock)
    file = _name(started)
    # Any other song: its faders stand, its band goes on.
    head, lines = river(started) if clock == RIVER else (_head(started, number, name, 96.0), [])
    sound = ogg(secs)
    with open(os.path.join(folder, file + ".opus"), "wb") as f:
        f.write(sound)
    if clock == HOLED:
        lines.append({"t": 95_000, "hole_ms": 1000})
    lines = sorted([*lines, *_loudness(secs)], key=lambda line: line["t"])
    with open(os.path.join(folder, file + ".jsonl"), "w", encoding="utf-8") as f:
        f.writelines(json.dumps(line) + "\n" for line in [head, *lines])
    holes = 1 if clock == HOLED else 0
    return {
        "day": _utc_day(started),
        "file": file,
        "song": head["song"],
        "started_ms": started,
        "len_ms": secs * 1000,
        "bytes": len(sound),
        "lead_ms": 0,
        "holes": holes,
        "hole_ms": holes * 1000,
        "dropped": 0,
        "ended": "next_song",
    }


def _slots(values):
    return base64.b64encode(struct.pack(f"<{len(values)}h", *values)).decode()


def _lufs(day):
    """The day's loudness, a line a minute: every mic at its level, and the
    backing tracks after their fader (0 dB but where River Song has it at +3)
    and 2 dB louder in that song."""
    fader = {}
    backing = [name for name, _ in STRIPS].index("BACKING")
    for line in river(0)[1]:
        for change in line.get("c", ()):
            if change.get("strip") == backing:
                fader[line["t"] // 1000] = round((change["v"] * 40 - 34) * 10)
    starts = _ms(day, RIVER) // 1000
    lines = []
    for minute in range(_ms(day, "08:50:00") // 60_000, _ms(day, "10:30:00") // 60_000):
        points = []
        for label, level, _ in MICS:
            values = [level + (second * 7 % 9 - 4) for second in range(60)]
            points.append(
                {"i": "band", "t": target(label), "v": _slots(values), "f": _slots([0] * 60)}
            )
        readings, faders = [], []
        for second in range(minute * 60, minute * 60 + 60):
            into = second - starts
            moved = [db for at, db in fader.items() if 0 <= at <= into < 217]
            faders.append(moved[-1] if moved else 0)
            readings.append((-160 if 0 <= into < 217 else -180) + faders[-1])
        points.append(
            {"i": "band", "t": target("BACKING"), "v": _slots(readings), "f": _slots(faders)}
        )
        lines.append({"m": minute * 60_000, "p": points})
    return lines


def _trims(day):
    """The mics' verdict of the day, as #319 keeps one."""
    first, last = _ms(day, "10:01:00"), _ms(day, "10:20:00")
    for label, level, off in MICS:
        sung = {
            "first": first,
            "last": last,
            "secs": 1000,
            "level": level,
            "off": off,
            "trim": None,
        }
        yield {
            "kind": "mic",
            "day": _utc_day(first),
            "instance": "band",
            "target": target(label),
            "label": label,
            "goal": GOAL,
            **sung,
            "parts": [],
        }


def _write_lines(path, lines):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.writelines(json.dumps(line) + "\n" for line in lines)


def _day_files(data, today):
    """The loudness' and the verdict's files of the service's day."""
    day = _utc_day(_ms(service_day(today), RIVER))
    return [os.path.join(data, kind, f"{kind}-{day}.jsonl") for kind in ("lufs", "trim")]


def write(data, today):
    """Writes it all for a hub that is stopped; the names a test needs."""
    clear(data, today)
    folder = os.path.join(data, "review")
    os.makedirs(folder)
    sunday, friday = days(today)
    index = [_recording(folder, friday, *one) for one in FRIDAY]
    index += [_recording(folder, sunday, *one) for one in SUNDAY]
    _write_lines(os.path.join(folder, "recordings.jsonl"), index)
    lufs, trim = _day_files(data, today)
    _write_lines(lufs, _lufs(sunday))
    _write_lines(trim, _trims(sunday))
    return {"days": [day.isoformat() for day in (sunday, friday)]}


def clear(data, today):
    """Takes it away again."""
    shutil.rmtree(os.path.join(data, "review"), ignore_errors=True)
    for path in _day_files(data, today):
        if os.path.exists(path):
            os.remove(path)
