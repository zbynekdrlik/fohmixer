#!/usr/bin/env python3
"""The hub's links after a deploy (#339): every one that is configured is up.

E2E and the hub's tests run against fakes at test addresses, so a link that
is dead on the site (Presenter's computer got another address on 22 December
2026) passes them all. The hub knows: this check asks it, after every deploy.

It logs in, reads `/api/status` and names each configured link that is not
up: every Live, Presenter, Companion, AbleSet, the tunnel and the HTTPS
listener. A link without its table on this hub is not looked at. The links
get `--wait` seconds to come up after the hub's start.

    ENG=<pin> python3 scripts/check_links.py --hub http://<address>:8480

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
import urllib.error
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
    if (remote := status.get("remote")) is not None:
        https = remote["https"]
        found["https"] = why(https.get("serving") is True, https.get("bind_error"), https.get("cert_error"))
        if (tunnel := remote.get("tunnel")) is not None:
            found["tunnel"] = why(tunnel["ready_connections"] > 0, tunnel.get("error"))
    return found


def read_status(hub: str, pin: str) -> dict[str, Any]:
    """`/api/status` of the hub at `hub`, read with a login of its own."""
    opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(CookieJar()))
    login = urllib.request.Request(
        f"{hub}/api/login",
        data=json.dumps({"pin": pin}).encode(),
        headers={"Content-Type": "application/json"},
    )
    with opener.open(login, timeout=10):
        pass
    with opener.open(f"{hub}/api/status", timeout=10) as answer:
        status: dict[str, Any] = json.load(answer)
        return status


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Every configured link of the hub is up.")
    parser.add_argument("--hub", required=True, help="the hub's address, http://<address>:<port>")
    parser.add_argument("--wait", type=float, default=30.0, help="seconds the links get to come up")
    args = parser.parse_args(argv)
    pin = os.environ.get("ENG", "")
    if not pin:
        print("no PIN in ENG", file=sys.stderr)
        return 2
    until = time.monotonic() + args.wait
    while True:
        try:
            found = links(read_status(args.hub.rstrip("/"), pin))
        except (OSError, ValueError) as error:  # URLError and HTTPError are OSErrors
            print(f"the hub's status was not read: {error}", file=sys.stderr)
            return 2
        down = {name: reason for name, reason in found.items() if reason is not None}
        if not down:
            print(f"every link is up: {', '.join(found)}")
            return 0
        if time.monotonic() >= until:
            for name, reason in down.items():
                print(f"{name} is not up: {reason}", file=sys.stderr)
            return 1
        time.sleep(2)


if __name__ == "__main__":
    sys.exit(main())
