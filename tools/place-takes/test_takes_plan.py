"""What happens to a take (#299): the pure decisions."""

import unittest

from takes_log import End
from takes_plan import EMPTY, JOIN, LEAVE, PLACE, Laid, Take, decide, misplaced, span_of

HELPER = "Vox 1 REC take"
SONG = "001 One"


def take(start=100.0, beats=16.5, slot=0, name=None, **fields):
    fields.setdefault("file", f"/takes/{slot}.wav")
    return Take(
        slot,
        {"$ref": f"slot{slot}"},
        {"$ref": f"clip{slot}"},
        f"{SONG} @{start}" if name is None else name,
        audio=fields.pop("audio", True),
        recording=fields.pop("recording", False),
        end_marker=beats,
        **fields,
    )


def end(start=100.0, slot=0, jump=None, beats=1.0, doubt=None):
    return {(HELPER, slot, SONG, start): End(jump, beats, doubt)}


def laid(start, stop, ref="x", file="/other.wav"):
    return Laid(ref, "Vox 1", start, stop, file)


def brief(verdicts):
    return [(v.take.slot, v.act, v.start, v.end) for v in verdicts]


class Alone(unittest.TestCase):
    def span(self, a_take, ends=None):
        return span_of(HELPER, a_take, end() if ends is None else ends)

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
            got = decide(HELPER, [take()], [laid(start, stop)], end())
            self.assertEqual(brief(got), [(0, LEAVE, 100.0, 116.5)])
            self.assertIn("lies there", got[0].why)
        near = [laid(90.0, 100.0, "a"), laid(116.5, 120.0, "b")]
        self.assertEqual(brief(decide(HELPER, [take()], near, end()))[0][1], PLACE)

    def test_only_the_last_bit_into_the_next_clip_is_cut(self):
        got = decide(HELPER, [take()], [laid(116.46, 130.0)], end())
        self.assertEqual(brief(got), [(0, PLACE, 100.0, 116.46)])
        self.assertIn("next begins", got[0].why)
        got = decide(HELPER, [take()], [laid(116.5 - JOIN - 0.001, 130.0)], end())
        self.assertEqual(got[0].act, LEAVE)
        # The clip before is never shortened instead.
        got = decide(HELPER, [take()], [laid(90.0, 100.01)], end())
        self.assertEqual(got[0].act, LEAVE)

    def test_two_songs_in_a_row_are_both_placed(self):
        ends = end() | end(116.499, 1)
        got = decide(HELPER, [take(116.499, slot=1), take()], [], ends)
        self.assertEqual(brief(got), [(0, PLACE, 100.0, 116.499), (1, PLACE, 116.499, 132.999)])

    def test_two_takes_of_one_place_both_stay(self):
        ends = end() | end(101.0, 1) | end(200.0, 2)
        got = decide(HELPER, [take(), take(101.0, slot=1), take(200.0, slot=2)], [], ends)
        self.assertEqual([(v.take.slot, v.act) for v in got], [(2, PLACE), (0, LEAVE), (1, LEAVE)])
        self.assertIn("slot 2", got[1].why)
        self.assertIn("slot 1", got[2].why)

    def test_a_take_that_cannot_be_placed_is_no_rival(self):
        unsure = take(slot=1, name=f"{SONG} @100 unsure")
        got = decide(HELPER, [take(), unsure], [], end())
        self.assertEqual([v.act for v in got], [PLACE, LEAVE])

    def test_a_copy_that_lies_there_leaves_only_the_slot(self):
        copy = laid(100.00000008, 116.50000008, file="/takes/0.wav")
        self.assertEqual(decide(HELPER, [take()], [copy], end())[0].act, EMPTY)
        short = laid(100.0, 114.0, file="/takes/0.wav")
        got = decide(HELPER, [take()], [short], end())[0]
        self.assertEqual((got.act, got.why), (LEAVE, "a copy of it lies there with another end"))
        both = decide(HELPER, [take()], [copy, short], end())[0]
        self.assertEqual(both.act, LEAVE)


class WholeBeats(unittest.TestCase):
    """A take whose marker stands on a beat: its old loop's end, or a cut?"""

    def act(self, a_take, ends=None, there=()):
        return decide(HELPER, [a_take], list(there), end() if ends is None else ends)[0]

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


if __name__ == "__main__":
    unittest.main()
