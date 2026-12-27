"""Whether somebody sang in a take (#299), read from day files as the hub
writes them (``rules/lufs/history.rs``)."""

import base64
import json
import os
import struct
import tempfile
import unittest

from takes_log import End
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

    def write(self, *minutes, day="2026-12-27", tail=""):
        with open(os.path.join(self.folder, f"lufs-{day}.jsonl"), "w", encoding="utf-8") as f:
            f.writelines(json.dumps({"m": m, "p": points}) + "\n" for m, points in minutes)
            f.write(tail)

    def loudest(self, since, until):
        """Of a take that ran so many seconds into ``MINUTE``."""
        history = Loudness(self.folder, "band")
        return history.loudest(POINT, MINUTE + since * 1000, MINUTE + until * 1000)


class Loudest(History):
    def test_a_takes_loudest_second_is_one_of_its_own(self):
        self.write((MINUTE, [point(values(s5=-300, s20=-250, s21=-410, s40=-200))]))
        self.assertEqual(self.loudest(10, 40), -250, "neither the 5th nor the 40th second")
        self.assertEqual(self.loudest(10, 41), -200)
        self.assertEqual(self.loudest(2, 10), -300)

    def test_the_first_seconds_still_tell_what_was_sung_before(self):
        self.write((MINUTE, [point(values(s10=-200, s11=-220, s12=-260))]))
        self.assertEqual(REACH_MS, 3000)
        self.assertEqual(self.loudest(10, 40), -529)
        self.assertEqual(self.loudest(9, 40), -260)

    def test_a_take_runs_over_the_minute_and_over_midnight(self):
        self.write((MINUTE, [point(QUIET)]), (MINUTE + MINUTE_MS, [point(values(s59=-390))]))
        next_day = MINUTE + 2 * MINUTE_MS
        self.write((next_day, [point(values(s1=-310))]), day="2026-12-28")
        self.assertEqual(self.loudest(30, 119), -529)
        self.assertEqual(self.loudest(30, 120), -390)
        self.assertEqual(self.loudest(30, 125), -310)

    def test_a_minute_without_the_point_was_silent_when_the_hub_was_there(self):
        self.write((MINUTE, [point(QUIET)]), (MINUTE + MINUTE_MS, [point(QUIET, OTHER)]))
        self.assertEqual(self.loudest(65, 100), -700)

    def test_what_the_history_does_not_say_is_not_known(self):
        self.assertIsNone(self.loudest(10, 40), "no file")
        self.write((MINUTE + MINUTE_MS, [point(QUIET)]))
        self.assertIsNone(self.loudest(10, 40), "the hub was not there")
        self.assertIsNone(self.loudest(30, 100), "nor for its first half")
        self.write((MINUTE, [point(QUIET, OTHER), point(QUIET, instance="master")]))
        self.assertIsNone(self.loudest(10, 40), "no meter on the track")
        self.write((MINUTE, [point(values(s20=HOLE))]))
        self.assertIsNone(self.loudest(10, 40), "a second without a reading")
        self.assertEqual(self.loudest(20, 40), -529)
        self.assertIsNone(self.loudest(10, 13), "too short to tell")

    def test_a_line_that_was_cut_is_a_minute_not_known(self):
        whole = json.dumps({"m": MINUTE + MINUTE_MS, "p": [point(QUIET)]})
        self.write((MINUTE, [point(QUIET)]), tail=whole[:60])
        self.assertEqual(self.loudest(10, 40), -529)
        self.assertIsNone(self.loudest(65, 100))
        short = dict(point(QUIET), v=base64.b64encode(b"\0\0").decode())
        self.write((MINUTE, [short]))
        self.assertIsNone(self.loudest(10, 40))


class Quiet(History):
    def test_only_a_take_in_which_nobody_sang_is_noted(self):
        self.write((MINUTE, [point(values(s20=SUNG, s40=SUNG + 1))]))

        def ended(since, until):
            return End(None, 8.0, None, (MINUTE + since * 1000, MINUTE + until * 1000))

        ends = {
            (HELPER, 0, "001 One", 10.5): ended(10, 30),
            (HELPER, 1, "001 One", 10.5): ended(30, 50),
            (HELPER, 2, "001 One", 10.5): ended(1000, 1010),
        }
        names = ["001 One @10.5 unsure", "001 One @10.5", "001 One @10.5", "001 One @10.5", "mine"]
        takes = [Take(i, {}, {}, name, True, False) for i, name in enumerate(names)]
        told = with_quiet(ends, takes, HELPER, POINT, Loudness(self.folder, "band"))
        self.assertEqual([e.quiet for e in told.values()], [-40.0, None, None])
        self.assertEqual([e.quiet for e in ends.values()], [None] * 3, "a new one is given")


if __name__ == "__main__":
    unittest.main()
