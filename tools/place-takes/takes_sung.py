"""Whether somebody sang in a take, by the hub's loudness history (#299): one
of the five files of ``place_takes.py`` (see its docstring).

A song that runs in a loop is recorded anew in each round, and in a prayer
nobody sings in most of them. Such a take must not go over a sung one. Its
audio file cannot say so (Live holds it locked), the history can: a value a
second of the microphone at the vocal track's input, in tenths of LUFS, in
``lufs/lufs-<UTC day>.jsonl`` beside the hub's logs. Whatever the history does
not say for sure counts as not known, and the take is treated as before.
"""

import base64
import datetime
import json
import os
import struct

from takes_plan import key_of

# A second above it is one with singing, as in the hub's verdict on the trims.
SUNG = -400
# What a second in silence reads at most; a minute in silence has no values.
SILENT = -700
# A second without a reading.
HOLE = -(2**15)
# A reading holds the seconds before it: the first ones of a take tell what
# was sung before it.
REACH_MS = 3_000
MINUTE_MS = 60_000
SECOND_MS = 1_000


class _Day:
    """One day's file, one instance's points."""

    def __init__(self, path, instance):
        # The minutes the hub was there, the points it ever heard, the values.
        self.minutes = set()
        self.points = set()
        self.values = {}
        try:
            with open(path, encoding="utf-8") as f:
                for line in f:
                    self._line(line, instance)
        except FileNotFoundError:
            pass

    def _line(self, line, instance):
        try:
            record = json.loads(line)
            minute, points = record["m"], record["p"]
            values = {
                p["t"]: struct.unpack("<60h", base64.b64decode(p["v"]))
                for p in points
                if p["i"] == instance
            }
        except (ValueError, KeyError, TypeError, struct.error):
            # A write that was cut: its minute is not known.
            return
        self.minutes.add(minute)
        self.points.update(values)
        for point, value in values.items():
            self.values[point, minute] = value


class Loudness:
    """The history in ``folder`` for the points of ``instance``."""

    def __init__(self, folder, instance):
        self._folder = folder
        self._instance = instance
        self._days = {}

    def _day(self, minute):
        day = f"{datetime.datetime.fromtimestamp(minute / 1000, datetime.UTC):%Y-%m-%d}"
        if day not in self._days:
            path = os.path.join(self._folder, f"lufs-{day}.jsonl")
            self._days[day] = _Day(path, self._instance)
        return self._days[day]

    def loudest(self, point, since, until):
        """The loudest second (tenths of LUFS) of ``point`` in a take that ran
        from ``since`` to ``until`` (ms); None when that is not known."""
        first = since + REACH_MS
        found = None
        for minute in range(first - first % MINUTE_MS, until, MINUTE_MS):
            day = self._day(minute)
            if minute not in day.minutes or point not in day.points:
                return None
            values = day.values.get((point, minute), (SILENT,) * 60)
            for second, value in enumerate(values):
                if not first <= minute + second * SECOND_MS < until:
                    continue
                if value == HOLE:
                    return None
                found = value if found is None else max(found, value)
        return found


def with_quiet(ends, takes, helper, point, loudness):
    """``ends`` with the loudest second noted on each of the ``takes`` of
    ``helper`` in which nobody sang; ``point`` is its vocal track's."""
    told = dict(ends)
    for key in (key_of(helper, take) for take in takes):
        ended = ends.get(key)
        if ended is None:
            continue
        loudest = loudness.loudest(point, *ended.ran)
        if loudest is not None and loudest <= SUNG:
            told[key] = ended._replace(quiet=loudest / 10)
    return told
