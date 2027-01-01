#!/usr/bin/env python3
"""Moves the vocal takes from the Session slots to their place in the
arrangement (#299), after an event, with Live stopped.

    python place_takes.py --config <data folder>/fohmixer-hub.toml [--write]
        [--replace-old [--set-copy <copy of the set file>] [--unheard-too]] [--empty-silent]

Without ``--write`` it changes nothing and prints the plan. It takes the pairs
of tracks and the instance from the hub's own config (``[takes]``), that
instance's port too, reads the hub's event log and its loudness history beside
it (``logs``, ``lufs``), and works as one more localhost client of the FohMixer
script, next to the hub.

For each take, in the order of their starts (with ``--replace-old``: as they
were recorded):

- it goes to the start in its name on the vocal track, with its loop off (a
  copy is cut to the loop) and its end cut at the first jump of the playhead.
  The vocal track is the one whose singer had the helper track's microphone,
  as the hub's log says (``singers``), else that of the helper's own pair; a
  take for which the log names several stays in its slot;
- **it stays in its slot, and is named with the reason,** when its start is
  ``unsure``, the hub's log does not say how it ended or may lack a jump, it
  ends on a whole beat (that may be its old loop's end), something lies in
  its range already, or another take in the slots overlaps it (with
  ``--replace-old`` the later one goes over the earlier). Without
  ``--replace-old`` nothing that lies in the arrangement is ever overwritten
  or shortened;
- **a take in which nobody sang** (a round of a loop in prayer: no second of
  its microphone above -40 LUFS in the history) stays in its slot too and
  never replaces a sung one. With ``--empty-silent`` its slot is emptied, so
  that the next service finds free ones; its file, named in the log, stays on
  the disk. Where the history and the hub's log do not say it, the take is
  placed as a sung one, but with ``--replace-old`` never over another clip or
  take; when you listened to it, ``--unheard-too`` lets it;
- when only its last 0.05 beats run into what comes next, the take is cut
  there (two songs in a row);
- the copy is read back: one new clip, the same audio file, start and end
  within 1e-5 beats, every other clip where it was. Only then its slot is
  emptied. A read-back that differs ends the run.

``--replace-old`` lets a take replace what already lies in its own range, as
arrangement record does: a clip inside it goes, one that reaches in keeps its
part outside. Of several takes of one place (a rehearsal, then the event) the
later one replaces the earlier in the same way, and an earlier one never goes
over a later one that lies there. The hub's log says when a take was recorded,
also one that lies there already; any other clip there, also one laid by hand,
goes by the time of its audio file (Live makes a track's files in the order it
records them), and one whose file is missing is not replaced. Every other reason to leave a take stays one. The plan names each
clip that is replaced, with its range before and after; a take that would
replace something else than that when its turn comes is left (its real length
is known only once its loop is off: start again, the plan is right then).
Writing asks for ``--set-copy``, a copy of the saved set: it must be a file of
its own, not empty and not older than the set file (Live tells its path). No
set is ever opened or read.

Writing also asks for the lock of the set (#346, ``[lock]`` in the config): with
the sound engineer or another program at work there nothing is done, and a run
ends before its next write when a person takes the set. A dry run only reads.

A run that was cut is simply started again: a take whose copy is there
already only gets its slot emptied. Audio files are never touched. Live does
not mark the set as changed: save it by hand afterwards (Save As over the
same file).

Everything printed also goes to ``logs/place-takes-<time>.log``. It holds real
track names: it stays on the PC.

Exit code: 0 every take placed (without ``--write``: can be placed), 1 a take
or a pair was left, 2 nothing was done (Live plays, no script, the config, the
set is not ours), 3 ended in the middle.

Python 3.11 standard library only. On the Ableton PC these files lie in one
folder: ``place_takes.py``, ``takes_live.py``, ``takes_log.py``,
``takes_plan.py``, ``takes_sung.py``, the live probe's ``probe.py`` (its
WebSocket client) and ``live_lock.py``.
"""

import argparse
import contextlib
import dataclasses
import datetime
import os
import sys
import tomllib

from takes_live import Lost, Refused, Script
from takes_log import read_log
from takes_plan import (
    LEAVE,
    PLACE,
    SILENT,
    Verdict,
    decide,
    key_of,
    misplaced,
    overwritten,
    place_of,
    same,
    same_changes,
)
from takes_sung import Loudness, with_quiet

# After takes_live: it puts the probe's folder on the path, the probe the lock's.
from live_lock import Held, NotOurs, of_config  # isort: skip
from probe import Connection, ProbeError, await_connect  # isort: skip

DONE, LEFT, NOTHING, ENDED = 0, 1, 2, 3

# The longest a run may hold the set; given back at its end.
LOCK_MINUTES = 60


class SetupError(Exception):
    """The run cannot start; nothing was changed."""


class Halt(Exception):
    """The run must not go on."""


def load_config(path):
    """The hub's config."""
    try:
        with open(path, encoding="utf-8-sig") as f:
            return tomllib.loads(f.read())
    except (OSError, ValueError) as e:
        raise SetupError(f"cannot read the config: {e}") from e


def read_config(config):
    """``(instance, port, pairs)`` of the hub's config: the vocal track's and
    the helper track's name of each pair."""
    takes = config.get("takes")
    if takes is None:
        raise SetupError("the config has no [takes] table")
    try:
        instance = takes["instance"]
        pairs = [(pair["vocal"], pair["helper"]) for pair in takes["pairs"]]
        ports = [i.get("port") for i in config.get("instances", ()) if i["name"] == instance]
    except (KeyError, TypeError) as e:
        raise SetupError(f"the config's [takes] or [[instances]] does not read: {e!r}") from e
    if len(ports) != 1 or not ports[0]:
        raise SetupError(f"the config gives no port of the instance {instance!r}")
    return instance, ports[0], pairs


def check_copy(copy, set_file):
    """Refuses a run that replaces clips when ``copy`` is no copy of the saved
    set ``set_file``. Only the files' data in the folder are looked at."""
    if copy is None:
        raise SetupError("--replace-old writes only with --set-copy <copy of the set file>")
    if not set_file:
        raise SetupError("Live has no file for the open set: save it, then copy the file")
    try:
        saved = os.stat(set_file)
        if not os.path.isfile(copy):
            raise SetupError(f"the copy of the set is no file: {copy}")
        there = os.stat(copy)
    except OSError as e:
        raise SetupError(f"the set or its copy does not read: {e}") from e
    if os.path.samestat(saved, there):
        raise SetupError("the copy of the set is the set file itself")
    if there.st_size == 0:
        raise SetupError(f"the copy of the set is empty: {copy}")
    if there.st_mtime_ns < saved.st_mtime_ns:
        raise SetupError("the set was saved after its copy: make another copy, keep this one")


def _words(error):
    if isinstance(error, (Halt, Refused, Lost, NotOurs)):
        return str(error)
    return f"{type(error).__name__} {error}".rstrip()


def _beats(value):
    return f"{value:.3f}"


def _where(verdict):
    take = verdict.take
    text = f"{take.helper!r} slot {take.slot + 1} {take.name!r}"
    if verdict.start is not None:
        text += f": {_beats(verdict.start)} to {_beats(verdict.end)}"
    return text


def _changed(change, word="REPLACES"):
    """One clip that a take replaces, with its range before and after."""
    clip = change.clip
    kept = " and ".join(f"{_beats(s)} to {_beats(e)}" for s, e in change.kept) or "nothing"
    return f"{word} {clip.name!r} {_beats(clip.start)} to {_beats(clip.end)}: {kept} stays"


class Voice:
    """One vocal track and its singer's takes, on whichever helper tracks."""

    def __init__(self, track, takes, ends, verdicts):
        self.track = track
        self.takes = {place_of(take): take for take in takes}
        self.ends = ends
        self.verdicts = verdicts


class Run:
    """One run over ``script``; ``say`` prints and logs a line."""

    def __init__(
        self,
        script,
        ends,
        say,
        replace=False,
        loudness=None,
        empty_silent=False,
        unheard=False,
        ours=None,
    ):
        self._script = script
        self._ours = ours
        self._ends = ends
        self._loudness = loudness
        self._empty_silent = empty_silent
        self._unheard = unheard
        self._say = say
        self._replace = replace
        self._placed = []
        self._emptied = []
        self._silent = []
        self._left = []
        self._missing = []

    # --- the plan ---

    def plan(self, pairs):
        """The verdicts of every vocal track that is there. A take is of its
        helper track's own pair, or of the singers the hub's log names."""
        tracks = self._script.tracks()
        vocals, takes = {}, {name: [] for name, _ in pairs}
        for vocal_name, helper_name in pairs:
            vocal, helper = (
                [t for t in tracks if t.get("name") == name] for name in (vocal_name, helper_name)
            )
            absent = [
                f"the set has {len(match)} tracks named {name!r}, not one"
                for name, match in ((vocal_name, vocal), (helper_name, helper))
                if len(match) != 1
            ]
            if absent:
                self._missing.append("; ".join(absent))
                self._say(f"PAIR LEFT: {self._missing[-1]}")
            if len(vocal) == 1:
                vocals[vocal_name] = vocal[0]
            if len(helper) == 1:
                for take in self._script.takes(helper[0], helper_name):
                    singer = (*self._singers(take), vocal_name)[0]
                    takes.setdefault(singer, []).append(take)
        found = []
        for at, (name, its) in enumerate(takes.items()):
            if name in vocals:
                found.append(self._voice(name, vocals[name], at, its))
            else:
                for take in its:
                    self._leave(Verdict(take, LEAVE, why=f"it has no vocal track {name!r}"))
        return found

    def _singers(self, take):
        """Whose take it is by the hub's log, where that is said."""
        ended = self._ends.get(key_of(take))
        return () if ended is None else ended.singers

    def _voice(self, name, track, at, takes):
        """The ``takes`` of ``name``, the ``at``-th pair's vocal track."""
        laid = self._script.laid(track)
        ends = self._ends
        if self._loudness is not None:
            ends = with_quiet(ends, takes, at, self._loudness)
        own, verdicts = [], []
        for take in takes:
            singers = self._singers(take)
            if len(singers) > 1 and ends[key_of(take)].quiet is None:
                names = " and ".join(map(repr, singers))
                why = f"{names} had its microphone and were open: who sang is not known"
                verdicts.append(Verdict(take, LEAVE, why=why))
            else:
                own.append(take)
        verdicts = decide(own, laid, ends, self._replace, self._unheard) + verdicts
        if not self._empty_silent:
            verdicts = [
                dataclasses.replace(v, act=LEAVE) if v.act == SILENT else v for v in verdicts
            ]
        self._say(f"{name!r}: {len(takes)} takes, {len(laid)} clips lie on it")
        for verdict in verdicts:
            why = f" ({verdict.why})" if verdict.why else ""
            loop = " [length read again with its loop off]" if verdict.take.looping else ""
            self._say(f"  {verdict.act.upper()}: {_where(verdict)}{why}{loop}")
            for change in verdict.changes:
                self._say(f"    {_changed(change)}")
            if verdict.act == LEAVE:
                self._leave(verdict)
            elif ends[key_of(verdict.take)].unheard:
                self._say("    whether anybody sang in it is not known")
        return Voice(track, own, ends, verdicts)

    def _leave(self, verdict):
        self._left.append(f"{_where(verdict)}: {verdict.why}")

    # --- the writes ---

    def write(self, voices):
        """Does the plan; raises ``Halt`` when it must not go on."""
        waiting = [
            (voice, verdict)
            for voice in voices
            for verdict in voice.verdicts
            if verdict.act != LEAVE
        ]
        while waiting:
            voice, verdict = waiting[0]
            step = _where(verdict)
            try:
                self._one(voice, verdict)
            except (Exception, KeyboardInterrupt) as e:
                # Whatever it was, what comes next must not run.
                self._left.append(f"{step}: {_words(e)}")
                self._say(f"STOPPED at {step}: {_words(e)}")
                for _, untried in waiting[1:]:
                    self._left.append(f"{_where(untried)}: not tried")
                raise Halt(_words(e)) from e
            waiting.pop(0)

    def _stands(self):
        """Before every write: the set is still ours, and Live stands."""
        if self._ours is not None:
            self._ours()
        if not self._script.stands():
            raise Halt("Live plays")

    def _one(self, voice, planned):
        """One take: placed and its slot emptied, or left. The set is read
        anew before the copy: the plan may be minutes old."""
        self._stands()
        if planned.act == SILENT:
            return self._drop(voice, planned)
        try:
            verdict, before = self._ready(voice, planned)
        except Refused as e:
            return self._refused(planned, e)
        if verdict.act == PLACE:
            self._stands()
            try:
                self._script.copy(voice.track, verdict.take, verdict.start)
            except Refused as e:
                if self._script.laid(voice.track) != before:
                    raise Halt(f"Live refused the copy, but the vocal track changed: {e}") from e
                return self._refused(planned, e)
            after = self._script.laid(voice.track)
            why = misplaced(
                before, after, verdict.take, verdict.start, verdict.end, verdict.changes
            )
            if why is not None:
                raise Halt(
                    f"the read-back differs, its slot stays: {why}. A new start does not "
                    "look for that again; the set's saved file has what was there"
                )
        elif verdict.act == LEAVE:
            self._say(f"  LEAVE: {_where(verdict)} ({verdict.why})")
            for change in verdict.changes:
                self._say(f"    {_changed(change, 'WOULD REPLACE')}")
            return self._leave(verdict)
        self._stands()
        if not self._script.empty(verdict.take):
            raise Halt("the copy lies there, but its slot did not empty")
        del voice.takes[place_of(verdict.take)]
        done = self._placed if verdict.act == PLACE else self._emptied
        done.append(verdict.take)
        words = "PLACED" if verdict.act == PLACE else "ALREADY THERE, SLOT EMPTIED"
        why = f" ({verdict.why})" if verdict.why else ""
        self._say(f"  {words}: {_where(verdict)}{why}")
        for change in verdict.changes:
            self._say(f"    {_changed(change)}")
        return None

    def _drop(self, voice, planned):
        """Empties the slot of a take in which nobody sang."""
        try:
            take = self._reread(voice, planned.take)
            emptied = self._script.empty(take)
        except Refused as e:
            return self._refused(planned, e)
        if not emptied:
            raise Halt("nobody sang in it, but its slot did not empty")
        del voice.takes[place_of(take)]
        self._silent.append(take)
        self._say(
            f"  SLOT EMPTIED: {_where(planned)} ({planned.why}); its file stays: {take.file!r}"
        )
        return None

    def _ready(self, voice, planned):
        """The ``planned`` take made ready for its copy (its loop off, its
        end cut), its verdict by the set as it is now, and the clips on the
        vocal track."""
        take = self._reread(voice, planned.take)
        if take.looping:
            self._script.unloop(take)
            take = self._reread(voice, take)
            if take.looping:
                raise Refused("its loop does not go off")
        before = self._script.laid(voice.track)
        takes = list(voice.takes.values())
        verdicts = decide(takes, before, voice.ends, self._replace, self._unheard)
        verdict = next(v for v in verdicts if v.take is take)
        if verdict.act == PLACE:
            # By what lies there, not by the takes before it that were left.
            changes = overwritten(before, verdict.start, verdict.end)
            verdict = dataclasses.replace(verdict, changes=changes)
            if not same_changes(planned.changes, changes):
                why = (
                    "it would replace something else than the plan says: start again; when "
                    "Live refuses a take before it, add ' unsure' to that take's name first"
                )
                verdict = dataclasses.replace(verdict, act=LEAVE, why=why)
        beats = 0.0 if verdict.act == LEAVE else verdict.end - verdict.start
        if verdict.act == PLACE and not same(beats, take.end):
            self._stands()
            ends = self._script.cut(take, beats)
            if not same(ends, beats):
                raise Refused(f"its end was set to {beats!r} and reads {ends!r}")
        return verdict, before

    def _reread(self, voice, planned):
        """The ``planned`` take, read now: the same clip under the same name."""
        take = self._script.take(planned.helper, planned.slot, planned.slot_ref, planned.ref)
        if (take.name, take.file) != (planned.name, planned.file):
            raise Refused("its name or file changed since the plan")
        voice.takes[place_of(take)] = take
        return take

    def _refused(self, planned, error):
        self._left.append(f"{_where(planned)}: refused: {error}")
        self._say(f"  LEAVE: {_where(planned)} (refused: {error})")

    # --- the end ---

    def summary(self):
        """Prints it; whether nothing was left."""
        self._say(
            f"placed {len(self._placed)}, already there {len(self._emptied)}, "
            f"left {len(self._left)}, pairs left {len(self._missing)}"
            + (f", emptied as silent {len(self._silent)}" if self._silent else "")
        )
        for words in self._missing + self._left:
            self._say(f"  LEFT: {words}")
        return not self._left and not self._missing


def place(
    script,
    pairs,
    ends,
    write,
    say,
    replace=False,
    loudness=None,
    empty_silent=False,
    unheard=False,
    ours=None,
):
    """The whole run over a connected script; the exit code. ``ours`` raises
    when the set is somebody else's by now."""
    run = Run(script, ends, say, replace, loudness, empty_silent, unheard, ours)
    try:
        if not script.stands():
            say("Live plays: nothing done. Stop it and start again.")
            return NOTHING
        planned = run.plan(pairs)
    except (Exception, KeyboardInterrupt) as e:
        say(f"the set did not read, nothing done: {_words(e)}")
        return NOTHING
    if not write:
        clean = run.summary()
        say("Nothing was changed. With --write it is done.")
        return DONE if clean else LEFT
    try:
        run.write(planned)
    except Halt as e:
        run.summary()
        say(f"ENDED IN THE MIDDLE: {e}. Look at the set, then start it again.")
        return ENDED
    clean = run.summary()
    say("Save the set by hand: Live does not mark it as changed (Save As, same file).")
    return DONE if clean else LEFT


class Log:
    """Every line on stdout and in a file of its own."""

    def __init__(self, folder):
        now = datetime.datetime.now()
        self.path = os.path.join(folder, f"place-takes-{now:%Y%m%d-%H%M%S-%f}.log")
        self._file = open(self.path, "x", encoding="utf-8", newline="\n")

    def __enter__(self):
        return self

    def __exit__(self, *_error):
        self._file.close()

    def say(self, line):
        self._file.write(f"{datetime.datetime.now().isoformat(timespec='milliseconds')} {line}\n")
        self._file.flush()
        print(line, flush=True)


def connected(port, instance):
    """A connection to the script of ``instance`` on ``port``."""
    conn = Connection(port)
    try:
        told = await_connect(conn).get("instance")
        if told != instance:
            raise SetupError(f"the script on port {port} is {told!r}, not {instance!r}")
    except BaseException:
        conn.close()
        raise
    return conn


def run(config_path, write, say, logs, replace=False, copy=None, empty_silent=False, unheard=False):
    """``replace``: old clips may go, for which ``copy`` is the set's copy;
    ``empty_silent``: the slots of the takes in which nobody sang are emptied;
    ``unheard``: one of which that is not known may replace too. A run that
    writes holds the set's lock from here to its end."""
    config = load_config(config_path)
    instance, port, pairs = read_config(config)
    try:
        log, skipped = read_log(logs)
    except OSError as e:
        raise SetupError(f"cannot read the hub's log: {e}") from e
    say(f"{'WRITE' if write else 'DRY RUN'}: the hub's log tells the end of {len(log.ends)} takes")
    if skipped:
        say(f"{skipped} lines of the hub's log did not read")
    if write:
        lock = Held(*of_config(config, instance), "the takes placed", LOCK_MINUTES, say=say)
    else:
        lock = contextlib.nullcontext()
    with lock as held, contextlib.closing(connected(port, instance)) as conn:
        script = Script(conn)
        if replace and (write or copy is not None):
            try:
                set_file = script.set_file()
            except (Refused, Lost) as e:
                raise SetupError(f"Live does not say where the set's file is: {e}") from e
            check_copy(copy, set_file)
            say(f"the set {set_file!r} has its copy: {copy!r}")
        loudness = Loudness(os.path.join(os.path.dirname(logs), "lufs"), instance, log)
        ours = held.check if held else None
        return place(
            script, pairs, log.ends, write, say, replace, loudness, empty_silent, unheard, ours
        )


def main(argv=None):
    parser = argparse.ArgumentParser(description="Place the vocal takes in the arrangement (#299).")
    parser.add_argument("--config", required=True, help="the hub's fohmixer-hub.toml")
    parser.add_argument("--write", action="store_true", help="do it (without: only the plan)")
    parser.add_argument(
        "--replace-old", action="store_true", help="a take replaces what lies in its range"
    )
    parser.add_argument("--set-copy", help="a copy of the saved set (--replace-old --write)")
    parser.add_argument(
        "--empty-silent", action="store_true", help="empty the slots of takes in which nobody sang"
    )
    parser.add_argument(
        "--unheard-too",
        action="store_true",
        help="a take may replace also when it is not known whether anybody sang in it",
    )
    args = parser.parse_args(argv)
    if args.set_copy is not None and not args.replace_old:
        parser.error("--set-copy belongs to --replace-old")
    if args.unheard_too and not args.replace_old:
        parser.error("--unheard-too belongs to --replace-old")
    # A track name the console's code page lacks must not end a run.
    sys.stdout.reconfigure(errors="backslashreplace")
    logs = os.path.join(os.path.dirname(os.path.abspath(args.config)), "logs")
    try:
        log = Log(logs)
    except OSError as e:
        print(f"place-takes: no log file, nothing done: {e}", file=sys.stderr)
        return NOTHING
    with log:
        print(f"log: {log.path}")
        try:
            return run(
                args.config,
                args.write,
                log.say,
                logs,
                args.replace_old,
                args.set_copy,
                args.empty_silent,
                args.unheard_too,
            )
        except (SetupError, ProbeError, NotOurs) as e:
            log.say(f"nothing done: {e}")
            return NOTHING
        except OSError as e:
            # The log file (a full disk): what is not logged is not done.
            print(f"place-takes: the log does not write, ended: {e}", file=sys.stderr)
            return ENDED


if __name__ == "__main__":
    sys.exit(main())
