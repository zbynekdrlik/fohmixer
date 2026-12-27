import { test, expect, type Page } from "./support/fixtures";
import type { Route } from "@playwright/test";
import { BASE, PIN, countLoads, harness, loginOf, openSurface, pinPage, typePin } from "./support/live";

// The engineer login (S4 design note §6, spec X8; #321): a PIN pad, a cookie
// that keeps the device logged in and that no program of the page can read,
// and the PIN again, once and with a clean console, when the login is over.

/** The dots of the digits that are typed. */
const typed = (page: Page) => pinPage(page).locator(".ws-dots .ws-on");

/** The sheets the login page put on; the mixer has only its own files. */
const worn = (page: Page) => page.evaluate(() => document.adoptedStyleSheets.length);

/** The page, loaded once, shows the login within `timeout` ms and stays on it. */
async function expectLoginOnce(page: Page, loads: () => number, timeout: number) {
  await expect(pinPage(page)).toBeVisible({ timeout });
  await expect(page).toHaveURL(/\/login$/);
  await page.waitForTimeout(3000);
  await expect(pinPage(page)).toBeVisible();
  expect(loads(), "no reload").toBe(1);
}

test.describe("The engineer login", () => {
  test("the right PIN opens the surface and the device stays logged in", async ({ page }) => {
    await page.goto("/");
    await expect(pinPage(page)).toBeVisible();
    await expect(page).toHaveURL(/\/login$/);
    expect(await worn(page), "the login page's look").toBe(1);
    await typePin(page, PIN);
    await expect(page.getByTestId("stage")).toBeVisible();
    await expect(page).toHaveURL(/:\d+\/$/);
    await expect(page.getByTestId("surface")).toHaveAttribute("data-connected", "true");
    // What logs it in is nothing that a program of the page could give away.
    expect(await loginOf(page)).not.toBe("");
    expect(await page.evaluate(() => document.cookie)).toBe("");
    expect(await worn(page), "it went with the login page").toBe(0);
    // A reload keeps the device logged in: no login during a service.
    await page.reload();
    await expect(page.getByTestId("stage")).toBeVisible();
    await expect(pinPage(page)).toHaveCount(0);
  });

  test("the keypad's clear and backspace edit the PIN", async ({ page }) => {
    await page.goto("/");
    await typePin(page, "12");
    await expect(typed(page)).toHaveCount(2);
    await pinPage(page).getByRole("button", { name: "Back" }).click();
    await expect(typed(page)).toHaveCount(1);
    await pinPage(page).getByRole("button", { name: "Clear" }).click();
    await expect(typed(page)).toHaveCount(0);
    await expect(pinPage(page).getByRole("status")).toHaveText("");
  });

  test("the keys of a keyboard work, and none on the screen says which it is to the usage log", async ({ page }) => {
    await page.goto("/");
    await expect(pinPage(page)).toBeVisible();
    await page.keyboard.type("12");
    await page.keyboard.press("Backspace");
    await expect(typed(page)).toHaveCount(1);
    await page.keyboard.press("Escape");
    await expect(typed(page)).toHaveCount(0);
    const ids = await pinPage(page).getByRole("button").evaluateAll((keys) => keys.map((k) => k.getAttribute("data-testid")));
    expect(ids).toEqual(Array(12).fill("pin-key"));
    await page.keyboard.type(PIN);
    await expect(page.getByTestId("stage")).toBeVisible();
  });

  test("the token of an older version leaves the device", async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem("fohmixer_token", "an.old.token"));
    await page.goto("/");
    await expect(pinPage(page)).toBeVisible();
    expect(await page.evaluate(() => localStorage.getItem("fohmixer_token"))).toBeNull();
  });
});

test.describe("A wrong PIN", () => {
  // The hub answers a wrong PIN with 401, which the browser reports as a
  // failed resource load.
  test.use({ allowedConsole: [/^Failed to load resource: /] });

  test("shows the error and clears the dots", async ({ page }) => {
    await page.goto("/");
    const wrong = String((Number(PIN) + 1) % 10000).padStart(4, "0");
    await typePin(page, wrong);
    await expect(pinPage(page).getByRole("status")).toHaveText("That is not the PIN.");
    await expect(typed(page)).toHaveCount(0);
    await expect(page.getByTestId("stage")).toHaveCount(0);
    expect(await loginOf(page)).toBe("");
    // The next try needs no touch first, on a keyboard neither.
    await page.keyboard.type(PIN);
    await expect(page.getByTestId("stage")).toBeVisible();
  });
});

test.describe("A login that is over", () => {
  test("ended elsewhere, it brings the PIN back on the open surface", async ({ page }) => {
    const loads = countLoads(page);
    // A page that has just connected still reads the layout: a login that ends
    // in that moment is a refused request on its console, and rightly so.
    const read = page.waitForEvent("console", (message) => message.text().startsWith("layout revision "));
    await openSurface(page);
    await read;
    // Logged out in another tab, which has the same cookie. Nothing of it is
    // an error on this page's console.
    const cookie = await loginOf(page);
    expect((await fetch(`${BASE}/api/logout`, { method: "POST", headers: { cookie } })).status).toBe(204);
    await expectLoginOnce(page, loads, 10_000);
    expect(await worn(page), "the look came back with the login page").toBe(1);
    await typePin(page, PIN);
    await expect(page.getByTestId("surface")).toHaveAttribute("data-connected", "true");
    expect(await worn(page)).toBe(0);
  });
});

test.describe("A restarted hub that knows no login any more", () => {
  // While it is down the page's reconnect requests fail: the browser reports
  // them as failed resource loads (and a socket that could not connect,
  // should one attempt land in the gap).
  test.use({
    allowedConsole: [[/^Failed to load resource: /, /^WebSocket connection to '.*' failed/], { scope: "test" }],
  });

  test("brings the PIN back once, with no reload", async ({ page }) => {
    const loads = countLoads(page);
    await openSurface(page);
    await harness("/hub/restart", { forget_logins: true });
    await expectLoginOnce(page, loads, 15_000);
    // A new login works against the restarted hub.
    await typePin(page, PIN);
    await expect(page.getByTestId("stage")).toBeVisible();
  });
});

test.describe("A hub that does not say who is in", () => {
  // Its refusals are failed resource loads.
  test.use({ allowedConsole: [{ text: /^Failed to load resource: /, url: /\/api\/session$/ }] });

  for (const [why, refuse] of [
    ["it is not there", (route: Route) => route.abort("connectionrefused")],
    ["its login is shut", (route: Route) => route.fulfill({ status: 503, json: { code: "LOGIN_SHUT", message: "…" } })],
  ] as const) {
    test(`because ${why} is asked until it does, and the surface opens by itself`, async ({ page }) => {
      let answers = false;
      await page.route("**/api/session", (route) => (answers ? route.continue() : refuse(route)));
      const opened = openSurface(page);
      await expect(page.getByTestId("unanswered")).toHaveText("Waiting for the hub (if it takes long, its log says why)");
      await expect(pinPage(page), "nobody has to log in again").toHaveCount(0);
      answers = true;
      await opened;
    });
  }
});
