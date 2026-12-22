"""The forensics timeline's report (#43): one self-contained HTML file,
inline CSS and SVG, no script. One of the eight files of ``timeline.py`` (see
its docstring), copied to the Ableton PC together with it.
"""

import datetime
import html
import json
import math

from timeline_model import ROWS, Span, ms_text, no_data_text, percentile
from timeline_ableset import state_text
from timeline_read import key_hash, key_scale, local_text, number, to_live, utc_text, value2db
from timeline_touch import OFFLINE

# The report's geometry (px).
WIDTH = 1600
PLOT_X0 = 190
# Room on the right for the last tick's label.
PLOT_X1 = WIDTH - 40
AXIS_H = 28
LINK_H = 110
LIVE_H = 36
KEY_TITLE_H = 18
ROW_H = 34
LANE_GAP = 10
# The round-trip axis is at least this tall (ms).
RTT_FLOOR_MS = 100.0
# Tick spacings of the time axis (ms), the first that gives at most MAX_TICKS.
TICK_STEPS_MS = (
    100,
    200,
    500,
    1000,
    2000,
    5000,
    10000,
    15000,
    30000,
    60000,
    120000,
    300000,
    600000,
    900000,
    1800000,
    3600000,
    7200000,
    21600000,
    43200000,
    86400000,
)
MAX_TICKS = 12


# --- the report (HTML, inline CSS and SVG) ---

CSS = """
body { font: 13px/1.4 system-ui, sans-serif; margin: 16px; color: #222; background: #fff; }
h1 { font-size: 18px; margin: 0 0 8px; }
table { border-collapse: collapse; margin: 8px 0 16px; }
tr.deck-unsent td, tr.deck-release td, tr.ableset-link.down td, tr.rule.failed td { color: #a00; }
th, td { border: 1px solid #ccc; padding: 2px 8px; text-align: left; vertical-align: top; }
td { font-variant-numeric: tabular-nums; }
.notes li { color: #8a4b00; }
svg { display: block; background: #fafafa; border: 1px solid #ddd; }
svg text { font: 11px system-ui, sans-serif; fill: #333; }
svg .tick { fill: #555; }
svg .grid { stroke: #e3e3e3; }
svg .lane { fill: #fff; stroke: #ddd; }
svg .key { font-weight: 600; }
svg .dropout { fill: rgba(220, 30, 30, 0.25); stroke: #c00; }
svg .busy { fill: rgba(255, 150, 0, 0.45); stroke: #e08000; }
svg .gap { fill: rgba(255, 200, 0, 0.45); }
svg .frame { fill: rgba(130, 60, 200, 0.45); }
svg .nodata { fill: rgba(120, 120, 120, 0.22); stroke: #777; stroke-dasharray: 2 2; }
svg .intent.unconfirmed { fill: #e08000; }
svg .intent.not_sent { fill: #c00; }
svg .reset { fill: #06c; }
svg .sock { stroke: #444; stroke-width: 1; }
svg .visibility { stroke: #888; stroke-dasharray: 3 3; }
svg .late-heartbeat { fill: #b35900; }
svg .gesture { fill: #a0a; }
svg .jump { fill: #c00; }
svg .rtt-page { fill: none; stroke: #06c; stroke-width: 1.2; }
svg .rtt-hub { fill: none; stroke: #2a2; stroke-width: 1.2; }
svg .value { fill: none; stroke: #222; stroke-width: 1.2; }
svg .dot { fill: #222; }
svg .unsent { fill: #fff; stroke: #c00; stroke-width: 1.2; }
"""


def esc(value):
    return html.escape(str(value), quote=True)


def tag(name, content=None, **attributes):
    """An element: ``class_`` is ``class``, ``data_x`` is ``data-x``; a None
    attribute is left out; ``content`` is markup."""
    text = "".join(
        f' {"class" if k == "class_" else k.replace("_", "-")}="{esc(v)}"'
        for k, v in attributes.items()
        if v is not None
    )
    if content is None:
        return f"<{name}{text}/>"
    return f"<{name}{text}>{content}</{name}>"


def title(text):
    return f"<title>{esc(text)}</title>"


def num(value):
    return f"{value:.1f}"


class Axis:
    """The window's time axis: epoch ms to x (px)."""

    def __init__(self, start, end):
        self.start, self.end = start, end

    def x(self, ms):
        ms = min(max(ms, self.start), self.end)
        return PLOT_X0 + (ms - self.start) * (PLOT_X1 - PLOT_X0) / (self.end - self.start)

    def ticks(self):
        """(ms, label) of the ticks: round local times."""
        span = self.end - self.start
        step = next((s for s in TICK_STEPS_MS if span / s <= MAX_TICKS), TICK_STEPS_MS[-1])
        local = datetime.datetime.fromtimestamp(self.start / 1000.0).astimezone()
        offset = local.utcoffset().total_seconds() * 1000.0
        ms = math.ceil((self.start + offset) / step) * step - offset
        ticks = []
        while ms <= self.end:
            moment = datetime.datetime.fromtimestamp(ms / 1000.0)
            label = moment.strftime("%H:%M:%S")
            if step < 1000:
                label += f".{moment.microsecond // 1000:03d}"
            ticks.append((ms, label))
            ms += step
        return ticks


def _band(axis, span, y, height, class_, tip, **data):
    x0, x1 = axis.x(span.start), axis.x(span.end)
    return tag(
        "rect",
        title(tip),
        class_=class_,
        x=num(x0),
        y=num(y),
        width=num(max(x1 - x0, 1.0)),
        height=num(height),
        **data,
    )


def _mark(axis, ms, y, height, class_, tip, width=3.0, **data):
    return tag(
        "rect",
        title(tip),
        class_=class_,
        x=num(axis.x(ms) - width / 2),
        y=num(y),
        width=num(width),
        height=num(height),
        **data,
    )


def _polyline(axis, points, class_, y_of):
    coords = " ".join(f"{num(axis.x(ms))},{num(y_of(value))}" for ms, value in points)
    return tag("polyline", "", class_=class_, points=coords) if points else ""


def _link_lane(t, axis, y):
    parts = [
        tag("rect", None, class_="lane", x=PLOT_X0, y=y, width=PLOT_X1 - PLOT_X0, height=LINK_H)
    ]
    top = max([RTT_FLOOR_MS] + [rtt for _, rtt in t.rtt_page + t.rtt_hub])
    parts.append(tag("text", "link", x=8, y=y + 14))
    parts.append(tag("text", esc(f"RTT 0-{top:.0f} ms"), x=8, y=y + 30))
    parts.append(tag("text", esc("page RTT (blue), hub ping RTT (green)"), x=8, y=y + 46))
    for d in t.dropouts:
        tip = f"dropout {d.ms:.1f} ms from {local_text(d.start)}"
        tip += ", socket lost" if d.info else ", socket kept"
        parts.append(
            _band(
                axis,
                d,
                y,
                LINK_H,
                "dropout",
                tip,
                data_start=num(d.start),
                data_end=num(d.end),
                data_ms=num(d.ms),
                data_socket_lost="true" if d.info else "false",
            )
        )
    for f in t.frames:
        tip = f"long frame {f.ms:.1f} ms at {local_text(f.start)}"
        parts.append(_band(axis, f, y + LINK_H - 12, 12, "frame", tip, data_start=num(f.start)))
    for d in t.no_data:
        kind, n = d.info[0], d.info[1]
        tip = f"no data: {no_data_text(d)}"
        parts.append(
            _band(
                axis,
                d,
                y,
                LINK_H,
                "nodata",
                tip,
                data_kind=kind,
                data_n=n,
                data_start=num(d.start),
                data_end=num(d.end),
            )
        )

    def y_of(rtt):
        return y + LINK_H - 4 - min(rtt, top) / top * (LINK_H - 8)

    parts.append(_polyline(axis, t.rtt_page, "rtt-page", y_of))
    parts.append(_polyline(axis, t.rtt_hub, "rtt-hub", y_of))
    for e in t.resets:
        tip = f"counter reset at {local_text(e.hub)} (it showed {e.data.get('count')})"
        parts.append(_mark(axis, e.hub, y, 12, "reset", tip, width=4.0))
    for ms, tip in t.socks:
        x = num(axis.x(ms))
        parts.append(tag("line", title(tip), class_="sock", x1=x, y1=y, x2=x, y2=y + LINK_H))
    for e in t.visibility:
        x = num(axis.x(e.hub))
        tip = "page hidden" if e.data.get("hidden") else "page visible"
        parts.append(tag("line", title(tip), class_="visibility", x1=x, y1=y, x2=x, y2=y + LINK_H))
    for e in t.system:
        tip = f"{system_text(e)} at {local_text(e.time)}"
        parts.append(_mark(axis, e.time, y + 14, 10, "gesture", tip, data_what=e.what))
    return "".join(parts), y + LINK_H + LANE_GAP


def system_text(e):
    """A system gesture (``SystemEvent``) in words, for a mark's tooltip."""
    if e.what == "zoom":
        return f"zoom to {_scale_text(e.scale)}"
    done = "prevented" if e.prevented else "not prevented"
    return f"{e.what} on {e.on or 'n/a'} ({done})"


def _scale_text(scale):
    return "n/a" if scale is None else f"{scale:g}"


def _live_lane(t, axis, y):
    parts = [
        tag("rect", None, class_="lane", x=PLOT_X0, y=y, width=PLOT_X1 - PLOT_X0, height=LIVE_H)
    ]
    parts.append(tag("text", "Live: busy, late heartbeats", x=8, y=y + 14))
    for b in t.busy:
        instance, still = b.info
        tip = f"Live busy ({instance}) {b.ms:.1f} ms from {local_text(b.start)}"
        tip += ", still busy at the window's end" if still else ""
        parts.append(
            _band(
                axis,
                b,
                y,
                LIVE_H - 10,
                "busy",
                tip,
                data_instance=instance,
                data_start=num(b.start),
                data_end=num(b.end),
            )
        )
    for ms, instance, gap in t.late:
        tip = f"late heartbeat ({instance}): {gap:.0f} ms after the previous one"
        parts.append(_mark(axis, ms, y + LIVE_H - 10, 10, "late-heartbeat", tip))
    return "".join(parts), y + LIVE_H + LANE_GAP


def _row(axis, key, row, points, gaps, scale, y):
    """One row of a control lane: its gaps, then its values."""
    digest = key_hash(key)
    parts = [
        tag("rect", None, class_="lane", x=PLOT_X0, y=y, width=PLOT_X1 - PLOT_X0, height=ROW_H)
    ]
    parts.append(tag("text", row, x=PLOT_X0 - 60, y=y + ROW_H // 2 + 4))
    for a, b, ms in gaps:
        parts.append(
            _band(
                axis,
                Span(a, b, ms, None),
                y,
                ROW_H,
                "gap",
                f"{row} gap {ms:.1f} ms from {local_text(a)}",
                data_line=row,
                data_key_hash=digest,
                data_start=num(a),
                data_end=num(b),
                data_ms=num(ms),
            )
        )

    def y_of(value):
        low, high = scale
        share = (min(max(value, low), high) - low) / (high - low)
        return y + ROW_H - 3 - share * (ROW_H - 6)

    scaled = [(p.time, number(p.value)) for p in points if number(p.value) is not None]
    drawn_as_line = scale is not None and len(scaled) > 1
    if drawn_as_line:
        parts.append(_polyline(axis, scaled, f"value {row}", y_of))
    for p in points:
        value = number(p.value)
        if drawn_as_line and not p.hollow:
            continue
        cy = y_of(value) if scale is not None and value is not None else y + ROW_H / 2
        tip = f"{row} {json.dumps(p.value)} at {local_text(p.time)}"
        if p.hollow:
            tip += " (not sent: the socket was down)"
        parts.append(
            tag(
                "circle",
                title(tip),
                class_="unsent" if p.hollow else "dot",
                cx=num(axis.x(p.time)),
                cy=num(cy),
                r="2.5" if p.hollow else "1.8",
            )
        )
    return "".join(parts)


def _key_lane(t, axis, key, y):
    lane = t.lanes[key]
    scale = key_scale(key)
    parts = [tag("text", esc(key), class_="key", x=8, y=y + 13)]
    y += KEY_TITLE_H
    for row in ROWS:
        parts.append(_row(axis, key, row, lane[row], lane["gaps"][row], scale, y))
        if row == "send":
            for e in t.intents.get(key, []):
                state = e.data.get("state")
                tip = f"the write (seq {e.data.get('seq')}) turned {state} at {local_text(e.hub)}"
                parts.append(
                    _mark(
                        axis,
                        e.hub,
                        y,
                        ROW_H,
                        f"intent {state}",
                        tip,
                        width=4.0,
                        data_state=state,
                        data_key_hash=key_hash(key),
                    )
                )
        if row == "applied":
            for jump in (j for j in t.jumps if j.key == key):
                tip = f"jump {db_text(jump.db_from)} -> {db_text(jump.db_to)}: {jump.cause}"
                parts.append(_mark(axis, jump.time, y, ROW_H, "jump", tip, width=2.0))
        y += ROW_H
    return tag("g", "".join(parts), class_="control", data_key_hash=key_hash(key)), y + LANE_GAP


def svg(t):
    """The time axis with every lane, as inline SVG."""
    axis = Axis(t.start, t.end)
    lanes = []
    y = AXIS_H
    for draw in (_link_lane, _live_lane):
        part, y = draw(t, axis, y)
        lanes.append(part)
    for key in t.keys:
        part, y = _key_lane(t, axis, key, y)
        lanes.append(part)
    height = y + 4
    grid = []
    for ms, label in axis.ticks():
        x = num(axis.x(ms))
        grid.append(tag("line", None, class_="grid", x1=x, y1=AXIS_H - 6, x2=x, y2=height))
        grid.append(tag("text", esc(label), class_="tick", x=x, y=16, text_anchor="middle"))
    content = "".join(grid + lanes)
    return tag(
        "svg",
        content,
        xmlns="http://www.w3.org/2000/svg",
        width=WIDTH,
        height=num(height),
        viewBox=f"0 0 {WIDTH} {num(height)}",
    )


def db_text(db):
    return "-inf dB" if db == float("-inf") else f"{db:.1f} dB"


# What the jump table's gap columns measure (S1, S2: the sets behind the two
# applied values).
JUMP_LEGEND = (
    "Cause: link (the hub's arrivals of the control stopped for over 100 ms while "
    "the page kept sending, or a dropout), live (Live's round trip of the batch or "
    "the wait at the hub over 100 ms, or Live busy), page (the page stopped sending "
    "for over 100 ms after S1, or a long frame stalled it between S1's send and "
    "S2's), no data (none of these, but the page's recorder dropped the long frames "
    "of that time), move (none of these). Arrival gap and send gap: the largest "
    "gaps from the arrival (send) before S1 to S2; page gap: the largest send gap "
    "after S1. Overlaps: a dropout or Live busy over the interval of the two "
    "applied values, a long frame (frame) or dropped long frames (nodata) between "
    "S1's send and S2's (over the applied interval when S1 or S2 is not in the "
    "log). S1 and S2 are the sets behind the two applied values."
)


def _jumps_table(t):
    if not t.jumps:
        return "<p>No volume jump over 3 dB between two applied values.</p>"
    head = "".join(
        f"<th>{h}</th>"
        for h in (
            "time (local)",
            "control",
            "from → to",
            "cause",
            "arrival gap",
            "send gap",
            "page gap",
            "Live rtt",
            "wait at the hub",
            "overlaps",
        )
    )
    rows = []
    for j in t.jumps:
        cells = (
            local_text(j.time),
            j.key,
            f"{db_text(j.db_from)} → {db_text(j.db_to)}",
            j.cause,
            f"{ms_text(j.gaps['arrival'])} ms",
            f"{ms_text(j.gaps['send'])} ms",
            f"{ms_text(j.gaps['page'])} ms",
            f"{ms_text(j.rtt_ms)} ms",
            f"{ms_text(j.wait_ms)} ms",
            ", ".join(j.overlaps) or "none",
        )
        content = "".join(f"<td>{esc(c)}</td>" for c in cells)
        rows.append(
            tag("tr", content, class_="jump", data_cause=j.cause, data_key_hash=key_hash(j.key))
        )
    table = f'<table class="jumps"><tr>{head}</tr>{"".join(rows)}</table>'
    return f"<p>{esc(JUMP_LEGEND)}</p>{table}"


# What the touch table's columns measure.
TOUCH_LEGEND = (
    "Touches of a single volume fader that say where they started (PR D). Start: "
    "the fader's position at the down (local: its own, after a release or with a "
    "write open; else the page's value of Live); Live before: Live's value when "
    "the touch's first set reached the hub; first applied: the first value Live "
    "took of the touch's own sets. Jump: first applied against Live before; "
    "finger: the finger's own move up to that set; off: first applied against "
    "where the finger alone would have taken Live from Live before. A "
    "first-touch jump: jump and off both over 1 dB. Why: stale (the page's value "
    "of Live differed from the hub's), local (the fader started from its own "
    "position), other. First move (PR F): anchored when the touch's first "
    "pointer move left the fader where the touch started (the drag counts "
    "from it, and so do finger and off), applied when it moved it, n/a for an "
    "older page or a touch that sent nothing. Down to first move and to "
    "first send on the page's clock. Move gaps: two moves over 50 ms apart while "
    "the finger went on over 3 px; held: 3 or more frames in a row sending the "
    "value of the frame before while the finger moved. No data: spans whose "
    "moves the page's recorder dropped (its backlog was full); no move gap or "
    "held run is counted across them, and the hub's sets in them still arrived."
)


def _db_or_na(db):
    return "n/a" if db is None else f"{db:.1f}"


def _no_data_text(touch):
    """A touch's no-data spans (moves the recorder dropped), or none."""
    if not touch.no_data:
        return "none"
    return (
        f"{touch.no_data} ({ms_text(touch.no_data_ms)} ms; the hub got "
        f"{touch.no_data_sets} sets in it)"
    )


def _touches_table(t):
    if not t.touches:
        return "<p>No touch of a single volume fader with its start in the window.</p>"
    head = "".join(
        f"<th>{h}</th>"
        for h in (
            "time (local)",
            "control",
            "start",
            "Live before",
            "first applied",
            "jump",
            "finger",
            "off",
            "first-touch jump",
            "first move",
            "down to first move",
            "down to first send",
            "move gaps",
            "held",
            "no data",
        )
    )
    rows = []
    for touch in t.touches:

        def level(value):
            return "n/a" if value is None else db_text(value2db(value))

        start = "n/a" if touch.start is None else db_text(value2db(to_live(touch.start, touch.law)))
        start += " (local)" if touch.local else ""
        worst = max((g.ms for g in touch.move_gaps), default=None)
        cells = (
            local_text(touch.time),
            touch.key,
            start,
            level(touch.live_before),
            level(touch.first_applied),
            f"{_db_or_na(touch.jump_db)} dB",
            f"{_db_or_na(touch.finger_db)} dB",
            f"{_db_or_na(touch.off_db)} dB",
            f"yes ({touch.why})" if touch.first_jump else "no",
            touch.first_move or "n/a",
            f"{ms_text(touch.first_move_ms)} ms",
            f"{ms_text(touch.first_send_ms)} ms",
            f"{len(touch.move_gaps)} (longest {ms_text(worst)} ms)",
            str(touch.held_runs),
            _no_data_text(touch),
        )
        content = "".join(f"<td>{esc(c)}</td>" for c in cells)
        rows.append(
            tag(
                "tr",
                content,
                class_="touch",
                data_key_hash=key_hash(touch.key),
                data_first_jump="true" if touch.first_jump else "false",
                data_why=touch.why,
                data_first_move=touch.first_move,
                data_jump_db=_db_or_na(touch.jump_db),
                data_finger_db=_db_or_na(touch.finger_db),
                data_off_db=_db_or_na(touch.off_db),
                data_first_move_ms=ms_text(touch.first_move_ms),
                data_first_send_ms=ms_text(touch.first_send_ms),
                data_move_gaps=len(touch.move_gaps),
                data_held=touch.held_runs,
                data_no_data=touch.no_data,
                data_no_data_ms=ms_text(touch.no_data_ms),
                data_no_data_sets=touch.no_data_sets,
            )
        )
    table = f'<table class="touches"><tr>{head}</tr>{"".join(rows)}</table>'
    return f"<p>{esc(TOUCH_LEGEND)}</p>{table}"


# What the system gestures' table lists.
SYSTEM_LEGEND = (
    "What the browser or the system did with a touch (PR G), recorded by the "
    "page: a context menu, a selection or a drag that started (the surface "
    "prevents them: one not prevented escaped), a pinch's start (any two "
    "fingers down, two faders at once too), a cancelled pointer (the browser "
    "or the system took the touch, e.g. a row panned from its background), a "
    "pointer capture lost while the finger was still down (the system took "
    "the touch, or the control went away under the finger: on none), and "
    "each change of the page's zoom. On: the control's kind (its keys in the "
    "next column) or the element's. Prevented: whether the page stopped the "
    "browser's own action (a cancelled pointer or a lost capture cannot be)."
)


def _system_table(t):
    if not t.system:
        return "<p>No system gesture and no zoom in the window.</p>"
    head = "".join(
        f"<th>{h}</th>"
        for h in ("time (local)", "event", "on", "control", "prevented", "pointer", "scale")
    )
    rows = []
    for e in t.system:
        prevented = None if e.prevented is None else ("true" if e.prevented else "false")
        cells = (
            local_text(e.time),
            e.what,
            e.on or "n/a",
            ", ".join(e.keys) or "none",
            {"true": "yes", "false": "no"}.get(prevented, "n/a"),
            "n/a" if e.pointer is None else str(e.pointer),
            _scale_text(e.scale),
        )
        content = "".join(f"<td>{esc(c)}</td>" for c in cells)
        rows.append(
            tag(
                "tr",
                content,
                class_="sys",
                data_time=num(e.time),
                data_what=e.what,
                data_on=e.on,
                data_key_hash=key_hash(e.keys[0]) if e.keys else None,
                data_prevented=prevented,
                data_pointer=None if e.pointer is None else str(e.pointer),
                data_scale=None if e.scale is None else _scale_text(e.scale),
            )
        )
    table = f'<table class="system"><tr>{head}</tr>{"".join(rows)}</table>'
    return f"<p>{esc(SYSTEM_LEGEND)}</p>{table}"


DETAIL_LEGEND = (
    "Channel detail (#71): each step of a hold on a strip's burger and of the detail it "
    "opens, as the page recorded it: press (a finger down on the burger), slid (it slid "
    "off: no tap, nothing opened), tap (lifted before the hold: the hint), open (by the "
    "hold's check, or a lift after the hold) and close (the exit, a new layout without the "
    "strip, a strip without a label carried into a new layout, or the strip in conflict). The channel is the strip's volume and mute."
)


def _detail_table(t):
    if not t.details:
        return "<p>No channel detail step in the window.</p>"
    head = "".join(f"<th>{h}</th>" for h in ("time (local)", "step", "why", "channel", "pointer"))
    rows = []
    for e in t.details:
        cells = (
            local_text(e.time),
            e.what,
            e.why or "n/a",
            ", ".join(e.keys) or "none",
            "n/a" if e.pointer is None else str(e.pointer),
        )
        content = "".join(f"<td>{esc(c)}</td>" for c in cells)
        rows.append(
            tag(
                "tr",
                content,
                class_="detail",
                data_time=num(e.time),
                data_what=e.what,
                data_why=e.why,
                data_key_hash=key_hash(e.keys[0]) if e.keys else None,
                data_pointer=None if e.pointer is None else str(e.pointer),
            )
        )
    table = f'<table class="detail"><tr>{head}</tr>{"".join(rows)}</table>'
    return f"<p>{esc(DETAIL_LEGEND)}</p>{table}"


EQ_LEGEND = (
    "Pro-Q 4 screen (#71): each finger on the editor's picture as the page recorded it "
    "(down, up, cancel, and stale: a finger refused because the picture did not yet show "
    "the page's last input; lost finger: one whose end never came, ended by the next primary "
    "finger of its type or a hidden page, #124), at the editor's picture pixels with the page's "
    "zoom; then each second of drawing: the frames drawn, the latency samples (from an input's "
    "send to the draw of the first picture that shows it), the inputs shown whose send time "
    "the page no longer kept (lost inputs) and the longest decode; then Pro-Q's own undo (PR P2a): each page's "
    "undo (done: its ↶ read lit and was tapped at x, y; nothing: it read grey, nothing to "
    "undo; else why the hub refused it) and each read of the ↶ the hub makes after an open "
    "or a resize, never tapped (lit, grey or missing), with the picture's size; and each "
    "press of the page's ↶ VRÁTIŤ the hub answered (eq_undo, PR P2b: at the press, the "
    "undo's input number n, the answer the page got and the ms it waited for it)."
)


def _eq_table(t):
    if not t.eq_fingers and not t.eq_latency and not t.eq_undos:
        return "<p>No Pro-Q 4 finger or picture in the window.</p>"
    head = "".join(f"<th>{h}</th>" for h in ("time (local)", "what", "pointer", "x", "y", "zoom"))
    rows = []
    for f in t.eq_fingers:
        cells = (
            local_text(f.time),
            f.what,
            "n/a" if f.pointer is None else str(f.pointer),
            *("n/a" if v is None else f"{v:.1f}" for v in (f.x, f.y)),
            "n/a" if f.zoom is None else f"{f.zoom:.2f}",
        )
        content = "".join(f"<td>{esc(c)}</td>" for c in cells)
        rows.append(
            tag(
                "tr",
                content,
                class_="eq-finger",
                data_time=num(f.time),
                data_what=f.what,
                data_pointer=None if f.pointer is None else str(f.pointer),
            )
        )
    fingers = f'<table class="eq-fingers"><tr>{head}</tr>{"".join(rows)}</table>'
    head = "".join(
        f"<th>{h}</th>"
        for h in (
            "time (local)",
            "frames",
            "samples",
            "lost",
            "median ms",
            "max ms",
            "decode max ms",
        )
    )
    rows = []
    for lat in t.eq_latency:
        ordered = sorted(lat.samples)
        median = percentile(ordered, 0.50)
        cells = (
            local_text(lat.time),
            str(lat.frames),
            str(len(ordered)),
            str(lat.lost),
            ms_text(median),
            ms_text(ordered[-1] if ordered else None),
            ms_text(lat.decode_ms),
        )
        content = "".join(f"<td>{esc(c)}</td>" for c in cells)
        rows.append(
            tag(
                "tr",
                content,
                class_="eq-lat",
                data_time=num(lat.time),
                data_samples=str(len(ordered)),
                data_lost=str(lat.lost),
            )
        )
    latency = f'<table class="eq-lat"><tr>{head}</tr>{"".join(rows)}</table>'
    return f"<p>{esc(EQ_LEGEND)}</p>{fingers}{latency}{_eq_undo_table(t)}"


def _eq_undo_table(t):
    """Pro-Q's own undo (PR P2a): one row per page's undo and per read of the
    ↶, with its result; PR P2b: the page's own record of each press, with
    its input number and its wait, beside the hub's."""
    head = "".join(
        f"<th>{h}</th>"
        for h in ("time (local)", "what", "session", "n", "result", "x", "y", "picture", "ms")
    )
    rows = []
    for u in t.eq_undos:
        size = "n/a" if u.width is None or u.height is None else f"{u.width}x{u.height}"
        cells = (
            local_text(u.time),
            u.what,
            *("n/a" if v is None else str(v) for v in (u.session, u.n)),
            u.result,
            *("n/a" if v is None else str(v) for v in (u.x, u.y)),
            size,
            ms_text(u.ms),
        )
        content = "".join(f"<td>{esc(c)}</td>" for c in cells)
        rows.append(
            tag(
                "tr",
                content,
                class_="eq-undo",
                data_time=num(u.time),
                data_what=u.what,
                data_result=u.result,
            )
        )
    return f'<table class="eq-undo"><tr>{head}</tr>{"".join(rows)}</table>'


DECK_LEGEND = (
    "Stream Deck (#52): each press with the hub's delay (the page's send to the hub), "
    "Companion's round trip, the hold as the page measured it and as the hub forwarded "
    "it, and what became of it (forwarded and answered ok, refused by Companion with its "
    "error, offline: the link was lost with it on the way, or the hub's reason for not "
    "forwarding it); then the releases the hub made itself with Companion's answer, the red "
    "flashes (downs that did nothing: not sent by the page, refused by the hub offline or "
    "late, or answered not ok), Companion's key changes within 10 s of a press of the key "
    "(did Companion react: pressed, colour, image changed) and Companion's link outages. "
    "Keys are their index."
)


def _answer_text(ok, error):
    """What Companion's answer to a forwarded press or release says."""
    if ok is None:
        return "no answer read"
    if ok:
        return "ok"
    return "offline" if error == OFFLINE else f"refused: {error or 'n/a'}"


def _press_outcome(p):
    """A press row's outcome: the hub's reason, or Companion's answer."""
    if not p.forwarded:
        return p.reason or "n/a"
    return "forwarded" if p.ok else _answer_text(p.ok, p.error)


def _release_outcome(r):
    """A release row's outcome: lost, or its reason and Companion's answer."""
    if r.reason == "lost":
        return "lost: never released"
    if r.reason == "stop":
        return "stop (answered after the hub's router ended: no record)"
    return f"{r.reason or 'n/a'}: {_answer_text(r.ok, r.error)}"


def _unsent_outcome(u):
    """A red flash's outcome: where it stopped, and why."""
    if u.where == "page":
        return "not sent (page)"
    if u.where == "hub":
        return f"refused by the hub: {u.why or 'n/a'}"
    return _answer_text(False, u.why)


def _flag(value):
    """``true``/``false`` for an attribute, None (left out) when unknown."""
    return None if value is None else ("true" if value else "false")


def _key_change_text(k):
    """A key change's cells: pressed, colour, image."""
    pressed = {True: "pressed", False: "released"}.get(k.pressed, "n/a")
    image = {True: "image changed", False: "same image"}.get(k.img_changed, "image n/a")
    return f"{pressed}, {k.color or 'no colour'}, {image}"


def _deck_table(t):
    if not (t.deck_presses or t.deck_releases or t.deck_unsent or t.deck_outages or t.deck_keys):
        return "<p>No Stream Deck activity in the window.</p>"
    head = "".join(
        f"<th>{h}</th>"
        for h in (
            "time (local)",
            "key",
            "press",
            "delay",
            "Companion",
            "hold (page)",
            "hold (hub)",
            "outcome",
        )
    )
    rows = []
    for p in t.deck_presses:
        cells = (
            local_text(p.time),
            str(p.key),
            "down" if p.down else f"up ({p.why or 'n/a'})",
            ms_text(p.delay_ms),
            ms_text(p.rtt_ms),
            ms_text(p.hold_ms),
            ms_text(p.hub_hold_ms),
            _press_outcome(p),
        )
        rows.append(
            tag(
                "tr",
                "".join(f"<td>{esc(c)}</td>" for c in cells),
                class_="deck-press",
                data_time=num(p.time),
                data_key=str(p.key),
                data_down="true" if p.down else "false",
                data_forwarded="true" if p.forwarded else "false",
                data_reason=p.reason,
                data_why=p.why,
                data_rtt=None if p.rtt_ms is None else num(p.rtt_ms),
                data_ok=_flag(p.ok),
                data_error=p.error,
            )
        )
    for r in t.deck_releases:
        lost = r.reason == "lost"
        cells = (
            local_text(r.time),
            str(r.key),
            "up (the hub's)",
            "",
            "",
            "",
            ms_text(r.hub_hold_ms),
            _release_outcome(r),
        )
        rows.append(
            tag(
                "tr",
                "".join(f"<td>{esc(c)}</td>" for c in cells),
                class_="deck-release",
                data_time=num(r.time),
                data_key=str(r.key),
                data_reason=r.reason,
                data_released="false" if lost else "true",
                data_ok=_flag(r.ok),
                data_error=r.error,
            )
        )
    for u in t.deck_unsent:
        cells = (
            local_text(u.time),
            str(u.key),
            "down (red flash)",
            "",
            "",
            "",
            "",
            _unsent_outcome(u),
        )
        rows.append(
            tag(
                "tr",
                "".join(f"<td>{esc(c)}</td>" for c in cells),
                class_="deck-unsent",
                data_time=num(u.time),
                data_key=str(u.key),
                data_where=u.where,
                data_why=u.why,
            )
        )
    for k in t.deck_keys:
        cells = (
            local_text(k.time),
            str(k.key),
            "Companion's key",
            "",
            f"+{ms_text(k.since_press_ms)} ms",
            "",
            "",
            _key_change_text(k),
        )
        rows.append(
            tag(
                "tr",
                "".join(f"<td>{esc(c)}</td>" for c in cells),
                class_="deck-key",
                data_time=num(k.time),
                data_key=str(k.key),
                data_pressed=_flag(k.pressed),
                data_color=k.color,
                data_img_changed=_flag(k.img_changed),
                data_since_press=num(k.since_press_ms),
            )
        )
    table = f'<table class="deck"><tr>{head}</tr>{"".join(rows)}</table>'
    outages = "".join(
        tag(
            "li",
            esc(
                f"{local_text(o.start)} to {local_text(o.end)}: {ms_text(o.ms)} ms ({o.error or 'n/a'})"
            ),
            class_="deck-outage",
            data_ms=num(o.ms),
        )
        for o in t.deck_outages
    )
    outage_list = f"<p>Companion link outages:</p><ul>{outages}</ul>" if outages else ""
    return f"<p>{esc(DECK_LEGEND)}</p>{table}{outage_list}"


ABLESET_LEGEND = (
    "AbleSet's tab (#90): the hub's link to AbleSet, the truth about AbleSet's state (read "
    "every 5 s, down at the second failed read in a row, up at the first good one; each "
    "change is a hub row), and each step of the page's tab: open and close, the probe's "
    "answer (ok or failed, ms from its start: failed is the sign-in through the tunnel, the "
    "unreachable panel on the LAN), the frame's load (ms from its mount), each panel shown "
    "and a press of the sign-in. The last column is the hub's link at the step: a down panel "
    "while the link was up came from the page's own socket."
)


def _ableset_result(s):
    """A page step's result cell: the probe's answer, the panel's name."""
    if s.what == "probe":
        return {True: "ok", False: "failed"}.get(s.ok, "n/a")
    return s.panel or ""


def _ableset_table(t):
    state = state_text(t.ableset_start)
    head_line = tag(
        "p",
        esc(f"AbleSet's link at the window's start (the hub): {state}"),
        class_="ableset-start",
        data_link=state,
    )
    if not (t.ableset_links or t.ableset_steps or t.ableset_outages):
        return (
            f"{head_line}<p>No AbleSet link change and no step of AbleSet's tab in the window.</p>"
        )
    head = "".join(
        f"<th>{h}</th>" for h in ("time (local)", "from", "step", "result", "ms", "AbleSet (hub)")
    )
    rows = []
    for link in t.ableset_links:
        if link.up:
            why = f"after {link.failures} failed reads" if link.failures else ""
        else:
            why = link.error or "n/a"
        cells = (local_text(link.time), "hub", "link " + state_text(link.up), why, "", "")
        rows.append(
            (
                link.time,
                0,
                tag(
                    "tr",
                    "".join(f"<td>{esc(c)}</td>" for c in cells),
                    class_="ableset-link " + state_text(link.up),
                    data_time=num(link.time),
                    data_up=_flag(link.up),
                    data_failures=None if link.failures is None else str(link.failures),
                ),
            )
        )
    for s in t.ableset_steps:
        cells = (
            local_text(s.time),
            "page",
            s.what,
            _ableset_result(s),
            "" if s.ms is None else ms_text(s.ms),
            state_text(s.link),
        )
        rows.append(
            (
                s.time,
                1,
                tag(
                    "tr",
                    "".join(f"<td>{esc(c)}</td>" for c in cells),
                    class_="ableset-step",
                    data_time=num(s.time),
                    data_what=s.what,
                    data_ok=_flag(s.ok),
                    data_ms=None if s.ms is None else num(s.ms),
                    data_panel=s.panel,
                    data_link=state_text(s.link),
                ),
            )
        )
    rows.sort(key=lambda row: row[:2])
    table = f'<table class="ableset"><tr>{head}</tr>{"".join(row[2] for row in rows)}</table>'
    outages = "".join(
        tag(
            "li",
            esc(
                f"{local_text(o.start)} to {local_text(o.end)}: {ms_text(o.ms)} ms "
                f"({o.error or 'n/a'})"
                + ("" if o.read else ", its start counted back from the up's failed reads")
            ),
            class_="ableset-outage",
            data_ms=num(o.ms),
            data_read=_flag(o.read),
        )
        for o in t.ableset_outages
    )
    outage_list = (
        f"<p>AbleSet outages (the hub's link down):</p><ul>{outages}</ul>" if outages else ""
    )
    return f"<p>{esc(ABLESET_LEGEND)}</p>{head_line}{table}{outage_list}"


RULES_LEGEND = (
    "The rules (#130): each step of a rail button or a guarded mute (button mute, #162) as "
    "the page recorded it (press, tap, hold: the act at the hold's end, full: only in logs before "
    "1.62.1, where the lift acted, hint: a mute lifted before its hold's end, nothing sent, already: another tablet did it during the hold, nothing sent, "
    "refused: nothing sent, slid, lost, "
    "cancel; AUTOTUNE's panel: close, singer) with the keys it writes, and the hub's rule "
    "records in time order: the transport (play, stop, or the error that left the rules blind), STAGE "
    "AUT (flag, write of the stage mics' mute, a failed write), REVERB (every step: aut, "
    "tap, wait, lower with its glides or no fader, return, pending, skipped with why, a "
    "set's window opening or ending), the fader links' switches and AUTOTUNE's steps. At "
    "one time the page's step comes first: the hub's records answer it. Failures (what the "
    "hub itself warns about) are red."
)


def _rules_table(t):
    if not t.rules:
        return "<p>No rail step and no rule record in the window.</p>"
    head = "".join(
        f"<th>{h}</th>" for h in ("time (local)", "from", "rule", "step", "button", "detail")
    )
    rows = []
    for r in t.rules:
        cells = (
            local_text(r.time),
            r.source,
            r.kind,
            r.what,
            r.button or "",
            r.detail,
        )
        rows.append(
            tag(
                "tr",
                "".join(f"<td>{esc(c)}</td>" for c in cells),
                class_="rule failed" if r.failed else "rule",
                data_time=num(r.time),
                data_source=r.source,
                data_kind=r.kind,
                data_what=r.what,
                data_button=r.button,
                data_step=r.step,
                data_key_hash=key_hash(r.keys[0]) if r.keys else None,
                data_pointer=None if r.pointer is None else str(r.pointer),
                data_failed=_flag(r.failed),
            )
        )
    table = f'<table class="rules"><tr>{head}</tr>{"".join(rows)}</table>'
    return f"<p>{esc(RULES_LEGEND)}</p>{table}"


def render(t, pairs, files):
    """The whole report: the window, ``files`` (the names read), the notes,
    the summary ``pairs``, the lanes and the jumps."""
    window = (
        f"{local_text(t.start)} to {local_text(t.end)} local time "
        f"({utc_text(t.start)} to {utc_text(t.end)})"
    )
    notes = "".join(f"<li>{esc(n)}</li>" for n in t.notes) or "<li>none</li>"
    empty = "" if t.records else "<p><strong>The window holds no records.</strong></p>"
    table = "".join(
        f'<tr><th>{esc(n)}</th><td data-k="{esc(n)}">{esc(v)}</td></tr>' for n, v in pairs
    )
    return (
        "<!doctype html>\n"
        '<html lang="en"><head><meta charset="utf-8">'
        # No icon to fetch: a report served over HTTP stays without a 404.
        '<link rel="icon" href="data:,">'
        "<title>fohmixer timeline</title>"
        f"<style>{CSS}</style></head><body>"
        "<h1>fohmixer timeline</h1>"
        f"<p>Window: {esc(window)}</p>"
        f"<p>Files read: {esc(', '.join(files) or 'none')}</p>"
        f"<p>Records in the window: {t.records}</p>"
        f'<p>Notes:</p><ul class="notes">{notes}</ul>'
        f"{empty}"
        f'<h2>Summary</h2><table class="summary">{table}</table>'
        f"<h2>Timeline</h2>{svg(t)}"
        f"<h2>Volume jumps over 3 dB</h2>{_jumps_table(t)}"
        f"<h2>Touches of single volume faders</h2>{_touches_table(t)}"
        f"<h2>System gestures</h2>{_system_table(t)}"
        f"<h2>Channel detail</h2>{_detail_table(t)}"
        f"<h2>Pro-Q 4 screen</h2>{_eq_table(t)}"
        f"<h2>Stream Deck</h2>{_deck_table(t)}"
        f"<h2>AbleSet</h2>{_ableset_table(t)}"
        f"<h2>Rules</h2>{_rules_table(t)}"
        "</body></html>\n"
    )
