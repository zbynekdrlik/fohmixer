"""How each take ended, from the hub's event log (#299): one of the four
files of ``place_takes.py`` (see its docstring).

A take's name gives its start, not where it must end. A jump of the playhead
ends a take about one round trip late, and only the log's ``jump`` record
says where (``from``, the last place heard before it). The ``ended`` record's
``why`` is not enough: a jump that a stop follows at once ends as ``stop``.
So the first ``jump`` between a take's fire and its closing record counts.
A take whose jump may be missing from the log is in doubt: records that were
lost or do not read, a jump as the reason of its end with no ``jump`` before.
A take with no closing record is one the hub lost sight of (Live offline, a
hub that went, a track that left the list): it has no entry here.
"""

import fnmatch
import json
import os
import typing

DAY_FILES = "events-*.jsonl"
# The kinds read; ``dropped`` says that the hub lost records before it.
KINDS = ("takes", "dropped")
# The hub notes a loss with its next record, which may have waited in its
# queue since before the loss: what came this long after the note counts too.
LOSS_MS = 60_000
MARKS = tuple(f'"{kind}"'.encode() for kind in KINDS)


class End(typing.NamedTuple):
    """What the log says of one take."""

    # The last place heard before the first jump in it (beats), or None.
    jump: float | None
    # The length the hub last saw it record: it holds at least that.
    beats: float
    # Why its start or end must not be trusted, or None.
    doubt: str | None


def key_of(helper, slot, song, start):
    """What names a take in the log and in the set."""
    return (helper, slot, song, start)


class _Open(typing.NamedTuple):
    key: tuple
    drifted: bool


class Follower:
    """Reads the records in their order; ``ends`` holds the closed takes."""

    def __init__(self):
        self.ends = {}
        self._open = {}
        self._jump = None
        # Records of the running takes are missing; those until ``_loss`` too.
        self._lossy = False
        self._loss = None

    def unread(self):
        """A record that does not read: it may have been a jump."""
        self._lossy = True

    def take(self, record):
        if record.get("ev") == "dropped":
            self._lossy = True
            self._loss = record["ts"] + LOSS_MS
            return
        step = record.get("step")
        if step == "fire":
            # A take still open here was never closed: the hub lost it.
            self._open.clear()
            self._jump = None
            self._lossy = self._loss is not None and record["ts"] <= self._loss
        elif step == "jump" and self._jump is None:
            self._jump = record["from"]
        elif step == "measured":
            helper = record["track"]
            key = key_of(helper, record["slot"], record["song"], record["start"])
            self._open[helper] = _Open(key, False)
            self.ends.pop(key, None)
        elif step == "drifted" and record["track"] in self._open:
            helper = record["track"]
            self._open[helper] = self._open[helper]._replace(drifted=True)
        elif step == "early_end":
            self._close(record)
        elif step == "ended":
            for take in record.get("takes", ()):
                self._close(take, record.get("why") == "jump")

    def _close(self, record, jumped=False):
        found = self._open.pop(record["track"], None)
        if found is None or found.key[1] != record["slot"]:
            return
        doubt = None
        if found.drifted:
            doubt = "the hub saw it leave its line"
        elif self._lossy:
            doubt = "the hub's log lost records while it ran"
        elif jumped and self._jump is None:
            doubt = "a jump ended it, and the hub's log does not say where"
        self.ends[found.key] = End(self._jump, record["beats"], doubt)


def read_ends(folder):
    """The ends of every take in the day files of ``folder``, and the lines
    that did not read (a write in progress, a foreign line)."""
    follower = Follower()
    skipped = 0
    for name in sorted(fnmatch.filter(os.listdir(folder), DAY_FILES)):
        with open(os.path.join(folder, name), "rb") as f:
            for line in f:
                if not any(mark in line for mark in MARKS):
                    continue
                try:
                    record = json.loads(line)
                    if record["ev"] in KINDS:
                        follower.take(record)
                except (ValueError, KeyError, TypeError):
                    follower.unread()
                    skipped += 1
    return follower.ends, skipped
