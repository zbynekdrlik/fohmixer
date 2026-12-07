"""Tests for check_pilot_device.py (#289): the real patch passes, each
broken rule is named."""

from __future__ import annotations

import json
import math
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_pilot_device as cp  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
TEXT = (ROOT / cp.MAXPAT).read_text(encoding="utf-8")
VERSION = (ROOT / cp.VERSION_TXT).read_text(encoding="utf-8").strip()


def errors(text: str, version: str = VERSION) -> list[str]:
    return cp.patch_errors("p", text, version)


def edited(change) -> str:
    """The real patch with `change(patcher)` applied."""
    patch = json.loads(TEXT)
    change(patch["patcher"])
    return json.dumps(patch)


def box(patcher: dict, box_id: str) -> dict:
    return next(b["box"] for b in patcher["boxes"] if b["box"]["id"] == box_id)


def add_box(patcher: dict, text: str, box_id: str = "obj-x", maxclass: str = "newobj") -> None:
    patcher["boxes"].append(
        {
            "box": {
                "id": box_id,
                "maxclass": maxclass,
                "text": text,
                "numinlets": 2,
                "numoutlets": 2,
                "outlettype": ["signal", "signal"],
            }
        }
    )


def add_line(patcher: dict, src: list, dst: list) -> None:
    patcher["lines"].append({"patchline": {"source": src, "destination": dst}})


class PilotDeviceTests(unittest.TestCase):
    def test_the_real_patch_passes(self) -> None:
        self.assertEqual(cp.check(ROOT), [])
        self.assertEqual(cp.main(["--root", str(ROOT)]), 0)

    def test_the_tone_is_440_hz_at_minus_70_dbfs_into_both_outputs(self) -> None:
        patcher = json.loads(TEXT)["patcher"]
        self.assertEqual(box(patcher, "obj-tone")["text"], "cycle~ 440")
        self.assertEqual(box(patcher, "obj-gain")["text"], "*~ 0.000316")
        self.assertEqual(cp.gain_text(-70.0), "0.000316")
        self.assertAlmostEqual(20 * math.log10(0.000316), -70.0, delta=cp.TOLERANCE_DB)
        self.assertEqual(cp.lufs.feeds(patcher, "obj-plugout", 0), [["obj-gain", 0]])
        self.assertEqual(cp.lufs.feeds(patcher, "obj-plugout", 1), [["obj-gain", 0]])
        self.assertEqual(cp.lufs.feeds(patcher, "obj-gain", 0), [["obj-tone", 0]])
        self.assertEqual(cp.LABEL, "440 Hz -70 dBFS")

    def test_a_gain_of_another_level_is_named(self) -> None:
        for text, level in (("*~ 0.001", "-60"), ("*~ 1.", "0"), ("*~ 0.000315", "-70.03")):

            def gain(p: dict, text: str = text) -> None:
                box(p, "obj-gain")["text"] = text

            found = errors(edited(gain))
            self.assertIn(
                f"p: the tone's gain ['{text.split()[1]}'] is not -70 dBFS (±0.01 dB)",
                found,
                level,
            )
            self.assertTrue(any("obj-gain must be '*~ 0.000316'" in e for e in found), found)

        def nothing(p: dict) -> None:
            box(p, "obj-gain")["text"] = "*~ x"

        self.assertIn(
            "p: the tone's gain ['x'] is not -70 dBFS (±0.01 dB)", errors(edited(nothing))
        )

        def zero(p: dict) -> None:
            box(p, "obj-gain")["text"] = "*~ 0"

        self.assertIn("p: the tone's gain ['0'] is not -70 dBFS (±0.01 dB)", errors(edited(zero)))

    def test_another_pitch_is_named(self) -> None:
        def pitch(p: dict) -> None:
            box(p, "obj-tone")["text"] = "cycle~ 1000"

        found = errors(edited(pitch))
        self.assertIn("p: obj-tone must be 'cycle~ 440', has ['cycle~', '1000']", found)

    def test_the_input_never_reaches_the_output(self) -> None:
        # No plugin~ at all: the track's input is ignored.
        def through(p: dict) -> None:
            add_box(p, "plugin~", "obj-plugin")
            add_line(p, ["obj-plugin", 0], ["obj-plugout", 0])

        found = errors(edited(through))
        self.assertIn(
            "p: obj-plugin ('plugin~') has no place in the Pilot device "
            "(no input, clock, LOM or network object: only the tone into plugout~)",
            found,
        )
        self.assertIn("p: boxes the device does not hold: ['obj-plugin']", found)
        self.assertIn("p: the line obj-plugin:0 -> obj-plugout:0 has no place in the device", found)

    def test_no_clock_lom_or_network_box(self) -> None:
        for text in (
            "metro 1000",
            "qmetro 10",
            "deferlow",
            "delay 5",
            "transport",
            "live.thisdevice",
            "live.path",
            "live.object",
            "live.observer",
            "udpsend 127.0.0.1 39110",
            "udpreceive 39999",
            "jit.net.send",
            "maxurl",
        ):

            def add(p: dict, text: str = text) -> None:
                add_box(p, text)

            found = errors(edited(add))
            self.assertIn(
                f"p: obj-x ('{text}') has no place in the Pilot device "
                "(no input, clock, LOM or network object: only the tone into plugout~)",
                found,
            )

    def test_any_other_box_or_line_is_named(self) -> None:
        def extra(p: dict) -> None:
            add_box(p, "*~ 2")
            add_line(p, ["obj-tone", 0], ["obj-x", 0])

        found = errors(edited(extra))
        self.assertIn("p: boxes the device does not hold: ['obj-x']", found)
        self.assertIn("p: the line obj-tone:0 -> obj-x:0 has no place in the device", found)

        def straight(p: dict) -> None:
            add_line(p, ["obj-tone", 0], ["obj-plugout", 1])

        self.assertEqual(
            errors(edited(straight)),
            ["p: the line obj-tone:0 -> obj-plugout:1 has no place in the device"],
        )

    def test_a_missing_line_or_box_is_named(self) -> None:
        def one_side(p: dict) -> None:
            p["lines"] = [
                ln for ln in p["lines"] if ln["patchline"]["destination"] != ["obj-plugout", 1]
            ]

        self.assertEqual(
            errors(edited(one_side)), ["p: the line obj-gain:0 -> obj-plugout:1 is missing"]
        )

        def no_tone(p: dict) -> None:
            p["boxes"] = [b for b in p["boxes"] if b["box"]["id"] != "obj-tone"]
            p["lines"] = [ln for ln in p["lines"] if ln["patchline"]["source"] != ["obj-tone", 0]]

        found = errors(edited(no_tone))
        self.assertIn("p: obj-tone must be 'cycle~ 440', has []", found)
        self.assertIn("p: the line obj-tone:0 -> obj-gain:0 is missing", found)

        def message(p: dict) -> None:
            box(p, "obj-tone")["maxclass"] = "message"

        self.assertIn(
            "p: obj-tone must be 'cycle~ 440', has ['cycle~', '440']", errors(edited(message))
        )

    def test_a_box_that_reuses_an_id_is_named(self) -> None:
        # The review's mutations: a box ahead of the real one under its id.
        for box_id, text, maxclass in (
            ("obj-tone", "noise~", "newobj"),
            ("obj-gain", "*~ 1.", "newobj"),
            ("obj-title", "FohMixer Pilot", "comment"),
        ):

            def twin(p: dict, box_id: str = box_id, text: str = text, cls: str = maxclass) -> None:
                add_box(p, text, box_id, cls)
                p["boxes"].insert(0, p["boxes"].pop())

            self.assertIn(
                f"p: boxes share an id (each id names one box): ['{box_id}']",
                errors(edited(twin)),
            )

    def test_a_disabled_or_hidden_line_is_named(self) -> None:
        for key in ("disabled", "hidden"):

            def mark(p: dict, key: str = key) -> None:
                p["lines"][1]["patchline"][key] = 1

            self.assertEqual(
                errors(edited(mark)),
                [
                    f"p: a line with more than its two ends (['{key}']): "
                    "['obj-gain', 0] -> ['obj-plugout', 0]"
                ],
            )

    def test_a_line_that_is_no_patchline_is_named(self) -> None:
        def broken(p: dict) -> None:
            p["lines"].append({"line": 1})

        self.assertIn("p: a line that is no patchline: {'line': 1}", errors(edited(broken)))

    def test_the_version_must_match(self) -> None:
        found = errors(TEXT, version="9.9.9")
        self.assertEqual(
            found, [f"p: its face shows ['v{VERSION}'], expected ['v9.9.9'] (version.txt)"]
        )

    def test_the_face_holds_its_comments_alone(self) -> None:
        def renamed(p: dict) -> None:
            box(p, "obj-label")["text"] = "440 Hz"

        self.assertEqual(
            errors(edited(renamed)),
            ["p: the comment obj-label must read '440 Hz -70 dBFS', has '440 Hz'"],
        )

        def more(p: dict) -> None:
            add_box(p, "hello", "obj-note", "comment")

        self.assertIn(
            "p: the face's comments must be ['obj-label', 'obj-title', 'obj-version'], "
            "has ['obj-label', 'obj-note', 'obj-title', 'obj-version']",
            errors(edited(more)),
        )

    def test_a_parameter_or_a_parameters_table_is_refused(self) -> None:
        def parameter(p: dict) -> None:
            box(p, "obj-gain")["parameter_enable"] = 1

        self.assertIn("p: obj-gain is a parameter (the device has none)", errors(edited(parameter)))

        def dial(p: dict) -> None:
            add_box(p, "", "obj-dial", "live.dial")

        found = errors(edited(dial))
        self.assertIn("p: obj-dial is a parameter (the device has none)", found)
        self.assertIn("p: boxes the device does not hold: ['obj-dial']", found)

        def table(p: dict) -> None:
            p["parameters"] = {}

        self.assertIn("p: a parameters table (the device has no parameters)", errors(edited(table)))

    def test_a_line_past_its_ports_and_an_absolute_path_are_named(self) -> None:
        def past(p: dict) -> None:
            add_line(p, ["obj-gain", 1], ["obj-plugout", 0])

        self.assertTrue(any("past their ports" in e for e in errors(edited(past))))
        found = errors(TEXT.replace('"FohMixer Pilot"', '"C:\\\\x\\\\FohMixer Pilot"'))
        self.assertTrue(any("absolute file path" in e for e in found), found)

    def test_text_that_is_no_patcher_is_named(self) -> None:
        self.assertTrue(errors("not json")[0].startswith("p is not a Max patcher"))

    def test_a_broken_patch_on_disk_fails_main(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / cp.FOLDER
            folder.mkdir(parents=True)
            (Path(tmp) / cp.VERSION_TXT).write_text(VERSION + "\n", encoding="utf-8")
            (Path(tmp) / cp.MAXPAT).write_text(TEXT.replace("cycle~ 440", "cycle~ 441"), "utf-8")
            self.assertEqual(cp.main(["--root", tmp]), 1)


if __name__ == "__main__":
    unittest.main()
