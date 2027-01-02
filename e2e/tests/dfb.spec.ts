import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import { test, expect } from "./support/fixtures";
import { LiveClient, MBC_MARKERS, crowded, dispatchPointer, harness, holdCheck, hostLine, hubStatus, openSurface, runCheck, until } from "./support/live";

// dfb's module on a microphone (#364, #372; the owner's approved mockups
// docs/mockups/dfb-key-v2.html, the key above SEL, and dfb-key-v1.html, the
// channel's page). SimLive's tracks 1 and 2 are the microphones: a `+DFB`
// Tuner, a `dfb` device and a Gate that is on. What a module does is its small
// file, which the harness writes as the module would (`/dfb`).

const LAYOUT = join(__dirname, "..", "..", "tools", "import-tosc", "fixtures", "expected-layout.json");
const HOLD_MS = 500;
const TRACKS = [1, 2, 3, 4];

/** The fixture with a group of marker strips (`+G:LUFS`) in the FOH page's second row. */
function withMics(): any {
  const frame = JSON.parse(readFileSync(LAYOUT, "utf-8"));
  const foh = frame.pages.find((p: any) => p.id === "foh");
  foh.rows[1].sections.push({ kind: "group", id: "lufs", title: "MICS", tags: "LUFS" });
  return frame;
}

const track = (n: number) => `live_set tracks ${n}`;
const amount = (n: number) => `${track(n)} devices[name=dfb] parameters[name=Amount]`;
const muted = (n: number) => `${track(n)} devices[name=dfb] parameters[name=Muted]`;
const gate = (n: number) => `${track(n)} devices[name=Gate] parameters[name=Device On]`;

const strip = (page: Page, label: string): Locator => page.locator(`.slot[data-group="lufs"] [data-testid="strip"][data-label="${label}"]`);
const key = (page: Page, label: string): Locator => strip(page, label).getByTestId("dfb-key");

/** What both modules' files say, Vox 1's first. */
const say = (one: object | null, two: object | null = { state: "off" }) =>
  harness("/dfb", { files: { ...(one ? { "now-5.json": one } : {}), ...(two ? { "now-6.json": two } : {}) } });

const box = async (at: Locator) => (await at.boundingBox())!;

test.describe("dfb's module on a microphone", () => {
  test.use({ viewport: { width: 1194, height: 834 } });
  let live: LiveClient | undefined;

  test.beforeEach(async () => {
    expect(await hostLine("band", "dfbdev 1 add 1 5")).toBe("DFBDEV 1");
    expect(await hostLine("band", "dfbdev 2 add 0 6")).toBe("DFBDEV 1");
    expect(await hostLine("band", `tuner track 1 set '"Vox 1" +G:LUFS +DFB +PIN'`)).toBe("TUNER 1");
    expect(await hostLine("band", `tuner track 2 set '"Vox 2" +G:LUFS +DFB +PIN'`)).toBe("TUNER 1");
    expect(await hostLine("band", `tuner track 3 set '"Keys" +G:LUFS +PIN'`)).toBe("TUNER 1");
    await say({ state: "knows", takes_db: 3.2 });
    await harness("/hub/layout", { layout: withMics() });
    live = await LiveClient.open();
  });

  test.afterEach(async ({ page }) => {
    await page.goto("about:blank");
    // None when the setup above did not get that far.
    await live?.set("band", track(1), "mute", false);
    live?.close();
    live = undefined;
    for (const n of TRACKS) await hostLine("band", `tuner track ${n} remove`);
    for (const n of TRACKS) await hostLine("band", `dfbdev ${n} remove`);
    await harness("/dfb", { files: {} });
    await harness("/hub/layout/reset");
    await until(async () => (await hubStatus()).layout.markers.found, (n: number) => n === MBC_MARKERS, "the Tuner markers gone", 10_000);
  });

  test("the key says what the module does, above SEL, and the fader stays as it was", async ({ page }) => {
    await openSurface(page);
    const one = key(page, "Vox 1");
    const word = one.getByTestId("dfb-word");
    await expect(one).toHaveAttribute("data-state", "knows");
    await expect(word).toHaveText("−3.2");
    await expect(key(page, "Vox 2")).toHaveAttribute("data-state", "off");
    await expect(key(page, "Vox 2").getByTestId("dfb-word")).toHaveText("OFF");
    // A track without a module has no key.
    await expect(strip(page, "Keys")).toBeVisible();
    await expect(strip(page, "Keys").getByTestId("dfb-key")).toHaveCount(0);

    for (const [width, height] of [
      [1194, 834],
      [1024, 700],
      [844, 390],
    ]) {
      await page.setViewportSize({ width, height });
      const why = `${width} x ${height}`;
      await expect
        .poll(async () => {
          // None for a moment while the strips are mounted anew.
          const [mic, plain] = [await strip(page, "Vox 1").getByTestId("fader").boundingBox(), await strip(page, "Keys").getByTestId("fader").boundingBox()];
          return mic && plain ? [mic.y - plain.y, mic.height - plain.height] : "not laid out";
        }, `${why}: the fader keeps its place and height`)
        .toEqual([0, 0]);
      // Right above SEL, at its left edge, and over none of the strip's texts.
      const sel = await box(strip(page, "Vox 1").getByTestId("detail-key").locator(".strip-sel-key"));
      const dfb = await box(one.locator(".strip-dfb-key"));
      expect(dfb.y + dfb.height, `${why}: above SEL`).toBeLessThanOrEqual(sel.y);
      expect(sel.y - dfb.y - dfb.height, `${why}: right above it`).toBeLessThan(6);
      const cap = await box(strip(page, "Vox 1").getByTestId("fader-cap"));
      expect(dfb.x + dfb.width, `${why}: clear of the fader's cap`).toBeLessThanOrEqual(cap.x + 0.5);
      const texts = ".strip-dfb b, .strip-dfb i, .strip-sel-word, .scale span, .group-side, .strip-set";
      await expect.poll(() => crowded(strip(page, "Vox 1"), texts), why).toEqual([]);
      for (const mic of [one, key(page, "Vox 2")]) expect(await crowded(mic.locator(".strip-dfb-key"), "b, i"), why).toEqual([]);
    }
    await page.setViewportSize({ width: 1194, height: 834 });

    await say({ state: "looks" });
    await expect(word).toHaveText("LEARN");
    await expect(one).toHaveAttribute("data-state", "looks");
    await say({ state: "waits" });
    await expect(word).toHaveText("WAIT");
    await say({ state: "knows", takes_db: 0 });
    await expect(word).toHaveText("0.0");
    // On in Live, and its file says a fault, or there is none.
    await say({ state: "knows", takes_db: 1, fault: "no second input" });
    await expect(word).toHaveText("FAIL");
    await say({ state: "waits" });
    await expect(word).toHaveText("WAIT");
    await say(null);
    await expect(word).toHaveText("FAIL");
    await expect(one).toHaveAttribute("data-state", "fails");
    // The other microphone heard nothing of it.
    await expect(key(page, "Vox 2").getByTestId("dfb-word")).toHaveText("OFF");
  });

  test("a hold of half a second switches this microphone alone, while it is held; a tap does nothing", async ({ page }) => {
    await openSurface(page);
    const two = key(page, "Vox 2");
    await expect(two).toHaveAttribute("data-state", "off");
    await dispatchPointer(two, [{ type: "pointerdown" }, { wait: 150 }, { type: "pointerup" }]);
    // Let go early, whenever the runner comes to it: nothing.
    await dispatchPointer(two, [{ type: "pointerdown" }, { wait: HOLD_MS - 200 }, { type: "pointerup" }]);
    await page.waitForTimeout(700);
    expect(await live!.get("band", amount(2), "value")).toBe(0);
    expect(await live!.get("band", gate(2), "value")).toBe(1);

    await holdCheck(page, HOLD_MS + 20);
    await dispatchPointer(two, [{ type: "pointerdown" }]);
    await expect(two).toHaveAttribute("data-holding", "true");
    await runCheck(page);
    // The finger is still down. Its file still says off: it waits.
    await expect(two.getByTestId("dfb-word")).toHaveText("WAIT");
    expect(await live!.get("band", amount(2), "value")).toBe(1);
    await dispatchPointer(two, [{ type: "pointerup" }]);
    // The Gate goes the other way, and the microphone beside it stays.
    await until(() => live!.get("band", gate(2), "value"), (v) => v === 0, "the Gate of Vox 2 off");
    expect([await live!.get("band", amount(1), "value"), await live!.get("band", gate(1), "value")]).toEqual([1, 1]);
    await say({ state: "knows", takes_db: 3.2 }, { state: "knows", takes_db: 12 });
    await expect(two.getByTestId("dfb-word")).toHaveText("−12.0");

    await dispatchPointer(two, [{ type: "pointerdown" }, { wait: HOLD_MS + 300 }, { type: "pointerup" }]);
    await expect(two.getByTestId("dfb-word")).toHaveText("OFF");
    expect(await live!.get("band", amount(2), "value")).toBe(0);
    await until(() => live!.get("band", gate(2), "value"), (v) => v === 1, "the Gate of Vox 2 on again");
  });

  test("a switch in Live shows, and a muted microphone's module may sleep", async ({ page }) => {
    await openSurface(page);
    const one = key(page, "Vox 1");
    await expect(one).toHaveAttribute("data-state", "knows");
    await live!.set("band", amount(1), "value", 0);
    await expect(one).toHaveAttribute("data-state", "off");
    await until(() => live!.get("band", gate(1), "value"), (v) => v === 1, "the Gate of Vox 1 on");
    await live!.set("band", amount(1), "value", 1);
    await expect(one).toHaveAttribute("data-state", "knows");
    await until(() => live!.get("band", gate(1), "value"), (v) => v === 0, "the Gate of Vox 1 off");

    await live!.set("band", track(1), "mute", true);
    await until(() => live!.get("band", muted(1), "value"), (v) => v === 1, "the module told its mute");
    await expect(one).toHaveCSS("opacity", "0.5");
    await live!.set("band", track(1), "mute", false);
    await until(() => live!.get("band", muted(1), "value"), (v) => v === 0, "the module told it is heard");
    await expect(one).toHaveCSS("opacity", "1");

    // Another module put in its place, asleep as the one it was copied from:
    // it is woken, and its switch moves the Gate again.
    expect(await hostLine("band", "dfbdev 1 remove")).toBe("DFBDEV 0");
    await expect(one).toHaveAttribute("data-state", "fails");
    expect(await hostLine("band", "dfbdev 1 add 0 5")).toBe("DFBDEV 1");
    await expect(one).toHaveAttribute("data-state", "off");
    await live!.set("band", muted(1), "value", 1);
    await until(() => live!.get("band", muted(1), "value"), (v) => v === 0, "the new module woken");
    await live!.set("band", amount(1), "value", 1);
    await expect(one).toHaveAttribute("data-state", "knows");
    await until(() => live!.get("band", gate(1), "value"), (v) => v === 0, "the Gate beside the new module off");
  });

  test("a fourth module stays off while three are on, and its key says so", async ({ page }) => {
    expect(await hostLine("band", "dfbdev 3 add 1 7")).toBe("DFBDEV 1");
    expect(await hostLine("band", "dfbdev 4 add 1 8")).toBe("DFBDEV 1");
    expect(await hostLine("band", `tuner track 3 set '"Keys" +G:LUFS +DFB +PIN'`)).toBe("TUNER 1");
    expect(await hostLine("band", `tuner track 4 set '"Vox 4" +G:LUFS +DFB +PIN'`)).toBe("TUNER 1");
    const waits = { state: "waits" };
    await harness("/dfb", { files: { "now-5.json": waits, "now-6.json": { state: "off" }, "now-7.json": waits, "now-8.json": waits } });
    await openSurface(page);
    const two = key(page, "Vox 2");
    const word = two.getByTestId("dfb-word");
    for (const label of ["Vox 1", "Keys", "Vox 4"]) await expect(key(page, label).getByTestId("dfb-word")).toHaveText("WAIT");
    await expect(word).toHaveText("MAX 3");
    expect(await crowded(two.locator(".strip-dfb-key"), "b, i")).toEqual([]);
    const hold = (at: Locator) => dispatchPointer(at, [{ type: "pointerdown" }, { wait: HOLD_MS + 300 }, { type: "pointerup" }]);
    await hold(two);
    await page.waitForTimeout(500);
    expect(await live!.get("band", amount(2), "value")).toBe(0);

    // The channel's page says why, and its key is refused by the hub.
    await dispatchPointer(strip(page, "Vox 2").getByTestId("detail-key"), [{ type: "pointerdown" }, { wait: 600 }, { type: "pointerup" }]);
    await expect(page.getByTestId("detail")).toHaveAttribute("data-guard", "false");
    const part = page.getByTestId("detail-dfb");
    await expect(part.getByTestId("dfb-now")).toHaveText("OFF");
    await expect(part.getByTestId("dfb-note")).toHaveText("No more may be on at a time. Switch another one off first.");
    await expect.poll(() => crowded(part, "h2, .col-now, .dfb-note, .col-key")).toEqual([]);
    const on = part.locator('[data-on="true"]');
    await dispatchPointer(on, [{ type: "pointerdown" }, { wait: 30 }, { type: "pointerup" }]);
    await expect(on).toHaveAttribute("data-refused", "true");
    expect(await live!.get("band", amount(2), "value")).toBe(0);
    await dispatchPointer(page.getByTestId("detail-exit"), [{ type: "pointerdown" }, { wait: 30 }, { type: "pointerup" }]);

    // One goes off, and the other may come on.
    await hold(key(page, "Vox 4"));
    await expect(word).toHaveText("OFF");
    await hold(two);
    await expect.poll(() => live!.get("band", amount(2), "value")).toBe(1);
    await expect(key(page, "Vox 4").getByTestId("dfb-word")).toHaveText("MAX 3");
  });

  test("the channel's page says it in words, with the same switch", async ({ page }) => {
    await openSurface(page);
    const open = async (label: string) => {
      await dispatchPointer(strip(page, label).getByTestId("detail-key"), [{ type: "pointerdown" }, { wait: 600 }, { type: "pointerup" }]);
      await expect(page.getByTestId("detail")).toHaveAttribute("data-label", label);
      await expect(page.getByTestId("detail")).toHaveAttribute("data-guard", "false");
    };
    await open("Vox 1");
    const part = page.getByTestId("detail-dfb");
    await expect(part.getByTestId("dfb-now")).toHaveText("WORKS · −3.2 dB");
    await expect(part.getByTestId("dfb-note")).toHaveText("Holds the ringing of this microphone.");
    const keys = part.getByTestId("dfb-switch");
    await expect(keys).toHaveText(["OFF", "ON"]);
    await expect(part.locator('[data-on="true"]')).toHaveAttribute("aria-pressed", "true");
    await dispatchPointer(part.locator('[data-on="false"]'), [{ type: "pointerdown" }, { wait: 30 }, { type: "pointerup" }]);
    await expect(part.getByTestId("dfb-now")).toHaveText("OFF");
    await expect(part.locator('[data-on="false"]')).toHaveAttribute("aria-pressed", "true");
    expect(await live!.get("band", amount(1), "value")).toBe(0);
    await dispatchPointer(part.locator('[data-on="true"]'), [{ type: "pointerdown" }, { wait: 30 }, { type: "pointerup" }]);
    await expect(part.getByTestId("dfb-now")).toHaveText("WORKS · −3.2 dB");
    await say(null);
    await expect(part.getByTestId("dfb-now")).toHaveText("NOT RUNNING");
    await expect(part.getByTestId("dfb-note")).toHaveText("ON, but the module does not answer.");
    await expect.poll(() => crowded(part, "h2, .col-now, .dfb-note, .col-key")).toEqual([]);
    // On in Live and off in its file for longer than a switch takes.
    await say({ state: "off" });
    await expect(part.getByTestId("dfb-now")).toHaveText("BYPASSED", { timeout: 10_000 });
    await expect(part.getByTestId("dfb-note")).toHaveText("ON, but Bypass is on in its window in Live.");
    await expect.poll(() => crowded(part, "h2, .col-now, .dfb-note, .col-key")).toEqual([]);
    await dispatchPointer(page.getByTestId("detail-exit"), [{ type: "pointerdown" }, { wait: 30 }, { type: "pointerup" }]);
    await open("Keys");
    await expect(part).toHaveCount(0);
  });
});
