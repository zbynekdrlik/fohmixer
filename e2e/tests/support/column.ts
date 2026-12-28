// The control column by use (#348): the ways to what lies behind the rules'
// marks and behind MORE. Real clicks, so a key is pressed only where a finger
// finds it: drawn, on the screen, nothing over it and its guard over.
import type { Locator, Page } from "@playwright/test";
import { expect } from "./fixtures";
import { dispatchPointer, dispatchSnapped, type PointerStep } from "./live";

export const column = (page: Page): Locator => page.getByTestId("column");
/** The mixer pages, ABLESET, DECK and MORE. */
export const headKeys = (page: Page): Locator => column(page).locator('[data-testid="tabbar"][data-level="0"] > button');
export const marks = (page: Page): Locator => page.getByTestId("rule-marks");
export const more = (page: Page): Locator => page.getByTestId("more");
export const moreKeys = (page: Page): Locator => page.getByTestId("more-keys");
/** A rule's row among the marks: `stage`, `reverb`, `autotune`. */
export const mark = (page: Page, rule: string): Locator => page.locator(`[data-testid="rule-mark"][data-rule="${rule}"]`);
export const markWord = (page: Page, rule: string): Locator => mark(page, rule).getByTestId("mark-word");

/** What is open over the column: `nothing`, `rules` or `more`, its keys ready for a finger. */
export async function columnShows(page: Page, what: "nothing" | "rules" | "more") {
  await expect(column(page)).toHaveAttribute("data-opened", what);
  await expect(column(page)).toHaveAttribute("data-guard", "false");
}

/**
 * The rules' buttons in the marks' place, for their whole time from now: a
 * tap on the marks, or, while they are open, a touch of the rail beside its
 * keys (they close 5 s after the last one). AUTOTUNE's open panel holds them
 * open, and a touch beside it would close it.
 */
export async function openRules(page: Page) {
  if ((await column(page).getAttribute("data-opened")) === "rules") {
    if ((await page.locator(".tpanel").count()) > 0) return;
    await dispatchPointer(page.getByTestId("rail"), [{ type: "pointerdown" }, { type: "pointerup" }], 91);
  }
  if ((await column(page).getAttribute("data-opened")) !== "rules") await marks(page).click();
  await columnShows(page, "rules");
}

/** A press of a rule's button (`dispatchSnapped`), by the way a finger has to it. */
export async function pressRule(button: Locator, steps: PointerStep[]) {
  await openRules(button.page());
  return dispatchSnapped(button, steps);
}

/** MORE's keys over the layouts and the rail. */
export async function openMore(page: Page) {
  if ((await column(page).getAttribute("data-opened")) !== "more") await more(page).click();
  await columnShows(page, "more");
}

/** A key behind MORE (its test id), tapped. */
export async function pickFromMore(page: Page, testid: string) {
  await openMore(page);
  await page.getByTestId(testid).click();
}

/** The column's keys take touches: for a moment after some of them moved they take none (`data-guard`). */
export async function columnTakesTouches(page: Page) {
  await expect(column(page)).toHaveAttribute("data-guard", "false");
}

/**
 * What is wrong with the keys and rows the column (or its part `within`)
 * draws now ([] when right): one lower than `least` px, cut off by its own box or by a box that scrolls,
 * off the screen, or covered (what lies at its centre is not its own). The
 * phone's ✕ and the foot are not the column's keys.
 */
export async function wholeKeys(page: Page, least: number, within = ".column"): Promise<string[]> {
  await columnTakesTouches(page);
  return page.locator(within).evaluate((part, least) => {
    const out: string[] = [];
    const root = part.closest(".column")!;
    const keys = [...part.querySelectorAll('button:not(.column-close), .btn, [data-testid="rule-mark"] > *')].filter((key) => {
      const style = getComputedStyle(key);
      return key.getClientRects().length > 0 && style.visibility === "visible" && !key.closest('[data-testid="column-foot"]');
    });
    if (keys.length === 0) out.push("no key drawn");
    for (const key of keys) {
      const name = key.getAttribute("data-testid") ?? key.textContent;
      const box = key.getBoundingClientRect();
      const button = key.tagName === "BUTTON" || key.classList.contains("btn");
      if (button && box.height < least - 0.5) out.push(`${name}: ${box.height.toFixed(1)} px high`);
      const text = key as HTMLElement;
      const cut = text.scrollWidth > text.clientWidth || text.scrollHeight > text.clientHeight;
      if (cut && text.clientWidth > 0) out.push(`${name}: its words are cut`);
      const range = document.createRange();
      range.selectNodeContents(key);
      const words = range.getBoundingClientRect();
      // (A row of the marks is as low as its line, lower than its font's box.)
      const wide = words.left >= box.left - 0.5 && words.right <= box.right + 0.5;
      const inside = wide && (!button || (words.top >= box.top - 0.5 && words.bottom <= box.bottom + 0.5));
      if (words.width > 0 && !inside) out.push(`${name}: its words pass its box`);
      // (A box laid out absolutely is cut only by the one it lies in.)
      const over = (el: Element) => (getComputedStyle(el).position === "absolute" ? (el as HTMLElement).offsetParent : el.parentElement);
      for (let up = over(key); up && up !== root.parentElement; up = over(up)) {
        const clip = up.getBoundingClientRect();
        if (up !== root && getComputedStyle(up).overflowY === "visible") continue;
        if (clip.height > 0 && (box.top < clip.top - 0.5 || box.bottom > clip.bottom + 0.5)) out.push(`${name}: outside .${up.className}`);
      }
      if (box.top < 0 || box.bottom > innerHeight) out.push(`${name}: off the screen`);
      if (!button || key.getAttribute("aria-disabled") === "true") continue;
      const at = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
      if (at === null || !key.contains(at)) out.push(`${name}: covered by ${at?.className}`);
    }
    return out;
  }, least);
}

/**
 * What is wrong with the keys under the column's head on a phone, as it
 * stands and with the rules' buttons and MORE's keys each open ([] when
 * right).
 */
export async function railKeysWhole(page: Page): Promise<string[]> {
  const closed = await wholeKeys(page, 24, ".column-mid");
  await openRules(page);
  const rules = await wholeKeys(page, 24, ".column-mid");
  await openMore(page);
  const behind = await wholeKeys(page, 24, ".column-mid");
  await more(page).click();
  await columnShows(page, "nothing");
  return [...closed, ...rules, ...behind];
}

/** The keys behind MORE that are drawn, from the top (their test ids). */
export async function drawnBehindMore(page: Page): Promise<string[]> {
  return moreKeys(page).evaluate((root) =>
    [...root.querySelectorAll(".more-item")]
      .filter((item) => item.getClientRects().length > 0 && getComputedStyle(item).visibility === "visible")
      .sort((a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top)
      .map((item) => item.querySelector("button, .btn")!)
      .map((key) => key.getAttribute("data-label") ?? key.getAttribute("data-testid")!),
  );
}

/** ARRANGE behind MORE: a tap starts it; its key then stands in the column, where the next one ends it. */
export async function startArrange(page: Page) {
  await pickFromMore(page, "arrange");
  await expect(page.locator('[data-testid="page"][data-sectors="true"]')).toHaveAttribute("data-arrange", "true");
  await columnShows(page, "nothing");
}
