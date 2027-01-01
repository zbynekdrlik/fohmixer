import type { Locator, Page } from "@playwright/test";
import { test, expect } from "./support/fixtures";
import { column, openMore, railKeysWhole } from "./support/column";
import { clipped, dispatchPointer, hubEvents, openSurface, pageEvents, until } from "./support/live";
import type { PointerStep } from "./support/live";

// The key HALL (#366): the tablet's own microphone as a level under the marks. The
// microphone here is a tone of a known level, made by the page's own audio,
// so both browsers measure the same.

const TAP: PointerStep[] = [{ type: "pointerdown" }, { wait: 60 }, { type: "pointerup" }];
/** A browser starts its audio only slowly on a busy runner. */
const SOON = { timeout: 10_000 };
/** What was heard before (the silence of a start too) leaves the key's mean after ten seconds. */
const ONCE_OVER = { timeout: 20_000 };

const key = (page: Page): Locator => page.getByTestId("hall-key");
const level = (page: Page): Locator => page.getByTestId("hall-level");
const tap = (page: Page) => dispatchPointer(key(page), TAP);
const shows = (page: Page, state: string) => expect(key(page)).toHaveAttribute("data-state", state, SOON);
const loud = async (page: Page) => Number((await level(page).textContent())!.replace("−", "-").replace(" dB", ""));

/** `hz` at -20 dB (its mean power) is what this page's microphone hears. */
async function hears(page: Page, hz: number) {
  await page.addInitScript((hz) => {
    const w = window as any;
    w.asked = [];
    w.tracks = [];
    const getUserMedia = async (wanted: any) => {
      w.asked.push(wanted);
      const context = new AudioContext();
      const tone = context.createOscillator();
      tone.frequency.value = hz;
      w.gain = context.createGain();
      w.gain.gain.value = 0.1 * Math.SQRT2;
      const out = context.createMediaStreamDestination();
      out.channelCount = 1;
      tone.connect(w.gain).connect(out);
      tone.start();
      const track = out.stream.getAudioTracks()[0];
      Object.defineProperty(track, "muted", { get: () => w.muted === track });
      const settings = track.getSettings.bind(track);
      track.getSettings = () => ({ ...settings(), echoCancellation: w.processed === track });
      w.tracks.push(track);
      return out.stream;
    };
    Object.defineProperty(navigator, "mediaDevices", { value: { getUserMedia }, configurable: true });
    const analyser = AudioContext.prototype.createAnalyser;
    AudioContext.prototype.createAnalyser = function (this: AudioContext) {
      return (w.analyser = analyser.call(this));
    };
  }, hz);
}

/**
 * All that the browser keeps for the key's next read is `db` loud. A tone's
 * change comes late: it passes from one audio context to another.
 */
const kept = (page: Page, db: number) =>
  expect
    .poll(
      () =>
        page.evaluate(() => {
          const analyser = (window as any).analyser as AnalyserNode;
          const samples = new Float32Array(analyser.fftSize);
          analyser.getFloatTimeDomainData(samples);
          return Math.round(10 * Math.log10(samples.reduce((sum, s) => sum + s * s, 0) / samples.length));
        }),
      SOON,
    )
    .toBe(db);

/** The page's microphone refuses as `name`; without one the page has none. */
async function refuses(page: Page, name?: string) {
  await page.addInitScript((name) => {
    const getUserMedia = () => Promise.reject(new DOMException("not now", name));
    Object.defineProperty(navigator, "mediaDevices", { value: name && { getUserMedia }, configurable: true });
  }, name);
}

const tracks = (page: Page): Promise<string[]> => page.evaluate(() => (window as any).tracks.map((t: any) => t.readyState));

test.describe("The key HALL", () => {
  test.use({ viewport: { width: 1194, height: 834 } });

  test("it stands in the column, off, and a tap measures the plain microphone", async ({ page }) => {
    const since = Date.now();
    await hears(page, 1000);
    await openSurface(page);
    await expect(key(page)).toHaveAttribute("data-state", "off");
    await expect(key(page)).toContainText("HALL");
    await expect(level(page)).toHaveText("off");
    expect(await column(page).locator('[data-testid="hall-key"]').count()).toBe(1);
    expect(await clipped(key(page))).toEqual([]);

    await tap(page);
    await shows(page, "on");
    await expect(level(page)).toHaveText("−20 dB", ONCE_OVER);
    expect(await clipped(key(page))).toEqual([]);
    expect(await railKeysWhole(page)).toEqual([]);
    expect(await page.evaluate(() => (window as any).asked)).toEqual([
      { audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false } },
    ]);

    // Ten decibels more are ten more on the key, once ten seconds are over.
    await page.evaluate(() => ((window as any).gain.gain.value *= Math.sqrt(10)));
    await expect(level(page)).toHaveText("−10 dB", ONCE_OVER);
    // The recorder has the numbers.
    const told = await until(
      async () => pageEvents(await hubEvents()).filter((e: any) => e.ev === "hall" && e.t >= since),
      (events) => events.some((e: any) => typeof e.db === "number"),
      "the hall's level in the recorder",
      20_000,
    );
    expect(told.filter((e: any) => e.mic).map((e: any) => e.mic)).toEqual(["starting", "on"]);
    for (const e of told.filter((e: any) => typeof e.db === "number")) {
      expect(e.db).toBeGreaterThanOrEqual(-20.6);
      expect(e.db).toBeLessThanOrEqual(-9.5);
      expect(e.most).toBeGreaterThanOrEqual(e.db);
    }

    // Off again: it stays in its place, and the microphone is let go.
    const place = await key(page).boundingBox();
    await tap(page);
    await shows(page, "off");
    await expect(level(page)).toHaveText("off");
    expect(await key(page).boundingBox()).toEqual(place);
    expect(await tracks(page)).toEqual(["ended"]);
  });

  test("a low tone counts as little as the ear hears of it", async ({ page }) => {
    await hears(page, 100);
    // WebKit on Linux tears a tone on its way from one audio context to
    // another (jumps of 0.22 between samples of a wave that has 0.002): clicks
    // the curve rightly counts. So the filters get this tone untorn.
    await page.addInitScript(() => {
      AudioContext.prototype.createMediaStreamSource = function (this: AudioContext) {
        const tone = this.createOscillator();
        tone.frequency.value = 100;
        const gain = this.createGain();
        gain.gain.value = 0.1 * Math.SQRT2;
        tone.connect(gain);
        tone.start();
        return gain as any;
      };
    });
    await openSurface(page);
    await tap(page);
    await shows(page, "on");
    // The A curve: 19.1 dB less at 100 Hz.
    await expect.poll(() => loud(page), ONCE_OVER).toBe(-39);
  });

  test("after a reload it is off, and only its own tap switches it on", async ({ page }) => {
    await hears(page, 1000);
    await openSurface(page);
    await tap(page);
    await shows(page, "on");
    await page.reload();
    await shows(page, "off");
    await openMore(page);
    await expect(page.getByTestId("more-keys")).toBeVisible();
    expect(await page.evaluate(() => (window as any).asked)).toEqual([]);
    await shows(page, "off");
  });

  test("a microphone that another program takes is told, and a tap takes it back", async ({ page }) => {
    const since = Date.now();
    await hears(page, 1000);
    await openSurface(page);
    const heard = () => expect(level(page)).toHaveText(/^−\d+ dB$/, SOON);
    await tap(page);
    await heard();
    const lost = () => shows(page, "taken").then(() => expect(level(page)).toHaveText("mic taken"));
    // A call mutes it, and gives it back: the level starts anew.
    await page.evaluate(() => ((window as any).muted = (window as any).tracks[0]));
    await lost();
    await page.evaluate(() => ((window as any).gain.gain.value *= Math.sqrt(10)));
    await kept(page, -10);
    await page.evaluate(() => ((window as any).muted = null));
    await shows(page, "on");
    await heard();
    expect(await loud(page)).toBe(-10);
    // The talkback turns the page's one microphone to a voice's processing.
    await page.evaluate(() => ((window as any).processed = (window as any).tracks[0]));
    await lost();
    await tap(page);
    await heard();
    expect(await tracks(page)).toEqual(["ended", "live"]);
    // Its track ends.
    await page.evaluate(() => (window as any).tracks[1].stop());
    await lost();
    await tap(page);
    await heard();
    expect(await tracks(page)).toEqual(["ended", "ended", "live"]);
    const why = await until(
      async () => pageEvents(await hubEvents()).filter((e: any) => e.ev === "hall" && e.t >= since && e.mic === "taken"),
      (events) => events.length === 3,
      "the three losses in the recorder",
    );
    expect(why.map((e: any) => e.why)).toEqual(["muted", "processed", "ended"]);
  });

  for (const [name, state, word] of [
    ["NotAllowedError", "blocked", "mic blocked"],
    ["NotFoundError", "failed", "no mic"],
    [undefined, "insecure", "needs https"],
  ] as const) {
    test(`it says "${word}" and stays a key`, async ({ page }) => {
      await refuses(page, name);
      await openSurface(page);
      await tap(page);
      await shows(page, state);
      await expect(level(page)).toHaveText(word);
      expect(await clipped(key(page))).toEqual([]);
      expect(await railKeysWhole(page)).toEqual([]);
    });
  }
});
