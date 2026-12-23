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
# Not calm by then: no start, the hub waits for the port.
GIVE_UP_S = 15.0
# As measured: 2 s took every missed block (#304).
PLAY_S = 2.0
# Live takes a new place and a stop in a moment of its own: between moving the
# playhead and the start, and between the stop and moving it back (moved while
# the stop is under way, a piece of a song could sound).
SETTLE_S = 0.3


class FirstStart:
    """``song`` gives the Song; ``step`` is called each tick until ``done``."""

    def __init__(self, song, log):
        self._song = song
        self._log = log
        self._phase = self._wait
        self._since = None
        self._began = None
        self._previous = None
        self._saved = None
        self._silent = None

    @property
    def done(self):
        return self._phase is None

    def step(self, now):
        """One tick at ``now`` (``time.monotonic()`` seconds); whether it is over."""
        if self._phase is not None:
            try:
                self._phase(self._song(), now)
            except Exception as e:  # noqa: BLE001 - logged; the port must open
                self._fail(e)
        return self.done

    def cancel(self):
        """The script goes: its own start does not run on without it."""
        phase, self._phase = self._phase, None
        if phase != self._play:
            return
        try:
            song = self._song()
            if song.is_playing and self._mine(song):
                song.stop_playing()
        except Exception as e:  # noqa: BLE001 - logged; the script must unload
            self._finish(f"failed: {e}")

    # --- the phases, one call per tick ---

    def _wait(self, song, now):
        if self._began is None:
            self._began = self._since = now
        elif now - self._previous > MAX_GAP_S:
            self._since = now
        self._previous = now
        if song.is_playing:
            self._finish("none, Live plays already")
        elif now - self._since >= CALM_S:
            self._place(song, now)
        elif now - self._began >= GIVE_UP_S:
            self._finish(f"none, Live was never calm in {GIVE_UP_S:.0f} s")

    def _place(self, song, now):
        if song.record_mode:
            self._finish("none, arrangement record is on")
            return
        self._saved = (song.start_time, song.current_song_time)
        self._silent = song.last_event_time + 1.0
        song.current_song_time = self._silent
        song.start_time = self._silent
        self._next(self._start, now)

    def _start(self, song, now):
        if now - self._since < SETTLE_S:
            return
        if song.is_playing or song.record_mode or not self._mine(song):
            self._leave(song)
            return
        song.start_playing()
        self._next(self._play, now)

    def _play(self, song, now):
        if now - self._since < PLAY_S:
            return
        if not self._mine(song):
            self._leave(song)
            return
        # Only a playing Live: a stop while it stands jumps to the set's start.
        if song.is_playing:
            song.stop_playing()
        self._next(self._go_back, now)

    def _go_back(self, song, now):
        if now - self._since < SETTLE_S:
            return
        if song.is_playing or not self._mine(song):
            self._leave(song)
            return
        self._put_back(song)
        self._finish(f"played {PLAY_S:.0f} s at beat {self._silent:.1f}")

    def _next(self, phase, now):
        self._phase = phase
        self._since = now

    # --- the ends ---

    def _mine(self, song):
        """Whether the playhead is still behind the last event."""
        return song.current_song_time >= self._silent

    def _leave(self, song):
        """Somebody uses Live: only what is still ours goes back, and the
        playhead never while Live plays."""
        self._finish("somebody uses Live meanwhile, left alone")
        if not song.is_playing and self._mine(song):
            song.current_song_time = self._saved[1]
        if song.start_time == self._silent:
            song.start_time = self._saved[0]

    def _put_back(self, song):
        song.start_time, song.current_song_time = self._saved

    def _fail(self, error):
        self._finish(f"failed: {error}")
        try:
            song = self._song()
            # Never move a playing playhead into a song.
            if self._saved is not None and not song.is_playing:
                self._put_back(song)
        except Exception as e:  # noqa: BLE001 - logged; the port must open
            self._log.warning("first start: the playhead did not go back: %s", e)

    def _finish(self, what):
        self._phase = None
        self._log.warning("first start after the load: %s", what)
