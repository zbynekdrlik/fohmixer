import { test, expect, type Page } from "./support/fixtures";
import type { Route } from "@playwright/test";
import { BASE, PIN, countLoads, harness, loginOf, openSurface } from "./support/live";

// The engineer login (S4 design note §6, spec X8; #321): a PIN pad, a cookie
// that keeps the device logged in and that no program of the page can read,
// and the PIN again, once and with a clean console, when the login is over.

async function typePin(page: Page, pin: string) {
  for (const digit of pin) {
    await page.locator(`[data-testid="pin-key"][data-key="${digit}"]`).click();
  }
}

/** The page, loaded once, shows the login within `timeout` ms and stays on it. */
async function expectLoginOnce(page: Page, loads: () => number, timeout: number) {
  await expect(page.getByTestId("login")).toBeVisible({ timeout });
  await expect(page).toHaveURL(/\/login$/);
  await page.waitForTimeout(3000);
  await expect(page.getByTestId("login")).toBeVisible();
  expect(loads(), "no reload").toBe(1);
}

test.describe("The engineer login", () => {
  test("the right PIN opens the surface and the device stays logged in", async ({ page }) => {
    await page.goto("/");
    await expect(page.getByTestId("login")).toBeVisible();
    await expect(page).toHaveURL(/\/login$/);
    await typePin(page, PIN);
    await expect(page.getByTestId("stage")).toBeVisible();
    await expect(page).toHaveURL(/:\d+\/$/);
    await expect(page.getByTestId("surface")).toHaveAttribute("data-connected", "true");
    // What logs it in is nothing that a program of the page could give away.
    expect(await loginOf(page)).not.toBe("");
    expect(await page.evaluate(() => document.cookie)).toBe("");
    // A reload keeps the device logged in: no login during a service.
    await page.reload();
    await expect(page.getByTestId("stage")).toBeVisible();
    await expect(page.getByTestId("login")).toHaveCount(0);
  });

  test("the keypad's clear and backspace edit the PIN", async ({ page }) => {
    await page.goto("/");
    await typePin(page, "12");
    await expect(page.locator(".pin-dot.filled")).toHaveCount(2);
    await page.locator('[data-testid="pin-key"][data-key="⌫"]').click();
    await expect(page.locator(".pin-dot.filled")).toHaveCount(1);
    await page.locator('[data-testid="pin-key"][data-key="CLR"]').click();
    await expect(page.locator(".pin-dot.filled")).toHaveCount(0);
    await expect(page.getByTestId("login-error")).toHaveCount(0);
  });

  test("the token of an older version leaves the device", async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem("fohmixer_token", "an.old.token"));
    await page.goto("/");
    await expect(page.getByTestId("login")).toBeVisible();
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
    await expect(page.getByTestId("login-error")).toHaveText("Wrong PIN");
    await expect(page.locator(".pin-dot.filled")).toHaveCount(0);
    await expect(page.getByTestId("stage")).toHaveCount(0);
    expect(await loginOf(page)).toBe("");
  });
});

test.describe("A login that is over", () => {
  test("ended elsewhere, it brings the PIN back on the open surface", async ({ page }) => {
    const loads = countLoads(page);
    let layouts = 0;
    page.on("response", (answer) => {
      if (answer.url().endsWith("/api/layout")) layouts += 1;
    });
    await openSurface(page);
    // A page reads the layout before its socket and once more after the
    // hub's hello: ended between that read's two requests, the login would
    // have the second one refused, on the console.
    await expect.poll(() => layouts).toBeGreaterThanOrEqual(2);
    // Logged out in another tab, which has the same cookie. Nothing of it is
    // an error on this page's console.
    const cookie = await loginOf(page);
    expect((await fetch(`${BASE}/api/logout`, { method: "POST", headers: { cookie } })).status).toBe(204);
    await expectLoginOnce(page, loads, 10_000);
    await typePin(page, PIN);
    await expect(page.getByTestId("surface")).toHaveAttribute("data-connected", "true");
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
      await expect(page.getByTestId("login"), "nobody has to log in again").toHaveCount(0);
      answers = true;
      await opened;
    });
  }
});
