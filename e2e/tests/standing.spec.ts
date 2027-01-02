import type { Page } from "@playwright/test";
import { expect, test } from "./support/fixtures";
import {
  HARNESS,
  HUB_SOCKET,
  LiveClient,
  MBC_MARKERS,
  countLoads,
  harness,
  hubEvents,
  hubStatus,
  login,
  openSurface,
  ready,
  resetSectors,
  setSectors,
  until,
  value2db,
} from "./support/live";
import { master } from "./support/sectors";

// A Live and a mixer in turn in one instance's place (#390): the hub goes
// to the one that the mixer's own status says, in the same process and on
// the same port. An open page comes back by itself, and a strip of the
// surface is the one's or the other's of the same label. The harness's
// second mixer (`crates/fohmixer-desk`) is beside the master Live's port,
// whose set `pair` has the marked tracks `Solo 1` and `Solo 2` at 0 dB; the
// mixer's strips of those labels are at −10 and −20 dB.

const IPAD = { width: 1194, height: 834 };
const UP = 15_000;
const LABELS = ["Solo 1", "Solo 2"];
/** `Solo 1` of the Live. */
const FIRST = "live_set tracks 0 mixer_device volume";

const fader = (page: Page, label: string) =>
  page.locator(`[data-testid="strip"][data-instance="master"][data-label="${label}"]`).getByTestId("fader");

/** Waits until both strips stand at these dB on the page. */
async function stand(page: Page, ...levels: number[]) {
  for (const [i, label] of LABELS.entries()) {
    const at = async () => value2db(Number(await fader(page, label).getAttribute("data-value")));
    await expect.poll(at, { message: label, timeout: UP }).toBeCloseTo(levels[i], 1);
  }
}

/** How the mixer's `Solo 1` stands there, in dB. */
async function atTheMixer(): Promise<number> {
  const answer = await fetch(`${HARNESS}/master_mixer`);
  expect(answer.ok).toBe(true);
  return (await answer.json())["strip:hand-1"].fader;
}

/** How the Live's `Solo 1` stands there. */
async function atTheLive(): Promise<number> {
  const live = await LiveClient.open();
  try {
    return await live.get("master", FIRST, "value");
  } finally {
    live.close();
  }
}

/** Waits until the master is there as the mixer, or as the Live with its marked tracks. */
async function masterIs(mixer: boolean, marks: number) {
  const cookie = await login();
  await until(
    () => hubStatus(cookie),
    (s) => {
      const now = s.instances.find((i: any) => i.name === "master");
      return now.online && now.smixer === mixer && s.layout.markers.found === MBC_MARKERS + marks;
    },
    `the master ${mixer ? "a mixer" : "a Live"} with ${marks} marked strips`,
    UP,
  );
}

/** Pulls `Solo 1` down by hand. */
async function pull(page: Page) {
  await ready(fader(page, "Solo 1"));
  const box = (await fader(page, "Solo 1").getByTestId("fader-cap").boundingBox())!;
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x, y + 60, { steps: 8 });
  await page.mouse.up();
}

test.describe("A Live and a mixer in turn (#390)", () => {
  // While the hub goes over, what the page asks it finds nobody there.
  test.use({
    allowedConsole: [
      [
        { text: /^Failed to load resource: /, url: /\/api\/(session|layout|client-report|ui-usage)$/ },
        /^WebSocket connection to 'ws:\/\/[^']+\/ws\?[^']*' failed/,
      ],
      { scope: "test" },
    ],
  });

  test.beforeEach(async ({ page }) => {
    await harness("/host/master/start", { site: "pair" });
    await harness("/hub/master_mixer", { on: true });
    await masterIs(false, 2);
    await setSectors({ rev: 0, sectors: { lu: [{ id: "lu-1", title: "PAIR", strips: LABELS.map(master) }] } });
    await page.setViewportSize(IPAD);
    await openSurface(page);
  });

  test.afterEach(async ({ page }) => {
    await page.goto("about:blank");
    try {
      await harness("/hub/master_mixer", { on: false });
      await harness("/host/master/start", { site: "test" });
      await masterIs(false, 0);
    } finally {
      await resetSectors();
    }
  });

  test("an open page goes to the mixer and back by itself", async ({ page }) => {
    const loads = countLoads(page);
    let sockets = 0;
    page.on("websocket", (ws) => (sockets += HUB_SOCKET.test(ws.url()) ? 1 : 0));
    const since = Date.now();
    await stand(page, 0, 0);

    await harness("/master_mixer/on", { on: true });
    await stand(page, -10, -20);
    await masterIs(true, 2);
    await pull(page);
    await expect.poll(atTheMixer, { timeout: UP }).toBeLessThan(-12);
    const pulled = await atTheMixer();
    await stand(page, pulled, -20);

    // The Live's own fader never moved meanwhile.
    await harness("/master_mixer/on", { on: false });
    await stand(page, 0, 0);
    await masterIs(false, 2);
    expect(await atTheLive()).toBeCloseTo(0.85, 3);
    await pull(page);
    await expect.poll(atTheLive, { timeout: UP }).toBeLessThan(0.8);
    expect(await atTheMixer(), "the mixer's stays where it was").toBe(pulled);

    expect(loads(), "the page never loaded again").toBe(0);
    expect(sockets, "it came back twice").toBeGreaterThanOrEqual(2);
    const changes = (await hubEvents()).filter((e) => e.ev === "standing" && e.ts >= since);
    expect(changes.map((e) => [e.instance, e.stands, JSON.parse(e.answer).on])).toEqual([
      ["master", "mixer", true],
      ["master", "live", false],
    ]);
  });
});
