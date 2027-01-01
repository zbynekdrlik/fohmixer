"""Whether somebody sang in a take (#299), read from day files as the hub
writes them (``rules/lufs/history.rs``)."""

import base64
import json
import os
import struct
import tempfile
import unittest

from takes_log import End, Follower
from takes_plan import Take
from takes_sung import HOLE, MINUTE_MS, REACH_MS, SUNG, Loudness, with_quiet

# 27.12.2026, 23:58 UTC.
MINUTE = 1_798_415_880_000
POINT = "live_set tracks 0"
OTHER = "live_set tracks 1"
HELPER = "Vox 1 REC take"
QUIET = [-529] * 60


def values(**at):
    """A quiet minute; ``s7=-200`` puts a value at its second 7."""
    return [at.get(f"s{i}", v) for i, v in enumerate(QUIET)]


def point(slots, target=POINT, instance="band"):
    text = base64.b64encode(struct.pack("<60h", *slots)).decode()
    return {"i": instance, "t": target, "v": text}


class History(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = folder.name
        self.log = Follower()

    def write(self, *minutes, day="2026-12-27", tail=""):
        with open(os.path.join(self.folder, f"lufs-{day}.jsonl"), "w", encoding="utf-8") as f:
            f.writelines(json.dumps({"m": m, "p": points}) + "\n" for m, points in minutes)
            f.write(tail)

    def shown(self, *states):
        """What the hub's log says ``POINT`` showed, from so many seconds
        into ``MINUTE`` on."""
        self.log.states["band", POINT] = [(MINUTE + s * 1000, state) for s, state in states]

    def loudest(self, since, until):
        """Of a take that ran so many seconds into ``MINUTE``."""
        history = Loudness(self.folder, "band", self.log)
        return history.loudest(POINT, MINUTE + since * 1000, MINUTE + until * 1000)


class Loudest(History):
    def test_a_takes_loudest_second_is_one_of_its_own(self):
        self.write((MINUTE, [point(values(s5=-300, s20=-250, s21=-410, s40=-200, s41=-190))]))
        self.assertEqual(self.loudest(10, 39), -250, "neither the 5th nor the 40th second")
        self.assertEqual(self.loudest(2, 10), -300)
        self.assertEqual(self.loudest(10, 40), -200, "the reading at its end holds its last one")

    def test_a_loud_reading_in_the_first_seconds_alone_leaves_it_open(self):
        self.write((MINUTE, [point(values(s10=-200, s11=-220, s12=-260, s30=-390))]))
        self.assertEqual(REACH_MS, 3000)
        self.assertIsNone(self.loudest(10, 25), "sung before it, or in its first second")
        self.assertIsNone(self.loudest(12, 25))
        self.assertEqual(self.loudest(13, 25), -529)
        self.assertEqual(self.loudest(9, 25), -260, "the 12th second is its own")
        self.assertEqual(self.loudest(10, 40), -390)
        self.write((MINUTE, [point(values(s10=SUNG, s20=SUNG))]))
        self.assertEqual(self.loudest(10, 40), SUNG)

    def test_a_take_runs_over_the_minute_and_over_midnight(self):
        self.write((MINUTE, [point(QUIET)]), (MINUTE + MINUTE_MS, [point(values(s59=-390))]))
        next_day = MINUTE + 2 * MINUTE_MS
        self.write((next_day, [point(values(s1=-310))]), day="2026-12-28")
        self.assertEqual(self.loudest(30, 118), -529)
        self.assertEqual(self.loudest(30, 119), -390)
        self.assertEqual(self.loudest(30, 125), -310)

    def test_a_minute_without_the_point_is_silence_only_when_it_showed_silence(self):
        self.write((MINUTE, [point(QUIET)]), (MINUTE + MINUTE_MS, [point(QUIET, OTHER)]))
        self.assertIsNone(self.loudest(65, 100), "the log does not say what it showed")
        self.shown((0, "off"), (50, "silent"))
        self.assertEqual(self.loudest(65, 100), -700)
        self.assertEqual(self.loudest(30, 100), -529)
        # No reading at all: the history leaves such a minute out just the same.
        self.shown((0, "off"), (50, "none"))
        self.assertIsNone(self.loudest(65, 100))
        self.shown((50, "silent"), (90, "none"))
        self.assertIsNone(self.loudest(65, 100))
        self.assertEqual(self.loudest(65, 89), -700)
        self.shown((66, "silent"))
        self.assertIsNone(self.loudest(65, 100), "nor what it showed at its start")

    def test_records_lost_since_the_silence_leave_it_open(self):
        self.write((MINUTE, [point(QUIET, OTHER)]))
        self.shown((5, "silent"))
        for at, known in ((4, True), (5, False), (30, False), (40 + 61, False), (40 + 62, True)):
            self.log.losses = [MINUTE + at * 1000]
            self.assertEqual(self.loudest(10, 40), -700 if known else None, at)

    def test_what_the_history_does_not_say_is_not_known(self):
        self.shown((0, "silent"))
        self.assertIsNone(self.loudest(10, 40), "no file")
        self.write((MINUTE + MINUTE_MS, [point(QUIET)]))
        self.assertIsNone(self.loudest(10, 40), "the hub was not there")
        self.assertIsNone(self.loudest(30, 100), "nor for its first half")
        self.log.states.clear()
        self.write((MINUTE, [point(QUIET, OTHER), point(QUIET, instance="master")]))
        self.assertIsNone(self.loudest(10, 40), "no meter on the track")
        self.write((MINUTE, [point(values(s20=HOLE))]))
        self.assertIsNone(self.loudest(10, 40), "a second without a reading")
        self.assertIsNone(self.loudest(20, 40), "also in its first ones")
        self.assertEqual(self.loudest(21, 40), -529)
        self.assertIsNone(self.loudest(30, 33), "too short to tell")

    def test_a_line_that_was_cut_is_a_minute_not_known(self):
        whole = json.dumps({"m": MINUTE + MINUTE_MS, "p": [point(QUIET)]})
        self.write((MINUTE, [point(QUIET)]), tail=whole[:60])
        self.assertEqual(self.loudest(10, 40), -529)
        self.assertIsNone(self.loudest(65, 100))
        short = dict(point(QUIET), v=base64.b64encode(b"\0\0").decode())
        self.write((MINUTE, [short]))
        self.assertIsNone(self.loudest(10, 40))


class Quiet(History):
    def told(self, *ends, made=None, at=0):
        """What is told of a take for each of ``ends``, its file of the time
        ``made`` (a second into ``MINUTE``; without: before it began)."""
        found = {(HELPER, i, "001 One", 10.5): end for i, end in enumerate(ends)}
        takes = []
        for i, end in enumerate(ends):
            time = end.ran[0] / 1000 - 90 if made is None else MINUTE / 1000 + made
            takes.append(Take(HELPER, i, {}, {}, "001 One @10.5", True, False, made=time))
        takes.append(Take(HELPER, len(ends), {}, {}, "mine", True, False))
        loudness = Loudness(self.folder, "band", self.log)
        told = with_quiet(found, takes, at, loudness)
        self.assertEqual(list(found.values()), list(ends), "a new one is given")
        return [(end.quiet, end.unheard) for end in told.values()]

    def ended(self, since, until, vocals=(0, 1)):
        ran = (MINUTE + since * 1000, MINUTE + until * 1000)
        return End(None, 8.0, None, ran, vocals)

    def test_a_take_in_which_nobody_sang_is_noted_and_one_that_is_not_known(self):
        self.write((MINUTE, [point(values(s20=SUNG, s40=SUNG + 1))]))
        ends = [self.ended(10, 30), self.ended(32, 50), self.ended(1000, 1010)]
        self.assertEqual(self.told(*ends), [(-40.0, False), (None, False), (None, True)])

    def test_it_is_heard_where_its_vocal_track_lay_while_it_ran(self):
        self.write((MINUTE, [point(QUIET), point([-250] * 60, OTHER)]))
        take = self.ended(10, 30)
        self.assertEqual(self.told(take, at=0), [(-52.9, False)])
        self.assertEqual(self.told(take, at=1), [(None, False)], "sung")
        moved = self.ended(10, 30, (1, 0))
        self.assertEqual(self.told(moved, at=0), [(None, False)], "sung")
        for vocals in ((), (None, 1)):
            gone = self.ended(10, 30, vocals)
            self.assertEqual(self.told(gone, at=0), [(None, True)], "where it was is not known")

    def test_a_take_whose_microphone_changed_is_not_known(self):
        # The vocal track's loudness is another microphone's from there on.
        self.write((MINUTE, [point(QUIET)]))
        moved = self.ended(10, 30)._replace(moved=True)
        self.assertEqual(self.told(moved, self.ended(10, 30)), [(None, True), (-52.9, False)])

    def test_a_file_made_after_the_take_began_is_not_the_take_the_log_tells_of(self):
        # Live makes a recording's file as the one before it starts, minutes
        # or hours ahead; as this take starts, it makes the next one's.
        self.write((MINUTE, [point(QUIET)]))
        for made, ours in ((-3600, True), (19.9, True), (20, False), (45, False), (900, False)):
            got = self.told(self.ended(20, 45), made=made)
            self.assertEqual(got, [(-52.9, False) if ours else (None, True)], made)


if __name__ == "__main__":
    unittest.main()
