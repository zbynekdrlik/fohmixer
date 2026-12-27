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


def status(**changed: Any) -> dict[str, Any]:
    whole: dict[str, Any] = {
        "instances": [{"name": "band", "online": True, "last_error": None},
                      {"name": "master", "online": True, "last_error": None}],
        "presenter": {"online": True, "last_error": None},
        "companion": {"online": True, "last_error": None},
        "ableset": {"online": True, "last_error": None},
        "remote": {"https": {"serving": True, "bind_error": None, "cert_error": None},
                   "tunnel": {"ready_connections": 4, "error": None}},
    }
    return {**whole, **changed}


class Links(unittest.TestCase):
    def test_every_configured_link_is_looked_at(self) -> None:
        self.assertEqual(
            check.links(status()),
            dict.fromkeys(["Live band", "Live master", "presenter", "companion", "ableset", "https", "tunnel"]),
        )

    def test_a_dead_link_is_named_with_the_hubs_reason(self) -> None:
        found = check.links(status(presenter={"online": False, "last_error": "did not open"}))
        self.assertEqual({k: v for k, v in found.items() if v}, {"presenter": "did not open"})

    def test_a_link_not_known_yet_is_not_up(self) -> None:
        self.assertEqual(check.links(status(ableset={"online": None}))["ableset"], "not up")

    def test_a_live_the_https_and_the_tunnel_can_be_down(self) -> None:
        found = check.links(status(
            instances=[{"name": "band", "online": False, "last_error": "refused"}],
            remote={"https": {"serving": False, "bind_error": None, "cert_error": "expired"},
                    "tunnel": {"ready_connections": 0, "error": None}}))
        self.assertEqual(found["Live band"], "refused")
        self.assertEqual(found["https"], "expired")
        self.assertEqual(found["tunnel"], "not up")

    def test_a_link_without_its_table_is_not_looked_at(self) -> None:
        found = check.links(status(presenter=None, companion=None, ableset=None, remote=None))
        self.assertEqual(list(found), ["Live band", "Live master"])


class Hub(BaseHTTPRequestHandler):
    answers: ClassVar[list[dict[str, Any]]] = []

    def do_POST(self) -> None:
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.send_response(200 if body == {"pin": "4711"} else 401)
        self.send_header("Set-Cookie", "fohmixer=yes; HttpOnly; Path=/")
        self.end_headers()

    def do_GET(self) -> None:
        known = self.headers.get("Cookie") == "fohmixer=yes"
        self.send_response(200 if known else 401)
        self.end_headers()
        answer = self.answers.pop(0) if len(self.answers) > 1 else self.answers[0]
        self.wfile.write(json.dumps(answer).encode())

    def log_message(self, format: str, *args: Any) -> None:
        """Quiet."""


class Run(unittest.TestCase):
    def setUp(self) -> None:
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Hub)
        self.addCleanup(self.server.server_close)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.addCleanup(self.server.shutdown)
        self.hub = f"http://127.0.0.1:{self.server.server_port}"

    def check(self, answers: list[dict[str, Any]], pin: str = "4711", wait: str = "0") -> tuple[int, str, str]:
        Hub.answers = answers
        out, err = io.StringIO(), io.StringIO()
        with (mock.patch.dict(os.environ, {"ENG": pin}), mock.patch.object(check.time, "sleep"),
              contextlib.redirect_stdout(out), contextlib.redirect_stderr(err)):
            code = check.main(["--hub", self.hub, "--wait", wait])
        return code, out.getvalue(), err.getvalue()

    def test_all_up_is_0_and_one_line_with_the_names(self) -> None:
        code, out, err = self.check([status()])
        self.assertEqual((code, err), (0, ""))
        self.assertEqual(out, "every link is up: Live band, Live master, presenter, companion, ableset, https, tunnel\n")

    def test_a_dead_link_is_1_and_says_which(self) -> None:
        code, out, err = self.check([status(presenter={"online": False, "last_error": "did not open"})])
        self.assertEqual((code, out, err), (1, "", "presenter is not up: did not open\n"))

    def test_a_link_gets_its_time_to_come_up(self) -> None:
        code, _, err = self.check([status(presenter={"online": False}), status()], wait="60")
        self.assertEqual((code, err), (0, ""))

    def test_a_refused_login_is_2(self) -> None:
        self.assertEqual(self.check([status()], pin="1")[0], 2)

    def test_no_pin_is_2(self) -> None:
        self.assertEqual(self.check([status()], pin="")[0], 2)


if __name__ == "__main__":
    unittest.main()
