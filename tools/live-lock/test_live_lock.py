"""The lock's client against a server that speaks its contract (#346)."""

import contextlib
import io
import unittest

import live_lock
from live_lock import Held, NotOurs
from locks_server import NOW, Locks, serving

WHO = "band/mixer"


def held(locks, ids=("band-live",), say=lambda _line: None, minutes=5):
    return Held(locks.url, WHO, list(ids), "a song", minutes, say=say)


class Block(unittest.TestCase):
    def test_it_is_ours_in_the_block_and_free_after_it(self):
        with serving() as locks:
            with held(locks) as ours:
                ours.check()
                self.assertEqual(locks.lock("band-live")["holder"]["who"], WHO)
                self.assertEqual(locks.lock("master-live")["state"], "free")
            self.assertEqual(locks.lock("band-live")["state"], "free")

    def test_a_failure_inside_gives_it_back_and_stays_the_failure(self):
        with serving() as locks:
            with self.assertRaisesRegex(RuntimeError, "Live"), held(locks):
                raise RuntimeError("Live is gone")
            self.assertEqual(locks.program, {})

    def test_a_person_has_it_nothing_begins(self):
        with serving() as locks:
            locks.press("master-live")
            begun = False
            with (
                self.assertRaisesRegex(NotOurs, "held by sound engineer"),
                held(locks, ("band-live", "master-live")),
            ):
                begun = True
            self.assertFalse(begun)
            self.assertEqual(locks.program, {}, "all or none")

    def test_a_person_takes_it_in_the_middle(self):
        with serving() as locks:
            with held(locks) as ours:
                locks.press("band-live")
                with self.assertRaisesRegex(NotOurs, "person, sound engineer .*no end"):
                    ours.check()
            self.assertEqual(locks.program, {}, "given back all the same")

    def test_another_run_of_ours_is_not_this_one(self):
        with serving() as locks, held(locks, minutes=5) as ours:
            locks.program.clear()
            with self.assertRaisesRegex(NotOurs, "free"):
                ours.check()
            with held(locks, minutes=6), self.assertRaisesRegex(NotOurs, WHO):
                ours.check()

    def test_no_plain_answer_is_never_a_yes(self):
        answers = [
            (500, b'{"error": "it does not know yet"}'),
            (200, b"<html>"),
            (200, b'{"locks": [1]}'),
            (200, b"[]"),
            (200, b"{}"),
        ]
        for answer in answers:
            with self.subTest(answer), serving() as locks:
                said = []
                with held(locks, say=said.append) as ours:
                    locks.answer = answer
                    with self.assertRaises(NotOurs):
                        ours.check()
                self.assertIn("ends by itself", said[-1])
                with self.assertRaises(NotOurs), held(locks):
                    self.fail("it began")

    def test_nobody_there(self):
        with serving() as locks:
            url = locks.url
        with self.assertRaisesRegex(NotOurs, "does not answer"):
            live_lock.states(url)

    def test_a_lock_the_place_does_not_have(self):
        with serving(Locks(ids=())) as locks:
            with self.assertRaisesRegex(NotOurs, "no lock 'band-live'"):
                live_lock.check(locks.url, WHO, ["band-live"], NOW)


class Config(unittest.TestCase):
    SETS = [{"instance": "band", "id": "band-live"}, {"instance": "master", "id": "master-live"}]

    def test_the_lock_of_an_instance(self):
        lock = {"url": "https://rig.example.org/api/locks/", "who": WHO, "sets": self.SETS}
        told = live_lock.of_config({"lock": lock}, "master")
        self.assertEqual(told, ("https://rig.example.org/api/locks", WHO, ["master-live"]))

    def test_a_config_that_names_none_is_refused(self):
        lock = {"url": "https://rig.example.org/api/locks", "who": WHO, "sets": self.SETS}
        without = {k: v for k, v in lock.items() if k != "who"}
        cases = [
            ({}, "no \\[lock\\]"),
            ({"lock": without}, "does not read"),
            ({"lock": lock}, "'x'"),
        ]
        for config, why in cases:
            with self.subTest(why), self.assertRaisesRegex(NotOurs, why):
                live_lock.of_config(config, "x")


class Command(unittest.TestCase):
    def run_it(self, locks, *args):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = live_lock.main(["--url", locks.url, *args])
        return code, out.getvalue().strip(), err.getvalue().strip()

    def test_a_session_takes_looks_and_gives_back(self):
        both = ("--who", WHO, "--locks", "band-live,master-live")
        with serving() as locks:
            code, out, _ = self.run_it(locks, "take", *both, "--reason", "a", "--minutes", "2")
            lease = next(iter(locks.program))
            self.assertEqual((code, out), (0, f'{{"lease": "{lease}", "until": {NOW + 120}}}'))
            check = ("check", *both, "--until", str(NOW + 120))
            self.assertEqual(self.run_it(locks, *check), (0, "ours", ""))
            self.assertIn(f"program, {WHO} (a), to ", self.run_it(locks, "state")[1])
            self.assertEqual(self.run_it(locks, "give", "--lease", lease)[1], "given back")
            self.assertEqual(self.run_it(locks, "give", "--lease", lease)[1], "it was over already")
            self.assertEqual(self.run_it(locks, "state")[1], "band live: free\nmaster live: free")
            code, out, err = self.run_it(locks, *check)
            self.assertEqual((code, out), (1, ""))
            self.assertIn("band live: free", err)


if __name__ == "__main__":
    unittest.main()
