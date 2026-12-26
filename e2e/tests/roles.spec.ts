import { test, expect, type Page } from "./support/fixtures";
import { BASE, PIN, loginOf, openSurface } from "./support/live";

// The MBC login (#184): a second PIN whose login reaches only the Live set
// mbc. On the harness's FOH hub (band and master, and since PR B the linked
// mbc of the harness's MBC hub) such a login sees the MBC strips and nothing
// of the FOH side; its foot says who is logged in and LOG OUT goes back to
// the login. The FOH engineer's page is unchanged: no line.

const MBC_PIN = process.env.E2E_MBC_PIN || "";

async function typePin(page: Page, pin: string) {
  for (const digit of pin) {
    await page.locator(`[data-testid="pin-key"][data-key="${digit}"]`).click();
  }
}

async function logInAsMbc(page: Page) {
  expect(MBC_PIN, "E2E_MBC_PIN is set by the job").not.toBe("");
  await page.goto("/");
  await expect(page.getByTestId("login")).toBeVisible();
  await typePin(page, MBC_PIN);
  await expect(page.getByTestId("login-line")).toHaveText("logged in: MBC");
}

test.describe("The MBC login", () => {
  test("an MBC login shows only MBC things", async ({ page }) => {
    await logInAsMbc(page);
    await expect(page.getByTestId("stage")).toBeVisible();
    // The linked mbc's strips only (PR B: the harness's FOH hub links the
    // MBC hub's mbc); give the hub's attach messages time to arrive: none of
    // them is FOH's.
    await expect(page.locator('[data-testid="strip"][data-instance="mbc"]').first()).toBeVisible({ timeout: 15_000 });
    await page.waitForTimeout(1500);
    const instances = await page
      .getByTestId("strip")
      .evaluateAll((all) => [...new Set(all.map((s) => s.getAttribute("data-instance")))]);
    expect(instances).toEqual(["mbc"]);
    await expect(page.locator('[data-testid="rail"] .btn')).toHaveCount(0);
    for (const id of ["deck-tab", "ableset-tab", "iem-row", "presenter-tab"]) {
      await expect(page.getByTestId(id), id).toHaveCount(0);
    }
    const badges = await page.getByTestId("badge").evaluateAll((all) => all.map((b) => b.getAttribute("data-instance")));
    expect(badges).toEqual(["mbc"]);
    await expect(page.getByTestId("logout")).toHaveText("LOG OUT");
    // The hub itself refuses the FOH side to this login.
    const cookie = await loginOf(page);
    const status = await fetch(`${BASE}/api/status`, { headers: { cookie } });
    expect(status.status).toBe(200);
    expect((await status.json()).instances.map((i: any) => i.name)).toEqual(["mbc"]);
    const songmap = await fetch(`${BASE}/api/songmap?instance=band`, { headers: { cookie } });
    expect(songmap.status).toBe(403);
    expect((await songmap.json()).code).toBe("ROLE");
  });

  test("LOG OUT returns to the login", async ({ page }) => {
    await logInAsMbc(page);
    const cookie = await loginOf(page);
    await page.getByTestId("logout").click();
    await expect(page.getByTestId("login")).toBeVisible();
    await expect(page).toHaveURL(/\/login$/);
    // The browser has it no more, and the hub takes it from nobody.
    expect(await loginOf(page)).toBe("");
    expect((await fetch(`${BASE}/api/status`, { headers: { cookie } })).status).toBe(401);
    // A reload stays on the login.
    await page.reload();
    await expect(page.getByTestId("login")).toBeVisible();
  });

  test.describe("whose LOG OUT does not reach the hub", () => {
    test.use({ allowedConsole: [{ text: /^Failed to load resource: /, url: /\/api\/logout$/ }] });

    test("says so and stays logged in, and the next one works", async ({ page }) => {
      await logInAsMbc(page);
      await page.route("**/api/logout", (route) => route.abort("connectionrefused"), { times: 1 });
      await page.getByTestId("logout").click();
      await expect(page.getByTestId("logout-failed")).toHaveText("Not logged out, try again");
      await expect(page.getByTestId("login-line")).toBeVisible();
      expect(await loginOf(page)).not.toBe("");
      await page.getByTestId("logout").click();
      await expect(page.getByTestId("login")).toBeVisible();
      expect(await loginOf(page)).toBe("");
    });
  });
});

test.describe("The engineer's page", () => {
  test("has no login line and no LOG OUT", async ({ page }) => {
    await openSurface(page);
    await expect(page.getByTestId("strip").first()).toBeVisible();
    await expect(page.getByTestId("column-foot")).toBeVisible();
    await expect(page.getByTestId("login-line")).toHaveCount(0);
    await expect(page.getByTestId("logout")).toHaveCount(0);
    expect(PIN).not.toBe("");
  });
});
