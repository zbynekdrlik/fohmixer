#!/usr/bin/env python3
"""The hub's links after a deploy (#339): every one that is configured is up.

E2E and the hub's tests run against fakes at test addresses, so a link that
is dead on the site (Presenter's computer got another address on 22 December
2026) passes them all. The hub knows: this check asks it, after every deploy.

It logs in (once, and out again), reads `/api/status` and names each
configured link that is not up: every Live, Presenter, Companion, AbleSet,
every name served over HTTPS, the tunnel, and the hub's own faults in
following the stream's scene, in the instance link and in its login. A link
without its table on this hub is not in the status, so it cannot be missed
there: `--expect` names the ones that have to be (a table an install lost, a
tunnel not checked yet). The links get `--wait` seconds after the hub's start.

    ENG=<pin> python3 scripts/check_links.py --hub http://<address>:8480 \\
        --expect "Live band,Live master,Live mbc,presenter,companion,ableset,https,tunnel"

The PIN comes from the variable `ENG` only, never from an argument. The hub's
address and the reasons it prints are site data: never on a ticket
(`.claude/rules/public-repo-hygiene.md`). Exit 0: every link is up (one line
with their names); 1: one is not (one line each on stderr); 2: the hub did
not answer or refused the login.
"""
from __future__ import annotations

import argparse
import json
import os
import sys
import time
import urllib.request
from collections.abc import Mapping
from http.cookiejar import CookieJar
from typing import Any


def links(status: Mapping[str, Any]) -> dict[str, str | None]:
    """Each configured link's name and why it is not up (None: it is up)."""

    def why(up: bool, *reasons: object) -> str | None:
        if up:
            return None
        return next((str(r) for r in reasons if r), "not up")

    found: dict[str, str | None] = {}
    for instance in status.get("instances") or []:
        found[f"Live {instance['name']}"] = why(instance.get("online") is True, instance.get("last_error"))
    for key in ("presenter", "companion", "ableset"):
        if (link := status.get(key)) is not None:
            found[key] = why(link.get("online") is True, link.get("last_error"))
    # What a hub does for others: its own fault is its `error`.
    for key in ("follow", "link", "login"):
        if (part := status.get(key)) is not None:
            found[key] = why(not part.get("error"), part.get("error"))
    # The names served over HTTPS: the hub's own, AbleSet's, each site's.
    remote = status.get("remote") or {}
    served = [("https", remote.get("https"))]
    if (ableset := status.get("ableset")) is not None:
        served.append(("ableset's name", ableset.get("cert")))
    served += [(f"site {site['name']}", site.get("cert")) for site in status.get("sites") or []]
    for name, cert in served:
        if cert is not None:
            found[name] = why(cert.get("serving") is True, cert.get("bind_error"), cert.get("error"))
    if (tunnel := remote.get("tunnel")) is not None:
        found["tunnel"] = why(tunnel["ready_connections"] > 0, tunnel.get("error"))
    return found


class Hub:
    """The hub at `address`, with one login for the whole run."""

    def __init__(self, address: str, pin: str) -> None:
        self.address = address
        self.opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(CookieJar()))
        self.post("/api/login", {"pin": pin})

    def post(self, path: str, body: Mapping[str, str]) -> None:
        request = urllib.request.Request(
            f"{self.address}{path}",
            data=json.dumps(body).encode(),
            headers={"Content-Type": "application/json"},
        )
        with self.opener.open(request, timeout=10):
            pass

    def status(self) -> dict[str, Any]:
        with self.opener.open(f"{self.address}/api/status", timeout=10) as answer:
            status: dict[str, Any] = json.load(answer)
            return status


def down_after(hub: Hub, expected: list[str], wait: float) -> tuple[dict[str, str], list[str]]:
    """The links not up once `wait` seconds are over (none: as soon as all are up), and all that were looked at."""
    until = time.monotonic() + wait
    while True:
        found = links(hub.status())
        down = {name: reason for name, reason in found.items() if reason is not None}
        down |= {name: "not in the hub's status" for name in expected if name not in found}
        if not down or time.monotonic() >= until:
            return down, list(found)
        time.sleep(2)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Every configured link of the hub is up.")
    parser.add_argument("--hub", required=True, help="the hub's address, http://<address>:<port>")
    parser.add_argument("--expect", default="", help="names that have to be there, with commas between them")
    parser.add_argument("--wait", type=float, default=30.0, help="seconds the links get to come up")
    args = parser.parse_args(argv)
    pin = os.environ.get("ENG", "")
    if not pin:
        print("no PIN in ENG", file=sys.stderr)
        return 2
    expected = [name.strip() for name in args.expect.split(",") if name.strip()]
    try:
        hub = Hub(args.hub.rstrip("/"), pin)
        try:
            down, found = down_after(hub, expected, args.wait)
        finally:
            hub.post("/api/logout", {})
    except (OSError, ValueError) as error:  # URLError and HTTPError are OSErrors
        print(f"the hub's status was not read: {error}", file=sys.stderr)
        return 2
    for name, reason in down.items():
        print(f"{name} is not up: {reason}", file=sys.stderr)
    if down:
        return 1
    print(f"every link is up: {', '.join(found)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
