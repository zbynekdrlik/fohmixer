"""The FohMixer Listen device's memory (#360), checked for
`check_listen_device.py`.

Live's main thread stands 110 to 160 ms at each play start and jump, and the
hub's frame polls wait for it. `jit.catch~` holds 100 ms, drops them all when
it runs over, and its `bufsize` changes nothing (measured with a sample
counter in the band's Live, 1.1.2027). So the device keeps the sound itself:

- `plugin~` is written into a `buffer~` of `HELD` frames by two `poke~`, at a
  place a signal counts (`+=~` of ones, `%~` the memory's length);
- the place a poll reads is counted over `TURNS` of the memory, so a count
  that jumps is told from sound that waits: an audio engine that starts again
  sets it back, and a stand can last longer than the memory. More than the
  memory surely holds (`split`) begins the stream at now, and no old sound
  goes out (but for a jump that lands within a memory of a whole number of
  turns: one in `TURNS`);
- a frame poll reads the place (`snapshot~ 0`, its own clock off) and sends
  the whole frames written since the poll before (`jit.buffer~`, `outputlast`
  and `outputfirst` before `output`): never over the memory's end, never more
  than the hub takes in one matrix (`jitnet::MAX_DATA`); the rest goes with
  the next poll;
- a poll reads up to `LATE` samples before the place it sees: never what the
  audio thread has not written yet (no `delay~` for it: one that is emptied
  says 0);
- a stream's start (`obj-run`) puts the reading place at now.

Every box is pinned, and every line that touches one of them. What they do
together is walked by `test_listen_ring.py`.
"""

from __future__ import annotations

# The memory's length in the hub's frames: 2 s at Live's 96 kHz.
HELD = 200
# The turns of the memory the place is counted over: 160 s, and every number
# of it is exact in a 32-bit float too.
TURNS = 80
# The oldest frames of a full memory, about to be written over: not read.
SPARE = 2
# How far behind the written place a poll reads, samples: some vectors of
# Max's 64.
LATE = 512
NAME = "---fohlisten"
# The boxes the memory takes its input from and gives its matrices to.
PLUGIN = "obj-plugin"
FRAME_GATE = "obj-frame-gate"
RUN = "obj-run"
NET = "obj-net"

LINES = (
    (("obj-ring-one", 0), ("obj-ring-count", 0)),
    (("obj-ring-count", 0), ("obj-ring-place", 0)),
    (("obj-ring-place", 0), ("obj-ring-spot", 0)),
    ((PLUGIN, 0), ("obj-ring-left", 0)),
    ((PLUGIN, 1), ("obj-ring-right", 0)),
    (("obj-ring-spot", 0), ("obj-ring-left", 1)),
    (("obj-ring-spot", 0), ("obj-ring-right", 1)),
    # A frame poll: how many samples wait; more than the memory holds begins
    # anew.
    (("obj-ring-place", 0), ("obj-ring-read", 0)),
    ((FRAME_GATE, 0), ("obj-ring-read", 0)),
    (("obj-ring-read", 0), ("obj-ring-behind", 0)),
    (("obj-ring-behind", 0), ("obj-ring-held", 0)),
    (("obj-ring-held", 1), ("obj-ring-start", 0)),
    # How many of them go, none below a whole frame.
    (("obj-ring-held", 0), ("obj-ring-many", 0)),
    (("obj-ring-many", 0), ("obj-ring-some", 0)),
    (("obj-ring-some", 1), ("obj-ring-pair", 0)),
    (("obj-ring-pair", 0), ("obj-ring-steps", 0)),
    # The piece's end, its begin, the next one's begin, then the matrix.
    (("obj-ring-steps", 3), ("obj-ring-last", 0)),
    (("obj-ring-last", 0), ("obj-ring-set-last", 0)),
    (("obj-ring-set-last", 0), ("obj-ring-out", 0)),
    (("obj-ring-steps", 2), ("obj-ring-first", 0)),
    (("obj-ring-first", 0), ("obj-ring-set-first", 0)),
    (("obj-ring-set-first", 0), ("obj-ring-out", 0)),
    (("obj-ring-steps", 1), ("obj-ring-next", 0)),
    (("obj-ring-next", 0), ("obj-ring-behind", 1)),
    (("obj-ring-next", 0), ("obj-ring-many", 1)),
    (("obj-ring-next", 0), ("obj-ring-pair", 1)),
    (("obj-ring-steps", 0), ("obj-ring-go", 0)),
    (("obj-ring-go", 0), ("obj-ring-out", 0)),
    (("obj-ring-out", 0), (NET, 0)),
    # A stream's start.
    ((RUN, 0), ("obj-ring-start", 0)),
    (("obj-ring-place", 0), ("obj-ring-begin", 0)),
    (("obj-ring-start", 0), ("obj-ring-begin", 0)),
    (("obj-ring-begin", 0), ("obj-ring-now", 0)),
    (("obj-ring-now", 0), ("obj-ring-behind", 1)),
    (("obj-ring-now", 0), ("obj-ring-many", 1)),
    (("obj-ring-now", 0), ("obj-ring-pair", 1)),
)


def ring_boxes(frame: int, most: int) -> dict[str, str]:
    """The memory's boxes (id: text) for the hub's `frame` and the `most`
    samples of one matrix."""
    held = HELD * frame
    turn = TURNS * held
    return {
        "obj-ring": f"buffer~ {NAME} @samps {held} 2",
        "obj-ring-one": "sig~ 1.",
        "obj-ring-count": "+=~",
        "obj-ring-place": f"%~ {turn}.",
        "obj-ring-spot": f"%~ {held}.",
        "obj-ring-left": f"poke~ {NAME} 1",
        "obj-ring-right": f"poke~ {NAME} 2",
        "obj-ring-read": "snapshot~ 0",
        "obj-ring-behind": f"expr (int($f1) - {LATE - 1} - $i2 + {2 * turn}) % {turn}",
        "obj-ring-held": f"split 0 {held - SPARE * frame}",
        "obj-ring-many": (
            f"expr min(min($i1 / {frame} * {frame}\\, {held} - $i2 % {held})\\, {most})"
        ),
        "obj-ring-some": "sel 0",
        "obj-ring-pair": "pack 0 0",
        "obj-ring-steps": "t b l l l",
        "obj-ring-last": f"expr $i1 + $i2 % {held} - 1",
        "obj-ring-set-last": "prepend outputlast",
        "obj-ring-first": f"expr $i2 % {held}",
        "obj-ring-set-first": "prepend outputfirst",
        "obj-ring-next": f"expr ($i1 + $i2) % {turn}",
        "obj-ring-go": "output",
        "obj-ring-out": f"jit.buffer~ {NAME} @vizmode 0",
        "obj-ring-start": "t b",
        "obj-ring-begin": "snapshot~ 0",
        "obj-ring-now": f"expr (int($f1) - {LATE - 1} + {turn}) % {turn} / {frame} * {frame}",
    }


# The message box among them: the rest are objects.
MESSAGE = "obj-ring-go"


def ring_errors(where: str, patcher: dict, every: list[dict], frame: int, most: int) -> list[str]:
    """What is wrong with the memory's boxes and with the lines that touch
    them."""
    ids = {b.get("id"): b for b in every}
    wanted = ring_boxes(frame, most)
    errors = []
    for box, text in wanted.items():
        found = ids.get(box, {})
        kind = "message" if box == MESSAGE else "newobj"
        if (found.get("text"), found.get("maxclass")) != (text, kind):
            errors.append(
                f"{where}: {box} must be '{text}' ({kind}), has "
                f"'{found.get('text')}' ({found.get('maxclass')})"
            )
    lines = {
        (tuple(item["patchline"]["source"]), tuple(item["patchline"]["destination"]))
        for item in patcher.get("lines", [])
        if "patchline" in item
    }
    for src, dst in LINES:
        if (src, dst) not in lines:
            errors.append(f"{where}: the line {src[0]}:{src[1]} -> {dst[0]}:{dst[1]} is missing")
    for src, dst in sorted(lines - set(LINES)):
        if src[0] in wanted or dst[0] in wanted:
            errors.append(
                f"{where}: the line {src[0]}:{src[1]} -> {dst[0]}:{dst[1]} "
                "has no place in the memory"
            )
    errors += [
        f"{where}: a jit.catch~ (it holds 100 ms and drops them all when Live stands)"
        for b in every
        if str(b.get("text", "")).split()[:1] == ["jit.catch~"]
    ]
    return errors
