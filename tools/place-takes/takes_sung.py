"""Whether somebody sang in a take, by the hub's loudness history (#299): one
of the five files of ``place_takes.py`` (see its docstring).

A song that runs in a loop is recorded anew in each round, and in a prayer
nobody sings in most of them. Such a take must not go over a sung one. Its
audio file cannot say so (Live holds it locked), the history can: a value a
second of the microphone at the vocal track's input, in tenths of LUFS, in
``lufs/lufs-<UTC day>.jsonl`` beside the hub's logs. It leaves a whole minute
in silence out, and one in which no meter was heard just the same: which of
the two it was the hub's log tells, by what the point showed then. Whatever
the two do not say for sure counts as not known, and the take is treated as
before.
"""

import base64
import bisect
import datetime
import json
import os
import struct

from takes_log import LOSS_MS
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
# How far outside the hub's times of a take its file's time may lie. One of
# another run is a take of its own: the log then tells of the wrong one.
NEAR_MS = 10_000
MINUTE_MS = 60_000
SECOND_MS = 1_000


class _Day:
    """One day's file, one instance's points."""

    def __init__(self, path, instance):
        # The minutes the hub was there, and the values.
        self.minutes = set()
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
        for point, value in values.items():
            self.values[point, minute] = value


class Loudness:
    """The history in ``folder`` for the points of ``instance``; ``log`` is
    what the hub's log says (``takes_log.Follower``)."""

    def __init__(self, folder, instance, log):
        self._folder = folder
        self._instance = instance
        self._log = log
        self._days = {}

    def _silent(self, point, since, until):
        """Whether the hub showed ``point`` silent, and nothing else, from
        ``since`` to ``until`` (ms)."""
        shown = self._log.states.get((self._instance, point), [])
        at = bisect.bisect_right(shown, since, key=lambda record: record[0])
        if at == 0 or shown[at - 1][1] != "silent":
            return False
        if at < len(shown) and shown[at][0] < until:
            return False
        said = shown[at - 1][0]
        return not any(said <= loss <= until + LOSS_MS for loss in self._log.losses)

    def _day(self, minute):
        day = f"{datetime.datetime.fromtimestamp(minute / 1000, datetime.UTC):%Y-%m-%d}"
        if day not in self._days:
            path = os.path.join(self._folder, f"lufs-{day}.jsonl")
            self._days[day] = _Day(path, self._instance)
        return self._days[day]

    def loudest(self, point, since, until):
        """The loudest second (tenths of LUFS) of ``point`` in a take that ran
        from ``since`` to ``until`` (ms); None when that is not known, which
        a loud reading in its first seconds alone leaves open."""
        first = since + REACH_MS
        if first >= until:
            return None
        # The reading after its last second holds that one too.
        until += SECOND_MS
        before, found = SILENT, SILENT
        for minute in range(since - since % MINUTE_MS, until, MINUTE_MS):
            day = self._day(minute)
            if minute not in day.minutes:
                return None
            values = day.values.get((point, minute))
            if values is None:
                if not self._silent(point, max(since, minute), min(until, minute + MINUTE_MS)):
                    return None
                values = (SILENT,) * 60
            for second, value in enumerate(values):
                at = minute + second * SECOND_MS
                if not since <= at < until:
                    continue
                if value == HOLE:
                    return None
                if at < first:
                    before = max(before, value)
                else:
                    found = max(found, value)
        return None if found <= SUNG < before else found


def with_quiet(ends, takes, helper, at, loudness):
    """``ends`` with what is known of the singing in each of the ``takes`` of
    ``helper``, whose vocal track is the ``at``-th of the pairs: its loudest
    second where nobody sang, or that it could not be told."""
    told = dict(ends)
    for take in takes:
        key = key_of(helper, take)
        ended = ends.get(key)
        if ended is None:
            continue
        loudest = None
        vocal = ended.vocals[at] if at < len(ended.vocals) else None
        since, until = ended.ran
        ours = take.made is not None and (since - NEAR_MS <= take.made * 1000 <= until + NEAR_MS)
        if vocal is not None and ours:
            loudest = loudness.loudest(f"live_set tracks {vocal}", since, until)
        if loudest is None:
            told[key] = ended._replace(unheard=True)
        elif loudest <= SUNG:
            told[key] = ended._replace(quiet=loudest / 10)
    return told
