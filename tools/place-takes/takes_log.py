"""How each take ended, from the hub's event log (#299): one of the five
files of ``place_takes.py`` (see its docstring).

A take's name gives its start, not where it must end. A jump of the playhead
ends a take about one round trip late, and only the log says where: the
closing record's (``ended``, ``early_end``) ``jump``, the last place heard
before the first jump, null when none was heard. Its ``why`` is not enough: a
jump that a stop follows at once ends as ``stop``. A closing record without
the field leaves it to the first ``jump`` record (``from``) since the take's
fire; then the take is in doubt when that one may be missing: records that
were lost or do not read, a jump as the reason of its end with no ``jump``.
A take with no closing record is one the hub lost sight of (Live offline, a
hub that went, a track that left the list): it has no entry here.

Whose voice it is the closing record says too (``singers``, #374), where that
is not the vocal track of the helper track's own pair alone.
"""

import fnmatch
import json
import os
import typing

DAY_FILES = "events-*.jsonl"
# The kinds read; ``dropped`` says that the hub lost records before it.
KINDS = ("takes", "dropped")
# Of ``lufs`` only what a loudness point showed (``takes_sung.py``): the kind's
# other records are many.
STATE = (b'"lufs"', b'"state"')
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
    # When it ran: from the fire of its slot to its closing record (ms).
    ran: tuple[int, int] = (0, 0)
    # Where the vocal tracks lay in the set while it ran, in the order of the
    # pairs; empty when that is not known.
    vocals: tuple[int | None, ...] = ()
    # Its loudest second (LUFS) when nobody sang in it (``takes_sung.py``).
    quiet: float | None = None
    # Whether anybody sang in it could not be told.
    unheard: bool = False
    # The vocal tracks it is of; empty: its own pair's.
    singers: tuple[str, ...] = ()
    # Whether its microphone changed while it ran (#374).
    moved: bool = False


class _Open(typing.NamedTuple):
    key: tuple
    since: int
    drifted: bool
    vocals: tuple


class Follower:
    """Reads the records in their order; ``ends`` holds the closed takes by
    ``(helper track, slot, song, start)``, which names a take in the set too."""

    def __init__(self):
        self.ends = {}
        self._open = {}
        self._jump = None
        # Records of the running takes are missing; those until ``_loss`` too.
        self._lossy = False
        self._loss = None
        self._vocals = ()
        self._fired = 0
        # What the loudness points showed: ``(ts, state)`` by instance and
        # target, and when the hub noted lost records.
        self.states = {}
        self.losses = []
        self._last = 0

    def unread(self):
        """A record that does not read: it may have been a jump, or a meter's
        last word."""
        self._lossy = True
        self.losses.append(self._last)

    def take(self, record):
        self._last = record["ts"]
        if record.get("ev") == "dropped":
            self._lossy = True
            self._loss = record["ts"] + LOSS_MS
            self._moved(())
            self.losses.append(record["ts"])
            return
        if record.get("ev") == "lufs":
            if record.get("what") == "state":
                shown = self.states.setdefault((record["instance"], record["target"]), [])
                shown.append((record["ts"], record["state"]))
            return
        step = record.get("step")
        if step == "fire":
            # A take still open here was never closed: the hub lost it.
            self._open.clear()
            self._fired = record["ts"]
            self._jump = None
            self._lossy = self._loss is not None and record["ts"] <= self._loss
        elif step == "tracks":
            self._moved(tuple(record["vocals"]))
        elif step == "jump" and self._jump is None:
            self._jump = record["from"]
        elif step == "measured":
            helper = record["track"]
            key = (helper, record["slot"], record["song"], record["start"])
            self._open[helper] = _Open(key, self._fired, False, self._vocals)
            self.ends.pop(key, None)
        elif step == "drifted" and record["track"] in self._open:
            helper = record["track"]
            self._open[helper] = self._open[helper]._replace(drifted=True)
        elif step == "early_end":
            self._close(record, record)
        elif step == "ended":
            for take in record.get("takes", ()):
                self._close(take, record)

    def _moved(self, vocals):
        """The vocal tracks lie at ``vocals`` now: a take that runs over a
        change has no one place to be heard at."""
        if vocals != self._vocals:
            self._vocals = vocals
            for helper, take in self._open.items():
                self._open[helper] = take._replace(vocals=())

    def _close(self, take, closing):
        """``take`` is over by the record ``closing`` (its own, or one of
        several takes)."""
        found = self._open.pop(take["track"], None)
        if found is None or found.key[1] != take["slot"]:
            return
        told = "jump" in closing
        jump = closing["jump"] if told else self._jump
        doubt = None
        if found.drifted:
            doubt = "the hub saw it leave its line"
        elif take.get("sure") is False:
            doubt = "the hub was not sure of it at its end"
        elif self._lossy and not told:
            doubt = "the hub's log lost records while it ran"
        elif closing.get("why") == "jump" and jump is None:
            doubt = "a jump ended it, and the hub's log does not say where"
        ran = (found.since, closing["ts"])
        self.ends[found.key] = End(
            jump,
            take["beats"],
            doubt,
            ran,
            found.vocals,
            singers=tuple(take.get("singers", ())),
            moved=take.get("moved", False),
        )


def read_log(folder):
    """The ``Follower`` of the day files of ``folder``, and the lines that did
    not read (a write in progress, a foreign line)."""
    follower = Follower()
    skipped = 0
    for name in sorted(fnmatch.filter(os.listdir(folder), DAY_FILES)):
        with open(os.path.join(folder, name), "rb") as f:
            for line in f:
                shows = all(mark in line for mark in STATE)
                if not shows and not any(mark in line for mark in MARKS):
                    continue
                try:
                    record = json.loads(line)
                    if record["ev"] in KINDS or shows and record["ev"] == "lufs":
                        follower.take(record)
                except (ValueError, KeyError, TypeError):
                    follower.unread()
                    skipped += 1
    return follower, skipped
