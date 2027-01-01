"""The FohMixer Listen device's memory at work (#360): the patch's own
message boxes and expressions are walked here with a counted sound, and what
the hub would get is held against what was played."""

from __future__ import annotations

import json
import re
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_listen_device as cl  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
RATE = 96_000
BANG = ["bang"]


class Memory:
    """The `obj-ring…` boxes of the patch. Each sample's value is its number
    since the test began, so old sound is seen; `count` is what `+=~` says."""

    def __init__(self) -> None:
        patcher = json.loads((ROOT / cl.MAXPAT).read_text(encoding="utf-8"))["patcher"]
        boxes = [item["box"] for item in patcher["boxes"]]
        self.texts = {b["id"]: b.get("text", "") for b in boxes}
        self.messages = {b["id"] for b in boxes if b["maxclass"] == "message"}
        signals = {b["id"] for b in boxes if b.get("outlettype") == ["signal"]}
        self.lines: dict[tuple[str, int], list[tuple[str, int]]] = {}
        self.into: dict[tuple[str, int], str] = {}
        for item in patcher["lines"]:
            src, dst = item["patchline"]["source"], item["patchline"]["destination"]
            self.lines.setdefault((src[0], src[1]), []).append((dst[0], dst[1]))
            if src[0] in signals:
                self.into[(dst[0], dst[1])] = src[0]
        self.held = int(self.texts["obj-ring"].split()[3])
        self.sound = [-1] * self.held
        self.cold: dict[str, dict[int, float]] = {}
        self.count = 0
        self.played = 0
        self.range = [0, 0]
        self.sent: list[int] = []
        self.matrices: list[int] = []

    def play(self, samples: int) -> None:
        """Live's audio runs: `poke~` writes each sample at its place."""
        for start in range(0, samples, self.held):
            many = min(self.held, samples - start)
            at = (self.count + 1) % self.held
            new = list(range(self.played, self.played + many))
            head = min(many, self.held - at)
            self.sound[at : at + head] = new[:head]
            self.sound[: many - head] = new[head:]
            self.count += many
            self.played += many

    def audio_starts_again(self) -> None:
        """Live's audio engine was switched off and on: the signals begin at
        0, the memory keeps its sound."""
        self.count = 0

    def signal(self, box: str) -> float:
        """What the signal box `box` says at the last sample."""
        words = self.texts[box].split()
        if words[0] == "+=~":
            return float(self.count)
        if words[0] == "%~":
            return self.signal(self.into[(box, 0)]) % float(words[1])
        if words[0] == "delay~":
            now, self.count = self.count, self.count - int(words[2])
            late = self.signal(self.into[(box, 0)]) if self.count > 0 else 0.0
            self.count = now
            return late
        raise AssertionError(f"{box}: {self.texts[box]}")

    def send(self, box: str, outlet: int, message: list) -> None:
        for to, inlet in self.lines.get((box, outlet), []):
            self.take(to, inlet, message)

    def take(self, box: str, inlet: int, message: list) -> None:
        """`message` comes into `inlet` of `box`."""
        if not box.startswith("obj-ring"):
            return
        text = self.texts[box]
        words = text.split()
        cold = self.cold.setdefault(box, {})
        if inlet > 0:
            cold[inlet] = message[0]
        elif box in self.messages:
            filled = re.sub(r"\$(\d)", lambda m: str(message[int(m[1]) - 1]), text)
            self.send(box, 0, [int(w) if w.isdigit() else w for w in filled.split()])
        elif words[0] == "expr":
            cold.update(enumerate(message))
            self.send(box, 0, [expression(text, cold)])
        elif words[0] == "snapshot~":
            self.send(box, 0, [self.signal(self.into[(box, 0)])])
        elif words[0] == "sel":
            hit = message[0] == int(words[1])
            self.send(box, 0 if hit else 1, BANG if hit else message)
        elif words[0] == "split":
            within = int(words[1]) <= message[0] <= int(words[2])
            self.send(box, 0 if within else 1, message)
        elif words[0] == "pack":
            self.send(box, 0, [message[0], cold.get(1, 0)])
        elif words[0] == "t":
            for outlet in range(len(words) - 1, 0, -1):
                self.send(box, outlet - 1, BANG if words[outlet] == "b" else message)
        elif words[0] == "prepend":
            self.send(box, 0, [words[1], *message])
        elif words[0] == "jit.buffer~":
            self.matrix(message)
        else:
            raise AssertionError(f"{box}: {text}")

    def matrix(self, message: list) -> None:
        if message[0] == "outputfirst":
            self.range[0] = message[1]
        elif message[0] == "outputlast":
            self.range[1] = message[1]
        else:
            first, last = self.range
            assert 0 <= first <= last < self.held, self.range
            self.sent += self.sound[first : last + 1]
            self.matrices.append(last + 1 - first)

    def start(self) -> None:
        """The hub selects the track."""
        self.take("obj-ring-start", 0, BANG)

    def poll(self, times: int = 1) -> None:
        """The hub's frame polls, one after the other."""
        for _ in range(times):
            self.take("obj-ring-read", 0, BANG)

    def run(self, seconds: float) -> None:
        """Live plays and the hub polls every 20 ms."""
        for _ in range(round(seconds * 50)):
            self.play(RATE // 50)
            self.poll()


def expression(text: str, values: dict[int, float]) -> int:
    """Max's `expr`: whole numbers divide to whole numbers."""
    python = text.removeprefix("expr ").replace("\\,", ",").replace("/", "//")
    python = re.sub(r"\$([if])(\d)", lambda m: f"{m[1]}({int(m[2]) - 1})", python)
    names = {
        "int": int,
        "min": min,
        "max": max,
        "i": lambda n: int(values.get(n, 0)),
        "f": lambda n: float(values.get(n, 0)),
    }
    return int(eval(python, {"__builtins__": {}}, names))


class Ring(unittest.TestCase):
    def whole(self, memory: Memory, since: int = 0) -> None:
        """What was sent after the first `since` samples has no hole and
        nothing twice, and comes to within 30 ms of what was played."""
        sent = memory.sent[since:]
        self.assertEqual(sent, list(range(sent[0], sent[0] + len(sent))))
        self.assertLess(memory.played - sent[-1], 0.03 * RATE)
        self.assertLessEqual(max(memory.matrices), 48_000)
        self.assertEqual({m % 960 for m in memory.matrices}, {0})

    def test_a_stand_of_lives_main_thread_leaves_no_hole(self) -> None:
        memory = Memory()
        memory.play(12_345)
        memory.start()
        memory.run(1)
        for stand in (0.16, 0.5, 1.9):
            memory.play(round(stand * RATE))
            memory.run(1)
        self.whole(memory)
        self.assertLess(12_345 - memory.sent[0], 2_000)

    def test_a_poll_never_reads_what_is_being_written(self) -> None:
        memory = Memory()
        memory.start()
        for samples in (64, 448, 512, 1_000, 1_920, 7):
            memory.play(samples)
            memory.poll()
            if memory.sent:
                self.assertLess(memory.sent[-1], memory.played - 500)

    def test_the_sound_goes_on_for_hours(self) -> None:
        memory = Memory()
        # 3 hours less 2 s: 70 times the 160 s in which the place turns round.
        memory.count = 192_000 * 80 * 70 - 2 * RATE
        memory.play(5_000)
        memory.start()
        memory.run(4)
        self.whole(memory)

    def test_a_start_where_the_place_turns_round_begins_soon(self) -> None:
        for before in (0, 1, 511, 1_500):
            with self.subTest(before=before):
                memory = Memory()
                memory.count = 192_000 * 80 - before - 5_000
                memory.play(5_064)
                memory.start()
                memory.run(1)
                self.whole(memory)
                self.assertLess(memory.sent[0], 5_064 + 3_000)

    def test_an_audio_engine_that_starts_again_brings_no_old_sound(self) -> None:
        for seconds in (1.05, 2.5, 7.77):
            for stand in (1, 64, 2_000, 30_000):
                with self.subTest(seconds=seconds, stand=stand):
                    memory = Memory()
                    memory.start()
                    memory.run(seconds)
                    before, last = len(memory.sent), memory.played
                    memory.audio_starts_again()
                    memory.play(stand)
                    memory.run(1)
                    self.assertGreaterEqual(memory.sent[before], last - 2_000)
                    self.whole(memory, before)

    def test_a_poll_right_after_such_a_start_sends_nothing_from_before_it(self) -> None:
        for stand in (1, 64, 510, 511):
            with self.subTest(stand=stand):
                memory = Memory()
                memory.start()
                memory.run(2.5)
                before = len(memory.sent)
                memory.audio_starts_again()
                last = memory.played
                memory.play(stand)
                memory.poll()
                memory.run(1)
                self.assertGreaterEqual(memory.sent[before], last)
                self.whole(memory, before)

    def test_a_stand_longer_than_the_memory_begins_at_now(self) -> None:
        for stand in (2.0, 2.7, 4.9, 60):
            with self.subTest(stand=stand):
                memory = Memory()
                memory.start()
                memory.run(1)
                before = len(memory.sent)
                memory.play(round(stand * RATE))
                last = memory.played
                memory.run(1)
                self.assertGreaterEqual(memory.sent[before], last - 2_000)
                self.whole(memory, before)


if __name__ == "__main__":
    unittest.main()
