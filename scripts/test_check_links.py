"""Tests of the check of the hub's links after a deploy (#339)."""
from __future__ import annotations

import contextlib
import io
import json
import os
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any, ClassVar
from unittest import mock

import check_links as check


UP: dict[str, Any] = {"serving": True, "not_after": 1, "days_left": 60, "error": None}
NO_TLS: dict[str, Any] = {"name": None, "https": None, "access": False, "tunnel": None}


def status(**changed: Any) -> dict[str, Any]:
    """A status as the hub on the FOH PC sends it (`HubStatus`), all of it up."""
    whole: dict[str, Any] = {
        "instances": [{"name": "band", "online": True, "last_error": None},
                      {"name": "master", "online": True, "last_error": None}],
        "presenter": {"online": True, "last_error": None},
        "companion": {"online": True, "last_error": None},
        "ableset": {"online": True, "last_error": None, "cert": UP},
        "sites": [{"name": "app.example.org", "cert": UP}],
        "login": {"pins": ["engineer"], "error": None},
        "remote": {"name": "foh.example.org", "https": {"port": 443, "bound": True, "bind_error": None, **UP},
                   "access": True, "tunnel": {"ready_connections": 4, "error": None}},
    }
    return {**whole, **changed}


ALL = ["Live band", "Live master", "presenter", "companion", "ableset", "login", "https", "ableset's name",
       "site app.example.org", "tunnel"]


def down(**changed: Any) -> dict[str, str]:
    return {name: why for name, why in check.links(status(**changed)).items() if why is not None}


class Links(unittest.TestCase):
    def test_every_configured_link_is_looked_at(self) -> None:
        self.assertEqual(check.links(status()), dict.fromkeys(ALL))

    def test_a_dead_link_is_named_with_the_hubs_reason(self) -> None:
        for key in ("presenter", "companion", "ableset"):
            self.assertEqual(down(**{key: {"online": False, "last_error": "did not open"}}), {key: "did not open"})
        self.assertEqual(down(instances=[{"name": "band", "online": False, "last_error": "refused"}]),
                         {"Live band": "refused"})

    def test_a_link_not_known_yet_is_not_up(self) -> None:
        self.assertEqual(down(presenter={"online": None, "last_error": None}), {"presenter": "not up"})

    def test_a_name_without_a_certificate_is_not_up(self) -> None:
        dead = {"serving": False, "error": "expired"}
        remote = status()["remote"]
        self.assertEqual(down(remote={**remote, "https": {"bind_error": None, **dead}}), {"https": "expired"})
        self.assertEqual(down(remote={**remote, "https": {"bind_error": "in use", **dead}}), {"https": "in use"})
        self.assertEqual(down(ableset={"online": True, "cert": dead}), {"ableset's name": "expired"})
        self.assertEqual(down(sites=[{"name": "app.example.org", "cert": dead}]), {"site app.example.org": "expired"})

    def test_a_tunnel_without_a_connection_is_not_up(self) -> None:
        remote = {**status()["remote"], "tunnel": {"ready_connections": 0, "error": None}}
        self.assertEqual(down(remote=remote), {"tunnel": "not up"})

    def test_the_hubs_own_faults_count(self) -> None:
        for key in ("follow", "link", "login"):
            self.assertEqual(down(**{key: {"error": "no answer"}}), {key: "no answer"})

    def test_a_hub_without_the_tables_has_its_lives_only(self) -> None:
        # The MBC PC's: no name of its own, so `remote` is there with nulls.
        bare = {"instances": [{"name": "mbc", "online": True}], "remote": NO_TLS, "sites": []}
        self.assertEqual(check.links(bare), {"Live mbc": None})


class FakeHub(BaseHTTPRequestHandler):
    answers: ClassVar[list[dict[str, Any]]] = []
    seen: ClassVar[list[str]] = []

    def answer(self, code: int, body: bytes = b"") -> None:
        self.seen.append(f"{self.command} {self.path} {code}")
        self.send_response(code)
        self.send_header("Set-Cookie", "fohmixer=yes; HttpOnly; Path=/")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def known(self) -> bool:
        return self.headers.get("Cookie") == "fohmixer=yes"

    def do_POST(self) -> None:
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        ok = body == {"pin": "4711"} if self.path == "/api/login" else self.known()
        self.answer(200 if ok else 401)

    def do_GET(self) -> None:
        answer = self.answers.pop(0) if len(self.answers) > 1 else self.answers[0]
        self.answer(200 if self.known() else 401, json.dumps(answer).encode())

    def log_message(self, format: str, *args: Any) -> None:
        """Quiet."""


class Run(unittest.TestCase):
    def setUp(self) -> None:
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), FakeHub)
        self.addCleanup(self.server.server_close)
        threading.Thread(target=self.server.serve_forever, args=(0.02,), daemon=True).start()
        self.addCleanup(self.server.shutdown)
        self.hub = f"http://127.0.0.1:{self.server.server_port}"

    def check(self, answers: list[dict[str, Any]], *more: str, pin: str = "4711") -> tuple[int, str, str]:
        FakeHub.answers = answers
        FakeHub.seen.clear()
        out, err = io.StringIO(), io.StringIO()
        with (mock.patch.dict(os.environ, {"ENG": pin}), mock.patch.object(check.time, "sleep"),
              contextlib.redirect_stdout(out), contextlib.redirect_stderr(err)):
            code = check.main(["--hub", self.hub, "--wait", "0", *more])
        return code, out.getvalue(), err.getvalue()

    def test_all_up_is_0_and_one_line_with_the_names(self) -> None:
        self.assertEqual(self.check([status()]), (0, f"every link is up: {', '.join(ALL)}\n", ""))

    def test_a_dead_link_is_1_and_says_which(self) -> None:
        answer = status(presenter={"online": False, "last_error": "did not open"})
        self.assertEqual(self.check([answer]), (1, "", "presenter is not up: did not open\n"))

    def test_a_link_that_has_to_be_there_and_is_not_is_1(self) -> None:
        answer = status(presenter=None)
        self.assertEqual(self.check([answer])[0], 0)
        self.assertEqual(self.check([answer], "--expect", "Live band, presenter"),
                         (1, "", "presenter is not up: not in the hub's status\n"))

    def test_the_links_get_their_time_with_one_login_that_ends(self) -> None:
        dead = status(presenter={"online": False})
        self.assertEqual(self.check([dead, dead, status()], "--wait", "60")[0], 0)
        self.assertEqual(FakeHub.seen, ["POST /api/login 200", *["GET /api/status 200"] * 3, "POST /api/logout 200"])

    def test_a_refused_login_is_2(self) -> None:
        self.assertEqual(self.check([status()], pin="1")[0], 2)

    def test_no_pin_is_2_without_a_word_to_the_hub(self) -> None:
        self.assertEqual(self.check([status()], pin="")[0], 2)
        self.assertEqual(FakeHub.seen, [])


if __name__ == "__main__":
    unittest.main()
