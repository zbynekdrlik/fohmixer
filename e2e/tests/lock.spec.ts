import type { Locator, Page } from "@playwright/test";
import { test, expect } from "./support/fixtures";
import type { PointerStep } from "./support/live";
import { columnShows, columnTakesTouches, drawnBehindMore, more, openMore, railKeysWhole } from "./support/column";
import { clipped, dispatchPointer, dispatchSnapped, harness, openSurface } from "./support/live";

// The key LOCK (#346, the owner's approved docs/mockups/lock-v1.html): who
// works in the two Ableton sets, as a server that speaks the locks' contract
// says it, and the sound engineer's hold that takes them and gives them back.
// It lies behind MORE (#383): it is for the rare hour in which our programs
// must stop. While a person holds the sets it stands in the column.

const HOLD: PointerStep[] = [{ type: "pointerdown" }, { wait: 1200 }, { type: "pointerup" }];
const TAP: PointerStep[] = [{ type: "pointerdown" }, { wait: 150 }, { type: "pointerup" }];
/** When the server's clock stands (`locks_server.NOW`). */
const NOW = 1_798_456_860;
/** The hub looks every 2 s. */
const TOLD = { timeout: 10_000 };
const LIT = "rgb(201, 138, 43)";

let url: string;

const lockKey = (page: Page): Locator => page.getByTestId("lock-key");
const who = (page: Page): Locator => page.getByTestId("lock-who");

/** `at` (unix seconds) on the page's own clock. */
const clock = (page: Page, at: number): Promise<string> =>
  page.evaluate((s) => {
    const date = new Date(s * 1000);
    return [date.getHours(), date.getMinutes()].map((n) => String(n).padStart(2, "0")).join(":");
  }, at);

/** What another program asks of the locks. */
async function ask(what: string, body: object): Promise<any> {
  const answer = await fetch(`${url}/${what}`, { method: "POST", body: JSON.stringify(body) });
  expect(answer.status).toBe(200);
  return answer.json();
}

const lockStates = async (): Promise<string[]> => (await (await fetch(url)).json()).locks.map((lock: any) => lock.state);

test.describe("The key LOCK", () => {
  test.beforeEach(async () => {
    url = (await harness("/hub/lock", { on: true })).url;
  });

  test.afterEach(async ({ page }) => {
    // The page goes before its hub does.
    await page.goto("about:blank");
    await harness("/hub/lock", { on: false });
  });

  test.describe("on the tablet", () => {
    test.use({ viewport: { width: 1194, height: 834 } });

    test("it lies behind MORE, and stands in the column only while a person holds the sets", async ({ page }) => {
      await openSurface(page);
      const key = lockKey(page);
      await expect(who(page)).toHaveText("Ableton free");
      await expect(key).toBeHidden();
      // A program at work in the sets, or an event, brings it nowhere.
      await ask("take", { locks: ["band-live"], who: "band/dasio", reason: "a driver", minutes: 30 });
      await expect(key).toHaveAttribute("data-state", "other", TOLD);
      await expect(key).toBeHidden();
      await harness("/lock", { event: [NOW, NOW + 7200], down: false });
      await expect(key).toHaveAttribute("data-state", "event", TOLD);
      await expect(key).toBeHidden();

      await openMore(page);
      await expect(key).toBeVisible();
      await dispatchPointer(key, HOLD);
      await expect(key).toHaveAttribute("data-state", "mine");
      await more(page).click();
      await columnShows(page, "nothing");
      expect(await drawnBehindMore(page)).toContain("lock-key");
      expect(await clipped(key)).toEqual([]);
      await columnTakesTouches(page);
      await dispatchPointer(key, HOLD);
      await expect(key).toHaveAttribute("data-state", "event");
      await expect(key).toBeHidden();
    });

    test("a hold takes both sets for the engineer and gives them back, on every page", async ({ page, context }) => {
      await openSurface(page);
      await openMore(page);
      const key = lockKey(page);
      await expect(who(page)).toHaveText("Ableton free");
      await expect(key).toHaveAttribute("data-state", "free");
      await expect(key).not.toHaveCSS("border-top-color", LIT);
      expect(await clipped(key)).toEqual([]);
      const other = await context.newPage();
      await openSurface(other);
      await openMore(other);
      await expect(who(other)).toHaveText("Ableton free");

      await dispatchPointer(key, TAP);
      expect(await lockStates()).toEqual(["free", "free"]);

      // With the finger down still.
      const { snaps } = await dispatchSnapped(key, [
        { type: "pointerdown" },
        { wait: 400 },
        { snap: true },
        { wait: 800 },
        { type: "pointerup" },
      ]);
      expect(snaps[0].holding).toBe("true");
      await expect(key).toHaveAttribute("data-state", "mine");
      await expect(key).toHaveCSS("border-top-color", LIT);
      expect(await lockStates()).toEqual(["person", "person"]);
      const since = (await (await fetch(url)).json()).locks[0].holder.since;
      const says = `engineer · ${await clock(page, since)}`;
      await expect(who(page)).toHaveText(says);
      expect(await clipped(key)).toEqual([]);
      await expect(who(other)).toHaveText(says, TOLD);

      // Given back on the other page, this one follows.
      await dispatchPointer(lockKey(other), HOLD);
      await expect(who(other)).toHaveText("Ableton free");
      expect(await lockStates()).toEqual(["free", "free"]);
      await expect(key).toHaveAttribute("data-state", "free", TOLD);
      await other.close();
    });

    test("it says which program or event has them, and a hold is stronger", async ({ page }) => {
      await openSurface(page);
      await openMore(page);
      await ask("take", { locks: ["band-live"], who: "band/dasio", reason: "a driver", minutes: 30 });
      await expect(who(page)).toHaveText(`dasio · to ${await clock(page, NOW + 1800)}`, TOLD);
      await expect(lockKey(page)).toHaveAttribute("data-state", "other");
      await expect(lockKey(page)).not.toHaveCSS("border-top-color", LIT);
      expect(await clipped(lockKey(page))).toEqual([]);
      await dispatchPointer(lockKey(page), HOLD);
      await expect(who(page)).toHaveText(/^engineer · \d\d:\d\d$/);
      expect(await lockStates()).toEqual(["person", "person"]);
      await dispatchPointer(lockKey(page), HOLD);
      await expect(who(page)).toHaveText(/^dasio · to /);

      // In an event no program may work there either: lit, but not as a hold.
      await harness("/lock", { event: [NOW, NOW + 7200], down: false });
      const event = `event · to ${await clock(page, NOW + 7200)}`;
      await expect(who(page)).toHaveText(event, TOLD);
      const key = lockKey(page);
      await expect(key).toHaveAttribute("data-state", "event");
      await expect(key).toHaveCSS("border-top-color", LIT);
      expect(await clipped(key)).toEqual([]);
      const fill = () => key.evaluate((el) => getComputedStyle(el).backgroundColor);
      const inEvent = await fill();
      await dispatchPointer(key, HOLD);
      await expect(key).toHaveAttribute("data-state", "mine");
      expect(await lockStates()).toEqual(["person", "person"]);
      await expect.poll(fill).not.toBe(inEvent);
      await dispatchPointer(key, HOLD);
      await expect(who(page)).toHaveText(event);
      await expect(key).toHaveAttribute("data-state", "event");
    });

    test("without an answer it says so and takes no hold", async ({ page }) => {
      await openSurface(page);
      await openMore(page);
      await expect(who(page)).toHaveText("Ableton free");
      await harness("/lock", { event: null, down: true });
      await expect(who(page)).toHaveText("not known", TOLD);
      const { snaps } = await dispatchSnapped(lockKey(page), [
        { type: "pointerdown" },
        { wait: 400 },
        { snap: true },
        { wait: 750 },
        { snap: true },
        { type: "pointerup" },
      ]);
      expect(snaps.map((snap) => [snap.holding, snap.failed])).toEqual([
        ["false", false],
        ["false", true],
      ]);
      await harness("/lock", { event: null, down: false });
      await expect(who(page)).toHaveText("Ableton free", TOLD);
      expect(await lockStates()).toEqual(["free", "free"]);
    });

    test.describe("and a refusal", () => {
      test.use({ allowedConsole: [{ text: /^Failed to load resource: /, url: /\/api\/lock/ }] });

      test("flashes the key and changes nothing", async ({ page }) => {
        await openSurface(page);
        await openMore(page);
        await expect(who(page)).toHaveText("Ableton free");
        const refuse = { status: 502, json: { code: "LOCK_REFUSED", message: "it is another hold by now" } };
        await page.route("**/api/lock", (route) => route.fulfill(refuse));
        await dispatchPointer(lockKey(page), HOLD.slice(0, 2));
        await expect(lockKey(page)).toHaveClass(/failed/);
        await expect(who(page)).toHaveText("Ableton free");
      });
    });
  });

  test.describe("on a phone on its side", () => {
    test.use({ viewport: { width: 844, height: 390 } });

    test("the column's keys all stay on the screen, and it takes a hold there too", async ({ page }) => {
      await openSurface(page);
      await page.getByTestId("thin-burger").dispatchEvent("pointerdown");
      await expect(page.getByTestId("column")).toBeVisible();
      const key = lockKey(page);
      expect(await railKeysWhole(page)).toEqual([]);
      await openMore(page);
      await expect(key).toHaveText(/^LOCK/);
      await expect(key).toBeVisible();
      await expect(who(page)).toBeHidden();
      await dispatchPointer(key, HOLD);
      await expect(key).toHaveCSS("border-top-color", LIT);
      expect(await lockStates()).toEqual(["person", "person"]);
      await dispatchPointer(key, HOLD);
      await expect(key).toHaveAttribute("data-state", "free");
    });
  });
});

test("a hub that keeps no locks has no such key", async ({ page }) => {
  await openSurface(page);
  await expect(page.getByTestId("rail")).toBeVisible();
  await expect(page.getByTestId("rec-key")).toBeVisible();
  await openMore(page);
  await expect(lockKey(page)).toHaveCount(0);
});
