#!/usr/bin/env python3
"""Keep the FohMixer Pilot device's patch in shape (#289).

The device (`live-device/FohMixer-Pilot/FohMixer Pilot.maxpat`, a Max for
Live audio effect on the master set's PILOT track) plays a steady 440 Hz
sine at -70 dBFS on both outputs, whether Live's transport runs or not:
dasio's tone watch counts every break of it as a master audio-callback miss.
Nothing in CI can run the patch, so it is held box by box and line by line:

- `cycle~ 440` into `*~ <gain>` into both `plugout~` inlets, and nothing
  else (`BOXES`, `WIRING`: every object box, every comment and every line,
  no more, no fewer); the gain's text is the -70 dBFS factor (`GAIN_DB`)
  rounded to six decimals (`gain_text`), and it lies within `TOLERANCE_DB`
  of -70 dB;
- no `plugin~` (the input is ignored: nothing of the track reaches the
  output), no clock, LOM or network object (`FORBIDDEN`, named on its own
  so a stray one says why), no parameter and no parameters table, no
  absolute path (`check_lufs_device.py`'s helpers, never a copy);
- the face shows `v<version>` (`version.txt`, the workspace version).

Exit 0 when all hold, else 1 with one `::error::` line per problem.
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_lufs_device as lufs  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
FOLDER = Path("live-device") / "FohMixer-Pilot"
MAXPAT = FOLDER / "FohMixer Pilot.maxpat"
VERSION_TXT = FOLDER / "version.txt"
TONE_HZ = 440
GAIN_DB = -70.0
# How far the rounded factor may lie from GAIN_DB (six decimals: -70.003 dB).
TOLERANCE_DB = 0.01


def gain_text(gain_db: float = GAIN_DB) -> str:
    """The `*~` argument for `gain_db` (dBFS of a full-scale sine)."""
    return f"{10 ** (gain_db / 20):.6f}"


# Every object box of the patch, by id, with its words.
BOXES = {
    "obj-tone": ["cycle~", str(TONE_HZ)],
    "obj-gain": ["*~", gain_text()],
    "obj-plugout": ["plugout~"],
}
# The face: comments only (no number box, no parameter).
LABEL = f"{TONE_HZ} Hz {GAIN_DB:.0f} dBFS"
COMMENTS = {"obj-title": "FohMixer Pilot", "obj-label": LABEL}
VERSION_BOX = "obj-version"
# Every line of the patch.
WIRING = {
    (("obj-tone", 0), ("obj-gain", 0)),
    (("obj-gain", 0), ("obj-plugout", 0)),
    (("obj-gain", 0), ("obj-plugout", 1)),
}
# A line's keys: its two ends only (no `disabled`, `hidden` or the like: a
# disabled line would silence the tone while the check still saw it).
LINE_KEYS = {"source", "destination"}
# Kinds with no place in the device: its input, a clock or the scheduler,
# the network; and any `live.*` object (Live's object model: `live.path`,
# `live.object`, `live.thisdevice`, ...).
FORBIDDEN = (
    "plugin~",
    *lufs.TIMED,
    *lufs.LOW_PRIORITY,
    "udpsend",
    "udpreceive",
    "jit.net.send",
    "maxurl",
)


def patch_errors(where: str, text: str, version: str) -> list[str]:
    """The problems of the Pilot patch."""
    errors: list[str] = []
    if lufs.ABSOLUTE_PATH.search(text):
        errors.append(f"{where} holds an absolute file path")
    try:
        patcher = json.loads(text)["patcher"]
        every = lufs.boxes(patcher)
    except (ValueError, KeyError, TypeError, AttributeError) as error:
        return errors + [f"{where} is not a Max patcher: {error}"]
    if "parameters" in patcher:
        errors.append(f"{where}: a parameters table (the device has no parameters)")
    errors += [
        f"{where}: {b.get('id')} is a parameter (the device has none)"
        for b in every
        if lufs.is_parameter(b)
    ]
    errors += [
        f"{where}: {b.get('id')} ('{b.get('text')}') has no place in the Pilot device "
        "(no input, clock, LOM or network object: only the tone into plugout~)"
        for b in every
        if lufs.kind(b) in FORBIDDEN or lufs.kind(b).startswith("live.")
    ]
    errors += lufs.line_errors(where, patcher)
    ids = {b.get("id"): b for b in every}
    if len(ids) != len(every):
        seen = [b.get("id") for b in every]
        twice = sorted({str(i) for i in seen if seen.count(i) > 1})
        errors.append(f"{where}: boxes share an id (each id names one box): {twice}")
    objects = {i for i, b in ids.items() if b.get("maxclass") != "comment"}
    comments = {i for i, b in ids.items() if b.get("maxclass") == "comment"}
    extra = sorted(str(i) for i in objects - set(BOXES))
    if extra:
        errors.append(f"{where}: boxes the device does not hold: {extra}")
    errors += [
        f"{where}: {box} must be '{' '.join(words)}', has {lufs.words(ids.get(box, {}))}"
        for box, words in BOXES.items()
        if lufs.words(ids.get(box, {})) != words or ids[box].get("maxclass") != "newobj"
    ]
    wanted_comments = {**COMMENTS, VERSION_BOX: f"v{version}"}
    if comments != set(wanted_comments):
        errors.append(
            f"{where}: the face's comments must be {sorted(wanted_comments)}, has {sorted(comments)}"
        )
    errors += [
        f"{where}: the comment {box} must read '{wanted}', has '{ids[box].get('text')}'"
        for box, wanted in COMMENTS.items()
        if box in ids and ids[box].get("text") != wanted
    ]
    errors += [
        f"{where}: a line with more than its two ends ({sorted(set(ln['patchline']) - LINE_KEYS)}): "
        f"{ln['patchline'].get('source')} -> {ln['patchline'].get('destination')}"
        for ln in patcher.get("lines", [])
        if isinstance(ln.get("patchline"), dict) and set(ln["patchline"]) - LINE_KEYS
    ]
    lines = {
        (tuple(ln["patchline"]["source"]), tuple(ln["patchline"]["destination"]))
        for ln in patcher.get("lines", [])
        if isinstance(ln.get("patchline"), dict)
        and isinstance(ln["patchline"].get("source"), list)
        and isinstance(ln["patchline"].get("destination"), list)
    }
    errors += [
        f"{where}: the line {src[0]}:{src[1]} -> {dst[0]}:{dst[1]} is missing"
        for src, dst in sorted(WIRING - lines)
    ]
    errors += [
        f"{where}: the line {src[0]}:{src[1]} -> {dst[0]}:{dst[1]} has no place in the device"
        for src, dst in sorted(lines - WIRING)
    ]
    errors += level_errors(where, ids.get("obj-gain", {}))
    shown = [b.get("text") for b in every if b.get("varname") == "version"]
    if shown != [f"v{version}"] or ids.get(VERSION_BOX, {}).get("varname") != "version":
        errors.append(f"{where}: its face shows {shown}, expected ['v{version}'] (version.txt)")
    return errors


def level_errors(where: str, gain: dict) -> list[str]:
    """The gain box's factor lies within TOLERANCE_DB of GAIN_DB (a second
    guard on the -70 dB maths: `BOXES` already pins the exact text)."""
    found = lufs.words(gain)
    try:
        factor = float(found[1]) if len(found) == 2 else math.nan
    except ValueError:
        factor = math.nan
    level = 20 * math.log10(factor) if factor > 0 else math.nan
    if not abs(level - GAIN_DB) <= TOLERANCE_DB:
        return [
            f"{where}: the tone's gain {found[1:]} is not {GAIN_DB:.0f} dBFS (±{TOLERANCE_DB} dB)"
        ]
    return []


def check(root: Path) -> list[str]:
    version = (root / VERSION_TXT).read_text(encoding="utf-8").strip()
    text = (root / MAXPAT).read_text(encoding="utf-8")
    return patch_errors(MAXPAT.as_posix(), text, version)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="The Pilot device's patch.")
    parser.add_argument("--root", type=Path, default=ROOT)
    args = parser.parse_args(argv)
    errors = check(args.root)
    for error in errors:
        print(f"::error::{error}")
    if errors:
        return 1
    print("FohMixer Pilot: the tone, its level, its wiring and version agree; nothing else")
    return 0


if __name__ == "__main__":
    sys.exit(main())
