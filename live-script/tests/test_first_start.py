"""The silent first start after a load of the set (#304): the rule on a song
that starts at its start marker as Live does, and the surface that serves
nobody while it runs."""

import logging
import shutil
import tempfile
import time
import unittest
import unittest.mock

import _paths
import FohMixer
import site_builder
from c_instance import CInstance
from FohMixer import Config
from FohMixer import surface as surface_module
from FohMixer.first_start import (
    CALM_AGAIN_S,
    CALM_S,
    GIVE_UP_S,
    LOST_S,
    MAX_GAP_S,
    PLAY_S,
    SETTLE_S,
    FirstStart,
)
from FohMixer.lom.errors import OpError

LAST = 94202.625
SILENT = LAST + 1.0
TICK = 0.03


class LiveSong:
    """What the rule touches, as the real Live 12.4.16 does it: a start
    begins at the start marker, a stop leaves both where they are."""

    def __init__(self):
        self.is_playing = False
        self.record_mode = False
        self.last_event_time = LAST
        self.start_time = 16791.0
        self.current_song_time = 16815.25
        self.calls = []
        self.fail = None

    def start_playing(self):
        self.calls.append(("start", self.start_time))
        if self.fail == "start":
            raise RuntimeError("no start")
        self.is_playing = True
        self.current_song_time = self.start_time

    def stop_playing(self):
        self.calls.append(("stop", self.current_song_time))
        if self.fail == "stop":
            raise RuntimeError("no stop")
        self.is_playing = False

    def place(self):
        return (self.start_time, self.current_song_time)


class LateSong(LiveSong):
    """A Live that shows a playhead written while it stands only from the
    second tick after (seen on the PC, 23.12.2026)."""

    LATE_TICKS = 2

    def __init__(self):
        self._at = 0.0
        self._coming = []
        super().__init__()
        self.settle()

    @property
    def current_song_time(self):
        return self._at

    @current_song_time.setter
    def current_song_time(self, value):
        if self.is_playing:
            self._at, self._coming = value, []
        else:
            self._coming = [self.LATE_TICKS, value]

    def settle(self):
        while self._coming:
            self.a_tick()

    def a_tick(self):
        if self._coming:
            self._coming[0] -= 1
            if self._coming[0] <= 0:
                self._at, self._coming = self._coming[1], []


class Lines(logging.Handler):
    def __init__(self):
        super().__init__()
        self.lines = []

    def emit(self, record):
        self.lines.append(record.getMessage())


class FirstStartCase(unittest.TestCase):
    """A song, a silent start on it, and ticks by hand."""

    def setUp(self):
        self.song = LiveSong()
        self.saved = self.song.place()
        log = logging.getLogger(f"test-first-start.{self.id()}")
        log.propagate = False
        log.setLevel(logging.WARNING)
        self.handler = Lines()
        log.handlers = [self.handler]
        self.now = 100.0
        self.first = FirstStart(lambda: self.song, log)

    def tick(self, seconds=TICK):
        """One tick after ``seconds``, the song runs on meanwhile; whether the
        tick belongs to the silent start."""
        self.now += seconds
        if self.song.is_playing:
            self.song.current_song_time += seconds * 95.0 / 60.0
        return self.first.step(self.now)

    def until(self, condition, limit_s=60.0):
        """Ticks until ``condition()``; how long it took."""
        began = self.now
        while not condition():
            self.assertLess(self.now - began, limit_s, "never came")
            self.tick()
        return self.now - began

    def play(self):
        self.until(lambda: self.song.is_playing)

    def finish(self):
        return self.until(lambda: self.first.done)


class FirstStartTest(FirstStartCase):
    def test_a_calm_live_plays_behind_the_last_event_and_goes_back(self):
        self.assertFalse(self.tick())
        waited = self.until(lambda: self.song.is_playing)
        self.assertAlmostEqual(waited, CALM_S + SETTLE_S, delta=3 * TICK)
        self.assertEqual(self.song.calls, [("start", SILENT)])
        played = self.until(lambda: not self.song.is_playing)
        self.assertAlmostEqual(played, PLAY_S, delta=2 * TICK)
        # The stop is let through before the playhead moves into a song.
        self.assertGreaterEqual(self.song.current_song_time, SILENT)
        self.assertFalse(self.first.done)
        self.assertAlmostEqual(self.finish(), SETTLE_S, delta=2 * TICK)
        self.assertEqual([call[0] for call in self.song.calls], ["start", "stop"])
        self.assertFalse(self.song.is_playing)
        self.assertEqual(self.song.place(), self.saved)
        self.assertEqual(len(self.handler.lines), 1)
        self.assertIn("played 2 s at beat 94203.6", self.handler.lines[0])
        # Once per load: nothing more, whatever comes.
        for _ in range(500):
            self.assertFalse(self.tick())
        self.assertEqual(len(self.song.calls), 2)
        self.assertEqual(len(self.handler.lines), 1)

    def test_a_live_still_busy_loading_is_waited_for(self):
        self.tick()
        for _ in range(4):
            self.until(lambda began=self.now: self.now - began > CALM_S / 2)
            self.tick(MAX_GAP_S * 1.5)
        self.assertEqual(self.song.calls, [])
        waited = self.until(lambda: self.song.is_playing)
        self.assertAlmostEqual(waited, CALM_S + SETTLE_S, delta=3 * TICK)

    def test_the_pauses_of_a_load_are_not_its_end(self):
        """The stalls over 200 ms of the band set's load after a boot of the
        PC, seconds after the script's start (23.12.2026); 16 s lie between
        two of them, and Live's memory grew until the last."""
        stalls = [8.0, 14.0, 19.0, 28.0, 44.0, 47.0, 53.0, 58.0, 63.0]
        began = self.now
        for at in stalls:
            self.until(lambda at=at: self.now - began >= at - 0.25)
            self.assertFalse(self.tick(0.25))
        self.assertEqual(self.song.calls, [])
        waited = self.until(lambda: self.song.is_playing)
        self.assertAlmostEqual(waited, CALM_S + SETTLE_S, delta=3 * TICK)

    def test_the_ticks_of_its_own_start_are_its_own(self):
        """Nobody is served from the moved place to the tick after the place
        is back, so nobody hears of it; before and after everybody is."""
        while self.song.place() == self.saved:
            before = self.tick()
        self.assertTrue(before, "the tick that moved the place")
        while not self.first.done:
            self.assertTrue(self.tick())
        self.assertEqual(self.song.place(), self.saved)
        self.assertFalse(self.tick())

    def late(self):
        """A Live that shows a written playhead late; its ticks."""
        self.song = LateSong()
        self.saved = self.song.place()

        def tick():
            self.song.a_tick()
            return self.tick()

        return tick

    def test_nobody_is_served_before_live_shows_the_place_back(self):
        """The hub read the place behind the last event and then the saved
        one, took that for a song start and wrote the song's key again."""
        tick = self.late()
        played = False
        for _ in range(int((CALM_S + PLAY_S + 4 * SETTLE_S) / TICK)):
            own = tick()
            played = played or self.song.is_playing
            if not own:
                self.assertEqual(self.song.place(), self.saved)
        self.assertTrue(played)
        self.assertTrue(self.first.done)
        self.assertEqual(len(self.handler.lines), 1)

    def test_a_live_that_never_shows_the_place_back_is_served_again(self):
        tick = self.late()
        while not self.handler.lines:
            tick()
        self.song.LATE_TICKS = 10**6
        self.song.current_song_time = self.saved[1]
        written = self.now
        while tick():
            self.assertLess(self.now - written, 1.0, "never served again")
        self.assertAlmostEqual(self.now - written, SETTLE_S, delta=3 * TICK)
        self.assertTrue(self.first.done)
        self.assertEqual(len(self.handler.lines), 1)

    def test_the_script_going_while_the_place_comes_back_says_nothing_more(self):
        tick = self.late()
        while not self.handler.lines:
            tick()
        self.assertFalse(self.first.done)
        self.first.cancel()
        self.assertTrue(self.first.done)
        self.assertEqual(len(self.handler.lines), 1)
        self.song.settle()
        self.assertEqual(self.song.place(), self.saved)

    def test_a_live_never_calm_is_left_alone(self):
        self.tick()
        began = self.now
        while not self.first.done:
            self.assertFalse(self.tick(MAX_GAP_S * 1.5))
            self.assertLess(self.now - began, 2 * GIVE_UP_S, "never gave up")
        self.assertAlmostEqual(self.now - began, GIVE_UP_S, delta=2 * MAX_GAP_S)
        self.assertEqual(self.song.calls, [])
        self.assertIn("never calm", self.handler.lines[0])
        self.assertNotIn("did not go back", self.handler.lines[0])

    def test_a_save_during_the_wait_does_not_end_it(self):
        self.tick()
        # The longest measured: a save of the band set, 46 s.
        self.assertFalse(self.tick(46.0))
        self.play()
        self.assertEqual(self.song.calls, [("start", SILENT)])

    def test_somebody_playing_already_is_left_alone(self):
        self.tick()
        self.song.is_playing = True
        self.assertFalse(self.tick())
        self.assertTrue(self.first.done)
        self.assertEqual(self.song.calls, [])
        self.assertTrue(self.song.is_playing)
        self.assertEqual(self.song.start_time, self.saved[0])
        self.assertIn("plays already", self.handler.lines[0])

    def test_nothing_is_started_while_arrangement_record_is_on(self):
        self.song.record_mode = True
        while not self.first.done:
            self.tick()
            self.assertEqual(self.song.place(), self.saved)
        self.assertEqual(self.song.calls, [])
        self.assertIn("arrangement record is on", self.handler.lines[0])

    def test_a_place_chosen_while_it_plays_is_not_played(self):
        # Only the script's start makes Live play: in a prayer the song that
        # somebody chose would sound by itself.
        self.play()
        self.song.current_song_time = 80865.0
        self.tick()
        self.assertFalse(self.song.is_playing, "at once")
        self.finish()
        self.assertEqual([call[0] for call in self.song.calls], ["start", "stop"])
        # There they left it, and there the next press of play begins.
        self.assertEqual(self.song.start_time, 80865.0)
        self.assertLess(self.song.current_song_time, 80865.1)
        self.assertEqual(len(self.handler.lines), 1)
        self.assertIn("chose another place meanwhile, stopped there", self.handler.lines[0])

    def test_a_start_marker_somebody_moved_stays(self):
        self.play()
        self.song.start_time = 34412.5
        self.song.current_song_time = 34413.25
        self.finish()
        self.assertEqual(self.song.start_time, 34412.5)
        self.assertFalse(self.song.is_playing)

    def test_a_place_chosen_in_a_live_stopped_meanwhile_stays(self):
        # No second stop: it would jump to the set's start.
        self.play()
        self.song.is_playing = False
        self.song.current_song_time = 34412.0
        self.finish()
        self.assertEqual([call[0] for call in self.song.calls], ["start"])
        self.assertEqual(self.song.place(), (34412.0, 34412.0))

    def test_a_start_marker_moved_before_the_start_starts_nothing(self):
        # Live starts at the marker: there a song would play through the PA.
        self.placed()
        self.song.start_time = 34412.0
        self.finish()
        self.assertEqual(self.song.calls, [])
        self.assertEqual(self.song.start_time, 34412.0)
        self.assertIn("somebody", self.handler.lines[0])

    def test_a_start_marker_moved_while_it_plays_stays(self):
        self.play()
        self.song.start_time = 34412.0
        self.finish()
        self.assertEqual([call[0] for call in self.song.calls], ["start", "stop"])
        self.assertEqual(self.song.start_time, 34412.0)
        self.assertIn("somebody", self.handler.lines[0])

    def test_arrangement_record_switched_on_while_it_plays_stops_it(self):
        self.play()
        self.song.record_mode = True
        self.tick()
        self.assertFalse(self.song.is_playing)
        self.finish()
        self.assertEqual(self.song.place(), self.saved)
        self.assertIn("arrangement record", self.handler.lines[0])

    def test_a_live_stopped_meanwhile_is_not_stopped_twice(self):
        # A stop while Live stands jumps to the set's start and runs what lies there.
        self.play()
        self.song.is_playing = False
        self.finish()
        self.assertEqual([call[0] for call in self.song.calls], ["start"])
        self.assertEqual(self.song.place(), self.saved)

    def test_a_failing_live_ends_it_with_a_line_and_the_place_back(self):
        self.song.fail = "start"
        self.finish()
        self.assertEqual(self.song.place(), self.saved)
        self.assertIn("failed", self.handler.lines[0])

    def test_a_failing_stop_never_moves_the_playing_playhead(self):
        self.play()
        self.song.fail = "stop"
        self.finish()
        self.assertIn("failed", self.handler.lines[0])
        self.assertTrue(self.song.is_playing)
        self.assertGreaterEqual(self.song.current_song_time, SILENT)
        self.assertEqual(self.song.start_time, self.saved[0])
        self.assertEqual(len(self.handler.lines), 1)

    def placed(self):
        self.until(lambda: self.song.start_time == SILENT)
        self.assertEqual(self.song.calls, [])

    def test_a_song_started_before_the_start_is_left_alone(self):
        self.placed()
        self.song.is_playing = True
        self.song.current_song_time = 80865.0
        self.finish()
        self.assertEqual(self.song.calls, [])
        self.assertTrue(self.song.is_playing)
        self.assertEqual(self.song.start_time, self.saved[0])

    def test_a_playhead_moved_before_the_start_stays(self):
        self.placed()
        self.song.current_song_time = 80865.0
        self.finish()
        self.assertEqual(self.song.calls, [])
        self.assertEqual(self.song.place(), (self.saved[0], 80865.0))

    def test_arrangement_record_switched_on_before_the_start_stops_it(self):
        self.placed()
        self.song.record_mode = True
        self.finish()
        self.assertEqual(self.song.calls, [])
        self.assertEqual(self.song.place(), self.saved)

    def test_a_press_of_play_right_after_the_stop_begins_at_the_start_marker(self):
        # At the silent place they would hear nothing.
        self.play()
        self.until(lambda: not self.song.is_playing)
        self.song.start_playing()
        self.tick()
        self.assertTrue(self.first.done)
        self.assertTrue(self.song.is_playing)
        self.assertEqual(self.song.place(), (self.saved[0], self.saved[0]))
        self.assertIn("somebody pressed play meanwhile", self.handler.lines[0])
        self.assertEqual([call[0] for call in self.song.calls], ["start", "stop", "start"])

    def test_a_press_of_play_after_a_stop_live_showed_late_is_somebodys(self):
        self.play()
        stops = []
        self.song.stop_playing = lambda: stops.append(self.now)
        self.until(lambda: stops)
        self.tick()
        self.song.is_playing = False
        self.tick()
        self.song.start_playing()
        self.tick()
        self.assertTrue(self.song.is_playing)
        self.assertEqual(self.song.place(), (self.saved[0], self.saved[0]))
        self.assertIn("somebody pressed play", self.handler.lines[0])

    def test_a_song_started_elsewhere_right_after_the_stop_is_left_alone(self):
        self.play()
        self.until(lambda: not self.song.is_playing)
        self.song.is_playing = True
        self.song.current_song_time = 80865.0
        self.finish()
        self.assertTrue(self.song.is_playing)
        self.assertGreater(self.song.current_song_time, 80865.0)
        self.assertEqual(self.song.start_time, self.saved[0])
        self.assertIn("somebody uses Live", self.handler.lines[0])

    def test_a_live_that_does_not_stop_is_left_where_it_is(self):
        # Nobody pressed play: the start marker's song must not begin.
        self.play()
        self.song.stop_playing = lambda: None
        self.finish()
        self.assertGreaterEqual(self.song.current_song_time, SILENT)
        self.assertEqual(self.song.start_time, self.saved[0])
        self.assertIn("did not stop", self.handler.lines[0])

    def test_the_script_going_meanwhile_stops_its_own_start(self):
        self.play()
        self.first.cancel()
        self.assertFalse(self.song.is_playing)
        self.assertTrue(self.first.done)
        # The marker goes back; the playhead stays while the stop is under way.
        self.assertEqual(self.song.start_time, self.saved[0])
        self.assertGreaterEqual(self.song.current_song_time, SILENT)
        self.first.cancel()
        self.assertEqual(len(self.song.calls), 2)
        self.assertEqual(len(self.handler.lines), 1)
        self.assertIn("the script went", self.handler.lines[0])

    def test_the_script_going_before_the_start_puts_the_place_back(self):
        self.placed()
        self.first.cancel()
        self.assertEqual(self.song.calls, [])
        self.assertEqual(self.song.place(), self.saved)

    def test_the_script_going_stops_its_start_also_at_a_place_just_chosen(self):
        self.play()
        self.song.current_song_time = 80865.0
        self.first.cancel()
        self.assertFalse(self.song.is_playing)
        self.assertEqual(self.song.place(), (80865.0, 80865.0))

    def test_a_failing_stop_does_not_hold_the_script_from_going(self):
        self.play()
        self.song.fail = "stop"
        self.first.cancel()
        self.assertTrue(self.first.done)
        self.assertIn("failed", self.handler.lines[0])

    def test_the_script_going_before_it_does_nothing(self):
        self.tick()
        self.first.cancel()
        self.assertTrue(self.first.done)
        self.assertEqual(self.song.calls, [])

    def test_a_press_of_play_before_the_start_begins_at_the_start_marker(self):
        self.placed()
        self.song.start_playing()
        self.tick()
        self.assertTrue(self.first.done)
        self.assertEqual(self.song.calls, [("start", SILENT)], "the script's own never came")
        self.assertEqual(self.song.place(), (self.saved[0], self.saved[0]))
        self.assertIn("somebody pressed play meanwhile", self.handler.lines[0])

    def test_a_press_of_play_with_arrangement_record_on_is_left_alone(self):
        # A jump would record over the song.
        self.placed()
        self.song.record_mode = True
        self.song.start_playing()
        self.finish()
        self.assertGreaterEqual(self.song.current_song_time, SILENT)
        self.assertEqual(self.song.start_time, self.saved[0])

    def test_a_playhead_moved_right_after_the_stop_stays(self):
        self.play()
        self.until(lambda: not self.song.is_playing)
        self.song.current_song_time = 80865.0
        self.finish()
        self.assertEqual(self.song.place(), (self.saved[0], 80865.0))
        self.assertIn("played 2 s", self.handler.lines[0])
        self.assertIn("somebody uses Live", self.handler.lines[0])

    def test_a_live_that_answers_nothing_ends_it_with_one_line(self):
        self.tick()
        del self.song.record_mode
        self.finish()
        self.assertEqual(self.song.calls, [])
        self.assertEqual(self.song.place(), self.saved)
        self.assertEqual(len(self.handler.lines), 1)

    def test_the_script_going_before_its_start_never_stops_a_playing_live(self):
        self.tick()
        self.song.is_playing = True
        self.first.cancel()
        self.assertEqual(self.song.calls, [])
        self.assertEqual(self.handler.lines, [])

    def test_the_script_going_never_stops_a_start_that_is_not_its_own(self):
        self.placed()
        self.song.is_playing = True
        self.first.cancel()
        self.assertEqual(self.song.calls, [])
        self.assertTrue(self.song.is_playing)

    def test_the_script_going_does_not_stop_a_standing_live(self):
        self.play()
        self.song.is_playing = False
        self.first.cancel()
        self.assertEqual([call[0] for call in self.song.calls], ["start"])


class OwedStartTest(FirstStartCase):
    """Live lost what the start prepared (#373): one more is owed, and made
    when the hub asks."""

    def setUp(self):
        super().setUp()
        self.finish()
        self.song.calls.clear()
        self.handler.lines.clear()

    def calm(self, seconds=CALM_AGAIN_S):
        began = self.now
        while self.now - began < seconds:
            self.assertFalse(self.tick())

    def refused(self):
        with self.assertRaises(OpError) as caught:
            self.first.ask()
        return caught.exception.detail

    def test_a_start_that_played_leaves_none_owed(self):
        self.calm()
        self.assertIsNone(self.first.owed)
        self.assertEqual(self.refused(), "none is owed")

    def test_a_short_stall_loses_nothing(self):
        self.tick(LOST_S)
        self.calm()
        self.assertIsNone(self.first.owed)

    def test_it_is_told_once_live_is_calm(self):
        # Told sooner, the hub's first ask would always be refused.
        self.tick(4.84)
        self.calm(CALM_AGAIN_S - 2 * TICK)
        self.assertIsNone(self.first.owed)
        self.calm(3 * TICK)
        self.assertEqual(self.first.owed, "Live stood still for 4.8 s")
        self.first.ask()
        # The next one no sooner.
        self.finish()
        self.tick()
        self.tick(4.84)
        self.assertIsNone(self.first.owed)

    def test_after_a_long_stall_it_is_made_again_when_asked(self):
        self.tick(4.84)
        # Never by itself: it costs blocks, and the hub hears the hall.
        self.calm(CALM_S * 2)
        self.assertEqual(self.song.calls, [])
        self.assertEqual(self.first.ask(), "Live stood still for 4.8 s")
        while not self.first.done:
            self.assertTrue(self.tick())
            if self.song.is_playing:
                self.assertIsNotNone(self.first.owed, "owed until it has played")
                self.assertEqual(self.refused(), "it is under way")
        self.assertEqual(self.song.calls[0], ("start", SILENT))
        self.assertEqual([call[0] for call in self.song.calls], ["start", "stop"])
        self.assertEqual(self.song.place(), self.saved)
        self.assertIsNone(self.first.owed)
        self.assertEqual(
            self.handler.lines,
            ["silent start again (Live stood still for 4.8 s): played 2 s at beat 94203.6"],
        )

    def test_a_live_not_calm_yet_is_not_started(self):
        self.tick(4.84)
        self.calm(CALM_AGAIN_S - 1.0)
        self.tick(MAX_GAP_S * 1.5)
        self.calm(CALM_AGAIN_S - 1.0)
        self.assertEqual(self.refused(), "Live is not calm yet")
        self.calm(1.0)
        self.first.ask()

    def test_a_playing_or_recording_live_is_left_alone(self):
        self.tick(4.84)
        self.calm()
        self.song.is_playing = True
        self.assertEqual(self.refused(), "Live plays")
        self.song.is_playing = False
        self.song.record_mode = True
        self.assertEqual(self.refused(), "arrangement record is on")
        self.assertIsNotNone(self.first.owed)
        self.assertEqual(self.song.calls, [])

    def test_a_song_started_right_after_the_ask_keeps_its_place(self):
        self.tick(4.84)
        self.calm()
        self.first.ask()
        self.song.is_playing = True
        self.song.current_song_time = 80865.0
        self.assertFalse(self.tick())
        self.assertLess(self.song.current_song_time, 80866.0)
        self.assertEqual(self.song.start_time, self.saved[0])
        self.assertEqual(self.song.calls, [])
        self.assertEqual(self.first.owed, "the one before: none, Live plays already")

    def test_one_that_somebody_broke_off_stays_owed(self):
        self.tick(4.84)
        self.calm()
        self.first.ask()
        self.play()
        self.song.current_song_time = 80865.0
        self.finish()
        self.assertFalse(self.song.is_playing)
        self.assertIn("somebody", self.first.owed)

    def asked(self):
        self.tick(4.84)
        self.calm()
        self.first.ask()
        self.play()

    def test_one_that_did_not_play_through_stays_owed(self):
        for name, happens in (
            ("stopped by hand", lambda: setattr(self.song, "is_playing", False)),
            ("a stall while it plays", lambda: self.tick(4.84)),
        ):
            with self.subTest(name):
                self.asked()
                happens()
                self.finish()
                self.calm(1.0)
                self.assertIsNotNone(self.first.owed)
                self.assertEqual(self.song.place(), self.saved)
                # The next one plays and leaves none.
                self.calm()
                self.first.ask()
                self.finish()
                self.assertIsNone(self.first.owed)

    def test_a_start_live_does_not_make_stays_owed(self):
        self.song.start_playing = lambda: None
        self.tick(4.84)
        self.calm()
        self.first.ask()
        self.finish()
        self.assertEqual(self.first.owed, "the one before: Live did not play on for it")
        self.assertEqual(self.song.place(), self.saved)

    def test_a_stall_after_it_played_loses_it_again(self):
        self.asked()
        self.until(lambda: not self.song.is_playing)
        self.tick(4.84)
        self.finish()
        self.assertEqual(self.first.owed, "Live stood still for 4.8 s")
        self.assertIn("played 2 s at beat 94203.6, lost again", self.handler.lines[0])

    def test_a_stall_as_the_place_goes_back_loses_it_again(self):
        self.asked()
        self.until(lambda: self.handler.lines)
        self.assertFalse(self.first.done)
        self.tick(4.84)
        self.assertTrue(self.first.done)
        self.calm(CALM_AGAIN_S + TICK)
        self.assertEqual(self.first.owed, "Live stood still for 4.8 s")

    def test_the_script_going_after_the_ask_starts_nothing(self):
        self.tick(4.84)
        self.calm()
        self.first.ask()
        self.first.cancel()
        self.assertEqual(self.song.calls, [])
        self.assertEqual(self.song.place(), self.saved)


class NoStartAtTheLoadTest(FirstStartCase):
    def test_a_load_whose_start_did_not_play_owes_one(self):
        self.tick()
        self.song.is_playing = True
        self.assertIsNone(self.first.owed, "the load's own may still come")
        self.tick()
        self.assertIsNone(self.first.owed, "told once Live is calm")
        # As calm as for the load's own: the load can still go on.
        waited = self.until(lambda: self.first.owed is not None)
        self.assertAlmostEqual(waited, CALM_S, delta=3 * TICK)
        self.assertEqual(self.first.owed, "the one before: none, Live plays already")
        self.song.is_playing = False
        self.tick(MAX_GAP_S * 1.5)
        self.until(lambda began=self.now: self.now - began > CALM_S / 2)
        with self.assertRaises(OpError) as caught:
            self.first.ask()
        self.assertEqual(caught.exception.detail, "Live is not calm yet")


class SurfaceFirstStartTest(unittest.TestCase):
    """The surface ticked by hand: it serves nobody during the silent start."""

    def setUp(self):
        self.log_dir = tempfile.mkdtemp(prefix="fohmixer-test-")
        self.addCleanup(shutil.rmtree, self.log_dir, True)
        saved = (Config.PORT, Config.LOG_DIR, Config.INSTANCE, Config.FIRST_START)
        self.addCleanup(self.restore, saved)
        Config.PORT = 0
        Config.LOG_DIR = self.log_dir
        Config.INSTANCE = "first"
        self.song = site_builder.build(_paths.FIXTURE)
        self.clock = time.monotonic()
        patcher = unittest.mock.patch.object(surface_module.time, "monotonic", lambda: self.clock)
        patcher.start()
        self.addCleanup(patcher.stop)

    @staticmethod
    def restore(saved):
        Config.PORT, Config.LOG_DIR, Config.INSTANCE, Config.FIRST_START = saved

    def surface(self, first_start):
        Config.FIRST_START = first_start
        surface = FohMixer.create_instance(CInstance(self.song))
        self.addCleanup(lambda: surface.connected and surface.disconnect())
        return surface

    def test_the_port_is_open_and_nobody_is_served_while_it_plays(self):
        surface = self.surface(True)
        self.assertTrue(surface.server.wait_bound(0), "no wait for the load")
        served = []
        reads = surface.server.poll_in
        surface.server.poll_in = lambda: (served.append(self.song.is_playing), reads())
        before = played = 0
        for _ in range(int((CALM_S + PLAY_S + 2 * SETTLE_S) / TICK) + 10):
            self.clock += TICK
            count = len(served)
            surface._on_timer()
            if self.song.is_playing:
                played += 1
                self.assertEqual(len(served), count)
            elif not played:
                before += len(served) - count
        self.assertGreater(before, CALM_S / TICK - 10, "served while it waits")
        self.assertGreater(played, PLAY_S / TICK - 5)
        self.assertNotIn(True, served)
        self.assertFalse(self.song.is_playing)
        count = len(served)
        self.clock += TICK
        surface._on_timer()
        self.assertEqual(len(served), count + 1, "served again")

    def heartbeats(self, surface, seconds):
        """What the heartbeats say meanwhile."""
        told = []
        surface.server.broadcast_heartbeat = told.append
        for _ in range(int(seconds / TICK)):
            self.clock += TICK
            surface._on_timer()
        return told

    def command(self, surface):
        command = {"target": "live_set", "name": "silent_start", "args": {}}
        return surface._run_command(command, None)

    def test_the_hub_hears_that_one_is_owed_and_asks_for_it(self):
        surface = self.surface(True)
        self.assertEqual(self.command(surface)["error"], "not now: none is owed")
        told = self.heartbeats(surface, CALM_S + PLAY_S + 3 * SETTLE_S + 1.0)
        self.assertFalse(any("start_owed" in data for data in told))
        self.clock += 4.84
        told = self.heartbeats(surface, CALM_AGAIN_S - 1.0)
        self.assertFalse(any("start_owed" in data for data in told), "not calm yet")
        self.heartbeats(surface, 1.5)
        told = self.heartbeats(surface, 1.5)
        self.assertTrue(told)
        self.assertTrue(all(data["start_owed"] is True for data in told))
        answer = self.command(surface)
        self.assertEqual(answer, {"ok": True, "data": "Live stood still for 4.9 s"})
        told = self.heartbeats(surface, PLAY_S + 3 * SETTLE_S + 1.0)
        self.assertTrue(told)
        self.assertFalse(any("start_owed" in data for data in told))

    def test_a_live_without_the_setting_makes_none(self):
        surface = self.surface(False)
        self.clock += 4.84
        told = self.heartbeats(surface, 1.0)
        self.assertFalse(any("start_owed" in data for data in told))
        answer = self.command(surface)
        self.assertEqual(answer["error"], "not now: this Live makes no silent start")

    def test_without_the_setting_the_port_is_open_at_once_and_nothing_plays(self):
        self.assertFalse(Config.FIRST_START, "off unless the installer writes it")
        surface = self.surface(False)
        self.assertTrue(surface.server.wait_bound(0))
        for _ in range(int((CALM_S + PLAY_S + 2 * SETTLE_S) / TICK) + 10):
            self.clock += TICK
            surface._on_timer()
            self.assertFalse(self.song.is_playing)

    def test_a_set_closed_meanwhile_is_stopped(self):
        surface = self.surface(True)
        for _ in range(int((CALM_S + SETTLE_S) / TICK) + 10):
            self.clock += TICK
            surface._on_timer()
        self.assertTrue(self.song.is_playing)
        surface.disconnect()
        self.assertFalse(self.song.is_playing)


if __name__ == "__main__":
    unittest.main()
