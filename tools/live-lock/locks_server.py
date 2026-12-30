"""A server that speaks the lock's contract (dcontroller's
`docs/work-locks.md`), for the tests of the tools that hold it. As a program
(the hub's tests, the E2E harness) it prints `READY <url>` and runs until its
stdin ends; `--port` binds that port again."""

import argparse
import contextlib
import json
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# Its clock stands still: a hold of n minutes ends at NOW + 60 n.
NOW = 1_798_456_860


class Locks:
    """What the server knows. ``program``: the holds of programs by lease;
    ``person``: the holds of persons by lock; ``event``: ``(from, to)`` of an
    event that has every set; ``asked``: the paths it was asked; ``answer``:
    ``(status, bytes)`` for everybody in place of its own."""

    def __init__(self, ids=("band-live", "master-live")):
        self.ids = ids
        self.program, self.person, self.asked = {}, {}, []
        self.event = None
        self.answer = None
        self.url = None

    def lock(self, lock_id):
        state, holder = "free", None
        for hold in self.program.values():
            if lock_id in hold["locks"]:
                state = "program"
                holder = {k: hold[k] for k in ("who", "reason", "since", "until")}
        if self.event is not None:
            since, until = self.event
            state = "event"
            holder = {"who": "service", "reason": "event", "since": since, "until": until}
        if lock_id in self.person:
            state, holder = "person", self.person[lock_id]
        name = lock_id.replace("-", " ")
        return {"id": lock_id, "name": name, "state": state, "holder": holder}

    def get(self):
        return 200, {"now": NOW, "locks": [self.lock(i) for i in self.ids]}

    def events(self):
        """`GET /api/events`, what is read of it: an event runs, also when
        a person has every set."""
        return 200, {"now": NOW, "stop": self.event is not None, "next": None, "unread": 0}

    def take(self, ask):
        for lock_id in ask["locks"]:
            lock = self.lock(lock_id)
            if lock["state"] != "free":
                who = lock["holder"]["who"]
                return 409, {"why": f"{lock['name']} is held by {who}", "lock": lock}
        lease = f"lease-{len(self.asked)}"
        until = NOW + 60 * ask["minutes"]
        self.program[lease] = {**ask, "since": NOW, "until": until}
        return 200, {"lease": lease, "until": until}

    def press(self, lock_id, who="sound engineer", by="tablet"):
        """A person takes it; one another person has stays theirs."""
        since = NOW + len(self.asked)
        hold = {"who": who, "reason": by, "since": since, "until": None}
        self.person.setdefault(lock_id, hold)

    def by_hand(self, ask):
        lock_id = ask["lock"]
        if ask["held"]:
            self.press(lock_id, ask["who"], ask["by"])
        elif self.lock(lock_id)["state"] != "person":
            return 409, f"{lock_id} is held by nobody"
        elif self.person[lock_id]["since"] != ask["since"]:
            return 409, f"{lock_id} is another hold by now"
        else:
            del self.person[lock_id]
        return self.get()

    def give(self, ask):
        return 200, {"given": self.program.pop(ask["lease"], None) is not None}


@contextlib.contextmanager
def serving(locks=None, port=0):
    """The :class:`Locks` behind ``.url`` while the block runs."""
    locks = locks or Locks()

    class Handler(BaseHTTPRequestHandler):
        def _send(self, status, answer):
            if locks.answer is not None:
                status, raw = locks.answer
            else:
                # Words are plain text there, everything else is JSON.
                raw = (answer if isinstance(answer, str) else json.dumps(answer)).encode()
            self.send_response(status)
            self.send_header("content-length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        def do_GET(self):
            locks.asked.append(self.path)
            plan = self.path == "/api/events"
            self._send(*(locks.events() if plan else locks.get()))

        def do_POST(self):
            locks.asked.append(self.path)
            ask = json.loads(self.rfile.read(int(self.headers["content-length"])))
            does = {"take": locks.take, "give": locks.give, "person": locks.by_hand}
            self._send(*does[self.path.removeprefix("/api/locks/")](ask))

        def log_message(self, *_args):
            """Nothing on the tests' output."""

    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    thread = threading.Thread(target=server.serve_forever, args=(0.01,))
    thread.start()
    locks.url = f"http://127.0.0.1:{server.server_port}/api/locks"
    try:
        yield locks
    finally:
        server.shutdown()
        thread.join()
        server.server_close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=0)
    with serving(port=parser.parse_args().port) as locks:
        print(f"READY {locks.url}", flush=True)
        sys.stdin.read()


if __name__ == "__main__":
    main()
