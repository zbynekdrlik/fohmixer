import type { WebSocket } from "@playwright/test";
import { test, expect, type Page } from "./support/fixtures";
import {
  BASE,
  HUB_SOCKET,
  LiveClient,
  centre,
  harness,
  hubStatus,
  impair,
  login,
  openSurface,
  resetLayout,
  ret,
  servedLayout,
  setHidden,
  track,
  until,
  volume,
} from "./support/live";
import { RIVER_S, db, openRiver, reviewedLayout, seek, showAll, songOpen, timeOf } from "./support/review";

// A recording played in the hall (#344; the owner's approved mockup
// docs/mockups/review-pa-v1.html): the PA key of the review's page, the real
// PA's strip beside the recorded ones, what refuses the hall and what ends
// the sound, and the mixer's line. The master Live is
// sim/fixtures/hall-site.json: its track `Hall Play`, its return `PA`.

const PA = ret("PA");
const PLAYER = track("Hall Play");
const CLIP = `${PLAYER} clip_slots 0 clip`;

let live: LiveClient;
/** One login for all reads of the state: the hub keeps only so many. */
let cookie: string;

test.beforeAll(async () => {
  await harness("/host/master/start", { site: "hall" });
  await harness("/hub/review", { on: true, hall: true });
  await harness("/hub/layout", { layout: reviewedLayout({ kind: "return", name: "PA" }) });
  await until(servedLayout, (l) => JSON.stringify(l).includes("REVIEWED"), "the hub serving the recordings' strips");
  await showAll();
  cookie = await login();
  live = await LiveClient.open();
  await until(() => live.playInHall(), (hall) => hall.mine, "a hall that is known to be quiet", 20_000);
  await live.leaveHall();
});

test.afterAll(async () => {
  live?.close();
  await resetLayout();
  await harness("/hub/review", { on: false });
  await harness("/host/master/start", { site: "test" });
  await until(hubStatus, (s) => s.instances.every((i: any) => i.online), "the Lives back at the restarted hub");
});

test.beforeEach(async () => {
  await live.set("master", volume(PA), "value", 0.5);
});

test.afterEach(async () => {
  await impair.block(false);
  await live.call("band", "live_set", "stop_playing");
  await silent();
});

const inHall = async () => (await hubStatus(cookie)).hall;
/** Nobody holds the hall, and nothing of it is left in the master Live. */
async function silent() {
  await until(inHall, (hall) => hall.phase === "off", "nobody in the hall");
  await until(clip, (is) => !is, "the clip gone from the master Live");
}
const clip = () => live.get("master", `${PLAYER} clip_slots 0`, "has_clip");
/** Where in the file the master Live plays, seconds. */
const plays = async (): Promise<number> => ((await live.get("master", CLIP, "is_playing")) ? live.get("master", CLIP, "playing_position") : -1);

/** The song is in the hall; the site's PA is muted unless a test opens it. */
const THERE = /^(In the hall now, not here · \d\d:\d\d:\d\d|PA is muted · hold MUTED to open it)$/;
const key = (page: Page) => page.getByTestId("pa-key");
const wall = (page: Page) => page.getByTestId("wall");
const said = (page: Page) => page.getByTestId("pa-said");
const here = (page: Page): Promise<{ paused: boolean; at: number }> =>
  page.evaluate(() => ({ paused: (window as any).player.paused, at: (window as any).player.currentTime }));

/** Presses PA on a page and waits until its song is the hall's. */
async function toHall(page: Page) {
  await key(page).click();
  await expect(wall(page)).toHaveText(THERE);
  await expect(key(page)).toHaveAttribute("aria-pressed", "true");
}

/** The key is off, and the page has the song again, still, where it was. */
async function isBack(page: Page) {
  await expect(key(page)).toHaveAttribute("aria-pressed", "false");
  await expect(wall(page)).toHaveText(/^Band mix to the PA · /);
  await expect(page.getByTestId("pa-strip")).toHaveCount(0);
  await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "false");
}

test("PA plays the open song in the hall instead of here, from where it is", async ({ page }) => {
  const sockets: WebSocket[] = [];
  page.on("websocket", (ws) => void (HUB_SOCKET.test(ws.url()) && sockets.push(ws)));
  await openRiver(page);
  await page.getByTestId("play").click();
  await seek(page, 105);
  await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "true");
  expect(sockets, "no socket before the key").toEqual([]);

  await toHall(page);
  expect((await here(page)).paused).toBe(true);
  await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "true");
  const at = await until(plays, (s) => s > 0, "the clip in the master Live");
  expect(at).toBeGreaterThan(104);
  expect(at).toBeLessThan(112);
  // The page follows the hall: its time, and everything that stood there.
  await expect.poll(() => timeOf(page)).toBeGreaterThan(at);
  const [there, shown] = [await plays(), await timeOf(page)];
  expect(Math.abs(there - shown)).toBeLessThan(2);
  await expect(db(page, "BACKING")).toHaveText("3.0");

  // A jump, a pause and the way on are the hall's.
  await seek(page, 30);
  await until(plays, (s) => s >= 29 && s < 36, "the hall at 0:30");
  await expect(page.getByTestId("time")).toHaveText(/^0:3\d$/);
  // The overview's too: a tap on a line plays from where its change begins.
  await page.getByTestId("change").filter({ hasText: "BACKING" }).locator("em").click();
  await until(plays, (s) => s >= 100 && s < 107, "the hall at 1:41");
  await page.getByTestId("play").click();
  await until(plays, (s) => s < 0, "a pause in the hall");
  await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "false");
  const still = await timeOf(page);
  await page.waitForTimeout(1200);
  expect(await timeOf(page)).toBe(still);
  await page.getByTestId("play").click();
  await until(plays, (s) => s >= still && s < still + 4, "the hall going on");

  // PA again: silence, and the song is here, still, where it was.
  await key(page).click();
  await isBack(page);
  await silent();
  expect(await live.get("master", "live_set", "is_playing"), "the transport as before").toBe(false);
  const back = await here(page);
  expect(back.paused).toBe(true);
  expect(back.at).toBeGreaterThanOrEqual(still);
  expect(back.at).toBeLessThan(still + 8);
  await expect(said(page)).toHaveCount(0);
  expect(sockets.length).toBe(1);
  await expect.poll(() => sockets[0].isClosed()).toBe(true);
  await page.getByTestId("play").click();
  await expect.poll(async () => (await here(page)).at).toBeGreaterThan(back.at);
});

test("the real PA stands beside the recorded one, and is the only one a hand moves", async ({ page }) => {
  await openRiver(page);
  await expect(page.getByTestId("pa-strip")).toHaveCount(0);
  await toHall(page);
  const now = page.getByTestId("pa-strip");
  await expect(now.locator(".who")).toHaveText("NOW");
  const fader = now.getByTestId("fader");
  await expect(fader).toHaveAttribute("aria-disabled", "false");
  // Closed as it was: nothing of the page opens it.
  const mute = now.getByTestId("mute");
  await expect(mute).toHaveAttribute("data-muted", "true");
  // Nor does a finger that only touches it: the page scrolls on a phone.
  await expect(mute).toHaveAttribute("data-guarded", "true");
  await mute.click();
  // No channel detail here, so no SEL.
  await expect(now.getByTestId("detail-key")).toHaveCount(0);
  const readout = await now.getByTestId("db").textContent();
  const recorded = page.getByTestId("review-strips").locator('[data-label="PA"]').getByTestId("db");
  await expect(recorded).toHaveText("0.0");

  const { x, y } = await centre(fader);
  await page.mouse.move(x, y);
  await page.mouse.down();
  for (let i = 1; i <= 6; i++) await page.mouse.move(x, y - 10 * i);
  await page.mouse.up();
  const moved = await until(() => live.get("master", volume(PA), "value"), (v) => v > 0.52, "the PA moved by the hand");
  await expect(now.getByTestId("db")).not.toHaveText(readout!);
  await expect(recorded).toHaveText("0.0");
  // Another song leaves it where it is.
  await page.getByTestId("song").nth(4).click();
  await expect(page.getByTestId("song-title")).toHaveText("144 New Day");
  await expect(wall(page)).toHaveText(THERE);
  await expect(now).toBeVisible();
  await key(page).click();
  await isBack(page);
  await silent();
  expect(await live.get("master", volume(PA), "value")).toBe(moved);
  expect(await live.get("master", PA, "mute")).toBe(true);
});

test("a band that plays refuses the hall, and one that starts ends it", async ({ page }) => {
  await openRiver(page);
  await live.call("band", "live_set", "start_playing");
  await until(hubStatus, (s) => s.rec?.playing ?? true, "the band's transport at the hub");
  await key(page).click();
  await expect(said(page)).toHaveText("The hall is in use: the band plays");
  await isBack(page);
  await expect(key(page)).toHaveClass(/\bno\b/);
  expect(await clip()).toBe(false);
  // Said for ten seconds.
  await expect(said(page)).toHaveCount(0, { timeout: 12_000 });
  await expect(key(page)).not.toHaveClass(/\bno\b/);

  await live.call("band", "live_set", "stop_playing");
  await page.getByTestId("play").click();
  await expect(async () => {
    if ((await key(page).getAttribute("aria-pressed")) === "false") await key(page).click();
    await expect(wall(page)).toHaveText(THERE, { timeout: 2000 });
  }).toPass({ timeout: 10_000 });
  await until(plays, (s) => s > 0, "the clip in the master Live");
  await live.call("band", "live_set", "start_playing");
  await expect(said(page)).toHaveText("Stopped in the hall: the band plays");
  await isBack(page);
  await silent();
  await expect(key(page)).not.toHaveClass(/\bno\b/);
  await page.waitForTimeout(1000);
  expect(await clip(), "it does not come back by itself").toBe(false);
});

test("a second page takes the hall over, and leaving for the mixer gives it back", async ({ page, context }) => {
  await openRiver(page);
  await page.getByTestId("play").click();
  await toHall(page);
  const errors: string[] = [];
  const other = await context.newPage();
  other.on("console", (m) => void (["error", "warning"].includes(m.type()) && errors.push(m.text())));
  other.on("pageerror", (e) => errors.push(String(e)));
  await other.goto("/review");
  await songOpen(other);
  await toHall(other);
  await expect(said(page)).toHaveText("Stopped in the hall: another page plays there");
  await isBack(page);
  expect(await clip()).toBe(true);
  // Loaded, not played: nothing played on the page that pressed.
  expect(await plays()).toBe(-1);
  await other.getByTestId("play").click();
  await until(plays, (s) => s > 0, "the other page's song");
  await other.getByTestId("to-mixer").click();
  await silent();
  await other.close();
  expect(errors).toEqual([]);
});

test("the song's end gives the hall back", async ({ page }) => {
  await openRiver(page);
  await page.getByTestId("play").click();
  await toHall(page);
  await until(plays, (s) => s > 0, "the clip in the master Live");
  await seek(page, 214);
  await isBack(page);
  // The page's own player stands at the end too; WebKit's says a moment less.
  await expect.poll(() => timeOf(page)).toBeGreaterThanOrEqual(RIVER_S - 1);
  await expect(said(page)).toHaveCount(0);
  await silent();
  expect(await live.get("master", "live_set", "is_playing")).toBe(false);
});

test("a song goes on while its page is hidden, and ends with a page that is left", async ({ page }) => {
  await openRiver(page);
  await page.getByTestId("play").click();
  await toHall(page);
  await until(plays, (s) => s > 0, "the clip in the master Live");
  await setHidden(page, true);
  // Nothing of the page reaches the hub, as from a tab whose timers sleep.
  const at = await plays();
  await impair.stall(3_500);
  await page.waitForTimeout(4_500);
  expect(await plays()).toBeGreaterThan(at + 4);
  await setHidden(page, false);
  // Seen again it has to be heard, and is.
  await page.waitForTimeout(3_000);
  await expect(key(page)).toHaveAttribute("aria-pressed", "true");
  expect(await plays()).toBeGreaterThan(at + 7);
  // Left while nobody looks at it, it says so.
  await setHidden(page, true);
  await page.goto("about:blank");
  await silent();
});

test.describe("the link", () => {
  // A reset of an open socket is a console error in WebKit only (e2e.md).
  // So is a request that a test loses on purpose, and what the page tells
  // the hub of itself and of its uses, which a cut link takes along.
  test.use({
    allowedConsole: [
      [/^WebSocket connection to '.*' failed/, { text: /^Failed to load resource/, url: /\/api\/(review\/hall\/hush|ui-usage|client-report)$/ }],
      { scope: "test" },
    ],
  });

  /** The open song plays in the hall. */
  async function there(page: Page) {
    await openRiver(page);
    await page.getByTestId("play").click();
    await toHall(page);
    await until(plays, (s) => s > 0, "the clip in the master Live");
  }

  /**
   * The page seen again after a sleep in which its socket died: it does not
   * know that yet, so what it says now is lost.
   */
  async function wokeOnADeadSocket(page: Page) {
    await setHidden(page, true);
    await page.waitForTimeout(300);
    await impair.stall(3_000);
    await setHidden(page, false);
  }

  test("a hub that stays away is said, and what became of the song once it is back", async ({ page }) => {
    await openRiver(page);
    // A click is a whole pixel, so the place is up to a pixel before 0:20.
    await seek(page, 20);
    await expect.poll(async () => Math.abs((await timeOf(page)) - 20)).toBeLessThanOrEqual(1);
    const at = await timeOf(page);
    await toHall(page);
    await impair.block(true);
    await impair.drop();
    await expect(wall(page)).toHaveText(/^Waiting for the hub · /);
    const lost = "The hub does not answer: the song may still play in the hall";
    await expect(said(page)).toHaveText(lost, { timeout: 10_000 });
    await expect(key(page)).toHaveAttribute("aria-pressed", "true");
    // Somebody looked at the page, so the hub gave the hall back.
    await silent();
    await impair.block(false);
    await expect(said(page)).toHaveText("It does not play in the hall any more");
    await isBack(page);
    // Loaded, never played: the page has the song where the click put it.
    expect(await timeOf(page)).toBe(at);
  });

  test("a short gap of it leaves the song in the hall", async ({ page }) => {
    await there(page);
    const at = await plays();
    await impair.drop();
    await page.waitForTimeout(3_000);
    expect(await plays()).toBeGreaterThan(at + 2.5);
    await expect(wall(page)).toHaveText(THERE);
    await key(page).click();
    await isBack(page);
    await silent();
  });

  test("a page that slept takes its song up again, and what was pressed first counts", async ({ page }) => {
    await there(page);
    // A locked iPad's socket closes.
    await setHidden(page, true);
    await impair.block(true);
    await impair.drop();
    const at = await plays();
    await page.waitForTimeout(6_000);
    expect(await plays(), "the song goes on").toBeGreaterThan(at + 5);
    await impair.block(false);
    await setHidden(page, false);
    await until(inHall, (hall) => hall.phase === "playing", "the hall playing on");
    await expect(wall(page)).toHaveText(THERE);
    await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "true");
    const [there_, shown] = [await plays(), await timeOf(page)];
    expect(Math.abs(there_ - shown)).toBeLessThan(2);
    // It holds it again: its pause is the hall's.
    await page.getByTestId("play").click();
    await until(plays, (s) => s < 0, "a pause in the hall");
    await page.getByTestId("play").click();
    await until(plays, (s) => s > 0, "the hall going on");

    // The key pressed before the hub is there again.
    await setHidden(page, true);
    await impair.block(true);
    await impair.drop();
    await expect(wall(page)).toHaveText(/^Waiting for the hub · /);
    await setHidden(page, false);
    await key(page).click();
    await isBack(page);
    expect(await clip(), "nobody told the hub yet").toBe(true);
    await impair.block(false);
    await silent();
    await expect(said(page)).toHaveCount(0);
  });

  test("the key pressed on a dead socket ends the song all the same", async ({ page }) => {
    await there(page);
    await wokeOnADeadSocket(page);
    await key(page).click();
    await isBack(page);
    await silent();
    await expect(said(page)).toHaveCount(0);
  });

  test("a pause and the key reach the hall with no socket at all, and try again", async ({ page }) => {
    // Only these requests find a way around the shut link, every second one.
    let tries = 0;
    await page.route("**/api/review/hall/hush", async (route) => {
      if (tries++ % 2 === 0) return route.abort();
      const headers = { ...(await route.request().allHeaders()), origin: BASE };
      await route.fulfill({ response: await route.fetch({ url: `${BASE}/api/review/hall/hush`, headers }) });
    });
    await there(page);
    await setHidden(page, true);
    await impair.block(true);
    await impair.drop();
    await expect(wall(page)).toHaveText(/^Waiting for the hub · /);
    await setHidden(page, false);
    await page.getByTestId("play").click();
    await expect(page.getByTestId("play")).toHaveAttribute("data-playing", "false");
    await until(plays, (s) => s < 0, "a pause in the hall");
    expect((await inHall()).phase).toBe("paused");
    await key(page).click();
    await isBack(page);
    await silent();
    expect(tries).toBe(4);
    await impair.block(false);
    await expect(said(page)).toHaveCount(0);
  });

  test("a page that is loaded again ends the song it had, though its last word was lost", async ({ page }) => {
    let lost = true;
    await page.route("**/api/review/hall/hush", (route) => (lost ? route.abort() : route.continue()));
    await there(page);
    // A hidden page is not missed.
    await setHidden(page, true);
    await impair.block(true);
    await impair.drop();
    await expect(wall(page)).toHaveText(/^Waiting for the hub · /);
    expect(await plays(), "nobody told the hub").toBeGreaterThan(0);
    await impair.block(false);
    await page.reload();
    lost = false;
    await silent();
    await expect(key(page)).toHaveAttribute("aria-pressed", "false");
  });

  test("the mixer opened in the same tab ends it too", async ({ page }) => {
    await there(page);
    await setHidden(page, true);
    await impair.block(true);
    await impair.drop();
    await expect(wall(page)).toHaveText(/^Waiting for the hub · /);
    await impair.block(false);
    await page.route("**/api/review/hall/hush", (route) => route.abort());
    await page.goto(new URL("/", page.url()).href);
    expect(await plays(), "nobody told the hub").toBeGreaterThan(0);
    await page.unroute("**/api/review/hall/hush");
    await silent();
  });

  test("a second tab made of the page leaves its song alone", async ({ page, context }) => {
    await there(page);
    const asked: string[] = [];
    context.on("request", (request) => {
      if (request.url().includes("/api/review/hall/hush")) asked.push(request.postData() ?? "");
    });
    // It gets a copy of what the tab keeps.
    await page.evaluate(() => sessionStorage.setItem("copied", "yes"));
    const [copy] = await Promise.all([
      context.waitForEvent("page"),
      page.evaluate(() => void window.open(location.href)),
    ]);
    await expect(key(copy)).toHaveAttribute("aria-pressed", "false");
    expect(await copy.evaluate(() => sessionStorage.getItem("copied"))).toBe("yes");
    expect(asked).toEqual([]);
    expect(await plays()).toBeGreaterThan(0);
    await copy.close();
    await key(page).click();
    await silent();
  });

  test("leaving for the mixer with the hub lost ends the song", async ({ page }) => {
    await there(page);
    await setHidden(page, true);
    await impair.block(true);
    await impair.drop();
    await expect(wall(page)).toHaveText(/^Waiting for the hub · /);
    await setHidden(page, false);
    await page.getByTestId("to-mixer").click();
    await expect(page.getByTestId("review")).toHaveCount(0);
    expect(await plays(), "nobody told the hub yet").toBeGreaterThan(0);
    await impair.block(false);
    await silent();
  });
});

test("the page says that the PA is muted, and where it stood that day", async ({ page }) => {
  await openRiver(page);
  await toHall(page);
  const now = page.getByTestId("pa-strip");
  await expect(wall(page)).toHaveText("PA is muted · hold MUTED to open it");
  await expect(now.getByTestId("that-day")).toHaveText("SUN 0.0");
  // The line stands where the cap does at the same level.
  await live.set("master", volume(PA), "value", 0.85);
  await expect(now.getByTestId("db")).toHaveText("0.0");
  const middle = async (id: string) => {
    const { y, height } = (await now.getByTestId(id).boundingBox())!;
    return y + height / 2;
  };
  await expect.poll(async () => Math.abs((await middle("stood")) - (await middle("fader-cap")))).toBeLessThan(1.5);
  const line = await middle("stood");
  await live.set("master", volume(PA), "value", 0.5);
  await expect.poll(async () => (await middle("fader-cap")) - line).toBeGreaterThan(50);
  expect(await middle("stood")).toBe(line);
  // It moves with the recording: the PA was down from 1:00 to 1:10. The
  // words stay beside the meter, a longer level under its day.
  const words = async () => (await now.getByTestId("that-day").boundingBox())!;
  const beside = async () => {
    const [{ x, width }, meter] = [await words(), (await now.getByTestId("meter").boundingBox())!];
    expect(x + width).toBeLessThanOrEqual(meter.x);
  };
  expect((await words()).height).toBeLessThan(15);
  await beside();
  await seek(page, 62);
  await expect(now.getByTestId("that-day")).toHaveText("SUN −6.0");
  expect(await middle("stood")).toBeGreaterThan(line + 20);
  await beside();
  await seek(page, 0.5);
  await expect(now.getByTestId("that-day")).toHaveText("SUN 0.0");
  try {
    await live.set("master", PA, "mute", false);
    await expect(wall(page)).toHaveText(/^In the hall now, not here · 10:04:\d\d$/);
  } finally {
    await live.set("master", PA, "mute", true);
  }
  await expect(wall(page)).toHaveText("PA is muted · hold MUTED to open it");
  await key(page).click();
  await isBack(page);
});

test("the mixer says while it plays, whoever plays it", async ({ page }) => {
  await page.setViewportSize({ width: 1194, height: 834 });
  await openSurface(page);
  const foot = page.getByTestId("column-foot");
  const line = foot.getByTestId("hall-line");
  const keys = page.locator('[data-testid="column"] .btn, [data-testid="column"] button');
  const tops = () => keys.evaluateAll((all) => all.map((k) => Math.round(k.getBoundingClientRect().top)));
  await expect(foot.getByTestId("now-line")).toHaveCount(1);
  await expect(line).toHaveCount(0);
  // The column gives the stage's picture its room a moment after a resize:
  // the keys stand once two reads a quarter of a second apart are the same.
  let still: number[] = [];
  const stands = async () => {
    const before = still;
    still = await tops();
    return still.length > 8 && still.join() === before.join();
  };
  await expect.poll(stands, { intervals: [250] }).toBe(true);
  const file = await live.playInHall();
  expect(file.mine).toBe(true);
  // Loaded is not played.
  await until(inHall, (hall) => hall.phase === "paused", "the song in the master Live");
  await expect(line).toHaveCount(0);
  await live.soundInHall();
  await expect(line).toHaveText("review plays in PA");
  expect(await line.evaluate((el) => el.scrollWidth <= el.clientWidth), "not cut").toBe(true);
  // It stands where what goes on in the hall is told, so no key moves.
  await expect(foot.getByTestId("now-line")).toHaveCount(0);
  expect(await tops()).toEqual(still);
  // A phone on its side has no room for it: its rail keeps every pixel.
  await page.setViewportSize({ width: 844, height: 390 });
  await page.getByTestId("thin-burger").click();
  await expect(foot).toBeVisible();
  await expect(line).toBeHidden();
  await page.setViewportSize({ width: 1194, height: 834 });
  await live.leaveHall();
  await expect(line).toHaveCount(0);
  await expect.poll(tops).toEqual(still);
});

for (const [what, width, height] of [
  ["a phone", 390, 844],
  ["an iPad", 1194, 834],
] as const) {
  test.describe(`on ${what}`, () => {
    test.use({ viewport: { width, height } });

    test("the key and the PA's strip have their place", async ({ page }) => {
      await openRiver(page);
      await expect(key(page)).toHaveText("PA");
      await toHall(page);
      const now = page.getByTestId("pa-strip");
      await now.scrollIntoViewIfNeeded();
      await expect(now.getByTestId("fader")).toBeInViewport({ ratio: 1 });
      const box = async (id: string) => (await page.getByTestId(id).boundingBox())!;
      const [recorded, live_] = [await box("review-strips"), await box("pa-strip")];
      expect(recorded.x + recorded.width).toBeLessThanOrEqual(live_.x);
      expect(live_.x + live_.width).toBeLessThanOrEqual(width);
      // As high as the ones beside it.
      expect(Math.abs(live_.height - recorded.height)).toBeLessThan(6);
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
      const [play, pa, title, time] = [await box("play"), await box("pa-key"), await box("song-title"), await box("time")];
      expect(play.x + play.width).toBeLessThan(pa.x);
      expect(pa.x + pa.width).toBeLessThan(title.x);
      expect(title.x + title.width).toBeLessThanOrEqual(time.x);
      expect(Math.min(play.width, pa.width)).toBeGreaterThanOrEqual(44);
      // A muted PA is said on the phone too.
      await expect(wall(page)).toBeVisible();
      const words = await box("wall");
      expect(words.x + words.width).toBeLessThanOrEqual(time.x);
      await key(page).click();
      await isBack(page);
    });
  });
}
