"""How the takes ended, read from the hub's event log (#299). The records
have the shape the hub's rule writes (``rules/takes.rs``); names invented."""

import json
import os
import tempfile
import unittest

from takes_log import LOSS_MS, End, Follower, read_log

HELPER = "Vox 1 REC take"
SONG = "001 One"
# When each record here was written, so when each take ran.
RAN = (1, 1)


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


def tracks(*vocals):
    return takes("tracks", switch=2, helpers=[7, 8], vocals=list(vocals))


def showed(state, ts, target="live_set tracks 3"):
    fields = {"instance": "band", "target": target, "label": "Vox", "tenths": -250}
    return {"ev": "lufs", "ts": ts, "what": "state", "state": state, **fields}


KEY = (HELPER, 0, SONG, 10.5)


def ends(*records):
    follower = Follower()
    for record in records:
        follower.take(record)
    return follower.ends


class Ends(unittest.TestCase):
    def test_a_stopped_take_has_no_jump(self):
        self.assertEqual(ends(fire(), measured(), ended()), {KEY: End(None, 8.0, None, RAN)})

    def test_the_first_jump_of_a_run_counts_also_when_a_stop_ended_it(self):
        for why in ("jump", "stop"):
            got = ends(fire(), measured(), jump(20.0), jump(50.0), ended(why=why))
            self.assertEqual(got, {KEY: End(20.0, 8.0, None, RAN)}, why)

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
        self.assertEqual(got[KEY], End(None, 1.5, None, RAN))
        self.assertEqual(got[(other, 0, SONG, 10.5)].jump, 20.0)

    def test_a_take_the_hub_lost_has_no_end(self):
        offline = takes("ended", why="Live went offline", song=SONG)
        self.assertEqual(ends(fire(), measured(), offline, fire(), ended()), {})
        self.assertEqual(ends(fire(), measured()), {})
        self.assertEqual(ends(fire(), measured(), ended(slot=3)), {})

    def test_a_take_whose_jump_may_be_missing_is_in_doubt(self):
        drifted = takes("drifted", track=HELPER, slot=0, song=SONG, beats=3.0, off=1.0)
        self.assertIn("line", ends(fire(), measured(), drifted, ended())[KEY].doubt)
        self.assertIn("where", ends(fire(), measured(), ended(why="jump"))[KEY].doubt)
        lost = {"ev": "dropped", "ts": 1, "n": 3}
        self.assertIn("lost", ends(fire(), measured(), lost, ended())[KEY].doubt)

    def test_the_closing_record_says_the_jump_when_its_own_record_is_missing(self):
        lost = {"ev": "dropped", "ts": 1, "n": 3}
        for why, records in (("jump", ()), ("stop", ()), ("stop", (lost,))):
            got = ends(fire(), measured(), *records, ended(why=why) | {"jump": 20.0})
            self.assertEqual(got, {KEY: End(20.0, 8.0, None, RAN)}, (why, records))
        early = takes("early_end", track=HELPER, slot=0, song=SONG, why="", beats=1.5, jump=11.5)
        self.assertEqual(ends(fire(), measured(), early), {KEY: End(11.5, 1.5, None, RAN)})

    def test_a_closing_record_says_whose_take_it_is(self):
        record = ended() | {"jump": None}
        record["takes"][0]["singers"] = ["Vox 2"]
        got = ends(fire(), measured(), record)
        self.assertEqual(got, {KEY: End(None, 8.0, None, RAN, singers=("Vox 2",))})
        fields = {"track": HELPER, "slot": 0, "song": SONG, "why": "", "beats": 1.5}
        early = takes("early_end", **fields, singers=["Vox 1", "Vox 2"])
        self.assertEqual(ends(fire(), measured(), early)[KEY].singers, ("Vox 1", "Vox 2"))

    def test_a_closing_record_says_that_the_microphone_changed(self):
        closing = ended()
        closing["takes"][0]["moved"] = True
        self.assertTrue(ends(fire(), measured(), closing)[KEY].moved)
        self.assertFalse(ends(fire(), measured(), ended())[KEY].moved)

    def test_a_closing_record_that_heard_no_jump_is_enough_when_records_were_lost(self):
        lost = {"ev": "dropped", "ts": 1, "n": 3}
        got = ends(fire(), measured(), lost, ended() | {"jump": None})
        self.assertEqual(got, {KEY: End(None, 8.0, None, RAN)})
        # A jump of an older run, whose fire was lost with others.
        got = ends(fire(), jump(5.0), measured(), ended() | {"jump": None})
        self.assertIsNone(got[KEY].jump)

    def test_a_take_the_hub_was_not_sure_of_at_its_end_is_in_doubt(self):
        for sure in (True, False):
            record = ended() | {"jump": None}
            record["takes"][0]["sure"] = sure
            self.assertEqual(ends(fire(), measured(), record)[KEY].doubt is None, sure)
        early = takes("early_end", track=HELPER, slot=0, song=SONG, why="", beats=1.5, sure=False)
        self.assertIn("not sure", ends(fire(), measured(), early)[KEY].doubt)

    def test_a_loss_is_noted_up_to_a_minute_early(self):
        lost = {"ev": "dropped", "ts": 1, "n": 3}
        self.assertIn("lost", ends(lost, fire(), measured(), ended())[KEY].doubt)
        later = fire() | {"ts": 2 + LOSS_MS}
        self.assertIsNone(ends(lost, later, measured(), ended())[KEY].doubt)

    def test_a_take_ran_from_the_fire_of_its_slot(self):
        rest = [measured() | {"ts": 1_800}, ended() | {"ts": 9_000}]
        self.assertEqual(ends(fire() | {"ts": 1_000}, *rest)[KEY].ran, (1_000, 9_000))
        self.assertEqual(ends(*rest)[KEY].ran, (0, 9_000), "its fire was not read")

    def test_a_take_tells_where_the_vocal_tracks_were_while_it_ran(self):
        def vocals(*records):
            return ends(*records)[KEY].vocals

        self.assertEqual(vocals(fire(), measured(), ended()), (), "never told")
        self.assertEqual(vocals(tracks(3, 4), fire(), measured(), ended()), (3, 4))
        # Told again at a connect: nothing moved.
        got = vocals(tracks(3, None), fire(), measured(), tracks(3, None), ended())
        self.assertEqual(got, (3, None))
        # A track put before them while it ran: it was heard at two places.
        got = vocals(tracks(3, 4), fire(), measured(), tracks(4, 5), ended())
        self.assertEqual(got, ())
        got = vocals(tracks(3, 4), tracks(4, 5), fire(), measured(), ended(), tracks(9, 9))
        self.assertEqual(got, (4, 5))
        lost = {"ev": "dropped", "ts": 1, "n": 3}
        self.assertEqual(vocals(tracks(3, 4), lost, fire(), measured(), ended()), ())

    def test_an_older_end_does_not_speak_for_a_new_take(self):
        self.assertEqual(ends(fire(), measured(), ended(), fire(), measured()), {})


class Files(unittest.TestCase):
    def read(self, days):
        """``read_log`` of these files' records (a text: a line as it is)."""
        with tempfile.TemporaryDirectory() as folder:
            for name, records in days.items():
                lines = [r if isinstance(r, str) else json.dumps(r) for r in records]
                with open(os.path.join(folder, name), "w", encoding="utf-8") as f:
                    f.write("\n".join(lines))
            return read_log(folder)

    def test_a_take_over_two_day_files(self):
        log, skipped = self.read(
            {
                "events-2026-12-25.jsonl": [jump(14.0), ended()],
                "events-2026-12-24.jsonl": [fire(), measured(), {"ev": "set", "takes": 1}],
                "hub.out.log": ['"takes" {'],
            }
        )
        self.assertEqual((log.ends, skipped), ({KEY: End(14.0, 8.0, None, RAN)}, 0))

    def test_what_the_loudness_points_showed_is_read_and_nothing_else_of_them(self):
        log, skipped = self.read(
            {
                "events-2026-12-24.jsonl": [
                    showed("silent", 10),
                    showed("in", 20, target="live_set tracks 4"),
                    {"ev": "lufs", "ts": 25, "what": "meter_peak", "state": 1, "meters": []},
                    showed("in", 30),
                    {"ev": "dropped", "ts": 40, "n": 3},
                    # A meter's word that was cut: whatever came after 40.
                    '{"ev":"lufs","what":"state","ts":5',
                ]
            }
        )
        self.assertEqual(
            log.states,
            {
                ("band", "live_set tracks 3"): [(10, "silent"), (30, "in")],
                ("band", "live_set tracks 4"): [(20, "in")],
            },
        )
        self.assertEqual((log.losses, skipped), ([40, 40], 1))

    def test_a_line_that_does_not_read_puts_the_running_take_in_doubt(self):
        for line in ('{"ev":"takes","step":', takes("jump")):
            log, skipped = self.read(
                {"events-2026-12-24.jsonl": [fire(), measured(), line, ended()]}
            )
            self.assertEqual(skipped, 1)
            self.assertIn("lost", log.ends[KEY].doubt)
        after = [fire(), measured(), ended(), '{"ev":"takes","step":']
        log, skipped = self.read({"events-2026-12-24.jsonl": after})
        self.assertEqual((log.ends[KEY].doubt, skipped), (None, 1))


if __name__ == "__main__":
    unittest.main()
