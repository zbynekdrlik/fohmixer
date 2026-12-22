"""What happens to each take (#299), pure: one of the four files of
``place_takes.py`` (see its docstring). Beats everywhere; position 0 of a
take lies at the start in its name (the hub's ``take_name``).
"""

import dataclasses
import re

from takes_log import key_of

# Two places closer than this are one: less than a sample at 96 kHz above
# 58 bpm, and well above what Live makes of a start (8e-8, measured #299).
SAME = 1e-5
# A take that runs into what comes next by at most this much is cut there.
# Two songs in a row: Live ends one slot and starts the next within an audio
# buffer.
JOIN = 0.05
UNSURE = "unsure"
NAME = re.compile(r"(?P<song>.*) @(?P<at>-?\d+(?:\.\d+)?|\?)(?P<unsure> unsure)?", re.DOTALL)

PLACE = "place"
# A copy of it is there already (a run that was cut): only its slot is left.
EMPTY = "empty its slot"
LEAVE = "leave"


@dataclasses.dataclass(frozen=True)
class Take:
    """A clip in a slot of a helper track."""

    slot: int
    slot_ref: dict
    ref: dict
    name: str
    audio: bool
    recording: bool
    warping: bool = True
    looping: bool = False
    start_marker: float = 0.0
    end_marker: float = 0.0
    file: str | None = None


@dataclasses.dataclass(frozen=True)
class Laid:
    """A clip in the arrangement of a vocal track."""

    ref: str
    name: str
    start: float
    end: float
    file: str | None


@dataclasses.dataclass(frozen=True)
class Verdict:
    take: Take
    act: str
    start: float | None = None
    end: float | None = None
    # Why it is left, or what is cut off its end.
    why: str = ""


def same(a, b):
    return abs(a - b) <= SAME


def span_of(helper, take, ends):
    """``(start, end, cut)`` of a take by itself, or why it is left (text)."""
    named = NAME.fullmatch(take.name)
    if named is None:
        return "its name is no take's"
    if named["unsure"] or named["at"] == "?":
        return "its start is not sure"
    start = float(named["at"])
    if start < 0.0:
        return "it starts before the arrangement does"
    if not take.audio:
        return "it is no audio clip"
    if take.recording:
        return "it is still recording"
    if not take.warping:
        return "its warping is off, so its length is not in beats"
    if not same(take.start_marker, 0.0):
        return "its start marker was moved"
    ended = ends.get(key_of(helper, take.slot, named["song"], start))
    if ended is None:
        return "the hub's log does not say how it ended (a jump in it is not ruled out)"
    if ended.doubt is not None:
        return ended.doubt
    beats, cut = take.end_marker, ""
    if ended.jump is not None:
        kept = ended.jump - start
        if kept <= SAME:
            return "the playhead jumped before it began"
        if kept < beats:
            beats, cut = kept, f"cut at the jump, {ended.jump:.3f}"
    # A looped take's length is only sure when its loop is off. The marker of
    # a run that was cut may stand at a cut already (``JOIN`` too).
    held = ended.beats if ended.jump is None else min(ended.beats, ended.jump - start)
    if not take.looping and take.end_marker < held - JOIN:
        return f"it holds {take.end_marker:.3f} beats, the hub saw {held:.3f} recorded"
    if beats <= SAME:
        return "it is empty"
    return start, start + beats, cut


def _at_loop_end(take, start, end, stops):
    """Whether ``end`` may be the end of the take's old loop: a whole beat,
    the marker's own, and none of ``stops`` (the jump, what comes next) is the
    reason for it. No recording ends on a beat by itself; if Live kept the
    marker there, up to a beat of it would be missing."""
    beats = take.end_marker
    whole = same(beats, round(beats)) and same(end - start, beats)
    return not take.looping and whole and not any(same(stop, end) for stop in stops)


def _joined(span, starts):
    """``span`` cut where the next clip or take begins, if only its last
    ``JOIN`` beats run into it."""
    start, end, cut = span
    near = min((s for s in starts if s > start and 0.0 < end - s <= JOIN), default=end)
    if same(near, end):
        return start, near, cut
    return start, near, f"cut where the next begins, {near:.3f}"


def _meets(start, end, other_start, other_end):
    return other_start < end - SAME and other_end > start + SAME


def decide(helper, takes, laid, ends):
    """The verdicts of one helper track's takes over the clips ``laid`` on
    its vocal track, in the order of their starts; the ones left come last."""
    spans, left = {}, []
    for i, take in enumerate(takes):
        span = span_of(helper, take, ends)
        if isinstance(span, str):
            left.append(Verdict(take, LEAVE, why=span))
        else:
            spans[i] = span
    copies = {
        i: [c for c in laid if c.file == takes[i].file and same(c.start, span[0])]
        for i, span in spans.items()
    }
    starts = {i: span[0] for i, span in spans.items()}
    looped = set()
    for i, span in spans.items():
        others = [s for j, s in starts.items() if j != i]
        others += [c.start for c in laid if c not in copies[i]]
        spans[i] = _joined(span, others)
        named = NAME.fullmatch(takes[i].name)
        ended = ends[key_of(helper, takes[i].slot, named["song"], span[0])]
        stops = others if ended.jump is None else [*others, ended.jump]
        if _at_loop_end(takes[i], *spans[i][:2], stops):
            looped.add(i)
    verdicts = []
    for i, (start, end, cut) in sorted(spans.items(), key=lambda item: item[1][0]):
        take = takes[i]

        def leave(why, take=take, start=start, end=end):
            left.append(Verdict(take, LEAVE, start, end, why))

        if copies[i]:
            if len(copies[i]) == 1 and same(copies[i][0].end, end):
                verdicts.append(Verdict(take, EMPTY, start, end, cut))
            else:
                leave("a copy of it lies there with another end")
            continue
        clips = [c for c in laid if _meets(start, end, c.start, c.end)]
        rivals = [takes[j] for j, (s, e, _) in spans.items() if j != i and _meets(start, end, s, e)]
        if clips:
            more = f" and {len(clips) - 1} more" if len(clips) > 1 else ""
            first = clips[0]
            leave(f"{first.name!r} lies there ({first.start:.3f} to {first.end:.3f}){more}")
        elif rivals:
            slots = ", ".join(str(rival.slot + 1) for rival in rivals)
            leave(f"it overlaps the take in slot {slots}: keep one of them")
        elif i in looped:
            leave("it ends on a whole beat: that may be its old loop's end, not the recording's")
        else:
            verdicts.append(Verdict(take, PLACE, start, end, cut))
    return verdicts + left


def misplaced(before, after, take, start, end):
    """Why ``after`` is not ``before`` with one copy of ``take`` from
    ``start`` to ``end`` added; None when it is."""
    known = {clip.ref: clip for clip in before}
    new = [clip for clip in after if clip.ref not in known]
    now = {clip.ref: clip for clip in after}
    for ref, clip in known.items():
        if ref not in now:
            return f"{clip.name!r} at {clip.start:.3f} is gone from the vocal track"
        if not (same(now[ref].start, clip.start) and same(now[ref].end, clip.end)):
            return f"{clip.name!r} at {clip.start:.3f} changed its place or length"
    if len(new) != 1:
        return f"{len(new)} new clips on the vocal track, not one"
    copy = new[0]
    if copy.file != take.file:
        return "the new clip plays another file"
    if not same(copy.start, start) or not same(copy.end, end):
        return (
            f"the copy lies from {copy.start!r} to {copy.end!r}, wanted from {start!r} to {end!r}"
        )
    return None
