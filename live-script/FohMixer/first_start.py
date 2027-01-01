"""One silent start after each load of the set (#304), and again when Live lost
what it prepared (#373).

The first time playback starts beyond the furthest point reached since a load,
Live works through all automation up to there and misses audio blocks (33 to
42 on the band set, whichever song it was). So the script makes that start
itself: one beat behind the set's last event, where no clip, automation or
locator lies, for ``PLAY_S``. The surface serves nobody during the ticks of
the start (``step`` says which), so no rule of the hub hears a playing Live.

A change in the loaded set can throw all of that away: a track's input given
another channel holds Live's main thread for 4.85 s, and the next start misses
as many blocks as the first after a load (1.1.2027, #373). So after a stall of
``LOST_S`` a start is owed again, and after one that did not play through. It
costs blocks itself, so the hub, told once Live is calm (``owed``), says when
nothing of this Live is heard (``ask``, the command ``silent_start``); where
nothing was lost it costs none.

A start while Live still loads leaves a part of the blocks to the first song
(13 and 14 of about 50, 23.12.2026). Live stalls its main thread as long as it
loads: the last stall over 200 ms came 3 and 6 s before its memory stopped
growing. So it starts only once Live is calm, while Live stands and
arrangement record is off. The start marker (``start_playing`` begins there,
not at the playhead) and the playhead go back. Each outcome is one log line.

Somebody can use Live meanwhile. While the script's own start plays, a place
somebody chooses would sound by itself, so Live is stopped there, and whoever
pressed play presses it once more. A start somebody made before or after it is
theirs: at the silent place nothing would sound, so it goes where the start
marker stood; anywhere else it is left alone.
``Config.FIRST_START`` switches it on. Runs on Live's main thread only.
"""

import math

from .lom.errors import OpError

# Live is calm after this long without a tick gap over MAX_GAP_S: during a load
# the pauses between such gaps were up to 16 s (14 loads, 23.12.2026).
CALM_S = 30.0
MAX_GAP_S = 0.2
# Not calm by then (the slowest load took under 4 minutes): no start, so that
# none comes long after, in the middle of somebody's work.
GIVE_UP_S = 600.0
# As measured: 2 s took every missed block (#304).
PLAY_S = 2.0
# Live takes a new place and a stop in a moment of its own: between moving the
# playhead and the start, and between the stop and moving it back (moved while
# the stop is under way, a piece of a song could sound). Also the longest wait
# for Live to show the place back: a hub that read the old place first took the
# saved one for a song start and wrote its key (23.12.2026).
SETTLE_S = 0.3
# How far (beats) a place read back may be from the one set; the last event is
# a whole beat away.
TOLERANCE = 0.1
# A stall this long may have thrown the preparation away. Measured: 1.7 s did
# not, 4.8 s did (31.12.2026).
LOST_S = 2.0
# How long Live must be calm before a start it is asked for, once one has
# played since the load; before it, the load can still go on (``CALM_S``).
CALM_AGAIN_S = 5.0


PLAYS = "none, Live plays already"
USED = "somebody uses Live meanwhile, left alone"
CHOSE = "somebody chose another place meanwhile, stopped there"


class FirstStart:
    """``song`` gives the Song; ``step`` is called each tick until ``done``."""

    def __init__(self, song, log):
        self._song = song
        self._log = log
        self._phase = self._wait
        self._since = None
        self._now = None
        self._began = None
        self._calm = None
        # Why a start is owed, or None; whether the hub is told of it; and
        # what it is called in the log.
        self._owed = None
        self._due = False
        self._title = "first start after the load"
        # Whether the last one played through, whether any did since the load,
        # and the stall since, if any.
        self._played = False
        self._loaded = False
        self._lost = None
        self._saved = None
        self._silent = None
        self._what = None
        # Whether Live stood since the script's stop.
        self._stood = False

    @property
    def done(self):
        return self._phase is None

    @property
    def owed(self):
        """Why one more start is owed, or None; told from the time Live is
        calm enough for it until it has played."""
        return self._owed if self._due else None

    def step(self, now):
        """One tick at ``now`` (``time.monotonic()`` seconds); whether it is the
        silent start's own: until Live shows the place back."""
        gap = 0.0 if self._now is None else now - self._now
        if self._now is None or gap > MAX_GAP_S:
            self._calm = now
        self._now = now
        if gap > LOST_S:
            self._lost = f"Live stood still for {gap:.1f} s"
            if self.done or self._phase == self._arrive:
                self._owed = self._lost
        if self._owed is None:
            self._due = False
        elif self._is_calm():
            self._due = True
        own = self._saved is not None and not self.done
        if self._phase is not None:
            try:
                self._phase(self._song(), now)
            except Exception as e:  # noqa: BLE001 - logged; the hub must be served
                self._finish(f"failed: {e}")
        return own or (self._saved is not None and not self.done)

    def ask(self):
        """The hub asks for the owed start: nothing of this Live is heard now.
        Why it is owed; an ``OpError`` when it cannot be now."""
        if self._owed is None:
            raise OpError("not now", "none is owed")
        if not self.done:
            raise OpError("not now", "it is under way")
        song = self._song()
        if song.is_playing:
            raise OpError("not now", "Live plays")
        if song.record_mode:
            raise OpError("not now", "arrangement record is on")
        if not self._is_calm():
            raise OpError("not now", "Live is not calm yet")
        self._title = f"silent start again ({self._owed})"
        self._saved = None
        self._next(self._place, self._now)
        return self._owed

    def cancel(self):
        """The script goes: its own start does not run on without it."""
        if self._phase is None:
            return
        if self._saved is None or self._phase == self._arrive:
            self._phase = None
            return
        what, stopping = "the script went meanwhile", False
        try:
            song = self._song()
            if self._phase == self._play and song.is_playing:
                stopping = True
                self._chosen(song)
                song.stop_playing()
        except Exception as e:  # noqa: BLE001 - logged; the script must unload
            what = f"failed: {e}"
        self._finish(what, playhead=not stopping)

    # --- the phases, one call per tick ---

    def _wait(self, song, now):
        if self._began is None:
            self._began = now
        if song.is_playing:
            self._finish(PLAYS)
        elif now - self._calm >= CALM_S:
            self._place(song, now)
        elif now - self._began >= GIVE_UP_S:
            self._finish(f"none, Live was never calm in {GIVE_UP_S:.0f} s")

    def _place(self, song, now):
        if song.is_playing:
            self._finish(PLAYS)
            return
        if song.record_mode:
            self._finish("none, arrangement record is on")
            return
        self._silent = song.last_event_time + 1.0
        self._saved = (song.start_time, song.current_song_time)
        song.current_song_time = self._silent
        song.start_time = self._silent
        self._next(self._start, now)

    def _start(self, song, now):
        if song.is_playing:
            self._theirs(song)
        elif now - self._since < SETTLE_S:
            return
        # Live starts at the marker, so the marker counts, not only the playhead.
        elif not (self._behind(song) and self._marked(song)):
            self._finish(USED)
        elif song.record_mode:
            self._finish("none, arrangement record is on")
        else:
            self._lost = None
            song.start_playing()
            self._what = f"played {PLAY_S:.0f} s at beat {self._silent:.1f}"
            self._next(self._play, now)

    def _play(self, song, now):
        if self._chosen(song):
            self._what = CHOSE
        elif song.record_mode:
            self._what = "arrangement record came on, stopped"
        elif now - self._since < PLAY_S:
            return
        elif song.is_playing:
            self._played = self._loaded = True
        else:
            self._what = "Live did not play on for it"
        # Only a playing Live: a stop while it stands jumps to the set's start.
        if song.is_playing:
            song.stop_playing()
        self._stood = not song.is_playing
        self._next(self._go_back, now)

    def _go_back(self, song, now):
        if song.is_playing and self._stood:
            self._theirs(song)
            return
        self._stood = self._stood or not song.is_playing
        if now - self._since < SETTLE_S:
            return
        if song.is_playing:
            self._finish("Live did not stop, left alone")
        elif self._what == CHOSE or (self._behind(song) and self._marked(song)):
            self._finish(self._what)
        else:
            self._finish(f"{self._what}, then {USED}")

    def _arrive(self, song, now):
        if not self._behind(song) or now - self._since >= SETTLE_S:
            self._phase = None

    def _next(self, phase, now):
        self._phase = phase
        self._since = now

    def _is_calm(self):
        """Whether Live is calm enough for a start it is asked for."""
        return self._now - self._calm >= (CALM_AGAIN_S if self._loaded else CALM_S)

    def _chosen(self, song):
        """Whether somebody chose another place while the own start plays; the
        start marker then goes there, unless they moved that too."""
        if self._behind(song):
            return False
        if self._marked(song):
            # Read up to a tick late, so from its beat.
            self._saved = (float(math.floor(song.current_song_time)), self._saved[1])
        return True

    # --- the ends ---

    def _behind(self, song):
        """Whether the playhead is (still) behind the last event."""
        return song.current_song_time >= self._silent - TOLERANCE

    def _marked(self, song):
        """Whether the start marker is (still) where the script set it."""
        return abs(song.start_time - self._silent) <= TOLERANCE

    def _theirs(self, song):
        """Live plays, and not by the script: somebody pressed play."""
        silent = self._behind(song) and self._marked(song)
        if silent and not song.record_mode:
            song.start_time = song.current_song_time = self._saved[0]
            self._finish("somebody pressed play meanwhile, sent to the start marker")
        else:
            self._finish(USED)

    def _finish(self, what, playhead=True):
        """Over: what is still the script's own goes back, then the one line."""
        self._phase = None
        self._owed = self._lost if self._played else f"the one before: {what}"
        if self._played and self._lost is not None:
            what = f"{what}, lost again: {self._lost}"
        self._played = False
        try:
            if self._saved is not None and self._put_back(self._song(), playhead):
                self._next(self._arrive, self._now)
        except Exception as e:  # noqa: BLE001 - logged; the hub must be served
            what = f"{what}; the place did not go back: {e}"
        self._log.warning("%s: %s", self._title, what)

    def _put_back(self, song, playhead):
        """A marker somebody moved stays, and the playhead with it; a playhead
        that plays, or was moved, stays. Whether the playhead went back."""
        if not self._marked(song):
            return False
        song.start_time = self._saved[0]
        if not playhead or song.is_playing or not self._behind(song):
            return False
        song.current_song_time = self._saved[1]
        return True
