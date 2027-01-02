import { expect, test } from "./support/fixtures";
import {
  LiveClient,
  MBC_MARKERS,
  frames,
  harness,
  hubStatus,
  login,
  openSurface,
  resetSectors,
  setSectors,
  until,
} from "./support/live";
import { master } from "./support/sectors";

// A Live that comes back with its tracks in another order (#329): what a
// strip draws and what a finger on it writes stay its own track's. The
// harness's sets `pair` and `pair-swapped` hold the marked tracks `Solo 1`
// and `Solo 2`, the other way round and at volumes of their own in the
// second.

const IPAD = { width: 1194, height: 834 };
const UP = 15_000;
const LABELS = ["Solo 1", "Solo 2"];
/** The volume of the set's first track. */
const FIRST = "live_set tracks 0 mixer_device volume";

/** The master Live on `site`, its `marks` marked tracks found. */
async function masterOpens(site: string, marks: number) {
  await harness("/host/master/start", { site });
  const cookie = await login();
  await until(
    () => hubStatus(cookie),
    (s) => s.instances.find((i: any) => i.name === "master").online && s.layout.markers.found === MBC_MARKERS + marks,
    `master with ${marks} marked tracks`,
    UP,
  );
}

test.describe("A Live that comes back with its tracks in another order (#329)", () => {
  test.beforeEach(async ({ page }) => {
    await masterOpens("pair", 2);
    await setSectors({ rev: 0, sectors: { lu: [{ id: "lu-1", title: "PAIR", strips: LABELS.map(master) }] } });
    await page.setViewportSize(IPAD);
    await openSurface(page);
  });

  test.afterEach(async () => {
    try {
      await masterOpens("test", 0);
    } finally {
      await resetSectors();
    }
  });

  test("no strip ever draws its neighbour's fader", async ({ page }) => {
    const fader = (label: string) => page.locator(`[data-testid="strip"][data-label="${label}"]`).getByTestId("fader");
    const value = async (label: string) => Number(await fader(label).getAttribute("data-value"));
    for (const label of LABELS) await expect.poll(() => value(label), { timeout: UP }).toBeCloseTo(0.85, 3);
    // Every value the page draws of them from now on, a frame at a time.
    await page.evaluate((labels) => {
      const seen: Record<string, string[]> = Object.fromEntries(labels.map((label) => [label, []]));
      (window as any).__drawn = seen;
      const look = () => {
        for (const label of labels) {
          const fader = document.querySelector(`[data-testid="strip"][data-label="${label}"] [data-testid="fader"]`);
          const value = fader?.getAttribute("data-value");
          if (value && seen[label].at(-1) !== value) seen[label].push(value);
        }
        requestAnimationFrame(look);
      };
      look();
    }, LABELS);
    await harness("/host/master/start", { site: "pair-swapped" });
    await expect.poll(() => value("Solo 1"), { timeout: UP }).toBeCloseTo(0.6, 3);
    await expect.poll(() => value("Solo 2"), { timeout: UP }).toBeCloseTo(0.3, 3);
    await frames(page);
    const drawn: Record<string, string[]> = await page.evaluate(() => (window as any).__drawn);
    const numbers = (label: string) => drawn[label].map((v) => Math.round(Number(v) * 100) / 100);
    expect(numbers("Solo 1"), "Solo 1 draws its own values only").toEqual([0.85, 0.6]);
    expect(numbers("Solo 2"), "Solo 2 draws its own values only").toEqual([0.85, 0.3]);
    // The strips are back.
    await expect(page.getByTestId("strip-hint")).toHaveCount(0, { timeout: UP });
  });

  test("a finger held on a fader never moves the neighbour's", async ({ page }) => {
    const fader = (label: string) => page.locator(`[data-testid="strip"][data-label="${label}"]`).getByTestId("fader");
    const value = async (label: string) => Number(await fader(label).getAttribute("data-value"));
    await expect.poll(() => value("Solo 1"), { timeout: UP }).toBeCloseTo(0.85, 3);
    const box = (await fader("Solo 1").boundingBox())!;
    const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
    await page.mouse.move(x, y);
    await page.mouse.down();
    try {
      await page.mouse.move(x, y + 24, { steps: 4 });
      await expect.poll(() => value("Solo 1")).toBeLessThan(0.84);
      let there = false;
      const back = harness("/host/master/start", { site: "pair-swapped" }).finally(() => {
        there = true;
      });
      for (let i = 0; !there; i++) await page.mouse.move(x, y + 24 + (i % 8));
      await back;
      // Until Solo 2 shows its own track again, and a little longer.
      const deadline = Date.now() + UP;
      let after = 0;
      for (let i = 0; after < 40; i++) {
        await page.mouse.move(x, y + 24 + (i % 8));
        if (Math.abs((await value("Solo 2")) - 0.3) < 0.001) after++;
        else expect(Date.now(), "Solo 2 is back with its own volume").toBeLessThan(deadline);
      }
      // Solo 2 is the first track now: a write by the old number would have
      // moved it.
      const live = await LiveClient.open();
      try {
        expect(await live.get("master", FIRST, "value")).toBeCloseTo(0.3, 3);
      } finally {
        live.close();
      }
    } finally {
      await page.mouse.up();
    }
  });
});
