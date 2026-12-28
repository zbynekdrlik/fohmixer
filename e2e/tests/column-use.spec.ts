import type { Locator, Page } from "@playwright/test";
import { test, expect } from "./support/fixtures";
import {
  LiveClient,
  MBC_MARKERS,
  companion,
  dispatchPointer,
  dispatchSnapped,
  fixtureLayout,
  frames,
  harness,
  hostLine,
  hubEvents,
  hubStatus,
  openSurface,
  pageEvents,
  ready,
  resetSectors,
  selectPage,
  setSectors,
  toggleDoubleTap,
  track,
  until,
  type SectorsDoc,
} from "./support/live";
import {
  column,
  columnShows,
  columnTakesTouches,
  drawnBehindMore,
  headKeys,
  mark,
  markWord,
  marks,
  more,
  openMore,
  openRules,
  pickFromMore,
  pressRule,
  wholeKeys,
} from "./support/column";
import { DOC, band, master, openSectors, sectorsPage } from "./support/sectors";

// The control column by use (#348, the owner's approved
// docs/mockups/column-use-v1.html): FOH, ABLESET, DECK and MORE two by two,
// the layouts 40 px high, the three rules as rows whose tap opens their
// buttons, LOCK, and the rest behind MORE. No fader stands elsewhere, or
// longer or shorter, than on the page before it (2.10.0).

/** One mixer page, as the site has, and its rail: STAGE, REVERB and AUTOTUNE, then TALKBACK. */
function siteLayout(): any {
  const layout = fixtureLayout();
  layout.pages = layout.pages.filter((p: any) => p.id !== "cue");
  const foh = layout.pages.find((p: any) => p.id === "foh");
  const stage = foh.rail.find((c: any) => c.kind === "stage");
  const talkback = { ...foh.rail.find((c: any) => c.label === "ZVUKAR"), label: "TALKBACK" };
  // The reverbs' strips need a place of their own.
  foh.rows[1].sections.push({ kind: "group", id: "reverbs", title: "REVERBS", tags: "REVERBS" });
  foh.rail = [stage, { kind: "reverb", label: "REVERB" }, { kind: "autotune", label: "AUTOTUNE" }, talkback];
  return layout;
}

/** As many layouts as the site has: three rows in the left sectors. */
const SITE_DOC: SectorsDoc = {
  rev: 0,
  sectors: {
    ...DOC.sectors,
    lu: [...DOC.sectors.lu!, { id: "lu-3", title: "TRACKS", strips: [band("Hand2 #")] }],
    ld: [...DOC.sectors.ld!, { id: "ld-3", title: "ALL", strips: [master("A-Echo")] }],
  },
};

/** The most layouts a sector can have, in an upper and a lower one. */
const FULL_LAYOUTS: SectorsDoc = {
  rev: 0,
  sectors: {
    ...SITE_DOC.sectors,
    lu: [...SITE_DOC.sectors.lu!, { id: "lu-4", title: "MORE1", strips: [band("Hand2 #")] }],
    ld: [...SITE_DOC.sectors.ld!, { id: "ld-4", title: "MORE2", strips: [master("A-Echo")] }],
  },
};

/**
 * What a finger at the middle of `key` meets once `key` left the column and
 * `next` moved: whether `next` is there, whether it takes a touch at once (the
 * second tap of a double tap), and whether it does later. Watches from now.
 */
async function watchPlace(page: Page, key: Locator, next: string): Promise<{ x: number; y: number }> {
  await columnTakesTouches(page);
  const box = (await key.boundingBox())!;
  const at = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  await key.evaluate(
    (el, { x, y, next }) => {
      const item = el.closest(".more-item")!;
      const meets = () => document.elementFromPoint(x, y)?.closest(`[data-testid="${next}"]`) != null;
      new MutationObserver((_, watch) => {
        if (item.getAttribute("data-up") !== "false") return;
        watch.disconnect();
        // The page's own work of this change first: no finger comes before it.
        setTimeout(() => {
          const there = document.querySelector(`[data-testid="${next}"]`)!.getBoundingClientRect();
          (window as any).place = { there: there.top <= y && there.bottom >= y, atOnce: meets() };
          setTimeout(() => ((window as any).place.later = meets()), 600);
        }, 0);
      }).observe(item, { attributes: true, attributeFilter: ["data-up"] });
    },
    { ...at, next },
  );
  return at;
}
const ONLY_LATER = { there: true, atOnce: false, later: true };
const place = (page: Page) => page.evaluate(() => (window as any).place);

const talkback = (page: Page): Locator => page.locator('[data-testid="param-toggle"][data-label="TALKBACK"]');
const TALKBACK_ON = async (live: LiveClient) => (await live.get("band", track("Hand4 #"), "mute")) === false;

let live: LiveClient;
test.beforeEach(async () => {
  live = await LiveClient.open();
});
test.afterEach(async () => {
  live.close();
});

/** Whether a rule's own flag is on at the hub. */
const flag = (name: string) => async () => live.hub.get(name);

test.describe("The site's column", () => {
  const PA = "live_set tracks 6 devices 0 parameters 1";
  const STREAM = "live_set tracks 7 devices 0 chains 0 devices 0 parameters 1";
  const TAGS = [
    [2, '"Rev ST" +G:REVERBS +REVERB'],
    [3, '"Rev PA" +G:REVERBS +REVERB'],
    [6, '"Vox 1" +ID:VOX1 +AUTOTUNE:0'],
    [7, "+MUTE:VOX1 +AUTOTUNE"],
  ] as const;

  test.beforeAll(async () => {
    await harness("/hub/review", { on: true, hall: false });
    await harness("/hub/lock", { on: true });
  });

  test.afterAll(async () => {
    await harness("/hub/lock", { on: false });
    await harness("/hub/review", { on: false });
  });

  // The rules at work: both reverbs, a singer and a song in C, every AUTO on.
  test.beforeEach(async () => {
    await live.call("band", "live_set", "stop_playing");
    expect(await hostLine("band", "song time 0")).toBe("SONG 0.0");
    await harness("/hub/layout", { layout: siteLayout() });
    for (const [at, tag] of TAGS) expect(await hostLine("band", `tuner track ${at} set '${tag}'`)).toBe("TUNER 1");
    await hostLine("band", "cue add 0 001 Test One {C 120 4/4}");
    await hostLine("band", "cue add 100 SONG END");
    await setSectors(SITE_DOC);
    for (const name of ["stage_aut", "reverb_aut", "autotune_aut"]) live.setHub(name, true);
    await until(
      async () => (await hubStatus()).autotune.targets,
      (all: any[]) => all.length === 2 && all.every((t) => t.key?.want === "C"),
      "the singer's tracks and the key",
      10_000,
    );
  });

  test.afterEach(async () => {
    for (const name of LOUD) await live.set("band", track(name), "mute", true);
    for (const name of ["stage_aut", "reverb_aut", "reverb_low", "autotune_aut"]) live.setHub(name, false);
    await until(async () => (await hubStatus()).reverb.low ?? null, (low) => low === null, "REVERB at the song level");
    for (const at of [1, 0]) await hostLine("band", `cue remove ${at}`);
    for (const [at] of TAGS) await hostLine("band", `tuner track ${at} remove`);
    await resetSectors();
    await harness("/hub/layout/reset");
    await until(async () => (await hubStatus()).layout.markers.found, (n: number) => n === MBC_MARKERS, "the markers gone", 10_000);
    for (const target of [PA, STREAM]) await live.set("band", target, "value", 0);
  });

  /** The tracks of TECHALERT and of the site's TALKBACK: heard, their key is on. */
  const LOUD = ["TechAlert #", "Hand4 #"];

  // Each fader's zone on the page before #348 (2.10.0), in both engines.
  const FADERS: Record<string, Record<string, number[]>> = {
    "1194x834": {
      "band|Vocal 1 repro#": [11, 77, 110, 322],
      "band|Keys 1": [135, 77, 110, 322],
      "band|B-Main repro #": [674, 77, 122, 322],
      "master|Hand1 #": [11, 491, 110, 322],
      "master|Hand4 #": [135, 491, 110, 322],
      "master|A-Echo": [674, 491, 122, 322],
    },
    "390x844": {
      "band|Vocal 1 repro#": [11, 77, 71, 327],
      "band|Keys 1": [96, 77, 71, 327],
      "band|B-Main repro #": [223, 77, 79, 327],
      "master|Hand1 #": [11, 496, 71, 327],
      "master|Hand4 #": [96, 496, 71, 327],
      "master|A-Echo": [223, 496, 79, 327],
    },
    "844x390": {
      "band|Vocal 1 repro#": [11, 77, 85, 292],
      "band|Keys 1": [110, 77, 85, 292],
      "master|Hand1 #": [209.5, 77, 85, 292],
      "master|Hand4 #": [309, 77, 85, 292],
      "band|B-Main repro #": [450, 77, 95, 292],
      "master|A-Echo": [559, 77, 95, 292],
    },
  };

  /** Each fader's zone that is not where the page before had it. */
  async function fadersMoved(page: Page, size: string): Promise<string[]> {
    const now: Record<string, number[]> = await page.locator('[data-testid="strip"] [data-testid="fader"]').evaluateAll((all) =>
      Object.fromEntries(
        all.map((fader) => {
          const strip = fader.closest('[data-testid="strip"]')!;
          const { x, y, width, height } = fader.getBoundingClientRect();
          return [`${strip.getAttribute("data-instance")}|${strip.getAttribute("data-track")}`, [x, y, width, height]];
        }),
      ),
    );
    const before = FADERS[size];
    expect(Object.keys(now).sort()).toEqual(Object.keys(before).sort());
    return Object.keys(before).filter((strip) => before[strip].some((at, i) => Math.abs(now[strip][i] - at) > 1)).map((strip) => `${strip}: ${now[strip]}`);
  }

  // The least height of a key: the design's on a screen that has it, today's
  // low rows on a phone on its side.
  for (const [width, height, least] of [
    [1194, 834, 40],
    [390, 844, 40],
    [844, 390, 24],
  ] as const) {
    test(`at ${width} x ${height} every key is whole, whatever is open, and no fader moved`, async ({ page }) => {
      const phone = width !== 1194;
      const size = `${width}x${height}`;
      await page.setViewportSize({ width, height });
      await openSectors(page);
      await expect(markWord(page, "autotune")).toHaveText("C");
      await expect(page.getByTestId("lock-who")).toHaveText("Ableton free");
      await frames(page);
      expect(await fadersMoved(page, size)).toEqual([]);
      if (phone) await page.getByTestId("thin-burger").click();

      // Two by two.
      const head = await headKeys(page).evaluateAll((all) =>
        all.map((key) => {
          const { x, y, width, height } = key.getBoundingClientRect();
          return { says: key.textContent, x: Math.round(x), y: Math.round(y), width: Math.round(width), height };
        }),
      );
      expect(head.map((key) => key.says)).toEqual(["FOH", "ABLESET", "DECK", "MORE"]);
      const rows = [...new Set(head.map((key) => key.y))];
      expect(rows.map((y) => head.filter((key) => key.y === y).length)).toEqual([2, 2]);
      expect(new Set(head.map((key) => key.width)).size).toBe(1);
      if (height > 520) for (const key of head) expect(key.height, key.says!).toBeGreaterThanOrEqual(42);

      await columnShows(page, "nothing");
      expect(await wholeKeys(page, least)).toEqual([]);
      expect(await drawnBehindMore(page)).toEqual([]);
      await expect(page.getByTestId("rules").locator(".btn:visible")).toHaveCount(0);

      // Both of MORE's controls on: they stand under LOCK, whole. On a phone
      // on its side the layouts give them the height of a row.
      for (const name of LOUD) await live.set("band", track(name), "mute", false);
      await expect.poll(() => drawnBehindMore(page)).toEqual(["TALKBACK", "alert-toggle"]);
      await frames(page);
      expect(await wholeKeys(page, least, ".rail")).toEqual([]);
      expect(await wholeKeys(page, height > 520 ? least : 19, ".column-mid")).toEqual([]);
      expect(await fadersMoved(page, size)).toEqual([]);
      for (const name of LOUD) await live.set("band", track(name), "mute", true);
      await expect.poll(() => drawnBehindMore(page)).toEqual([]);

      await openRules(page);
      await expect(marks(page)).toBeHidden();
      await expect(page.getByTestId("rules").locator(".btn:visible")).toHaveCount(3);
      expect(await wholeKeys(page, least)).toEqual([]);
      expect(await fadersMoved(page, size)).toEqual([]);

      await openMore(page);
      expect((await drawnBehindMore(page)).sort()).toEqual(
        ["iem-tab", "presenter-tab", "review-tab", "TALKBACK", "alert-toggle", "arrange", "manual-open"].sort(),
      );
      await expect(page.getByTestId("sector-layouts")).toBeHidden();
      await expect(page.getByTestId("lock-key")).toBeHidden();
      expect(await wholeKeys(page, least)).toEqual([]);
      expect(await fadersMoved(page, size)).toEqual([]);
      if (!phone) {
        // The rows stand in the design's order, under two lines.
        expect(await drawnBehindMore(page)).toEqual(["iem-tab", "presenter-tab", "review-tab", "TALKBACK", "alert-toggle", "arrange", "manual-open"]);
        await expect(page.getByTestId("more-keys").locator("hr:visible")).toHaveCount(2);
        // The middle alone: the head and the foot stay.
        await expect(headKeys(page).first()).toBeVisible();
        await expect(page.getByTestId("version")).toBeVisible();
        return;
      }
      // The phone's ✕ closes MORE with the column.
      await page.getByTestId("column-close").click();
      await expect(column(page)).toBeHidden();
      await expect(page.getByTestId("more-keys")).toBeHidden();
      await page.getByTestId("thin-burger").click();
      await columnShows(page, "nothing");
    });
  }

  // An iPad under Safari's bars; the last leaves as much room as 1024 x 700
  // with the scene's line and the hall's in the foot.
  for (const [width, height, layouts] of [
    [1180, 740, 3],
    [1024, 700, 3],
    [1024, 672, 3],
    [1024, 672, 4],
  ] as const) {
    test(`at ${width} x ${height}, ${layouts} layouts a sector, TALKBACK and TECHALERT that are on are whole, the rules' buttons open too`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      if (layouts === 4) await setSectors(FULL_LAYOUTS);
      for (const name of LOUD) await live.set("band", track(name), "mute", false);
      await openSectors(page);
      await expect(page.getByTestId("lock-who")).toHaveText("Ableton free");
      await expect(page.getByTestId("stage-mini")).toBeVisible();
      await expect.poll(() => drawnBehindMore(page)).toEqual(["TALKBACK", "alert-toggle"]);
      await frames(page);
      const least = layouts === 4 ? 20 : 24;
      expect(await wholeKeys(page, 24, ".rail")).toEqual([]);
      expect(await wholeKeys(page, least)).toEqual([]);
      await openRules(page);
      await frames(page);
      expect(await wholeKeys(page, 24, ".rail")).toEqual([]);
      expect(await wholeKeys(page, least)).toEqual([]);
      await openMore(page);
      expect(await wholeKeys(page, 40)).toEqual([]);
    });
  }

  test.describe("on the tablet", () => {
    test.use({ viewport: { width: 1194, height: 834 } });

    test("a row says what its rule does, in its button's colour once it is not calm", async ({ page }) => {
      await openSectors(page);
      // Live plays: the mics muted by the rule, the reverbs at the song's
      // level; it stands: open, and 10 dB down.
      await live.call("band", "live_set", "start_playing");
      await expect(markWord(page, "stage")).toHaveText("muted");
      await expect(markWord(page, "reverb")).toHaveText("0 dB");
      await expect(mark(page, "reverb")).toHaveAttribute("data-lit", "true");
      await live.call("band", "live_set", "stop_playing");
      await expect(markWord(page, "stage")).toHaveText("open");
      await expect(mark(page, "stage")).toHaveAttribute("data-lit", "true");
      await expect(markWord(page, "reverb")).toHaveText("−10 dB", { timeout: 10_000 });
      await expect(mark(page, "reverb")).toHaveAttribute("data-tone", "low");
      await expect(mark(page, "reverb")).toHaveAttribute("data-lit", "false");
      await expect(markWord(page, "autotune")).toHaveText("C");
      await expect(mark(page, "autotune")).toHaveAttribute("data-tone", "text");
      const calm = await markWord(page, "stage").evaluate((el) => getComputedStyle(el).color);
      expect(await markWord(page, "autotune").evaluate((el) => getComputedStyle(el).color)).toBe(calm);
      expect(await markWord(page, "reverb").evaluate((el) => getComputedStyle(el).color)).not.toBe(calm);
      // A rule off by hand says so; one whose tracks are gone is red.
      live.setHub("autotune_aut", false);
      await expect(markWord(page, "autotune")).toHaveText("AUTO off");
      for (const at of [2, 3]) await hostLine("band", `tuner track ${at} remove`);
      await expect(markWord(page, "reverb")).toHaveText("missing", { timeout: 10_000 });
      await expect(mark(page, "reverb")).toHaveAttribute("data-tone", "broken");
      await expect(markWord(page, "reverb")).toHaveCSS("color", "rgb(255, 59, 48)");
      expect(await wholeKeys(page, 40)).toEqual([]);
    });

    test("a tap opens the rules' buttons, a hold in them works past the 5 s, and they close 5 s after it", async ({ page }) => {
      await openSectors(page);
      await expect(markWord(page, "stage")).toHaveText("open");
      const since = await page.evaluate(() => performance.timeOrigin + performance.now());
      const stage = page.getByTestId("stage-mics");
      await column(page).evaluate((el) => {
        const w = window as any;
        w.closedAt = null;
        new MutationObserver(() => {
          if (el.getAttribute("data-opened") === "rules") w.openedAt ??= performance.now();
          else w.closedAt ??= performance.now();
        }).observe(el, { attributes: true, attributeFilter: ["data-opened"] });
      });
      await openRules(page);
      // The finger comes 4.3 s after the tap and stays 1.4 s: it fills, acts
      // while it is down, and nothing closes under it.
      const left = await page.evaluate(() => (window as any).openedAt + 4300 - performance.now());
      expect(left, "the finger is in time").toBeGreaterThan(0);
      const press = await dispatchSnapped(stage, [
        { wait: left },
        { type: "pointerdown" },
        { wait: 800 },
        { snap: true },
        { wait: 600 },
        { type: "pointerup" },
      ]);
      expect(press.snaps[0]).toMatchObject({ holding: "true", failed: false });
      await until(flag("stage_aut"), (on) => on === false, "STAGE AUT off by the hold");
      await expect(column(page)).toHaveAttribute("data-opened", "rules");
      await expect(column(page)).toHaveAttribute("data-opened", "nothing", { timeout: 8000 });
      const stayed = (await page.evaluate(() => (window as any).closedAt)) - press.end;
      expect(stayed, "ms from the lift to the close").toBeGreaterThan(4900);
      expect(stayed).toBeLessThan(6500);
      await columnShows(page, "nothing");
      await expect(markWord(page, "stage")).toHaveText("AUTO off");
      // Each opening and closing is in the recorder, with why.
      const steps = await until(
        async () => pageEvents(await hubEvents()).filter((e: any) => e.ev === "tab" && e.what === "fold" && e.t >= since),
        (all: any[]) => all.some((e) => e.why === "idle"),
        "the recorder's steps",
        15_000,
      );
      expect(steps.map((e: any) => [e.opened, e.why])).toEqual([
        ["rules", "tap"],
        ["nothing", "idle"],
      ]);
    });

    test("a tap elsewhere closes the rules, not while a finger holds one of them", async ({ page }) => {
      await openSectors(page);
      await openRules(page);
      const reverb = page.getByTestId("reverb");
      await ready(reverb);
      const outside = async (id: number, primary: boolean) =>
        dispatchPointer(sectorsPage(page), [{ type: "pointerdown" }, { type: "pointerup" }], id, primary);
      await dispatchPointer(reverb, [{ type: "pointerdown" }]);
      await outside(33, false);
      await expect(column(page)).toHaveAttribute("data-opened", "rules");
      await until(async () => live.reverb?.aut, (on) => on === false, "REVERB AUT off by the hold");
      await dispatchPointer(reverb, [{ type: "pointerup" }]);
      await expect(column(page)).toHaveAttribute("data-opened", "rules");
      await outside(34, true);
      await columnShows(page, "nothing");
      // So does a key of the head, which does its own work too.
      await openRules(page);
      await more(page).click();
      await columnShows(page, "more");
    });

    test("the second tap of a double tap on the marks reaches no rule", async ({ page }) => {
      await openSectors(page);
      await expect(markWord(page, "stage")).toHaveText("open");
      await page.getByTestId("rail").evaluate((rail) => {
        (window as any).presses = 0;
        rail.querySelector(".rules")!.addEventListener("pointerdown", () => ((window as any).presses += 1), true);
      });
      const field = (await marks(page).boundingBox())!;
      const at = [field.x + field.width / 2, field.y + 20] as const;
      await page.mouse.dblclick(...at);
      await columnShows(page, "rules");
      expect(await page.evaluate(() => (window as any).presses)).toBe(0);
      expect(await flag("stage_aut")()).toBe(true);
      await expect(markWord(page, "stage")).toHaveText("open");
      // The button under it takes the next touch.
      await page.mouse.click(...at);
      expect(await page.evaluate(() => (window as any).presses)).toBe(1);
    });

    test("AUTOTUNE's panel keeps its button in the column; a tap outside closes both", async ({ page }) => {
      await openSectors(page);
      const autotune = page.getByTestId("autotune");
      await openRules(page);
      await ready(autotune);
      await pressRule(autotune, [{ type: "pointerdown" }, { wait: 100 }, { type: "pointerup" }]);
      const panel = page.locator(".tpanel");
      await expect(panel).toBeVisible();
      await page.waitForTimeout(6000);
      await expect(panel).toBeVisible();
      await expect(autotune).toBeVisible();
      await page.evaluate(() => {
        for (const type of ["pointerdown", "pointerup"]) {
          document.body.dispatchEvent(new PointerEvent(type, { pointerId: 41, pointerType: "touch", isPrimary: true, bubbles: true, cancelable: true }));
        }
      });
      await expect(panel).toHaveCount(0);
      await columnShows(page, "nothing");
    });

    test("ARRANGE stands in the column while it is on, the layouts' keys beside it", async ({ page }) => {
      await openSectors(page);
      await pickFromMore(page, "arrange");
      await columnShows(page, "nothing");
      await expect(sectorsPage(page)).toHaveAttribute("data-arrange", "true");
      const key = page.getByTestId("arrange");
      await expect(key).toHaveText("⇄ ARRANGE");
      expect(await drawnBehindMore(page)).toEqual(["arrange"]);
      await expect(marks(page)).toBeHidden();
      // Whole and a finger's size, over what the mode dims.
      const box = (await key.boundingBox())!;
      const layouts = (await page.getByTestId("sector-layouts").boundingBox())!;
      const lock = (await page.getByTestId("lock-key").boundingBox())!;
      expect(box.height).toBeGreaterThanOrEqual(40);
      expect(box.y).toBeGreaterThanOrEqual(layouts.y + layouts.height);
      expect(box.y + box.height).toBeLessThanOrEqual(lock.y);
      await expect(page.getByTestId("lock-key")).toHaveCSS("pointer-events", "none");
      await key.click();
      await expect(sectorsPage(page)).toHaveAttribute("data-arrange", "false");
      expect(await drawnBehindMore(page)).toEqual([]);
      await expect(marks(page)).toBeVisible();
    });

    test("the second tap on ARRANGE that ends the mode reaches nothing that came to its place", async ({ page }) => {
      await live.set("band", track("TechAlert #"), "mute", false);
      await openSectors(page);
      await expect.poll(() => drawnBehindMore(page)).toEqual(["alert-toggle"]);
      await pickFromMore(page, "arrange");
      await expect(sectorsPage(page)).toHaveAttribute("data-arrange", "true");
      const at = await watchPlace(page, page.getByTestId("arrange"), "rail");
      await page.mouse.click(at.x, at.y);
      await expect(sectorsPage(page)).toHaveAttribute("data-arrange", "false");
      await expect.poll(() => place(page)).toEqual(ONLY_LATER);
      expect(await live.get("band", track("TechAlert #"), "mute")).toBe(false);
    });
  });
});

test.describe("MORE", () => {
  test.use({ viewport: { width: 1194, height: 834 } });

  test("its key, a page and 15 s close it; a page chosen there lights it and FOH leads back", async ({ page }) => {
    await openSurface(page);
    await expect(more(page)).toHaveAttribute("data-selected", "false");
    await openMore(page);
    await expect(more(page)).toHaveAttribute("data-selected", "true");
    await more(page).click();
    await columnShows(page, "nothing");
    await expect(more(page)).toHaveAttribute("data-selected", "false");

    await pickFromMore(page, "presenter-tab");
    await columnShows(page, "nothing");
    await expect(page.getByTestId("page")).toHaveAttribute("data-extra", "presenter");
    await expect(more(page)).toHaveAttribute("data-selected", "true");
    await expect(page.locator('[data-testid="tab"][data-page="foh"]')).toHaveAttribute("data-selected", "false");
    await selectPage(page, "foh");
    await expect(page.getByTestId("page")).toHaveAttribute("data-extra", "none");
    await expect(more(page)).toHaveAttribute("data-selected", "false");

    // A page's tab closes it too, ABLESET and DECK as well.
    await openMore(page);
    await page.getByTestId("deck-tab").click();
    await columnShows(page, "nothing");
    await expect(page.getByTestId("page")).toHaveAttribute("data-extra", "deck");
    await expect(more(page)).toHaveAttribute("data-selected", "false");
    await openMore(page);
    await selectPage(page, "foh");
    await columnShows(page, "nothing");

    // TAGS opens the manual, and MORE is closed behind it.
    await pickFromMore(page, "manual-open");
    await expect(page.getByTestId("manual")).toBeVisible();
    await page.getByTestId("manual-close").click();
    await columnShows(page, "nothing");

    // 15 s after the last touch.
    await openMore(page);
    await page.waitForTimeout(13_000);
    await expect(column(page)).toHaveAttribute("data-opened", "more");
    await expect(column(page)).toHaveAttribute("data-opened", "nothing", { timeout: 5000 });
  });

  test("what is away stays seen: DECK's dot on its key, PRESENTER's on MORE", async ({ page }) => {
    await openSurface(page);
    const dot = more(page).getByTestId("more-dot");
    const deck = page.getByTestId("deck-tab").getByTestId("deck-dot");
    await expect(page.getByTestId("deck-tab")).toHaveAttribute("data-offline", "false");
    await expect(dot).toHaveCount(0);
    await expect(deck).toHaveCount(0);
    try {
      await companion.down();
      await harness("/presenter/down");
      await expect(deck).toBeVisible({ timeout: 15_000 });
      await expect(dot).toBeVisible({ timeout: 15_000 });
      await expect(dot).toHaveAttribute("data-dot", "away");
      await expect(dot).toHaveCSS("background-color", "rgb(255, 59, 48)");
      await openMore(page);
      await expect(page.getByTestId("presenter-tab").getByTestId("presenter-dot")).toBeVisible();
    } finally {
      await companion.reset();
      await harness("/presenter/up");
    }
    await expect(dot).toHaveCount(0, { timeout: 15_000 });
    await expect(deck).toHaveCount(0, { timeout: 15_000 });
  });

  test("a page has only what it has: no rules, no controls, no way to ARRANGE", async ({ page }) => {
    const layout = fixtureLayout();
    layout.global = [];
    try {
      await harness("/hub/layout", { layout });
      await openSurface(page);
      await selectPage(page, "cue");
      await expect(marks(page)).toHaveCount(0);
      await openMore(page);
      await expect.poll(() => drawnBehindMore(page)).toEqual(["iem-tab", "presenter-tab", "manual-open"]);
      await expect(page.getByTestId("more-keys").locator("hr:visible")).toHaveCount(1);
      expect(await wholeKeys(page, 40)).toEqual([]);
      // The FOH page of the same layout has its rail's.
      await selectPage(page, "foh");
      await expect(mark(page, "stage")).toBeVisible();
    } finally {
      await harness("/hub/layout/reset");
    }
  });
});

test.describe("TALKBACK and TECHALERT", () => {
  test.use({ viewport: { width: 1194, height: 834 } });

  test.beforeEach(async () => {
    await harness("/hub/layout", { layout: siteLayout() });
  });

  test.afterEach(async () => {
    await live.set("band", track("TechAlert #"), "mute", true);
    await live.set("band", track("Hand4 #"), "mute", true);
    await harness("/hub/layout/reset");
  });

  test("one that is on stands in the column, after a reload too, and one touch puts it off", async ({ page }) => {
    await live.set("band", track("TechAlert #"), "mute", true);
    await openSurface(page);
    await selectPage(page, "foh");
    await expect(talkback(page)).toHaveAttribute("data-state", "off");
    expect(await drawnBehindMore(page)).toEqual([]);

    // On by its double tap behind MORE; MORE closed, it stands under LOCK.
    await openMore(page);
    await toggleDoubleTap(page, talkback(page));
    await expect(talkback(page)).toHaveAttribute("data-state", "on");
    expect(await TALKBACK_ON(live)).toBe(true);
    await more(page).click();
    await columnShows(page, "nothing");
    expect(await drawnBehindMore(page)).toEqual(["TALKBACK"]);
    // TECHALERT by a tap, from another page's hands too (Live's own state).
    await live.set("band", track("TechAlert #"), "mute", false);
    await expect.poll(() => drawnBehindMore(page)).toEqual(["TALKBACK", "alert-toggle"]);
    expect(await wholeKeys(page, 40)).toEqual([]);

    await page.reload();
    await expect(page.getByTestId("surface")).toBeVisible();
    await expect.poll(() => drawnBehindMore(page), { timeout: 10_000 }).toEqual(["TALKBACK", "alert-toggle"]);
    await columnShows(page, "nothing");

    // Off at one touch, and gone from the column.
    await ready(page.getByTestId("alert-toggle"));
    await page.getByTestId("alert-toggle").click();
    await until(() => live.get("band", track("TechAlert #"), "mute"), (muted) => muted === true, "TECHALERT off");
    await expect.poll(() => drawnBehindMore(page)).toEqual(["TALKBACK"]);
    await talkback(page).click();
    await until(() => TALKBACK_ON(live), (on) => !on, "TALKBACK off");
    await expect.poll(() => drawnBehindMore(page)).toEqual([]);
  });

  test("TALKBACK that goes off gives TECHALERT its place, not the second tap of a double tap", async ({ page }) => {
    for (const name of ["TechAlert #", "Hand4 #"]) await live.set("band", track(name), "mute", false);
    await openSurface(page);
    await selectPage(page, "foh");
    await expect.poll(() => drawnBehindMore(page)).toEqual(["TALKBACK", "alert-toggle"]);
    await ready(talkback(page));
    const at = await watchPlace(page, talkback(page), "alert-toggle");
    await page.mouse.click(at.x, at.y);
    await until(() => TALKBACK_ON(live), (on) => !on, "TALKBACK off");
    await expect.poll(() => place(page)).toEqual(ONLY_LATER);
    expect(await live.get("band", track("TechAlert #"), "mute")).toBe(false);
  });
});
