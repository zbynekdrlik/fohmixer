"""SimLive's stand-in for dfb's module (#364): the host's ``dfbdev`` line."""

import unittest

import _simpath  # noqa: F401  (puts sim/ on sys.path)
import host
import site_builder


class _Inline:
    """Stands in for the host's main thread: runs a call at once."""

    def call(self, fn):
        return fn()


class DfbdevTest(unittest.TestCase):
    def setUp(self):
        self.song = site_builder.build_from_spec(
            {"name": "Site", "tracks": [{"name": "Vox 1"}, {"name": "Vox 2"}]}
        )
        self.held = {}

    def line(self, text):
        return host.control(_Inline(), self.song, text, self.held)

    def devices(self, index=1):
        return [d.name for d in self.song.tracks[index].devices]

    def test_a_module_comes_with_a_gate_that_is_on_and_goes_with_it(self):
        self.assertEqual(self.line("dfbdev 1 add 0 6"), "DFBDEV 1")
        self.assertEqual((self.devices(), self.devices(0)), (["dfb", "Gate"], []))
        module, gate = self.song.tracks[1].devices
        said = {p.name: p.value for p in module.parameters}
        want = {"Device On": 1.0, "Amount": 0.0, "Microphone": 0.375, "Muted": 0.0}
        self.assertEqual(said, want)
        number = module.parameters[2]
        self.assertEqual(number.str_for_value(number.value), "6")
        self.assertEqual([(p.name, p.value) for p in gate.parameters], [("Device On", 1.0)])
        self.assertEqual(gate.class_name, "Gate")
        self.assertEqual(self.line("dfbdev 1 remove"), "DFBDEV 0")
        self.assertEqual(self.devices(), [])

    def test_a_bad_line_or_track_changes_nothing(self):
        for text in [
            "dfbdev 9 add 0 1",
            "dfbdev 1 add 2 1",
            "dfbdev 1 add x 1",
            "dfbdev 1 add 1",
            "dfbdev 1 add 1 x",
            "dfbdev 1 remove now",
            "dfbdev x remove",
            "dfbdev 1",
            "dfbdev",
        ]:
            self.assertEqual(self.line(text), "DFBDEV -1", text)
        self.assertEqual(self.devices(), [])


if __name__ == "__main__":
    unittest.main()
