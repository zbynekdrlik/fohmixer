#!/usr/bin/env python3
"""The lock of an Ableton set (#346): who may work in it now.

dcontroller keeps it (its `docs/work-locks.md` is the contract): a person, the
sound engineer above all, takes it at once and without an end; an event of
the plan holds it by itself; a program takes it before it plays, measures or
changes anything in the set, looks at it before each step, and gives it back.

A tool holds it as a block, and looks before each write:

    with Held(*of_config(config, "band"), reason="the takes placed", minutes=30) as held:
        held.check()

A session does the same in steps of its own:

    python live_lock.py --url <address> state
    python live_lock.py --url <address> take --who <name> --locks band-live \\
        --reason "a song played" --minutes 20
    python live_lock.py --url <address> check --who <name> --locks band-live --until <until>
    python live_lock.py --url <address> give --lease <lease>

Everything that is not a plain yes is :class:`NotOurs`: no answer, an error,
an answer that does not read. The command then ends with 1.
"""

import argparse
import json
import sys
import time
import urllib.error
import urllib.request

# How long an answer may take: the look comes before every write.
ANSWER_S = 5.0


class NotOurs(Exception):
    """The set is not ours to work in, and why."""


def _ask(url, body=None):
    """``(status, answer)`` of a GET, or of a POST of ``body``."""
    data = None if body is None else json.dumps(body).encode()
    headers = {"content-type": "application/json", "accept": "application/json"}
    try:
        request = urllib.request.Request(url, data=data, headers=headers)
        with urllib.request.urlopen(request, timeout=ANSWER_S) as answer:
            status, raw = answer.status, answer.read()
    except urllib.error.HTTPError as e:
        with e:
            status, raw = e.code, e.read()
    except (OSError, ValueError) as e:
        raise NotOurs(f"the lock does not answer: {e}") from e
    try:
        read = json.loads(raw)
    except ValueError:
        read = None
    if not isinstance(read, dict):
        said = raw.decode(errors="replace")[:200]
        raise NotOurs(f"the lock's answer does not read (HTTP {status}): {said}")
    return status, read


def _when(until):
    if until is None:
        return "no end"
    return "to " + time.strftime("%H:%M", time.localtime(until))


def words(lock):
    """Who has ``lock``, in words."""
    name, state, holder = lock.get("name"), lock.get("state"), lock.get("holder")
    if state == "free":
        return f"{name}: free"
    if not isinstance(holder, dict):
        return f"{name}: {state}"
    reason = holder.get("reason")
    until = _when(holder.get("until"))
    return f"{name}: {state}, {holder.get('who')} ({reason}), {until}"


def states(url):
    """Every lock by its id."""
    status, answer = _ask(url)
    locks = answer.get("locks")
    if status != 200 or not isinstance(locks, list):
        raise NotOurs(f"the lock does not say who works there (HTTP {status})")
    try:
        return {lock["id"]: lock for lock in locks}
    except (KeyError, TypeError) as e:
        raise NotOurs(f"the lock's answer does not read: {e!r}") from e


def take(url, who, locks, reason, minutes):
    """Takes all of ``locks`` or none: ``(lease, until)``."""
    ask = {"locks": list(locks), "who": who, "reason": reason, "minutes": minutes}
    status, answer = _ask(f"{url}/take", ask)
    lease, until = answer.get("lease"), answer.get("until")
    if status == 200 and isinstance(lease, str) and isinstance(until, (int, float)):
        return lease, until
    raise NotOurs(str(answer.get("why") or answer.get("error") or f"HTTP {status}"))


def check(url, who, locks, until):
    """Raises unless each of ``locks`` is still ours by the hold that ends at
    ``until``: another run of ours has another end."""
    told = states(url)
    for lock_id in locks:
        lock = told.get(lock_id)
        if lock is None:
            raise NotOurs(f"there is no lock {lock_id!r}")
        holder = lock.get("holder")
        holder = holder if isinstance(holder, dict) else {}
        ours = (holder.get("who"), holder.get("until")) == (who, until)
        if lock.get("state") != "program" or not ours:
            raise NotOurs(f"not ours any more: {words(lock)}")


def give(url, lease):
    """Gives it back; whether it was still held."""
    status, answer = _ask(f"{url}/give", {"lease": lease})
    if status != 200 or not isinstance(answer.get("given"), bool):
        raise NotOurs(f"the lock was not given back (HTTP {status})")
    return answer["given"]


def of_config(config, instance):
    """``(url, who, [lock])`` of a Live instance by ``[lock]`` of the hub's
    config."""
    table = config.get("lock")
    if table is None:
        raise NotOurs("the config has no [lock] table: nobody says who works in the set")
    try:
        locks = [of["id"] for of in table["sets"] if of["instance"] == instance]
        url, who = table["url"].rstrip("/"), table["who"]
    except (KeyError, TypeError, AttributeError) as e:
        raise NotOurs(f"the config's [lock] does not read: {e!r}") from e
    if len(locks) != 1:
        raise NotOurs(f"the config's [lock] has no lock of the instance {instance!r}")
    return url, who, locks


class Held:
    """The locks while the block runs. They are given back at its end, also
    after a failure; one that cannot be given back ends by itself."""

    def __init__(self, url, who, locks, reason, minutes, say=print):
        self._url, self._who, self._locks = url, who, locks
        self._reason, self._minutes, self._say = reason, minutes, say
        self._lease = self._until = None

    def __enter__(self):
        ours = take(self._url, self._who, self._locks, self._reason, self._minutes)
        self._lease, self._until = ours
        self._say(f"the lock is ours {_when(self._until)}: {', '.join(self._locks)}")
        return self

    def check(self):
        """Raises :class:`NotOurs` when somebody else has one of them."""
        check(self._url, self._who, self._locks, self._until)

    def __exit__(self, *_error):
        try:
            give(self._url, self._lease)
        except NotOurs as e:
            self._say(f"{e}; it ends by itself, {_when(self._until)}")


def main(argv=None):
    parser = argparse.ArgumentParser(description="Who may work in an Ableton set (#346).")
    parser.add_argument("--url", required=True, help="the lock's address, up to /api/locks")
    does = parser.add_subparsers(dest="does", required=True)
    does.add_parser("state")
    taking, checking = does.add_parser("take"), does.add_parser("check")
    for one in (taking, checking):
        one.add_argument("--who", required=True, help="<owner>/<repo>")
        one.add_argument("--locks", required=True, help="their ids, with commas")
    taking.add_argument("--reason", required=True)
    taking.add_argument("--minutes", type=int, required=True)
    checking.add_argument("--until", type=int, required=True, help="as take printed it")
    does.add_parser("give").add_argument("--lease", required=True)
    args = parser.parse_args(argv)
    url = args.url.rstrip("/")
    try:
        if args.does == "state":
            for lock in states(url).values():
                print(words(lock))
        elif args.does == "take":
            ours = take(url, args.who, args.locks.split(","), args.reason, args.minutes)
            print(json.dumps(dict(zip(("lease", "until"), ours, strict=True))))
        elif args.does == "check":
            check(url, args.who, args.locks.split(","), args.until)
            print("ours")
        else:
            print("given back" if give(url, args.lease) else "it was over already")
    except NotOurs as e:
        print(f"live-lock: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
