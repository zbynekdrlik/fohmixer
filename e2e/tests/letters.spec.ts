import type { Page } from "@playwright/test";
import { columnTakesTouches, openMore, openRules, wholeKeys } from "./support/column";
import { expect, test } from "./support/fixtures";
import {
  clipped,
  dispatchPointer,
  fixtureLayout,
  harness,
  openDeck,
  openSurface,
  pinPage,
  resetLayout,
  resetSectors,
  servedLayout,
  setSectors,
  until,
  type SectorsDoc,
} from "./support/live";
import { openRiver } from "./support/review";

// The tones and letters all our programs share (#352, `wstack-look`): every
// page is drawn in Inter and JetBrains Mono, nothing in the letters it had
// before. Inter is wider than those, so a name gets smaller letters where it
// needs them: on the hall's screen (22 strips of 83 px beside the column) no
// name and no key is cut, and every fader is as high as it was.

const BAND = ["Hand1 #", "Hand2 #", "Hand3 #", "Hand4 #"];
const NAMES = {
  lu: ["HAND1", "HAND2", "HAND3", "HAND4", "CLAPS", "KEYS"],
  ru: ["VOCALS", "BACKING", "BAND", "REVERB", "PA BAND"],
  ld: ["REVERB PA", "REVERB STREAM", "DRUMS", "BASS", "EGTR", "AGTR"],
  rd: ["PA", "CG", "FOH", "TALK", "MAIN"],
};
type Sector = keyof typeof NAMES;
const SECTORS = Object.keys(NAMES) as Sector[];

/** The fixture's page with a strip of its own for each of `names`. */
function hall(names: Record<Sector, string[]>): any {
  const layout = fixtureLayout();
  const foh = layout.pages.find((p: any) => p.id === "foh");
  for (const sector of SECTORS) {
    const controls = names[sector].map((label, i) => ({
      kind: "strip",
      strip_kind: "standard",
      label,
      binding: { instance: "band", anchor: { kind: "track", name: BAND[i % BAND.length] } },
    }));
    foh.rows[1].sections.push({ kind: "group", id: `hall-${sector}`, title: sector.toUpperCase(), controls });
  }
  return layout;
}

/** `names` on the page's four places, the hall's arrangement. */
async function place(names: Record<Sector, string[]>) {
  await harness("/hub/layout", { layout: hall(names) });
  const last = names.rd[names.rd.length - 1];
  await until(servedLayout, (l: any) => JSON.stringify(l).includes(JSON.stringify(last)), "the hub serving the hall's strips");
  const doc: SectorsDoc = { rev: 0, sectors: {} };
  for (const sector of SECTORS) {
    doc.sectors[sector] = [{ id: `${sector}-1`, title: sector.toUpperCase(), strips: names[sector].map((label) => ({ instance: "band", label })) }];
  }
  await setSectors(doc);
}

type Name = { text: string; strip: number; size: number; em: number; chars: number; whole: boolean };

/** Every name over a fader on the screen: its size, what the page says of its width, and whether it is whole. */
async function namesDrawn(page: Page): Promise<Name[]> {
  return page.locator('[data-testid="strip"] [data-testid="strip-label"]').evaluateAll((all) =>
    all
      .filter((label) => label.getClientRects().length > 0 && getComputedStyle(label).visibility === "visible")
      .map((label) => {
        const style = getComputedStyle(label);
        const letters = document.createRange();
        letters.selectNodeContents(label);
        return {
          text: label.textContent!,
          strip: label.closest('[data-testid="strip"]')!.getBoundingClientRect().width,
          size: Number.parseFloat(style.fontSize),
          em: Number(style.getPropertyValue("--em")),
          chars: Number(style.getPropertyValue("--n")),
          whole: label.scrollWidth <= label.clientWidth && letters.getBoundingClientRect().width <= label.getBoundingClientRect().width,
        };
      }),
  );
}

/** The words of the column's keys wider than the box that ends them with an ellipsis ([] when right). */
async function wordsWiderThanTheirBox(page: Page): Promise<string[]> {
  return page.locator(".column .btn-text:visible, .column .tab:visible").evaluateAll((all) => {
    if (all.length === 0) return ["no word drawn"];
    return all
      .filter((word) => {
        const letters = document.createRange();
        letters.selectNodeContents(word);
        return word.scrollWidth > word.clientWidth || letters.getBoundingClientRect().width > word.getBoundingClientRect().width + 0.5;
      })
      .map((word) => word.textContent!);
  });
}

/** The texts drawn in other letters than the shared ones, and the letters that did not arrive ([] when right). */
async function strangeLetters(page: Page): Promise<string[]> {
  return page.evaluate(async () => {
    const out: string[] = [];
    await Promise.all([...document.fonts].map((face) => face.load().catch(() => face)));
    for (const face of document.fonts) {
      if (face.status !== "loaded") out.push(`${face.family} ${face.weight}: ${face.status}`);
      if (!/^"?(Inter|JetBrains Mono)"?$/.test(face.family)) out.push(`${face.family} is brought`);
    }
    if (![...document.fonts].some((face) => /Inter/.test(face.family))) out.push("Inter is not brought");
    let texts = 0;
    for (const el of document.body.querySelectorAll("*")) {
      if (["SCRIPT", "STYLE", "NOSCRIPT"].includes(el.tagName)) continue;
      const own = [...el.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent!.trim());
      if (!own || el.getClientRects().length === 0) continue;
      texts += 1;
      const family = getComputedStyle(el).fontFamily;
      if (!/^("?Inter"?|"JetBrains Mono"),/.test(family)) out.push(`${el.className || el.tagName}: ${family}`);
    }
    if (texts === 0) out.push("no text on the page");
    return out;
  });
}

/** The mixer's words and values thinner than 600, the weight the least of them has: only a sentence is 400 (🎧 is a picture, the mono's 500 our own). */
async function thinWords(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const out: string[] = [];
    let texts = 0;
    for (const el of document.querySelectorAll('[data-testid="stage"] *')) {
      const own = [...el.childNodes].filter((node) => node.nodeType === Node.TEXT_NODE).map((node) => node.textContent!.trim());
      const style = getComputedStyle(el);
      if (!/[\p{L}\p{N}]/u.test(own.join("")) || el.getClientRects().length === 0 || !/^"?Inter/.test(style.fontFamily)) continue;
      texts += 1;
      if (Number(style.fontWeight) < 600) out.push(`${el.className || el.tagName} "${own.join(" ")}": ${style.fontWeight}`);
    }
    if (texts === 0) out.push("no word on the page");
    return out;
  });
}

/** A tone of the page as it is computed. */
const tone = (page: Page, name: string) => page.evaluate((n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim(), name);

test.describe("The letters and tones of every page", () => {
  test.use({ viewport: { width: 1194, height: 790 } });

  test("the login, the mixer, the detail, DECK, AbleSet's page and the manual are drawn in them", async ({ page }) => {
    await page.goto("/");
    await expect(pinPage(page)).toBeVisible();
    expect(await strangeLetters(page), "the login").toEqual([]);
    await openSurface(page);
    await expect(page.getByTestId("strip").first()).toBeVisible();
    expect(await strangeLetters(page), "the mixer").toEqual([]);
    await openRules(page);
    expect(await thinWords(page), "the mixer and its rules").toEqual([]);
    await openMore(page);
    expect(await thinWords(page), "MORE").toEqual([]);
    // The tones: the shared accent, its ground in the browser's own frame too.
    expect(await tone(page, "--accent")).toBe("#4bcfc4");
    const ground = await tone(page, "--bg");
    expect(await page.locator('meta[name="theme-color"]').getAttribute("content")).toBe(ground);
    const manifest = await (await page.request.get("/manifest.json")).json();
    expect([manifest.background_color, manifest.theme_color]).toEqual([ground, ground]);

    await dispatchPointer(page.getByTestId("detail-key").first(), [{ type: "pointerdown" }, { wait: 600 }, { type: "pointerup" }]);
    await expect(page.getByTestId("detail")).toHaveAttribute("data-guard", "false");
    expect(await strangeLetters(page), "the detail").toEqual([]);
    await page.getByTestId("detail-exit").click();
    await expect(page.getByTestId("detail")).toHaveCount(0);

    await openDeck(page);
    expect(await strangeLetters(page), "DECK").toEqual([]);
    await page.getByTestId("ableset-tab").click();
    await expect(page.getByTestId("ableset")).toBeVisible();
    expect(await strangeLetters(page), "AbleSet's page").toEqual([]);
    await openMore(page);
    await page.getByTestId("manual-open").click();
    await expect(page.getByTestId("manual").locator(".znacky")).toBeVisible();
    expect(await strangeLetters(page), "the manual").toEqual([]);
  });

  test("the recordings are drawn in them", async ({ page }) => {
    await harness("/hub/review", { on: true });
    try {
      await openRiver(page);
      expect(await strangeLetters(page)).toEqual([]);
      expect(await tone(page, "--accent")).toBe("#4bcfc4");
    } finally {
      await page.goto("about:blank");
      await harness("/hub/review", { on: false });
    }
  });
});

/** The screens, and a fader's height on each as it was in the letters before (px). */
const SCREENS = [
  { name: "the iPad on its side", width: 1194, height: 790, strip: 83.16, fader: 300, strips: 22 },
  { name: "the iPad upright", width: 834, height: 1194, strip: 64, fader: 502, strips: 20 },
  { name: "a phone", width: 390, height: 844, strip: 78.69, fader: 327, strips: 8 },
  { name: "a phone on its side", width: 844, height: 390, strip: 74.84, fader: 292, strips: 10 },
];

test.describe("The hall's strips in the shared letters", () => {
  test.beforeAll(() => place(NAMES));
  test.afterAll(async () => {
    await resetSectors();
    await resetLayout();
  });

  for (const screen of SCREENS) {
    test(`${screen.name}: every name is whole, no word of the column is cut, the faders keep their height`, async ({ page }) => {
      await page.setViewportSize({ width: screen.width, height: screen.height });
      await openSurface(page);
      await expect(page.locator('[data-testid="strip"]:visible')).toHaveCount(screen.strips);

      const names = await namesDrawn(page);
      expect(names).toHaveLength(screen.strips);
      for (const { text, strip, size, em, chars, whole } of names) {
        expect(strip, text).toBeCloseTo(screen.strip, 1);
        // 17 px as long as it fits; a longer one as large as its strip lets it.
        const fits = (strip - 14) / (em + chars * 0.03);
        expect(size, `${text}: its size`).toBeCloseTo(Math.max(6.5, Math.min(17, fits)), 1);
        // Smaller than 6.5 px nothing is written: only the longest name on
        // the narrowest strips comes to that.
        expect(whole, `${text} at ${size} px on ${strip} px`).toBe(fits >= 6.5);
        if (["HAND2", "CLAPS"].includes(text) && strip > 78) expect(size, text).toBe(17);
      }
      if (screen.strip > 78) expect(names.filter((n) => !n.whole)).toEqual([]);

      const faders = await page
        .locator('[data-testid="strip"]:visible [data-testid="fader"]')
        .evaluateAll((all) => all.map((fader) => fader.getBoundingClientRect().height));
      expect([...new Set(faders)], "the faders' height").toEqual([screen.fader]);

      if (screen.width <= 520 || screen.height <= 520) {
        await page.getByTestId("thin-burger").dispatchEvent("pointerdown");
        await columnTakesTouches(page);
      }
      // (On a phone on its side a layout's tab was 19 px high before too.)
      expect(await wholeKeys(page, screen.height > 520 ? 24 : 19), "the column").toEqual([]);
      await openRules(page);
      expect(await wholeKeys(page, 24), "the rules' buttons").toEqual([]);
      expect(await wordsWiderThanTheirBox(page), "the rules' words").toEqual([]);
      await openMore(page);
      expect(await wholeKeys(page, 24), "behind MORE").toEqual([]);
      expect(await wordsWiderThanTheirBox(page), "MORE's words").toEqual([]);
    });
  }

  test("over a parameter's fader, one strip wide, its label and its group's title are whole", async ({ page }) => {
    const layout = fixtureLayout();
    const foh = layout.pages.find((p: any) => p.id === "foh");
    const volume = { instance: "band", anchor: { kind: "track", name: "Drums #" }, path: "mixer_device volume" };
    const label = "BACKING TRACKS ALL";
    foh.rows[1].sections.push({
      kind: "group",
      id: "one-fader",
      title: "INSTRUMENTS ALL",
      controls: [{ kind: "param_fader", label, targets: [{ binding: volume, prop: "value", scale: "cc_linear" }] }],
    });
    await resetSectors();
    await harness("/hub/layout", { layout });
    await until(servedLayout, (l: any) => JSON.stringify(l).includes(JSON.stringify(label)), "the hub serving the parameter's fader");
    try {
      await page.setViewportSize({ width: 1194, height: 790 });
      await openSurface(page);
      const fader = page.locator(`[data-testid="param-fader"][data-label="${label}"]`);
      await expect(fader).toBeVisible();
      const title = page.getByTestId("group-title").filter({ hasText: "INSTRUMENTS ALL" });
      await expect(title).toBeVisible();
      const written = fader.locator(".param-fader-label");
      expect(await clipped(written), "the label").toEqual([]);
      // Too long for its strip at 10 px: it is whole because it got smaller.
      expect(await written.evaluate((el) => Number.parseFloat(getComputedStyle(el).fontSize)), "the label's size").toBeLessThan(10);
      expect(await clipped(title), "the title").toEqual([]);
    } finally {
      await place(NAMES);
    }
  });

  test("a name's width is known before it is drawn: the table is of these letters", async ({ page }) => {
    // Every letter a name can have, in names of the fixture's strips.
    const letters = {
      lu: ["ABCDEFGHIJKLM", "NOPQRSTUVWXYZ"],
      ru: ["0123456789", " .,:;!?&+-*/#()"],
      ld: ["ÁÄČĎÉÍĹĽŇ", "ÓÔŔŠŤÚÝŽ"],
      rd: ["ĚŘŮÖÜŐŰ", "ĄĆĘŁŃŚŹŻ"],
    };
    await place(letters);
    try {
      await page.setViewportSize({ width: 1194, height: 790 });
      await openSurface(page);
      const all = Object.values(letters).flat();
      await expect(page.locator('[data-testid="strip"]:visible')).toHaveCount(all.length);
      expect((await namesDrawn(page)).map((n) => n.text).sort()).toEqual([...all].sort());
      const off = await page.locator('[data-testid="strip-label"]').evaluateAll(async (labels) => {
        await document.fonts.load("700 100px Inter", "AŽ");
        // A letter by itself, large enough to be measured to a thousandth, in
        // the shapes it has at the small sizes (the widest it is drawn in).
        const probe = document.createElement("span");
        probe.style.cssText = "position:fixed;visibility:hidden;white-space:pre;font:700 1000px Inter;font-optical-sizing:none;letter-spacing:0";
        document.body.append(probe);
        const width = (letter: string) => {
          probe.textContent = letter;
          return probe.getBoundingClientRect().width / 1000;
        };
        const out = labels.map((label) => {
          const text = label.textContent!;
          const drawn = [...text].reduce((sum, letter) => sum + width(letter), 0);
          return { text, off: (Number(getComputedStyle(label).getPropertyValue("--em")) - drawn) / text.length };
        });
        probe.remove();
        return out;
      });
      // A thousandth of the size a letter, rounded up.
      for (const { text, off: each } of off) {
        expect(each, `${text}: never short`).toBeGreaterThan(-0.0005);
        expect(each, `${text}: no more than its rounding`).toBeLessThan(0.0015);
      }
    } finally {
      await place(NAMES);
    }
  });
});
