import { test, expect } from "./support/fixtures";
import { openSurface, pinPage } from "./support/live";

test.describe("Version label (version-on-dashboard)", () => {
  test("landing page shows the backend version as v<semver>", async ({ page }) => {
    const api = await (await page.request.get("/api/version")).json();
    await page.goto("/");
    const label = pinPage(page).locator(".ws-version");
    await expect(label).toBeVisible();
    const text = ((await label.textContent()) ?? "").trim();
    expect(text).toMatch(/^v\d+\.\d+\.\d+(-dev\.\d+)?$/);
    expect(text).toBe(`v${api.version}`);
  });

  test("the surface shows it in the control column", async ({ page }) => {
    const api = await (await page.request.get("/api/version")).json();
    await openSurface(page);
    await expect(page.getByTestId("column").getByTestId("version")).toHaveText(`v${api.version}`);
  });
});
