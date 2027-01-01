"""The placing of the vocal takes (#299) on SimLive: whole runs through the
script's own commands (``FohMixer.lom.ops``) with faults put between them,
and the command itself against ``sim/host.py``. Names are invented."""

import base64
import contextlib
import io
import json
import os
import queue
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import threading
import types
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
HOST = os.path.join(REPO, "sim", "host.py")
for _dir in (HERE, os.path.join(REPO, "live-script"), os.path.join(REPO, "sim")):
    if _dir not in sys.path:
        sys.path.insert(0, _dir)

import Live  # noqa: E402
import place_takes  # noqa: E402
import site_builder  # noqa: E402
from FohMixer.lom import ops  # noqa: E402
from FohMixer.lom.errors import FohError  # noqa: E402
from FohMixer.lom.registry import Registry  # noqa: E402
from locks_server import serving  # noqa: E402
from probe import ProbeError  # noqa: E402
from takes_live import Refused, Script, file_made  # noqa: E402
from takes_log import End, Follower  # noqa: E402
from takes_sung import Loudness  # noqa: E402

READY_S = 20.0
STOP_S = 10.0
NO_Q = Live.Song.Quantization.q_no_q
PAIRS = [("Vox 1", "Vox 1 REC take"), ("Vox 2", "Vox 2 REC take")]
COPY = "duplicate_clip_to_arrangement"
# 27.12.2026, 10:00 UTC.
TEN = 1_798_365_600_000


def heard(minute, levels):
    """The hub's line of a minute in which the vocal track ``n`` read
    ``levels[n]`` LUFS all the time."""
    points = [
        {
            "i": "band",
            "t": f"live_set tracks {n}",
            "v": base64.b64encode(struct.pack("<60h", *[level * 10] * 60)).decode(),
        }
        for n, level in levels.items()
    ]
    return json.dumps({"m": minute, "p": points}) + "\n"


class Conn:
    """``probe.Connection``'s send and receive, with the script's commands run
    here. ``on[name]`` is called before the command ``name`` (``set_prop``:
    also ``set_prop <prop>``); it may change the set or raise."""

    def __init__(self, song):
        self._song = song
        self._registry = Registry()
        self._results = []
        self.on = {}
        self.names = []

    def send(self, message):
        slots = [self._run(command) for command in message["commands"]]
        # As over the wire: a heartbeat may come between.
        self._results += [{"event": "heartbeat"}] + [
            json.loads(json.dumps({"event": "result", "uuid": message["uuid"], "data": slots}))
        ]

    def receive(self, _timeout):
        return self._results.pop(0) if self._results else None

    def _run(self, command):
        name = command["name"]
        words = [name]
        if name in ("set_prop", "get_prop"):
            words.append(f"{name} {command['args']['prop']}")
        self.names.append(words[-1])
        try:
            for word in words:
                if word in self.on:
                    self.on[word]()
            context = ops.Context(self._song, None, self._registry, None, None)
            return {"ok": True, "data": ops.execute(command, context)}
        except FohError as e:
            return {"ok": False, "error": str(e), "errorType": e.error_type}
        except RuntimeError as e:
            return {"ok": False, "error": str(e), "errorType": "RuntimeError"}

    def writes(self):
        return [n for n in self.names if not n.startswith("get_prop")]


class FileAge(unittest.TestCase):
    def test_a_recordings_file_is_as_old_as_the_earlier_of_its_two_times(self):
        # 27.12.: the last write stood at the recording's beginning. 31.12.:
        # at its end, 13 minutes after the file was made. A copy is made
        # later than it was written.
        for born, written in ((100.0, 100.0), (100.0, 900.0), (900.0, 100.0)):
            stat = types.SimpleNamespace(st_birthtime=born, st_mtime=written)
            with mock.patch("takes_live.os.stat", return_value=stat):
                self.assertEqual(file_made("take.wav"), 100.0, (born, written))
        old = types.SimpleNamespace(st_mtime=7.0)
        with mock.patch("takes_live.os.stat", return_value=old):
            self.assertEqual(file_made("take.wav"), 7.0, "no time of birth is told")
        old = types.SimpleNamespace(st_mtime=7.0, st_ctime=3.0)
        with mock.patch("takes_live.os") as fake:
            fake.stat.return_value, fake.name = old, "nt"
            self.assertEqual(file_made("take.wav"), 3.0, "Windows before Python 3.12")
        self.assertIsNone(file_made(None))
        self.assertIsNone(file_made("no such file.wav"))


class Placing(unittest.TestCase):
    """Two pairs; takes are recorded by SimLive as Live records them."""

    def setUp(self):
        tracks = [{"name": name} for pair in PAIRS for name in pair]
        for track in tracks:
            track["arm"] = track["name"].endswith("take")
        spec = {"name": "Takes Site", "scenes": 6, "tracks": tracks}
        self.song = site_builder.build_from_spec(spec)
        self.vocal, self.helper, self.vocal_2, self.helper_2 = self.song.tracks
        self.ends = {}
        self.lines = []
        self.conn = Conn(self.song)
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = folder.name
        self.files = 0

    def file(self, made, track="take"):
        """A recording on the disk, its file made at ``made`` and named after
        its track, as Live does."""
        self.files += 1
        path = os.path.join(self.folder, f"{track} {self.files:04}.wav")
        with open(path, "wb"):
            pass
        os.utime(path, (made, made))
        return path

    def record(self, slot, start, beats, helper=None, jump=None, sure=True):
        """A take of ``beats`` at ``start``, named and closed as by the hub."""
        helper = helper or self.helper
        self.song.current_song_time = start
        self.song.start_playing()
        helper.clip_slots[slot].fire(launch_quantization=NO_Q, force_legato=False)
        self.song._sim_play(beats)
        self.song.stop_playing()
        helper.stop_all_clips(False)
        clip = helper.clip_slots[slot].clip
        clip.name = f"001 One @{start}" + ("" if sure else " unsure")
        # Each one later than the one before it.
        clip._v["file_path"] = self.file(1000.0 + self.files, helper.name)
        self.ends[(helper.name, slot, "001 One", start)] = End(jump, beats, None)
        return clip

    def lay(self, start, end, name="old", made=1.0):
        clip = Live.Clip.Clip(name, start, end, file=self.file(made))
        self.vocal._sim_lay(clip)
        return clip

    def run_it(self, write=True, pairs=None, replace=False, **more):
        self.lines = []
        script = Script(self.conn, 0.1)
        return place_takes.place(
            script, pairs or PAIRS, self.ends, write, self.lines.append, replace, **more
        )

    def loop(self, *levels):
        """Rounds of a loop on both helpers, each a minute long: what the two
        vocal tracks read in each (None: no meter). Gives the history of it."""
        with open(os.path.join(self.folder, "lufs-2026-12-27.jsonl"), "w", encoding="utf-8") as f:
            for i, (first, second) in enumerate(levels):
                for helper in (self.helper, self.helper_2):
                    self.record(i, 100.0, 16.5, helper)
                    key = (helper.name, i, "001 One", 100.0)
                    ran = (TEN + i * 60_000, TEN + i * 60_000 + 50_000)
                    self.ends[key] = self.ends[key]._replace(ran=ran, vocals=(0, 2))
                    os.utime(helper.clip_slots[i].clip.file_path, (ran[0] / 1000 - 60,) * 2)
                read = {0: first, 2: second}
                f.write(heard(ran[0], {n: v for n, v in read.items() if v is not None}))
        return Loudness(self.folder, "band", Follower())

    def spans(self, track=None):
        return [(c.start_time, c.end_time) for c in (track or self.vocal).arrangement_clips]

    def filled(self, helper=None):
        return [i for i, s in enumerate((helper or self.helper).clip_slots) if s.has_clip]

    def said(self):
        return "\n".join(self.lines)

    # --- the cases ---

    def test_the_takes_go_to_their_place_and_their_slots_are_emptied(self):
        self.record(0, 100.6869, 16.3125)
        self.record(1, 200.25, 8.5)
        self.record(0, 100.6869, 16.3125, self.helper_2)
        self.lay(0.0, 50.0)
        self.assertEqual(self.run_it(), place_takes.DONE, self.said())
        self.assertEqual(
            self.spans(), [(0.0, 50.0), (100.6869, 100.6869 + 16.3125), (200.25, 208.75)]
        )
        self.assertEqual(self.spans(self.vocal_2), [(100.6869, 100.6869 + 16.3125)])
        self.assertEqual(self.filled() + self.filled(self.helper_2), [])
        self.assertIn("placed 3, already there 0, left 0", self.said())
        self.assertFalse(self.song.is_playing)
        self.assertEqual(self.run_it(), place_takes.DONE, "nothing is left to do")

    def test_a_silent_round_of_a_loop_never_replaces_the_sung_one(self):
        loudness = self.loop((-25, -53), (-50, -30), (-51, -52))
        files = [s.clip.file_path for s in self.helper.clip_slots if s.has_clip]
        got = self.run_it(replace=True, loudness=loudness)
        self.assertEqual(got, place_takes.LEFT, self.said())
        self.assertIn("placed 2, already there 0, left 4, pairs left 0\n", self.said())
        self.assertIn("nobody sang in it, -50.0 LUFS at most", self.said())
        self.assertEqual([c.file_path for c in self.vocal.arrangement_clips], files[:1])
        self.assertEqual((self.filled(), self.filled(self.helper_2)), ([1, 2], [0, 2]))
        self.assertEqual([c.name for c in self.vocal_2.arrangement_clips], ["001 One @100.0"])

    def test_the_silent_rounds_slots_are_emptied_when_asked(self):
        loudness = self.loop((-25, -53), (-50, -30), (-51, -52))
        files = [s.clip.file_path for s in self.helper.clip_slots if s.has_clip]
        asked = {"replace": True, "loudness": loudness, "empty_silent": True}
        self.assertEqual(self.run_it(write=False, **asked), place_takes.DONE, self.said())
        self.assertIn("NOBODY SANG: 'Vox 1 REC take' slot 2 '001 One @100.0'", self.said())
        self.assertEqual(self.conn.writes(), [])
        self.assertEqual(self.run_it(**asked), place_takes.DONE, self.said())
        self.assertIn(
            "placed 2, already there 0, left 0, pairs left 0, emptied as silent 4", self.said()
        )
        self.assertIn(f"its file stays: {files[1]!r}", self.said())
        self.assertEqual(self.filled() + self.filled(self.helper_2), [])
        self.assertEqual([c.file_path for c in self.vocal.arrangement_clips], files[:1])
        self.assertTrue(all(os.path.exists(f) for f in files))

    def test_a_silent_take_that_changed_since_the_plan_stays(self):
        loudness = self.loop((-50, -50))
        clip = self.helper.clip_slots[0].clip
        self.conn.on["delete_clip"] = lambda: setattr(clip, "name", "mine")
        # The second pair's first: its delete renames nothing of its own.
        pairs = PAIRS[::-1]
        got = self.run_it(pairs=pairs, loudness=loudness, empty_silent=True)
        self.assertEqual(got, place_takes.LEFT, self.said())
        self.assertIn("refused: its name or file changed since the plan", self.said())
        self.assertEqual((self.filled(), self.filled(self.helper_2)), ([0], []))

    def test_a_silent_takes_slot_that_does_not_empty_ends_the_run(self):
        loudness = self.loop((-50, -50))
        with mock.patch.object(Script, "empty", return_value=False):
            got = self.run_it(loudness=loudness, empty_silent=True)
        self.assertEqual(got, place_takes.ENDED, self.said())
        self.assertIn("nobody sang in it, but its slot did not empty", self.said())
        self.assertIn("not tried", self.said())

    def test_without_a_history_a_take_is_placed_and_it_says_so(self):
        self.record(0, 100.0, 16.5)
        empty = Loudness(self.folder, "band", Follower())
        got = self.run_it(loudness=empty, empty_silent=True)
        self.assertEqual(got, place_takes.DONE, self.said())
        self.assertIn("    whether anybody sang in it is not known", self.lines)
        self.assertIn("placed 1, already there 0, left 0", self.said())

    def test_a_take_not_known_to_be_sung_goes_over_no_other_unless_asked(self):
        loudness = self.loop((-25, -30), (None, -31))
        files = [s.clip.file_path for s in self.helper.clip_slots if s.has_clip]
        got = self.run_it(write=False, replace=True, loudness=loudness)
        self.assertEqual(got, place_takes.LEFT, self.said())
        got = self.run_it(replace=True, loudness=loudness)
        self.assertEqual(got, place_takes.LEFT, self.said())
        self.assertIn("whether anybody sang in this take is not known", self.said())
        self.assertIn("placed 3, already there 0, left 1", self.said())
        self.assertEqual([c.file_path for c in self.vocal.arrangement_clips], files[:1])
        self.assertEqual((self.filled(), self.filled(self.helper_2)), ([1], []))
        # Nor over a clip laid before.
        self.assertEqual(self.run_it(replace=True, loudness=loudness), place_takes.LEFT)
        self.assertEqual(self.filled(), [1])
        got = self.run_it(replace=True, loudness=loudness, unheard=True)
        self.assertEqual(got, place_takes.DONE, self.said())
        self.assertEqual([c.file_path for c in self.vocal.arrangement_clips], files[1:])

    def test_a_dry_run_writes_nothing_and_shows_the_plan(self):
        self.record(0, 100.0, 16.5)
        self.assertEqual(self.run_it(write=False), place_takes.DONE)
        self.assertEqual(self.conn.writes(), [])
        self.assertIn(
            "PLACE: 'Vox 1 REC take' slot 1 '001 One @100.0': 100.000 to 116.500", self.said()
        )
        self.assertIn("Nothing was changed", self.said())
        self.record(1, 300.0, 4.5, sure=False)
        self.assertEqual(self.run_it(write=False), place_takes.LEFT)

    def test_an_unsure_take_stays_and_is_named(self):
        self.record(0, 100.0, 16.5, sure=False)
        self.record(1, 200.0, 8.5)
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(200.0, 208.5)], [0]))
        self.assertIn("LEFT: 'Vox 1 REC take' slot 1 '001 One @100.0 unsure'", self.said())

    def test_a_jumps_tail_does_not_reach_the_arrangement(self):
        self.record(0, 100.0, 16.5, jump=112.25)
        self.assertEqual(self.run_it(), place_takes.DONE, self.said())
        self.assertEqual(self.spans(), [(100.0, 112.25)])
        self.assertIn("cut at the jump", self.said())

    def test_what_lies_there_stays_as_it_is(self):
        self.record(0, 100.0, 16.5)
        self.lay(110.0, 130.0)
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(110.0, 130.0)], [0]))
        self.assertEqual(self.conn.writes(), [])
        self.assertIn("'old' lies there", self.said())

    def test_the_length_without_the_loop_decides(self):
        # The markers said less while it looped: SimLive's stand-in for a Live
        # whose end marker of a looped take is the loop's.
        clip = self.record(0, 100.0, 16.5)
        self.lay(116.2, 130.0)
        clip._v["end_marker"] = clip._end = 16.0
        real = clip._sim_set

        def unloop(name, value):
            if name == "looping" and value is False:
                clip._v["end_marker"] = clip._end = 16.5
            real(name, value)

        object.__setattr__(clip, "_sim_set", unloop)
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(116.2, 130.0)], [0]))

    def test_the_clips_end_decides_and_not_its_marker_once_the_loop_is_off(self):
        # The marker says 16.5 all along, the clip ends at 16.8: 0.2 beats
        # into the next one.
        clip = self.record(0, 100.0, 16.5)
        self.lay(116.6, 130.0)
        real = clip._sim_set

        def unloop(name, value):
            if name == "looping" and value is False:
                clip._end = 16.8
            real(name, value)

        object.__setattr__(clip, "_sim_set", unloop)
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(116.6, 130.0)], [0]))
        self.assertNotIn(COPY, self.conn.names)

    def twice(self):
        """A song's rehearsal (100.3 to 116.8), then the event (100.1 to
        110.6)."""
        self.record(0, 100.3, 16.5)
        self.record(1, 100.1, 10.5)

    def test_a_later_take_replaces_an_earlier_one_where_it_ran(self):
        self.twice()
        files = [self.helper.clip_slots[i].clip.file_path for i in (0, 1)]
        self.assertEqual(self.run_it(replace=True), place_takes.DONE, self.said())
        self.assertEqual((self.spans(), self.filled()), ([(100.1, 110.6), (110.6, 116.8)], []))
        lie = [c.file_path for c in self.vocal.arrangement_clips]
        self.assertEqual(lie, [files[1], files[0]])

    def test_without_replace_old_two_takes_of_a_song_stay(self):
        self.twice()
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([], [0, 1]))

    def test_an_earlier_take_never_goes_over_a_later_one_that_lies_there(self):
        self.twice()
        waits = self.helper.clip_slots[0].clip
        waits.name = "001 One @100.3 unsure"
        self.assertEqual(self.run_it(replace=True), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(100.1, 110.6)], [0]))
        waits.name = "001 One @100.3"
        self.assertEqual(self.run_it(replace=True), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(100.1, 110.6)], [0]))
        self.assertIn("a later recording", self.said())

    def test_a_later_take_laid_by_hand_is_not_replaced_whatever_its_name(self):
        for name in ("001 One @100.1 unsure", "001 One @100.1", "by hand"):
            with self.subTest(name=name):
                self.setUp()
                self.record(0, 100.3, 16.5)
                self.lay(100.1, 110.6, name, made=5000.0)
                self.assertEqual(self.run_it(replace=True), place_takes.LEFT)
                self.assertEqual((self.spans(), self.filled()), ([(100.1, 110.6)], [0]))
                self.assertIn("a later recording", self.said())

    def test_a_clip_of_unknown_age_is_not_replaced(self):
        self.record(0, 100.3, 16.5)
        os.remove(self.lay(100.1, 110.6).file_path)
        self.assertEqual(self.run_it(replace=True), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(100.1, 110.6)], [0]))
        self.assertIn("cannot be told", self.said())

    def test_takes_of_one_start_go_over_each_other_as_they_were_recorded(self):
        # Last week's copy of the same song and start lies there too.
        self.lay(100.1, 120.1, "001 One @100.1", made=2.0)
        for slot, beats in enumerate((16.5, 12.5, 10.25)):
            self.record(slot, 100.1, beats)
        self.assertEqual(self.run_it(replace=True), place_takes.DONE, self.said())
        self.assertEqual(self.filled(), [])
        self.assertEqual(
            [round(start, 3) for start, _ in self.spans()], [100.1, 110.35, 112.6, 116.6]
        )

    def test_while_live_plays_nothing_is_done(self):
        self.record(0, 100.0, 16.5)
        self.song.start_playing()
        self.assertEqual(self.run_it(), place_takes.NOTHING)
        self.assertEqual(self.conn.names, ["get_prop is_playing"])
        self.assertIn("Live plays", self.said())

    def test_a_start_of_live_ends_the_run(self):
        self.record(0, 100.0, 16.5)
        self.record(1, 200.0, 8.5)
        self.conn.on["delete_clip"] = self.song.start_playing
        self.assertEqual(self.run_it(), place_takes.ENDED)
        self.assertEqual((self.spans(), self.filled()), ([(100.0, 116.5)], [1]))
        self.assertIn("STOPPED at 'Vox 1 REC take' slot 2", self.said())
        self.assertIn("Live plays", self.said())

    def test_a_read_back_that_differs_ends_the_run_with_the_slot_full(self):
        self.record(0, 100.0, 16.5)
        self.record(1, 200.0, 8.5)
        self.record(2, 300.0, 8.5)
        real = self.vocal._sim_lay

        def shifted(clip):
            clip._v["start_time"] += 0.001
            real(clip)

        object.__setattr__(self.vocal, "_sim_lay", shifted)
        self.assertEqual(self.run_it(), place_takes.ENDED)
        self.assertEqual(self.filled(), [0, 1, 2])
        self.assertEqual(len(self.spans()), 1, "the first one ended it")
        self.assertNotIn("delete_clip", self.conn.names)
        self.assertIn("STOPPED at 'Vox 1 REC take' slot 1", self.said())
        self.assertIn("the read-back differs", self.said())
        self.assertIn("left 3", self.said())
        self.assertRegex(self.said(), r"LEFT: 'Vox 1 REC take' slot 3 .*: not tried")

    def test_a_clip_that_comes_after_the_plan_is_seen(self):
        self.record(0, 100.0, 16.5)
        self.conn.on["set_prop looping"] = lambda: self.lay(105.0, 106.0, "new")
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(105.0, 106.0)], [0]))

    def test_a_run_cut_after_the_copy_goes_on_without_a_second_one(self):
        self.record(0, 100.0, 16.5, jump=112.25)
        self.record(1, 200.0, 8.5)

        def gone():
            raise ProbeError("the script closed the connection")

        self.conn.on["delete_clip"] = gone
        self.assertEqual(self.run_it(), place_takes.ENDED)
        self.assertEqual((self.spans(), self.filled()), ([(100.0, 112.25)], [0, 1]))
        self.conn.on.clear()
        self.assertEqual(self.run_it(), place_takes.DONE, self.said())
        self.assertEqual((self.spans(), self.filled()), ([(100.0, 112.25), (200.0, 208.5)], []))
        self.assertIn("placed 1, already there 1, left 0", self.said())

    def test_a_run_cut_before_or_in_the_copy_starts_again(self):
        for word in ("set_prop looping", "set_prop loop_end", COPY):
            with self.subTest(word=word):
                self.setUp()
                self.record(0, 100.0, 16.5, jump=112.25)

                def gone():
                    raise KeyboardInterrupt

                self.conn.on[word] = gone
                self.assertEqual(self.run_it(), place_takes.ENDED)
                self.conn.on.clear()
                self.assertEqual(self.run_it(), place_takes.DONE, self.said())
                self.assertEqual((self.spans(), self.filled()), ([(100.0, 112.25)], []))

    def test_a_copy_live_refuses_leaves_the_take_and_goes_on(self):
        self.record(0, 100.0, 16.5)
        self.record(1, 200.0, 8.5)
        refusals = [RuntimeError("Track is frozen")]

        def refuse():
            if refusals:
                raise refusals.pop()

        self.conn.on[COPY] = refuse
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(200.0, 208.5)], [0]))
        self.assertIn("Track is frozen", self.said())

    def test_a_slot_that_holds_another_clip_now_is_not_emptied(self):
        self.record(0, 100.0, 16.5)
        slot = self.helper.clip_slots[0]

        def swap():
            if self.spans() and slot.clip.name:
                slot._sim_fill("")

        self.conn.on["get_prop clip"] = swap
        self.assertEqual(self.run_it(), place_takes.ENDED)
        self.assertEqual(self.filled(), [0])
        self.assertIn("another clip", self.said())

    def of(self, clip, *singers):
        """The hub's log says that the take ``clip`` is of ``singers``."""
        key = next(k for k in self.ends if self.clip_of(k) is clip)
        self.ends[key] = self.ends[key]._replace(singers=singers)

    def clip_of(self, key):
        return next(t for t in self.song.tracks if t.name == key[0]).clip_slots[key[1]].clip

    def test_singers_that_changed_microphones_get_their_own_takes(self):
        first = self.record(0, 100.0, 16.5)
        second = self.record(0, 100.0, 16.25, self.helper_2)
        third = self.record(1, 200.0, 8.5)
        self.of(first, "Vox 2")
        self.of(second, "Vox 1")
        files = [clip.file_path for clip in (first, second, third)]
        self.assertEqual(self.run_it(), place_takes.DONE, self.said())
        self.assertEqual(self.spans(), [(100.0, 116.25), (200.0, 208.5)])
        self.assertEqual(self.spans(self.vocal_2), [(100.0, 116.5)])
        self.assertEqual([c.file_path for c in self.vocal.arrangement_clips], files[1:])
        self.assertEqual(self.filled() + self.filled(self.helper_2), [])

    def test_of_a_singers_takes_on_two_helpers_the_later_one_stays(self):
        # The second helper's file was made before the first's and waited:
        # nobody had its microphone in the sound check.
        check = self.record(0, 100.0, 16.5)
        event = self.record(0, 100.0, 16.5, self.helper_2)
        self.of(event, "Vox 1")
        os.utime(event.file_path, (1.0, 1.0))
        for key, ran in zip(list(self.ends), (TEN, TEN + 3_600_000), strict=True):
            self.ends[key] = self.ends[key]._replace(ran=(ran, ran + 9_000))
        files = [check.file_path, event.file_path]
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertIn("it overlaps the take in 'Vox 2 REC take' slot 1", self.said())
        self.assertEqual(self.run_it(replace=True), place_takes.DONE, self.said())
        self.assertEqual([c.file_path for c in self.vocal.arrangement_clips], files[1:])

    def test_the_events_take_goes_over_the_rehearsals_of_the_same_slot(self):
        # The same slot, song and start: the log keeps the later one only.
        key = ("Vox 1 REC take", 0, "001 One", 100.0)
        self.record(0, 100.0, 16.5)
        self.ends[key] = self.ends[key]._replace(ran=(TEN, TEN + 9_000))
        self.assertEqual(self.run_it(), place_takes.DONE, self.said())
        self.record(0, 100.0, 12.5)
        later = TEN + 3_600_000
        self.ends[key] = self.ends[key]._replace(ran=(later, later + 9_000))
        self.assertEqual(self.run_it(replace=True), place_takes.DONE, self.said())
        self.assertEqual((self.spans(), self.filled()), ([(100.0, 112.5), (112.5, 116.5)], []))

    def test_a_rehearsals_clip_gives_way_to_every_take_of_the_event(self):
        # Sung with another microphone first, then again in the rehearsal's
        # slot: for the clip the log has the time of that second take.
        def sung(beats, ran, helper):
            take = self.record(0, 100.0, beats, helper)
            self.of(take, "Vox 1")
            key = (helper.name, 0, "001 One", 100.0)
            self.ends[key] = self.ends[key]._replace(ran=(ran, ran + 9_000))

        sung(16.5, TEN, self.helper)
        self.assertEqual(self.run_it(), place_takes.DONE, self.said())
        sung(14.5, TEN + 3_600_000, self.helper_2)
        sung(12.5, TEN + 3_660_000, self.helper)
        self.assertEqual(self.run_it(replace=True), place_takes.DONE, self.said())
        placed = [(100.0, 112.5), (112.5, 114.5), (114.5, 116.5)]
        self.assertEqual((self.spans(), self.filled(self.helper_2)), (placed, []))

    def test_a_take_of_two_open_vocal_tracks_stays_unless_nobody_sang(self):
        take = self.record(0, 100.0, 16.5)
        self.of(take, "Vox 1", "Vox 2")
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertIn("'Vox 1' and 'Vox 2' had its microphone and were open", self.said())
        self.assertEqual((self.spans(), self.filled()), ([], [0]))
        loudness = self.loop((-50, -50))
        self.of(self.helper.clip_slots[0].clip, "Vox 1", "Vox 2")
        asked = {"loudness": loudness, "empty_silent": True}
        self.assertEqual(self.run_it(**asked), place_takes.DONE, self.said())
        self.assertEqual((self.spans(), self.filled()), ([], []))

    def test_a_take_of_a_vocal_track_that_is_in_no_pair_stays(self):
        self.of(self.record(0, 100.0, 16.5), "Vox 7")
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertIn("it has no vocal track 'Vox 7'", self.said())
        self.assertEqual((self.spans(), self.filled()), ([], [0]))

    def test_a_missing_track_is_named_and_the_other_pairs_go_on(self):
        self.record(0, 100.0, 16.5)
        self.record(0, 100.0, 16.5, self.helper_2)
        pairs = [("Vox 9", "Vox 2 REC take"), ("Vox 1", "Vox 1 REC take")]
        self.assertEqual(self.run_it(pairs=pairs), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(100.0, 116.5)], []))
        self.assertIn("the set has 0 tracks named 'Vox 9'", self.said())
        self.assertIn(
            "LEFT: 'Vox 2 REC take' slot 1 '001 One @100.0': it has no vocal", self.said()
        )
        self.vocal_2._sim_set("name", "Vox 1")
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertIn("the set has 2 tracks named 'Vox 1'", self.said())

    def test_live_started_before_the_copy_gets_no_copy(self):
        self.record(0, 100.0, 16.5, jump=112.25)
        for word in ("set_prop looping", "set_prop loop_end"):
            with self.subTest(word=word):
                self.song.stop_playing()
                self.conn.names.clear()
                self.conn.on = {word: self.song.start_playing}
                self.assertEqual(self.run_it(), place_takes.ENDED)
                self.assertNotIn(COPY, self.conn.names)
                self.assertEqual((self.spans(), self.filled()), ([], [0]))
                self.assertIn("Live plays", self.said())

    def test_live_started_after_the_copy_keeps_the_slot(self):
        self.record(0, 100.0, 16.5)

        def play():
            if self.spans():
                self.song.start_playing()

        self.conn.on["get_prop arrangement_clips"] = play
        self.assertEqual(self.run_it(), place_takes.ENDED)
        self.assertNotIn("delete_clip", self.conn.names)
        self.assertEqual((self.spans(), self.filled()), ([(100.0, 116.5)], [0]))

    def test_a_foreign_clip_of_the_same_length_is_no_copy_of_it(self):
        self.record(0, 100.0, 16.5)
        self.lay(100.0, 116.5)
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertEqual(self.filled(), [0])

    def test_a_take_renamed_after_the_plan_stays(self):
        clip = self.record(0, 100.0, 16.5)
        self.record(1, 200.0, 8.5)
        real = place_takes.Run.write

        def write(run, pairs):
            clip.name = "001 One @300.0"
            real(run, pairs)

        with mock.patch.object(place_takes.Run, "write", write):
            self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(200.0, 208.5)], [0]))
        self.assertIn("changed since the plan", self.said())

    def test_a_loop_that_does_not_go_off_leaves_the_take(self):
        clip = self.record(0, 100.0, 16.5, jump=112.25)
        real = clip._sim_set

        def deaf(name, value):
            if name != "looping":
                real(name, value)

        object.__setattr__(clip, "_sim_set", deaf)
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([], [0]))
        self.assertIn("loop does not go off", self.said())

    def test_an_end_that_live_does_not_take_leaves_the_take(self):
        clip = self.record(0, 100.0, 16.5, jump=112.25)
        deaf = property(type(clip).loop_end.fget, lambda clip, value: None)
        with mock.patch.object(type(clip), "loop_end", deaf):
            self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([], [0]))
        self.assertIn("its end was set", self.said())

    def test_a_slot_that_does_not_empty_ends_the_run(self):
        self.record(0, 100.0, 16.5)
        slot = self.helper.clip_slots[0]
        object.__setattr__(slot, "delete_clip", lambda: None)
        self.assertEqual(self.run_it(), place_takes.ENDED)
        self.assertIn("its slot did not empty", self.said())

    def test_a_refused_copy_that_changed_the_track_ends_the_run(self):
        self.record(0, 100.0, 16.5)

        def half():
            self.lay(100.0, 101.0, "half")
            raise RuntimeError("no")

        self.conn.on[COPY] = half
        self.assertEqual(self.run_it(), place_takes.ENDED)
        self.assertEqual(self.filled(), [0])
        self.assertIn("but the vocal track changed", self.said())

    def test_a_take_that_may_end_at_its_old_loop_stays(self):
        clip = self.record(0, 100.0, 16.5)
        clip._v["end_marker"] = clip._end = 16.0
        self.ends = {key: end._replace(beats=15.5) for key, end in self.ends.items()}
        self.assertEqual(self.run_it(), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([], [0]))
        self.assertIn("ends on a whole beat", self.said())

    def test_whatever_breaks_is_said_and_ends_the_run(self):
        self.record(0, 100.0, 16.5)
        for error in (KeyboardInterrupt(), ValueError("odd")):
            for phase, method in (
                (place_takes.NOTHING, "tracks"),
                (place_takes.ENDED, "unloop"),
            ):
                with (
                    self.subTest(error=error, method=method),
                    mock.patch.object(Script, method, side_effect=error),
                ):
                    self.assertEqual(self.run_it(), phase)
                    self.assertIn(str(error) or "KeyboardInterrupt", self.said())
                    self.assertEqual((self.spans(), self.filled()), ([], [0]))

    def test_a_script_that_leaves_or_answers_short_did_nothing_known(self):
        for message, word in (
            ({"event": "disconnect"}, "closed the connection"),
            ({"event": "result", "uuid": "place1", "data": []}, "did not take"),
            ({"event": "error", "uuid": "place1", "data": "bad"}, "did not take"),
        ):
            with self.subTest(word=word):
                self.conn.send = lambda _message, message=message: self.conn._results.append(
                    message
                )
                self.assertEqual(self.run_it(), place_takes.NOTHING)
                self.assertIn(word, self.said())

    # --- with --replace-old ---

    def test_a_take_replaces_what_lies_in_its_range_and_no_more(self):
        self.record(0, 100.0, 16.5)
        self.lay(50.0, 90.0)
        self.lay(95.0, 101.0, "in")
        self.lay(102.0, 103.0, "inside")
        self.lay(110.0, 130.0, "out")
        lines = [
            "REPLACES 'in' 95.000 to 101.000: 95.000 to 100.000 stays",
            "REPLACES 'inside' 102.000 to 103.000: nothing stays",
            "REPLACES 'out' 110.000 to 130.000: 116.500 to 130.000 stays",
        ]
        before = self.spans()
        self.assertEqual(self.run_it(write=False, replace=True), place_takes.DONE)
        self.assertEqual((self.conn.writes(), self.spans()), ([], before))
        for line in lines:
            self.assertIn(line, self.said())
        self.assertEqual(self.run_it(replace=True), place_takes.DONE, self.said())
        self.assertEqual(
            self.spans(), [(50.0, 90.0), (95.0, 100.0), (100.0, 116.5), (116.5, 130.0)]
        )
        self.assertEqual(self.filled(), [])
        for line in lines:
            self.assertEqual(self.said().count(line), 2, "in the plan and when it is done")

    def test_a_clip_around_two_takes_keeps_its_three_parts(self):
        self.record(0, 100.0, 16.5)
        self.record(1, 200.0, 8.5)
        self.lay(0.0, 300.0)
        self.assertEqual(self.run_it(replace=True), place_takes.DONE, self.said())
        self.assertEqual(
            self.spans(),
            [(0.0, 100.0), (100.0, 116.5), (116.5, 200.0), (200.0, 208.5), (208.5, 300.0)],
        )

    def test_a_take_that_is_left_replaces_nothing(self):
        self.record(0, 100.0, 16.5, sure=False)
        self.record(1, 200.0, 8.5)
        self.record(2, 204.0, 8.5)
        for slot in (1, 2):
            os.utime(self.helper.clip_slots[slot].clip.file_path, (2000.0, 2000.0))
        self.lay(0.0, 300.0)
        self.assertEqual(self.run_it(replace=True), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(0.0, 300.0)], [0, 1, 2]))
        self.assertEqual(self.conn.writes(), [])

    def test_what_the_plan_did_not_name_is_not_replaced(self):
        # A looped take whose marker said less than it holds (the real Live
        # may do so): its last half beat reaches another clip.
        clip = self.record(0, 100.0, 16.5)
        self.lay(110.0, 111.0)
        self.lay(116.2, 130.0, "next")
        clip._v["end_marker"] = clip._end = 16.0
        real = clip._sim_set

        def unloop(name, value):
            if name == "looping" and value is False:
                clip._v["end_marker"] = clip._end = 16.5
            real(name, value)

        object.__setattr__(clip, "_sim_set", unloop)
        self.assertEqual(self.run_it(replace=True), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(110.0, 111.0), (116.2, 130.0)], [0]))
        self.assertIn("something else than the plan says", self.said())
        self.assertIn("WOULD REPLACE 'next' 116.200 to 130.000: 116.500 to 130.000", self.said())
        # Its loop is off now, so the next plan names both.
        self.assertEqual(self.run_it(replace=True), place_takes.DONE, self.said())
        self.assertEqual(self.spans(), [(100.0, 116.5), (116.5, 130.0)])
        self.assertIn("REPLACES 'next'", self.said())

    def test_a_replacing_run_that_was_cut_starts_again(self):
        def gone():
            raise ProbeError("the script closed the connection")

        for word in ("set_prop looping", "set_prop loop_end", COPY, "delete_clip"):
            with self.subTest(word=word):
                self.setUp()
                self.record(0, 100.0, 16.5, jump=112.25)
                self.record(1, 200.0, 8.5)
                self.lay(90.0, 300.0)
                self.conn.on[word] = gone
                self.assertEqual(self.run_it(replace=True), place_takes.ENDED)
                self.conn.on.clear()
                self.assertEqual(self.run_it(replace=True), place_takes.DONE, self.said())
                self.assertEqual(
                    self.spans(),
                    [
                        (90.0, 100.0),
                        (100.0, 112.25),
                        (112.25, 200.0),
                        (200.0, 208.5),
                        (208.5, 300.0),
                    ],
                )
                self.assertEqual(self.filled(), [])

    def test_a_live_that_replaces_otherwise_ends_the_run(self):
        self.record(0, 100.0, 16.5)
        self.lay(90.0, 130.0)
        self.record(1, 200.0, 8.5)
        object.__setattr__(self.vocal, "_sim_overwrite", lambda _start, _end: None)
        self.assertEqual(self.run_it(replace=True), place_takes.ENDED)
        self.assertEqual(self.filled(), [0, 1])
        self.assertIn("the read-back differs", self.said())
        # A new start does not take the copy under the old clip as done.
        self.assertEqual(self.run_it(replace=True), place_takes.LEFT)
        self.assertEqual(self.filled(), [0])
        self.assertIn("a copy of it lies there, and 'old' over it", self.said())

    def test_a_take_after_a_refused_one_replaces_only_what_was_planned(self):
        self.record(0, 100.0, 16.5)
        self.record(1, 200.0, 8.5)
        self.lay(90.0, 300.0)
        refusals = [RuntimeError("Track is frozen")]

        def refuse():
            if refusals:
                raise refusals.pop()

        self.conn.on[COPY] = refuse
        self.assertEqual(self.run_it(replace=True), place_takes.LEFT)
        self.assertEqual((self.spans(), self.filled()), ([(90.0, 300.0)], [0, 1]))
        self.assertIn("WOULD REPLACE 'old' 90.000 to 300.000", self.said())
        # As the reason says: the refused take put aside, the other one goes.
        clip = self.helper.clip_slots[0].clip
        clip.name += " unsure"
        self.assertEqual(self.run_it(replace=True), place_takes.LEFT)
        self.assertEqual(self.filled(), [0])
        self.assertEqual(self.spans(), [(90.0, 200.0), (200.0, 208.5), (208.5, 300.0)])

    def test_the_order_live_lists_the_clips_in_does_not_matter(self):
        self.record(0, 100.0, 16.5)
        self.record(1, 200.0, 8.5)
        for start, end in ((90.0, 101.0), (199.0, 201.0), (205.0, 210.0)):
            self.lay(start, end)
        self.vocal._arrangement_clips.reverse()
        real = self.vocal._sim_lay

        def lay(clip):
            real(clip)
            self.vocal._arrangement_clips.reverse()

        object.__setattr__(self.vocal, "_sim_lay", lay)
        self.assertEqual(self.run_it(replace=True), place_takes.DONE, self.said())

    def test_no_answer_does_nothing_more(self):
        self.record(0, 100.0, 16.5)
        self.conn.send = lambda _message: None
        self.assertEqual(self.run_it(), place_takes.NOTHING)
        self.assertIn("no answer from the script", self.said())


class Config(unittest.TestCase):
    def read(self, text):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "fohmixer-hub.toml")
            with open(path, "w", encoding="utf-8-sig") as f:
                f.write(text)
            return place_takes.read_config(place_takes.load_config(path))

    TAKES = (
        '[takes]\ninstance = "band"\nswitch = "TAKES #"\n'
        'pairs = [{ vocal = "Vox 1", helper = "Vox 1 REC take" }]\n'
    )
    BAND = '[[instances]]\nname = "band"\nport = 39101\n'

    def test_the_hubs_config_gives_the_pairs_and_the_port(self):
        got = self.read(self.BAND + self.TAKES)
        self.assertEqual(got, ("band", 39101, PAIRS[:1]))

    def test_what_is_missing_is_said(self):
        for text, word in (
            (self.BAND, "no [takes]"),
            (self.TAKES, "no port"),
            (self.BAND.replace("39101", "0") + self.TAKES, "no port"),
            (self.BAND + '[takes]\ninstance = "band"\n', "does not read"),
            ("= =", "cannot read the config"),
        ):
            with self.subTest(word=word), self.assertRaises(place_takes.SetupError) as caught:
                self.read(text)
            self.assertIn(word, str(caught.exception))


class Copy(unittest.TestCase):
    """The copy of the saved set that a replacing run asks for."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = folder.name
        self.set = self.file("Set.als", b"saved", 2000)

    def file(self, name, data, at):
        path = os.path.join(self.folder, name)
        with open(path, "wb") as f:
            f.write(data)
        os.utime(path, (at, at))
        return path

    def test_a_copy_as_old_as_the_set_or_younger_is_taken_unread(self):
        copies = [self.file("a.als", b"x", 2000), self.file("b.als", b"x", 3000)]
        with mock.patch("builtins.open", side_effect=AssertionError("read")):
            for copy in copies:
                place_takes.check_copy(copy, self.set)

    def test_what_is_no_copy_is_refused(self):
        link = os.path.join(self.folder, "link.als")
        os.link(self.set, link)
        for copy, set_file, word in (
            (None, self.set, "only with --set-copy"),
            (self.file("c.als", b"x", 3000), "", "no file for the open set"),
            (self.file("c.als", b"x", 3000), self.set + "x", "does not read"),
            (os.path.join(self.folder, "none.als"), self.set, "is no file"),
            (self.folder, self.set, "is no file"),
            (self.set, self.set, "the set file itself"),
            (link, self.set, "the set file itself"),
            (self.file("d.als", b"", 3000), self.set, "is empty"),
            (self.file("e.als", b"x", 1999), self.set, "saved after its copy"),
        ):
            with self.subTest(word=word), self.assertRaises(place_takes.SetupError) as caught:
                place_takes.check_copy(copy, set_file)
            self.assertIn(word, str(caught.exception))


class Host:
    """``sim/host.py`` on a free port with ``site``."""

    def __init__(self, folder, site):
        path = os.path.join(folder, "site.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump(site, f)
        command = [sys.executable, HOST, "--port", "0", "--site", path, "--log-dir", folder]
        self.proc = subprocess.Popen(
            command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
        )
        self._lines = queue.Queue()
        self._pump = threading.Thread(target=self._read, daemon=True)
        self._pump.start()
        self.port = int(self.line().split()[1])

    def _read(self):
        for line in self.proc.stdout:
            self._lines.put(line)

    def line(self):
        return self._lines.get(timeout=READY_S)

    def control(self, line):
        self.proc.stdin.write(line + "\n")
        self.proc.stdin.flush()
        return self.line().strip()

    def stop(self):
        self.proc.send_signal(signal.SIGTERM)
        self.proc.wait(STOP_S)
        self._pump.join(5)
        self.proc.stdin.close()
        self.proc.stdout.close()


class Command(unittest.TestCase):
    """The command over the socket, against the real script on SimLive."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = folder.name
        self.logs = os.path.join(self.folder, "logs")
        os.mkdir(self.logs)
        a_file, old_file = (os.path.join(self.folder, name) for name in ("a.wav", "o.wav"))
        for path, made in ((a_file, 20.0), (old_file, 10.0)):
            with open(path, "wb"):
                pass
            os.utime(path, (made, made))
        take = {"slot": 2, "name": "001 One @100.5", "beats": 16.25, "file": a_file}
        # More clips than one message holds commands.
        self.old = [
            {"name": f"old {i}", "start_time": 1000 + i, "end_time": 1000.5 + i, "file": old_file}
            for i in range(120)
        ]
        self.set = os.path.join(self.folder, "Takes Site.als")
        with open(self.set, "w", encoding="utf-8") as f:
            f.write("set")
        self.take = take
        self.config = os.path.join(self.folder, "fohmixer-hub.toml")
        self.locks = self.enterContext(serving())
        self.serve(self.old)
        records = [
            {"step": "fire"},
            {"step": "measured", "track": "Vox 1 REC take", "slot": 2, "song": "001 One",
             "start": 100.5},
            {"step": "ended", "why": "stop", "takes": [
                {"track": "Vox 1 REC take", "slot": 2, "beats": 15.0}]},
        ]  # fmt: skip
        with open(os.path.join(self.logs, "events-2026-12-24.jsonl"), "w", encoding="utf-8") as f:
            f.writelines(json.dumps({"ev": "takes", "ts": 30_000, **r}) + "\n" for r in records)

    def serve(self, clips):
        """Live with ``clips`` on the vocal track and the take in its slot."""
        site = {
            "name": "Takes Site",
            "file_path": self.set,
            "scenes": 4,
            "tracks": [
                {"name": "Vox 1", "arrangement_clips": clips},
                {"name": "Vox 1 REC take", "clip_slots": [self.take]},
            ],
        }
        self.host = Host(self.folder, site)
        self.addCleanup(self.host.stop)
        self.configure("band", self.host.port)

    def configure(self, instance, port):
        with open(self.config, "w", encoding="utf-8") as f:
            f.write(f'[[instances]]\nname = "{instance}"\nport = {port}\n')
            f.write(Config.TAKES.replace("band", instance))
            f.write(f'[lock]\nurl = "{self.locks.url}"\nwho = "band/mixer"\n')
            f.write('sets = [{ instance = "band", id = "band-live" },\n')
            f.write('        { instance = "master", id = "master-live" }]\n')

    def main(self, *args):
        out = io.TextIOWrapper(io.BytesIO(), encoding="cp1252")
        with contextlib.redirect_stdout(out):
            code = place_takes.main(["--config", self.config, *args])
            out.flush()
        return code, out.buffer.getvalue().decode("cp1252")

    def clips(self):
        return int(self.host.control("clip rename 0 0 old").split()[1])

    def test_it_reads_the_loudness_beside_the_logs(self):
        os.mkdir(os.path.join(self.folder, "lufs"))
        log = os.path.join(self.logs, "events-2026-12-24.jsonl")
        with open(log, encoding="utf-8") as f:
            records = [json.loads(line) for line in f]
        for at, record in enumerate(records):
            record["ts"] = TEN + at * 10_000
        tracks = {"ev": "takes", "ts": TEN - 1, "step": "tracks", "vocals": [0]}
        with open(log, "w", encoding="utf-8") as f:
            f.writelines(json.dumps(r) + "\n" for r in [tracks, *records])
        os.utime(os.path.join(self.folder, "a.wav"), (TEN / 1000 - 90,) * 2)
        path = os.path.join(self.folder, "lufs", "lufs-2026-12-27.jsonl")
        with open(path, "w", encoding="utf-8") as f:
            f.write(heard(TEN, {0: -48}))
        code, out = self.main("--write")
        self.assertEqual(code, place_takes.LEFT, out)
        self.assertIn("nobody sang in it, -48.0 LUFS at most", out)
        # No value for its minute: silence only when the log says so.
        with open(path, "w", encoding="utf-8") as f:
            f.write(heard(TEN, {1: -48}))
        code, out = self.main("--empty-silent")
        self.assertIn("whether anybody sang in it is not known", out)
        shown = {"ev": "lufs", "ts": TEN - 1, "what": "state", "state": "silent"}
        shown |= {"instance": "band", "target": "live_set tracks 0"}
        with open(log, "a", encoding="utf-8") as f:
            f.write(json.dumps(shown) + "\n")
        code, out = self.main("--empty-silent")
        self.assertIn("nobody sang in it, -70.0 LUFS at most", out)
        code, out = self.main("--write", "--empty-silent")
        self.assertEqual(code, place_takes.DONE, out)
        self.assertIn("emptied as silent 1", out)
        self.assertEqual(self.clips(), 120)

    def test_dry_then_write_then_nothing_left(self):
        code, out = self.main()
        self.assertEqual(code, place_takes.DONE, out)
        self.assertIn("PLACE: 'Vox 1 REC take' slot 3 '001 One @100.5': 100.500 to 116.750", out)
        self.assertEqual(self.clips(), 120)
        self.assertEqual(self.locks.asked, [], "a dry run only reads")
        code, out = self.main("--write")
        self.assertEqual(code, place_takes.DONE, out)
        self.assertIn("placed 1, already there 0, left 0", out)
        self.assertEqual(self.clips(), 121)
        code, out = self.main("--write")
        self.assertIn("0 takes, 121 clips", out)
        self.assertEqual(self.clips(), 121)
        logs = sorted(n for n in os.listdir(self.logs) if n.startswith("place-takes-"))
        self.assertEqual(len(logs), 3)
        with open(os.path.join(self.logs, logs[1]), encoding="utf-8") as f:
            self.assertIn("PLACED: 'Vox 1 REC take' slot 3", f.read())

    def test_a_playing_live_another_instance_and_no_script_do_nothing(self):
        self.host.control("song play")
        code, out = self.main("--write")
        self.assertEqual((code, "Live plays" in out), (place_takes.NOTHING, True), out)
        self.configure("master", self.host.port)
        code, out = self.main("--write")
        self.assertEqual((code, "is 'band', not 'master'" in out), (place_takes.NOTHING, True), out)
        self.configure("band", 1)
        code, out = self.main("--write")
        self.assertEqual((code, "cannot connect" in out), (place_takes.NOTHING, True), out)
        self.assertEqual(self.clips(), 120)

    def test_with_a_person_at_work_nothing_is_done(self):
        self.locks.press("band-live")
        code, out = self.main("--write")
        self.assertEqual((code, "held by sound engineer" in out), (place_takes.NOTHING, True), out)
        self.assertEqual(self.clips(), 120)
        self.assertEqual(self.main()[0], place_takes.DONE, "the plan is only read")

    def test_a_config_without_a_lock_writes_nothing(self):
        with open(self.config, encoding="utf-8") as f:
            text = f.read()
        with open(self.config, "w", encoding="utf-8") as f:
            f.write(text[: text.index("[lock]")])
        code, out = self.main("--write")
        self.assertEqual((code, "no [lock] table" in out), (place_takes.NOTHING, True), out)
        self.assertEqual(self.clips(), 120)

    def test_a_person_who_comes_ends_the_run_before_its_next_write(self):
        stands = Script.stands

        def pressed(script):
            """The engineer's press comes between the plan and the write."""
            self.locks.press("band-live")
            return stands(script)

        with mock.patch.object(Script, "stands", pressed):
            code, out = self.main("--write")
        self.assertEqual((code, "not ours any more" in out), (place_takes.ENDED, True), out)
        self.assertEqual(self.clips(), 120)
        self.assertEqual(self.locks.program, {}, "given back")

    def test_replacing_asks_for_a_copy_of_the_set_before_it_writes(self):
        self.host.stop()
        there = {"name": "there", "start_time": 101.0, "end_time": 102.0}
        self.serve([there | {"file": self.old[0]["file"]}, *self.old])
        code, out = self.main("--replace-old")
        self.assertEqual((code, "is not known: listen" in out), (place_takes.LEFT, True), out)
        code, out = self.main("--replace-old", "--unheard-too")
        self.assertEqual(code, place_takes.DONE, out)
        self.assertIn("REPLACES 'there' 101.000 to 102.000: nothing stays", out)
        copy = self.set + ".copy"
        code, out = self.main("--replace-old", "--write")
        self.assertEqual((code, "only with --set-copy" in out), (place_takes.NOTHING, True), out)
        for args in (("--write",), ()):
            code, out = self.main("--replace-old", "--set-copy", copy, *args)
            self.assertEqual((code, "is no file" in out), (place_takes.NOTHING, True), out)
        self.assertEqual(self.clips(), 121)
        shutil.copy2(self.set, copy)
        code, out = self.main("--replace-old", "--set-copy", copy, "--write", "--unheard-too")
        self.assertEqual(code, place_takes.DONE, out)
        self.assertEqual(self.clips(), 121, "one went, one came")
        for args in (("--set-copy", copy), ("--unheard-too",)):
            with contextlib.redirect_stderr(io.StringIO()) as err, self.assertRaises(SystemExit):
                self.main(*args)
            self.assertIn(f"{args[0]} belongs to --replace-old", err.getvalue())

    def test_a_set_never_saved_is_not_replaced_in(self):
        with mock.patch.object(Script, "set_file", side_effect=Refused("no property")):
            code, out = self.main("--replace-old", "--write", "--set-copy", self.set)
        self.assertEqual((code, "no property" in out), (place_takes.NOTHING, True), out)

    def test_without_a_place_for_its_log_it_does_nothing(self):
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            code = place_takes.main(["--config", "/nowhere/fohmixer-hub.toml", "--write"])
        self.assertEqual((code, "no log file" in err.getvalue()), (place_takes.NOTHING, True))


if __name__ == "__main__":
    unittest.main()
