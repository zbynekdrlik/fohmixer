"""The E2E harness: two SimLive hosts, the hub, and a control API for the tests.

    python3 e2e/harness/harness.py --data DIR --layout FILE [--hub BINARY]
        [--http-port 8480] [--control-port 39190] [--band-port 39101]
        [--master-port 39102] [--meters-hz 30] [--log-dir DIR] [--link-port 0]
        [--public-name NAME --https-port PORT --tls-cert FILE --tls-key FILE]
        [--access-team TEAM --access-aud AUD --access-key FILE]
        [--fake-companion-port N | --companion HOST:PORT]
        [--fake-ableset-port N --ableset-name NAME --ableset-cert FILE
         --ableset-key FILE [--ableset-aud AUD]]
        [--fake-iem-port N --iem-url URL --iem-cert FILE --iem-key FILE
         [--iem-ancestors ORIGIN]] [--fake-presenter-port N]
        [--mbc-hub-port N [--mbc-port 39103] [--mbc-link-port 39196]
         [--mbc-lufs-port 39111] [--mixer BINARY [--mixer-port 39198]]]
        [--listen-port N]

It starts ``sim/host.py`` for ``band`` and ``master`` (the real FohMixer script on
SimLive), writes the hub's config and layout into the data folder, starts the hub
(when ``--hub`` is given), starts the impair proxy (#43, ``impair.py``) on
``--link-port`` in front of the hub's HTTP port (the Playwright projects open
the surface through it, so a test can stall, drop or block the page's link; a
process of its own, so the harness's work never holds the link) and
serves a small control API on 127.0.0.1 for the Playwright tests, which need
what only the harness can do:

    GET  /health                         {"ok": true}
    POST /host/<name>/line {"line": ...} a control line on the host's stdin
                                         (``stall``, ``rename``, ``listeners``, ``meter``,
                                         ``tuner``: a Tuner marker, #68);
                                         {"answer": <its answer line or null>}
    POST /host/<name>/restart            the host stopped (SIGTERM) and started
    POST /host/<name>/stop               the host stopped (SIGTERM), left stopped:
                                         Live not running (#178)
    POST /host/<name>/start {"site"}     a stopped host started again, with the
                                         test site, ``"empty"``: a Live with
                                         a new, empty set (#178), or ``"takes"``:
                                         the vocal takes' set (#299),
                                         ``"hall"``: a master set with a track
                                         for the hall (#344), or
                                         ``"mbc"`` and ``"mbc-swapped"``: the
                                         MBC set, and that set with its first
                                         two tracks the other way round (#329);
                                         a running host is restarted with it
    POST /hub/restart {"forget_logins"}  the hub stopped and started; with
                                         ``forget_logins`` it knows no login any
                                         more (its ``login/logins.json`` is gone)
    POST /hub/layout {"layout": {...}}   a new layout file (the hub picks it up)
    POST /hub/layout/reset               the original layout file back
    POST /hub/sectors {"doc": {...}}     a new sectors.json (#148; the hub polls it)
    POST /hub/sectors/reset              the empty sectors.json back (sectors off)
    POST /hub/colors {"doc": {...}}      a new colors.json (#164; the hub polls it)
    POST /hub/colors/reset               the empty colors.json back (every strip NONE)
    POST /hub/mute_alarms {"doc": {...}} a new mute_alarms.json (#188; the hub polls it)
    POST /hub/mute_alarms/reset          the empty mute_alarms.json back (no strip marked)
    POST /hub/mute_guards {"doc": {...}} a new mute_guards.json (#203; the hub polls it)
    POST /hub/mute_guards/reset          the empty mute_guards.json back (no strip guarded)
    POST /hub/scenes/reset               the empty scenes.json back (#207: no scene heard, no rule)
    GET  /hub/automation                 {"token": ...}: the FOH hub's automation token
                                         (#207, generated at start, stored with
                                         ``automation set-token``) for ``POST /api/scene``
    GET  /hub/events                     {"events": [...]}: every record of the
                                         hub's event log (#43, ``logs/events-*.jsonl``
                                         in the data folder), oldest day first
    GET  /sim/eq                         {"records": [...]}: what the hub's simulated
                                         window backend did (#71 PR E, ``eq-sim.jsonl``
                                         in the data folder: each take, touch with its
                                         phase and point, release), in order
    POST /sim/eq/clear                   those records forgotten
    POST /forensics/timeline {"from_ms", "to_ms", "key"}
                                         ``tools/forensics/timeline.py`` over the
                                         data folder's ``logs`` from ``from_ms`` to
                                         ``to_ms`` (epoch ms; ``key`` optional, its
                                         ``--key``), the report written to a
                                         temporary folder outside the repo:
                                         {"exit", "stdout", "stderr", "html": <the
                                         report, or null when none was written>}
    GET  /link                           the impair proxy's state: ``port``,
                                         ``connections``, ``held``, ``blocked``,
                                         ``stall_ms``, ``rate``, ``down_rate``
    POST /link/stall {"ms": <ms>}        both directions of every connection
                                         held for ``ms`` (a running stall is
                                         extended, never shortened)
    POST /link/drop                      every connection reset: {"dropped": n}
    POST /link/block {"on": <bool>}      new connections held (accepted, not
                                         passed on) until ``on`` is false
    POST /link/rate {"bytes_per_s": <n>} the pages' bytes to the hub at most
                                         ``n`` a second, first in first out (a
                                         slow link, #43 PR D; 0 lifts it)
    POST /link/down_rate {"bytes_per_s": <n>}
                                         the hub's bytes to the pages the same
                                         way (#71 PR J: the Pro-Q frames on a
                                         slow Wi-Fi; 0 lifts it)
    GET  /companion                      the fake Companion's state (#52,
                                         ``--fake-companion-port``): ``connections``,
                                         ``presses`` [{key, pressed, at}], ``down``,
                                         ``failing``; 404 without the fake
    POST /companion/down                 every connection closed, new ones closed
                                         at once (Companion away)
    POST /companion/up                   new connections served again
    POST /companion/fail {"on": <bool>}  presses answered ERROR, or OK again
    POST /companion/reset                up, not failing, presses and held keys
                                         forgotten, and the hub's ``[companion]``
                                         put back (the hub restarted) if
                                         ``/hub/companion`` removed it
    POST /companion/clear                the recorded presses forgotten
    POST /hub/companion {"on": <bool>}   the hub's config with or without
                                         ``[companion]``, and the hub restarted;
                                         {"companion": what it now holds}: false
                                         when no endpoint is configured
    GET  /ableset                        the fake AbleSet's state (#90,
                                         ``--fake-ableset-port``): ``port``, ``down``,
                                         ``sockets``, ``presses``, ``hits`` (each
                                         request, ``link`` true for the hub's own
                                         reads); 404 without the fake
    POST /ableset/down                   AbleSet stopped (a connect is refused)
    POST /ableset/up                     AbleSet listening again
    POST /ableset/clear                  the hits forgotten
    GET  /iem                            the fake iemmixer's state (#166,
                                         ``--fake-iem-port``): ``port``, ``loads``, ``hits``
    POST /iem/clear                      the hits forgotten
    GET  /presenter                      the fake Presenter's state (#90, the stage
                                         tab, ``--fake-presenter-port``): ``port``,
                                         ``down``, ``current``, ``sockets``, ``hits``
    POST /presenter/down                 Presenter stopped (a connect is refused)
    POST /presenter/up                   Presenter listening again
    POST /presenter/switch {"code": C}   the operator switches the stage to C in
                                         Presenter itself
    POST /presenter/clear                the hits forgotten
    POST /hub/iem {"on": <bool>}         the hub's config with or without ``[iem]``,
                                         and the hub restarted; {"iem": what it now
                                         holds}: false without ``--iem-url``
    POST /hub/takes {"on": <bool>}       the hub's config with or without
                                         ``[takes]`` (#299: the tracks of the site
                                         ``takes``, ``/host/band/start``), and the
                                         hub restarted; {"takes": what it now holds}
    POST /hub/happening {"on": <bool>}   the hub's config with or without
                                         ``[happening]`` (#334: the band's strips
                                         ``Vox 1`` for speech, ``Vocals`` for music,
                                         lufs.spec.ts's), and the hub restarted;
                                         {"happening": what it now holds}
    POST /hub/lock {"on": <bool>, "voice": <bool>}
                                         the hub's config with or without ``[lock]``
                                         (#346: a new server of the locks of the
                                         band's and the master's set,
                                         ``tools/live-lock/locks_server.py``), and
                                         the hub restarted; ``voice``: with
                                         ``[voice]`` on ``Hand4 #`` and ``Hand1 #``
                                         (#360), and ``[happening]``, which that
                                         needs; {"url": the server's address, null
                                         without}
    GET  /hub/voice                      the voice's recordings (#360): their names
    POST /lock {"event": [S, S] | null, "down": <bool>}
                                         an event from S to S (unix seconds) in both
                                         sets, or none; the server answering
                                         nothing readable
    POST /hub/review {"on": <bool>, "hall": <bool>}
                                         the hub's config with or without
                                         ``[review]`` and the test's recordings
                                         (#320, ``review_files.py``), and the hub
                                         restarted; ``hall``: with the track of the
                                         site ``hall`` that plays them in the hall
                                         (#344), and ``[happening]``, which that
                                         needs; {"review", "days"}
    POST /hub/trim {"files": {NAME: T}}  the hub's kept input trims (#319, its
                                         ``trim`` folder) replaced whole by these
                                         files while the hub is stopped, then the
                                         hub started ({} forgets them all)
    POST /dfb {"files": {NAME: {...}}}   what dfb's modules say (#364): each file
                                         of the hub's ``[dfb]`` folder with its
                                         ``state``, ``takes_db`` and ``fault``,
                                         written again with the time a few times
                                         a second; a module not named writes none
    POST /hub/ableset {"on": <bool>}     the hub's config with or without
                                         ``[ableset]``, and the hub restarted
                                         (also when it already was so: a
                                         restart with the same config);
                                         {"ableset": what it now holds}: false
                                         without ``--ableset-name``
    GET  /cdn-cgi/access/certs           the test Access key set (``--access-key``)

Remote access (#17): with ``--public-name`` the hub serves that name over HTTPS
on ``--https-port`` with the test certificate (put where the hub keeps it,
``tls/``); with ``--access-team`` internet requests need an Access JWT signed by
``--access-key`` (an RSA key made by ``openssl genrsa``), whose public half this
harness serves as the team's key set.

The Stream Deck (#52): with ``--fake-companion-port`` the harness starts
``fake_companion.py`` there (0: any free port) and the hub's config gets
``[companion]`` on it; with ``--companion HOST:PORT`` it names a real Companion
(the ``companion`` CI job) and starts no fake.

AbleSet's name (#90): with ``--fake-ableset-port`` the harness starts
``fake_ableset.py`` there (0: any free port); with ``--ableset-name`` and a
public name the hub's config gets ``[ableset]`` (that name, the fake as its
upstream, ``--ableset-aud`` as its Access audience) and the name's own
certificate (``--ableset-cert``, ``--ableset-key``) goes where the hub keeps
it, ``tls/<name>/``.

Presenter's stage (#90): with ``--fake-presenter-port`` the harness starts
``fake_presenter.py`` there (0: any free port) and the hub's config gets
``[presenter]`` with the fake's address.

iemmixer's page (#166): with ``--fake-iem-port`` the harness starts
``fake_iem.py`` there over TLS (``--iem-cert``, ``--iem-key``; 0: any free
port), its page's ``frame-ancestors`` being ``--iem-ancestors``; with
``--iem-url`` the hub's config gets ``[iem]`` of that address, which the
browser reaches directly: the hub proxies nothing of it.

The Pro-Q 4 screen (#71 PR E): the hub's config gets ``[eq] backend = "sim"``,
the simulated window backend, whose records the tests read through ``/sim/eq``.

The MBC hub (#184): with ``--mbc-hub-port`` (and ``--hub``) a third SimLive
host ``mbc`` (the MBC set, ``sim/fixtures/mbc-site.json``, its devices sending
to ``--mbc-lufs-port``) and a second hub on it (``<data>-mbc``: its own
config with ``[link]`` on ``127.0.0.1:<--mbc-link-port>``, its frame
``scripts/fohmixer-pc/mbc-frame.json``, the FOH hub's PIN store and pepper
copied, so the same engineer and MBC PINs log in; no ``sectors.json``, so it
seeds LU 6 + RU 6). The FOH hub's config gets ``mbc`` as a linked instance,
and one generated link secret goes to both with ``link set-secret``.

    POST /mbc-hub/stop                   the MBC hub stopped, left stopped
    POST /mbc-hub/start                  the MBC hub started again (a running
                                         one is left alone)
    POST /mbc-hub/smixer {"on": bool}    smixer in the MBC Live's place (#314),
                                         by the hub's own command, on a port
                                         where nothing answers; and Live again
    POST /mbc-hub/sectors {"doc": {...}} the MBC hub's sectors.json replaced (its
                                         page without sectors); the document it
                                         seeded is kept the first time
    POST /mbc-hub/sectors/restore        that kept document back

A mixer that is no Live (#379): with ``--mixer`` (the program of
``crates/fohmixer-desk``) and ``--mbc-hub-port`` the FOH hub can have ``mbc``
straight from it in the link's place, with its key and its strips' tags
(``mixer-strips.json``, the first two strips of the MBC set).

    POST /hub/mixer {"on": bool}         ``mbc`` from the mixer, which is started,
                                         or from the link again, the mixer
                                         stopped; the hub restarted; {"mixer":
                                         what it now has}
    POST /mixer/stop                     the mixer stopped, left stopped
    POST /mixer/start                    the mixer started again, as it was first
    GET  /mixer                          how its strips stand, by their ids
    GET  /mixer/window                   the plug-in whose window is open there
                                         ({"strip", "device"}), or null (#385)
    POST /mixer/strip {"id": I, "to": {...}}
                                         a strip moved at the mixer's own page:
                                         ``{"fader": dB}`` or ``{"mute": bool}``
    POST /mixer/plays {"because": S}     its sound off, for this reason, or on
                                         again (null)

Every process is stopped with SIGTERM and a bounded wait (spec I7). Prints
``HARNESS READY`` once everything answers; SIGTERM or SIGINT stops it all.
"""

import argparse
import base64
import datetime
import json
import math
import os
import queue
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import fake_ableset
import fake_companion
import fake_iem
import fake_presenter
import impair
import review_files

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
# The forensics tool's own local time text (#43): the window the harness asks
# for is the one the tool reads, so the two cannot drift apart.
sys.path.insert(0, os.path.join(REPO, "tools", "forensics"))
from timeline_read import local_text  # noqa: E402

sys.path.insert(0, os.path.join(REPO, "tools", "live-lock"))
import locks_server  # noqa: E402

# The key id of the test Access key.
ACCESS_KID = "e2e-kid"
# The route of the test Access key set.
CERTS_PATH = "/cdn-cgi/access/certs"
HOST = os.path.join(REPO, "sim", "host.py")
SITE = os.path.join(REPO, "sim", "fixtures", "test-site.json")
# The MBC set (#184) and the MBC hub's frame.
MBC_SITE = os.path.join(REPO, "sim", "fixtures", "mbc-site.json")
MBC_FRAME = os.path.join(REPO, "scripts", "fohmixer-pc", "mbc-frame.json")
# The stream's loudness readout (#184 PR C): the MBC frame's own, which the
# FOH hub's layout gets too while the MBC hub runs.
STREAM_READOUT = {
    "kind": "lufs_readout",
    "label": "STREAM LUFS",
    "target": -14,
    "binding": {"instance": "mbc", "anchor": {"kind": "ctrl", "id": "stream"}},
}
# What the MBC hub's data folder takes from the FOH hub's (#184): the PINs.
PIN_FILES = ("login/pins.json", "secrets/pepper.test", "secrets/pepper.dpapi")
# The sets a stopped host can start with again (#178): the test site, or a
# Live with a new, empty set (none of the layout's names resolve).
SITES = {
    "test": SITE,
    "empty": os.path.join(REPO, "sim", "fixtures", "empty-set.json"),
    "takes": os.path.join(REPO, "sim", "fixtures", "takes-site.json"),
    "hall": os.path.join(REPO, "sim", "fixtures", "hall-site.json"),
    "mbc": MBC_SITE,
}
# The MBC set with its first two tracks the other way round (#329), each with
# a volume of its own; written beside the logs when the MBC host starts.
MBC_SWAPPED = "mbc-swapped"


def swapped_site(folder):
    """The path of the set ``MBC_SWAPPED``, written into ``folder``."""
    with open(MBC_SITE, encoding="utf-8") as f:
        site = json.load(f)
    first, second = site["tracks"][:2]
    first["volume"], second["volume"] = 0.6, 0.3
    site["tracks"][:2] = [second, first]
    path = os.path.join(folder, f"{MBC_SWAPPED}.json")
    with open(path, "w", encoding="utf-8") as f:
        json.dump(site, f)
    return path


# The vocal takes' tracks on the site ``takes`` (#299).
TAKES_TABLE = """[takes]
instance = "band"
switch = "TAKES #"
pairs = [
    { vocal = "Vox 1", helper = "Vox 1 REC take" },
    { vocal = "Vox 2", helper = "Vox 2 REC take" },
]
"""
# What goes on in the hall (#334), by two loudness strips of lufs.spec.ts.
HAPPENING_TABLE = """[happening]
speech = [{ instance = "band", label = "Vox 1" }]
music = [{ instance = "band", label = "Vocals" }]
songs = "band"
"""


# The voices (#360): two microphones of the band's test set, and two of its
# mutes for the hall's.
VOICE_TABLE = """[voice]
instance = "band"
mics = [
    {{ instance = "band", track = "Hand4 #" }},
    {{ instance = "band", track = "Hand1 #" }},
]
folder = {folder}
min_free_gb = 0
events = "{events}"
silence = [
    {{ anchor = {{ kind = "return", name = "B-Main repro #" }} }},
    {{ anchor = {{ kind = "track", name = "Hand3 #" }} }},
]
"""


def lock_table(url):
    """Who works in the two sets (#346), as the server at ``url`` says."""
    sets = ", ".join(f'{{ instance = "{i}", id = "{i}-live" }}' for i in ("band", "master"))
    return f'[lock]\nurl = "{url}"\nwho = "band/mixer"\nsets = [{sets}]\n'


class LocksServer:
    """The server of the locks (#346) until :meth:`stop`."""

    def __init__(self):
        self._serving = locks_server.serving()
        self._locks = self._serving.__enter__()
        self.url = self._locks.url

    def put(self, event, down):
        """An event in both sets (``[from, to]``) or none (``None``), and
        whether the server answers nothing readable."""
        self._locks.event = event
        self._locks.answer = (500, b"restarting") if down else None

    def stop(self):
        self._serving.__exit__(None, None, None)


class DfbModules:
    """What dfb's modules write beside the hub (#364): each its small file in
    ``folder``, a few times a second, until :meth:`put` says otherwise."""

    EVERY_S = 0.3

    def __init__(self, folder):
        self.folder = folder
        self._say = {}
        self._put = threading.Lock()
        self._ended = threading.Event()
        os.makedirs(folder, exist_ok=True)
        self._thread = threading.Thread(target=self._write, name="dfb-modules", daemon=True)
        self._thread.start()

    def put(self, files):
        """``files``: a name's word (``state``, ``takes_db``, ``fault``); the
        files of no other module are left."""
        if any(os.path.basename(name) != name for name in files):
            raise BadRequest("/dfb wants plain file names")
        with self._put:
            for name in set(self._say) - set(files):
                os.remove(os.path.join(self.folder, name))
            self._say = dict(files)
            self._write_all()

    def _write_all(self):
        # Written beside the folder: the hub never reads half a file.
        part = self.folder + ".part"
        for name, word in self._say.items():
            with open(part, "w", encoding="utf-8") as f:
                json.dump({"at": time.time(), **word}, f)
            os.replace(part, os.path.join(self.folder, name))

    def _write(self):
        while not self._ended.wait(self.EVERY_S):
            with self._put:
                self._write_all()

    def stop(self):
        self._ended.set()
        self._thread.join()


TIMELINE = os.path.join(REPO, "tools", "forensics", "timeline.py")
# The longest a timeline run may take (it reads the window's day files only).
TIMELINE_S = 120
READY_S = 20.0
STOP_S = 10.0
ANSWER_S = 5.0
# The control lines a host answers, and the prefix of each answer.
ANSWERS = {
    "rename": "RENAMED",
    "listeners": "LISTENERS",
    "meter": "METER",
    "tuner": "TUNER",
    "trimdev": "TRIMDEV",
    # #364: dfb's module and a Gate (dfb.spec.ts).
    "dfbdev": "DFBDEV",
    "delete-track": "DELETED",
    # #140 PR 3c (autotune.spec.ts): a locator, the playhead, another
    # writer's parameter (or a Max map's hold), Live's setter count.
    "cue": "CUE",
    "song": "SONG",
    "param": "PARAM",
    "sets": "SETS",
    # PR #150 review K1: a Sections key clip.
    "clip": "CLIP",
    # #151: SimLive's Max for Live devices and their readings (lufs.spec.ts).
    "maxdev": "MAXDEV",
    "lufs": "LUFS",
    "level": "LEVEL",
    "flood": "FLOOD",
    # #210: SimLive's Listen devices and their tone (listen.spec.ts).
    "listendev": "LISTENDEV",
    "tone": "TONE",
    "streamed": "STREAMED",
}


def hub_config(
    http_port,
    band_port,
    master_port,
    remote=None,
    companion=None,
    ableset=None,
    lufs_port=None,
    iem=None,
    presenter=None,
    mbc_link=None,
    listen=None,
    takes=False,
    review=None,
    happening=False,
    lock=None,
    voice=None,
    dfb=None,
    mbc_mixer=None,
):
    """The hub's ``fohmixer-hub.toml`` for the two hosts (layout polled fast) and
    the Pro-Q 4 screen on the simulated window backend (#71 PR E), with the
    Stream Deck's ``[companion]`` on ``companion`` (host, port) when given (#52),
    then the remote-access tables of ``remote`` (``name``, ``https_port``, and
    ``team``, ``aud``, ``jwks_url`` for ``[access]``) when given, and
    ``[ableset]`` of ``ableset`` (``name``, ``upstream``, ``aud``) beside a
    ``[tls]`` name (#90), ``[lufs]`` on ``lufs_port`` when given (#151:
    the LUFS devices' UDP port, where both hosts' SimLive devices send), and
    ``[iem]`` of ``iem``, its page's address, when given (#166), and
    ``[presenter]`` of ``presenter``, its server's address (#90), and the
    linked instance ``mbc`` at ``mbc_link`` (``ws://host:port``) when given
    (#184), and ``[listen]`` on ``listen`` (its port) when given (#210: the
    band host's SimLive Listen devices; they ask this hub's ``http_port``
    whether they are selected), and ``[takes]`` for the site ``takes`` when
    asked (#299), and ``review``, the text of ``[review]`` (#320), and
    ``[happening]`` when asked (#334), and ``[lock]`` of ``lock``, its
    server's address (#346), and ``[voice]`` with its recordings in the folder
    ``voice`` (#360; an event runs as the locks' server says), and ``[dfb]``
    with the modules' files in the folder ``dfb`` (#364); ``mbc`` is the mixer at
    ``mbc_mixer`` (``http://host:port``) when given, no linked Live (#379)."""
    text = (
        f"http_port = {http_port}\n"
        'layout = "layout.json"\n'
        "layout_poll_ms = 200\n"
        "[[instances]]\n"
        'name = "band"\n'
        f"port = {band_port}\n"
        "[[instances]]\n"
        'name = "master"\n'
        f"port = {master_port}\n"
    )
    if mbc_mixer:
        text += f'[[instances]]\nname = "mbc"\nmixer = "{mbc_mixer}"\n'
    elif mbc_link:
        text += f'[[instances]]\nname = "mbc"\nlink = "{mbc_link}"\n'
    text += '[eq]\nbackend = "sim"\n'
    if dfb:
        text += f"[dfb]\nfolder = {json.dumps(dfb)}\n"
    if lufs_port is not None:
        text += f"[lufs]\nport = {lufs_port}\n"
    if listen:
        text += f"[listen]\nport = {listen}\n"
    if companion:
        host, port = companion
        text += f'[companion]\nhost = "{host}"\nport = {port}\n'
    remote = remote or {}
    if remote.get("name"):
        text += f'[tls]\nname = "{remote["name"]}"\nport = {remote["https_port"]}\n'
    if remote.get("team"):
        text += (
            f'[access]\nteam_domain = "{remote["team"]}"\naud = ["{remote["aud"]}"]\n'
            f'jwks_url = "{remote["jwks_url"]}"\n'
        )
    if ableset and remote.get("name"):
        text += f'[ableset]\nname = "{ableset["name"]}"\nupstream = "{ableset["upstream"]}"\n'
        if ableset.get("aud"):
            text += f'access_aud = ["{ableset["aud"]}"]\n'
    if iem:
        text += f'[iem]\nurl = "{iem}"\n'
    if presenter:
        text += f'[presenter]\nurl = "{presenter}"\n'
    if takes:
        text += TAKES_TABLE
    if review:
        text += review
    if happening:
        text += HAPPENING_TABLE
    if lock:
        text += lock_table(lock)
    if voice:
        events = lock.replace("/api/locks", "/api/events")
        text += VOICE_TABLE.format(folder=json.dumps(voice), events=events)
    return text


def with_stream_readout(layout):
    """``layout`` with the stream's readout (``STREAM_READOUT``) appended to
    its ``global`` (#184 PR C: the FOH hub's layout while the MBC hub runs,
    as the deploy adds it to the FOH frame)."""
    out = dict(layout)
    out["global"] = [*layout.get("global", []), STREAM_READOUT]
    return out


def mbc_hub_config(http_port, mbc_port, link_port, lufs_port):
    """The MBC hub's ``fohmixer-hub.toml`` (#184): its one local instance
    ``mbc``, the instance link on ``127.0.0.1:<link_port>``, its own LUFS
    listener, the layout polled fast, and Listen off (#210: its default port
    is the FOH hub's and, here, the MBC hub's own LUFS port), and claps off
    (#220: its ports are the FOH hub's)."""
    return (
        f"http_port = {http_port}\n"
        'layout = "layout.json"\n'
        "layout_poll_ms = 200\n"
        "[[instances]]\n"
        'name = "mbc"\n'
        f"port = {mbc_port}\n"
        f"[lufs]\nport = {lufs_port}\n"
        "[listen]\nport = 0\n"
        "[claps]\nport = 0\ndevice_port = 0\n"
        f'[link]\nlisten = "127.0.0.1:{link_port}"\ninstance = "mbc"\n'
    )


def automation_token():
    """One new automation token (#207): 43 URL-safe characters."""
    return secrets.token_urlsafe(32)


def store_automation_token(binary, data, token):
    """``fohmixer-hub automation set-token`` into the data folder ``data``;
    the token only on its stdin (never argv, never printed)."""
    env = dict(os.environ, FOHMIXER_DATA=data)
    done = subprocess.run(
        [binary, "automation", "set-token"],
        input=token + "\n",
        env=env,
        text=True,
        capture_output=True,
        timeout=30,
    )
    if done.returncode != 0:
        raise RuntimeError(f"automation set-token: exit {done.returncode}: {done.stderr.strip()}")


def link_secret_line():
    """One new link secret (#184): 32 random bytes, a line of base64."""
    return base64.b64encode(os.urandom(32)).decode() + "\n"


def store_mixer_key(binary, data, instance, key):
    """``fohmixer-hub mixer set-key <instance>`` into the data folder ``data``
    (#379); the key only on its stdin (never argv, never printed)."""
    env = dict(os.environ, FOHMIXER_DATA=data)
    done = subprocess.run(
        [binary, "mixer", "set-key", instance],
        input=key + "\n",
        env=env,
        text=True,
        capture_output=True,
        timeout=30,
    )
    if done.returncode != 0:
        raise RuntimeError(f"mixer set-key: exit {done.returncode}: {done.stderr.strip()}")


def store_link_secret(binary, data, line):
    """``fohmixer-hub link set-secret`` into the data folder ``data``; the
    secret only on its stdin (never argv, never printed)."""
    env = dict(os.environ, FOHMIXER_DATA=data)
    done = subprocess.run(
        [binary, "link", "set-secret"],
        input=line,
        env=env,
        text=True,
        capture_output=True,
        timeout=30,
    )
    if done.returncode != 0:
        raise RuntimeError(f"link set-secret: exit {done.returncode}: {done.stderr.strip()}")


def replace_doc(path, doc, kept):
    """Writes ``doc`` to ``path`` whole (a hand edit the hub polls, as
    ``write_sectors``) and returns the document to restore later: ``kept``
    when there is one, else the file as it was (#184: the MBC hub's seeded
    sectors)."""
    if kept is None:
        with open(path, encoding="utf-8") as f:
            kept = json.load(f)
    with open(path + ".tmp", "w", encoding="utf-8") as f:
        json.dump(doc, f, indent=1)
    os.replace(path + ".tmp", path)
    return kept


def copy_pins(src, dst):
    """The PIN files of the FOH hub's data folder into the MBC hub's (#184):
    the same engineer and MBC PINs on both; the ones that exist only."""
    for name in PIN_FILES:
        path, to = os.path.join(src, name), os.path.join(dst, name)
        if os.path.exists(path):
            os.makedirs(os.path.dirname(to), exist_ok=True)
            shutil.copyfile(path, to)


def b64url(data):
    """Unpadded base64url (JWK numbers)."""
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def access_jwks(key_file):
    """The Access key set of the RSA key in ``key_file``: its modulus and
    exponent read by ``openssl rsa`` (the E2E job's keys come from ``openssl
    genrsa``: exponent 65537)."""

    def openssl(*args):
        return subprocess.run(
            ["openssl", "rsa", "-in", key_file, "-noout", *args],
            check=True,
            capture_output=True,
            text=True,
        ).stdout

    modulus = openssl("-modulus").strip().split("=", 1)[1]
    exponent = int(openssl("-text").split("publicExponent:", 1)[1].split()[0])
    return {
        "keys": [
            {
                "kid": ACCESS_KID,
                "kty": "RSA",
                "alg": "RS256",
                "use": "sig",
                "n": b64url(bytes.fromhex(modulus)),
                "e": b64url(exponent.to_bytes((exponent.bit_length() + 7) // 8, "big")),
            }
        ]
    }


def event_records(data):
    """Every record of the hub's event log in the data folder ``data``: the day
    files ``logs/events-YYYY-MM-DD.jsonl`` in date order, each line one JSON
    object (a line cut short by a write in progress is left out)."""
    logs = os.path.join(data, "logs")
    if not os.path.isdir(logs):
        return []
    days = sorted(n for n in os.listdir(logs) if n.startswith("events-") and n.endswith(".jsonl"))
    records = []
    for name in days:
        with open(os.path.join(logs, name), encoding="utf-8") as f:
            for line in f:
                try:
                    records.append(json.loads(line))
                except json.JSONDecodeError:
                    continue
    return records


# The simulated window backend's record file in the data folder (#71 PR E,
# the hub's ``plugwin::sim::RECORD_FILE``).
SIM_EQ = "eq-sim.jsonl"


def sim_eq_records(data):
    """What the hub's simulated window backend recorded in the data folder
    ``data``: one JSON object a line, in order (a line cut short by a write in
    progress is left out); none before its first record."""
    path = os.path.join(data, SIM_EQ)
    if not os.path.exists(path):
        return []
    records = []
    with open(path, encoding="utf-8") as f:
        for line in f:
            try:
                records.append(json.loads(line))
            except json.JSONDecodeError:
                continue
    return records


def clear_sim_eq(data):
    """Forgets the simulated window backend's records (the hub appends to the
    file line by line, opening it each time)."""
    path = os.path.join(data, SIM_EQ)
    if os.path.exists(path):
        with open(path, "w", encoding="utf-8"):
            pass


class BadRequest(Exception):
    """A control request whose body does not say what to do (answered 400)."""


def stall_ms(body):
    """The ``ms`` of a ``/link/stall`` body: a finite number of milliseconds, 0
    or more (JSON's ``Infinity`` would hold the proxy for every later test)."""
    ms = body.get("ms")
    finite = isinstance(ms, (int, float)) and not isinstance(ms, bool) and math.isfinite(ms)
    if not finite or ms < 0:
        raise BadRequest(f'/link/stall wants {{"ms": <0 or more>}}, not {body!r}')
    return ms


def block_on(body):
    """The ``on`` of a ``/link/block`` body: true or false."""
    on = body.get("on")
    if not isinstance(on, bool):
        raise BadRequest(f'/link/block wants {{"on": true|false}}, not {body!r}')
    return on


def rate_of(body, route="/link/rate"):
    """The ``bytes_per_s`` of a ``/link/rate`` or ``/link/down_rate`` body: a
    finite number, 0 or more (0 lifts the limit)."""
    rate = body.get("bytes_per_s")
    finite = isinstance(rate, (int, float)) and not isinstance(rate, bool) and math.isfinite(rate)
    if not finite or rate < 0:
        raise BadRequest(f'{route} wants {{"bytes_per_s": <0 or more>}}, not {body!r}')
    return rate


def timeline_window(body):
    """The ``from_ms``, ``to_ms`` and ``key`` of a ``/forensics/timeline``
    body: finite epoch ms, and a text or nothing."""
    want = '/forensics/timeline wants {"from_ms": <ms>, "to_ms": <ms>, "key": <text, optional>}'
    if not isinstance(body, dict):
        raise BadRequest(f"{want}, not {body!r}")
    window = []
    for name in ("from_ms", "to_ms"):
        ms = body.get(name)
        if isinstance(ms, bool) or not isinstance(ms, (int, float)) or not math.isfinite(ms):
            raise BadRequest(f"{want}, not {body!r}")
        window.append(ms)
    key = body.get("key")
    if key is not None and not isinstance(key, str):
        raise BadRequest(f"{want}, not {body!r}")
    return window[0], window[1], key


def forensics_timeline(data, body):
    """Runs ``tools/forensics/timeline.py`` over the event log of the data
    folder ``data`` for the window of ``body`` (``timeline_window``); the
    report goes to a temporary folder outside the repo (the tool refuses a
    git checkout) and is read back. Its exit code, stdout, stderr and the
    report (None when it wrote none)."""
    start, end, key = timeline_window(body)
    with tempfile.TemporaryDirectory(prefix="fohmixer-timeline-") as folder:
        out = os.path.join(folder, "report.html")
        command = [sys.executable, TIMELINE, "--events", os.path.join(data, "logs")]
        command += ["--from", local_text(start), "--to", local_text(end)]
        if key is not None:
            command += ["--key", key]
        command += ["--out", out]
        done = subprocess.run(
            command,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=TIMELINE_S,
            check=False,
        )
        report = None
        if os.path.exists(out):
            with open(out, encoding="utf-8") as f:
                report = f.read()
    # The tool's stdout and stderr never hold a key; the report does.
    print(f"harness: timeline exit {done.returncode} {done.stderr.strip()}".rstrip(), flush=True)
    return {"exit": done.returncode, "stdout": done.stdout, "stderr": done.stderr, "html": report}


def expected_answer(line):
    """The answer prefix a control line waits for, or None."""
    words = line.split()
    return ANSWERS.get(words[0]) if words else None


def stop_process(proc, what):
    """SIGTERM and a bounded wait: the only way a process is stopped (spec I7)."""
    if proc.poll() is not None:
        return proc.returncode
    proc.send_signal(signal.SIGTERM)
    try:
        return proc.wait(STOP_S)
    except subprocess.TimeoutExpired:
        raise RuntimeError(f"{what} did not stop within {STOP_S} s") from None


def on_of(body, route):
    """The ``on`` of a body: true or false."""
    on = body.get("on")
    if not isinstance(on, bool):
        raise BadRequest(f'{route} wants {{"on": true|false}}, not {body!r}')
    return on


def code_of(body):
    """The ``code`` of a body: a layout code (word characters and ``-``)."""
    code = body.get("code")
    if not isinstance(code, str) or not code or not code.replace("-", "").isalnum():
        raise BadRequest(f'/presenter/switch wants {{"code": "<layout code>"}}, not {body!r}')
    return code


def companion_of(args, fake):
    """The hub's ``[companion]`` endpoint (#52): ``--companion HOST:PORT`` (a
    real Companion), else the fake's port on 127.0.0.1, else none."""
    if args.companion and args.fake_companion_port is not None:
        raise SystemExit("--companion and --fake-companion-port are exclusive")
    if args.companion:
        host, _, port = args.companion.rpartition(":")
        if not host or not port.isdigit():
            raise SystemExit(f"--companion {args.companion!r}: HOST:PORT")
        return host, int(port)
    if fake is not None:
        return "127.0.0.1", fake.port
    return None


def ableset_of(args, fake):
    """``[ableset]`` (#90): ``--ableset-name`` with the fake as its upstream,
    else none."""
    if not args.ableset_name:
        return None
    if fake is None:
        raise SystemExit("--ableset-name needs --fake-ableset-port")
    return {
        "name": args.ableset_name,
        "upstream": f"http://127.0.0.1:{fake.port}",
        "aud": args.ableset_aud,
    }


def keep_cert(cert, key, folder):
    """A certificate and its key into ``folder``, as the hub keeps one (#321:
    one file, sealed on Windows only)."""
    os.makedirs(folder, exist_ok=True)
    with open(os.path.join(folder, "certificate.sealed"), "wb") as kept:
        for part in (cert, key):
            with open(part, "rb") as pem:
                kept.write(pem.read())


class Host:
    """One ``sim/host.py`` process with its stdin and stdout lines."""

    def __init__(self, name, port, meters_hz, log_dir, lufs_port=None, site=SITE, listen=None):
        self.name = name
        self.port = port
        self.meters_hz = meters_hz
        self.lufs_port = lufs_port
        # #210: the hub's Listen port and its HTTP port, where the devices
        # ask whether they are selected.
        self.listen = listen
        self.log_dir = os.path.join(log_dir, f"host-{name}")
        os.makedirs(self.log_dir, exist_ok=True)
        self.lock = threading.Lock()
        self.proc = None
        self.lines = None
        self.site = site
        self.start()

    def start(self):
        stderr = open(os.path.join(self.log_dir, "stderr.log"), "a", encoding="utf-8")
        self.proc = subprocess.Popen(
            [
                sys.executable,
                HOST,
                "--port",
                str(self.port),
                "--instance",
                self.name,
                "--site",
                self.site,
                "--meters-hz",
                str(self.meters_hz),
                "--log-dir",
                self.log_dir,
                *(["--lufs-port", str(self.lufs_port)] if self.lufs_port else []),
                *(["--listen-port", str(self.listen)] if self.listen else []),
            ],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=stderr,
            text=True,
        )
        stderr.close()
        self.lines = queue.Queue()
        threading.Thread(target=self._pump, args=(self.proc, self.lines), daemon=True).start()
        line = self._next(READY_S)
        if line is None or not line.startswith("READY "):
            raise RuntimeError(f"host {self.name} did not start: {line!r}")
        self.port = int(line.split()[1])

    @staticmethod
    def _pump(proc, lines):
        for line in proc.stdout:
            lines.put(line.strip())

    def _next(self, timeout):
        try:
            return self.lines.get(timeout=timeout)
        except queue.Empty:
            return None

    def line(self, text):
        """Writes a control line; the host's answer when the line has one."""
        with self.lock:
            prefix = expected_answer(text)
            self.proc.stdin.write(text.strip() + "\n")
            self.proc.stdin.flush()
            if prefix is None:
                return None
            deadline = time.monotonic() + ANSWER_S
            while time.monotonic() < deadline:
                answer = self._next(deadline - time.monotonic())
                if answer is not None and answer.startswith(prefix + " "):
                    return answer
            raise RuntimeError(f"host {self.name}: no {prefix} answer to {text!r}")

    def restart(self):
        with self.lock:
            self.stop()
            self.start()

    def halt(self):
        """Stops the host and leaves it stopped (a stopped one stays so)."""
        with self.lock:
            self.stop()

    def resume(self, site):
        """Starts the host again on ``site`` (a key of ``SITES``), stopping it
        first when it runs."""
        if site not in SITES:
            raise BadRequest(f"/host/<name>/start wants a site of {sorted(SITES)}, not {site!r}")
        with self.lock:
            self.stop()
            self.site = SITES[site]
            self.start()

    def stop(self):
        stop_process(self.proc, f"host {self.name}")
        self.proc.stdin.close()
        self.proc.stdout.close()


class Hub:
    """The hub binary on the data folder, its output in a log file."""

    def __init__(self, binary, data, http_port, log_dir, log_name="hub.log"):
        self.binary = binary
        self.data = data
        self.http_port = http_port
        self.log = os.path.join(log_dir, log_name)
        self.proc = None
        self.start()

    def start(self):
        env = dict(os.environ, FOHMIXER_DATA=self.data, PORT=str(self.http_port))
        env.setdefault("RUST_LOG", "info")
        with open(self.log, "a", encoding="utf-8") as log:
            self.proc = subprocess.Popen(
                [self.binary], env=env, stdout=log, stderr=subprocess.STDOUT
            )
        url = f"http://127.0.0.1:{self.http_port}/api/version"
        deadline = time.monotonic() + READY_S
        while time.monotonic() < deadline:
            if self.proc.poll() is not None:
                raise RuntimeError(f"the hub exited with {self.proc.returncode}")
            try:
                with urllib.request.urlopen(url, timeout=1):
                    return
            except (urllib.error.URLError, OSError):
                time.sleep(0.1)
        raise RuntimeError("the hub did not answer")

    def restart(self, forget_logins, between=None):
        """Stops and starts the hub; ``between`` runs while it is stopped."""
        stop_process(self.proc, "the hub")
        if between is not None:
            between()
        if forget_logins:
            logins = os.path.join(self.data, "login", "logins.json")
            if os.path.exists(logins):
                os.remove(logins)
        self.start()

    def stop(self):
        stop_process(self.proc, "the hub")


# The tags of the mixer's strips (#379): the first two of the MBC set, the
# second with dfb's module (#385), and the sound as sent for STREAM LUFS.
MIXER_STRIPS = {
    "mbc": {
        "strip:hand-1": '"Hand 1" +G:MBC:1 +LUFS',
        "strip:hand-2": '"Hand 2" +G:MBC:2 +DFB:7',
        "stream": "+CTRL:stream",
    }
}


class Mixer:
    """The mixer that is no Live (#379): ``crates/fohmixer-desk``, its output in
    a log file."""

    def __init__(self, binary, port, log_dir):
        self.binary = binary
        self.url = f"http://127.0.0.1:{port}"
        self.key = secrets.token_hex(24)
        self.log = os.path.join(log_dir, "mixer.log")
        self.proc = None

    def start(self):
        """Started (a running one is left alone), and it answers."""
        if self.proc is not None and self.proc.poll() is None:
            return
        port = self.url.rpartition(":")[2]
        with open(self.log, "a", encoding="utf-8") as log:
            self.proc = subprocess.Popen(
                [self.binary, port],
                stdin=subprocess.PIPE,
                stdout=log,
                stderr=subprocess.STDOUT,
                text=True,
            )
        # Left open: the mixer ends with it, also when the harness dies.
        self.proc.stdin.write(self.key + "\n")
        self.proc.stdin.flush()
        deadline = time.monotonic() + READY_S
        while time.monotonic() < deadline:
            if self.proc.poll() is not None:
                raise RuntimeError(f"the mixer exited with {self.proc.returncode}")
            try:
                self.strips()
                return
            except (urllib.error.URLError, OSError):
                time.sleep(0.05)
        raise RuntimeError("the mixer did not answer")

    def strips(self):
        """How its strips stand, by their ids."""
        return self.get("/strips")

    def window(self):
        """The plug-in whose window is open there (#385), or none."""
        return self.get("/window")

    def get(self, path):
        with urllib.request.urlopen(f"{self.url}{path}", timeout=ANSWER_S) as answer:
            return json.load(answer)

    def change(self, strip, to):
        """A strip moved at the mixer's own page."""
        self.post(f"/strips/{strip}", to)

    def plays(self, because):
        """Its sound off, for this reason, or on again (none)."""
        self.post("/plays", {"because": because})

    def post(self, path, body):
        request = urllib.request.Request(
            f"{self.url}{path}",
            data=json.dumps(body).encode(),
            headers={"Content-Type": "application/json"},
        )
        with urllib.request.urlopen(request, timeout=ANSWER_S):
            pass

    def stop(self):
        if self.proc is not None:
            stop_process(self.proc, "the mixer")
            self.proc.stdin.close()


# The sectors document the hub starts with (#148): no layout, sectors off.
SECTORS_EMPTY = {"rev": 0, "sectors": {}}

# The strips' colours the hub starts with (#164): none, every strip NONE.
COLORS_EMPTY = {"colors": {}}

# The mute alarm's marks the hub starts with (#188): no strip marked.
MUTE_ALARMS_EMPTY = {"mute_alarms": {}}

# The mute guard's marks the hub starts with (#203): no strip guarded by the
# tablet (the layout's own guards still hold).
MUTE_GUARDS_EMPTY = {"mute_guards": {}}
SCENES_EMPTY = {"known": [], "rules": {}}


class Harness:
    """The hosts, the hub and the layout file the control API acts on."""

    def __init__(self, args):
        self.data = os.path.abspath(args.data)
        self.layout = os.path.abspath(args.layout)
        os.makedirs(self.data, exist_ok=True)
        log_dir = os.path.abspath(args.log_dir or self.data)
        os.makedirs(log_dir, exist_ok=True)
        self.hosts = {}
        self.lufs_port = args.lufs_port
        # #210: Listen's port, the band host's devices only (they ask the FOH
        # hub's HTTP port whether they are selected); none when not given.
        self.listen = args.listen_port or None
        self.hosts["band"] = Host(
            "band",
            args.band_port,
            args.meters_hz,
            log_dir,
            args.lufs_port,
            listen=self.listen,
        )
        self.hosts["master"] = Host(
            "master", args.master_port, args.meters_hz, log_dir, args.lufs_port
        )
        # The MBC hub (#184): its host on the MBC set, its data folder and
        # its link.
        self.mbc = args.mbc_hub_port is not None and args.hub is not None
        self.mbc_link_port = args.mbc_link_port
        self.mbc_hub = None
        self.mbc_data = None
        self.mbc_sectors_kept = None
        # #379: a mixer that is no Live, in the link's place while it is on.
        self.mixer = (
            Mixer(args.mixer, args.mixer_port, log_dir) if self.mbc and args.mixer else None
        )
        self.mixer_on = False
        if self.mbc:
            SITES[MBC_SWAPPED] = swapped_site(log_dir)
            self.hosts["mbc"] = Host(
                "mbc", args.mbc_port, args.meters_hz, log_dir, args.mbc_lufs_port, MBC_SITE
            )
        self.jwks = access_jwks(args.access_key) if args.access_key else None
        remote = {
            "name": args.public_name,
            "https_port": args.https_port,
            "team": args.access_team,
            "aud": args.access_aud,
            "jwks_url": f"http://127.0.0.1:{args.control_port}{CERTS_PATH}",
        }
        if args.public_name:
            keep_cert(args.tls_cert, args.tls_key, os.path.join(self.data, "tls"))
        self.remote = remote
        self.ableset_fake = None
        if args.fake_ableset_port is not None:
            self.ableset_fake = fake_ableset.Child(args.fake_ableset_port)
            self.ableset_fake.start()
        self.ableset = ableset_of(args, self.ableset_fake)
        self.iem_fake = fake_iem_of(args)
        if self.iem_fake is not None:
            self.iem_fake.start()
        self.iem = args.iem_url
        self.iem_on = self.iem is not None
        # [takes] (#299): off until a test asks for it.
        self.takes_on = False
        # [review] (#320): off, and no recording, until a test asks for it.
        self.review_on = False
        # Its `hall` (#344), which needs [happening].
        self.hall_on = False
        # [happening] (#334): off until a test asks for it.
        self.happening_on = False
        # [lock] (#346): no server of the locks until a test asks for it.
        self.locks = None
        # [voice] (#360): off until a test asks for it with the locks.
        self.voice_on = False
        # [dfb] (#364): always, its modules silent until a test says a word.
        self.dfb = DfbModules(os.path.join(self.data, "dfb"))
        self.presenter_fake = None
        if args.fake_presenter_port is not None:
            self.presenter_fake = fake_presenter.Child(args.fake_presenter_port)
            self.presenter_fake.start()
        if self.ableset and args.ableset_cert:
            folder = os.path.join(self.data, "tls", args.ableset_name)
            keep_cert(args.ableset_cert, args.ableset_key, folder)
        self.http_port = args.http_port
        self.fake = None
        if args.fake_companion_port is not None:
            self.fake = fake_companion.Child(args.fake_companion_port)
            self.fake.start()
        self.companion = companion_of(args, self.fake)
        self.companion_on = self.companion is not None
        self.ableset_on = self.ableset is not None
        self.write_config()
        self.reset_layout()
        self.reset_sectors()
        self.reset_colors()
        self.reset_mute_alarms()
        self.reset_mute_guards()
        self.reset_scenes()
        # The scene API's token (#207): the FOH hub's only (the MBC hub takes
        # no scene), stored before the hub starts, which reads it then.
        self.automation = automation_token() if args.hub else None
        if self.automation:
            store_automation_token(args.hub, self.data, self.automation)
        # The proxy needs no hub to listen; it is up before the hub starts. A
        # process of its own (#43): as a thread of this one it shared the
        # interpreter's lock, and a GET /hub/events held every page's link.
        self.link = impair.Child(args.link_port, args.http_port)
        self.link.start()
        if self.mbc:
            self.start_mbc(args, log_dir)
        if self.mixer is not None:
            store_mixer_key(args.hub, self.data, "mbc", self.mixer.key)
            with open(os.path.join(self.data, "mixer-strips.json"), "w", encoding="utf-8") as f:
                json.dump(MIXER_STRIPS, f)
        self.hub = Hub(args.hub, self.data, args.http_port, log_dir) if args.hub else None

    def start_mbc(self, args, log_dir):
        """The MBC hub's data folder and the hub itself (#184), before the
        FOH hub so its link is up when the FOH hub dials it."""
        data = self.data.rstrip(os.sep) + "-mbc"
        os.makedirs(data, exist_ok=True)
        copy_pins(self.data, data)
        line = link_secret_line()
        store_link_secret(args.hub, self.data, line)
        store_link_secret(args.hub, data, line)
        with open(os.path.join(data, "fohmixer-hub.toml"), "w", encoding="utf-8") as f:
            f.write(
                mbc_hub_config(
                    args.mbc_hub_port,
                    self.hosts["mbc"].port,
                    args.mbc_link_port,
                    args.mbc_lufs_port,
                )
            )
        shutil.copyfile(MBC_FRAME, os.path.join(data, "layout.json"))
        self.mbc_data = data
        self.mbc_hub = Hub(args.hub, data, args.mbc_hub_port, log_dir, "hub-mbc.log")

    def write_config(self):
        """The hub's config, with ``[companion]``, ``[ableset]`` and ``[iem]`` while
        they are on."""
        with open(os.path.join(self.data, "fohmixer-hub.toml"), "w", encoding="utf-8") as f:
            f.write(
                hub_config(
                    self.http_port,
                    self.hosts["band"].port,
                    self.hosts["master"].port,
                    self.remote,
                    self.companion if self.companion_on else None,
                    self.ableset if self.ableset_on else None,
                    self.lufs_port,
                    self.iem if self.iem_on else None,
                    self.presenter_url(),
                    f"ws://127.0.0.1:{self.mbc_link_port}" if self.mbc else None,
                    self.listen,
                    self.takes_on,
                    review_files.config(self.data, self.hall_on) if self.review_on else None,
                    self.happening_on or self.hall_on or self.voice_on,
                    self.locks.url if self.locks else None,
                    self.voice_folder() if self.voice_on else None,
                    self.dfb.folder,
                    self.mixer.url if self.mixer_on else None,
                )
            )

    def presenter_url(self):
        """``[presenter] url`` (#90): the fake's address, else none."""
        if self.presenter_fake is None:
            return None
        return f"http://127.0.0.1:{self.presenter_fake.port}"

    def set_companion(self, on):
        """The hub's config with or without ``[companion]``; answers what it now
        holds (never on without an endpoint), the hub restarted when there is one."""
        self.companion_on = bool(on) and self.companion is not None
        self.write_config()
        if self.hub is not None:
            self.hub.restart(False)
        return self.companion_on

    def set_ableset(self, on):
        """The hub's config with or without ``[ableset]`` (#90: a page open
        across the restart loaded with another page policy than the hub then
        sends); answers what it now holds (never on without ``--ableset-name``),
        the hub restarted when there is one, also when nothing changed."""
        self.ableset_on = bool(on) and self.ableset is not None
        self.write_config()
        if self.hub is not None:
            self.hub.restart(False)
        return self.ableset_on

    def set_iem(self, on):
        """The hub's config with or without ``[iem]`` (#166: as ``[ableset]``, a
        page open across the restart loaded with another page policy); answers
        what it now holds (never on without ``--iem-url``), the hub restarted
        when there is one, also when nothing changed."""
        self.iem_on = bool(on) and self.iem is not None
        self.write_config()
        if self.hub is not None:
            self.hub.restart(False)
        return self.iem_on

    def set_mixer(self, on):
        """The hub's ``mbc`` from the mixer (#379), which runs then, or from the
        link again; the hub restarted; answers what it now has."""
        self.mixer_on = bool(on)
        if self.mixer_on:
            self.mixer.start()
        self.write_config()
        self.hub.restart(False)
        if not self.mixer_on:
            self.mixer.stop()
        return self.mixer_on

    def set_takes(self, on):
        """The hub's config with or without ``[takes]`` (#299), the hub
        restarted when there is one; answers what it now holds."""
        self.takes_on = bool(on)
        self.write_config()
        if self.hub is not None:
            self.hub.restart(False)
        return self.takes_on

    def set_happening(self, on):
        """The hub's config with or without ``[happening]`` (#334), the hub
        restarted when there is one; answers what it now holds."""
        self.happening_on = bool(on)
        self.write_config()
        if self.hub is not None:
            self.hub.restart(False)
        return self.happening_on

    def voice_folder(self):
        """Where the voice's recordings are (#360)."""
        return os.path.join(self.data, "voice")

    def set_lock(self, on, voice=False):
        """The hub's config with ``[lock]`` and a new server of the locks
        (#346), or without both, the hub restarted when there is one; the
        server's address. ``voice``: with ``[voice]`` too (#360), no
        recording there yet."""
        if self.locks is not None:
            self.locks.stop()
        self.locks = LocksServer() if on else None
        self.voice_on = bool(on) and bool(voice)
        shutil.rmtree(self.voice_folder(), ignore_errors=True)
        self.write_config()
        if self.hub is not None:
            self.hub.restart(False)
        return self.locks.url if self.locks else None

    def set_review(self, on, hall):
        """The hub's config with ``[review]`` and the test's recordings
        (#320), or without both, written while the hub is stopped (its own
        day's loudness and trims are other files); what the page can open.
        ``hall``: they can be played in the hall too (#344)."""
        self.review_on = bool(on)
        self.hall_on = self.review_on and bool(hall)
        self.write_config()
        today = datetime.date.today()
        told = {}

        def files():
            if self.review_on:
                told.update(review_files.write(self.data, today))
            else:
                review_files.clear(self.data, today)

        self.hub.restart(False, files)
        return {"review": self.review_on, "days": told.get("days", [])}

    def write_trims(self, files):
        """The hub's kept input trims (#319, its ``trim`` folder) replaced by
        ``files`` (a name's text) while it is stopped, then the hub started: it
        reads them at its start and only then writes its own."""
        if any(os.path.basename(name) != name for name in files):
            raise BadRequest("/hub/trim wants plain file names")

        def replace():
            folder = os.path.join(self.data, "trim")
            shutil.rmtree(folder, ignore_errors=True)
            os.makedirs(folder)
            for name, text in files.items():
                with open(os.path.join(folder, name), "w", encoding="utf-8") as f:
                    f.write(text)

        self.hub.restart(False, replace)

    def write_layout(self, layout):
        """Replaces the layout file whole (the hub never reads half a file)."""
        path = os.path.join(self.data, "layout.json")
        with open(path + ".tmp", "w", encoding="utf-8") as f:
            json.dump(layout, f, indent=1)
        os.replace(path + ".tmp", path)

    def reset_layout(self):
        """The original layout file back; while the MBC hub runs, with the
        stream's readout in its ``global`` (#184 PR C)."""
        if self.mbc:
            with open(self.layout, encoding="utf-8") as f:
                self.write_layout(with_stream_readout(json.load(f)))
            return
        path = os.path.join(self.data, "layout.json")
        shutil.copyfile(self.layout, path + ".tmp")
        os.replace(path + ".tmp", path)

    def write_sectors(self, doc):
        """Replaces sectors.json whole (#148), as ``write_layout``."""
        path = os.path.join(self.data, "sectors.json")
        with open(path + ".tmp", "w", encoding="utf-8") as f:
            json.dump(doc, f, indent=1)
        os.replace(path + ".tmp", path)

    def reset_sectors(self):
        """The empty document: sectors off, so the hub seeds nothing (#148)."""
        self.write_sectors(SECTORS_EMPTY)

    def write_colors(self, doc):
        """Replaces colors.json whole (#164), as ``write_layout``."""
        path = os.path.join(self.data, "colors.json")
        with open(path + ".tmp", "w", encoding="utf-8") as f:
            json.dump(doc, f, indent=1)
        os.replace(path + ".tmp", path)

    def reset_colors(self):
        """The empty document: every strip NONE, whatever a test chose (#164)."""
        self.write_colors(COLORS_EMPTY)

    def write_mute_alarms(self, doc):
        """Replaces mute_alarms.json whole (#188), as ``write_colors``."""
        path = os.path.join(self.data, "mute_alarms.json")
        with open(path + ".tmp", "w", encoding="utf-8") as f:
            json.dump(doc, f, indent=1)
        os.replace(path + ".tmp", path)

    def write_mute_guards(self, doc):
        """Replaces mute_guards.json whole (#203), as ``write_mute_alarms``."""
        path = os.path.join(self.data, "mute_guards.json")
        with open(path + ".tmp", "w", encoding="utf-8") as f:
            json.dump(doc, f, indent=1)
        os.replace(path + ".tmp", path)

    def reset_mute_guards(self):
        """The empty document: no strip guarded by the tablet (#203)."""
        self.write_mute_guards(MUTE_GUARDS_EMPTY)

    def reset_scenes(self):
        """The empty scenes.json (#207): no scene heard, no rule."""
        path = os.path.join(self.data, "scenes.json")
        with open(path + ".tmp", "w", encoding="utf-8") as f:
            json.dump(SCENES_EMPTY, f, indent=1)
        os.replace(path + ".tmp", path)

    def reset_mute_alarms(self):
        """The empty document: no strip marked, whatever a test switched (#188)."""
        self.write_mute_alarms(MUTE_ALARMS_EMPTY)

    def handle(self, method, path, body):
        """One control request: (status, answer)."""
        parts = [p for p in path.split("/") if p]
        if method == "GET" and parts == ["health"]:
            return 200, {"ok": True}
        if method == "GET" and parts == ["hub", "automation"]:
            return 200, {"token": self.automation}
        if method == "GET" and parts == ["hub", "events"]:
            return 200, {"events": event_records(self.data)}
        if method == "GET" and parts == ["hub", "voice"]:
            return 200, {"files": sorted(os.listdir(self.voice_folder()))}
        if method == "GET" and parts == ["sim", "eq"]:
            return 200, {"records": sim_eq_records(self.data)}
        if method == "GET" and parts == ["link"]:
            return 200, dict(self.link.state(), port=self.link.port)
        if method == "GET" and parts == ["companion"]:
            return (200, self.fake.state()) if self.fake else (404, {"error": "no fake Companion"})
        if method == "GET" and parts == ["ableset"]:
            fake = self.ableset_fake
            return (200, fake.state()) if fake else (404, {"error": "no fake AbleSet"})
        if method == "GET" and parts == ["presenter"]:
            fake = self.presenter_fake
            return (200, fake.state()) if fake else (404, {"error": "no fake Presenter"})
        if method == "GET" and parts == ["iem"]:
            fake = self.iem_fake
            return (200, fake.state()) if fake else (404, {"error": "no fake iemmixer"})
        if method == "GET" and "/" + "/".join(parts) == CERTS_PATH:
            return (200, self.jwks) if self.jwks else (404, {"error": "no --access-key"})
        if method == "GET" and parts == ["mixer"]:
            mixer = self.mixer
            return (200, mixer.strips()) if mixer else (404, {"error": "no --mixer"})
        if method == "GET" and parts == ["mixer", "window"]:
            mixer = self.mixer
            return (200, mixer.window()) if mixer else (404, {"error": "no --mixer"})
        if method != "POST":
            return 405, {"error": f"{method} {path}"}
        if len(parts) == 3 and parts[0] == "host" and parts[1] in self.hosts:
            host = self.hosts[parts[1]]
            if parts[2] == "line":
                return 200, {"answer": host.line(body.get("line", ""))}
            if parts[2] == "restart":
                host.restart()
                return 200, {"port": host.port}
            if parts[2] == "stop":
                host.halt()
                return 200, {"ok": True}
            if parts[2] == "start":
                host.resume(body.get("site", "test"))
                return 200, {"port": host.port}
        if parts == ["mbc-hub", "stop"] and self.mbc_hub is not None:
            self.mbc_hub.stop()
            return 200, {"ok": True}
        if parts == ["mbc-hub", "start"] and self.mbc_hub is not None:
            # A running hub is left alone: a page open on it keeps its link.
            if self.mbc_hub.proc.poll() is not None:
                self.mbc_hub.start()
            return 200, {"ok": True}
        if parts == ["mbc-hub", "smixer"] and self.mbc_data is not None:
            # Port 1: no smixer answers.
            words = ["on", "1"] if on_of(body, "/mbc-hub/smixer") else ["off"]
            env = dict(os.environ, FOHMIXER_DATA=self.mbc_data)
            done = subprocess.run(
                [self.mbc_hub.binary, "smixer", *words],
                env=env,
                capture_output=True,
                text=True,
                timeout=ANSWER_S,
                check=True,
            )
            return 200, {"answer": done.stdout.strip()}
        if parts == ["mbc-hub", "sectors"] and self.mbc_data is not None:
            path = os.path.join(self.mbc_data, "sectors.json")
            self.mbc_sectors_kept = replace_doc(path, body["doc"], self.mbc_sectors_kept)
            return 200, {"ok": True}
        if parts == ["mbc-hub", "sectors", "restore"] and self.mbc_data is not None:
            if self.mbc_sectors_kept is not None:
                path = os.path.join(self.mbc_data, "sectors.json")
                replace_doc(path, self.mbc_sectors_kept, self.mbc_sectors_kept)
                self.mbc_sectors_kept = None
            return 200, {"ok": True}
        if parts == ["hub", "restart"] and self.hub is not None:
            self.hub.restart(bool(body.get("forget_logins")))
            return 200, {"ok": True}
        if parts == ["hub", "layout"]:
            self.write_layout(body["layout"])
            return 200, {"ok": True}
        if parts == ["hub", "sectors"]:
            self.write_sectors(body["doc"])
            return 200, {"ok": True}
        if parts == ["hub", "sectors", "reset"]:
            self.reset_sectors()
            return 200, {"ok": True}
        if parts == ["hub", "colors"]:
            self.write_colors(body["doc"])
            return 200, {"ok": True}
        if parts == ["hub", "colors", "reset"]:
            self.reset_colors()
            return 200, {"ok": True}
        if parts == ["hub", "mute_alarms"]:
            self.write_mute_alarms(body["doc"])
            return 200, {"ok": True}
        if parts == ["hub", "mute_alarms", "reset"]:
            self.reset_mute_alarms()
            return 200, {"ok": True}
        if parts == ["hub", "mute_guards"]:
            self.write_mute_guards(body["doc"])
            return 200, {"ok": True}
        if parts == ["hub", "mute_guards", "reset"]:
            self.reset_mute_guards()
            return 200, {"ok": True}
        if parts == ["hub", "scenes", "reset"]:
            self.reset_scenes()
            return 200, {"ok": True}
        if parts == ["sim", "eq", "clear"]:
            clear_sim_eq(self.data)
            return 200, {"ok": True}
        if parts == ["hub", "layout", "reset"]:
            self.reset_layout()
            return 200, {"ok": True}
        if parts == ["hub", "companion"] and self.hub is not None:
            return 200, {"companion": self.set_companion(on_of(body, "/hub/companion"))}
        if parts == ["hub", "ableset"] and self.hub is not None:
            return 200, {"ableset": self.set_ableset(on_of(body, "/hub/ableset"))}
        if parts == ["hub", "mixer"] and self.mixer is not None:
            return 200, {"mixer": self.set_mixer(on_of(body, "/hub/mixer"))}
        if parts == ["mixer", "stop"] and self.mixer is not None:
            self.mixer.stop()
            return 200, {"ok": True}
        if parts == ["mixer", "start"] and self.mixer is not None:
            self.mixer.start()
            return 200, {"ok": True}
        if parts == ["mixer", "strip"] and self.mixer is not None:
            self.mixer.change(body["id"], body["to"])
            return 200, {"ok": True}
        if parts == ["mixer", "plays"] and self.mixer is not None:
            self.mixer.plays(body["because"])
            return 200, {"ok": True}
        if parts == ["hub", "iem"] and self.hub is not None:
            return 200, {"iem": self.set_iem(on_of(body, "/hub/iem"))}
        if parts == ["hub", "takes"] and self.hub is not None:
            return 200, {"takes": self.set_takes(on_of(body, "/hub/takes"))}
        if parts == ["hub", "happening"] and self.hub is not None:
            return 200, {"happening": self.set_happening(on_of(body, "/hub/happening"))}
        if parts == ["hub", "lock"] and self.hub is not None:
            on = on_of(body, "/hub/lock")
            return 200, {"url": self.set_lock(on, body.get("voice"))}
        if parts == ["lock"] and self.locks is not None:
            self.locks.put(body["event"], on_of({"on": body["down"]}, "/lock"))
            return 200, {"ok": True}
        if parts == ["hub", "review"] and self.hub is not None:
            return 200, self.set_review(on_of(body, "/hub/review"), body.get("hall"))
        if parts == ["hub", "trim"] and self.hub is not None:
            self.write_trims(body["files"])
            return 200, {"ok": True}
        if parts == ["dfb"]:
            self.dfb.put(body["files"])
            return 200, {"ok": True}
        if parts and parts[0] == "companion":
            if self.fake is None:
                return 404, {"error": "no fake Companion"}
            if parts == ["companion", "down"]:
                return 200, self.fake.down()
            if parts == ["companion", "up"]:
                return 200, self.fake.up()
            if parts == ["companion", "reset"]:
                answer = self.fake.reset()
                if not self.companion_on:
                    self.set_companion(True)
                return 200, answer
            if parts == ["companion", "clear"]:
                return 200, self.fake.clear()
            if parts == ["companion", "fail"]:
                return 200, self.fake.fail(on_of(body, "/companion/fail"))
        if parts and parts[0] == "ableset":
            if self.ableset_fake is None:
                return 404, {"error": "no fake AbleSet"}
            if parts == ["ableset", "down"]:
                return 200, self.ableset_fake.down()
            if parts == ["ableset", "up"]:
                return 200, self.ableset_fake.up()
            if parts == ["ableset", "clear"]:
                return 200, self.ableset_fake.clear()
        if parts and parts[0] == "presenter":
            if self.presenter_fake is None:
                return 404, {"error": "no fake Presenter"}
            if parts == ["presenter", "down"]:
                return 200, self.presenter_fake.down()
            if parts == ["presenter", "up"]:
                return 200, self.presenter_fake.up()
            if parts == ["presenter", "clear"]:
                return 200, self.presenter_fake.clear()
            if parts == ["presenter", "switch"]:
                return 200, self.presenter_fake.switch(code_of(body))
        if parts == ["iem", "clear"]:
            if self.iem_fake is None:
                return 404, {"error": "no fake iemmixer"}
            return 200, self.iem_fake.clear()
        if parts == ["forensics", "timeline"]:
            return 200, forensics_timeline(self.data, body)
        if parts == ["link", "stall"]:
            return 200, self.link.stall(stall_ms(body))
        if parts == ["link", "drop"]:
            return 200, self.link.drop()
        if parts == ["link", "block"]:
            return 200, self.link.block(block_on(body))
        if parts == ["link", "rate"]:
            return 200, self.link.rate(rate_of(body))
        if parts == ["link", "down_rate"]:
            return 200, self.link.down_rate(rate_of(body, "/link/down_rate"))
        return 404, {"error": f"no {method} {path}"}

    def stop(self):
        """Stops every part, each one even when a part before it failed to
        stop (that failure logged), then raises the first failure (#43)."""
        parts = [("the impair proxy", self.link)]
        # The hub before the fakes: its graceful REMOVE-DEVICE then reaches the fake.
        if self.hub is not None:
            parts.append(("the hub", self.hub))
        if self.mbc_hub is not None:
            parts.append(("the MBC hub", self.mbc_hub))
        if self.fake is not None:
            parts.append(("the fake Companion", self.fake))
        if self.ableset_fake is not None:
            parts.append(("the fake AbleSet", self.ableset_fake))
        if self.iem_fake is not None:
            parts.append(("the fake iemmixer", self.iem_fake))
        if self.presenter_fake is not None:
            parts.append(("the fake Presenter", self.presenter_fake))
        if self.locks is not None:
            parts.append(("the locks' server", self.locks))
        parts.append(("dfb's modules", self.dfb))
        if self.mixer is not None:
            parts.append(("the mixer", self.mixer))
        parts += [(f"host {name}", host) for name, host in self.hosts.items()]
        failures = []
        for what, part in parts:
            try:
                part.stop()
            except Exception as e:  # raised below, once every part had its stop
                print(f"harness: {what} did not stop: {e!r}", file=sys.stderr, flush=True)
                failures.append(e)
        if failures:
            raise failures[0]


def handler_for(harness):
    class Handler(BaseHTTPRequestHandler):
        def _serve(self, method):
            length = int(self.headers.get("Content-Length") or 0)
            try:
                body = json.loads(self.rfile.read(length) or b"{}")
                status, answer = harness.handle(method, self.path, body)
            except BadRequest as e:
                status, answer = 400, {"error": str(e)}
            except Exception as e:  # the test sees why, the harness keeps serving
                status, answer = 500, {"error": f"{type(e).__name__}: {e}"}
            data = json.dumps(answer).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            self._serve("GET")

        def do_POST(self):
            self._serve("POST")

        def log_message(self, format, *args):
            print(f"harness: {self.command} {self.path} -> {args[1]}", flush=True)

    return Handler


# The kernel's ephemeral range and the ports kept out of it (Linux).
PORT_RANGE = "/proc/sys/net/ipv4/ip_local_port_range"
RESERVED_PORTS = "/proc/sys/net/ipv4/ip_local_reserved_ports"


def ports_at_risk(ports, port_range, reserved):
    """The fixed ports (0 and None take any free port) inside the ephemeral
    range ``port_range`` (the kernel's text, ``"32768\t60999"``) and not in
    ``reserved`` (its list, ``"39101,39190-39192"``): an outbound connection
    may hold one when the harness binds it (EADDRINUSE, the master run of
    PR #128's merge)."""
    low, high = (int(part) for part in port_range.split())
    kept = set()
    for item in reserved.strip().split(","):
        if item.strip():
            first, _, last = item.strip().partition("-")
            kept.update(range(int(first), int(last or first) + 1))
    return [p for p in ports if p and low <= p <= high and p not in kept]


def fake_iem_of(args):
    """The fake iemmixer (#166, not started): ``--fake-iem-port`` with its
    certificate, else none."""
    if args.fake_iem_port is None:
        return None
    if not args.iem_cert or not args.iem_key:
        raise SystemExit("--fake-iem-port needs --iem-cert and --iem-key")
    return fake_iem.Child(args.fake_iem_port, args.iem_cert, args.iem_key, args.iem_ancestors)


def fixed_ports(args):
    """Every port the harness, its hosts, its tools and the hub bind."""
    return [
        args.control_port,
        args.band_port,
        args.master_port,
        args.http_port,
        args.https_port,
        args.link_port,
        args.fake_companion_port,
        args.fake_ableset_port,
        args.fake_iem_port,
        args.fake_presenter_port,
        args.listen_port,
        *(
            [args.mbc_hub_port, args.mbc_port, args.mbc_link_port, args.mbc_lufs_port]
            if args.mbc_hub_port is not None
            else []
        ),
        *([args.mixer_port] if args.mixer else []),
    ]


def check_ports(args):
    """Refuse fixed ports an outbound connection may take first (Linux only:
    elsewhere there is no range to read)."""
    try:
        with open(PORT_RANGE) as f:
            port_range = f.read()
        with open(RESERVED_PORTS) as f:
            reserved = f.read()
    except FileNotFoundError:
        return
    risky = ports_at_risk(fixed_ports(args), port_range, reserved)
    if risky:
        raise SystemExit(
            f"harness: ports {risky} are in the ephemeral range {' '.join(port_range.split())}"
            " and not reserved, so an outbound connection can take one first:"
            " reserve them (sudo sysctl -w net.ipv4.ip_local_reserved_ports=...)"
        )


def parse_args(argv):
    parser = argparse.ArgumentParser(description="fohmixer E2E harness")
    parser.add_argument("--data", required=True)
    parser.add_argument("--layout", required=True)
    parser.add_argument("--hub", default=None)
    parser.add_argument("--http-port", type=int, default=8480)
    parser.add_argument("--control-port", type=int, default=39190)
    parser.add_argument("--band-port", type=int, default=39101)
    parser.add_argument("--master-port", type=int, default=39102)
    parser.add_argument("--meters-hz", type=float, default=30.0)
    # #151: the hub's [lufs] port and the hosts' SimLive devices' target.
    parser.add_argument("--lufs-port", type=int, default=39110)
    # #210: the hub's [listen] port (TCP and UDP); given, it turns Listen on
    # (CI: 39197, in the reserved range). The devices ask the hub's
    # --http-port whether they are selected.
    parser.add_argument("--listen-port", type=int, default=None)
    parser.add_argument("--log-dir", default=None)
    # The impair proxy's port (#43); 0 takes any free one (the harness's own tests).
    parser.add_argument("--link-port", type=int, default=0)
    parser.add_argument("--public-name", default=None)
    parser.add_argument("--https-port", type=int, default=8443)
    parser.add_argument("--tls-cert", default=None)
    parser.add_argument("--tls-key", default=None)
    parser.add_argument("--access-team", default=None)
    parser.add_argument("--access-aud", default=None)
    parser.add_argument("--access-key", default=None)
    # The Stream Deck (#52): a fake Companion on this port (0: any), or a real one.
    parser.add_argument("--fake-companion-port", type=int, default=None)
    parser.add_argument("--companion", default=None)
    # AbleSet's name (#90): a fake AbleSet on this port (0: any) and [ableset].
    parser.add_argument("--fake-ableset-port", type=int, default=None)
    parser.add_argument("--ableset-name", default=None)
    parser.add_argument("--ableset-cert", default=None)
    parser.add_argument("--ableset-key", default=None)
    parser.add_argument("--ableset-aud", default=None)
    # iemmixer's page (#166): a fake iemmixer on this port (0: any) and [iem].
    parser.add_argument("--fake-iem-port", type=int, default=None)
    parser.add_argument("--iem-url", default=None)
    parser.add_argument("--iem-cert", default=None)
    parser.add_argument("--iem-key", default=None)
    parser.add_argument("--iem-ancestors", default="*")
    # Presenter's stage (#90): a fake Presenter on this port (0: any) and [presenter].
    parser.add_argument("--fake-presenter-port", type=int, default=None)
    # The MBC hub (#184): its HTTP port turns it on; its SimLive host, its
    # instance link and its LUFS listener.
    parser.add_argument("--mbc-hub-port", type=int, default=None)
    parser.add_argument("--mbc-port", type=int, default=39103)
    parser.add_argument("--mbc-link-port", type=int, default=39196)
    parser.add_argument("--mbc-lufs-port", type=int, default=39111)
    # #379: the program of crates/fohmixer-desk, with the MBC hub only.
    parser.add_argument("--mixer", default=None)
    parser.add_argument("--mixer-port", type=int, default=39198)
    return parser.parse_args(argv)


def main(argv=None):
    args = parse_args(argv)
    check_ports(args)
    harness = Harness(args)
    server = ThreadingHTTPServer(("127.0.0.1", args.control_port), handler_for(harness))
    # Two signals at once would catch an Event in its own lock; a SimpleQueue
    # is made for a signal's handler.
    stop = queue.SimpleQueue()

    def request_stop(signum, frame):
        stop.put(signum)

    signal.signal(signal.SIGTERM, request_stop)
    signal.signal(signal.SIGINT, request_stop)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    print(f"HARNESS READY {server.server_address[1]}", flush=True)
    stop.get()
    server.shutdown()
    harness.stop()
    return 0


if __name__ == "__main__":
    sys.exit(main())
