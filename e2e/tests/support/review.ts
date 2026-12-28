import { expect, type Locator, type Page } from "@playwright/test";
import { BASE, PIN, fixtureLayout, login, typePin } from "./live";

// What the tests of the review's page (#320) share: the recordings are
// e2e/harness/review_files.py's, the seconds below are `river`'s there.

export const RIVER_S = 217;

/**
 * The strips of the recordings as today's layout has them: their loudness
 * points and colours; `pa` the anchor of the PA's.
 */
export function reviewedLayout(pa: object = { kind: "track", name: "PA" }): any {
  const layout = fixtureLayout();
  const strip = (name: string, instance: string, more: object = {}) => ({
    kind: "strip",
    strip_kind: "standard",
    ...more,
    binding: { instance, anchor: { kind: "track", name } },
  });
  const controls = [
    // Named: the number at a track's name is no part of its strip's label.
    ...[1, 2, 3, 4, 5].map((n) => strip(`VOX ${n}`, "band", { label: `VOX ${n}`, lufs: { target: -25 } })),
    ...["VOCALS", "BAND", "REVERB"].map((name) => strip(name, "band")),
    strip("BACKING", "band", { lufs: {} }),
    { kind: "strip", strip_kind: "standard", binding: { instance: "master", anchor: pa } },
  ];
  const foh = layout.pages.find((p: any) => p.id === "foh");
  foh.rows[1].sections.push({ kind: "group", id: "reviewed", title: "REVIEWED", controls });
  return layout;
}

/**
 * Listens in on the page: its gain's value and the sound behind it, and where
 * in the file its player played.
 */
export async function listenIn(page: Page) {
  await page.addInitScript(() => {
    const Player = window.Audio;
    const places: number[] = ((window as any).places = []);
    window.Audio = function () {
      const player = ((window as any).player = new Player());
      for (const event of ["playing", "timeupdate"])
        player.addEventListener(event, () => player.paused || places.push(player.currentTime));
      return player;
    } as any;
    const Real = window.AudioContext;
    window.AudioContext = class extends Real {
      createGain() {
        const gain = super.createGain();
        const ear = super.createAnalyser();
        gain.connect(ear);
        (window as any).heard = () => {
          const wave = new Float32Array(ear.fftSize);
          ear.getFloatTimeDomainData(wave);
          const power = wave.reduce((sum, x) => sum + x * x, 0) / wave.length;
          return { gain: gain.gain.value, db: 10 * Math.log10(power + 1e-12) };
        };
        return gain;
      }
    };
  });
}

export const heard = (page: Page): Promise<{ gain: number; db: number }> => page.evaluate(() => (window as any).heard());

/** The level of the tone in the test's recordings, once it has built up (the first 0.2 s of a file are quieter). */
export const TONE_DB = -25.3;

/**
 * Waits until a day's first song is open, with nothing of it on its way any
 * more: WebKit reports a read that leaving the page ends as a page error.
 */
export async function songOpen(page: Page) {
  await expect(page.getByTestId("review-strips").getByTestId("strip")).toHaveCount(10);
}

/** Nobody hides a strip (#344): the choice is one for every page. */
export async function showAll() {
  const headers = { cookie: await login(), "content-type": "application/json" };
  const kept = await fetch(`${BASE}/api/review/view`, { method: "PUT", headers, body: JSON.stringify({ hidden: [] }) });
  expect(kept.status).toBe(204);
}

/** Opens the page by its address and the service's River Song on it. */
export async function openRiver(page: Page) {
  await listenIn(page);
  await page.goto("/review");
  await typePin(page, PIN);
  await expect(page.getByTestId("review")).toBeVisible();
  await page.getByTestId("song").filter({ hasText: "118 River Song" }).nth(1).click();
  await expect(page.getByTestId("song-title")).toHaveText("118 River Song");
  await songOpen(page);
}

/** Where a second of River Song is on the wave. */
export async function onWave(page: Page, second: number) {
  const box = (await page.getByTestId("wave").boundingBox())!;
  return { x: box.x + (box.width * second) / RIVER_S, y: box.y + box.height / 2 };
}

export async function seek(page: Page, second: number) {
  const { x, y } = await onWave(page, second);
  await page.mouse.click(x, y);
}

export const strip = (page: Page, label: string): Locator => page.locator(`[data-testid="strip"][data-label="${label}"]`);
/** What a strip's fader stands at, as its readout says it. */
export const db = (page: Page, label: string): Locator => strip(page, label).getByTestId("db");
export const who = (page: Page, label: string): Locator => page.locator(".slot").filter({ has: strip(page, label) }).getByTestId("who");

/** The seconds a text of the page says (`1:45`). */
export async function timeOf(page: Page): Promise<number> {
  const [min, sec] = ((await page.getByTestId("time").textContent()) ?? "").split(":").map(Number);
  return min * 60 + sec;
}
