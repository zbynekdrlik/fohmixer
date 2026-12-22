"""How the takes ended, read from the hub's event log (#299). The records
have the shape the hub's rule writes (``rules/takes.rs``); names invented."""

import json
import os
import tempfile
import unittest

from takes_log import End, Follower, read_ends

HELPER = "Vox 1 REC take"
SONG = "001 One"


def takes(step, **fields):
    return {"ev": "takes", "ts": 1, "step": step, **fields}


def fire():
    return takes("fire", run=1, song=SONG, pos=10.0, slots=[], refused=[])


def measured(start=10.5, slot=0, track=HELPER, song=SONG):
    return takes("measured", track=track, slot=slot, song=song, start=start, sure=True)


def jump(at, to=99.0):
    return takes("jump", **{"from": at, "to": to})


def ended(beats=8.0, slot=0, why="stop", track=HELPER):
    take = {"track": track, "slot": slot, "name": "", "beats": beats, "recorded": True}
    return takes("ended", why=why, song=SONG, takes=[take])


KEY = (HELPER, 0, SONG, 10.5)


def ends(*records):
    follower = Follower()
    for record in records:
        follower.take(record)
    return follower.ends


class Ends(unittest.TestCase):
    def test_a_stopped_take_has_no_jump(self):
        self.assertEqual(ends(fire(), measured(), ended()), {KEY: End(None, 8.0, None)})

    def test_the_first_jump_of_a_run_counts_also_when_a_stop_ended_it(self):
        for why in ("jump", "stop"):
            got = ends(fire(), measured(), jump(20.0), jump(50.0), ended(why=why))
            self.assertEqual(got, {KEY: End(20.0, 8.0, None)}, why)

    def test_a_jump_heard_before_the_measure_was_told_counts(self):
        self.assertEqual(ends(fire(), jump(12.0), measured(), ended())[KEY].jump, 12.0)

    def test_a_jump_before_the_fire_or_after_the_end_is_not_its_own(self):
        got = ends(jump(5.0), fire(), measured(), ended(), jump(30.0))
        self.assertIsNone(got[KEY].jump)
        got = ends(
            fire(), measured(), jump(20.0), ended(), fire(), measured(40.5, 1), ended(slot=1)
        )
        self.assertEqual(got[KEY].jump, 20.0)
        self.assertIsNone(got[(HELPER, 1, SONG, 40.5)].jump)

    def test_an_early_end_closes_only_its_own_take(self):
        other = "Vox 2 REC take"
        early = takes("early_end", track=HELPER, slot=0, song=SONG, why="", beats=1.5)
        got = ends(fire(), measured(), measured(track=other), early, jump(20.0), ended(track=other))
        self.assertEqual(got[KEY], End(None, 1.5, None))
        self.assertEqual(got[(other, 0, SONG, 10.5)].jump, 20.0)

    def test_a_take_the_hub_lost_has_no_end(self):
        offline = takes("ended", why="Live went offline", song=SONG)
        self.assertEqual(ends(fire(), measured(), offline, fire(), ended()), {})
        self.assertEqual(ends(fire(), measured()), {})
        self.assertEqual(ends(fire(), measured(), ended(slot=3)), {})

    def test_a_take_off_its_line_or_with_lost_records_is_in_doubt(self):
        drifted = takes("drifted", track=HELPER, slot=0, song=SONG, beats=3.0, off=1.0)
        self.assertIn("line", ends(fire(), measured(), drifted, ended())[KEY].doubt)
        lost = {"ev": "dropped", "ts": 1, "n": 3}
        self.assertIn("lost", ends(fire(), measured(), lost, ended())[KEY].doubt)
        self.assertIsNone(ends(lost, fire(), measured(), ended())[KEY].doubt)


class Files(unittest.TestCase):
    def test_a_take_over_two_day_files_and_lines_that_do_not_read(self):
        with tempfile.TemporaryDirectory() as folder:
            days = {
                "events-2026-12-24.jsonl": [fire(), measured(), {"ev": "set", "takes": 1}],
                "events-2026-12-25.jsonl": [jump(14.0), takes("jump"), ended()],
                "hub.out.log": [ended()],
            }
            for name, records in days.items():
                with open(os.path.join(folder, name), "w", encoding="utf-8") as f:
                    f.writelines(json.dumps(record) + "\n" for record in records)
                    f.write('{"ev":"takes","step":')
            found, skipped = read_ends(folder)
        self.assertEqual(found, {KEY: End(14.0, 8.0, None)})
        self.assertEqual(skipped, 2, "the line cut in the write; the jump with no place has none")


if __name__ == "__main__":
    unittest.main()
