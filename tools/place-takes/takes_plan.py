"""What happens to each take (#299), pure: one of the five files of
``place_takes.py`` (see its docstring). Beats everywhere; position 0 of a
take lies at the start in its name (the hub's ``take_name``).
"""

import dataclasses
import re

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
# Nobody sang in it: it stays, or only its slot is emptied (``--empty-silent``).
SILENT = "nobody sang"


@dataclasses.dataclass(frozen=True)
class Take:
    """A clip in a slot of the track ``helper`` (its name)."""

    helper: str
    slot: int
    slot_ref: dict
    ref: dict
    name: str
    audio: bool
    recording: bool
    warping: bool = True
    looping: bool = False
    start_marker: float = 0.0
    end: float = 0.0
    file: str | None = None
    # When its file was made, if known: Live makes it as the recording before
    # it on the track starts, so it tells the order, not when it was recorded.
    made: float | None = None


@dataclasses.dataclass(frozen=True)
class Laid:
    """A clip in the arrangement of a vocal track."""

    ref: str
    name: str
    start: float
    end: float
    file: str | None
    # As a take's; a copy and the parts of a cut clip keep the file.
    made: float | None = None


@dataclasses.dataclass(frozen=True)
class Change:
    """What a take's copy makes of a clip that lies in its range."""

    clip: Laid
    # What is left of it: none, one or two ``(start, end)``.
    kept: tuple


@dataclasses.dataclass(frozen=True)
class Verdict:
    take: Take
    act: str
    start: float | None = None
    end: float | None = None
    # Why it is left, or what is cut off its end.
    why: str = ""
    # What its copy replaces.
    changes: tuple = ()


def same(a, b):
    return abs(a - b) <= SAME


def place_of(take):
    """Where it is: its helper track and its slot."""
    return take.helper, take.slot


def key_of(take):
    """What names the take in the hub's log, or None."""
    named = NAME.fullmatch(take.name)
    if named is None or named["at"] == "?":
        return None
    return (take.helper, take.slot, named["song"], float(named["at"]))


def began_of(take, ends):
    """When it was recorded, for the order of the recordings: by the hub's
    log, else when its file was made (s). The file of a helper track that
    recorded nothing for a while was made long before."""
    ended = ends.get(key_of(take))
    return ended.ran[0] / 1000 if ended is not None and ended.ran[0] else take.made


def laid_of(clip, ends):
    """When a clip on a vocal track was recorded: one that was a take, by the
    hub's log as in ``began_of``; None when nothing tells which take it was.
    Live makes a recording's file as the one before it on that track starts,
    so it is the helper track's first take after that; and it names the file
    after the track."""
    named = NAME.fullmatch(clip.name)
    if named is None or named["at"] == "?" or clip.made is None:
        return clip.made
    firsts = {}
    for (helper, _, *its), end in ends.items():
        at = end.ran[0] / 1000
        if at >= clip.made and (helper not in firsts or at < firsts[helper][0]):
            firsts[helper] = at, its
    file = re.split(r"[\\/]", clip.file)[-1]
    own = {helper for helper in firsts if file.startswith(f"{helper} ")} or set(firsts)
    its = [named["song"], float(named["at"])]
    began = {firsts[helper][0] for helper in own if firsts[helper][1] == its}
    if len(began) > 1:
        return None
    return began.pop() if began else clip.made


def span_of(take, ends):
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
    ended = ends.get(key_of(take))
    if ended is None:
        return "the hub's log does not say how it ended (a jump in it is not ruled out)"
    if ended.doubt is not None:
        return ended.doubt
    beats, cut = take.end, ""
    if ended.jump is not None:
        kept = ended.jump - start
        if kept <= SAME:
            return "the playhead jumped before it began"
        if kept < beats:
            beats, cut = kept, f"cut at the jump, {ended.jump:.3f}"
    # A looped take's length is only sure when its loop is off. The end of
    # a take in a run that was cut may stand at a cut already (``JOIN`` too).
    held = ended.beats if ended.jump is None else min(ended.beats, ended.jump - start)
    if not take.looping and take.end < held - JOIN:
        return f"it holds {take.end:.3f} beats, the hub saw {held:.3f} recorded"
    if beats <= SAME:
        return "it is empty"
    return start, start + beats, cut


def _at_loop_end(take, end, stops):
    """Whether ``end`` may be the end of the take's old loop: the clip
    ends on a whole beat, and none of ``stops`` (the jump, what comes next)
    is the reason for ``end``. No recording ends on a beat by itself; if Live kept the
    end there, up to a beat of it would be missing."""
    whole = same(take.end, round(take.end))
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


def overwritten(laid, start, end):
    """What a copy from ``start`` to ``end`` makes of the clips ``laid``:
    Live replaces what lies there, what sticks out of the range stays."""
    changes = []
    for clip in laid:
        if _meets(start, end, clip.start, clip.end):
            kept = []
            if clip.start < start - SAME:
                kept.append((clip.start, start))
            if clip.end > end + SAME:
                kept.append((end, clip.end))
            changes.append(Change(clip, tuple(kept)))
    return tuple(changes)


def same_changes(planned, now):
    """Whether the two replace the same: the same clips, to the same rests."""

    def places(change):
        return [
            change.clip.start,
            change.clip.end,
            *(place for part in change.kept for place in part),
        ]

    return len(planned) == len(now) and all(
        (a.clip.name, a.clip.file) == (b.clip.name, b.clip.file)
        and len(a.kept) == len(b.kept)
        and all(map(same, places(a), places(b)))
        for a, b in zip(planned, now, strict=True)
    )


def _after(laid, take, start, end, changes):
    """The clips on the vocal track once the copy lies there."""
    hit = {change.clip.ref for change in changes}
    rests = [
        dataclasses.replace(change.clip, ref=f"{change.clip.ref} {i}", start=s, end=e)
        for change in changes
        for i, (s, e) in enumerate(change.kept)
    ]
    copy = Laid(f"copy {take.slot}", take.name, start, end, take.file)
    clips = [clip for clip in laid if clip.ref not in hit]
    return sorted([*clips, *rests, copy], key=lambda clip: clip.start)


def decide(takes, laid, ends, replace=False, unheard=False):
    """The verdicts of one vocal track's takes over the clips ``laid`` on
    it, in the order of their starts; the ones left come last.
    With ``replace`` a take that can be placed replaces what lies in its
    range; ``changes`` then counts on the ones before it being placed. They
    then go in the order they were recorded (``began_of``), the later one over
    the earlier, as arrangement record did, and none goes over a clip that is
    not known to be older. A take in which nobody sang counts for nothing;
    one of which that is not known goes over another only with ``unheard``."""
    spans, left = {}, []
    for i, take in enumerate(takes):
        ended = ends.get(key_of(take))
        if ended is not None and ended.quiet is not None:
            left.append(
                Verdict(take, SILENT, why=f"nobody sang in it, {ended.quiet:.1f} LUFS at most")
            )
            continue
        span = span_of(take, ends)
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
        ended = ends[key_of(takes[i])]
        stops = others if ended.jump is None else [*others, ended.jump]
        if _at_loop_end(takes[i], spans[i][1], stops):
            looped.add(i)
    verdicts = []
    planned = laid

    began = {i: began_of(takes[i], ends) for i in spans}
    waiting = {began_of(take, ends) for take in takes} - {None}
    files = {take.file for take in takes}

    def turn(item):
        i, (start, _, _) = item
        return ((began[i] or 0.0) if replace else 0.0, start)

    def ordered(a, b):
        """Whether these times tell which of the two is the later one."""
        return replace and None not in (a, b) and a != b

    for i, (start, end, cut) in sorted(spans.items(), key=turn):
        take = takes[i]

        def leave(why, take=take, start=start, end=end):
            left.append(Verdict(take, LEAVE, start, end, why))

        clips = [c for c in laid if c not in copies[i] and _meets(start, end, c.start, c.end)]
        if copies[i]:
            if clips:
                # A run that ended there because the read-back differed.
                leave(f"a copy of it lies there, and {clips[0].name!r} over it")
            elif len(copies[i]) == 1 and same(copies[i][0].end, end):
                verdicts.append(Verdict(take, EMPTY, start, end, cut))
            else:
                leave("a copy of it lies there with another end")
            continue
        rivals = [
            takes[j]
            for j, (s, e, _) in spans.items()
            if j != i and _meets(start, end, s, e) and not ordered(began[j], began[i])
        ]
        # Of two takes with one slot, song and start (a rehearsal's and the
        # event's) the log keeps the later: a clip it gives the time of a take
        # still in its slot is the one before it, as old as its file; the
        # take's own copy, which a run that stopped left there, is not.
        ages = [(c, laid_of(c, ends)) for c in clips]
        made = [(c, c.made if at in waiting and c.file not in files else at) for c, at in ages]
        unknown = [c for c, at in made if not ordered(at, began[i])]
        later = [c for c, at in made if ordered(at, began[i]) and at > began[i]]
        if clips and not replace:
            more = f" and {len(clips) - 1} more" if len(clips) > 1 else ""
            first = clips[0]
            leave(f"{first.name!r} lies there ({first.start:.3f} to {first.end:.3f}){more}")
        elif rivals:
            slots = ", ".join(f"{rival.helper!r} slot {rival.slot + 1}" for rival in rivals)
            leave(f"it overlaps the take in {slots}: keep one of them")
        elif later:
            leave(f"a later recording lies there ({later[0].start:.3f} to {later[0].end:.3f})")
        elif unknown:
            first = unknown[0]
            leave(
                f"{first.name!r} lies there ({first.start:.3f} to {first.end:.3f}): "
                "which of the two is the later one cannot be told from their files"
            )
        elif i in looped:
            leave("it ends on a whole beat: that may be its old loop's end, not the recording's")
        else:
            changes = overwritten(planned, start, end)
            if changes and ends[key_of(take)].unheard and not unheard:
                first = changes[0].clip
                leave(
                    f"{first.name!r} lies there ({first.start:.3f} to {first.end:.3f}), and "
                    "whether anybody sang in this take is not known: listen to it, then "
                    "--unheard-too"
                )
                continue
            planned = _after(planned, take, start, end, changes)
            verdicts.append(Verdict(take, PLACE, start, end, cut, changes))
    return verdicts + left


def misplaced(before, after, take, start, end, changes=()):
    """Why ``after`` is not ``before`` with one copy of ``take`` from
    ``start`` to ``end`` added and the ``changes`` made; None when it is."""
    hit = {change.clip.ref for change in changes}
    known = {clip.ref: clip for clip in before if clip.ref not in hit}
    new = [clip for clip in after if clip.ref not in known]
    now = {clip.ref: clip for clip in after}
    for ref, clip in known.items():
        if ref not in now:
            return f"{clip.name!r} at {clip.start:.3f} is gone from the vocal track"
        if not (same(now[ref].start, clip.start) and same(now[ref].end, clip.end)):
            return f"{clip.name!r} at {clip.start:.3f} changed its place or length"
    # Which of the parts keeps the old clip's object is Live's to choose.
    for change in changes:
        name, file = change.clip.name, change.clip.file
        for s, e in change.kept:
            rest = [c for c in new if c.file == file and same(c.start, s) and same(c.end, e)]
            if not rest:
                return f"no clip lies from {s:.3f} to {e:.3f}, where {name!r} was to stay"
            new.remove(rest[0])
    for clip in new:
        if clip.ref in hit:
            return f"{clip.name!r} still lies from {clip.start:.3f} to {clip.end:.3f}"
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
