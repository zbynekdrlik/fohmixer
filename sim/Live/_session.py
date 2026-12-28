"""SimLive's Session view (#299): clip slots that record, stop and play as
Live's do, as far as the hub's takes rule uses them.

From the documented LOM: ``ClipSlot.fire(record_length, launch_quantization,
force_legato)`` (an argument's quantization overrides the set's
``clip_trigger_quantization``), ``Track.stop_all_clips(Quantized)``,
``playing_slot_index`` / ``fired_slot_index`` (-2 the stop button, -1 none).
Measured on Live 12.4.16 (22.12.2026): a fired empty slot of an armed track
records at once without quantization, ``Song.back_to_arranger`` turns true,
and the song time minus the clip's ``playing_position`` is the take's start.
Seen there on 19.12.2026: a take left in its slot plays back at the next
start of the transport.
``Track.duplicate_clip_to_arrangement(clip, destination_time)`` (measured the
same day): the copy of a looped take is cut to its loop, and is whole when the
loop is switched off before; without a loop the clip ends at ``loop_end``, which
``end_marker`` does not move. The loop was of whole beats in the first takes
(16 of 16.31 recorded) and as long as the recording in the later ones: SimLive
does the first, the harder case. A copy replaces what lies in its range, as a
paste in Live does (measured): a clip that reaches in is shortened, a clip
inside it goes, one around it is split.
``ClipSlot.create_audio_clip(path)`` (#344, measured on Live 12.4.16,
28.12.2026): the clip comes unwarped, not looped; its times are seconds
whatever the tempo; ``loop_start`` with a new fire is a jump there,
``start_marker`` and ``move_playing_pos`` move nothing; at the file's end the
clip stops by itself and the transport runs on. Live writes an analysis file,
``<path>.asd``, beside the sound.

Imported by the package while it loads: it uses the names defined there
before the tracks.
"""

import itertools
import math
import os
import struct

from Live import (
    _SIGNATURE_ERROR,
    Clip,
    Song,
    _bool,
    _enum,
    _export,
    _float,
    _guard,
    _LiveObject,
    _Prop,
    _str,
    _Vector,
)

# The clip slots' module, as Live names it.
from Live import ClipSlot as _clip_slot_module

_Quantization = _enum(
    Song,
    "Quantization",
    {
        "q_no_q": 0,
        "q_8_bars": 1,
        "q_4_bars": 2,
        "q_2_bars": 3,
        "q_bar": 4,
        "q_half": 5,
        "q_half_triplet": 6,
        "q_quarter": 7,
        "q_quarter_triplet": 8,
        "q_eight": 9,
        "q_eight_triplet": 10,
        "q_sixtenth": 11,
        "q_sixtenth_triplet": 12,
        "q_thirtytwoth": 13,
    },
)
Song.Quantization = _Quantization
# Beats of each quantization in 4/4.
_GRID = (0, 32, 16, 8, 4, 2, 4 / 3, 1, 2 / 3, 0.5, 1 / 3, 0.25, 1 / 6, 0.125)
STOPPED = -2
NONE = -1


def quantization(song, value):
    if isinstance(value, int) and not isinstance(value, bool) and value in _Quantization.values:
        return _Quantization.values[value]
    raise TypeError(_SIGNATURE_ERROR)


def _next_line(time, grid):
    """The first grid line at or after ``time``."""
    return -(-time // grid) * grid


_files = itertools.count(1)


def _marker(clip, value):
    value = _float(value)
    if value <= clip._v["start_marker"]:
        raise RuntimeError("Invalid value")
    return value


def _sound_seconds(path):
    """How long the WAV file at ``path`` plays."""
    with open(path, "rb") as file:
        riff, _size, wave = struct.unpack("<4sI4s", file.read(12).ljust(12))
        if (riff, wave) != (b"RIFF", b"WAVE"):
            raise ValueError("no WAV file")
        bytes_a_second = 0
        while len(head := file.read(8)) == 8:
            name, size = struct.unpack("<4sI", head)
            if name == b"fmt ":
                bytes_a_second = struct.unpack("<8xI", file.read(size)[:12])[0]
            elif name == b"data" and bytes_a_second:
                # What is there: the head of a file cut off says more.
                return min(size, os.path.getsize(path) - file.tell()) / bytes_a_second
            else:
                file.seek(size, os.SEEK_CUR)
    raise ValueError("no sound in it")


class _SessionClipClass(_LiveObject):
    """A clip in a slot. ``playing_position`` runs on by itself: a jump of
    the song does not move it. Beats, or seconds in an unwarped one."""

    name = _Prop(coerce=_str)
    is_recording = _Prop(readonly=True)
    is_playing = _Prop(readonly=True, observable=False)
    playing_position = _Prop(readonly=True)
    is_audio_clip = _Prop(readonly=True, observable=False)
    is_midi_clip = _Prop(readonly=True, observable=False)
    warping = _Prop(coerce=_bool)
    looping = _Prop(coerce=_bool)
    start_marker = _Prop(readonly=True)
    end_marker = _Prop(coerce=_marker)
    file_path = _Prop(readonly=True, observable=False)

    def __init__(self, name, beats=0.0, file=None):
        super().__init__()
        self._v.update(
            name=name,
            is_recording=False,
            is_playing=False,
            playing_position=0.0,
            is_audio_clip=True,
            is_midi_clip=False,
            warping=True,
            looping=False,
            start_marker=0.0,
            end_marker=float(beats),
            file_path=file or f"/takes/take {next(_files):04d}.wav",
        )
        self._loop_end = float(beats)
        self._start = 0.0
        self._end = float(beats)

    @property
    def loop_start(self):
        """Where a clip that does not loop begins: the next fire goes there."""
        return self._start

    @loop_start.setter
    def loop_start(self, value):
        value = _float(value)
        if not 0.0 <= value < self._end:
            raise RuntimeError("Invalid value")
        self._start = value

    @property
    def loop_end(self):
        """The loop's end of a looped clip, else the clip's end: what a copy
        ends at. The end marker does not move it (Live 12.4.16, measured)."""
        return self._loop_end if self._v["looping"] else self._end

    @loop_end.setter
    def loop_end(self, value):
        value = _marker(self, value)
        if self._v["looping"]:
            self._loop_end = value
        else:
            self._end = value

    def _sim_run(self, beats, tempo):
        """The transport ran on by ``beats``; whether the clip goes on."""
        if self._v["warping"]:
            self._sim_set("playing_position", self._v["playing_position"] + beats)
            return True
        place = self._v["playing_position"] + beats * 60.0 / tempo
        self._sim_set("playing_position", min(place, self._end))
        return place < self._end

    def _sim_recorded(self):
        """The recording ended: a loop of its whole beats."""
        beats = self._v["playing_position"]
        self._sim_set("end_marker", beats)
        self._end = beats
        self._loop_end = max(1.0, float(math.floor(beats)))
        self._sim_set("looping", True)


# Live has one Clip class for both views; the package exports the arrangement
# view's under that name, so only the name is set here.
_SessionClipClass.__name__ = _SessionClipClass.__qualname__ = "Clip"
_SessionClipClass.__module__ = Clip.__name__


class _ClipSlotClass(_LiveObject):
    _listened = ("has_clip", "is_triggered")

    def __init__(self, track, index):
        super().__init__()
        self._track = track
        self._index = index
        self._clip = None

    @property
    def clip(self):
        return self._clip

    @property
    def has_clip(self):
        return self._clip is not None

    @property
    def is_playing(self):
        return self.has_clip and self._clip._v["is_playing"]

    @property
    def is_recording(self):
        return self.has_clip and self._clip._v["is_recording"]

    @property
    def is_triggered(self):
        return self._track._v["fired_slot_index"] == self._index

    def fire(self, record_length=None, launch_quantization=None, force_legato=False):
        _guard()
        song = self._track._song
        if launch_quantization is None:
            launch_quantization = song.clip_trigger_quantization
        grid = _GRID[quantization(song, launch_quantization)]
        _bool(self, force_legato)
        # A launch while Live stands starts the transport, at once.
        if not song._v["is_playing"]:
            song._sim_set("is_playing", True)
            grid = 0
        self._track._sim_launch(self._index, grid)

    def stop(self):
        _guard()
        if self._track._v["playing_slot_index"] == self._index:
            self._track.stop_all_clips()

    def delete_clip(self):
        _guard()
        if self._clip is None:
            raise RuntimeError("ClipSlot has no clip")
        if self._track._v["playing_slot_index"] == self._index:
            self._track._sim_end(STOPPED)
        clip, self._clip = self._clip, None
        clip._sim_delete()
        self._fire("has_clip")

    def create_audio_clip(self, path):
        _guard()
        path = _str(self, path)
        if self._clip is not None:
            raise RuntimeError("Clip slot already has a clip")
        if not os.path.isabs(path):
            raise RuntimeError(f"The path must be absolute: {path}")
        try:
            seconds = _sound_seconds(path)
        except (OSError, ValueError, struct.error):
            raise RuntimeError("Could not load the audio file") from None
        with open(f"{path}.asd", "wb") as analysis:
            analysis.write(b"SimLive")
        name = os.path.splitext(os.path.basename(path))[0]
        clip = self._sim_fill(name, seconds, path)
        clip._sim_set("warping", False)
        return clip

    def _sim_fill(self, name, beats=0.0, file=None):
        self._clip = _SessionClipClass(name, beats, file)
        self._fire("has_clip")
        return self._clip

    def _sim_children(self):
        return [self._clip] if self._clip is not None else []


_export(_clip_slot_module, _ClipSlotClass, "ClipSlot")


class SessionTrack:
    """A track's Session part (a base of SimLive's ``Track``)."""

    def _sim_slots(self, count):
        self._clip_slots = [_ClipSlotClass(self, i) for i in range(count)]
        # The launch (a slot's index) or the stop (``STOPPED``) that waits
        # for its grid line, and that line.
        self._waiting = None
        self._v.update(playing_slot_index=STOPPED, fired_slot_index=NONE)

    @property
    def clip_slots(self):
        return _Vector(self._clip_slots)

    def stop_all_clips(self, Quantized=True):  # noqa: N803 - Live's own keyword
        _guard()
        grid = _GRID[self._song.clip_trigger_quantization] if Quantized else 0
        if not self._song._v["is_playing"]:
            grid = 0
        self._sim_launch(STOPPED, grid)

    def duplicate_clip_to_arrangement(self, clip, destination_time):
        _guard()
        if not isinstance(clip, (_SessionClipClass, Clip.Clip)):
            raise TypeError(_SIGNATURE_ERROR)
        start = _float(destination_time)
        if isinstance(clip, Clip.Clip):
            beats = clip.end_time - clip.start_time
        else:
            beats = clip.loop_end - clip.start_marker
        copy = Clip.Clip(clip.name, start, start + beats, file=clip.file_path)
        self._sim_overwrite(start, start + beats)
        self._sim_lay(copy)
        return copy

    def _sim_lay(self, clip):
        self._arrangement_clips.append(clip)
        self._arrangement_clips.sort(key=lambda c: c._v["start_time"])
        self._fire("arrangement_clips")

    def _sim_overwrite(self, start, end):
        """What lies from ``start`` to ``end`` goes: a clip inside is deleted,
        one that reaches in is shortened, one around it is split."""
        for clip in list(self._arrangement_clips):
            left, right = clip._v["start_time"], clip._v["end_time"]
            if right <= start or left >= end:
                continue
            if left < start and right > end:
                rest = Clip.Clip(clip.name, end, right, file=clip._v["file_path"])
                self._arrangement_clips.append(rest)
            if left < start:
                clip._sim_set("end_time", start)
            elif right > end:
                clip._sim_set("start_time", end)
            else:
                self._arrangement_clips.remove(clip)
                clip._sim_delete()

    def _sim_running(self):
        """The clip of the slot that plays, records, or would at the next start."""
        index = self._v["playing_slot_index"]
        return self._clip_slots[index]._clip if index >= 0 else None

    def _sim_launch(self, index, grid):
        time = self._song._v["current_song_time"]
        line = _next_line(time, grid) if grid else time
        if line > time:
            self._waiting = (index, line)
            self._sim_set("fired_slot_index", index)
        else:
            self._sim_begin(index, 0.0)

    def _sim_begin(self, index, position):
        """The launch or stop happens: ``position`` beats after its line."""
        self._waiting = None
        self._sim_set("fired_slot_index", NONE)
        slot = self._clip_slots[index] if index >= 0 else None
        records = slot is not None and not slot.has_clip and self._v["arm"]
        # An empty slot that cannot record is a stop button.
        self._sim_end(STOPPED if slot is None or not (slot.has_clip or records) else index)
        clip = slot._sim_fill("") if records else slot._clip if slot is not None else None
        if clip is None:
            return
        clip._sim_set("playing_position", clip.loop_start + position)
        clip._sim_set("is_recording", records)
        clip._v["is_playing"] = True
        self._song._sim_set("back_to_arranger", True)

    def _sim_end(self, index):
        """What runs ends; the track's slot is ``index`` then."""
        clip = self._sim_running()
        if clip is not None:
            if clip._v["is_recording"]:
                clip._sim_recorded()
            clip._sim_set("is_recording", False)
            clip._v["is_playing"] = False
        self._sim_set("playing_slot_index", index)

    def _sim_transport(self, playing):
        """A stop ends a recording but leaves its slot the track's: the clip
        plays from its beginning at the next start."""
        clip = self._sim_running()
        if clip is None:
            return
        if clip._v["is_recording"]:
            clip._sim_recorded()
        clip._sim_set("is_recording", False)
        clip._v["is_playing"] = playing
        if playing:
            clip._sim_set("playing_position", clip.loop_start)

    def _sim_advance(self, beats):
        clip = self._sim_running()
        if clip is not None and clip._v["is_playing"]:
            goes_on = clip._sim_run(beats, self._song._v["tempo"])
            if not goes_on:
                self._sim_end(STOPPED)
        if self._waiting is not None:
            index, line = self._waiting
            late = self._song._v["current_song_time"] - line
            if late >= 0:
                self._sim_begin(index, late)
