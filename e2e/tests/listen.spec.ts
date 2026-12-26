import type { Locator, Page, WebSocket, WebSocketRoute } from "@playwright/test";
import { test, expect } from "./support/fixtures";
import {
  BASE,
  MBC_MARKERS,
  fixtureLayout,
  harness,
  hostLine,
  hubEvents,
  hubStatus,
  loginOf,
  openDetail,
  openSurface,
  pageEvents,
  selectPage,
  login,
  until,
} from "./support/live";

// Listen (#210 phase 2; the owner's approved mockup docs/mockups/listen-v1.html):
// the channel detail's 🎧 key beside the chip starts listening to that
// channel (before its fader), a slim volume shows beside it, a tap again
// stops; another channel's detail is followed while listening; the column
// foot says `listening <name>`. The sound comes from SimLive's `FohMixer
// Listen` device (sim/listendev.py: a sine), streamed to the hub
// (`[listen]`, the harness's --listen-port) and from the hub's /ws/audio
// to the page, which decodes the Opus with WebCodecs and plays it (the shared
// crate `wstack-listen`, #325, `window.__listen()`). One track at a time on a
// hub: the newest start takes it (`taken`).

/**
 * Band Hand2 # is band track 1; band A-Reverb # is return 0. `label`: what
 * the strip shows (`strip_label`: a return's name without its letter).
 */
const HAND2 = { name: "Hand2 #", where: "track 1", label: "Hand2" };
const REVERB = { name: "A-Reverb #", where: "return 0", label: "Reverb" };

type Stats = {
  running: boolean;
  limited: boolean;
  packets: number;
  played: number;
  dropouts: number;
  ahead: number;
  level: number;
  gain: number;
  error: string | null;
};

/** How the playing goes; null while the player is stopped. */
async function stats(page: Page): Promise<Stats | null> {
  return page.evaluate(() => (window as unknown as { __listen: () => Stats | null }).__listen());
}

/** So many packets more than now are played, and at least this loud. */
async function plays(page: Page, more: number, level = -20): Promise<Stats> {
  const before = (await stats(page))?.played ?? 0;
  const now = await until(
    () => stats(page),
    (s) => s !== null && s.played > before + more && s.level > level,
    `${more} packets more are played`,
    15000,
  );
  if (!now) throw new Error("the player is stopped");
  return now;
}

/** The page's audio sockets, in the order they were opened. */
function audioSockets(page: Page): WebSocket[] {
  const sockets: WebSocket[] = [];
  page.on("websocket", (ws) => {
    if (AUDIO_SOCKET.test(ws.url())) sockets.push(ws);
  });
  return sockets;
}

const AUDIO_SOCKET = /\/ws\/audio$/;

/** The page's player is stopped and its audio sockets are closed. */
async function playerStopped(page: Page, sockets: WebSocket[]) {
  await until(() => stats(page), (s) => s === null, "the player stopped");
  await until(async () => sockets.filter((ws) => !ws.isClosed()).length, (n) => n === 0, "the audio sockets closed");
}

function key(detail: Locator): Locator {
  return detail.getByTestId("listen-key");
}

function footLine(page: Page): Locator {
  return page.getByTestId("listen-line");
}

/** The hub's track listened to now (none: nothing). */
async function hubTarget(cookie: string): Promise<{ track: string; listeners: number } | null> {
  return (await hubStatus(cookie)).listen?.target ?? null;
}

test.describe("Listen to a fader in the browser (#210)", () => {
  test.beforeEach(async () => {
    // A Listen device in a rack on each track the tests listen to, each
    // playing its own tone.
    for (const [t, hz] of [
      [HAND2, 440],
      [REVERB, 660],
    ] as const) {
      expect(await hostLine("band", `listendev ${t.where} add rack`)).toBe("LISTENDEV 1");
      expect(await hostLine("band", `tone ${t.where} ${hz}`)).toBe(`TONE ${hz}`);
    }
    const cookie = await login();
    await until(
      async () => (await hubStatus(cookie)).listen?.devices?.length ?? 0,
      (n) => n >= 2,
      "the hub hears both Listen devices",
    );
  });

  test.afterEach(async ({ page }) => {
    // The page's socket goes with the page; nothing listens afterwards.
    await page.goto("about:blank");
    for (const t of [HAND2, REVERB]) {
      await hostLine("band", `listendev ${t.where} remove`);
    }
    const cookie = await login();
    await until(() => hubTarget(cookie), (t) => t === null, "nothing listened to");
  });

  test("the key plays the channel's sound, the foot says so, a tap again stops", async ({ page }) => {
    const cookie = await login();
    const since = Date.now();
    const sockets = audioSockets(page);
    await openSurface(page);
    await expect(footLine(page)).toHaveCount(0);
    let detail = await openDetail(page, HAND2.name);
    // Calm while idle: no volume, nothing lit.
    await expect(key(detail)).toHaveAttribute("aria-pressed", "false");
    await expect(key(detail)).toHaveAttribute("data-state", "off");
    await expect(detail.getByTestId("listen-volume")).toHaveCount(0);
    const idle = await key(detail).evaluate((el) => getComputedStyle(el).opacity);
    expect(Number(idle)).toBeLessThan(1);

    await key(detail).click();
    await expect(key(detail)).toHaveAttribute("aria-pressed", "true");
    await expect(key(detail)).toHaveAttribute("data-state", "listening");
    await expect(detail.getByTestId("listen-volume")).toBeVisible();
    await expect(footLine(page)).toHaveText(`listening ${HAND2.label}`);
    await until(() => hubTarget(cookie), (t) => t?.track === HAND2.name && t.listeners === 1, "the hub sends Hand2 #");

    // The page decodes and plays the device's tone (0.5 at 440 Hz: about -6 dBFS).
    const playing = await plays(page, 25, -12);
    expect(playing.level).toBeLessThan(0);
    expect(playing.error).toBeNull();
    expect(playing.running).toBe(true);
    expect(playing.limited).toBe(true);

    // Back to the mix: still listening, the foot says what.
    await detail.getByTestId("detail-exit").click();
    await expect(page.getByTestId("detail")).toHaveCount(0);
    await expect(footLine(page)).toHaveText(`listening ${HAND2.label}`);
    await plays(page, 10);

    // Stop from the detail.
    detail = await openDetail(page, HAND2.name);
    await expect(key(detail)).toHaveAttribute("aria-pressed", "true");
    await key(detail).click();
    await expect(key(detail)).toHaveAttribute("aria-pressed", "false");
    await expect(detail.getByTestId("listen-volume")).toHaveCount(0);
    await expect(footLine(page)).toHaveCount(0);
    await until(() => hubTarget(cookie), (t) => t === null, "the hub stopped sending");
    await playerStopped(page, sockets);
    expect(sockets.length).toBe(1);

    // The page's flight recorder: the tap, its answer, the open, the hub's
    // word, the sound, the stop, and how it went.
    const all = await until(
      async () =>
        pageEvents(await hubEvents()).filter((e) => e.ev === "listen" && e.t >= since),
      (es) => es.some((e) => e.what === "stats" && e.phase === "off"),
      "the page's listen steps",
      15000,
    );
    // Every 10 s one more comes; a busy machine interrupts the sound.
    const steps = all.filter((e) => e.what !== "stats" && e.what !== "sound");
    expect(steps.map((e) => `${e.what}:${e.phase}`)).toEqual([
      "tap:opening",
      "answer:opening",
      "open:opening",
      "status:opening",
      // The detail opened again on the same channel: followed, nothing sent.
      "follow:listening",
      "answer:listening",
      "tap:off",
    ]);
    expect(all.find((e) => e.what === "sound")).toMatchObject({ phase: "listening", track: HAND2.name });
    const went = all.at(-1);
    expect(went).toMatchObject({ what: "stats", instance: "band", track: HAND2.name });
    expect(went.packets).toBeGreaterThan(35);
    expect(went.played).toBeGreaterThan(35);
    for (const of of ["dropouts", "store", "ahead", "since"]) expect(went[of], of).toBeGreaterThanOrEqual(0);
    // The tap asks for the channel's track; its answer names it.
    expect(steps[0].track).toBeUndefined();
    expect(steps[1]).toMatchObject({ instance: "band", track: HAND2.name });
  });

  test.describe("with a login that is over", () => {
    // The taps above it go to the usage log within 2 s: a batch that leaves
    // before the page has heard of the end is refused.
    test.use({ allowedConsole: [{ text: /status of 401/, url: /\/api\/ui-usage$/ }] });

    test("ends the sound with the surface", async ({ page }) => {
      const watching = await login();
      const sockets = audioSockets(page);
      await openSurface(page);
      await key(await openDetail(page, HAND2.name)).click();
      await plays(page, 0);
      // Logged out in another tab: the hub closes both sockets of this one, and
      // neither the end nor the attempts to come back are errors on its console.
      const cookie = await loginOf(page);
      expect((await fetch(`${BASE}/api/logout`, { method: "POST", headers: { cookie } })).status).toBe(204);
      await expect(page.getByTestId("login")).toBeVisible({ timeout: 10_000 });
      await until(() => hubTarget(watching), (t) => t === null, "the hub stopped sending");
      await playerStopped(page, sockets);
    });
  });

  test("another channel's detail is followed while listening", async ({ page }) => {
    const cookie = await login();
    const sockets = audioSockets(page);
    await openSurface(page);
    let detail = await openDetail(page, HAND2.name);
    await key(detail).click();
    await until(() => hubTarget(cookie), (t) => t?.track === HAND2.name, "Hand2 # heard");
    await detail.getByTestId("detail-exit").click();
    detail = await openDetail(page, REVERB.name);
    // The key lit for the new channel: it is followed, not stopped.
    await expect(key(detail)).toHaveAttribute("aria-pressed", "true");
    await expect(key(detail)).toHaveAttribute("data-state", "listening");
    await until(() => hubTarget(cookie), (t) => t?.track === REVERB.name && t.listeners === 1, "A-Reverb # heard");
    await expect(footLine(page)).toHaveText(`listening ${REVERB.label}`);
    await plays(page, 10);
    // The same connection.
    expect(sockets.length).toBe(1);
    await key(detail).click();
    await expect(footLine(page)).toHaveCount(0);
  });

  test("the volume follows a finger and only changes the page's level", async ({ page }) => {
    await openSurface(page);
    const detail = await openDetail(page, HAND2.name);
    await key(detail).click();
    const volume = detail.getByTestId("listen-volume");
    await expect(volume).toHaveAttribute("data-value", "75");
    const box = await volume.boundingBox();
    if (!box) throw new Error("no volume box");
    // A real drag from its middle to a quarter, then past its left end.
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 4, box.y + box.height / 2, { steps: 5 });
    // The page reads whole px: about a quarter, the gain on its dB law
    // (-36 dB at the left end, +12 dB at the other).
    await until(
      async () => Number(await volume.getAttribute("data-value")),
      (v) => v >= 23 && v <= 27,
      "the volume at about a quarter",
    );
    const place = Number(await volume.getAttribute("data-value")) / 100;
    const want = Math.pow(10, (-36 + 48 * place) / 20);
    const quarter = (await stats(page))?.gain ?? 0;
    expect(quarter / want).toBeGreaterThan(0.96);
    expect(quarter / want).toBeLessThan(1.04);
    await page.mouse.move(box.x - 20, box.y + box.height / 2, { steps: 3 });
    await page.mouse.up();
    await expect(volume).toHaveAttribute("data-value", "0");
    expect((await stats(page))?.gain).toBe(0);
    // The touch target owns its touches (no loupe, no scroll).
    const prevented = await volume.evaluate((el) => {
      const ev = new Event("touchstart", { bubbles: true, cancelable: true });
      el.dispatchEvent(ev);
      return ev.defaultPrevented;
    });
    expect(prevented).toBe(true);
    await key(detail).click();
  });

  test("the newest start takes the hub's one track: the other page is told taken", async ({ page, context }) => {
    const cookie = await login();
    const sockets = audioSockets(page);
    await openSurface(page);
    const first = await openDetail(page, HAND2.name);
    await key(first).click();
    await until(() => hubTarget(cookie), (t) => t?.track === HAND2.name, "Hand2 # heard");

    const other = await context.newPage();
    const problems: string[] = [];
    other.on("console", (msg) => {
      if (msg.type() === "error" || msg.type() === "warning") problems.push(`[${msg.type()}] ${msg.text()}`);
    });
    other.on("pageerror", (error) => problems.push(`[pageerror] ${error.message}`));
    await openSurface(other);
    const second = await openDetail(other, REVERB.name);
    await key(second).click();
    await until(() => hubTarget(cookie), (t) => t?.track === REVERB.name, "A-Reverb # taken");

    await expect(key(first)).toHaveAttribute("aria-pressed", "false");
    await expect(key(first)).toHaveAttribute("data-state", "taken");
    await expect(footLine(page)).toHaveText(`${HAND2.label}: taken by another page`);
    await playerStopped(page, sockets);
    await expect(key(second)).toHaveAttribute("data-state", "listening");
    // A tap on the taken page starts it again and takes it back.
    await key(first).click();
    await expect(key(first)).toHaveAttribute("data-state", "listening");
    await expect(key(second)).toHaveAttribute("data-state", "taken");
    await until(() => hubTarget(cookie), (t) => t?.track === HAND2.name, "Hand2 # taken back");
    await other.close();
    expect(problems).toEqual([]);
  });

  test("a channel with no Listen device says no source", async ({ page }) => {
    await openSurface(page);
    // Band's B-Main repro # carries no Listen device. (Master's tracks
    // would not do: both SimLive hosts load the same set, and the hub picks
    // a device by its set's and track's names.)
    const detail = await openDetail(page, "B-Main repro #");
    await key(detail).click();
    await expect(key(detail)).toHaveAttribute("data-state", "no_source", { timeout: 8000 });
    await expect(key(detail)).toHaveAttribute("aria-pressed", "true");
    await expect(footLine(page)).toHaveText("Main: no source");
    expect((await stats(page))?.packets).toBe(0);
    await key(detail).click();
    await expect(footLine(page)).toHaveCount(0);
  });

  test("a connection that has gone silent is made anew, and the sound goes on", async ({ page }) => {
    // The first one says nothing more once it is `dead`; nobody tells the page.
    const sockets: WebSocketRoute[] = [];
    let isDead = false;
    await page.routeWebSocket(AUDIO_SOCKET, (ws) => {
      const isFirst = sockets.push(ws) === 1;
      const hub = ws.connectToServer();
      hub.onMessage((message) => {
        if (!(isFirst && isDead)) ws.send(message);
      });
    });
    await openSurface(page);
    const detail = await openDetail(page, HAND2.name);
    await key(detail).click();
    await plays(page, 10);
    // Lost is for a second only: what the page shows is written down.
    await page.evaluate(() => {
      const seen = new Set<string>();
      (window as unknown as { __seen: Set<string> }).__seen = seen;
      new MutationObserver(() => {
        const of = (id: string) => document.querySelector(`[data-testid="${id}"]`);
        const listen = of("listen-key");
        seen.add([listen?.getAttribute("data-state"), listen?.getAttribute("aria-pressed"), of("listen-line")?.textContent].join("|"));
      }).observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
    });
    const seen = () => page.evaluate(() => [...(window as unknown as { __seen: Set<string> }).__seen]);
    isDead = true;
    // 3 s of silence and one more second, also soon after the first word.
    await until(async () => sockets.length, (n) => n === 2, "another connection", 8000);
    await expect(key(detail)).toHaveAttribute("data-state", "listening", { timeout: 10_000 });
    await plays(page, 10);
    expect(await seen()).toContain(`lost|true|${HAND2.label}: reconnecting`);
    expect(sockets.length).toBe(2);
    await key(detail).click();
  });

  test("a hub that does not say who is logged in holds the next connection up for 3 s only", async ({ page }) => {
    const sockets: WebSocketRoute[] = [];
    await page.routeWebSocket(AUDIO_SOCKET, (ws) => {
      sockets.push(ws);
      ws.connectToServer();
    });
    await openSurface(page);
    const detail = await openDetail(page, HAND2.name);
    await key(detail).click();
    await plays(page, 10);
    await page.route("**/api/session", () => {});
    await sockets[0].close();
    await expect(key(detail)).toHaveAttribute("data-state", "lost");
    await until(async () => sockets.length, (n) => n === 2, "another connection", 10_000);
    await plays(page, 10);
    await key(detail).click();
  });

  test("racks that Live takes 9 s to switch leave the page on its connection", async ({ page }) => {
    const sockets = audioSockets(page);
    await openSurface(page);
    let detail = await openDetail(page, HAND2.name);
    await key(detail).click();
    await plays(page, 10);
    // There and back at once: the last start waits for the switches of the
    // one before it too, each until the hub gives Live's answer up after 3 s.
    await hostLine("band", "stall 9000");
    await detail.getByTestId("detail-exit").click();
    detail = await openDetail(page, REVERB.name);
    await detail.getByTestId("detail-exit").click();
    detail = await openDetail(page, HAND2.name);
    await expect(key(detail)).toHaveAttribute("data-state", "opening");
    await expect(key(detail)).toHaveAttribute("data-state", "listening", { timeout: 15_000 });
    await plays(page, 10);
    expect(sockets.length).toBe(1);
    await key(detail).click();
  });

  test("the key and the volume fit the detail's bar on the tablet and on a phone either way", async ({ page }) => {
    await openSurface(page);
    const detail = await openDetail(page, HAND2.name);
    await key(detail).click();
    await expect(detail.getByTestId("listen-volume")).toBeVisible();
    for (const size of [
      { width: 1194, height: 834 },
      { width: 844, height: 390 },
      { width: 390, height: 844 },
    ]) {
      await page.setViewportSize(size);
      const problems = await page.evaluate(() => {
        const out: string[] = [];
        const bar = document.querySelector(".detail-bar") as HTMLElement;
        const b = bar.getBoundingClientRect();
        if (bar.scrollWidth > bar.clientWidth) out.push(`the bar scrolls ${bar.scrollWidth} > ${bar.clientWidth}`);
        for (const id of ["detail-exit", "detail-name", "listen-key", "listen-volume"]) {
          const el = document.querySelector(`.detail-bar [data-testid="${id}"]`) as HTMLElement | null;
          if (!el) {
            out.push(`no ${id}`);
            continue;
          }
          const r = el.getBoundingClientRect();
          if (r.width < 1 || r.left < b.left - 0.5 || r.right > b.right + 0.5 || r.top < b.top - 0.5 || r.bottom > b.bottom + 0.5) {
            out.push(`${id} outside the bar: ${JSON.stringify([r.left, r.right, r.top, r.bottom])} of ${JSON.stringify([b.left, b.right])}`);
          }
        }
        // Nothing in the bar overlaps the key or the volume.
        const keyBox = document.querySelector('[data-testid="listen-key"]')!.getBoundingClientRect();
        const name = document.querySelector('.detail-bar [data-testid="detail-name"]')!.getBoundingClientRect();
        if (name.right > keyBox.left + 0.5) out.push(`the chip runs into the key: ${name.right} > ${keyBox.left}`);
        return out;
      });
      expect(problems, `at ${size.width} x ${size.height}`).toEqual([]);
      await expect(key(detail)).toBeVisible();
    }
    await page.setViewportSize({ width: 1194, height: 834 });
    await key(detail).click();
  });

  test.describe("a marker strip (its track by place)", () => {
    async function openMarkers(page: Page) {
      await openSurface(page);
      await harness("/hub/layout", { layout: withMarkers() });
      await selectPage(page, "foh");
      expect(await hostLine("band", `tuner track 1 set '"Vox 1" +G:MARKERS'`)).toBe("TUNER 1");
      const marker = page.locator('.slot[data-group="markers"] [data-testid="strip"][data-label="Vox 1"]');
      await expect(marker).toHaveAttribute("data-track", "#2");
    }

    test.afterEach(async () => {
      await hostLine("band", "tuner track 1 remove");
      await harness("/hub/layout/reset");
      const cookie = await login();
      await until(async () => (await hubStatus(cookie)).layout.markers.found, (n: number) => n === MBC_MARKERS, "the Tuner markers gone", 10_000);
    });

    test("is heard by its track's name in Live", async ({ page }) => {
      const cookie = await login();
      await openMarkers(page);
      let detail = await openDetail(page, "#2");
      await key(detail).click();
      // The page read the track's name (Hand2 #) before it asked the hub.
      await until(() => hubTarget(cookie), (t) => t?.track === HAND2.name, "Hand2 # heard through its marker");
      await expect(key(detail)).toHaveAttribute("data-state", "listening");
      await expect(footLine(page)).toHaveText("listening Vox 1");
      // Followed to a strip by name and back.
      await detail.getByTestId("detail-exit").click();
      detail = await openDetail(page, REVERB.name);
      await until(() => hubTarget(cookie), (t) => t?.track === REVERB.name, "A-Reverb # followed");
      await detail.getByTestId("detail-exit").click();
      detail = await openDetail(page, "#2");
      await until(() => hubTarget(cookie), (t) => t?.track === HAND2.name, "back to Hand2 #");
      await expect(footLine(page)).toHaveText("listening Vox 1");
      await key(detail).click();
      await expect(footLine(page)).toHaveCount(0);
    });

    test("stopped before Live has said its track's name is asked for nowhere", async ({ page }) => {
      const cookie = await login();
      const since = Date.now();
      const sockets = audioSockets(page);
      // Live's answers to what the page reads wait in `held` once it is there.
      // In the page: all the hub says, taken through Playwright, is too much
      // for WebKit on a busy machine.
      await page.addInitScript(() => {
        const Real = window.WebSocket as any;
        (window as any).WebSocket = class extends Real {
          set onmessage(then: (event: MessageEvent) => void) {
            super.onmessage = (event: MessageEvent) => {
              const isAnswer = typeof event.data === "string" && event.data.includes('"type":"result"');
              const held = (window as any).held;
              if (held && isAnswer) held.push(() => then(event));
              else then(event);
            };
          }
        };
      });
      await openMarkers(page);
      const detail = await openDetail(page, "#2");
      await page.evaluate(() => void ((window as any).held = []));
      await key(detail).click();
      await expect(footLine(page)).toHaveText("listening Vox 1");
      await until(() => page.evaluate(() => (window as any).held.length), (n: number) => n > 0, "Live's answer");
      await key(detail).click();
      await expect(footLine(page)).toHaveCount(0);
      await page.evaluate(() => (window as any).held.splice(0).forEach((hear: () => void) => hear()));
      await playerStopped(page, sockets);
      const steps = await until(
        async () => pageEvents(await hubEvents()).filter((e) => e.ev === "listen" && e.t >= since),
        (es) => es.some((e) => e.what === "answer"),
        "Live's late answer",
        15000,
      );
      expect(steps.filter((e) => e.what === "answer").map((e) => e.phase)).toEqual(["off"]);
      expect(await hubTarget(cookie)).toBeNull();
    });
  });
});

/** The fixture with a MARKERS group (the strips of that tag group) in the FOH page's second row. */
function withMarkers(): any {
  const frame = fixtureLayout();
  const foh = frame.pages.find((p: any) => p.id === "foh");
  foh.rows[1].sections.push({ kind: "group", id: "markers", title: "MARKERS", tags: "MARKERS" });
  return frame;
}
