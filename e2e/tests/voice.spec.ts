import type { Locator, Page } from "@playwright/test";
import { test, expect } from "./support/fixtures";
import { columnTakesTouches, drawnBehindMore, openMore, railKeysWhole } from "./support/column";
import { HARNESS, LiveClient, clipped, dispatchPointer, harness, hostLine, openSurface, ret, track } from "./support/live";
import type { PointerStep } from "./support/live";

// The key REC VOICE (#360, the owner's approved picture): a tap makes the
// hall silent and records the preacher's and the singers' microphones, here
// `Hand4 #` and `Hand1 #` of the band's test set, each with a `Listen` device;
// the hall's two mutes are a return's and a track's.

const TAP: PointerStep[] = [{ type: "pointerdown" }, { wait: 60 }, { type: "pointerup" }];
const MICS = ["track 3", "track 0"];
const HALL = [ret("B-Main repro #"), track("Hand3 #")];
/** The hub looks at the locks every 2 s, and at the hall every second. */
const TOLD = { timeout: 10_000 };
const SAID = { timeout: 7_000 };

const key = (page: Page): Locator => page.getByTestId("voice-key");
const says = (page: Page): Locator => page.getByTestId("voice-says");
const tap = (page: Page) => dispatchPointer(key(page), TAP);
const shows = (page: Page, state: string) => expect(key(page)).toHaveAttribute("data-state", state, TOLD);

let url: string;
let live: LiveClient;

const mutes = () => Promise.all(HALL.map((target) => live.get("band", target, "mute")));
const files = async (): Promise<string[]> => (await (await fetch(`${HARNESS}/hub/voice`)).json()).files;

/** Records, whatever sounds in the test set. */
async function record(page: Page, line = /^\d:\d\d hall silent$/) {
  await openMore(page);
  await tap(page);
  await expect(key(page)).toHaveAttribute("data-state", /^(on|sure)$/);
  if ((await key(page).getAttribute("data-state")) === "sure") {
    await page.waitForTimeout(600);
    await tap(page);
  }
  await shows(page, "on");
  await expect(says(page)).toHaveText(line, TOLD);
}

test.describe("The key REC VOICE", () => {
  test.beforeEach(async () => {
    for (const mic of MICS) {
      expect(await hostLine("band", `listendev ${mic} add rack off`)).toBe("LISTENDEV 1");
      await hostLine("band", `tone ${mic} 1000`);
    }
    url = (await harness("/hub/lock", { on: true, voice: true })).url;
    live = await LiveClient.open();
    for (const target of HALL) await live.set("band", target, "mute", false);
  });

  test.afterEach(async ({ page }) => {
    await page.goto("about:blank");
    live.close();
    await harness("/hub/lock", { on: false });
    for (const mic of MICS) await hostLine("band", `listendev ${mic} remove`);
  });

  test.describe("on the tablet", () => {
    test.use({ viewport: { width: 1194, height: 834 } });

    test("a tap records in a silent hall, on every page, and the next one gives the hall back", async ({ page, context }) => {
      await openSurface(page);
      await openMore(page);
      const behind = await drawnBehindMore(page);
      expect(behind.indexOf("voice-key")).toBeGreaterThan(behind.indexOf("TECHALERT"));
      await expect(key(page)).toHaveText("REC VOICE");
      expect(await clipped(key(page))).toEqual([]);
      const other = await context.newPage();
      await openSurface(other);
      await expect(key(other)).toBeHidden();

      await record(page);
      expect(await mutes()).toEqual([true, true]);
      expect(await clipped(key(page))).toEqual([]);
      // It stands in the column of both, MORE closed or not.
      await expect(key(other)).toBeVisible();
      await expect(says(other)).toHaveText(/^\d:\d\d hall silent$/);
      await expect(says(other)).toHaveText(/^0:0[2-9] hall silent$/, TOLD);

      await columnTakesTouches(other);
      await tap(other);
      await shows(page, "off");
      await expect(key(other)).toBeHidden();
      expect(await mutes()).toEqual([false, false]);
      const [one, two, ...more] = await files();
      expect(more).toEqual([]);
      expect(one).toMatch(/^voice-\d{4}-\d\d-\d\d-\d{6}-1\.wav$/);
      expect(two).toBe(one.replace("-1.wav", "-2.wav"));
      await other.close();
    });

    test("the answer to a tap that comes late does not undo what was told after it", async ({ page }) => {
      await openSurface(page);
      await record(page);
      // A mixer gives the hall back in milliseconds (#385): the page is told
      // that it is over before the answer to the tap has come.
      let came = false;
      await page.route("**/api/voice", async (route) => {
        const answer = await route.fetch();
        await expect(key(page)).toHaveAttribute("data-state", "off", TOLD);
        await route.fulfill({ response: answer });
        came = true;
      });
      await columnTakesTouches(page);
      await tap(page);
      await expect.poll(() => came, TOLD).toBe(true);
      await page.waitForTimeout(500);
      await expect(key(page)).toHaveAttribute("data-state", "off");
      expect(await mutes()).toEqual([false, false]);
    });

    test("it says how many microphones it hears when one does not come", async ({ page }) => {
      await hostLine("band", `listendev ${MICS[1]} remove`);
      await openSurface(page);
      await record(page, /^\d:\d\d 1\/2 mics$/);
      expect(await clipped(key(page))).toEqual([]);
      await columnTakesTouches(page);
      await tap(page);
      await shows(page, "off");
      expect(await files()).toEqual([expect.stringMatching(/-1\.wav$/)]);
    });

    test("somebody who opens the hall ends it, and the key says so until it is tapped", async ({ page }) => {
      await openSurface(page);
      await record(page);
      await live.set("band", HALL[0], "mute", false);
      await shows(page, "ended");
      await expect(says(page)).toHaveText("hall was opened");
      expect(await mutes()).toEqual([false, false]);
      await expect(key(page)).toBeVisible();
      await columnTakesTouches(page);
      await tap(page);
      await shows(page, "off");
    });

    test("it asks once more while a person works there, and leaves an open PA alone in an event", async ({ page }) => {
      await openSurface(page);
      await openMore(page);
      await dispatchPointer(page.getByTestId("lock-key"), [
        { type: "pointerdown" },
        { wait: 1200 },
        { type: "pointerup" },
      ]);
      await expect(page.getByTestId("lock-key")).toHaveAttribute("data-state", "mine");
      await tap(page);
      await shows(page, "sure");
      await expect(key(page)).toHaveText(/^TAP AGAIN/);
      await expect(says(page)).toHaveText("hall goes silent");
      expect(await clipped(key(page))).toEqual([]);
      expect(await mutes()).toEqual([false, false]);
      // Nobody tapped again: nothing happened.
      await expect(key(page)).toHaveAttribute("data-state", "off", SAID);

      const now = (await (await fetch(url)).json()).now;
      await harness("/lock", { event: [now, now + 7200], down: false });
      // The locks still name the engineer: the plan of events says it.
      await openMore(page);
      await tap(page);
      await shows(page, "refused");
      await expect(says(page)).toHaveText("event is on");
      expect(await mutes()).toEqual([false, false]);
      expect(await files()).toEqual([]);

      // A rehearsal in the plan's time, behind a PA that somebody muted.
      await live.set("band", HALL[0], "mute", true);
      await record(page);
      expect(await mutes()).toEqual([true, true]);
      await columnTakesTouches(page);
      await tap(page);
      await shows(page, "off");
      expect(await mutes()).toEqual([true, false]);
    });
  });

  test.describe("on a phone on its side", () => {
    test.use({ viewport: { width: 844, height: 390 } });

    test("the column's keys all stay on the screen while it records", async ({ page }) => {
      await openSurface(page);
      await page.getByTestId("thin-burger").dispatchEvent("pointerdown");
      await expect(page.getByTestId("column")).toBeVisible();
      expect(await railKeysWhole(page)).toEqual([]);
      await record(page);
      await page.getByTestId("more").click();
      expect(await railKeysWhole(page)).toEqual([]);
      await columnTakesTouches(page);
      await tap(page);
      await shows(page, "off");
    });
  });
});

test("a hub that records no voice has no such key", async ({ page }) => {
  await openSurface(page);
  await openMore(page);
  await expect(key(page)).toHaveCount(0);
});
