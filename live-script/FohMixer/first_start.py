"""One silent start after each load of the set (#304): not there yet."""

CALM_S = 2.0
MAX_GAP_S = 0.5
GIVE_UP_S = 15.0
PLAY_S = 2.0
SETTLE_S = 0.3


class FirstStart:
    def __init__(self, song, log):
        self.done = True

    def step(self, now):
        return self.done

    def cancel(self):
        pass
