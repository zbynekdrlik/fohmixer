import { test, expect } from "./support/fixtures";
import { pinPage } from "./support/live";

/** The WASM module Trunk emits (`fohmixer-ui-<hash>_bg.wasm`, an unpadded hex u64). */
const APP_WASM = /\/fohmixer-ui-[0-9a-f]{1,16}_bg\.wasm$/;

test.describe("The app loads", () => {
  test("the root renders the app with its title", async ({ page }) => {
    await page.goto("/");
    await expect(page.getByTestId("app")).toBeVisible();
    await expect(page).toHaveTitle("fohmixer");
    // A device that is not logged in gets the engineer login.
    await expect(pinPage(page)).toBeVisible();
    // The loading shell is gone once the app has mounted.
    await expect(page.locator("#app-shell")).toHaveCount(0);
  });

  test("a deep link renders the same app", async ({ page }) => {
    const response = await page.goto("/foo/bar");
    expect(response?.status()).toBe(200);
    await expect(page.getByTestId("app")).toBeVisible();
    await expect(pinPage(page).locator(".ws-version")).toBeVisible();
    await expect(page).toHaveTitle("fohmixer");
  });

  test("a missing file is a 404, not the app", async ({ page }) => {
    const response = await page.request.get("/missing.js");
    expect(response.status()).toBe(404);
  });

  test("the program is kept for good; what has no sum in its name is only asked for again", async ({ page }) => {
    // #361: opened a second time, the letters and icons do not come whole.
    const program = page.waitForResponse(APP_WASM);
    await page.goto("/");
    expect((await program).headers()["cache-control"]).toBe("public, max-age=31536000, immutable");
    await expect(page.getByTestId("app")).toBeVisible();
    for (const [name, kept] of [
      ["/icons/icon-192.png", "public, max-age=86400"],
      ["/manifest.json", "no-cache"],
    ]) {
      const first = await page.request.get(name);
      expect(first.headers()["cache-control"], name).toBe(kept);
      const again = await page.request.get(name, { headers: { "If-None-Match": first.headers()["etag"] } });
      expect(again.status(), name).toBe(304);
    }
  });
});

// The app's own download can fail: the WiFi drops while a tablet loads the
// page, or the page is left before the WASM module arrived. The loading shell
// then says so and offers a reload; the shared loader writes the failure into
// the console once.

test.describe("A failed app download", () => {
  // The WASM download is aborted on purpose and the browser reports the
  // failed request (Chromium: net::ERR_CONNECTION_FAILED; WebKit words it its
  // own way), so exactly that resource-load line is declared, and the shared
  // loader's own (#361).
  test.use({
    allowedConsole: [[/^Failed to load resource: /, /^the page did not load: /], { scope: "test" }],
  });

  test("the shell shows the network hint and a retry that loads the app, with no uncaught error", async ({ page }) => {
    let blocked = true;
    await page.route(APP_WASM, (route) => (blocked ? route.abort("connectionfailed") : route.continue()));
    await page.goto("/");

    const failed = page.getByTestId("load-error");
    await expect(failed).toBeVisible({ timeout: 10_000 });
    await expect(failed).toContainText("same network as the Ableton PC");
    await expect(page.locator(".shell-spinner")).toBeHidden();

    blocked = false;
    await failed.getByRole("button", { name: "Try Again" }).click();
    await expect(page.getByTestId("app")).toBeVisible({ timeout: 15_000 });
    await expect(page.getByTestId("load-error")).toHaveCount(0);
  });
});
