"""The E2E harness against real ``sim/host.py`` processes (no hub: its binary is
built only in the e2e job, where the Playwright suite drives the harness)."""

import base64
import calendar
import contextlib
import datetime
import io
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
import unittest
import urllib.error
import urllib.request
from http.server import ThreadingHTTPServer

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import harness  # noqa: E402
import review_files  # noqa: E402
import test_fake_iem  # noqa: E402
import timeline_read  # noqa: E402  (on sys.path through the harness)

LAYOUT = os.path.join(harness.REPO, "tools", "import-tosc", "fixtures", "expected-layout.json")
# A synthetic window of the event log: 2026-10-03 16:20:00 UTC on the hub's clock.
BASE = calendar.timegm((2026, 10, 3, 16, 20, 0)) * 1000
VOX = "band|live_set tracks[name=Vox 1] mixer_device volume|value"


def write_window(data):
    """One write of Vox 1 through the hub into ``data``'s event log: its
    ``set``, ``batch`` and ``applied`` records."""
    logs = os.path.join(data, "logs")
    os.makedirs(logs, exist_ok=True)
    item = {"key": VOX, "client": 3, "seq": 1}
    sent = dict(item, value=0.7)
    records = [
        dict(sent, ev="set", ts=BASE + 1003, instance="band", t=BASE + 1000.0, offset_ms=0.0),
        {"ev": "batch", "ts": BASE + 1004, "instance": "band", "batch": 1, "sent": [sent]},
        dict(ev="applied", ts=BASE + 1016, instance="band", batch=1, rtt_ms=12.0, sent=[item]),
    ]
    with open(os.path.join(logs, "events-2026-10-03.jsonl"), "w", encoding="utf-8") as f:
        f.write("".join(json.dumps(r) + "\n" for r in records))
    return logs


def quietly(call, *args):
    """``call(*args)`` with the harness's own log line kept out of the test output."""
    with contextlib.redirect_stdout(io.StringIO()):
        return call(*args)


class ForensicsTimeline(unittest.TestCase):
    """The ``/forensics/timeline`` route's function, no host needed."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="fohmixer-harness-forensics-")
        self.addCleanup(folder.cleanup)
        self.data = folder.name

    def test_the_tool_renders_the_window_of_the_data_folders_log(self):
        write_window(self.data)
        body = {"from_ms": BASE, "to_ms": BASE + 5000}
        answer = quietly(harness.forensics_timeline, self.data, body)
        self.assertEqual((answer["exit"], answer["stderr"]), (0, ""))
        summary = dict(line.split("=", 1) for line in answer["stdout"].splitlines())
        self.assertEqual((summary["records"], summary["confirmation_n"]), ("3", "1"))
        self.assertEqual(summary["worst_confirmation_ms"], "16.0", "applied 16 ms after the send")
        self.assertNotIn("Vox 1", answer["stdout"])
        self.assertIn('class="control"', answer["html"])
        self.assertIn("Vox 1", answer["html"])
        filtered = quietly(harness.forensics_timeline, self.data, dict(body, key="Hand2"))
        self.assertEqual(filtered["exit"], 0)
        self.assertNotIn('class="control"', filtered["html"], "--key Hand2 leaves no lane")
        self.assertIn("confirmation_n=0\n", filtered["stdout"])

    def test_a_refusal_of_the_tool_comes_back_without_a_report(self):
        answer = quietly(harness.forensics_timeline, self.data, {"from_ms": BASE, "to_ms": BASE})
        self.assertEqual((answer["exit"], answer["html"], answer["stdout"]), (1, None, ""))
        self.assertTrue(answer["stderr"].startswith("timeline: --to"), answer["stderr"])

    def test_a_bad_body_is_refused(self):
        for bad in (
            {},
            {"from_ms": BASE},
            {"from_ms": str(BASE), "to_ms": BASE + 1},
            {"from_ms": BASE, "to_ms": True},
            {"from_ms": BASE, "to_ms": float("nan")},
            {"from_ms": BASE, "to_ms": float("inf")},
            {"from_ms": BASE, "to_ms": BASE + 1, "key": 3},
            [BASE, BASE + 1],
        ):
            with self.assertRaises(harness.BadRequest, msg=repr(bad)):
                harness.forensics_timeline(self.data, bad)
        self.assertEqual(
            harness.timeline_window({"from_ms": 1.5, "to_ms": 2, "key": "Vox"}), (1.5, 2, "Vox")
        )

    def test_the_local_time_is_what_the_tool_reads(self):
        self.assertIs(harness.local_text, timeline_read.local_text, "the tool's own function")
        ms = BASE + 123
        moment = datetime.datetime.fromtimestamp(ms / 1000)
        self.assertEqual(harness.local_text(ms), moment.strftime("%Y-%m-%d %H:%M:%S") + ".123")
        self.assertEqual(
            time.mktime(time.strptime(harness.local_text(BASE)[:19], "%Y-%m-%d %H:%M:%S")),
            BASE / 1000,
        )
        # The runner is on UTC: a machine 5:45 east of it (a POSIX TZ, no time
        # zone database needed) proves the time is local, not UTC.
        code = f"import harness; print(harness.local_text({ms}))"
        shifted = subprocess.run(
            [sys.executable, "-c", code],
            cwd=os.path.dirname(os.path.abspath(__file__)),
            env=dict(os.environ, TZ="XYZ-05:45"),
            capture_output=True,
            text=True,
            check=True,
        )
        self.assertEqual(shifted.stdout, "2026-10-03 22:05:00.123\n")


class HarnessTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.data = tempfile.mkdtemp(prefix="fohmixer-harness-test-")
        args = harness.parse_args(
            [
                "--data",
                cls.data,
                "--layout",
                LAYOUT,
                "--band-port",
                "0",
                "--master-port",
                "0",
                "--meters-hz",
                "0",
            ]
        )
        cls.harness = harness.Harness(args)

    @classmethod
    def tearDownClass(cls):
        cls.harness.stop()
        shutil.rmtree(cls.data, ignore_errors=True)

    def post(self, path, body=None):
        return self.harness.handle("POST", path, body or {})

    def test_health_and_unknown_requests(self):
        self.assertEqual(self.harness.handle("GET", "/health", {}), (200, {"ok": True}))
        self.assertEqual(self.harness.handle("GET", "/host/band/line", {})[0], 405)
        self.assertEqual(self.post("/host/nobody/line")[0], 404)
        self.assertEqual(self.post("/hub/restart")[0], 404, "no hub in this test")
        self.assertEqual(self.post("/nothing")[0], 404)

    def test_dfbs_modules_keep_saying_the_word_they_were_given(self):
        # #364: the hub takes a file older than 3 s for a module that stands.
        folder = os.path.join(self.data, "dfb")
        with open(os.path.join(self.data, "fohmixer-hub.toml"), encoding="utf-8") as f:
            self.assertIn(f"[dfb]\nfolder = {json.dumps(folder)}\n", f.read())
        knows = {"state": "knows", "takes_db": 3.2}
        files = {"now-1.json": knows, "now-2.json": {"state": "waits"}}
        self.assertEqual(self.post("/dfb", {"files": files}), (200, {"ok": True}))

        def said(name):
            with open(os.path.join(folder, name), encoding="utf-8") as f:
                return json.load(f)

        first = said("now-1.json")
        self.assertEqual({**first, "at": 0}, {**knows, "at": 0})
        self.assertAlmostEqual(first["at"], time.time(), delta=2)
        ends = time.monotonic() + 10
        while said("now-1.json")["at"] == first["at"]:
            self.assertLess(time.monotonic(), ends, "it says it again by itself")
            time.sleep(0.05)
        self.post("/dfb", {"files": {"now-2.json": {"state": "off"}}})
        self.assertEqual(os.listdir(folder), ["now-2.json"])
        self.assertEqual(said("now-2.json")["state"], "off")
        with self.assertRaises(harness.BadRequest):
            self.post("/dfb", {"files": {"../layout.json": {}}})
        self.post("/dfb", {"files": {}})
        self.assertEqual(os.listdir(folder), [])

    def test_the_kept_trims_are_replaced_while_the_hub_is_stopped(self):
        # #319: the hub reads the folder at its start and writes it at its stop.
        folder = os.path.join(self.data, "trim")
        os.makedirs(folder)
        test, wrote = self, []

        class StoppedHub:
            def restart(self, forget_logins, between=None):
                test.assertFalse(forget_logins)
                with open(os.path.join(folder, "today.json"), "w", encoding="utf-8") as f:
                    f.write("the stopping hub's")
                between()
                wrote.append(sorted(os.listdir(folder)))

        self.harness.hub = StoppedHub()
        try:
            self.assertEqual(
                self.post("/hub/trim", {"files": {"trim-2026-12-20.jsonl": "a\n"}}),
                (200, {"ok": True}),
            )
            with open(os.path.join(folder, "trim-2026-12-20.jsonl"), encoding="utf-8") as f:
                self.assertEqual(f.read(), "a\n")
            self.assertEqual(self.post("/hub/trim", {"files": {}})[0], 200)
            self.assertEqual(wrote, [["trim-2026-12-20.jsonl"], []])
            with self.assertRaises(harness.BadRequest):
                self.post("/hub/trim", {"files": {"../x": ""}})
            self.assertEqual(len(wrote), 2, "nothing stopped for a refused one")
        finally:
            self.harness.hub = None
            shutil.rmtree(folder)
        self.assertEqual(self.post("/hub/trim", {"files": {}})[0], 404, "no hub in this test")

    def test_the_recordings_come_and_go_while_the_hub_is_stopped(self):
        # #320: with them the hub has [review], and without them neither.
        test, wrote = self, []
        config = os.path.join(self.data, "fohmixer-hub.toml")
        with open(config, encoding="utf-8") as f:
            whole = f.read()

        class StoppedHub:
            def restart(self, forget_logins, between=None):
                test.assertFalse(forget_logins)
                between()
                wrote.append(os.path.isdir(os.path.join(test.data, "review")))

        self.harness.hub = StoppedHub()
        try:
            status, told = self.post("/hub/review", {"on": True})
            self.assertEqual((status, told["review"], len(told["days"])), (200, True, 2))
            with open(config, encoding="utf-8") as f:
                self.assertEqual(f.read(), whole + review_files.config(self.data))
            # #344: the hall comes with what tells whether it is quiet.
            self.post("/hub/review", {"on": True, "hall": True})
            with open(config, encoding="utf-8") as f:
                hall = review_files.config(self.data, True)
                self.assertEqual(f.read(), whole + hall + harness.HAPPENING_TABLE)
            with self.assertRaises(harness.BadRequest):
                self.post("/hub/review", {})
        finally:
            told = self.post("/hub/review", {"on": False})
            self.harness.hub = None
        self.assertEqual(told, (200, {"review": False, "days": []}))
        self.assertEqual(wrote, [True, True, False])
        with open(config, encoding="utf-8") as f:
            self.assertEqual(f.read(), whole)
        self.assertEqual(self.post("/hub/review", {"on": True})[0], 404, "no hub in this test")

    def test_the_event_log_is_read_day_by_day(self):
        logs = os.path.join(self.data, "logs")
        os.makedirs(logs, exist_ok=True)
        with open(os.path.join(logs, "events-2026-10-04.jsonl"), "w", encoding="utf-8") as f:
            f.write('{"ev": "set", "seq": 2}\n{"ev": "ack", "seq": 2}\n{"ev": "ba')
        with open(os.path.join(logs, "events-2026-10-03.jsonl"), "w", encoding="utf-8") as f:
            f.write('{"ev": "set", "seq": 1}\n')
        with open(os.path.join(logs, "hub.out.log"), "w", encoding="utf-8") as f:
            f.write("not an event\n")
        try:
            status, answer = self.harness.handle("GET", "/hub/events", {})
            self.assertEqual(status, 200)
            self.assertEqual(
                [(r["ev"], r["seq"]) for r in answer["events"]],
                [("set", 1), ("set", 2), ("ack", 2)],
                "oldest day first; a half-written line is left out",
            )
        finally:
            shutil.rmtree(logs)
        self.assertEqual(harness.event_records(self.data), [], "no logs folder: none")

    def test_the_simulated_window_backends_records_are_read_and_cleared(self):
        path = os.path.join(self.data, harness.SIM_EQ)
        self.assertEqual(self.harness.handle("GET", "/sim/eq", {}), (200, {"records": []}))
        with open(path, "w", encoding="utf-8") as f:
            f.write('{"op": "take", "window": 1}\n')
            f.write('{"op": "touch", "phase": "down", "x": 10, "y": 21}\n{"op": "rel')
        self.assertEqual(
            self.harness.handle("GET", "/sim/eq", {}),
            (
                200,
                {
                    "records": [
                        {"op": "take", "window": 1},
                        {"op": "touch", "phase": "down", "x": 10, "y": 21},
                    ]
                },
            ),
            "a half-written line is left out",
        )
        self.assertEqual(self.post("/sim/eq/clear"), (200, {"ok": True}))
        self.assertEqual(harness.sim_eq_records(self.data), [])
        self.assertTrue(os.path.exists(path), "emptied, not removed")
        os.remove(path)
        self.assertEqual(self.post("/sim/eq/clear"), (200, {"ok": True}), "nothing to clear")
        self.assertFalse(os.path.exists(path))

    def test_a_control_line_reaches_the_host_and_brings_its_answer(self):
        status, answer = self.post("/host/band/line", {"line": "listeners mute live_set tracks 0"})
        self.assertEqual((status, answer), (200, {"answer": "LISTENERS 0"}))
        status, answer = self.post(
            "/host/master/line", {"line": "listeners mute live_set tracks[name=Nobody]"}
        )
        self.assertEqual(answer, {"answer": "LISTENERS -1"})
        self.assertEqual(
            self.post("/host/band/line", {"line": "stall 20"}), (200, {"answer": None})
        )

    def test_a_rename_and_back(self):
        answer = self.post("/host/band/line", {"line": 'rename "Hand2 #" "Hand2 X"'})[1]
        self.assertEqual(answer, {"answer": "RENAMED 1"})
        answer = self.post("/host/band/line", {"line": 'rename "Hand2 X" "Hand2 #"'})[1]
        self.assertEqual(answer, {"answer": "RENAMED 1"})

    def test_a_restarted_host_answers_again(self):
        old = self.harness.hosts["master"].proc
        status, answer = self.post("/host/master/restart")
        self.assertEqual(status, 200)
        self.assertEqual(old.returncode, 0, "the old host stopped cleanly on SIGTERM")
        new = self.harness.hosts["master"]
        self.assertNotEqual(new.proc.pid, old.pid)
        self.assertEqual(answer, {"port": new.port})
        self.assertEqual(
            self.post("/host/master/line", {"line": "listeners mute live_set tracks 0"})[1],
            {"answer": "LISTENERS 0"},
        )

    def test_a_stopped_host_stays_stopped_until_started_on_a_site(self):
        old = self.harness.hosts["master"].proc
        self.assertEqual(self.post("/host/master/stop"), (200, {"ok": True}))
        self.assertEqual(old.returncode, 0, "stopped cleanly on SIGTERM")
        self.assertEqual(
            self.post("/host/master/stop"), (200, {"ok": True}), "a stopped host stays so"
        )
        with self.assertRaises(harness.BadRequest):
            self.post("/host/master/start", {"site": "nowhere"})
        status, answer = self.post("/host/master/start", {"site": "empty"})
        host = self.harness.hosts["master"]
        self.assertEqual((status, answer), (200, {"port": host.port}))
        self.assertIsNone(host.proc.poll())
        self.assertTrue(host.site.endswith("empty-set.json"))
        status, _ = self.post("/host/master/start")
        self.assertEqual(status, 200)
        self.assertTrue(host.site.endswith("test-site.json"), "the test site by default")
        self.assertEqual(
            self.post("/host/master/line", {"line": "listeners mute live_set tracks 0"})[1],
            {"answer": "LISTENERS 0"},
        )

    def test_the_swapped_mbc_set_has_its_first_two_tracks_the_other_way_round(self):
        with open(harness.MBC_SITE, encoding="utf-8") as f:
            own = json.load(f)
        with open(harness.swapped_site(self.data), encoding="utf-8") as f:
            other = json.load(f)
        said = [(t["name"], t["volume"]) for t in other["tracks"][:2]]
        self.assertEqual(said, [(own["tracks"][1]["name"], 0.3), (own["tracks"][0]["name"], 0.6)])
        self.assertEqual(other["tracks"][2:], own["tracks"][2:])

    def test_the_layout_file_is_replaced_and_reset(self):
        path = os.path.join(self.data, "layout.json")
        with open(LAYOUT, encoding="utf-8") as f:
            original = json.load(f)
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), original)
        changed = dict(original, pages=original["pages"][:1])
        self.assertEqual(self.post("/hub/layout", {"layout": changed}), (200, {"ok": True}))
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f)["pages"], original["pages"][:1])
        self.assertEqual(self.post("/hub/layout/reset"), (200, {"ok": True}))
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), original)

    def test_the_sectors_file_starts_empty_is_replaced_and_reset(self):
        path = os.path.join(self.data, "sectors.json")
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"rev": 0, "sectors": {}})
        doc = {"rev": 3, "sectors": {"lu": [{"id": "a", "title": "A", "strips": []}]}}
        self.assertEqual(self.post("/hub/sectors", {"doc": doc}), (200, {"ok": True}))
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), doc)
        self.assertEqual(self.post("/hub/sectors/reset"), (200, {"ok": True}))
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"rev": 0, "sectors": {}})

    def test_the_colors_file_starts_empty_is_replaced_and_reset(self):
        path = os.path.join(self.data, "colors.json")
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"colors": {}})
        doc = {"colors": {"band": {"Hand2 #": "teal"}}}
        self.assertEqual(self.post("/hub/colors", {"doc": doc}), (200, {"ok": True}))
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), doc)
        self.assertEqual(self.post("/hub/colors/reset"), (200, {"ok": True}))
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"colors": {}})

    def test_the_mute_alarms_file_starts_empty_is_replaced_and_reset(self):
        path = os.path.join(self.data, "mute_alarms.json")
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"mute_alarms": {}})
        doc = {"mute_alarms": {"band": ["Hand2 #"]}}
        self.assertEqual(self.post("/hub/mute_alarms", {"doc": doc}), (200, {"ok": True}))
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), doc)
        self.assertEqual(self.post("/hub/mute_alarms/reset"), (200, {"ok": True}))
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"mute_alarms": {}})

    def test_the_mute_guards_file_starts_empty_is_replaced_and_reset(self):
        path = os.path.join(self.data, "mute_guards.json")
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"mute_guards": {}})
        doc = {"mute_guards": {"band": ["Hand2 #"]}}
        self.assertEqual(self.post("/hub/mute_guards", {"doc": doc}), (200, {"ok": True}))
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), doc)
        self.assertEqual(self.post("/hub/mute_guards/reset"), (200, {"ok": True}))
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"mute_guards": {}})

    def test_the_scenes_file_starts_empty_and_is_reset(self):
        path = os.path.join(self.data, "scenes.json")
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"known": [], "rules": {}})
        with open(path, "w", encoding="utf-8") as f:
            json.dump({"known": ["intro"], "rules": {}}, f)
        self.assertEqual(self.post("/hub/scenes/reset"), (200, {"ok": True}))
        with open(path, encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"known": [], "rules": {}})

    def test_without_a_hub_there_is_no_automation_token(self):
        self.assertEqual(self.harness.handle("GET", "/hub/automation", {}), (200, {"token": None}))

    def test_the_hub_config_names_both_hosts(self):
        with open(os.path.join(self.data, "fohmixer-hub.toml"), encoding="utf-8") as f:
            text = f.read()
        self.assertIn(f"port = {self.harness.hosts['band'].port}\n", text)
        self.assertIn(f"port = {self.harness.hosts['master'].port}\n", text)
        self.assertIn("layout_poll_ms = 200\n", text)
        self.assertEqual(
            harness.hub_config(8480, 1, 2),
            'http_port = 8480\nlayout = "layout.json"\nlayout_poll_ms = 200\n'
            '[[instances]]\nname = "band"\nport = 1\n'
            '[[instances]]\nname = "master"\nport = 2\n'
            '[eq]\nbackend = "sim"\n',
        )
        # #151: the LUFS devices' port, both hosts sending there.
        self.assertIn(f"[lufs]\nport = {self.harness.lufs_port}\n", text)
        self.assertEqual(
            harness.hub_config(8480, 1, 2, lufs_port=39111),
            harness.hub_config(8480, 1, 2) + "[lufs]\nport = 39111\n",
        )
        # #210: Listen's port, the band host's devices', only when given (CI
        # gives it); no select port (the devices ask the hub over HTTP).
        self.assertIsNone(self.harness.listen)
        self.assertNotIn("[listen]", text)
        self.assertEqual(
            harness.hub_config(8480, 1, 2, listen=39197),
            harness.hub_config(8480, 1, 2) + "[listen]\nport = 39197\n",
        )

    def test_the_remote_tables_of_the_hub_config(self):
        remote = {
            "name": "foh.e2e.test",
            "https_port": 8443,
            "team": "team.example.com",
            "aud": "aud-1",
            "jwks_url": "http://127.0.0.1:39190/cdn-cgi/access/certs",
        }
        text = harness.hub_config(8480, 1, 2, remote)
        self.assertTrue(text.startswith(harness.hub_config(8480, 1, 2)))
        self.assertTrue(
            text.endswith(
                '[tls]\nname = "foh.e2e.test"\nport = 8443\n'
                '[access]\nteam_domain = "team.example.com"\naud = ["aud-1"]\n'
                'jwks_url = "http://127.0.0.1:39190/cdn-cgi/access/certs"\n'
            ),
            text,
        )
        only_tls = harness.hub_config(8480, 1, 2, dict(remote, team=None))
        self.assertIn("[tls]", only_tls)
        self.assertNotIn("[access]", only_tls)
        self.assertEqual(
            harness.hub_config(8480, 1, 2, {"name": None}), harness.hub_config(8480, 1, 2)
        )

    def test_the_access_key_set_is_the_keys_public_half(self):
        key = os.path.join(self.data, "access.pem")
        subprocess.run(["openssl", "genrsa", "-out", key, "2048"], check=True, capture_output=True)
        jwks = harness.access_jwks(key)
        (jwk,) = jwks["keys"]
        self.assertEqual(
            (jwk["kid"], jwk["kty"], jwk["alg"], jwk["e"]), ("e2e-kid", "RSA", "RS256", "AQAB")
        )
        modulus = base64.urlsafe_b64decode(jwk["n"] + "=" * (-len(jwk["n"]) % 4))
        self.assertEqual(len(modulus), 256)
        text = subprocess.run(
            ["openssl", "rsa", "-in", key, "-noout", "-modulus"],
            check=True,
            capture_output=True,
            text=True,
        ).stdout
        self.assertEqual(modulus.hex().upper(), text.strip().split("=")[1])
        self.assertEqual(harness.b64url(b"\x01\x00\x01"), "AQAB")
        # The harness serves it at the team's key-set path, else 404.
        self.assertEqual(self.harness.handle("GET", harness.CERTS_PATH, {})[0], 404)
        self.harness.jwks = jwks
        try:
            self.assertEqual(self.harness.handle("GET", harness.CERTS_PATH, {}), (200, jwks))
        finally:
            self.harness.jwks = None

    def test_a_public_name_puts_the_certificate_into_the_hubs_store(self):
        data = tempfile.mkdtemp(prefix="fohmixer-harness-remote-")
        cert = os.path.join(data, "leaf.pem")
        key = os.path.join(data, "leaf.key")
        with open(cert, "w", encoding="utf-8") as f:
            f.write("CERT")
        with open(key, "w", encoding="utf-8") as f:
            f.write("KEY")
        args = harness.parse_args(
            [
                "--data",
                os.path.join(data, "hub"),
                "--layout",
                LAYOUT,
                "--band-port",
                "0",
                "--master-port",
                "0",
                "--meters-hz",
                "0",
                "--control-port",
                "39999",
                "--public-name",
                "foh.e2e.test",
                "--https-port",
                "9443",
                "--tls-cert",
                cert,
                "--tls-key",
                key,
                "--access-team",
                "team.example.com",
                "--access-aud",
                "aud-1",
            ]
        )
        remote = harness.Harness(args)
        try:
            tls = os.path.join(data, "hub", "tls")
            with open(os.path.join(tls, "certificate.sealed"), encoding="utf-8") as f:
                self.assertEqual(f.read(), "CERTKEY")
            with open(os.path.join(data, "hub", "fohmixer-hub.toml"), encoding="utf-8") as f:
                text = f.read()
            self.assertIn('[tls]\nname = "foh.e2e.test"\nport = 9443\n', text)
            self.assertIn('jwks_url = "http://127.0.0.1:39999/cdn-cgi/access/certs"\n', text)
        finally:
            remote.stop()
            shutil.rmtree(data, ignore_errors=True)

    def test_the_link_routes_stall_block_and_drop_the_proxy(self):
        status, state = self.harness.handle("GET", "/link", {})
        self.assertEqual(status, 200)
        self.assertEqual(state["port"], self.harness.link.port)
        self.assertGreater(state["port"], 0, "a free port was taken")
        self.assertEqual(
            (state["connections"], state["held"], state["blocked"], state["stall_ms"]),
            (0, 0, False, 0.0),
        )
        status, answer = self.post("/link/stall", {"ms": 400})
        self.assertEqual(status, 200)
        self.assertGreater(answer["stall_ms"], 300)
        self.assertEqual(self.post("/link/block", {"on": True})[1]["blocked"], True)
        held = socket.create_connection(("127.0.0.1", state["port"]), timeout=5)
        try:
            deadline = time.monotonic() + 5
            while self.harness.handle("GET", "/link", {})[1]["held"] != 1:
                self.assertLess(time.monotonic(), deadline, "the connection is held")
                time.sleep(0.01)
            self.assertEqual(self.post("/link/drop"), (200, {"dropped": 1}))
            with self.assertRaises(ConnectionResetError):
                held.recv(1)
        finally:
            held.close()
        self.assertEqual(self.post("/link/block", {"on": False})[1]["blocked"], False)

    def test_the_link_rate_route_sets_and_lifts_the_slow_link(self):
        self.assertEqual(self.harness.handle("GET", "/link", {})[1]["rate"], 0.0)
        status, state = self.post("/link/rate", {"bytes_per_s": 24576})
        self.assertEqual((status, state["rate"]), (200, 24576.0))
        self.assertEqual(self.harness.handle("GET", "/link", {})[1]["rate"], 24576.0)
        self.assertEqual(self.post("/link/rate", {"bytes_per_s": 0})[1]["rate"], 0.0)
        # #71 PR J: the other way.
        self.assertEqual(self.harness.handle("GET", "/link", {})[1]["down_rate"], 0.0)
        status, state = self.post("/link/down_rate", {"bytes_per_s": 131072})
        self.assertEqual((status, state["down_rate"], state["rate"]), (200, 131072.0, 0.0))
        self.assertEqual(self.post("/link/down_rate", {"bytes_per_s": 0})[1]["down_rate"], 0.0)

    def test_a_link_request_without_its_value_is_refused(self):
        for bad in (
            {},
            {"ms": -1},
            {"ms": "300"},
            {"ms": True},
            {"ms": float("nan")},
            {"ms": float("inf")},
        ):
            with self.assertRaises(harness.BadRequest, msg=repr(bad)):
                self.post("/link/stall", bad)
        for bad in ({}, {"on": 1}, {"on": "true"}):
            with self.assertRaises(harness.BadRequest, msg=repr(bad)):
                self.post("/link/block", bad)
        for bad in (
            {},
            {"bytes_per_s": -1},
            {"bytes_per_s": "1000"},
            {"bytes_per_s": True},
            {"bytes_per_s": float("inf")},
        ):
            with self.assertRaises(harness.BadRequest, msg=repr(bad)):
                self.post("/link/rate", bad)
            with self.assertRaises(harness.BadRequest, msg=repr(bad)):
                self.post("/link/down_rate", bad)
        self.assertEqual(harness.rate_of({"bytes_per_s": 0}), 0)
        self.assertEqual(harness.rate_of({"bytes_per_s": 24576}), 24576)
        self.assertEqual(harness.stall_ms({"ms": 0}), 0)
        self.assertEqual(harness.stall_ms({"ms": 1500.5}), 1500.5)
        self.assertIs(harness.block_on({"on": False}), False)
        # Over HTTP a bad body is a 400 with the reason.
        server = ThreadingHTTPServer(("127.0.0.1", 0), harness.handler_for(self.harness))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            request = urllib.request.Request(
                f"http://127.0.0.1:{server.server_address[1]}/link/block",
                data=b'{"on": "yes"}',
                method="POST",
            )
            with self.assertRaises(urllib.error.HTTPError) as raised:
                urllib.request.urlopen(request, timeout=5)
            self.assertEqual(raised.exception.code, 400)
            self.assertIn("/link/block wants", json.load(raised.exception)["error"])
            raised.exception.close()
        finally:
            server.shutdown()
            server.server_close()

    def test_the_forensics_route_runs_the_timeline_over_the_data_folder(self):
        logs = write_window(self.data)
        try:
            body = {"from_ms": BASE, "to_ms": BASE + 5000}
            status, answer = quietly(self.post, "/forensics/timeline", body)
            self.assertEqual((status, answer["exit"]), (200, 0), answer["stderr"])
            self.assertIn("records=3\n", answer["stdout"])
            self.assertIn("<svg", answer["html"])
        finally:
            shutil.rmtree(logs)
        with self.assertRaises(harness.BadRequest):
            self.post("/forensics/timeline", {"from_ms": BASE})
        # Over HTTP a bad body is a 400 with the reason.
        server = ThreadingHTTPServer(("127.0.0.1", 0), harness.handler_for(self.harness))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            request = urllib.request.Request(
                f"http://127.0.0.1:{server.server_address[1]}/forensics/timeline",
                data=b'{"from_ms": "today"}',
                method="POST",
            )
            with self.assertRaises(urllib.error.HTTPError) as raised:
                urllib.request.urlopen(request, timeout=5)
            self.assertEqual(raised.exception.code, 400)
            self.assertIn("/forensics/timeline wants", json.load(raised.exception)["error"])
            raised.exception.close()
        finally:
            server.shutdown()
            server.server_close()

    def test_which_lines_wait_for_an_answer(self):
        self.assertEqual(harness.expected_answer('rename "a" "b"'), "RENAMED")
        self.assertEqual(harness.expected_answer("listeners mute live_set"), "LISTENERS")
        self.assertEqual(harness.expected_answer('meter "Hand1 #" 1.0'), "METER")
        self.assertEqual(harness.expected_answer("cue add 0 001 Test One {C 120 4/4}"), "CUE")
        self.assertEqual(harness.expected_answer("song time 10"), "SONG")
        self.assertEqual(harness.expected_answer("param live_set x value 1"), "PARAM")
        self.assertEqual(harness.expected_answer("sets value live_set x"), "SETS")
        self.assertEqual(harness.expected_answer("clip add 8 50 51 Key {G}"), "CLIP")
        self.assertEqual(harness.expected_answer("maxdev lufs track 1 add rack"), "MAXDEV")
        self.assertEqual(harness.expected_answer("lufs track 1 -300 -250"), "LUFS")
        self.assertEqual(harness.expected_answer("level track 1 -120 -180"), "LEVEL")
        self.assertEqual(harness.expected_answer("flood track 1 off"), "FLOOD")
        self.assertIsNone(harness.expected_answer("stall 400"))
        self.assertIsNone(harness.expected_answer(""))

    def test_the_companion_table_of_the_hub_config(self):
        self.assertEqual(
            harness.hub_config(8480, 1, 2, None, ("127.0.0.1", 39192)),
            harness.hub_config(8480, 1, 2) + '[companion]\nhost = "127.0.0.1"\nport = 39192\n',
        )
        both = harness.hub_config(
            8480, 1, 2, {"name": "foh.e2e.test", "https_port": 8443}, ("127.0.0.1", 39192)
        )
        self.assertLess(both.index("[companion]"), both.index("[tls]"))

    def test_the_presenter_table_of_the_hub_config(self):
        text = harness.hub_config(8480, 1, 2, presenter="http://127.0.0.1:39195")
        self.assertEqual(
            text, harness.hub_config(8480, 1, 2) + '[presenter]\nurl = "http://127.0.0.1:39195"\n'
        )

    def test_the_takes_table_names_the_tracks_of_the_takes_site(self):
        # #299: every name is one track of the site, else the hub's rule never runs.
        base = harness.hub_config(8480, 1, 2)
        text = harness.hub_config(8480, 1, 2, takes=True)
        self.assertEqual(text, base + harness.TAKES_TABLE)
        takes = tomllib.loads(text)["takes"]
        with open(harness.SITES["takes"], encoding="utf-8") as f:
            names = [t["name"] for t in json.load(f)["tracks"]]
        wanted = [takes["switch"], *(name for p in takes["pairs"] for name in p.values())]
        self.assertEqual(sorted(wanted), sorted(names))

    def test_the_halls_track_is_one_of_the_hall_site(self):
        # #344: else the hub has nowhere to put a recording.
        review = tomllib.loads(review_files.config("/data", True))["review"]
        with open(harness.SITES["hall"], encoding="utf-8") as f:
            names = [t["name"] for t in json.load(f)["tracks"]]
        self.assertEqual(names.count(review["hall"]), 1)
        # And the tap's Live is not the one of the songs: the hub refuses that.
        self.assertEqual((review["instance"], review["songs"]), ("master", "band"))

    def test_the_happening_table_comes_last(self):
        # #334.
        base = harness.hub_config(8480, 1, 2)
        text = harness.hub_config(8480, 1, 2, happening=True)
        self.assertEqual(text, base + harness.HAPPENING_TABLE)
        self.assertEqual(tomllib.loads(text)["happening"]["songs"], "band")

    def test_the_lock_table_names_both_sets_locks(self):
        # #346.
        base = harness.hub_config(8480, 1, 2)
        text = harness.hub_config(8480, 1, 2, lock="http://127.0.0.1:5/api/locks")
        lock = tomllib.loads(text.removeprefix(base))["lock"]
        self.assertEqual(lock["url"], "http://127.0.0.1:5/api/locks")
        ids = {s["instance"]: s["id"] for s in lock["sets"]}
        self.assertEqual(ids, {"band": "band-live", "master": "master-live"})

    def test_a_switch_names_a_layout_code(self):
        self.assertEqual(harness.code_of({"code": "api-video"}), "api-video")
        for body in [{}, {"code": ""}, {"code": 3}, {"code": "a b"}, {"code": "x;y"}]:
            with self.assertRaises(harness.BadRequest, msg=repr(body)):
                harness.code_of(body)

    def test_the_ableset_table_of_the_hub_config(self):
        remote = {"name": "foh.e2e.test", "https_port": 8443}
        ableset = {"name": "ableset.e2e.test", "upstream": "http://127.0.0.1:39193", "aud": "a-1"}
        text = harness.hub_config(8480, 1, 2, remote, None, ableset)
        self.assertEqual(
            text,
            harness.hub_config(8480, 1, 2, remote)
            + '[ableset]\nname = "ableset.e2e.test"\nupstream = "http://127.0.0.1:39193"\n'
            + 'access_aud = ["a-1"]\n',
        )
        no_aud = harness.hub_config(8480, 1, 2, remote, None, dict(ableset, aud=None))
        self.assertTrue(no_aud.endswith('upstream = "http://127.0.0.1:39193"\n'), no_aud)
        # Without a [tls] name the hub would refuse it: left out.
        self.assertEqual(
            harness.hub_config(8480, 1, 2, None, None, ableset), harness.hub_config(8480, 1, 2)
        )

    def test_the_iem_table_of_the_hub_config_needs_no_public_name(self):
        # #166: the hub only tells the page of it.
        base = harness.hub_config(8480, 1, 2)
        url = "https://iem.e2e.test:39194/"
        self.assertEqual(harness.hub_config(8480, 1, 2, iem=url), base + f'[iem]\nurl = "{url}"\n')

    def test_without_a_fake_iemmixer_its_routes_are_absent(self):
        self.assertEqual(self.harness.handle("GET", "/iem", {})[0], 404)
        self.assertEqual(self.post("/iem/clear")[0], 404)
        self.assertEqual(self.post("/hub/iem", {"on": True})[0], 404, "no hub in this test")
        self.assertEqual(self.harness.set_iem(True), False, "no --iem-url")

    def test_without_a_fake_ableset_its_routes_are_absent(self):
        self.assertEqual(self.harness.handle("GET", "/ableset", {})[0], 404)
        self.assertEqual(self.post("/ableset/down")[0], 404)
        self.assertEqual(self.post("/hub/ableset", {"on": True})[0], 404, "no hub in this test")
        self.assertEqual(self.harness.set_ableset(True), False, "no --ableset-name")

    def test_without_a_fake_companion_its_routes_are_absent(self):
        self.assertEqual(self.harness.handle("GET", "/companion", {})[0], 404)
        self.assertEqual(self.post("/companion/down")[0], 404)
        self.assertEqual(self.post("/hub/companion", {"on": True})[0], 404, "no hub in this test")

    def test_the_http_api_answers_json_and_reports_errors(self):
        server = ThreadingHTTPServer(("127.0.0.1", 0), harness.handler_for(self.harness))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        base = f"http://127.0.0.1:{server.server_address[1]}"
        try:
            with urllib.request.urlopen(f"{base}/health", timeout=5) as r:
                self.assertEqual(json.load(r), {"ok": True})
            request = urllib.request.Request(
                f"{base}/host/band/line",
                data=json.dumps({"line": "listeners mute live_set tracks 0"}).encode(),
                method="POST",
            )
            with urllib.request.urlopen(request, timeout=5) as r:
                self.assertEqual(json.load(r), {"answer": "LISTENERS 0"})
            bad = urllib.request.Request(f"{base}/hub/layout", data=b"{}", method="POST")
            with self.assertRaises(urllib.error.HTTPError) as raised:
                urllib.request.urlopen(bad, timeout=5)
            self.assertEqual(raised.exception.code, 500)
            self.assertIn("KeyError", json.load(raised.exception)["error"])
            raised.exception.close()
        finally:
            server.shutdown()
            server.server_close()


class EphemeralPorts(unittest.TestCase):
    # The master run of PR #128's merge: the control port 39190 sat in the
    # runner's ephemeral range (32768-60999), an outbound connection held it,
    # and the harness died on EADDRINUSE before any test ran.
    def test_a_fixed_port_in_the_ephemeral_range_is_at_risk_unless_reserved(self):
        ports = [8480, 8481, 8443, 39101, 39102, 39190, 39192, 39193]
        self.assertEqual(
            harness.ports_at_risk(ports, "32768\t60999\n", "\n"),
            [39101, 39102, 39190, 39192, 39193],
        )
        self.assertEqual(harness.ports_at_risk(ports, "32768\t60999\n", "39100-39199\n"), [])
        # A list of single ports and ranges, as the kernel prints it.
        self.assertEqual(
            harness.ports_at_risk(ports, "32768\t60999\n", "39101,39190-39192\n"),
            [39102, 39193],
        )
        # The range's own ends are in it.
        self.assertEqual(
            harness.ports_at_risk([32768, 60999, 61000], "32768 60999", ""), [32768, 60999]
        )

    def test_any_free_port_and_no_port_are_never_at_risk(self):
        self.assertEqual(harness.ports_at_risk([0, None, 39190], "32768 60999", "39190"), [])

    def test_the_fixed_ports_are_the_ones_the_harness_binds(self):
        args = harness.parse_args(
            [
                *("--data", "d", "--layout", "l", "--link-port", "8481"),
                *("--fake-companion-port", "39192", "--fake-ableset-port", "39193"),
                *("--fake-iem-port", "39194", "--fake-presenter-port", "39195"),
            ]
        )
        self.assertEqual(
            sorted(p for p in harness.fixed_ports(args) if p),
            [8443, 8480, 8481, 39101, 39102, 39190, 39192, 39193, 39194, 39195],
        )

    def test_listens_port_is_fixed_only_when_given(self):
        # #210: the hub's [listen] port; no select port any more.
        args = harness.parse_args([*("--data", "d", "--layout", "l"), *("--listen-port", "39197")])
        self.assertIn(39197, harness.fixed_ports(args))
        self.assertFalse(hasattr(args, "listen_select_port"))
        self.assertEqual(harness.ports_at_risk([39197], "32768 60999", "39100-39199"), [])

    def test_the_mbc_hubs_ports_are_fixed_only_when_it_is_on(self):
        # #184: the MBC hub, its host, its link and its LUFS listener; all in
        # the reserved 39100-39199 but the hub's HTTP port, below the range.
        args = harness.parse_args([*("--data", "d", "--layout", "l"), *("--mbc-hub-port", "8490")])
        ports = sorted(p for p in harness.fixed_ports(args) if p)
        for port in (8490, 39103, 39196, 39111):
            self.assertIn(port, ports)
        self.assertEqual(
            harness.ports_at_risk([8490, 39103, 39196, 39111], "32768 60999", "39100-39199"), []
        )
        off = harness.parse_args(["--data", "d", "--layout", "l"])
        self.assertNotIn(39196, harness.fixed_ports(off))

    def test_the_mixers_port_is_fixed_only_with_a_mixer(self):
        off = [*("--data", "d", "--layout", "l"), *("--mbc-hub-port", "8490")]
        self.assertNotIn(39198, harness.fixed_ports(harness.parse_args(off)))
        on = harness.fixed_ports(harness.parse_args([*off, *("--mixer", "a-mixer")]))
        self.assertIn(39198, on)
        self.assertEqual(harness.ports_at_risk([39198], "32768 60999", "39100-39199"), [])


class MbcConfig(unittest.TestCase):
    def test_the_foh_hub_config_links_mbc_and_the_mbc_hub_serves_it(self):
        text = harness.hub_config(8480, 1, 2, mbc_link="ws://127.0.0.1:39196")
        self.assertEqual(
            text,
            'http_port = 8480\nlayout = "layout.json"\nlayout_poll_ms = 200\n'
            '[[instances]]\nname = "band"\nport = 1\n'
            '[[instances]]\nname = "master"\nport = 2\n'
            '[[instances]]\nname = "mbc"\nlink = "ws://127.0.0.1:39196"\n'
            '[eq]\nbackend = "sim"\n',
        )
        self.assertEqual(
            harness.mbc_hub_config(8490, 39103, 39196, 39111),
            'http_port = 8490\nlayout = "layout.json"\nlayout_poll_ms = 200\n'
            '[[instances]]\nname = "mbc"\nport = 39103\n'
            "[lufs]\nport = 39111\n"
            "[listen]\nport = 0\n"
            "[claps]\nport = 0\ndevice_port = 0\n"
            '[link]\nlisten = "127.0.0.1:39196"\ninstance = "mbc"\n',
        )

    def test_a_mixer_is_mbc_in_the_links_place(self):
        link = "ws://127.0.0.1:39196"
        text = harness.hub_config(8480, 1, 2, mbc_link=link, mbc_mixer="http://127.0.0.1:39198")
        self.assertIn('[[instances]]\nname = "mbc"\nmixer = "http://127.0.0.1:39198"\n', text)
        self.assertNotIn(link, text)
        self.assertEqual(text.count('name = "mbc"'), 1)

    def test_replace_doc_keeps_the_first_document_to_restore(self):
        with tempfile.TemporaryDirectory(prefix="fohmixer-harness-doc-") as folder:
            path = os.path.join(folder, "sectors.json")
            seeded = {"rev": 1, "sectors": {"lu": [{"id": "lu-1", "title": "LU", "strips": []}]}}
            with open(path, "w", encoding="utf-8") as f:
                json.dump(seeded, f)
            empty = {"rev": 0, "sectors": {}}
            kept = harness.replace_doc(path, empty, None)
            self.assertEqual(kept, seeded)
            with open(path, encoding="utf-8") as f:
                self.assertEqual(json.load(f), empty)
            other = {"rev": 2, "sectors": {}}
            self.assertEqual(
                harness.replace_doc(path, other, kept), seeded, "the first one stays kept"
            )
            with open(path, encoding="utf-8") as f:
                self.assertEqual(json.load(f), other)
            harness.replace_doc(path, kept, kept)
            with open(path, encoding="utf-8") as f:
                self.assertEqual(json.load(f), seeded)
            self.assertFalse(os.path.exists(path + ".tmp"))

    def test_the_foh_layout_gets_the_stream_readout_as_the_mbc_frame_has_it(self):
        with open(harness.MBC_FRAME, encoding="utf-8") as f:
            frame = json.load(f)
        self.assertEqual(frame["global"], [harness.STREAM_READOUT])
        layout = {"schema": 2, "pages": [], "global": [{"kind": "alert"}]}
        self.assertEqual(
            harness.with_stream_readout(layout)["global"],
            [{"kind": "alert"}, harness.STREAM_READOUT],
        )
        self.assertEqual(layout["global"], [{"kind": "alert"}], "the input stays")
        self.assertEqual(
            harness.with_stream_readout({"schema": 2})["global"], [harness.STREAM_READOUT]
        )

    def test_an_automation_token_is_new_and_the_cli_takes_it(self):
        one, two = harness.automation_token(), harness.automation_token()
        self.assertNotEqual(one, two)
        self.assertGreaterEqual(len(one), 32)
        self.assertTrue(all(c.isascii() and c.isprintable() and c != " " for c in one))

    def test_a_link_secret_is_32_random_bytes_in_base64(self):
        one, two = harness.link_secret_line(), harness.link_secret_line()
        self.assertTrue(one.endswith("\n"))
        self.assertEqual(len(base64.b64decode(one.strip())), 32)
        self.assertNotEqual(one, two)

    def test_the_pins_are_copied_and_nothing_else(self):
        src = tempfile.mkdtemp(prefix="fohmixer-harness-test-")
        dst = tempfile.mkdtemp(prefix="fohmixer-harness-test-")
        self.addCleanup(shutil.rmtree, src, ignore_errors=True)
        for folder in ("login", "secrets"):
            os.mkdir(os.path.join(src, folder))
        for name in ("login/pins.json", "login/logins.json", "secrets/pepper.test"):
            with open(os.path.join(src, name), "w", encoding="utf-8") as f:
                f.write(name)
        harness.copy_pins(src, dst)
        self.assertEqual(os.listdir(os.path.join(dst, "login")), ["pins.json"])
        self.assertEqual(os.listdir(os.path.join(dst, "secrets")), ["pepper.test"])


class Stop(unittest.TestCase):
    def test_a_part_that_fails_to_stop_never_leaves_the_others_running(self):
        # The PR #109 review (#43): the link's stop raises when its tool does
        # not end, and the hub, the fakes and the hosts were then left running.
        data = tempfile.mkdtemp(prefix="fohmixer-harness-test-")
        self.addCleanup(shutil.rmtree, data, ignore_errors=True)
        args = harness.parse_args(
            [
                *("--data", data, "--layout", LAYOUT),
                *("--band-port", "0", "--master-port", "0", "--meters-hz", "0"),
                *("--fake-companion-port", "0", "--fake-ableset-port", "0"),
            ]
        )
        work = harness.Harness(args)
        parts = [work.fake, work.ableset_fake, *work.hosts.values()]
        self.addCleanup(lambda: [part.stop() for part in parts if part.proc.poll() is None])
        stop_link = work.link.stop

        def failing():
            stop_link()
            raise RuntimeError("the impair proxy did not end")

        work.link.stop = failing
        with self.assertRaisesRegex(RuntimeError, "the impair proxy did not end"):
            quietly(work.stop)
        running = [os.path.basename(p.proc.args[1]) for p in parts if p.proc.poll() is None]
        self.assertEqual(running, [], "every other part stopped")


class FakeCompanionRoutes(unittest.TestCase):
    """The harness with ``--fake-companion-port`` (#52): the hub's config names
    the fake, the routes drive it."""

    @classmethod
    def setUpClass(cls):
        cls.data = tempfile.mkdtemp(prefix="fohmixer-harness-test-")
        args = harness.parse_args(
            [
                "--data",
                cls.data,
                "--layout",
                LAYOUT,
                "--band-port",
                "0",
                "--master-port",
                "0",
                "--meters-hz",
                "0",
                "--fake-companion-port",
                "0",
            ]
        )
        cls.harness = harness.Harness(args)

    @classmethod
    def tearDownClass(cls):
        cls.harness.stop()
        shutil.rmtree(cls.data, ignore_errors=True)

    def test_the_config_names_the_fake_and_the_routes_drive_it(self):
        port = self.harness.fake.port
        with open(os.path.join(self.data, "fohmixer-hub.toml"), encoding="utf-8") as f:
            self.assertIn(f'[companion]\nhost = "127.0.0.1"\nport = {port}\n', f.read())
        handle = self.harness.handle
        self.assertEqual(
            handle("GET", "/companion", {}),
            (
                200,
                {"connections": 0, "devices": [], "presses": [], "down": False, "failing": False},
            ),
        )
        self.assertEqual(handle("POST", "/companion/down", {})[1]["down"], True)
        self.assertEqual(handle("POST", "/companion/up", {})[1]["down"], False)
        self.assertEqual(handle("POST", "/companion/fail", {"on": True})[1]["failing"], True)
        self.assertEqual(handle("POST", "/companion/fail", {"on": False})[1]["failing"], False)
        self.assertEqual(handle("POST", "/companion/clear", {})[1]["presses"], [])
        with self.assertRaises(harness.BadRequest):
            handle("POST", "/companion/fail", {})

    def test_reset_restores_the_fake_and_the_hubs_companion_table(self):
        handle = self.harness.handle
        handle("POST", "/companion/down", {})
        handle("POST", "/companion/fail", {"on": True})
        self.assertEqual(self.harness.set_companion(False), False)
        self.assertNotIn("[companion]", self.config())
        status, answer = handle("POST", "/companion/reset", {})
        self.assertEqual(status, 200)
        self.assertEqual((answer["down"], answer["failing"]), (False, False))
        self.assertIn("[companion]", self.config(), "the table is back")

    def test_on_answers_the_truth_without_an_endpoint(self):
        with tempfile.TemporaryDirectory() as data:
            args = harness.parse_args(
                ["--data", data, "--layout", LAYOUT, "--band-port", "0", "--master-port", "0"]
            )
            bare = harness.Harness(args)
            try:
                self.assertEqual(bare.set_companion(True), False)
                self.assertNotIn(
                    "[companion]", open(os.path.join(data, "fohmixer-hub.toml")).read()
                )
            finally:
                bare.stop()

    def config(self):
        with open(os.path.join(self.data, "fohmixer-hub.toml"), encoding="utf-8") as f:
            return f.read()

    def test_the_fake_and_a_real_companion_are_exclusive(self):
        args = harness.parse_args(
            ["--data", "d", "--layout", "l", "--fake-companion-port", "0", "--companion", "h:1"]
        )
        with self.assertRaises(SystemExit):
            harness.companion_of(args, None)

    def test_a_real_companion_is_named_by_host_and_port(self):
        args = harness.parse_args(
            ["--data", "d", "--layout", "l", "--companion", "127.0.0.1:16622"]
        )
        self.assertEqual(harness.companion_of(args, None), ("127.0.0.1", 16622))
        none = harness.parse_args(["--data", "d", "--layout", "l"])
        self.assertIsNone(harness.companion_of(none, None))
        for bad in ("16622", "host:", ":16622", "host:x"):
            with self.assertRaises(SystemExit):
                harness.companion_of(
                    harness.parse_args(["--data", "d", "--layout", "l", "--companion", bad]), None
                )


class FakeIemRoutes(unittest.TestCase):
    """The harness with ``--fake-iem-port`` and ``--iem-url`` (#166): the hub's
    config names the address, the routes drive the fake."""

    URL = "https://iem.e2e.test:39194/"

    @classmethod
    def setUpClass(cls):
        cls.data = tempfile.mkdtemp(prefix="fohmixer-harness-test-")
        cert, key = test_fake_iem.leaf(cls.data)
        args = harness.parse_args(
            [
                *("--data", os.path.join(cls.data, "hub"), "--layout", LAYOUT),
                *("--band-port", "0", "--master-port", "0", "--meters-hz", "0"),
                *("--fake-iem-port", "0", "--iem-url", cls.URL),
                *("--iem-cert", cert, "--iem-key", key),
                *("--iem-ancestors", "https://foh.e2e.test:8443"),
            ]
        )
        cls.harness = harness.Harness(args)

    @classmethod
    def tearDownClass(cls):
        cls.harness.stop()
        shutil.rmtree(cls.data, ignore_errors=True)

    def config(self):
        with open(os.path.join(self.data, "hub", "fohmixer-hub.toml"), encoding="utf-8") as f:
            return f.read()

    def test_the_routes_drive_the_fake(self):
        handle = self.harness.handle
        port = self.harness.iem_fake.port
        status, _, _ = test_fake_iem.get(port, "/")
        self.assertEqual(status, 200)
        status, state = handle("GET", "/iem", {})
        self.assertEqual((status, state["port"], state["loads"]), (200, port, 1))
        self.assertEqual(handle("POST", "/iem/clear", {})[1]["loads"], 0)

    def test_the_takes_table_comes_and_goes_with_the_rest_kept(self):
        # #299: off until a test asks for it (here no hub runs).
        whole = self.config()
        self.assertNotIn("[takes]", whole)
        try:
            self.assertEqual(self.harness.set_takes(True), True)
            self.assertEqual(self.config(), whole + harness.TAKES_TABLE)
        finally:
            self.assertEqual(self.harness.set_takes(False), False)
        self.assertEqual(self.config(), whole)

    def test_the_happening_table_comes_and_goes_with_the_rest_kept(self):
        # #334: off until a test asks for it (here no hub runs).
        whole = self.config()
        self.assertNotIn("[happening]", whole)
        try:
            self.assertEqual(self.harness.set_happening(True), True)
            self.assertEqual(self.config(), whole + harness.HAPPENING_TABLE)
        finally:
            self.assertEqual(self.harness.set_happening(False), False)
        self.assertEqual(self.config(), whole)

    def test_the_lock_table_comes_with_its_server_and_goes_with_it(self):
        # #346: off until a test asks for it (here no hub runs).
        whole = self.config()
        self.assertNotIn("[lock]", whole)
        try:
            url = self.harness.set_lock(True)
            self.assertEqual(self.config(), whole + harness.lock_table(url))
            with urllib.request.urlopen(url, timeout=5) as answer:
                states = [lock["state"] for lock in json.load(answer)["locks"]]
            self.assertEqual(states, ["free", "free"])
        finally:
            self.assertEqual(self.harness.set_lock(False), None)
        self.assertEqual(self.config(), whole)
        with self.assertRaises(OSError):
            urllib.request.urlopen(url, timeout=5)

    def test_the_voice_needs_the_locks_and_starts_without_a_recording(self):
        # #360: off until a test asks for it (here no hub runs).
        whole = self.config()
        self.assertNotIn("[voice]", whole)
        old = os.path.join(self.harness.voice_folder(), "voice-old.wav")
        os.makedirs(os.path.dirname(old), exist_ok=True)
        open(old, "wb").close()
        try:
            url = self.harness.set_lock(True, True)
            folder = json.dumps(self.harness.voice_folder())
            tables = harness.HAPPENING_TABLE + harness.lock_table(url)
            events = url.replace("/api/locks", "/api/events")
            tables += harness.VOICE_TABLE.format(folder=folder, events=events)
            self.assertEqual(self.config(), whole + tables)
            self.assertFalse(os.path.exists(old))
        finally:
            self.harness.set_lock(False)
        self.assertEqual(self.config(), whole)

    def test_the_iem_table_goes_and_comes_back_with_the_rest_kept(self):
        whole = self.config()
        table = f'[iem]\nurl = "{self.URL}"\n'
        self.assertTrue(whole.endswith(table))
        try:
            self.assertEqual(self.harness.set_iem(False), False)
            self.assertEqual(self.config(), whole.replace(table, ""), "only [iem] went")
        finally:
            self.assertEqual(self.harness.set_iem(True), True)
        self.assertEqual(self.config(), whole)


class FakeIemArguments(unittest.TestCase):
    def test_a_fake_without_its_certificate_is_refused(self):
        args = harness.parse_args(["--data", "d", "--layout", "l", "--fake-iem-port", "0"])
        with self.assertRaisesRegex(SystemExit, "--iem-cert"):
            harness.fake_iem_of(args)

    def test_no_fake_without_its_port(self):
        self.assertIsNone(harness.fake_iem_of(harness.parse_args(["--data", "d", "--layout", "l"])))


class FakeAbleSetRoutes(unittest.TestCase):
    """The harness with ``--fake-ableset-port`` and ``--ableset-name`` (#90):
    the hub's config names the fake, its certificate goes into the store, the
    routes drive the fake."""

    @classmethod
    def setUpClass(cls):
        cls.data = tempfile.mkdtemp(prefix="fohmixer-harness-test-")
        for name, text in (("leaf.pem", "CERT"), ("leaf.key", "KEY")):
            with open(os.path.join(cls.data, name), "w", encoding="utf-8") as f:
                f.write(text)
        args = harness.parse_args(
            [
                *("--data", os.path.join(cls.data, "hub"), "--layout", LAYOUT),
                *("--band-port", "0", "--master-port", "0", "--meters-hz", "0"),
                *("--public-name", "foh.e2e.test", "--https-port", "9443"),
                *("--tls-cert", os.path.join(cls.data, "leaf.pem")),
                *("--tls-key", os.path.join(cls.data, "leaf.key")),
                *("--fake-ableset-port", "0", "--ableset-name", "ableset.e2e.test"),
                *("--ableset-cert", os.path.join(cls.data, "leaf.pem")),
                *("--ableset-key", os.path.join(cls.data, "leaf.key")),
                *("--ableset-aud", "ableset-aud"),
            ]
        )
        cls.harness = harness.Harness(args)

    @classmethod
    def tearDownClass(cls):
        cls.harness.stop()
        shutil.rmtree(cls.data, ignore_errors=True)

    def test_the_config_names_the_fake_and_its_certificate_is_kept(self):
        port = self.harness.ableset_fake.port
        with open(os.path.join(self.data, "hub", "fohmixer-hub.toml"), encoding="utf-8") as f:
            self.assertIn(
                f'[ableset]\nname = "ableset.e2e.test"\nupstream = "http://127.0.0.1:{port}"\n'
                'access_aud = ["ableset-aud"]\n',
                f.read(),
            )
        kept = os.path.join(self.data, "hub", "tls", "ableset.e2e.test", "certificate.sealed")
        with open(kept, encoding="utf-8") as f:
            self.assertEqual(f.read(), "CERTKEY")

    def test_the_routes_drive_the_fake(self):
        handle = self.harness.handle
        status, state = handle("GET", "/ableset", {})
        self.assertEqual(
            (status, state["port"], state["down"]), (200, self.harness.ableset_fake.port, False)
        )
        self.assertEqual(handle("POST", "/ableset/down", {})[1]["down"], True)
        self.assertEqual(handle("POST", "/ableset/up", {})[1]["down"], False)
        url = f"http://127.0.0.1:{state['port']}/static/app.css"
        with urllib.request.urlopen(url, timeout=5) as r:
            self.assertEqual(r.status, 200)
        self.assertEqual(len(handle("GET", "/ableset", {})[1]["hits"]), 1)
        self.assertEqual(handle("POST", "/ableset/clear", {})[1]["hits"], [])
        self.assertEqual(handle("POST", "/ableset/nothing", {})[0], 404)

    def config(self):
        with open(os.path.join(self.data, "hub", "fohmixer-hub.toml"), encoding="utf-8") as f:
            return f.read()

    def test_the_ableset_table_goes_and_comes_back_with_the_rest_kept(self):
        # #90: the hub restarted with or without [ableset] (here no hub runs).
        whole = self.config()
        table = whole[whole.index("[ableset]") :]
        self.assertTrue(table.startswith('[ableset]\nname = "ableset.e2e.test"\n'))
        try:
            self.assertEqual(self.harness.set_ableset(False), False)
            self.assertEqual(self.config(), whole.replace(table, ""), "only [ableset] went")
            self.assertIn("[tls]", self.config())
            # Another table's switch keeps it off.
            self.assertEqual(self.harness.set_companion(False), False)
            self.assertNotIn("[ableset]", self.config())
        finally:
            self.assertEqual(self.harness.set_ableset(True), True)
        self.assertEqual(self.config(), whole, "the same config again")
        # And keeps it on.
        self.assertEqual(self.harness.set_companion(True), False, "no Companion here")
        self.assertEqual(self.config(), whole)

    def test_a_name_without_the_fake_is_refused(self):
        args = harness.parse_args(["--data", "d", "--layout", "l", "--ableset-name", "a.e2e.test"])
        with self.assertRaises(SystemExit):
            harness.ableset_of(args, None)
        self.assertIsNone(
            harness.ableset_of(harness.parse_args(["--data", "d", "--layout", "l"]), None)
        )


# A client in a process of its own (#43), so the harness's work in the test's
# process delays neither it nor its clock: given the tool's port and a time
# in seconds on its stdin, it makes one round trip after another with the
# tool, each 5 ms after the last came back, and prints them as one JSON line
# at the end, each as [start, end] on the system's monotonic clock (the test
# process's clock too). ``link``: a page through the impair proxy to a hub
# (an echo, its port printed first), one byte; ``companion``: the Satellite
# API's ``PING``/``PONG``; ``ableset``: a GET on a kept-alive connection.
CLIENT = r"""
import json, socket, sys, threading, time

mode = sys.argv[1]
if mode == "link":
    echo = socket.create_server(("127.0.0.1", 0))
    print(echo.getsockname()[1], flush=True)

    def serve():
        conn, _ = echo.accept()
        conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        while data := conn.recv(65536):
            conn.sendall(data)

    threading.Thread(target=serve, daemon=True).start()
port, seconds = sys.stdin.readline().split()
conn = socket.create_connection(("127.0.0.1", int(port)), timeout=10)
conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
reader = conn.makefile("rb")
if mode == "companion":
    reader.readline(), reader.readline()  # BEGIN, CAPS


def trip(n):
    if mode == "link":
        conn.sendall(b"p")
        return reader.read(1) == b"p"
    if mode == "companion":
        conn.sendall(b"PING %d\n" % n)
        return reader.readline().startswith(b"PONG %d " % n)
    conn.sendall(b"GET /static/pixel.gif HTTP/1.1\r\nHost: probe\r\n\r\n")
    head = [reader.readline()]
    while head[-1] != b"\r\n":
        head.append(reader.readline())
    size = [int(h.split(b":")[1]) for h in head if h.lower().startswith(b"content-length:")]
    return head[0].startswith(b"HTTP/1.1 200 ") and len(reader.read(size[0])) == size[0]


trips = []
end = time.monotonic() + float(seconds)
while time.monotonic() < end:
    start = time.monotonic()
    if not trip(len(trips)):
        raise SystemExit(f"round trip {len(trips)} came back wrong")
    trips.append([start, time.monotonic()])
    time.sleep(0.005)
print(json.dumps(trips), flush=True)
"""

# How long the client makes round trips while the harness reads (s).
PACE_S = 2.0
# The event log's records: about what the e2e job's hub has written by the
# Pro-Q 4 slow-link test (master run 38340390496: 30 214 records, 7.1 MB, by
# the end of the suite).
LONG_LOG = 30_000
# The shortest read that can tell a held tool (ms): its middle half then
# spans four of the client's round trips; and the reads at least that long
# a test needs.
LONG_READ_MS = 40.0
READS = 3


def held(windows, trips):
    """The reads long enough to tell (``windows``, each [start, end] of its
    ``json.dumps``, while the client made its trips), and those of them that
    held the tool: no round trip ended in their middle half. ``json.dumps`` keeps the interpreter's lock to its
    end, so a tool sharing the process forwards nothing meanwhile (only at
    the read's edges, as the lock changes hands); a tool of its own ends a
    trip every ~5 ms, and only a stall of the machine itself, a quarter of the
    read or longer, leaves the middle without one."""
    judged, holding = [], []
    for start, end in windows:
        if (end - start) * 1000 < LONG_READ_MS or not trips[0][0] <= start < end <= trips[-1][1]:
            continue
        quarter = (end - start) / 4
        judged.append([start, end])
        if not any(start + quarter <= t[1] <= end - quarter for t in trips):
            holding.append([start, end])
    return judged, holding


class Pace:
    """A tool the harness starts keeps its pace while the harness works (#43,
    master run 38340390496): ``GET /hub/events`` parses and writes the whole
    event log, ~250 ms of Python with one ~90 ms ``json.dumps`` call, and a
    tool sharing the harness's interpreter held its sockets that long (the
    impair proxy: a lag of 3 in ``eq.spec.ts``'s slow-link test, which bounds
    it at 2). A tool sharing the process holds a round trip in every read; one
    of its own in fewer than half (a stall of the machine itself, now and
    then): no bound in ms on a trip, which a slow shared runner could
    outgrow."""

    def pace(self, mode, flags, port_of):
        """The reads' windows and the client's round trips with the tool
        ``port_of(harness)`` of a harness started with ``flags``."""
        data = tempfile.mkdtemp(prefix="fohmixer-harness-test-")
        client = subprocess.Popen(
            [sys.executable, "-c", CLIENT, mode],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )
        try:
            if mode == "link":
                flags = [*flags, "--http-port", client.stdout.readline().strip()]
            logs = os.path.join(data, "logs")
            os.makedirs(logs)
            with open(os.path.join(logs, "events-2026-10-03.jsonl"), "w", encoding="utf-8") as f:
                for n in range(LONG_LOG):
                    # A page's ping as the hub writes it.
                    record = {"client": 60, "ev": "ping", "n": n, "rtt": 2.0, "rtt_n": n - 1}
                    record.update(t=BASE + n * 100.0, hub_ms=BASE + n * 100.25, offset_ms=1.35)
                    f.write(json.dumps(dict(record, peer="127.0.0.1", ts=BASE + n * 100)) + "\n")
            args = harness.parse_args(
                [
                    *("--data", data, "--layout", LAYOUT),
                    *("--band-port", "0", "--master-port", "0", "--meters-hz", "0"),
                    *flags,
                ]
            )
            work = harness.Harness(args)
            try:
                client.stdin.write(f"{port_of(work)} {PACE_S}\n")
                client.stdin.flush()
                # What the harness's GET /hub/events does, its answer written
                # as JSON too, over and over while the client makes its trips.
                windows = []
                end = time.monotonic() + PACE_S
                while time.monotonic() < end:
                    status, answer = work.handle("GET", "/hub/events", {})
                    self.assertEqual((status, len(answer["events"])), (200, LONG_LOG))
                    start = time.monotonic()
                    json.dumps(answer)
                    windows.append([start, time.monotonic()])
                trips = json.loads(client.stdout.readline())
            finally:
                work.stop()
        finally:
            client.stdin.close()
            client.stdout.close()
            self.assertEqual(client.wait(10), 0)
            shutil.rmtree(data, ignore_errors=True)
        return windows, trips

    def keeps_its_pace(self, mode, flags, port_of):
        windows, trips = self.pace(mode, flags, port_of)
        judged, holding = held(windows, trips)
        reads = [round((e - s) * 1000) for s, e in windows]
        self.assertGreaterEqual(len(judged), READS, f"reads too short to tell (ms): {reads}")
        longest = max(b - a for a, b in trips) * 1000
        self.assertLess(
            2 * len(holding),
            len(judged),
            f"{len(holding)} of {len(judged)} reads held the tool; reads (ms): {reads}, "
            f"{len(trips)} trips, the longest {longest:.1f} ms",
        )


class LinkPace(Pace, unittest.TestCase):
    def test_the_link_keeps_its_pace_while_the_harness_reads_a_long_event_log(self):
        self.keeps_its_pace("link", [], lambda work: work.link.port)


class CompanionPace(Pace, unittest.TestCase):
    def test_the_fake_companion_keeps_its_pace_while_the_harness_reads_a_long_event_log(self):
        flags = ["--fake-companion-port", "0"]
        self.keeps_its_pace("companion", flags, lambda work: work.fake.port)


class AbleSetPace(Pace, unittest.TestCase):
    def test_the_fake_ableset_keeps_its_pace_while_the_harness_reads_a_long_event_log(self):
        flags = ["--fake-ableset-port", "0"]
        self.keeps_its_pace("ableset", flags, lambda work: work.ableset_fake.port)


if __name__ == "__main__":
    unittest.main()
