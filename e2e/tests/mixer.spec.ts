import type { Page } from "@playwright/test";
import { expect, test } from "./support/fixtures";
import {
  HARNESS,
  HUB_SOCKET,
  LiveClient,
  clipped,
  dispatchPointer,
  frames,
  harness,
  hubStatus,
  login,
  openDetail,
  openSurface,
  resetSectors,
  servedLayout,
  setSectors,
  until,
  type SectorsDoc,
} from "./support/live";
import { openRules } from "./support/column";

// A mixer that is no Live (#379), the instance `mbc`: the harness runs the
// small mixer of `crates/fohmixer-desk`, which the shared crate serves as it
// serves smixer, and the hub follows it. The page knows no difference: a
// fader that moves on either side, the loudness and STREAM LUFS, and with
// the mixer gone or without sound (#385) its strips alone say so. Its faders
// are in ARRANGE's pool, for the sectors, and nowhere else (#184, mockup v3).

const IPAD = { width: 1194, height: 834 };
const UP = 15_000;
const WHITE = "rgb(226, 226, 236)";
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

/** The heights of the column's rail rows (`page.css`: 44 px each while it has the room). */
async function railRows(page: Page): Promise<number[]> {
  const rows = await page.locator(".rail-main").evaluate((e) => getComputedStyle(e).gridTemplateRows.split(" "));
  return rows.map(parseFloat);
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
    // A new one, its strips as it starts with them.
    await harness("/mixer/stop");
    await mbcIs(false);
    await harness("/mixer/start");
    await mbcIs(true);
    await setSectors(DOC);
    await page.setViewportSize(IPAD);
    await openSurface(page);
    await expect(mbcStrips(page)).toHaveCount(2, { timeout: UP });
  });

  test.afterEach(async () => {
    try {
      await harness("/mixer/start");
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

  // The tests' mixer sends its stream at −14.3 all the time; another reading
  // is put on the hub's word for it.
  for (const [reading, number, state, colour, line] of [
    [{ tenths: -160 }, "−16.0", "off", WHITE, "target −14"],
    [{ tenths: null, problem: "no_lufs_meter" }, "", "none", null, "no LUFS meter"],
  ] as const) {
    test(`STREAM LUFS ${number || "without a reading"}: ${line}`, async ({ page }) => {
      await page.routeWebSocket(HUB_SOCKET, (ws) => {
        const server = ws.connectToServer();
        server.onMessage((message) => {
          const said = JSON.parse(String(message));
          if (said.type !== "lufs") return ws.send(message);
          const items = said.items.map((item: any) => (item.tenths === -143 ? { ...item, ...reading } : item));
          ws.send(JSON.stringify({ ...said, items }));
        });
      });
      await openSurface(page);
      const n = page.getByTestId("stream-lufs");
      await expect(page.getByTestId("stream-lufs-goal")).toHaveText(line, { timeout: UP });
      await expect(n).toHaveText(number, { timeout: UP });
      await expect(n).toHaveAttribute("data-l", state);
      if (colour) await expect(n).toHaveCSS("color", colour);
    });
  }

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

  test("a dfb that is a part of the mixer says there what it does, and its key shows it", async ({ page }) => {
    // #393. A plug-in's file at first; the mixer's word counts once it has
    // the module itself, whatever stands in a file.
    await harness("/dfb", { files: { "now-7.json": { state: "knows", takes_db: 3.2 } } });
    const word = strip(page, "Hand 2").getByTestId("dfb-key").getByTestId("dfb-word");
    await expect(word).toHaveText("−3.2", { timeout: UP });
    for (const [does, takes_db, dfb, text] of [
      ["waits", 0, true, "WAIT"],
      ["knows", 4.1, true, "−4.1"],
      ["off", 0, false, "OFF"],
      // On, and yet it says off: nothing is known of it.
      ["off", 0, true, "—"],
    ] as const) {
      await harness("/mixer/strip", { id: "strip:hand-2", to: { does, takes_db, devices: { dfb } } });
      await expect(word).toHaveText(text, { timeout: UP });
    }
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

  // #314: the hub's settings can put a Live in the mixer's place, or a mixer
  // in a Live's, while a page is open. The page knows it by the instance's
  // next state, so that word is taken out of it here.
  for (const aLive of [false, true]) {
    test(`a write it never confirmed is ${aLive ? "not sent to a Live in its place" : "sent again when it is back"}`, async ({ page }) => {
      // The page hears no ack, so its write stays open while the mixer is
      // away, and the finger stays on the fader, so its age keeps nothing back.
      const writes: string[] = [];
      let away = false;
      await page.routeWebSocket(HUB_SOCKET, (ws) => {
        const server = ws.connectToServer();
        ws.onMessage((message) => {
          if (/"type":"sets?"/.test(String(message))) writes.push(String(message));
          server.send(message);
        });
        server.onMessage((message) => {
          const said = JSON.parse(String(message));
          if (said.type === "ack") return;
          if (said.type !== "instance" || said.name !== "mbc") return ws.send(message);
          away ||= !said.online;
          const { smixer, ...live } = said;
          expect(smixer, "the hub says what it is").toBe(true);
          ws.send(JSON.stringify(aLive && away && said.online ? live : said));
        });
      });
      await openSurface(page);
      await expect.poll(() => faderValue(page, "Hand 1"), { timeout: UP }).toBeCloseTo(0.6, 3);
      const cap = (await strip(page, "Hand 1").getByTestId("fader-cap").boundingBox())!;
      const [x, y] = [cap.x + cap.width / 2, cap.y + cap.height / 2];
      await page.mouse.move(x, y);
      await page.mouse.down();
      try {
        for (let i = 1; i <= 4; i++) await page.mouse.move(x, y + 8 * i);
        await expect.poll(() => writes.length).toBeGreaterThan(0);
        await harness("/mixer/stop");
        await expect(strip(page, "Hand 1").getByTestId("strip-hint")).toHaveText(HINT, { timeout: UP });
        const before = writes.length;
        await harness("/mixer/start");
        await expect(page.getByTestId("strip-hint")).toHaveCount(0, { timeout: UP });
        await frames(page);
        if (aLive) expect(writes.slice(before), "nothing sent again").toEqual([]);
        else await expect.poll(() => writes.slice(before).join(), "the open write again").toContain("mbc");
      } finally {
        await page.mouse.up();
      }
    });
  }

  test("its faders are in ARRANGE's pool, never a tab or a VIEWS button, and the hub takes them into a layout", async ({ page }) => {
    const view = (await servedLayout()).pages.find((p: any) => p.id === "view-MBC");
    expect(view?.pool_only, "its tag group is a pool-only view").toBe(true);
    await expect(page.locator('[data-testid="tab"][data-page="view-MBC"]')).toHaveCount(0);
    await expect(page.locator('[data-testid="view"][data-page="view-MBC"]')).toHaveCount(0);
    await setSectors({ rev: 0, sectors: { lu: DOC.sectors.lu } });
    await expect(mbcStrips(page)).toHaveCount(0, { timeout: UP });
    const live = await LiveClient.open();
    try {
      const which = { instance: "mbc", label: "Hand 2" };
      const tick = await live.ask({ type: "sector_tick", id: "t1", layout: "lu-1", strip: which, on: true });
      expect(tick.type, JSON.stringify(tick)).toBe("result");
    } finally {
      live.close();
    }
    await expect(strip(page, "Hand 2")).toHaveCount(1, { timeout: UP });
    await expect(mbcStrips(page)).toHaveCount(1);
  });

  for (const size of [IPAD, { width: 844, height: 390 }]) {
    test(`the foot names the hub's Lives only and keeps its room at ${size.width} × ${size.height}`, async ({ page }) => {
      await resetSectors();
      await page.setViewportSize(size);
      await openSurface(page);
      await expect(page.locator('[data-testid="badge"][data-instance="band"]')).toHaveAttribute("data-live", "on", { timeout: UP });
      if (size.width < 1000) {
        await page.getByTestId("thin-burger").dispatchEvent("pointerdown");
        await expect(page.locator('[data-column-open="true"]')).toBeAttached();
      }
      const badges = await page.getByTestId("badge").evaluateAll((all) => all.map((b) => b.getAttribute("data-instance")));
      expect(badges).toEqual(["band", "master"]);
      const foot = (await page.getByTestId("column-foot").boundingBox())!.height;
      expect(foot, "the foot keeps its two rows").toBeLessThanOrEqual(34);
      if (size === IPAD) {
        await openRules(page);
        for (const row of await railRows(page)) expect(row, "every rail row keeps 44 px").toBe(44);
      }
    });
  }

  test("STREAM LUFS stands in the column only while a sector shows its faders, and takes no room of theirs", async ({ page }) => {
    const fx = { id: "rd-0", title: "FX", strips: [{ instance: "master", label: "Hand4 #" }] };
    await setSectors({ rev: 0, sectors: { lu: DOC.sectors.lu, rd: [fx, ...DOC.sectors.rd!] } });
    const rd = (id: string) => page.locator(`.lay-ed [data-testid="sector-tab"][data-layout="${id}"]`);
    const turnTo = (id: string, pointerId: number) =>
      rd(id).dispatchEvent("pointerdown", { pointerId, isPrimary: true, pointerType: "touch" });
    const box = page.getByTestId("stream-lufs-box");
    // RD shows its first layout.
    await expect(rd("rd-0")).toHaveAttribute("aria-pressed", "true", { timeout: UP });
    await expect(page.locator('.slot[data-sector="rd"] [data-testid="strip"][data-instance="master"]')).toHaveCount(1);
    await expect(box).toHaveCount(0);
    await openRules(page);
    const before = await railRows(page);
    const zone = page.locator('.slot[data-sector="lu"] [data-testid="strip"] .strip-zone').first();
    const travel = (await zone.boundingBox())!.height;
    // RD paged to the mixer's faders.
    await turnTo("rd-1", 1);
    await expect(mbcStrips(page)).toHaveCount(2, { timeout: UP });
    await expect(box).toBeVisible();
    await expect(box).toHaveCSS("pointer-events", "none");
    await expect(box.getByTestId("stream-lufs-cap")).toHaveText("STREAM LUFS");
    const n = box.getByTestId("stream-lufs");
    await expect(n).toHaveText("−14.3", { timeout: UP });
    await expect(n).toHaveAttribute("data-l", "in");
    await expect(n).toHaveCSS("color", "rgb(47, 199, 154)");
    await expect(n).toHaveCSS("font-size", "30px");
    await expect(box.getByTestId("stream-lufs-goal")).toHaveText("target −14");
    for (const id of ["stream-lufs-cap", "stream-lufs", "stream-lufs-goal"]) {
      expect(await clipped(box.getByTestId(id)), id).toEqual([]);
    }
    // Its room comes from the rail's rows (`page.css` lets them give up room
    // down to 24 px), never from the faders.
    await openRules(page);
    const after = await railRows(page);
    expect(after.length).toBe(before.length);
    for (const row of after) {
      expect(row, "a rail row keeps page.css's floor").toBeGreaterThanOrEqual(24);
      expect(row, "the readout never adds to a row").toBeLessThanOrEqual(before[0] + 0.01);
    }
    await expect(page.getByTestId("stage-mini")).toHaveCount(1);
    expect((await zone.boundingBox())!.height, "the faders keep their travel").toBeCloseTo(travel, 1);
    // Above the rail, over nothing of it.
    const rail = (await page.getByTestId("rail").boundingBox())!;
    const at = (await box.boundingBox())!;
    expect(at.y + at.height).toBeLessThanOrEqual(rail.y + 0.5);
    await turnTo("rd-0", 2);
    await expect(box).toHaveCount(0, { timeout: UP });
  });

  test("the page without sectors draws no STREAM LUFS", async ({ page }) => {
    await resetSectors();
    await expect(page.locator('[data-testid="page"]:not([data-sectors])')).toBeVisible({ timeout: UP });
    await expect(page.locator('[data-testid="strip"][data-instance="band"]').first()).toBeVisible({ timeout: UP });
    await expect(page.getByTestId("rail")).toBeVisible();
    await expect(page.getByTestId("stream-lufs-box")).toHaveCount(0);
  });
});
