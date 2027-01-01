"""The set as the placing sees it, over the FohMixer script (#299): one of the
five files of ``place_takes.py`` (see its docstring). The reads, and the only
four writes: a take's loop off, its end, the copy, the slot emptied.

Every object is named by the script's ``$ref`` with its class, never by its
index: a track moved meanwhile cannot send a write to another one.
"""

import itertools
import os
import sys
import time

# The script's client is the live probe's: beside this file on the PC, in its
# own folder in the repo.
_PROBE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "live-probe")
if os.path.isdir(_PROBE):
    sys.path.append(_PROBE)

from probe import ProbeError  # noqa: E402
from takes_plan import Laid, Take  # noqa: E402

SONG = "live_set"
# Commands in one message (the script runs them within its budget per tick).
CHUNK = 200
# Live's longest stall seen in a save was 48.5 s (#297).
ANSWER_S = 60.0


class Refused(Exception):
    """Live or the script refused a command: nothing of it was done."""


class Lost(Exception):
    """The script did not answer: what it did is not known."""


def _get(target, prop):
    return {"target": target, "name": "get_prop", "args": {"prop": prop}}


def _set(target, prop, value):
    return {"target": target, "name": "set_prop", "args": {"prop": prop, "value": value}}


def _target(obj):
    return {"$ref": obj["$ref"], "class": obj["class"]}


class Script:
    """The set over ``conn`` (``probe.Connection``, its ``connect`` read)."""

    def __init__(self, conn, answer_s=ANSWER_S):
        self._conn = conn
        self._answer_s = answer_s
        self._uuids = itertools.count(1)

    # --- the wire ---

    def _answers(self, commands):
        """The answer slots of ``commands``, in order."""
        slots = []
        for i in range(0, len(commands), CHUNK):
            slots.extend(self._call(commands[i : i + CHUNK]))
        return slots

    def _call(self, commands):
        uuid = f"place{next(self._uuids)}"
        try:
            self._conn.send({"uuid": uuid, "commands": commands})
            deadline = time.monotonic() + self._answer_s
            while (remaining := deadline - time.monotonic()) > 0:
                message = self._conn.receive(remaining)
                if message is None:
                    break
                if message.get("event") == "disconnect":
                    raise Lost("the script closed the connection (Live unloads it)")
                if message.get("uuid") != uuid:
                    continue
                slots = message.get("data")
                if message.get("event") != "result" or len(slots) != len(commands):
                    raise Lost(f"the script did not take a message: {message!r}")
                return slots
        except ProbeError as e:
            raise Lost(str(e)) from e
        raise Lost(f"no answer from the script in {self._answer_s:.0f} s")

    def _values(self, commands):
        return [_value(slot) for slot in self._answers(commands)]

    def _do(self, command):
        return self._values([command])[0]

    # --- reads ---

    def stands(self):
        """Whether the transport is stopped."""
        return self._do(_get(SONG, "is_playing")) is False

    def set_file(self):
        """The path of the open set's file; empty when it was never saved."""
        return self._do(_get(SONG, "file_path"))

    def tracks(self):
        return self._do(_get(SONG, "tracks"))

    def takes(self, helper, name):
        """The clips in the slots of the track ``helper``, called ``name``."""
        slots = self._do(_get(_target(helper), "clip_slots"))
        filled = self._values([_get(_target(slot), "has_clip") for slot in slots])
        found = [(i, _target(slot)) for i, slot in enumerate(slots) if filled[i]]
        clips = self._values([_get(slot, "clip") for _, slot in found])
        return [
            self.take(name, i, slot, _target(clip))
            for (i, slot), clip in zip(found, clips, strict=True)
            if clip is not None
        ]

    def take(self, helper, index, slot, clip):
        """The take ``clip`` in the slot, read now."""
        name, audio, recording = self._values(
            [_get(clip, prop) for prop in ("name", "is_audio_clip", "is_recording")]
        )
        if not audio:
            return Take(helper, index, slot, clip, name, False, recording)
        props = ("warping", "looping", "start_marker", "end_marker", "loop_end", "file_path")
        warping, looping, start, marker, end, file = self._values(
            [_get(clip, prop) for prop in props]
        )
        # Without a loop `loop_end` is the clip's end, and a copy ends there;
        # with one it is the loop's, and the marker says how much is recorded.
        end = marker if looping else end
        return Take(
            helper,
            index,
            slot,
            clip,
            name,
            True,
            recording,
            warping,
            looping,
            start,
            end,
            file,
            file_made(file),
        )

    def laid(self, vocal):
        """The clips in the arrangement of the track ``vocal``, by their
        starts."""
        clips = self._do(_get(_target(vocal), "arrangement_clips"))
        props = ("name", "start_time", "end_time", "file_path")
        slots = self._answers([_get(_target(clip), prop) for clip in clips for prop in props])
        laid = []
        for i, clip in enumerate(clips):
            name, start, end, file = slots[i * len(props) : (i + 1) * len(props)]
            # A MIDI clip has no file.
            path = file["data"] if file.get("ok") else None
            places = _value(name), _value(start), _value(end)
            laid.append(Laid(clip["$ref"], *places, path, file_made(path)))
        return sorted(laid, key=lambda clip: clip.start)

    # --- writes ---

    def unloop(self, take):
        self._do(_set(take.ref, "looping", False))

    def cut(self, take, beats):
        """The end of the take (its loop is off) at ``beats``; where it ends
        then. Its end marker would not shorten a copy."""
        self._do(_set(take.ref, "loop_end", beats))
        return self._do(_get(take.ref, "loop_end"))

    def copy(self, vocal, take, start):
        self._do(
            {
                "target": _target(vocal),
                "name": "duplicate_clip_to_arrangement",
                "args": [take.ref, start],
            }
        )

    def empty(self, take):
        """Empties the slot if it still holds ``take``; whether it is empty."""
        clip = self._do(_get(take.slot_ref, "clip"))
        if clip is None or clip["$ref"] != take.ref["$ref"]:
            raise Refused("the slot holds another clip now")
        self._do({"target": take.slot_ref, "name": "delete_clip", "args": []})
        return self._do(_get(take.slot_ref, "has_clip")) is False


def file_made(path):
    """When the file ``path`` was made; None without a file: the earlier of
    its two times. A recording's last write stands at its beginning or at its
    end, as Windows wrote it (both were seen); a copy is made later than it
    was written. Before Python 3.12 Windows tells the making as `st_ctime`."""
    try:
        stat = os.stat(path) if path else None
    except OSError:
        return None
    old = "st_ctime" if os.name == "nt" else "st_mtime"
    return stat and min(stat.st_mtime, getattr(stat, "st_birthtime", getattr(stat, old)))


def _value(slot):
    if not slot.get("ok"):
        raise Refused(f"{slot.get('errorType')}: {slot.get('error')}")
    return slot.get("data")
