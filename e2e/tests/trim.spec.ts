import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import { test, expect } from "./support/fixtures";
import { LiveClient, MBC_MARKERS, crowded, dispatchPointer, harness, holdCheck, hostLine, hubStatus, openSurface, runCheck, until } from "./support/live";

// The mics' input trims (#319, the design on the ticket; the owner's approved
// mockup docs/mockups/trim-v1.html): a strip says by how much its mic misses
// the target, its detail's INPUT tab says it in words over the history, ALL
// MICS shows every mic, and a trim changes only through a warning and a 2 s
// hold. SimLive's tracks 1 and 2 are the mics (`+LUFS:-25` Tuners, a Utility
// `Trim IN …` each); the hub starts with kept services and a running day of
// 23 minutes, so nothing has to be sung here (the counting is the hub's test,
// tests/it/trim.rs).

const LAYOUT = join(__dirname, "..", "..", "tools", "import-tosc", "fixtures", "expected-layout.json");
const DAY_MS = 86_400_000;
const HOLD_MS = 2_000;

/** The fixture with a LUFS group (the `+G:LUFS` marker strips) in the FOH page's second row. */
function withLufs(): any {
  const frame = JSON.parse(readFileSync(LAYOUT, "utf-8"));
  const foh = frame.pages.find((p: any) => p.id === "foh");
  foh.rows[1].sections.push({ kind: "group", id: "lufs", title: "LUFS", tags: "LUFS" });
  return frame;
}

const track = (n: number) => `live_set tracks ${n}`;
/** The hub's day (UTC) `ago` days back. */
const dayOf = (ago: number) => new Date(Date.now() - ago * DAY_MS).toISOString().slice(0, 10);
/** Its chip: `SUN 20.12`. */
const chipOf = (ago: number) => {
  const d = new Date(Date.now() - ago * DAY_MS);
  const name = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"][d.getUTCDay()];
  return `${name} ${d.getUTCDate()}.${d.getUTCMonth() + 1}`;
};

/** Half an hour ago, but today: the hub's day begins at midnight UTC. */
const lately = () => Math.max(Date.now() - 1_800_000, Date.parse(`${dayOf(0)}T00:00:00Z`));

/** A mic's kept service (today's: the last half an hour), 23 minutes sung. */
function service(ago: number, n: number, label: string, level: number, trim: number) {
  const day = dayOf(ago);
  const first = ago ? Date.parse(`${day}T09:00:00Z`) : lately();
  const off = Math.round((-250 - level) / 10);
  const sung = { first, last: first + 1_740_000, secs: 1380, level, off, trim };
  return { kind: "mic", day, instance: "band", target: track(n), label, goal: -25, ...sung, parts: [{ ...sung, songs: [] }] };
}

/** A mic's running day: 23 minutes sung at `level` under `trim`. */
function running(n: number, label: string, level: number, trim: number) {
  const first = lately();
  const off = Math.round((-250 - level) / 10);
  const part = { trim, first, last: Math.max(first, Date.now() - 60_000), tally: { [level]: 1380 }, off, hint: Math.abs(off) >= 3, songs: [] };
  return { instance: "band", target: track(n), label, goal: -25, trim, parts: [part] };
}

/** The hub's `trim` folder: Vox 1 low today and at two services before (its trim −4 dB), Vox 2 fits. */
function kept(): Record<string, string> {
  const files: Record<string, string> = {};
  for (const [ago, one, two] of [
    [0, -293, -254],
    [5, -293, -254],
    [12, -290, -246],
    [19, -254, -250],
  ]) {
    const lines = [service(ago, 1, "Vox 1", one, -40), service(ago, 2, "Vox 2", two, 0)];
    files[`trim-${dayOf(ago)}.jsonl`] = lines.map((l) => `${JSON.stringify(l)}\n`).join("");
  }
  files["today.json"] = JSON.stringify({ day: dayOf(0), mics: [running(1, "Vox 1", -293, -40), running(2, "Vox 2", -254, 0)] });
  return files;
}

/** A `+LUFS` marker strip by its label. */
const strip = (page: Page, label: string) => page.locator(`.slot[data-group="lufs"] [data-testid="strip"][data-label="${label}"]`);

/** Waits until the hub holds no Tuner marker: the next spec starts on the fixture. */
async function markersGone() {
  await until(async () => (await hubStatus()).layout.markers.found, (n: number) => n === MBC_MARKERS, "the Tuner markers gone", 10_000);
}

/** The Live set as the mics stand in it: two trims, one of them −4 dB. */
async function mics() {
  expect(await hostLine("band", "trimdev 1 add -40 Trim IN 1")).toBe("TRIMDEV 1");
  expect(await hostLine("band", "trimdev 2 add 0 Trim IN 2")).toBe("TRIMDEV 1");
  expect(await hostLine("band", `tuner track 1 set '"Vox 1" +G:LUFS +LUFS:-25 +PIN'`)).toBe("TUNER 1");
  expect(await hostLine("band", `tuner track 2 set '"Vox 2" +G:LUFS +LUFS:-25 +PIN'`)).toBe("TUNER 1");
}

/** A tap of a key that acts on its down or its lift (a finger's down and up). */
async function tap(key: Locator) {
  await expect(key).toBeVisible();
  await dispatchPointer(key, [{ type: "pointerdown" }, { wait: 30 }, { type: "pointerup" }]);
}

/** Opens a mic's detail from its strip's SEL, on `tab`. */
async function open(page: Page, label: string, tab: "lufs" | "mics"): Promise<Locator> {
  const sel = strip(page, label).getByTestId("detail-key");
  await expect(sel).toBeVisible();
  await dispatchPointer(sel, [{ type: "pointerdown" }, { wait: 600 }, { type: "pointerup" }]);
  const detail = page.getByTestId("detail");
  await expect(detail).toHaveAttribute("data-label", label);
  await expect(detail).toHaveAttribute("data-guard", "false");
  await tap(detail.locator(`[data-testid="detail-tab"][data-tab="${tab}"]`));
  return detail;
}

/**
 * Holds a key with a real pointer (the browser's own events and capture) past
 * the warning's 2 s; it goes under the pointer, which is lifted after it.
 */
async function holdUntilGone(page: Page, key: Locator, sheet: Locator) {
  const at = (await key.boundingBox())!;
  await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
  await page.mouse.down();
  await expect(sheet).toHaveCount(0, { timeout: HOLD_MS + 5000 });
  await page.mouse.up();
}

/** The texts are whole and apart once the page has laid itself out (a new size reaches it a few frames later). */
const fits = (within: Locator, texts: string, why?: string) => expect.poll(() => crowded(within, texts), why).toEqual([]);

/** The value Live holds for a track's trim, dB. */
const trimOf = async (live: LiveClient | undefined, path: string) => Math.round((await live!.get("band", path, "value")) * 350) / 10;

test.describe("The mics' input trims", () => {
  test.use({ viewport: { width: 1180, height: 820 } });
  let live: LiveClient | undefined;
  /** Vox 1's trim: its Utility's `Output`, the track's last device. */
  let output: string;

  test.beforeEach(async () => {
    await mics();
    await harness("/hub/layout", { layout: withLufs() });
    await harness("/hub/trim", { files: kept() });
    live = await LiveClient.open();
    const devices = await live.get("band", track(1), "devices");
    output = `${track(1)} devices ${devices.length - 2} parameters 1`;
    expect(await trimOf(live, output)).toBe(-4);
  });
  test.afterEach(async ({ page }) => {
    // The hub stops below: no page on it.
    await page.goto("about:blank");
    // None when the setup above did not get that far.
    live?.close();
    live = undefined;
    for (const n of [1, 2]) {
      await hostLine("band", `trimdev ${n} remove`);
      await hostLine("band", `tuner track ${n} remove`);
    }
    await harness("/hub/layout/reset");
    await harness("/hub/trim", { files: {} });
    await markersGone();
  });

  test("a mic that misses its target says so on its strip, over nothing and moving nothing", async ({ page }) => {
    await openSurface(page);
    const off = strip(page, "Vox 1");
    const hint = off.getByTestId("trim-hint");
    // By how much to turn it: ALL MICS suggests 0 for its -4 (#378).
    await expect(hint).toHaveText("TRIM+4");
    await expect(strip(page, "Vox 2")).toBeVisible();
    await expect(strip(page, "Vox 2").getByTestId("trim-hint")).toHaveCount(0);
    for (const [width, height] of [
      [1180, 820],
      [820, 1180],
      [1024, 700],
      [844, 390],
      [390, 844],
    ]) {
      await page.setViewportSize({ width, height });
      const why = `${width} x ${height}`;
      const place = (label: string) => strip(page, label).getByTestId("fader").boundingBox();
      // Laid out for the new size: a phone held upright mounts the strips anew
      // a moment after the resize, and meanwhile they are off the screen or gone.
      await expect
        .poll(async () => {
          const [one, two] = [await place("Vox 1"), await place("Vox 2")];
          if (!one || !two || two.x + two.width > width) return "not laid out";
          return [one.y - two.y, one.height - two.height];
        }, `${why}: the fader keeps its place and height`)
        .toEqual([0, 0]);
      await expect(hint).toBeVisible();
      // As it is, and with the longest value there is.
      for (const value of [null, "−12"]) {
        if (value) await hint.locator("b").evaluate((b, text) => ((b.firstChild as Text).data = text), value);
        const all = ".trim-hint span, .trim-hint b, .lufs, .group-side, .strip-set, .scale span, .strip-sel-word";
        await fits(off.locator(".strip-zone"), all, `${why} ${value ?? ""}`);
      }
    }
  });

  test("the advice stays on the strip after the service, over a reload, until the trim is turned in Live", async ({ page }) => {
    // Days later, and the hub started since: nobody has sung today.
    const files = kept();
    delete files["today.json"];
    delete files[`trim-${dayOf(0)}.jsonl`];
    await harness("/hub/trim", { files });
    // The hub was started anew: its socket too.
    live?.close();
    live = await LiveClient.open();
    await openSurface(page);
    const hint = strip(page, "Vox 1").getByTestId("trim-hint");
    await expect(hint).toHaveText("TRIM+3");
    await page.reload();
    await expect(hint).toHaveText("TRIM+3");
    await expect(strip(page, "Vox 2").getByTestId("trim-hint")).toHaveCount(0);
    // The table says the same.
    const detail = await open(page, "Vox 1", "mics");
    await expect(detail.locator('[data-testid="am-row"][data-label="Vox 1"]').getByTestId("am-to")).toHaveText("→ −1.0");
    await tap(detail.getByTestId("detail-exit"));
    const turn = (db: number) =>
      live!.cmd("band", [{ target: output, name: "set_prop", args: { prop: "value", value: db / 35 } }]);
    await turn(-1);
    await expect(hint).toHaveCount(0);
    await turn(-4);
    await expect(hint).toHaveText("TRIM+3");
  });

  test("one service alone advises nothing, on the strip or in the table (#378)", async ({ page }) => {
    const files = kept();
    for (const name of Object.keys(files)) if (name !== `trim-${dayOf(5)}.jsonl`) delete files[name];
    await harness("/hub/trim", { files });
    await openSurface(page);
    const detail = await open(page, "Vox 1", "mics");
    const row = detail.locator('[data-testid="am-row"][data-label="Vox 1"]');
    // The service's own result is there, so the days were read.
    await expect(row).toContainText("−4");
    await expect(row.getByTestId("am-to")).toHaveText("—");
    await expect(strip(page, "Vox 1").getByTestId("trim-hint")).toHaveCount(0);
  });

  test("INPUT says how far off the mic is, for this service, a past one and over the graph", async ({ page }) => {
    await openSurface(page);
    const detail = await open(page, "Vox 1", "lufs");
    await expect(detail.getByTestId("detail-tab")).toHaveText(["EQ", "INPUT", "ALL MICS"]);
    const box = detail.getByTestId("trim-verdict");
    await expect(box).toHaveAttribute("data-fit", "low");
    await expect(box.getByTestId("trim-when")).toHaveText("THIS SERVICE");
    await expect(box.getByTestId("trim-level")).toHaveText("−29.3");
    await expect(box.getByTestId("trim-goal")).toHaveText("−25");
    await expect(box.getByTestId("trim-say")).toHaveText("4 dB TOO LOW");
    await expect(box.getByTestId("trim-note")).toHaveText("23 min sung · low at 3 services in a row");
    await expect(box.getByTestId("trim-now")).toHaveText("Trim IN 1−4.0 dB");
    await expect(box.getByTestId("trim-told")).toHaveCount(0);
    // The graph opens on the running service, its average a line on its scale.
    const history = detail.getByTestId("lufs-history");
    const windows = history.getByTestId("lufs-window");
    await expect(windows).toHaveText(["10 MIN", "1 H", "SERVICE"]);
    await expect(windows.nth(2)).toHaveAttribute("aria-pressed", "true");
    const average = history.getByTestId("lufs-average");
    await expect(average).toHaveText("AVERAGE −29.3");
    // −13 … −37 LUFS over the plot: 16.3 of its 24 LU down.
    expect(await average.evaluate((e) => Number.parseFloat((e as HTMLElement).style.top))).toBeCloseTo(67.9, 1);
    // The services under it, each with its result.
    const days = history.getByTestId("lufs-day");
    const names = [5, 12, 19].map(chipOf);
    await expect(days.filter({ hasText: names[0] })).toHaveText(`${names[0]}4 LOW`);
    await expect(days.filter({ hasText: names[2] })).toHaveText(`${names[2]}OK`);
    // A past service: its own verdict and average.
    await tap(days.filter({ hasText: names[2] }));
    await expect(box.getByTestId("trim-when")).toHaveText(names[2]);
    await expect(box).toHaveAttribute("data-fit", "ok");
    await expect(box.getByTestId("trim-say")).toHaveText("OK");
    await expect(average).toHaveText("AVERAGE −25.4");
    await expect(history).toHaveAttribute("data-state", "day");
    // Another window leaves the service and is kept for the next mic.
    await tap(windows.first());
    await expect(windows.first()).toHaveAttribute("aria-pressed", "true");
    await expect(box.getByTestId("trim-when")).toHaveText("THIS SERVICE");
    await tap(windows.nth(2));
    await expect(windows.nth(2)).toHaveAttribute("aria-pressed", "true");
    await expect(history).toHaveAttribute("data-state", "live");
  });

  test("a trim changes only through the warning: leaving it, a tap beside it and a short hold change nothing, a 2 s hold writes while it is held", async ({ page }) => {
    await openSurface(page);
    const detail = await open(page, "Vox 1", "lufs");
    const sheet = detail.getByTestId("trim-sheet");
    const change = detail.getByTestId("trim-change");
    await tap(change);
    await expect(sheet.locator("h2")).toHaveText("CHANGE THE TRIM OF Vox 1");
    await expect(sheet.getByTestId("tw-now")).toHaveText("−4.0 dB");
    // The last three services, 4.2 dB under the target on average.
    await expect(sheet.getByTestId("tw-suggested")).toHaveText("0.0 dB");
    await expect(sheet.getByTestId("tw-source")).toHaveText("from the last 3 services");
    await expect(sheet.getByTestId("tw-new")).toHaveText("0.0 dB");
    await expect(sheet.getByTestId("tw-effect")).toHaveText([
      "PA level: this voice gets 4 dB louder in the hall at the same fader",
      "Gate and compressor work harder, reverb and delay get more signal",
      "Automation, lead and backing of every song were set with the old level",
    ]);
    // Out: LEAVE, the calm way, and a tap beside the panel.
    await tap(sheet.getByTestId("tw-leave"));
    await expect(sheet).toHaveCount(0);
    await tap(change);
    await sheet.getByTestId("trim-shade").dispatchEvent("pointerdown", { pointerId: 9, isPrimary: true, bubbles: true });
    await expect(sheet).toHaveCount(0);
    await tap(change);
    await tap(sheet.getByTestId("tw-minus"));
    await expect(sheet.getByTestId("tw-new")).toHaveText("−1.0 dB");
    await expect(sheet.getByTestId("tw-effect").first()).toContainText("3 dB louder");
    await tap(sheet.getByTestId("tw-plus"));
    await expect(sheet.getByTestId("tw-new")).toHaveText("0.0 dB");
    // Let go early: nothing.
    const hold = sheet.getByTestId("tw-hold");
    await expect(hold).toHaveText("HOLD 2 S TO CHANGE");
    await dispatchPointer(hold, [{ type: "pointerdown" }, { wait: HOLD_MS - 700 }, { type: "pointerup" }]);
    await page.waitForTimeout(1000);
    await expect(sheet).toBeVisible();
    expect(await hostLine("band", `sets value ${output}`)).toBe("SETS 0");
    expect(await trimOf(live, output)).toBe(-4);
    // A second finger turns the value during the hold: what shows now is not
    // what was held for, so nothing is written.
    await holdCheck(page, HOLD_MS + 20);
    await dispatchPointer(hold, [{ type: "pointerdown" }]);
    await dispatchPointer(sheet.getByTestId("tw-plus"), [{ type: "pointerdown" }, { type: "pointerup" }], 22, false);
    await expect(sheet.getByTestId("tw-new")).toHaveText("+1.0 dB");
    await runCheck(page);
    await expect(sheet.getByTestId("tw-failed")).toHaveText("NOT CHANGED: it was turned during the hold");
    await dispatchPointer(hold, [{ type: "pointerup" }]);
    expect(await hostLine("band", `sets value ${output}`)).toBe("SETS 0");
    await tap(sheet.getByTestId("tw-minus"));
    await expect(sheet.getByTestId("tw-new")).toHaveText("0.0 dB");
    // Held: written with the pointer still down, and the warning goes.
    await holdUntilGone(page, hold, sheet);
    expect(await trimOf(live, output)).toBe(0);
    expect(await hostLine("band", `sets value ${output}`)).toBe("SETS 1");
    // The page says the set is not saved, and what was sung before is over.
    await expect(detail.getByTestId("trim-now")).toHaveText("Trim IN 10.0 dB");
    await expect(detail.getByTestId("trim-told")).toHaveText("SAVE THE SET IN LIVE, ELSE −4.0 COMES BACK");
    await expect(detail.getByTestId("trim-note")).toContainText("trim changed since");
    // The way back is one key.
    await tap(change);
    await tap(sheet.getByTestId("tw-back"));
    await expect(sheet.getByTestId("tw-new")).toHaveText("−4.0 dB");
    await tap(sheet.getByTestId("tw-leave"));
    await tap(detail.getByTestId("detail-exit"));
    await expect(strip(page, "Vox 1").getByTestId("trim-hint")).toHaveCount(0);
  });

  test("a set opened again with the old trim says what it was, and a hold takes its value", async ({ page }) => {
    await openSurface(page);
    const detail = await open(page, "Vox 1", "lufs");
    const sheet = detail.getByTestId("trim-sheet");
    await tap(detail.getByTestId("trim-change"));
    await holdUntilGone(page, sheet.getByTestId("tw-hold"), sheet);
    await expect(detail.getByTestId("trim-now")).toHaveText("Trim IN 10.0 dB");
    // Live closed without saving and opened again: −4 dB is back.
    await harness("/host/band/restart");
    await mics();
    const box = page.getByTestId("detail").getByTestId("trim-verdict");
    await expect(box.getByTestId("trim-told")).toHaveText("SET REOPENED: TRIM IS −4.0, WAS 0.0", { timeout: 20_000 });
    // The warning opens on the value it was.
    await tap(box.getByTestId("trim-change"));
    await expect(sheet.getByTestId("tw-new")).toHaveText("0.0 dB");
    for (let n = 0; n < 4; n++) await tap(sheet.getByTestId("tw-minus"));
    await expect(sheet.getByTestId("tw-new")).toHaveText("−4.0 dB");
    await expect(sheet.getByTestId("tw-hold")).toHaveText("HOLD 2 S TO KEEP IT");
    await holdUntilGone(page, sheet.getByTestId("tw-hold"), sheet);
    await expect(box.getByTestId("trim-told")).toHaveCount(0);
    await expect(box.getByTestId("trim-now")).toHaveText("Trim IN 1−4.0 dB");
  });

  test("a mic with two trims shows both, the last one first in the warning", async ({ page }) => {
    expect(await hostLine("band", "trimdev 1 add 0 Trim IN 1b")).toBe("TRIMDEV 2");
    await openSurface(page);
    const detail = await open(page, "Vox 1", "lufs");
    await expect(detail.getByTestId("trim-now")).toHaveText(["Trim IN 1−4.0 dB", "Trim IN 1b0.0 dB"]);
    await tap(detail.getByTestId("trim-change"));
    const sheet = detail.getByTestId("trim-sheet");
    const devices = sheet.getByTestId("tw-device");
    await expect(devices).toHaveText(["Trim IN 1", "Trim IN 1b"]);
    await expect(devices.last()).toHaveAttribute("aria-pressed", "true");
    await expect(sheet.getByTestId("tw-now")).toHaveText("0.0 dB");
    await expect(sheet.getByTestId("tw-source")).toHaveText("from the last 3 services");
    // The suggestion is made for the last one: beside the other it is not
    // to be read as its value.
    await tap(devices.first());
    await expect(sheet.getByTestId("tw-now")).toHaveText("−4.0 dB");
    await expect(sheet.getByTestId("tw-suggested")).toHaveText("—");
    await expect(sheet.getByTestId("tw-source")).toHaveText("made for Trim IN 1b");
    await expect(devices.first()).toHaveAttribute("aria-pressed", "true");
    await tap(sheet.getByTestId("tw-leave"));
  });

  test("ALL MICS lists every mic's last services, its trim and the suggestion; a tap opens the mic", async ({ page }) => {
    await openSurface(page);
    const detail = await open(page, "Vox 2", "mics");
    const table = detail.getByTestId("all-mics");
    await expect(table.getByTestId("am-goal")).toHaveText("dB from the target −25, average of each service");
    await expect(table.getByTestId("am-day")).toHaveText([12, 5, 0].map((ago) => (ago ? chipOf(ago) : "TODAY")));
    const row = (label: string) => table.locator(`[data-testid="am-row"][data-label="${label}"]`);
    await expect(row("Vox 1").getByTestId("am-service")).toHaveText(["−4", "−4", "−4"]);
    await expect(row("Vox 1").getByTestId("am-trim")).toHaveText("−4.0");
    await expect(row("Vox 1").getByTestId("am-to")).toHaveText("→ 0.0");
    await expect(row("Vox 2").getByTestId("am-service")).toHaveText(["0", "0", "0"]);
    await expect(row("Vox 2").getByTestId("am-to")).toHaveText("OK");
    await expect(table.getByTestId("am-need")).toHaveText("1 mic needs a change. Tap a mic to open it.");
    await expect(table.getByTestId("am-chance")).toHaveText(/^NEXT CHANCE: (TODAY|THU \d+\.\d+), BEFORE THE REHEARSAL AT 17:00$/);
    await tap(row("Vox 1"));
    await expect(page.getByTestId("detail")).toHaveAttribute("data-label", "Vox 1");
    await expect(page.getByTestId("detail-middle")).toHaveAttribute("data-tab", "lufs");
    await expect(page.getByTestId("trim-level")).toHaveText("−29.3");
    // The mic shown already: its INPUT, the detail stays.
    await tap(page.getByTestId("detail-tab").last());
    await tap(row("Vox 1"));
    await expect(page.getByTestId("detail-middle")).toHaveAttribute("data-tab", "lufs");
  });

  // On any other day than a Thursday before the rehearsal the warning says so
  // (2027-01-07 is a Thursday; the page's clock only, local time).
  for (const [when, at, says] of [
    ["a Thursday morning", "2027-01-07T10:00:00", null],
    ["a Thursday evening", "2027-01-07T17:00:00", "THE REHEARSAL HAS BEGUN."],
    ["a Sunday", "2027-01-10T10:00:00", "TODAY IS SUNDAY."],
  ] as const) {
    test(`on ${when} the warning ${says ? "speaks against the change" : "has nothing against the change"}`, async ({ page }) => {
      await page.clock.setFixedTime(new Date(at));
      await openSurface(page);
      const detail = await open(page, "Vox 1", "lufs");
      await tap(detail.getByTestId("trim-change"));
      const sheet = detail.getByTestId("trim-sheet");
      await expect(sheet.getByTestId("tw-hold")).toBeVisible();
      if (says === null) {
        await expect(sheet.getByTestId("tw-when")).toHaveCount(0);
      } else {
        await expect(sheet.getByTestId("tw-when")).toHaveText(
          `${says} Change trims on Thursday before the rehearsal at 17:00, so there is time to tune the songs.`,
        );
      }
      await tap(sheet.getByTestId("tw-leave"));
    });
  }

  for (const [width, height] of [
    [1180, 820],
    [820, 1180],
    [844, 390],
    [390, 844],
  ]) {
    test(`INPUT, the warning and ALL MICS fit ${width} x ${height}`, async ({ page }) => {
      await openSurface(page);
      const detail = await open(page, "Vox 1", "lufs");
      await page.setViewportSize({ width, height });
      await expect(detail.getByTestId("lufs-average")).toBeVisible();
      const middle = detail.getByTestId("detail-middle");
      const texts = ".mtab, .v-num, .v-say b, .v-say small, .v-btn, .lh-now, .lh-fader, .lh-chip";
      await fits(middle, texts);
      expect((await detail.getByTestId("lufs-graph").boundingBox())!.height).toBeGreaterThan(80);
      await tap(detail.getByTestId("trim-change"));
      const sheet = detail.getByTestId("trim-sheet");
      await fits(sheet, "h2, .tw-num, .tw-steps button, h3, li, .tw-when, .tw-key");
      for (const key of ["tw-leave", "tw-hold", "tw-plus", "tw-minus"]) {
        await expect(sheet.getByTestId(key)).toBeInViewport({ ratio: 1 });
      }
      await tap(sheet.getByTestId("tw-leave"));
      await tap(detail.locator('[data-testid="detail-tab"][data-tab="mics"]'));
      const table = detail.getByTestId("all-mics");
      await expect(table.getByTestId("am-row")).toHaveCount(2);
      await fits(table, "th, td, .am-head b, .am-head span, .am-foot b, .am-foot span");
      await expect(table.getByTestId("am-need")).toBeInViewport({ ratio: 1 });
    });
  }
});
