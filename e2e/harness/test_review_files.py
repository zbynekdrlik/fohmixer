"""The recordings of the review's tests (#320, ``review_files.py``): the
folder as the hub's own files stand in it. Whether the hub reads them is
``review.spec.ts``'s."""

import datetime
import json
import os
import struct
import sys
import tempfile
import tomllib
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import review_files  # noqa: E402

SATURDAY = datetime.date(2026, 12, 26)


def read_lines(path):
    with open(path, encoding="utf-8") as f:
        return [json.loads(line) for line in f]


class ReviewFiles(unittest.TestCase):
    def test_the_service_is_a_sunday_that_is_over(self):
        for ago in range(7):
            today = SATURDAY - datetime.timedelta(days=ago)
            sunday, friday = review_files.days(today)
            self.assertEqual((sunday.weekday(), friday.weekday()), (6, 4))
            self.assertTrue(1 <= (today - sunday).days <= 7, today)

    def test_the_table_records_a_track_of_its_way(self):
        review = tomllib.loads(review_files.config("/data"))["review"]
        self.assertEqual(review["folder"], "/data/review")
        self.assertIn({"instance": review["instance"], "track": review["track"]}, review["path"])
        head, _ = review_files.river(0)
        self.assertEqual(head["path"][head["tap"]]["track"], review["track"])
        self.assertIn(review["backing"], [label for label, _ in review_files.STRIPS])
        self.assertNotIn("hall", review)

    def test_a_sound_is_a_page_a_second(self):
        sound = review_files.ogg(3)
        pages = sound.split(b"OggS")[1:]
        self.assertEqual(len(pages), 5, "two headers and three seconds")
        heads = [struct.unpack("<BBqII", page[:18]) for page in pages]
        self.assertEqual([kind for _, kind, *_ in heads], [2, 0, 0, 0, 4])
        self.assertEqual([number for *_, number in heads], [0, 1, 2, 3, 4])
        self.assertEqual([granule for _, _, granule, *_ in heads], [0, 0, 48_000, 96_000, 144_000])
        # RFC 3533's sum: over a page with its own sum in it, it is 0 only
        # when the four bytes are taken as 0, so it is made again here.
        page = bytearray(b"OggS" + pages[2])
        told = struct.unpack("<I", page[22:26])[0]
        page[22:26] = bytes(4)
        crc = 0
        for byte in page:
            crc ^= byte << 24
            for _ in range(8):
                crc = ((crc << 1) ^ (0x04C11DB7 if crc & 0x80000000 else 0)) & 0xFFFFFFFF
        self.assertEqual(told, crc)

    def test_the_index_names_what_is_there_and_clear_takes_only_that(self):
        with tempfile.TemporaryDirectory() as data:
            told = review_files.write(data, SATURDAY)
            self.assertEqual(told, {"days": ["2026-12-20", "2026-12-18"]})
            folder = os.path.join(data, "review")
            index = read_lines(os.path.join(folder, "recordings.jsonl"))
            self.assertEqual(len(index), len(review_files.SUNDAY) + len(review_files.FRIDAY))
            for recording in index:
                sound = os.path.join(folder, recording["file"] + ".opus")
                self.assertEqual(os.path.getsize(sound), recording["bytes"])
                head, *lines = read_lines(os.path.join(folder, recording["file"] + ".jsonl"))
                self.assertEqual(head["started_ms"], recording["started_ms"])
                self.assertEqual(head["song"], recording["song"])
                times = [line["t"] for line in lines]
                self.assertEqual(times, sorted(times))
                self.assertEqual(times[-1], recording["len_ms"])
            own = os.path.join(data, "lufs", "lufs-2026-12-26.jsonl")
            with open(own, "w", encoding="utf-8") as f:
                f.write("the hub's\n")
            review_files.clear(data, SATURDAY)
            self.assertFalse(os.path.exists(folder))
            self.assertEqual(os.listdir(os.path.join(data, "lufs")), [os.path.basename(own)])
            self.assertEqual(os.listdir(os.path.join(data, "trim")), [])

    def test_the_backing_tracks_are_louder_in_one_song_before_their_fader(self):
        sunday = review_files.service_day(SATURDAY)
        starts = review_files._ms(sunday, review_files.RIVER) // 1000
        point = review_files.target("BACKING")
        before = {}
        for line in review_files._lufs(sunday):
            spoken = next(p for p in line["p"] if p["t"] == point)
            readings, faders = (
                struct.unpack("<60h", review_files.base64.b64decode(spoken[key])) for key in "vf"
            )
            for second, (reading, fader) in enumerate(zip(readings, faders, strict=True)):
                before[line["m"] // 1000 + second] = (reading - fader, fader)
        self.assertEqual(before[starts - 1], (-180, 0))
        self.assertEqual(before[starts], (-160, 0))
        self.assertEqual(before[starts + 216], (-160, 30))
        self.assertEqual(before[starts + 217], (-180, 0))


if __name__ == "__main__":
    unittest.main()
