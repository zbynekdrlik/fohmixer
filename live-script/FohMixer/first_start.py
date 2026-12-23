"""One silent start after each load of the set (#304).

The first time playback starts beyond the furthest point reached since a load,
Live works through all automation up to there and misses audio blocks (33 to
42 on the band set, whichever song it was). So the script makes that start
itself, before it opens its port: one beat behind the set's last event, where
no clip, automation or locator lies, for ``PLAY_S``. The script lives as long
as the set is loaded, so this is once per load; the hub connects afterwards,
and none of its rules hears a playing Live.

It starts only once Live's main thread is calm (a set still loading holds it),
while Live stands and arrangement record is off, and it ends only its own
start: when the playhead is no longer behind the last event somebody plays,
and is left alone. The start marker (``start_playing`` begins there, not at
the playhead) and the playhead go back. Each outcome is one log line.
``Config.FIRST_START`` switches it on. Runs on Live's main thread only.
"""

# Live is calm after this long without a tick gap over MAX_GAP_S.
CALM_S = 2.0
MAX_GAP_S = 0.5
# Not calm by then: no start, the hub waits for the port. A gap counts as
# MAX_GAP_S at most.
GIVE_UP_S = 15.0
# As measured: 2 s took every missed block (#304).
PLAY_S = 2.0
# Live takes a new place and a stop in a moment of its own: between moving the
# playhead and the start, and between the stop and moving it back (moved while
# the stop is under way, a piece of a song could sound).
SETTLE_S = 0.3
# How far (beats) a place read back may be from the one set; the last event is
# a whole beat away.
TOLERANCE = 0.1


class FirstStart:
    """``song`` gives the Song; ``step`` is called each tick until ``done``."""

    def __init__(self, song, log):
        self._song = song
        self._log = log
        self._phase = self._wait
        self._since = None
        self._waited = 0.0
        self._previous = None
        self._saved = None
        self._silent = None
        self._what = None

    @property
    def done(self):
        return self._phase is None

    def step(self, now):
        """One tick at ``now`` (``time.monotonic()`` seconds); whether it is over."""
        if self._phase is not None:
            try:
                self._phase(self._song(), now)
            except Exception as e:  # noqa: BLE001 - logged; the port must open
                self._finish(f"failed: {e}")
        return self.done

    def cancel(self):
        """The script goes: its own start does not run on without it."""
        if self._phase is None:
            return
        if self._saved is None:
            self._phase = None
            return
        what, stopping = "the script went meanwhile", False
        try:
            song = self._song()
            if self._phase == self._play and song.is_playing and self._behind(song):
                stopping = True
                song.stop_playing()
        except Exception as e:  # noqa: BLE001 - logged; the script must unload
            what = f"failed: {e}"
        self._finish(what, playhead=not stopping)

    # --- the phases, one call per tick ---

    def _wait(self, song, now):
        if self._previous is None:
            self._previous = self._since = now
        gap = now - self._previous
        self._previous = now
        if gap > MAX_GAP_S:
            self._since = now
        # One long stall of a load does not use up the wait.
        self._waited += min(gap, MAX_GAP_S)
        if song.is_playing:
            self._finish("none, Live plays already")
        elif now - self._since >= CALM_S:
            self._place(song, now)
        elif self._waited >= GIVE_UP_S:
            self._finish(f"none, Live was never calm in {GIVE_UP_S:.0f} s")

    def _place(self, song, now):
        if song.record_mode:
            self._finish("none, arrangement record is on")
            return
        self._silent = song.last_event_time + 1.0
        self._saved = (song.start_time, song.current_song_time)
        song.current_song_time = self._silent
        song.start_time = self._silent
        self._next(self._start, now)

    def _start(self, song, now):
        if now - self._since < SETTLE_S:
            return
        # Live starts at the marker, so the marker counts, not only the playhead.
        if song.is_playing or not (self._behind(song) and self._marked(song)):
            self._leave(song)
        elif song.record_mode:
            self._finish("none, arrangement record is on")
        else:
            song.start_playing()
            self._what = f"played {PLAY_S:.0f} s at beat {self._silent:.1f}"
            self._next(self._play, now)

    def _play(self, song, now):
        if not self._behind(song):
            self._leave(song)
            return
        if song.record_mode:
            self._what = "arrangement record came on, stopped"
        elif now - self._since < PLAY_S:
            return
        # Only a playing Live: a stop while it stands jumps to the set's start.
        if song.is_playing:
            song.stop_playing()
        self._next(self._go_back, now)

    def _go_back(self, song, now):
        if now - self._since < SETTLE_S:
            return
        if song.is_playing or not (self._behind(song) and self._marked(song)):
            self._leave(song)
        else:
            self._finish(self._what)

    def _next(self, phase, now):
        self._phase = phase
        self._since = now

    # --- the ends ---

    def _behind(self, song):
        """Whether the playhead is (still) behind the last event."""
        return song.current_song_time >= self._silent - TOLERANCE

    def _marked(self, song):
        """Whether the start marker is (still) where the script set it."""
        return abs(song.start_time - self._silent) <= TOLERANCE

    def _leave(self, song):
        if song.is_playing and self._behind(song):
            self._finish("Live plays behind the last event, left alone")
        else:
            self._finish("somebody uses Live meanwhile, left alone")

    def _finish(self, what, playhead=True):
        """Over: what is still the script's own goes back, then the one line."""
        self._phase = None
        try:
            if self._saved is not None:
                self._put_back(self._song(), playhead)
        except Exception as e:  # noqa: BLE001 - logged; the port must open
            what = f"{what}; the place did not go back: {e}"
        self._log.warning("first start after the load: %s", what)

    def _put_back(self, song, playhead):
        """A marker somebody moved stays, and the playhead with it; a playhead
        that plays, or was moved, stays."""
        if not self._marked(song):
            return
        song.start_time = self._saved[0]
        if playhead and not song.is_playing and self._behind(song):
            song.current_song_time = self._saved[1]
