"""SimLive's Session slots (#299): a fired empty slot of an armed track
records, a stop of the transport ends the recording and leaves the clip to
play at the next start, a stop of the track's clips leaves nothing to play,
and a take's start is the song time minus its ``playing_position``. Names
are invented (public repository)."""

import os
import struct
import tempfile
import unittest

import _simpath  # noqa: F401
import host
import Live
import site_builder

NO_Q = Live.Song.Quantization.q_no_q


def _site(**extra):
    spec = {
        "name": "Takes Site",
        "scenes": 4,
        "current_song_time": 10.0,
        "tracks": [
            {"name": "Vox 1", "input": {"type": "Ext. In", "channel": "3"}},
            {"name": "Vox 1 REC take", "arm": True, "clip_slots": [{"slot": 1, "name": "old"}]},
            {"name": "Vox 2 REC take", "arm": True},
        ],
    }
    spec.update(extra)
    return site_builder.build_from_spec(spec)


def _take(song, track=1, slot=0):
    return song.tracks[track].clip_slots[slot].clip


class SessionTest(unittest.TestCase):
    def setUp(self):
        self.song = _site()
        self.helper = self.song.tracks[1]

    def _record(self):
        self.song.start_playing()
        self.helper.clip_slots[0].fire(launch_quantization=NO_Q, force_legato=False)

    def test_the_fixture_gives_slots_an_arm_and_an_input_channel(self):
        self.assertEqual(len(self.helper.clip_slots), 4)
        self.assertEqual([s.has_clip for s in self.helper.clip_slots], [False, True, False, False])
        self.assertTrue(self.helper.arm)
        self.assertEqual(self.song.tracks[0].input_routing_channel.display_name, "3")
        self.assertEqual(len(self.song.master_track.clip_slots), 0)
        self.assertEqual(self.helper.playing_slot_index, -2)

    def test_a_fired_empty_slot_of_an_armed_track_records_at_once_without_quantization(self):
        self._record()
        clip = _take(self.song)
        self.assertTrue(clip.is_recording and clip.is_playing)
        self.assertTrue(self.song.back_to_arranger, "the track left the arrangement")
        self.assertEqual(self.helper.playing_slot_index, 0)
        self.song._sim_play(1.25)
        self.assertEqual(clip.playing_position, 1.25)
        self.assertEqual(self.song.current_song_time - clip.playing_position, 10.0)
        self.assertFalse(self.song.record_mode)

    def test_a_jump_of_the_song_leaves_the_takes_own_position(self):
        self._record()
        self.song._sim_play(1.0)
        self.song.current_song_time = 200.0
        self.song._sim_play(1.0)
        self.assertEqual(_take(self.song).playing_position, 2.0)

    def test_the_sets_own_quantization_holds_a_fire_that_names_none(self):
        self.song.start_playing()
        self.assertEqual(self.song.clip_trigger_quantization, Live.Song.Quantization.q_bar)
        slot = self.helper.clip_slots[0]
        slot.fire()
        self.assertTrue(slot.is_triggered)
        self.assertEqual(self.helper.fired_slot_index, 0)
        self.assertFalse(slot.has_clip)
        self.song._sim_play(2.5)
        self.assertTrue(slot.is_recording)
        self.assertEqual(self.helper.fired_slot_index, -1)
        self.assertEqual(slot.clip.playing_position, 0.5, "it began on the bar, 12.0")

    def test_a_fire_of_the_next_slot_ends_the_first_take(self):
        self._record()
        self.helper.clip_slots[2].fire(launch_quantization=NO_Q)
        self.assertFalse(_take(self.song).is_recording or _take(self.song).is_playing)
        self.assertTrue(self.helper.clip_slots[2].is_recording)
        self.assertEqual(self.helper.playing_slot_index, 2)

    def test_a_fire_of_the_recording_slot_ends_the_take_and_plays_it(self):
        self._record()
        self.helper.clip_slots[0].fire(launch_quantization=NO_Q)
        clip = _take(self.song)
        self.assertFalse(clip.is_recording)
        self.assertTrue(clip.is_playing)

    def test_a_take_left_at_a_stop_plays_back_at_the_next_start(self):
        self._record()
        self.song._sim_play(3.0)
        self.song.stop_playing()
        clip = _take(self.song)
        self.assertFalse(clip.is_recording or clip.is_playing)
        self.assertEqual(self.helper.playing_slot_index, 0)
        self.song.start_playing()
        self.assertTrue(clip.is_playing)
        self.assertFalse(clip.is_recording)

    def test_a_stop_of_the_tracks_clips_leaves_nothing_to_play(self):
        self._record()
        self.song.stop_playing()
        self.helper.stop_all_clips(False)
        self.assertEqual(self.helper.playing_slot_index, -2)
        self.song.start_playing()
        self.assertFalse(_take(self.song).is_playing)

    def test_a_quantized_stop_waits_an_unquantized_one_does_not(self):
        self._record()
        self.helper.stop_all_clips()
        self.assertTrue(_take(self.song).is_recording)
        self.assertEqual(self.helper.fired_slot_index, -2)
        self.song._sim_play(2.0)
        self.assertFalse(_take(self.song).is_recording)
        self.helper.clip_slots[2].fire(launch_quantization=NO_Q)
        self.helper.stop_all_clips(False)
        self.assertFalse(_take(self.song, slot=2).is_recording)

    def test_back_to_arrangement_ends_every_take(self):
        self._record()
        self.song.back_to_arranger = False
        self.assertFalse(_take(self.song).is_recording or _take(self.song).is_playing)
        self.assertEqual(self.helper.playing_slot_index, -2)

    def test_a_fire_while_live_stands_starts_the_transport(self):
        self.helper.clip_slots[0].fire(launch_quantization=NO_Q)
        self.assertTrue(self.song.is_playing)
        self.assertTrue(_take(self.song).is_recording)

    def test_an_empty_slot_of_an_unarmed_track_records_nothing(self):
        self.song.start_playing()
        slot = self.song.tracks[0].clip_slots[0]
        slot.fire(launch_quantization=NO_Q)
        self.assertFalse(slot.has_clip)

    def test_a_filled_slot_plays_its_clip(self):
        self.song.start_playing()
        self.helper.clip_slots[1].fire(launch_quantization=NO_Q)
        clip = _take(self.song, slot=1)
        self.assertTrue(clip.is_playing)
        self.assertFalse(clip.is_recording)

    def test_a_refused_quantization_is_lives_type_error(self):
        with self.assertRaises(TypeError):
            self.helper.clip_slots[0].fire(launch_quantization="none")

    def test_a_deleted_clip_frees_its_slot(self):
        slot = self.helper.clip_slots[1]
        slot.delete_clip()
        self.assertFalse(slot.has_clip)
        with self.assertRaises(RuntimeError):
            slot.delete_clip()

    def _recorded(self, beats):
        """A take of ``beats``, ended by the next slot's fire."""
        self._record()
        self.song._sim_play(beats)
        self.song.stop_playing()
        self.helper.stop_all_clips(False)
        return _take(self.song)

    def test_a_recorded_take_loops_its_whole_beats(self):
        clip = self._recorded(4.5)
        self.assertTrue(clip.looping)
        self.assertEqual((clip.start_marker, clip.end_marker, clip.loop_end), (0.0, 4.5, 4.0))
        clip.looping = False
        self.assertEqual(clip.loop_end, 4.5)
        clip.end_marker = 3.5
        self.assertEqual(clip.loop_end, 4.5, "the end marker is not the clip's end")
        clip.loop_end = 3.0
        self.assertEqual((clip.loop_end, clip.end_marker), (3.0, 3.5))
        with self.assertRaises(RuntimeError):
            clip.loop_end = 0.0

    def test_a_looped_takes_copy_is_cut_to_its_loop(self):
        clip = self._recorded(4.5)
        vocal = self.song.tracks[0]
        vocal.duplicate_clip_to_arrangement(clip, 100.25)
        clip.looping = False
        copy = vocal.duplicate_clip_to_arrangement(clip, 200.25)
        spans = [(c.start_time, c.end_time) for c in vocal.arrangement_clips]
        self.assertEqual(spans, [(100.25, 104.25), (200.25, 204.75)])
        self.assertEqual(copy.file_path, clip.file_path)
        self.assertTrue(copy.is_audio_clip)
        self.assertTrue(self.helper.clip_slots[0].has_clip, "a copy leaves the slot")

    def test_a_copy_overwrites_what_lies_in_its_range(self):
        clip = self._recorded(4.0)
        vocal = self.song.tracks[0]
        for name, start, end in (("a", 0, 11), ("b", 11, 12), ("c", 13, 20), ("d", 50, 60)):
            vocal._sim_lay(Live.Clip.Clip(name, start, end))
        vocal.duplicate_clip_to_arrangement(clip, 10.0)
        vocal.duplicate_clip_to_arrangement(clip, 52.0)
        spans = [(c.start_time, c.end_time) for c in vocal.arrangement_clips]
        self.assertEqual(spans, [(0, 10), (10, 14), (14, 20), (50, 52), (52, 56), (56, 60)])

    def test_the_sets_file_is_the_sites(self):
        self.assertEqual(self.song.file_path, "", "never saved")
        song = site_builder.build_from_spec({"name": "Site", "file_path": "/sets/Site.als"})
        self.assertEqual(song.file_path, "/sets/Site.als")

    def test_only_a_clip_is_copied(self):
        with self.assertRaises(TypeError):
            self.song.tracks[0].duplicate_clip_to_arrangement(None, 1.0)

    def test_the_song_clock_moves_the_takes_too(self):
        now = [0.0]
        clock = host.SongClock(self.song, 30, clock=lambda: now[0])
        self._record()
        now[0] = 1.0
        clock._tick()
        self.assertEqual(self.song.current_song_time, 12.0)
        self.assertEqual(_take(self.song).playing_position, 2.0)

    def test_the_host_presses_play_and_stop(self):
        class Now:
            def call(self, act):
                return act()

        self.assertEqual(host.control(Now(), self.song, "song play", {}), "SONG 1")
        self.assertTrue(self.song.is_playing)
        self.assertEqual(host.control(Now(), self.song, "song stop", {}), "SONG 0")
        self.assertFalse(self.song.is_playing)


def _wav(path, seconds, chunks=b"", rate=48_000, frame=8):
    """A silent 32-bit float stereo file; ``chunks`` stand before its sound."""
    size = int(seconds * rate) * frame
    head = struct.pack("<4sIHHIIHH", b"fmt ", 16, 3, 2, rate, rate * frame, frame, 32)
    body = b"WAVE" + head + chunks + struct.pack("<4sI", b"data", size) + bytes(size)
    with open(path, "wb") as file:
        file.write(struct.pack("<4sI", b"RIFF", len(body)) + body)


class AudioClipTest(unittest.TestCase):
    """A sound file in a slot (#344), as measured on the real Live."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.path = os.path.join(folder.name, "hall.wav")
        self.song = _site()
        self.track = self.song.tracks[0]
        self.slot = self.track.clip_slots[0]

    def _clip(self, seconds=3.0):
        _wav(self.path, seconds)
        self.slot.create_audio_clip(self.path)
        return self.slot.clip

    def _fire(self):
        self.slot.fire(launch_quantization=NO_Q, force_legato=False)

    def test_the_clip_is_the_files_in_seconds_and_does_not_loop(self):
        heard = []
        self.slot.add_has_clip_listener(lambda: heard.append(self.slot.has_clip))
        clip = self._clip(2.5)
        self.assertEqual((clip.warping, clip.looping), (False, False))
        self.assertEqual((clip.loop_start, clip.loop_end), (0.0, 2.5))
        self.assertEqual((clip.name, clip.file_path), ("hall", self.path))
        self.assertTrue(clip.is_audio_clip)
        self.assertFalse(clip.is_playing)
        self.assertEqual(heard, [True])
        self.assertTrue(os.path.exists(f"{self.path}.asd"), "Live's analysis lies beside it")

    def test_its_place_runs_in_seconds_whatever_the_tempo(self):
        clip = self._clip()
        self.song.tempo = 90.0
        self._fire()
        self.assertTrue(self.song.is_playing, "the fire starts the transport")
        self.song._sim_play(1.5)
        self.assertEqual(clip.playing_position, 1.0)

    def test_a_loop_start_and_a_fire_are_a_jump(self):
        clip = self._clip()
        self._fire()
        self.song._sim_play(1.0)
        clip.loop_start = 2.0
        self.assertEqual(clip.playing_position, 0.5, "not before the fire")
        self._fire()
        self.assertEqual(clip.playing_position, 2.0)
        self.assertTrue(clip.is_playing)
        for bad in (-0.1, 3.0):
            with self.assertRaises(RuntimeError):
                clip.loop_start = bad

    def test_it_stops_at_the_files_end_and_the_transport_runs_on(self):
        clip = self._clip(1.0)
        self._fire()
        self.song._sim_play(1.0)
        self.assertTrue(clip.is_playing)
        self.song._sim_play(5.0)
        self.assertFalse(clip.is_playing)
        self.assertEqual(clip.playing_position, 1.0)
        self.assertEqual(self.track.playing_slot_index, -2)
        self.assertTrue(self.song.is_playing)

    def test_other_chunks_in_the_file_are_passed_over(self):
        _wav(self.path, 1.0, chunks=struct.pack("<4sII", b"fact", 4, 48_000))
        self.slot.create_audio_clip(self.path)
        self.assertEqual(self.slot.clip.loop_end, 1.0)

    def test_a_slot_with_a_clip_and_a_path_live_cannot_read_are_refused(self):
        self._clip()
        with self.assertRaises(RuntimeError):
            self.slot.create_audio_clip(self.path)
        slot = self.track.clip_slots[1]
        text = os.path.join(os.path.dirname(self.path), "text.wav")
        with open(text, "w", encoding="utf-8") as file:
            file.write("no sound")
        for path in ("hall.wav", self.path + "x", text):
            with self.assertRaises(RuntimeError):
                slot.create_audio_clip(path)
        with self.assertRaises(TypeError):
            slot.create_audio_clip(None)
        self.assertFalse(slot.has_clip)


if __name__ == "__main__":
    unittest.main()
