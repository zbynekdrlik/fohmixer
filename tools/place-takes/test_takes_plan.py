"""What happens to a take (#299): the pure decisions."""

import dataclasses
import unittest

from takes_log import End
from takes_plan import (
    EMPTY,
    JOIN,
    LEAVE,
    PLACE,
    SAME,
    SILENT,
    Laid,
    Take,
    decide,
    misplaced,
    overwritten,
    same_changes,
    span_of,
)

HELPER = "Vox 1 REC take"
OTHER_HELPER = "Vox 2 REC take"
SONG = "001 One"


def take(start=100.0, beats=16.5, slot=0, name=None, **fields):
    fields.setdefault("file", f"/takes/{slot}.wav")
    fields.setdefault("made", 10.0)
    return Take(
        fields.pop("helper", HELPER),
        slot,
        {"$ref": f"slot{slot}"},
        {"$ref": f"clip{slot}"},
        f"{SONG} @{start}" if name is None else name,
        audio=fields.pop("audio", True),
        recording=fields.pop("recording", False),
        end=beats,
        **fields,
    )


def end(start=100.0, slot=0, jump=None, beats=1.0, doubt=None):
    return {(HELPER, slot, SONG, start): End(jump, beats, doubt)}


def laid(start, stop, ref="x", file="/other.wav", made=1.0):
    return Laid(ref, "Vox 1", start, stop, file, made)


def brief(verdicts):
    return [(v.take.slot, v.act, v.start, v.end) for v in verdicts]


class Alone(unittest.TestCase):
    def span(self, a_take, ends=None):
        return span_of(a_take, end() if ends is None else ends)

    def test_a_take_lies_from_its_names_start_over_its_length(self):
        self.assertEqual(self.span(take()), (100.0, 116.5, ""))
        exact = 22290.686940843
        got = self.span(take(exact, 16.31), end(exact))
        self.assertEqual(got[0], exact)
        self.assertAlmostEqual(got[1], exact + 16.31, 9)

    def test_a_song_name_may_hold_the_names_own_marks(self):
        song = "030 Home @2 unsure"
        ends = {(HELPER, 0, song, 5.5): End(None, 1.0, None)}
        self.assertEqual(self.span(take(name=f"{song} @5.5"), ends), (5.5, 22.0, ""))

    def test_what_is_left(self):
        for a_take, word in (
            (take(name="old"), "name"),
            (take(name=""), "name"),
            (take(name=f"{SONG} @nan"), "name"),
            (take(name=f"{SONG} @100 unsure"), "not sure"),
            (take(name=f"{SONG} @? unsure"), "not sure"),
            (take(-0.5), "before the arrangement"),
            (take(audio=False), "no audio"),
            (take(recording=True), "still recording"),
            (take(warping=False), "warping"),
            (take(start_marker=1.0), "start marker"),
            (take(slot=4), "does not say how it ended"),
            (take(101.0), "does not say how it ended"),
        ):
            with self.subTest(word=word, name=a_take.name):
                self.assertIn(word, self.span(a_take))
        self.assertEqual(self.span(take(), end(doubt="why")), "why")

    def test_a_jumps_tail_is_cut(self):
        start, stop, cut = self.span(take(), end(jump=112.25, beats=12.6))
        self.assertEqual((start, stop), (100.0, 112.25))
        self.assertIn("jump", cut)
        self.assertEqual(self.span(take(), end(jump=130.0)), (100.0, 116.5, ""))
        self.assertIn("jumped before", self.span(take(), end(jump=99.0)))

    def test_a_take_shorter_than_the_hub_saw_is_left_once_its_loop_is_off(self):
        self.assertIn("the hub saw", self.span(take(beats=14.0), end(beats=15.5)))
        looped = take(beats=14.0, looping=True)
        self.assertEqual(self.span(looped, end(beats=15.5)), (100.0, 114.0, ""))
        # A run that was cut left the marker at the jump, or a join before it.
        cut = take(beats=12.25)
        self.assertEqual(self.span(cut, end(jump=112.25, beats=12.6)), (100.0, 112.25, ""))
        self.assertIsInstance(self.span(take(beats=15.5 - JOIN / 2), end(beats=15.5)), tuple)
        self.assertEqual(self.span(take(beats=0.0), end(beats=0.0)), "it is empty")


class Overlaps(unittest.TestCase):
    def test_what_lies_there_keeps_the_take_in_its_slot(self):
        for start, stop in ((90.0, 101.0), (105.0, 106.0), (110.0, 130.0), (90.0, 130.0)):
            got = decide([take()], [laid(start, stop)], end())
            self.assertEqual(brief(got), [(0, LEAVE, 100.0, 116.5)])
            self.assertIn("lies there", got[0].why)
        near = [laid(90.0, 100.0, "a"), laid(116.5, 120.0, "b")]
        self.assertEqual(brief(decide([take()], near, end()))[0][1], PLACE)

    def test_only_the_last_bit_into_the_next_clip_is_cut(self):
        got = decide([take()], [laid(116.46, 130.0)], end())
        self.assertEqual(brief(got), [(0, PLACE, 100.0, 116.46)])
        self.assertIn("next begins", got[0].why)
        got = decide([take()], [laid(116.5 - JOIN - 0.001, 130.0)], end())
        self.assertEqual(got[0].act, LEAVE)
        # The clip before is never shortened instead.
        got = decide([take()], [laid(90.0, 100.01)], end())
        self.assertEqual(got[0].act, LEAVE)

    def test_two_songs_in_a_row_are_both_placed(self):
        ends = end() | end(116.499, 1)
        got = decide([take(116.499, slot=1), take()], [], ends)
        self.assertEqual(brief(got), [(0, PLACE, 100.0, 116.499), (1, PLACE, 116.499, 132.999)])

    def test_two_takes_of_one_place_both_stay(self):
        ends = end() | end(101.0, 1) | end(200.0, 2)
        got = decide([take(), take(101.0, slot=1), take(200.0, slot=2)], [], ends)
        self.assertEqual([(v.take.slot, v.act) for v in got], [(2, PLACE), (0, LEAVE), (1, LEAVE)])
        self.assertIn("slot 2", got[1].why)
        self.assertIn("slot 1", got[2].why)

    def test_a_take_that_cannot_be_placed_is_no_rival(self):
        unsure = take(slot=1, name=f"{SONG} @100 unsure")
        got = decide([take(), unsure], [], end())
        self.assertEqual([v.act for v in got], [PLACE, LEAVE])

    def test_a_copy_that_lies_there_leaves_only_the_slot(self):
        copy = laid(100.00000008, 116.50000008, file="/takes/0.wav")
        self.assertEqual(decide([take()], [copy], end())[0].act, EMPTY)
        short = laid(100.0, 114.0, file="/takes/0.wav")
        got = decide([take()], [short], end())[0]
        self.assertEqual((got.act, got.why), (LEAVE, "a copy of it lies there with another end"))
        both = decide([take()], [copy, short], end())[0]
        self.assertEqual(both.act, LEAVE)
        for replace in (False, True):
            over = decide([take()], [copy, laid(90.0, 101.0)], end(), replace)[0]
            self.assertEqual((over.act, over.changes), (LEAVE, ()))
            self.assertIn("'Vox 1' over it", over.why)


class WholeBeats(unittest.TestCase):
    """A take whose marker stands on a beat: its old loop's end, or a cut?"""

    def act(self, a_take, ends=None, there=()):
        return decide([a_take], list(there), end() if ends is None else ends)[0]

    def test_it_stays_unless_something_else_ends_it_there(self):
        whole = take(beats=16.0)
        self.assertEqual(self.act(whole).act, LEAVE)
        self.assertIn("whole beat", self.act(whole).why)
        self.assertEqual(self.act(whole, end(jump=116.4)).act, LEAVE, "a jump after it")
        self.assertEqual(self.act(whole, end(jump=116.0)).act, PLACE, "cut at the jump")
        self.assertEqual(self.act(whole, end(jump=112.0)).act, PLACE)
        self.assertEqual(self.act(whole, there=[laid(116.0, 120.0)]).act, PLACE, "at a join")
        self.assertEqual(self.act(take(beats=16.0, looping=True)).act, PLACE, "not known yet")

    def test_its_copy_that_lies_there_is_finished(self):
        copy = laid(100.0, 116.0, file="/takes/0.wav")
        self.assertEqual(self.act(take(beats=16.0), there=[copy]).act, EMPTY)


def rests(changes):
    return [(c.clip.ref, *c.kept) for c in changes]


class Replacing(unittest.TestCase):
    """``--replace-old``: a take over what lies in its range."""

    def act(self, takes, there, ends):
        return decide(takes, there, ends, replace=True)

    def test_each_clip_in_its_range_is_named_with_what_stays_of_it(self):
        there = [
            laid(0.0, 100.0, "before"),
            laid(90.0, 100.5, "in"),
            laid(101.0, 102.0, "inside"),
            laid(110.0, 130.0, "out"),
            laid(116.5, 120.0, "after"),
        ]
        (got,) = self.act([take()], there, end())
        self.assertEqual((got.act, got.start, got.end), (PLACE, 100.0, 116.5))
        want = [("in", (90.0, 100.0)), ("inside",), ("out", (116.5, 130.0))]
        self.assertEqual(rests(got.changes), want)
        (got,) = self.act([take()], [laid(90.0, 130.0)], end())
        self.assertEqual(rests(got.changes), [("x", (90.0, 100.0), (116.5, 130.0))])
        near = laid(100.0 - SAME / 2, 116.5 + SAME / 2)
        self.assertEqual(overwritten([near], 100.0, 116.5)[0].kept, ())

    def test_a_take_left_for_another_reason_replaces_nothing(self):
        there = [laid(90.0, 130.0)]
        unsure = take(name=f"{SONG} @100 unsure")
        rivals = [take(), take(101.0, slot=1)]
        for takes, ends in (
            ([unsure], end()),
            ([take()], {}),
            ([take()], end(doubt="why")),
            ([take(beats=16.0)], end()),
            (rivals, end() | end(101.0, 1)),
        ):
            for got in self.act(takes, there, ends):
                self.assertEqual((got.act, got.changes), (LEAVE, ()))
        half = laid(100.0, 114.0, file="/takes/0.wav")
        self.assertEqual(self.act([take()], [half], end())[0].act, LEAVE)

    def test_without_an_order_neither_goes_over_the_other(self):
        ends = end() | end(101.0, 1)
        for made in (10.0, None):
            for one, other in ((10.0, made), (made, 10.0)):
                takes = [take(made=one), take(101.0, slot=1, made=other)]
                got = self.act(takes, [], ends)
                self.assertEqual([v.act for v in got], [LEAVE, LEAVE])
                there = [laid(90.0, 130.0, made=other)]
                self.assertEqual(self.act([take(made=one)], there, end())[0].act, LEAVE)
        self.assertEqual(self.act([take(made=None)], [], end())[0].act, PLACE)

    def test_the_hubs_log_says_when_a_take_was_recorded_before_its_file_does(self):
        # The file of the second one waited since before the first was made.
        ends = {**end(), **end(101.0, 1)}
        for (key, entry), since in zip(list(ends.items()), (50_000, 60_000), strict=True):
            ends[key] = entry._replace(ran=(since, since + 9_000))
        takes = [take(), take(101.0, slot=1, made=5.0)]
        self.assertEqual([v.take.slot for v in self.act(takes, [], ends)], [0, 1])
        for made, want in ((49.9, PLACE), (50.0, LEAVE), (50.1, LEAVE)):
            (got,) = self.act([take()], [laid(90.0, 130.0, made=made)], ends)
            self.assertEqual(got.act, want, made)

    def test_a_clip_that_was_a_take_is_as_old_as_the_log_says(self):
        # Its helper track had recorded nothing for hours: its file is older
        # than the take in the slot, its recording is not.
        name = f"{SONG} @100.0"
        event = {(OTHER_HELPER, 0, SONG, 100.0): End(None, 1.0, None, (40_000, 50_000))}
        mine = {(HELPER, 0, SONG, 101.0): End(None, 1.0, None, (20_000, 30_000))}
        clip = dataclasses.replace(laid(100.0, 120.0, made=5.0), name=name)
        got = decide([take(101.0, made=15.0)], [clip], event | mine, replace=True)
        self.assertEqual(
            [(v.act, v.why[:26]) for v in got], [(LEAVE, "a later recording lies the")]
        )
        # A run on another helper track began at that very place too.
        early = {("Vox 3 REC take", 0, SONG, 100.0): End(None, 1.0, None, (10_000, 15_000))}
        for file, act, why in (
            ("/other.wav", LEAVE, "cannot be told"),
            ("D:\\Rec\\Vox 2 REC take 0007 [2026].wav", LEAVE, "a later recording"),
            ("D:\\Rec\\Vox 3 REC take 0002 [2026].wav", PLACE, ""),
        ):
            one = dataclasses.replace(clip, file=file)
            got = decide([take(101.0, made=15.0)], [one], event | mine | early, replace=True)
            self.assertEqual(got[0].act, act, file)
            self.assertIn(why, got[0].why)
        # Two helper tracks of one run began together.
        both = {("Vox 3 REC take", 0, SONG, 100.0): End(None, 1.0, None, (40_000, 50_000))}
        got = decide([take(101.0, made=15.0)], [clip], event | mine | both, replace=True)
        self.assertIn("a later recording", got[0].why)
        # A later take of the same helper track is not the one of this file.
        event[OTHER_HELPER, 1, SONG, 100.0] = End(None, 1.0, None, (10_000, 15_000))
        got = decide([take(101.0, made=15.0)], [clip], event | mine, replace=True)
        self.assertEqual(got[0].act, PLACE)

    def both(self, second, its, clip):
        """A take of 30 s on the other helper, then ``second`` at 60 s in the
        slot of a rehearsal's ``clip``, which the log takes for it: the acts
        of both."""
        first = take(beats=14.5, helper=OTHER_HELPER, file="/takes/first.wav")
        ends = {
            (OTHER_HELPER, 0, SONG, 100.0): End(None, 1.0, None, (30_000, 39_000)),
            (HELPER, 0, SONG, 100.0): End(None, 1.0, None, (60_000, 69_000))._replace(**its),
        }
        clip = dataclasses.replace(clip, name=f"{SONG} @100.0")
        got = decide([first, second], [clip], ends, replace=True)
        return {v.take.file: v.act for v in got}

    def test_a_clip_is_no_take_that_still_waits_in_its_slot(self):
        clip = laid(100.0, 116.5, file="/Vox 1 REC take 0001.wav", made=5.0)
        quiet, unsure = {"quiet": -60.0}, {"doubt": "why"}
        for its, act in (({}, PLACE), (quiet, SILENT), (unsure, LEAVE)):
            got = self.both(take(beats=12.5), its, clip)
            self.assertEqual(got, {"/takes/first.wav": PLACE, "/takes/0.wav": act})

    def test_a_copy_that_a_stopped_run_left_is_as_young_as_its_take(self):
        copy = laid(100.0, 112.5, file="/takes/0.wav", made=5.0)
        got = self.both(take(beats=12.5, made=5.0), {}, copy)
        self.assertEqual(got, {"/takes/first.wav": LEAVE, "/takes/0.wav": EMPTY})

    def test_a_take_of_no_known_age_makes_no_clip_older(self):
        # Two helper tracks began another run there: whose is not told.
        runs = {
            (helper, 0, SONG, 100.0): End(None, 1.0, None, ran)
            for helper, ran in ((HELPER, (20_000, 1)), (OTHER_HELPER, (21_000, 1)))
        }
        clip = dataclasses.replace(laid(100.0, 120.0, made=5.0), name=f"{SONG} @100.0")
        known = {(HELPER, 1, SONG, 101.0): End(None, 1.0, None, (30_000, 39_000))}
        aged = take(101.0, slot=1)
        ageless = take(300.0, slot=2, made=None)
        for takes in ([aged], [aged, ageless]):
            got = decide(takes, [clip], runs | known | end(300.0, 2), replace=True)
            self.assertIn("cannot be told", next(v.why for v in got if v.take is aged))

    def test_the_last_bit_into_the_next_clip_is_still_cut(self):
        (got,) = self.act([take()], [laid(116.46, 130.0)], end())
        self.assertEqual((got.end, got.changes), (116.46, ()))

    def test_the_second_take_finds_what_the_first_left(self):
        takes = [take(200.0, slot=1), take()]
        first, second = self.act(takes, [laid(90.0, 300.0)], end() | end(200.0, 1))
        self.assertEqual(rests(first.changes), [("x", (90.0, 100.0), (116.5, 300.0))])
        self.assertEqual(second.changes[0].clip.start, 116.5)
        self.assertEqual(second.changes[0].kept, ((116.5, 200.0), (216.5, 300.0)))

    def test_two_plans_are_the_same_only_with_the_same_clips_and_rests(self):
        def plan(*clips, stop=116.5):
            return overwritten(list(clips), 100.0, stop)

        there = laid(90.0, 130.0)
        self.assertTrue(same_changes(plan(there), plan(laid(90.0, 130.000001, "other"))))
        self.assertTrue(same_changes((), ()))
        for now in (
            plan(),
            plan(there, laid(101.0, 102.0)),
            plan(there, stop=116.4),
            plan(laid(100.0, 130.0)),
            plan(laid(90.0, 130.1)),
            plan(laid(90.0, 130.0, file="/else.wav")),
        ):
            self.assertFalse(same_changes(plan(there), now))


class Silent(unittest.TestCase):
    def test_a_take_in_which_nobody_sang_counts_for_nothing(self):
        sung, round_2 = take(made=10.0), take(slot=1, made=20.0)
        ends = {**end(), **end(slot=1)}
        got = decide([sung, round_2], [], ends, replace=True)
        self.assertEqual([(v.take.slot, v.act) for v in got], [(0, PLACE), (1, PLACE)])
        key = (HELPER, 1, SONG, 100.0)
        ends[key] = ends[key]._replace(quiet=-52.9, doubt="the hub was not sure")
        for replace in (False, True):
            got = decide([sung, round_2], [], ends, replace)
            self.assertEqual(brief(got), [(0, PLACE, 100.0, 116.5), (1, SILENT, None, None)])
            self.assertEqual(got[1].why, "nobody sang in it, -52.9 LUFS at most")

    def test_also_one_whose_start_is_not_sure(self):
        ends = {key: e._replace(quiet=-70.0) for key, e in end().items()}
        got = decide([take(name=f"{SONG} @100.0 unsure")], [], ends)
        self.assertEqual([v.act for v in got], [SILENT])
        got = decide([take(name=f"{SONG} @?"), take(name="mine")], [], ends)
        self.assertEqual([v.act for v in got], [LEAVE, LEAVE])


class ReadBack(unittest.TestCase):
    before = (laid(0.0, 50.0, "a"), laid(116.5, 130.0, "b"))

    def why(self, *after):
        return misplaced(self.before, after, take(), 100.0, 116.5)

    def test_one_new_clip_at_its_place_and_nothing_else(self):
        a, b = self.before
        copy = laid(100.00000008, 116.5, "new", "/takes/0.wav")
        self.assertIsNone(self.why(a, copy, b))
        for after, word in (
            ((a, b), "0 new clips"),
            ((a, copy, laid(1.0, 2.0, "new2"), b), "2 new clips"),
            ((copy, b), "gone"),
            ((a, copy, laid(117.0, 130.0, "b")), "changed its place"),
            ((laid(0.0, 49.0, "a"), copy, b), "changed its place"),
            ((a, laid(100.0, 116.5, "new"), b), "another file"),
            ((a, laid(100.001, 116.5, "new", "/takes/0.wav"), b), "the copy lies"),
            ((a, laid(100.00002, 116.5, "new", "/takes/0.wav"), b), "the copy lies"),
            ((a, laid(100.0, 115.0, "new", "/takes/0.wav"), b), "the copy lies"),
        ):
            with self.subTest(word=word):
                self.assertIn(word, self.why(*after))

    def test_what_a_take_replaces_reads_back_as_planned(self):
        there = [laid(90.0, 130.0, "a"), laid(200.0, 210.0, "b")]
        changes = overwritten(there, 100.0, 116.5)
        copy = laid(100.0, 116.5, "new", "/takes/0.wav")
        left, right, b = laid(90.0, 100.0, "a"), laid(116.5, 130.0, "r"), there[1]

        def why(*after, changes=changes):
            return misplaced(there, after, take(), 100.0, 116.5, changes)

        self.assertIsNone(why(left, copy, right, b))
        # Live may as well make both parts anew, or keep the right one.
        self.assertIsNone(why(laid(90.0, 100.0, "l"), copy, laid(116.5, 130.0, "a"), b))
        for after, word in (
            ((left, copy, b), "no clip lies from 116.500 to 130.000"),
            ((laid(90.0, 99.0, "a"), copy, right, b), "no clip lies from 90.000 to 100.000"),
            ((left, copy, laid(116.5, 130.0, "r", "/else.wav"), b), "no clip lies"),
            ((left, right, b), "0 new clips"),
            ((left, copy, right), "gone"),
            ((left, copy, right, laid(117.0, 118.0, "more"), b), "2 new clips"),
            ((left, laid(100.0, 116.0, "new", "/takes/0.wav"), right, b), "the copy lies"),
        ):
            with self.subTest(word=word):
                self.assertIn(word, why(*after))
        inside = [laid(101.0, 102.0, "a"), there[1]]
        gone = overwritten(inside, 100.0, 116.5)
        self.assertIsNone(misplaced(inside, [copy, b], take(), 100.0, 116.5, gone))
        still = misplaced(inside, [inside[0], copy, b], take(), 100.0, 116.5, gone)
        self.assertIn("still lies from 101.000", still)


if __name__ == "__main__":
    unittest.main()
