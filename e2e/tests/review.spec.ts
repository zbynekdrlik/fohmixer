import type { Locator, WebSocket, WebSocketRoute } from "@playwright/test";
import { test, expect, type Page } from "./support/fixtures";
import {
  BASE,
  HUB_SOCKET,
  LiveClient,
  PIN,
  dispatchPointer,
  fixtureLayout,
  harness,
  hubEvents,
  hubStatus,
  loginOf,
  openSurface,
  pageEvents,
  ready,
  resetLayout,
  servedLayout,
  track,
  typePin,
  until,
} from "./support/live";

// The review of the recordings (#320; the owner's approved mockup
// docs/mockups/service-review-v2.html): the way to it from the mixer and
// back (docs/mockups/review-entry-v1.html), the day's songs, the player, and
// everything that stood at the moment played: the strips, the bar, and how
// loud it was in the hall. Since #344 (docs/mockups/review-tidy-v1.html) it
// has only the strips somebody wants to see and one overview of what the
// engineer changed.
// The recordings are e2e/harness/review_files.py's; the moments below are
// `river`'s there.

const MBC_PIN = process.env.E2E_MBC_PIN || "";
const RIVER_S = 217;
const COLORS = {
  band: {
    "VOX 1": "orange",
    "VOX 2": "teal",
    "VOX 3": "teal",
    "VOX 4": "teal",
    "VOX 5": "orange",
    VOCALS: "blue",
    BAND: "lime",
    BACKING: "purple",
  },
  master: { PA: "amber" },
};

/** The recordings' days, the newest first (`2026-12-20`). */
let days: string[] = [];

/** The strips of the recordings as today's layout has them: their loudness points and colours. */
function reviewedLayout(): any {
  const layout = fixtureLayout();
  const strip = (name: string, instance: string, more: object = {}) => ({
    kind: "strip",
    strip_kind: "standard",
    ...more,
    binding: { instance, anchor: { kind: "track", name } },
  });
  const controls = [
    // Named: the number at a track's name is no part of its strip's label.
    ...[1, 2, 3, 4, 5].map((n) => strip(`VOX ${n}`, "band", { label: `VOX ${n}`, lufs: { target: -25 } })),
    ...["VOCALS", "BAND", "REVERB"].map((name) => strip(name, "band")),
    strip("BACKING", "band", { lufs: {} }),
    strip("PA", "master"),
  ];
  const foh = layout.pages.find((p: any) => p.id === "foh");
  foh.rows[1].sections.push({ kind: "group", id: "reviewed", title: "REVIEWED", controls });
  return layout;
}

test.beforeAll(async () => {
  days = (await harness("/hub/review", { on: true })).days;
  await harness("/hub/layout", { layout: reviewedLayout() });
  await harness("/hub/colors", { doc: { colors: COLORS } });
  await until(servedLayout, (l) => JSON.stringify(l).includes("REVIEWED"), "the hub serving the recordings' strips");
});

test.afterAll(async () => {
  await harness("/hub/colors/reset");
  await resetLayout();
  await harness("/hub/review", { on: false });
  await until(hubStatus, (s) => s.instances.every((i: any) => i.online), "the Lives back at the restarted hub");
});

/**
 * Listens in on the page: its gain's value and the sound behind it, and where
 * in the file its player played.
 */
async function listenIn(page: Page) {
  await page.addInitScript(() => {
    const Player = window.Audio;
    const places: number[] = ((window as any).places = []);
    window.Audio = function () {
      const player = ((window as any).player = new Player());
      for (const event of ["playing", "timeupdate"])
        player.addEventListener(event, () => player.paused || places.push(player.currentTime));
      return player;
    } as any;
    const Real = window.AudioContext;
    window.AudioContext = class extends Real {
      createGain() {
        const gain = super.createGain();
        const ear = super.createAnalyser();
        gain.connect(ear);
        (window as any).heard = () => {
          const wave = new Float32Array(ear.fftSize);
          ear.getFloatTimeDomainData(wave);
          const power = wave.reduce((sum, x) => sum + x * x, 0) / wave.length;
          return { gain: gain.gain.value, db: 10 * Math.log10(power + 1e-12) };
        };
        return gain;
      }
    };
  });
}

const heard = (page: Page): Promise<{ gain: number; db: number }> => page.evaluate(() => (window as any).heard());

/** The level of the tone in the test's recordings, once it has built up (the first 0.2 s of a file are quieter). */
const TONE_DB = -25.3;

/**
 * Waits until a day's first song is open, with nothing of it on its way any
 * more: WebKit reports a read that leaving the page ends as a page error.
 */
async function songOpen(page: Page) {
  await expect(page.getByTestId("review-strips").getByTestId("strip")).toHaveCount(10);
}

/** Opens the page by its address and the service's River Song on it. */
async function openRiver(page: Page) {
  await listenIn(page);
  await page.goto("/review");
  await typePin(page, PIN);
  await expect(page.getByTestId("review")).toBeVisible();
  await page.getByTestId("song").filter({ hasText: "118 River Song" }).nth(1).click();
  await expect(page.getByTestId("song-title")).toHaveText("118 River Song");
  await songOpen(page);
}

/** What a page hears when it comes back from the background. */
const seenAgain = (page: Page) =>
  page.evaluate(() => void document.dispatchEvent(new Event("visibilitychange", { bubbles: true })));

/** Where a second of River Song is on the wave. */
async function onWave(page: Page, second: number) {
  const box = (await page.getByTestId("wave").boundingBox())!;
  return { x: box.x + (box.width * second) / RIVER_S, y: box.y + box.height / 2 };
}

async function seek(page: Page, second: number) {
  const { x, y } = await onWave(page, second);
  await page.mouse.click(x, y);
}

const strip = (page: Page, label: string): Locator => page.locator(`[data-testid="strip"][data-label="${label}"]`);
/** What a strip's fader stands at, as its readout says it. */
const db = (page: Page, label: string): Locator => strip(page, label).getByTestId("db");
const who = (page: Page, label: string): Locator => page.locator(".slot").filter({ has: strip(page, label) }).getByTestId("who");

/** The seconds a text of the page says (`1:45`). */
async function timeOf(page: Page): Promise<number> {
  const [min, sec] = ((await page.getByTestId("time").textContent()) ?? "").split(":").map(Number);
  return min * 60 + sec;
}

/** The column's list of pages, top to bottom. */
const listed = (page: Page) =>
  page
    .locator('.column .seg[data-level="0"] > *')
    .evaluateAll((rows) => rows.map((row) => (row as HTMLElement).dataset.testid));

test.describe("The way to the recordings", () => {
  test("REVIEW in the mixer's list opens them and MIXER leads back", async ({ page }) => {
    await listenIn(page);
    await page.goto("/");
    await typePin(page, PIN);
    const tab = page.getByTestId("review-tab");
    await expect(tab).toHaveText("REVIEW");
    // Beside the pages of the other programs, the last of them.
    await expect.poll(async () => (await listed(page)).slice(-2)).toEqual(["presenter-tab", "review-tab"]);
    let loads = 0;
    page.on("load", () => (loads += 1));
    await tab.click();
    await expect(page).toHaveURL(/\/review$/);
    await expect(page.getByTestId("stage")).toHaveCount(0);
    await songOpen(page);
    await page.getByTestId("play").click();
    await expect.poll(() => timeOf(page)).toBeGreaterThan(0);

    await page.getByTestId("to-mixer").click();
    await expect(page.getByTestId("stage")).toBeVisible();
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByTestId("review")).toHaveCount(0);
    // One page of the app all the way: no load, and the song is over.
    expect(loads).toBe(0);
    expect(await page.evaluate(() => (window as any).player.paused)).toBe(true);
    // The mixer hears its Lives again, and the way is there again.
    await expect(page.getByTestId("ableset-tab")).toHaveAttribute("data-offline", "false");
    await tab.click();
    await songOpen(page);
  });

  test("a phone has it upright, and not on its side, where the rail needs the row", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto("/");
    await typePin(page, PIN);
    await page.getByTestId("thin-burger").click();
    const tab = page.getByTestId("review-tab");
    await expect(tab).toBeInViewport({ ratio: 1 });
    await page.setViewportSize({ width: 844, height: 390 });
    await expect(page.getByTestId("presenter-tab")).toBeVisible();
    await expect(tab).toBeHidden();
    await page.setViewportSize({ width: 390, height: 844 });
    await tab.click();
    await songOpen(page);
  });

  test("a second tap at MIXER's place touches nothing of the mixer, however late its faders come", async ({ page }) => {
    await page.goto("/review");
    await typePin(page, PIN);
    await songOpen(page);
    const app = page.getByTestId("app");
    await expect(app).toHaveAttribute("data-guard", "false");
    // The hub answers slowly: the faders come long after the tap.
    await page.route("**/api/layout", async (route) => {
      await new Promise((done) => setTimeout(done, 1000));
      await route.continue();
    });
    const key = (await page.getByTestId("to-mixer").boundingBox())!;
    // What takes a touch as soon as the faders are there: at the key's place,
    // and on their caps (which take one also in a part that takes none).
    const seen = page.evaluate(
      ([x, y]) =>
        new Promise((done) => {
          const under = (x: number, y: number) => (document.elementFromPoint(x, y) as HTMLElement | null)?.dataset.testid;
          const app = document.querySelector('[data-testid="app"]')!;
          new MutationObserver((_, watch) => {
            if (!document.querySelector(".fader-cap")) return;
            watch.disconnect();
            // After all of this change is done, before any timer set in it.
            setTimeout(() => {
              const caps = [...document.querySelectorAll(".fader-cap")].map((cap) => cap.getBoundingClientRect());
              const shown = caps.filter((c) => c.width > 0 && c.top > 0 && c.bottom < innerHeight && c.left > 0 && c.right < innerWidth);
              const hit = shown.map((c) => under(c.x + c.width / 2, c.y + c.height / 2));
              done({ guard: app.getAttribute("data-guard"), key: under(x, y), caps: [...new Set(hit)] });
            });
          }).observe(app, { childList: true, subtree: true });
        }),
      [key.x + key.width / 2, key.y + key.height / 2],
    );
    await page.getByTestId("to-mixer").click();
    expect(await seen).toEqual({ guard: "true", key: "app", caps: ["app"] });
    await expect(app).toHaveAttribute("data-guard", "false");
    // A new layout under the finger guards nothing: only the turn does.
    const guarded = app.evaluate(
      (el) =>
        new Promise((done) => {
          const watch = new MutationObserver(() => done(true));
          watch.observe(el, { attributeFilter: ["data-guard"] });
          setTimeout(() => done(false), 4000);
        }),
    );
    const edited = reviewedLayout();
    edited.pages.find((p: any) => p.id === "foh").rail.find((c: any) => c.label === "ZVUKAR").label = "ZVUKAR B";
    await harness("/hub/layout", { layout: edited });
    try {
      await expect(page.locator('[data-testid="param-toggle"][data-label="ZVUKAR B"]')).toBeVisible();
      expect(await guarded).toBe(false);
    } finally {
      await harness("/hub/layout", { layout: reviewedLayout() });
      await until(servedLayout, (l) => !JSON.stringify(l).includes("ZVUKAR B"), "the layout as it was");
    }
  });

  test("the mixer's connection ends with it, and each way back opens one", async ({ page }) => {
    const sockets: WebSocket[] = [];
    page.on("websocket", (ws) => void (HUB_SOCKET.test(ws.url()) && sockets.push(ws)));
    const open = () => sockets.filter((ws) => !ws.isClosed()).length;
    await openSurface(page);
    expect(sockets.length).toBe(1);
    for (let turn = 1; turn <= 3; turn++) {
      await page.getByTestId("review-tab").click();
      await songOpen(page);
      await expect.poll(open, "none while the recordings are open").toBe(0);
      await page.getByTestId("to-mixer").click();
      await expect(page.getByTestId("surface")).toHaveAttribute("data-connected", "true");
      expect([sockets.length, open()]).toEqual([turn + 1, 1]);
    }
    // The hub was never away: no reconnect of the page's in its reports.
    const ua = await page.evaluate(() => navigator.userAgent);
    const since = Math.floor(Date.now() / 1000);
    await seenAgain(page);
    const report = await until(
      async () => (await hubStatus()).client_reports.find((r: any) => r.ua === ua && r.at >= since && r.kind === "visibility"),
      (r) => r !== undefined,
      "the page's report",
    );
    expect(report.reconnects).toBe("0");
  });

  test("a key held at the turn lets go", async ({ page }) => {
    const HAND4 = track("Hand4 #");
    const live = await LiveClient.open();
    try {
      await live.set("band", HAND4, "mute", true);
      await openSurface(page);
      // It opens the mic while it is pressed; another finger turns the page.
      const talk = page.locator('[data-testid="param-toggle"][data-label="ZVUKAR"]');
      await ready(talk);
      await dispatchPointer(talk, [{ type: "pointerdown" }], 41);
      await until(() => live.get("band", HAND4, "mute"), (v) => v === false, "open while held");
      await dispatchPointer(page.getByTestId("review-tab"), [{ type: "pointerdown" }, { type: "pointerup" }], 42, false);
      await expect(page.getByTestId("review")).toBeVisible();
      await until(() => live.get("band", HAND4, "mute"), (v) => v === true, "closed at the turn");
      await songOpen(page);
    } finally {
      await live.set("band", HAND4, "mute", true);
      live.close();
    }
  });

  test("what the flight recorder sent last is sent again after a turn", async ({ page }) => {
    // The first connection swallows the last batches and what would prove
    // them, as one that ends with them on their way.
    let swallow = false;
    let swallowed = "";
    const sockets: WebSocketRoute[] = [];
    await page.routeWebSocket(HUB_SOCKET, (ws) => {
      const first = sockets.push(ws) === 1;
      const server = ws.connectToServer();
      ws.onMessage((message) => {
        if (first && swallow && /^\{"type":"(trace|ping)"/.test(String(message))) swallowed += message;
        else server.send(message);
      });
      server.onMessage((message) => ws.send(message));
    });
    await openSurface(page);
    swallow = true;
    const talk = page.locator('[data-testid="param-toggle"][data-label="ZVUKAR"]');
    await ready(talk);
    const from = await page.evaluate(() => performance.timeOrigin + performance.now());
    await dispatchPointer(talk, [{ type: "pointerdown" }, { wait: 50 }, { type: "pointerup" }], 43);
    const touches = async () =>
      pageEvents(await hubEvents())
        .filter((e: any) => e.ev === "touch" && e.t >= from && e.pointer === 43)
        .map((e: any) => e.what);
    await expect.poll(() => /"pointer":43[^}]*"what":"up"/.test(swallowed), { timeout: 10_000 }).toBe(true);
    expect(await touches()).toEqual([]);
    await page.getByTestId("review-tab").click();
    await songOpen(page);
    await page.getByTestId("to-mixer").click();
    await until(touches, (got) => got.length === 2, "the touch in the hub's log");
    expect(await touches()).toEqual(["down", "up"]);
  });

  test("its address opens it after the login and after a reload", async ({ page }) => {
    await page.goto("/review");
    await typePin(page, PIN);
    await expect(page.getByTestId("review")).toBeVisible();
    await expect(page).toHaveURL(/\/review$/);
    await songOpen(page);
    await page.reload();
    await expect(page.getByTestId("review")).toBeVisible();
    await songOpen(page);
  });

  test("it asks the hub for the recordings and writes nothing", async ({ page }) => {
    const sockets: string[] = [];
    page.on("websocket", (ws) => sockets.push(ws.url()));
    await page.goto("/review");
    await typePin(page, PIN);
    await songOpen(page);
    const asked = new Set<string>();
    page.on("request", (r) => asked.add(`${r.method()} ${new URL(r.url()).pathname}`));
    await page.getByTestId("song").filter({ hasText: "118 River Song" }).nth(1).click();
    await expect(page.getByTestId("song-title")).toHaveText("118 River Song");
    await songOpen(page);
    await page.getByTestId("play").click();
    await expect.poll(() => timeOf(page)).toBeGreaterThan(0);
    await seek(page, 105);
    expect(sockets).toEqual([]);
    // The app's own words on its health (#26) and use (#291) are any page's.
    const own = [...asked].filter((ask) => !/^POST \/api\/(client-report|ui-usage)$/.test(ask));
    expect(own.length).toBeGreaterThan(0);
    for (const ask of own) expect(ask).toMatch(/^GET \/api\/review\//);
  });

  test("the MBC operator comes to the mixer", async ({ page }) => {
    expect(MBC_PIN, "E2E_MBC_PIN is set by the job").not.toBe("");
    await page.goto("/review");
    await typePin(page, MBC_PIN);
    await expect(page.getByTestId("login-line")).toHaveText("logged in: MBC");
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByTestId("review-tab")).toHaveCount(0);
    const cookie = await loginOf(page);
    const refused = await fetch(`${BASE}/api/review/days`, { headers: { cookie } });
    expect(refused.status).toBe(403);
  });
});

test.describe("The recordings' page", () => {
  /** `SUN 20.12` of `2026-12-20`. */
  const dayText = (day: string) => {
    const [, month, date] = day.split("-").map(Number);
    const name = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"][new Date(`${day}T12:00:00Z`).getUTCDay()];
    return `${name} ${date}.${month}`;
  };

  test("lists the day's songs, the rehearsal's and the service's", async ({ page }) => {
    await page.goto("/review");
    await typePin(page, PIN);
    await expect(page.getByTestId("day")).toHaveText(dayText(days[0]));
    await expect(page.getByTestId("part")).toHaveText(["REHEARSAL08:56", "SERVICE10:01"]);
    // The take of 12 s is kept, and not in the list.
    await expect(page.getByTestId("song")).toHaveText([
      "031 Morning Light3:19",
      "118 River Song3:28",
      "072 Open Sky4:16",
      "031 Morning Light3:20",
      "118 River Song3:37",
      "072 Open Sky4:17",
      "205 Quiet Water4:17",
      "144 New Day3:02",
    ]);
    // The service's first song is open.
    await expect(page.getByTestId("song-title")).toHaveText("031 Morning Light");
    await expect(page.getByTestId("wall")).toHaveText("Band mix to the PA · 10:01:02");
    await expect(page.getByTestId("day-newer")).toBeDisabled();
    await page.getByTestId("day-older").click();
    await expect(page.getByTestId("day")).toHaveText(dayText(days[1]));
    await expect(page.getByTestId("song")).toHaveText(["072 Open Sky0:40"]);
    await expect(page.getByTestId("part")).toHaveText(["SONGS18:30"]);
    await expect(page.getByTestId("day-older")).toBeDisabled();
    await page.getByTestId("day-newer").click();
    await expect(page.getByTestId("song")).toHaveCount(8);
    // One whose sound has a gap says so.
    await page.getByTestId("song").filter({ hasText: "205 Quiet Water" }).click();
    await expect(page.getByTestId("missing")).toHaveText("1.0 s of sound missing");
  });

  test("shows what stood at the moment that plays", async ({ page }) => {
    await openRiver(page);
    // It stands at the beginning, before anybody touched a fader.
    await expect(page.getByTestId("time")).toHaveText("0:00");
    await expect(page.getByTestId("bar")).toHaveText("BAR 1");
    for (const label of ["VOX 1", "VOX 2", "VOX 4", "BACKING", "PA"]) await expect(db(page, label)).toHaveText("0.0");
    await expect(page.getByTestId("who")).toHaveCount(0);

    // The strips move by themselves while it plays: VOX 4 goes at 0:13.
    await page.getByTestId("play").click();
    await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "true");
    await seek(page, 12);
    await expect(db(page, "VOX 4")).toHaveText("−2.0", { timeout: 10_000 });
    await expect(who(page, "VOX 4")).toHaveText("HAND");
    await expect(db(page, "VOX 2")).toHaveText("0.0");

    // 1:45 of the approved picture.
    await seek(page, 105);
    await expect(page.getByTestId("time")).toHaveText(/^1:4[4-7]$/);
    await expect(page.getByTestId("bar")).toHaveText(/^BAR 4[5-7]$/);
    await expect(db(page, "VOX 2")).toHaveText("−8.0");
    await expect(db(page, "BACKING")).toHaveText("3.0");
    await expect(db(page, "REVERB")).toHaveText("−6.0");
    await expect(who(page, "REVERB")).toHaveText("RULE");
    await expect(who(page, "BACKING")).toHaveText("HAND");
    await expect(who(page, "VOX 1")).toHaveCount(0);
    await expect(page.getByTestId("wall")).toHaveText(/ · 10:06:(1[789]|2\d)$/);
    // A mic at its input, below and at its target; the backing after its fader.
    const loud = (label: string) => strip(page, label).getByTestId("lufs");
    await expect(loud("VOX 2")).toHaveText(/^−(29\.[89]|30\.\d)$/);
    await expect(loud("VOX 2")).toHaveAttribute("data-kind", "in");
    await expect(loud("VOX 4")).toHaveText(/^−2[56]\.\d$/);
    await expect(loud("BACKING")).toHaveText(/^−1[23]\.\d$/);
    await expect(loud("BACKING")).toHaveAttribute("data-kind", "out");
    await expect(strip(page, "PA")).not.toHaveAttribute("data-lufs");
    // Each in its colour of the mixer; one without a colour is grey.
    const colour = (label: string) =>
      strip(page, label).getByTestId("mute").evaluate((el) => (el as HTMLElement).style.getPropertyValue("--tc"));
    expect(await colour("VOX 1")).toBe("#de8a4e");
    expect(await colour("VOX 2")).toBe("#4bb3a6");
    expect(await colour("PA")).toBe("#d6b24e");
    expect(await colour("REVERB")).toBe("#73738a");

    // Back to the beginning: everything stands as it stood.
    await seek(page, 2);
    await expect(page.getByTestId("bar")).toHaveText(/^BAR [12]$/);
    await expect(db(page, "VOX 2")).toHaveText("0.0");
    await expect(page.getByTestId("who")).toHaveCount(0);
  });

  test("tells a rule, Live's automation, a mute and a jump of the set apart", async ({ page }) => {
    await openRiver(page);
    // What Live's automation does moves a strip, and is nobody's move.
    await seek(page, 130);
    await expect(db(page, "VOX 3")).toHaveText("−4.0");
    await expect(who(page, "VOX 3")).toHaveCount(0);
    await expect(page.getByTestId("change").filter({ hasText: "VOX 3" })).toHaveCount(0);
    // A mute, and open again.
    const muted = strip(page, "VOX 5").getByTestId("mute");
    await seek(page, 152);
    await expect(muted).toHaveAttribute("data-muted", "true");
    await seek(page, 162);
    await expect(muted).toHaveAttribute("data-muted", "false");
    // The set jumped back at 3:15: the bar with it.
    await seek(page, 190);
    await expect(page.getByTestId("bar")).toHaveText(/^BAR 8[12]$/);
    await seek(page, 197);
    await expect(page.getByTestId("bar")).toHaveText(/^BAR 3[34]$/);
  });

  test("is as loud as it was in the hall", async ({ page }) => {
    await openRiver(page);
    await page.getByTestId("play").click();
    await expect.poll(async () => Math.abs((await heard(page)).db - TONE_DB)).toBeLessThan(0.5);
    expect((await heard(page)).gain).toBeCloseTo(1, 2);
    // The PA 6 dB down; the bus before the tap, whose fader is in the sound
    // already; the band's mix muted.
    await seek(page, 64);
    await expect(db(page, "PA")).toHaveText("−6.0");
    await expect.poll(async () => (await heard(page)).gain).toBeCloseTo(10 ** (-6 / 20), 2);
    await expect.poll(async () => Math.abs((await heard(page)).db - (TONE_DB - 6))).toBeLessThan(0.5);
    await seek(page, 78);
    await expect.poll(async () => (await heard(page)).gain).toBeCloseTo(1, 2);
    await expect.poll(async () => Math.abs((await heard(page)).db - TONE_DB)).toBeLessThan(0.5);
    await seek(page, 183);
    await expect.poll(async () => (await heard(page)).db).toBeLessThan(-90);
    await expect(page.getByTestId("time")).toHaveText(/^3:0[2-8]$/);

    await page.getByTestId("play").click();
    await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "false");
    const still = await page.getByTestId("time").textContent();
    await page.waitForTimeout(1200);
    await expect(page.getByTestId("time")).toHaveText(still!);
  });

  test("a finger along the wave carries everything with it", async ({ page }) => {
    await openRiver(page);
    const from = await onWave(page, 30);
    const to = await onWave(page, 105);
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move((from.x + to.x) / 2, from.y, { steps: 4 });
    await page.mouse.move(to.x, to.y, { steps: 4 });
    // Before the finger is lifted.
    await expect(page.getByTestId("time")).toHaveText(/^1:4[45]$/);
    await expect(page.getByTestId("bar")).toHaveText(/^BAR 4[56]$/);
    await expect(db(page, "VOX 2")).toHaveText("−8.0");
    const cursor = (await page.getByTestId("cursor").boundingBox())!;
    expect(Math.abs(cursor.x - to.x)).toBeLessThan(4);
    await page.mouse.up();
    await expect(page.getByTestId("time")).toHaveText(/^1:4[45]$/);
    await expect(db(page, "BACKING")).toHaveText("3.0");
    // Nobody can move a strip.
    const cap = (await strip(page, "VOX 1").locator(".fader").boundingBox())!;
    await page.mouse.move(cap.x + cap.width / 2, cap.y + cap.height / 4);
    await page.mouse.down();
    await page.mouse.move(cap.x + cap.width / 2, cap.y + cap.height * 0.8, { steps: 5 });
    await page.mouse.up();
    await expect(db(page, "VOX 1")).toHaveText("0.0");
  });

  test("in the background it goes on as loud as it was in the hall", async ({ page }) => {
    // A page behind another one, or a locked screen: the sound plays, no frame comes.
    await page.addInitScript(() => {
      const next = window.requestAnimationFrame.bind(window);
      window.requestAnimationFrame = (draw) => ((window as any).behind ? 0 : next(draw));
    });
    await openRiver(page);
    await page.getByTestId("play").click();
    await seek(page, 57);
    await expect(page.getByTestId("time")).toHaveText(/^0:5[78]$/);
    await page.evaluate(() => ((window as any).behind = true));
    // The PA goes 6 dB down at 1:00.
    await expect.poll(async () => (await heard(page)).gain, { timeout: 10_000 }).toBeCloseTo(10 ** (-6 / 20), 2);
    await expect(page.getByTestId("time")).toHaveText(/^0:5[78]$/);
  });

  test("a moment picked before the sound is here is where it begins", async ({ page }) => {
    let send = () => {};
    const sent = new Promise<void>((done) => (send = done));
    await page.route("**/api/review/sound*", async (route) => {
      await sent;
      await route.continue();
    });
    await openRiver(page);
    await seek(page, 105.5);
    await expect(page.getByTestId("time")).toHaveText("1:45");
    await expect(db(page, "VOX 2")).toHaveText("−8.0");
    await page.getByTestId("play").click();
    await expect(page.getByTestId("time")).toHaveText("1:45");
    send();
    await expect(page.getByTestId("time")).toHaveText(/^1:4[6-9]$/);
    await expect(db(page, "BACKING")).toHaveText("3.0");
    await expect.poll(async () => (await heard(page)).db).toBeGreaterThan(-40);
    const places: number[] = await page.evaluate(() => (window as any).places);
    expect(Math.min(...places), "nothing of the beginning was played").toBeGreaterThan(105);
  });

  test("of songs picked one after the other the last one opens, and plays on", async ({ page }) => {
    await openRiver(page);
    await page.getByTestId("play").click();
    await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "true");
    const songs = page.getByTestId("song");
    await songs.nth(5).click();
    await songs.nth(7).click();
    await songs.nth(7).click();
    await expect(page.getByTestId("song-title")).toHaveText("144 New Day");
    await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "true");
    await expect.poll(() => timeOf(page)).toBeGreaterThan(0);
  });

  test("a finger still on the wave of a song that is gone holds nothing", async ({ page }) => {
    await openRiver(page);
    const { x, y } = await onWave(page, 100);
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + 60, y, { steps: 3 });
    await expect.poll(() => timeOf(page)).toBeGreaterThan(100);
    await page.getByTestId("song").nth(7).dispatchEvent("click");
    await expect(page.getByTestId("song-title")).toHaveText("144 New Day");
    await expect(page.getByTestId("time")).toHaveText("0:00");
    await page.mouse.up();
    await expect(page.getByTestId("time")).toHaveText("0:00");
  });

  test("the day before and back, before either answered, opens the day once", async ({ page }) => {
    await openRiver(page);
    const songs = page.getByTestId("song");
    const slow = async (route: any) => {
      await new Promise((done) => setTimeout(done, 400));
      await route.continue();
    };
    await page.route("**/api/review/songs*", slow);
    await page.getByTestId("day-older").click();
    await page.getByTestId("day-newer").click();
    await expect(songs).toHaveCount(8);
    await songs.nth(2).click();
    await expect(page.getByTestId("song-title")).toHaveText("072 Open Sky");
    await page.waitForTimeout(900);
    await expect(page.getByTestId("song-title")).toHaveText("072 Open Sky");
    await page.unroute("**/api/review/songs*");
  });

  test("a page opened before anything was recorded has it once it is seen again", async ({ page }) => {
    await page.route("**/api/review/days", (route) => route.fulfill({ json: { days: [] } }));
    await page.goto("/review");
    await typePin(page, PIN);
    await expect(page.getByTestId("review-note")).toHaveText("Nothing is recorded yet");
    await expect(page.getByTestId("day")).toHaveText("—");
    await page.unroute("**/api/review/days");
    await seenAgain(page);
    await expect(page.getByTestId("song")).toHaveCount(8);
    await songOpen(page);
    await expect(page.getByTestId("review-note")).toHaveCount(0);
  });

  test("seen again after a while it is up to date and stands where it stood", async ({ page }) => {
    await openRiver(page);
    await seek(page, 105.5);
    // A recording of today came meanwhile.
    const today = new Date(new Date(`${days[0]}T12:00:00Z`).getTime() + 86_400_000).toISOString().slice(0, 10);
    await page.route("**/api/review/days", (route) => route.fulfill({ json: { days: [today, ...days] } }));
    await expect(page.getByTestId("day-newer")).toBeDisabled();
    await seenAgain(page);
    await expect(page.getByTestId("day-newer")).toBeEnabled();
    await expect(page.getByTestId("day")).toHaveText(dayText(days[0]));
    await expect(page.getByTestId("song-title")).toHaveText("118 River Song");
    await expect(page.getByTestId("time")).toHaveText("1:45");
    // The hub was updated: the page takes the new one's.
    await page.unroute("**/api/review/days");
    await page.route("**/api/version", (route) => route.fulfill({ json: { version: "0.0.0-other", git_hash: "", branch: "", build_time: "" } }));
    await page.evaluate(() => ((window as any).before = true));
    await seenAgain(page);
    await expect.poll(() => page.evaluate(() => (window as any).before ?? false).catch(() => true)).toBe(false);
    await expect(page.getByTestId("song-title")).toHaveText("031 Morning Light");
  });

  test("says what the engineer changed, and plays from there", async ({ page }) => {
    await openRiver(page);
    const changes = page.getByTestId("change");
    await expect(changes).toHaveText([
      /^VOX 2\s*8 dB quieter from 1:22 to 3:37$/,
      /^VOX 4\s*2 dB quieter the whole song$/,
      /^VOX 5\s*muted from 2:30 to 2:40$/,
      /^BACKING\s*3 dB louder from 1:41 to 3:37$/,
    ]);
    await expect(page.getByTestId("said")).toHaveText([
      "All other faders stayed where the automation has them.",
      "Microphones of VOX 2, VOX 3 and VOX 5 came in 4 to 6 dB too quiet that day.",
      "The backing tracks came in 2 dB louder than in the other songs.",
    ]);
    // Each begins at its mark over the wave.
    await expect(page.getByTestId("dot")).toHaveCount(4);
    // A tap on the words plays from where the change begins, one on its way
    // through the song from the place under it.
    await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "false");
    await changes.nth(3).locator("em").click();
    await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "true");
    await expect(page.getByTestId("time")).toHaveText(/^1:4[1-4]$/);
    const way = changes.nth(0).getByTestId("way");
    const box = (await way.boundingBox())!;
    await way.click({ position: { x: (box.width * 180) / RIVER_S, y: box.height / 2 } });
    await expect(page.getByTestId("time")).toHaveText(/^3:0[0-3]$/);
    await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "true");
    // The cursor on every way stands where the wave's does.
    const u = (await way.locator("u").boundingBox())!;
    expect(Math.abs(u.x - (box.x + (box.width * 181) / RIVER_S))).toBeLessThan(box.width / 40);
    // A song nobody touched.
    await page.getByTestId("day-older").click();
    await expect(page.getByTestId("song-title")).toHaveText("072 Open Sky");
    await expect(page.getByTestId("said")).toHaveText(["Nothing: the automation alone."]);
    await expect(changes).toHaveCount(0);
    await expect(page.getByTestId("dot")).toHaveCount(0);
  });

  test.describe("with the faders somebody wants", () => {
    const strips = (page: Page) => page.getByTestId("review-strips").getByTestId("strip");
    const ALL = ["VOX 1", "VOX 2", "VOX 3", "VOX 4", "VOX 5", "VOCALS", "BAND", "BACKING", "REVERB", "PA"];
    const without = (...gone: string[]) => ALL.filter((label) => !gone.includes(label));
    const labels = (page: Page) => strips(page).evaluateAll((all) => all.map((one) => (one as HTMLElement).dataset.label));
    const cross = (page: Page, label: string) => page.locator(".slot").filter({ has: strip(page, label) }).getByTestId("hide");
    const back = (page: Page) => page.getByTestId("unhide");

    /** Everything is shown again, whatever a test left. */
    test.beforeEach(async ({ page }) => {
      await openRiver(page);
      const all = await page.evaluate(async () => {
        const body = JSON.stringify({ hidden: [] });
        const headers = { "content-type": "application/json" };
        return (await fetch("/api/review/view", { method: "PUT", headers, body })).status;
      });
      expect(all).toBe(204);
      await page.reload();
      await songOpen(page);
      await page.getByTestId("song").filter({ hasText: "118 River Song" }).nth(1).click();
      await expect(page.getByTestId("song-title")).toHaveText("118 River Song");
      await songOpen(page);
    });

    test("hides and shows them for every page and recording", async ({ page, context }) => {
      const key = page.getByTestId("choose");
      await expect(key).toHaveText("FADERS");
      // Only what can be heard on the recording is there to be chosen.
      expect(await labels(page)).toEqual(ALL);
      await expect(page.getByTestId("hide")).toHaveCount(0);
      await expect(page.getByTestId("hidden")).toBeHidden();
      await key.click();
      await expect(key).toHaveText("DONE");
      await expect(page.getByTestId("hide")).toHaveCount(10);
      await expect(back(page)).toHaveCount(0);
      for (const label of ["BAND", "REVERB", "PA"]) await cross(page, label).click();
      expect(await labels(page)).toEqual(without("BAND", "REVERB", "PA"));
      await expect(back(page)).toHaveText(["+BAND", "+REVERB", "+PA"]);
      await back(page).nth(1).click();
      expect(await labels(page)).toEqual(without("BAND", "PA"));
      await key.click();
      await expect(key).toHaveText("FADERS");
      await expect(page.getByTestId("hidden")).toBeHidden();
      await expect(page.getByTestId("hide")).toHaveCount(0);
      // What is left stands and moves as before.
      await seek(page, 105);
      await expect(db(page, "VOX 2")).toHaveText("−8.0");
      await expect(who(page, "REVERB")).toHaveText("RULE");
      // Another song, and another page.
      await page.getByTestId("song").nth(7).click();
      await expect(page.getByTestId("song-title")).toHaveText("144 New Day");
      await expect(strips(page)).toHaveCount(8);
      const other = await context.newPage();
      await other.goto("/review");
      await expect(strips(other)).toHaveCount(8);
      expect(await labels(other)).toEqual(without("BAND", "PA"));
      // One that comes back stands where the song is.
      await other.getByTestId("song").filter({ hasText: "118 River Song" }).nth(1).click();
      await expect(other.getByTestId("song-title")).toHaveText("118 River Song");
      await expect(strips(other)).toHaveCount(8);
      await seek(other, 64);
      await other.getByTestId("choose").click();
      await other.getByTestId("unhide").filter({ hasText: "PA" }).click();
      await expect(db(other, "PA")).toHaveText("−6.0");
      await other.getByTestId("choose").click();
      await expect(other.getByTestId("choose")).toHaveText("FADERS");
      await other.close();
    });

    test("a hidden fader's changes are told too", async ({ page }) => {
      await page.getByTestId("choose").click();
      await cross(page, "BACKING").click();
      await page.getByTestId("choose").click();
      await expect(strips(page)).toHaveCount(9);
      await expect(page.getByTestId("change").filter({ hasText: "BACKING" })).toHaveCount(1);
    });

    test.describe("and a hub that does not keep the choice", () => {
      test.use({ allowedConsole: [{ text: /^Failed to load resource: /, url: /\/api\/review\/view/ }] });

      test("the page says so, and DONE sends it again", async ({ page }) => {
        const refuse = { status: 500, json: { code: "WRITE_FAILED", message: "the choice could not be kept" } };
        await page.route("**/api/review/view", (route) => route.fulfill(refuse));
        const key = page.getByTestId("choose");
        await key.click();
        await cross(page, "BAND").click();
        await key.click();
        await expect(page.getByTestId("review-note")).toHaveText("The choice could not be kept, press DONE again");
        await expect(key).toHaveText("DONE");
        await expect(back(page)).toHaveText(["+BAND"]);
        await page.unroute("**/api/review/view");
        await key.click();
        await expect(key).toHaveText("FADERS");
        await expect(page.getByTestId("review-note")).toHaveCount(0);
        await expect(strips(page)).toHaveCount(9);
      });
    });
  });

  test.describe("whose sound does not come", () => {
    test.use({ allowedConsole: [{ text: /^Failed to load resource: /, url: /\/api\/review\/(sound|days|history)/ }] });

    test("says so, and plays at the next press", async ({ page }) => {
      await page.route("**/api/review/sound*", (route) => route.abort("connectionrefused"));
      await openRiver(page);
      await expect(page.getByTestId("sound-trouble")).toHaveText("The recording does not play: check the connection, then press play again");
      await seek(page, 105.5);
      await page.unroute("**/api/review/sound*");
      await page.getByTestId("play").click();
      await expect(page.getByTestId("time")).toHaveText(/^1:4[6-9]$/);
      await expect(db(page, "BACKING")).toHaveText("3.0");
      await expect(page.getByTestId("sound-trouble")).toHaveCount(0);
    });

    test("that fails after play was pressed plays at the next press too", async ({ page }) => {
      let send = () => {};
      const sent = new Promise<void>((done) => (send = done));
      await page.route("**/api/review/sound*", async (route) => {
        await sent;
        await route.abort("connectionreset");
      });
      await openRiver(page);
      await page.getByTestId("play").click();
      await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "true");
      send();
      await expect(page.getByTestId("sound-trouble")).toBeVisible();
      await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "false");
      await page.unroute("**/api/review/sound*");
      await page.getByTestId("play").click();
      await expect.poll(() => timeOf(page)).toBeGreaterThan(0);
      await expect(page.getByTestId("sound-trouble")).toHaveCount(0);
    });

    test("nor its history is not asked for for ever", async ({ page }) => {
      let asked = 0;
      await page.route("**/api/review/history*", (route) => {
        asked += 1;
        return route.fulfill({ status: 404, json: { code: "NO_RECORDING", message: "no recording of that name" } });
      });
      await page.goto("/review");
      await typePin(page, PIN);
      await expect(page.getByTestId("review-note")).toHaveText("This recording cannot be opened");
      await page.waitForTimeout(2500);
      expect(asked).toBe(1);
      await page.unroute("**/api/review/history*");
      await page.getByTestId("song").nth(4).click();
      await expect(page.getByTestId("song-title")).toHaveText("118 River Song");
      await expect(page.getByTestId("review-note")).toHaveCount(0);
    });

    test("asks a hub that does not answer again", async ({ page }) => {
      await page.route("**/api/review/days", (route) => route.abort("connectionrefused"), { times: 1 });
      await page.goto("/review");
      await typePin(page, PIN);
      await expect(page.getByTestId("review-note")).toHaveText("The hub does not answer, asking again");
      await expect(page.getByTestId("song")).toHaveCount(8);
      await expect(page.getByTestId("review-note")).toHaveCount(0);
    });
  });

  test.describe("on a phone", () => {
    test.use({ viewport: { width: 390, height: 844 } });

    test("stands one part under the other and plays", async ({ page }) => {
      await openRiver(page);
      const page_ = await page.evaluate(() => [document.documentElement.scrollWidth, innerWidth]);
      expect(page_[0]).toBeLessThanOrEqual(page_[1]);
      const tops = [];
      for (const id of ["songs", "play", "wave", "review-strips", "moves"]) {
        const box = (await page.getByTestId(id).boundingBox())!;
        expect(box.x, id).toBeGreaterThanOrEqual(0);
        expect(box.x + box.width, id).toBeLessThanOrEqual(390);
        tops.push(box.y);
      }
      expect(tops).toEqual([...tops].sort((a, b) => a - b));
      // The open song is seen, behind the rehearsal's in the row.
      await expect(page.locator(".song.on")).toBeInViewport({ ratio: 1 });
      // The strips are the iPad's, and the row scrolls to the last one.
      expect(Math.round((await strip(page, "VOX 1").boundingBox())!.height)).toBe(366);
      await page.getByTestId("play").click();
      await seek(page, 105);
      await expect(db(page, "VOX 2")).toHaveText("−8.0");
      await strip(page, "PA").scrollIntoViewIfNeeded();
      await expect(strip(page, "PA")).toBeInViewport({ ratio: 0.9 });
      // The page scrolls to its end.
      await page.getByTestId("version").scrollIntoViewIfNeeded();
      await expect(page.getByTestId("version")).toBeInViewport();
      await expect(page.getByTestId("cause").nth(2)).toBeInViewport();
    });
  });
});
