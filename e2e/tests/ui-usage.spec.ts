import type { Page } from "@playwright/test";
import { test, expect } from "./support/fixtures";
import { BASE, dispatchPointer, openDeck, openDetail, openSurface, selectPage, strip, login } from "./support/live";
import { openMore, openRules, pickFromMore } from "./support/column";

// The per-control UI usage log (#291, the fleet rule of airuleset#1450):
// every control the page's user touches goes to the hub, generically by its
// own `data-testid`, and `GET /api/ui-usage/summary` counts it per control.
//
// Playwright's pages run with `navigator.webdriver`, so their uses are
// automation's: the hub keeps them marked and leaves them out of the
// summary unless asked (`automation=1`). So this spec proves both the path
// (a tap here reaches the summary with `automation=1`) and the exclusion
// (the plain summary does not count that tap). A person's use, counted by
// default, is the hub tests' (`routes/usage/tests.rs`).

/** The elements the page takes as controls (`fohmixer-ui` `usage::CONTROL`). */
const CONTROL =
  "[data-keys], button, a[href], input, select, textarea, [role=button], [role=tab], [role=switch], [role=option], [role=menuitem]";

/** `GET /api/ui-usage/summary` with `query`. */
async function summary(cookie: string, query = ""): Promise<any> {
  const response = await fetch(`${BASE}/api/ui-usage/summary${query}`, { headers: { cookie } });
  if (!response.ok) throw new Error(`summary: ${response.status}`);
  return response.json();
}

/** The automation summary's count of `control` on `page` with `label` (0 when none). */
function countOf(sum: any, page: string, control: string, label: string | null): number {
  const found = sum.controls.find((c: any) => c.page === page && c.control === control && c.label === label);
  return found ? found.count : 0;
}

/** The controls on the page now that have no `data-testid` (their tag and class). */
async function withoutId(page: Page): Promise<string[]> {
  return page.evaluate(
    (selector) =>
      Array.from(document.querySelectorAll(selector))
        .filter((el) => !el.getAttribute("data-testid")?.trim())
        .map((el) => `${el.tagName.toLowerCase()}.${el.className}`),
    CONTROL,
  );
}

test.describe("The UI usage log", () => {
  test("a control's use reaches the hub's summary under its id, as automation's", async ({ page }) => {
    const cookie = await login();
    await openSurface(page);
    const sel = strip(page, "Hand2 #").getByTestId("detail-key");
    await expect(sel).toBeVisible();
    // What the page names the use: its path and surface page, the strip's label.
    const where = await sel.evaluate((el) => ({
      page: location.pathname + ((p) => (p ? `#${p}` : ""))(el.closest("[data-page]")?.getAttribute("data-page")),
      label: el.closest("[data-label]")?.getAttribute("data-label") || el.closest("[data-track]")?.getAttribute("data-track") || null,
      webdriver: navigator.webdriver,
    }));
    expect(where.webdriver).toBe(true);
    const before = countOf(await summary(cookie, "?automation=1&days=2"), where.page, "detail-key", where.label);
    // A tap (shorter than SEL's hold): no detail opens, the use is recorded.
    await dispatchPointer(sel, [{ type: "pointerdown" }, { wait: 30 }, { type: "pointerup" }]);
    await expect
      .poll(async () => countOf(await summary(cookie, "?automation=1&days=2"), where.page, "detail-key", where.label), {
        timeout: 15_000,
      })
      .toBe(before + 1);
    const all = await summary(cookie, "?automation=1&days=2");
    expect(all.automation).toBe(true);
    const used = all.controls.find((c: any) => c.page === where.page && c.control === "detail-key" && c.label === where.label);
    // Two when an earlier spec of the run pressed it before midnight.
    expect([1, 2]).toContain(used.days);
    expect(used.actions.press).toBeGreaterThanOrEqual(1);
    expect(Date.now() - used.last_ms).toBeLessThan(60_000);
    // The plain summary leaves out automation's uses: this test's tap is
    // not counted there (other specs' taps are automation's too, but a
    // test asserts only its own).
    const people = await summary(cookie);
    expect(people.automation).toBe(false);
    expect(people.days).toBe(400);
    expect(countOf(people, where.page, "detail-key", where.label)).toBe(0);
  });

  test("every control on the login page, every page of the surface, the deck, the manual and a channel detail has an id", async ({
    page,
  }) => {
    await page.goto("/login");
    await expect(page.getByTestId("pin-key").first()).toBeVisible();
    expect(await withoutId(page)).toEqual([]);
    await openSurface(page);
    expect(await page.locator(CONTROL).count()).toBeGreaterThan(20);
    expect(await withoutId(page)).toEqual([]);
    // Every page of the layout (its strips, rail and pager): the tabs are
    // read again after each selection, since a pager's tabs show only on
    // its own page.
    const shownTabs = () =>
      page
        .locator('[data-testid="tab"][data-page]')
        .evaluateAll((tabs) =>
          tabs.filter((t) => (t as HTMLElement).offsetParent !== null).map((t) => t.getAttribute("data-page") ?? ""),
        );
    // The tabs selected at the start (a page and its sub-page), selected
    // again after the scan: the strip the detail opens lies there.
    const selected = await page
      .locator('[data-testid="tab"][data-page][data-selected="true"]')
      .evaluateAll((tabs) => tabs.map((t) => t.getAttribute("data-page") ?? ""));
    expect(selected.length).toBeGreaterThan(0);
    const back = async () => {
      for (const id of selected) await selectPage(page, id);
    };
    const seen = new Set<string>();
    for (let n = 0; n < 50; n++) {
      const next = (await shownTabs()).find((id) => !seen.has(id));
      if (next === undefined) break;
      seen.add(next);
      await selectPage(page, next);
      expect(await withoutId(page), next).toEqual([]);
    }
    expect(seen.size).toBeGreaterThan(1);
    await back();
    // The Stream Deck tab (the harness's fake Companion).
    await openDeck(page);
    expect(await withoutId(page), "deck").toEqual([]);
    await back();
    // What the column opens (#348): the rules' buttons and MORE's keys.
    await openRules(page);
    expect(await withoutId(page), "the rules").toEqual([]);
    await openMore(page);
    expect(await withoutId(page), "MORE").toEqual([]);
    // The tag manual, once its fetched text is in.
    await pickFromMore(page, "manual-open");
    await expect(page.getByTestId("manual")).toBeVisible();
    await expect(page.getByTestId("znacky")).toBeVisible();
    expect(await withoutId(page), "manual").toEqual([]);
    await page.getByTestId("manual-close").click();
    await expect(page.getByTestId("manual")).toHaveCount(0);
    await openDetail(page, "Hand2 #");
    expect(await withoutId(page), "detail").toEqual([]);
  });
});
