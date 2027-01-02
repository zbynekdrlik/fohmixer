import type { Page } from "@playwright/test";
import { expect, test } from "./support/fixtures";
import {
  HARNESS,
  dispatchPointer,
  harness,
  hubStatus,
  login,
  openDetail,
  openSurface,
  resetSectors,
  setSectors,
  until,
  type SectorsDoc,
} from "./support/live";

// A mixer that is no Live (#379), in the place of the linked instance `mbc`:
// the harness runs the small mixer of `crates/fohmixer-desk`, which the
// shared crate serves as it serves smixer, and the FOH hub follows it. The
// page knows no difference: the same strips by the same labels, a fader that
// moves on either side, the loudness and STREAM LUFS, and with the mixer
// gone or without sound (#385) its strips alone say so.

const IPAD = { width: 1194, height: 834 };
const UP = 15_000;
const HINT = "Start smixer on the MBC PC. The faders come back by themselves.";

const DOC: SectorsDoc = {
  rev: 0,
  sectors: {
    lu: [{ id: "lu-1", title: "FOH", strips: [{ instance: "band", label: "Hand2 #" }] }],
    rd: [
      {
        id: "rd-1",
        title: "MBC",
        strips: [
          { instance: "mbc", label: "Hand 1" },
          { instance: "mbc", label: "Hand 2" },
        ],
      },
    ],
  },
};

const mbcStrips = (page: Page) => page.locator('[data-testid="strip"][data-instance="mbc"]');
const strip = (page: Page, label: string) => mbcStrips(page).and(page.locator(`[data-label="${label}"]`));

async function faderValue(page: Page, label: string): Promise<number> {
  return Number(await strip(page, label).getByTestId("fader").getAttribute("data-value"));
}

/** How the mixer's strips stand there. */
async function atTheMixer(): Promise<Record<string, { fader?: number; mute?: boolean; devices?: Record<string, boolean> }>> {
  const answer = await fetch(`${HARNESS}/mixer`);
  expect(answer.ok).toBe(true);
  return answer.json();
}

/** The dB of a fader from −14 dB up, by its value (Live's law). */
const dbOf = (value: number) => 40 * value - 34;

async function mbcIs(online: boolean) {
  const cookie = await login();
  await until(
    async () => (await hubStatus(cookie)).instances.find((i: any) => i.name === "mbc")?.online,
    (now) => now === online,
    `mbc ${online ? "there" : "away"}`,
    UP,
  );
}

test.describe("A mixer that is no Live (#379)", () => {
  test.beforeEach(async ({ page }) => {
    await harness("/hub/mixer", { on: true });
    await mbcIs(true);
    await setSectors(DOC);
    await page.setViewportSize(IPAD);
    await openSurface(page);
    await expect(mbcStrips(page)).toHaveCount(2, { timeout: UP });
  });

  test.afterEach(async ({ page }) => {
    // No page is open while the hub is down.
    await page.goto("about:blank");
    try {
      await harness("/hub/mixer", { on: false });
      await mbcIs(true);
    } finally {
      await resetSectors();
      await harness("/dfb", { files: {} });
    }
  });

  test("a fader and a mute moved on either side move on the other", async ({ page }) => {
    // −10 dB, as the mixer starts.
    await expect.poll(() => faderValue(page, "Hand 1"), { timeout: UP }).toBeCloseTo(0.6, 3);
    await harness("/mixer/strip", { id: "strip:hand-1", to: { fader: -14 } });
    await expect.poll(() => faderValue(page, "Hand 1"), { timeout: UP }).toBeCloseTo(0.5, 3);

    const cap = (await strip(page, "Hand 1").getByTestId("fader-cap").boundingBox())!;
    const [x, y] = [cap.x + cap.width / 2, cap.y + cap.height / 2];
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x, y - 80, { steps: 8 });
    await page.mouse.up();
    await expect.poll(() => faderValue(page, "Hand 1")).toBeGreaterThan(0.55);
    await expect
      .poll(async () => (await atTheMixer())["strip:hand-1"].fader! - dbOf(await faderValue(page, "Hand 1")), { timeout: UP })
      .toBeCloseTo(0, 1);
    expect((await atTheMixer())["strip:hand-2"].fader, "its neighbour stays").toBe(-20);

    const mute = strip(page, "Hand 2").getByTestId("mute");
    await expect(mute).toHaveAttribute("data-muted", "false", { timeout: UP });
    await harness("/mixer/strip", { id: "strip:hand-2", to: { mute: true } });
    await expect(mute).toHaveAttribute("data-muted", "true", { timeout: UP });
    await mute.click();
    await expect.poll(async () => (await atTheMixer())["strip:hand-2"].mute, { timeout: UP }).toBe(false);
    await expect(mute).toHaveAttribute("data-muted", "false");
  });

  test("its loudness stands on its strip, and STREAM LUFS in the column", async ({ page }) => {
    // −20 before a fader at −10.
    await expect(strip(page, "Hand 1").getByTestId("lufs")).toHaveText("−30.0", { timeout: UP });
    await expect(page.getByTestId("stream-lufs")).toHaveText("−14.3", { timeout: UP });
    await expect(page.getByTestId("stream-lufs")).toHaveAttribute("data-l", "in");
  });

  test("a strip's own page shows what the mixer has: a pan where there is one, and a Pro-Q 4 where there is one", async ({ page }) => {
    const first = await openDetail(page, "strip:hand-1", "mbc");
    await expect(first.getByTestId("pan")).toHaveAttribute("data-binding", "ready", { timeout: UP });
    await expect(first.getByTestId("pan-display")).toHaveText("C");
    await expect(first.getByTestId("eq-card")).toHaveCount(1, { timeout: UP });
    await expect(first.locator('[data-binding="unresolved"]')).toHaveCount(0);
    await first.getByTestId("detail-exit").click();

    // The second has none, as a group of strips.
    const second = await openDetail(page, "strip:hand-2", "mbc");
    await expect(second.getByTestId("fader")).toHaveAttribute("data-binding", "ready", { timeout: UP });
    await expect(second.getByTestId("pan")).toBeHidden({ timeout: UP });
    await expect(second.getByTestId("eq-note")).toHaveText("No Pro-Q 4 on this track.", { timeout: UP });
    await expect(second.locator('[data-binding="unresolved"]')).toHaveCount(0);
    await second.getByTestId("detail-exit").click();
  });

  test("a Pro-Q 4 of the mixer opens on the page, and its window is closed there with the page's exit", async ({ page }) => {
    const window = async () => (await fetch(`${HARNESS}/mixer/window`)).json();
    expect(await window()).toBeNull();
    const detail = await openDetail(page, "strip:hand-1", "mbc");
    await detail.getByTestId("eq-card").getByTestId("eq-open").click();
    const screen = page.getByTestId("eq-screen");
    await expect(screen).toHaveAttribute("data-state", "open", { timeout: UP });
    expect(await window()).toEqual({ strip: "strip:hand-1", device: "d2" });
    // Its picture comes.
    const canvas = screen.getByTestId("eq-canvas");
    await expect.poll(async () => Number(await canvas.getAttribute("data-frames")), { timeout: UP }).toBeGreaterThan(2);
    await screen.getByTestId("eq-exit").click();
    await expect.poll(window, { timeout: UP }).toBeNull();
    await detail.getByTestId("detail-exit").click();
  });

  test("a strip is heard in the page, and one that gives no sound says so", async ({ page }) => {
    type Stats = { played: number; level: number } | null;
    const stats = () => page.evaluate(() => (window as unknown as { __listen: () => Stats }).__listen());
    const first = await openDetail(page, "strip:hand-1", "mbc");
    await first.getByTestId("listen-key").click();
    await expect(first.getByTestId("listen-key")).toHaveAttribute("data-state", "listening", { timeout: UP });
    // Its tone at −12 dBFS, as the page's player measures it.
    await expect.poll(async () => (await stats())?.played ?? 0, { timeout: UP }).toBeGreaterThan(20);
    await expect.poll(async () => (await stats())?.level ?? -99, { timeout: UP }).toBeGreaterThan(-20);
    await first.getByTestId("detail-exit").click();
    const second = await openDetail(page, "strip:hand-2", "mbc");
    await expect(second.getByTestId("listen-key")).toHaveAttribute("data-state", "no_source", { timeout: UP });
    await second.getByTestId("listen-key").click();
    await expect(second.getByTestId("listen-key")).toHaveAttribute("data-state", "off");
    await second.getByTestId("detail-exit").click();
  });

  test("dfb's module on a strip is switched at the mixer, and the Gate the other way", async ({ page }) => {
    // The module works on while the mixer lets the sound past it: its file,
    // whose number stands in the strip's tag, never says off.
    await harness("/dfb", { files: { "now-7.json": { state: "knows", takes_db: 3.2 } } });
    const key = strip(page, "Hand 2").getByTestId("dfb-key");
    const word = key.getByTestId("dfb-word");
    const devices = async () => (await atTheMixer())["strip:hand-2"].devices;
    const hold = () => dispatchPointer(key, [{ type: "pointerdown" }, { wait: 800 }, { type: "pointerup" }]);
    await expect(word).toHaveText("−3.2", { timeout: UP });
    await expect(strip(page, "Hand 1").getByTestId("dfb-key")).toHaveCount(0);
    await hold();
    await expect(word).toHaveText("OFF", { timeout: UP });
    await expect.poll(devices, { timeout: UP }).toEqual({ dfb: false, Gate: true, Compressor: true });
    await hold();
    await expect(word).toHaveText("−3.2", { timeout: UP });
    await expect.poll(devices, { timeout: UP }).toEqual({ dfb: true, Gate: false, Compressor: true });
    // Switched at the mixer's own page.
    await harness("/mixer/strip", { id: "strip:hand-2", to: { devices: { dfb: false } } });
    await expect(word).toHaveText("OFF", { timeout: UP });
    await expect.poll(devices, { timeout: UP }).toEqual({ dfb: false, Gate: true, Compressor: true });
  });

  test("there and without sound, its strips say why in its own words", async ({ page }) => {
    await harness("/mixer/plays", { because: "no sound card" });
    for (const label of ["Hand 1", "Hand 2"]) {
      await expect(strip(page, label).getByTestId("strip-why")).toHaveText("NOT PLAYING", { timeout: UP });
      await expect(strip(page, label).getByTestId("strip-hint")).toHaveText("no sound card");
    }
    // Another reason, while it stays without sound.
    await harness("/mixer/plays", { because: "the set is still opening" });
    await expect(strip(page, "Hand 1").getByTestId("strip-hint")).toHaveText("the set is still opening", { timeout: UP });
    await harness("/mixer/plays", { because: null });
    await expect(mbcStrips(page).and(page.locator("[data-live]"))).toHaveCount(0, { timeout: UP });
    await expect(page.getByTestId("strip-hint")).toHaveCount(0);
    await expect.poll(() => faderValue(page, "Hand 1"), { timeout: UP }).toBeCloseTo(0.6, 3);
  });

  test("gone, its strips alone say so, and they come back by themselves", async ({ page }) => {
    await harness("/mixer/stop");
    for (const label of ["Hand 1", "Hand 2"]) {
      await expect(strip(page, label)).toHaveAttribute("data-live", "off", { timeout: UP });
      await expect(strip(page, label).getByTestId("strip-hint")).toHaveText(HINT);
    }
    await expect(page.locator('[data-testid="strip"][data-instance="band"]').first()).not.toHaveAttribute("data-live", /.*/);
    await harness("/mixer/start");
    await expect(mbcStrips(page).and(page.locator("[data-live]"))).toHaveCount(0, { timeout: UP });
    await expect(page.getByTestId("strip-hint")).toHaveCount(0);
    await expect.poll(() => faderValue(page, "Hand 1"), { timeout: UP }).toBeCloseTo(0.6, 3);
  });
});
