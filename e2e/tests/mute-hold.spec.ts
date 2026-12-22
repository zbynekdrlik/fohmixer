import type { Locator, Page, WebSocketRoute } from "@playwright/test";
import { test, expect } from "./support/fixtures";
import {
  HUB_SOCKET,
  LiveClient,
  dispatchPointer,
  dispatchSnapped,
  frames,
  holdCheck,
  hostLine,
  hubEvents,
  openDetail,
  openSurface,
  pageEvents,
  ready,
  runCheck,
  selectPage,
  strip,
  track,
  until,
} from "./support/live";

// A guarded mute acts by a hold (#162, the owner's request of 2026-10-29;
// it replaced spec F12's double tap within 500 ms, which nobody knew was
// needed): a press fills the name button over 0.5 s (MUTE_HOLD_MS), the
// line under the name says what the hold will do, and at 0.5 s, the finger
// still down, it mutes or unmutes, the press's only write (#298; at the lift
// of a 1 s hold before). A lift before that shows the `hold` hint and writes
// nothing; a slide past 10 px, a hidden page and the next primary finger
// elsewhere (#124) end the press with nothing written. The channel detail's
// MUTE holds the same way. An
// unguarded mute stays one tap. The fixture's master Hand1 # (others) is in
// the TouchOSC project's `double_click_mute`, its band namesake is not.

const HAND1 = track("Hand1 #");
const HAND2 = track("Hand2 #");

let live: LiveClient;
test.beforeEach(async () => {
  live = await LiveClient.open();
  await live.set("master", HAND1, "mute", false);
});
test.afterEach(async () => {
  await live.set("master", HAND1, "mute", false);
  live.close();
});

/** The page clock (the flight recorder's `t`) now. */
function pageNow(page: Page): Promise<number> {
  return page.evaluate(() => performance.timeOrigin + performance.now());
}

/** The guarded mute's steps the page recorded since `since` (`rail` events of the button `mute`), once uploaded. */
async function muteSteps(since: number, ok: (steps: string[]) => boolean): Promise<string[]> {
  return until(
    async () =>
      pageEvents(await hubEvents())
        .filter((e: any) => e.ev === "rail" && e.button === "mute" && e.t >= since)
        .map((e: any) => e.what),
    ok,
    "the mute's steps uploaded",
    15_000,
  );
}

/** The page hidden or shown, as an iPad's lock or app switch does (deck.spec's `setHidden`). */
async function setHidden(page: Page, hidden: boolean) {
  await page.evaluate((on) => {
    const doc = document as any;
    if (on) {
      Object.defineProperty(doc, "hidden", { configurable: true, get: () => true });
      Object.defineProperty(doc, "visibilityState", { configurable: true, get: () => "hidden" });
    } else {
      delete doc.hidden;
      delete doc.visibilityState;
    }
    document.dispatchEvent(new Event("visibilitychange", { bubbles: true }));
  }, hidden);
}

/**
 * The page's socket through a route that can hold the hub's messages
 * (`connection.spec.ts`' `routeWebSocket`): while held they wait in order,
 * `release` sends them on. Registered before the page opens.
 */
async function holdableLink(page: Page) {
  let holding = false;
  const queue: { ws: WebSocketRoute; message: Parameters<WebSocketRoute["send"]>[0] }[] = [];
  await page.routeWebSocket(HUB_SOCKET, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((message) => {
      if (holding) queue.push({ ws, message });
      else ws.send(message);
    });
  });
  return {
    hold: () => {
      holding = true;
    },
    held: () => queue.map((q) => String(q.message)),
    release: () => {
      holding = false;
      for (const q of queue.splice(0)) q.ws.send(q.message);
    },
  };
}

/** Whether a hub message carries an error item for master Hand1 #'s mute (a `values`/`subbed` item: `sub`, `error`). */
function muteError(message: string): boolean {
  let parsed: unknown;
  try {
    parsed = JSON.parse(message);
  } catch {
    return false;
  }
  const items: unknown[] = [];
  const walk = (v: unknown) => {
    if (Array.isArray(v)) v.forEach(walk);
    else if (v && typeof v === "object") {
      items.push(v);
      Object.values(v).forEach(walk);
    }
  };
  walk(parsed);
  return items.some((item: any) => typeof item.sub === "string" && /^master\|.*Hand1 #.*\|mute\|(true|false)$/.test(item.sub) && !!item.error);
}

type Look = { t: number; failed: boolean; holding: string | null; binding: string | null };

/** Records every change of the mute's look on the page clock (connection.spec's `watchLook`): a flash lasts 400 ms. */
async function watchLook(mute: Locator) {
  await mute.evaluate((el) => {
    const w = window as any;
    w.muteLooks = [];
    const note = () =>
      w.muteLooks.push({
        t: performance.now(),
        failed: el.classList.contains("failed"),
        holding: el.getAttribute("data-holding"),
        binding: el.getAttribute("data-binding"),
      });
    note();
    w.muteWatch = new MutationObserver(note);
    w.muteWatch.observe(el, { attributes: true, attributeFilter: ["class", "data-holding", "data-binding"] });
  });
}

/** The looks `watchLook` recorded, its observer stopped. */
async function watchedLooks(page: Page): Promise<Look[]> {
  return page.evaluate(() => {
    const w = window as any;
    w.muteWatch.disconnect();
    return w.muteLooks;
  });
}

/** The page clock at the start of each `failed` flash. */
function flashStarts(looks: Look[]): number[] {
  return looks.filter((look, i) => look.failed && !(i > 0 && looks[i - 1].failed)).map((look) => look.t);
}

/** The guarded Hand1 # name button on the others page, ready. */
async function guardedMute(page: Page): Promise<Locator> {
  await openSurface(page);
  await selectPage(page, "others");
  const mute = strip(page, "Hand1 #", "master").getByTestId("mute");
  await ready(mute);
  await expect(mute).toHaveAttribute("data-guarded", "true");
  return mute;
}

test.describe("A guarded mute (#162)", () => {
  test("a lift before 0.5 s shows the hint and writes nothing; a hold fills over 0.5 s, says what it will do and mutes, then unmutes", async ({ page }) => {
    const mute = await guardedMute(page);
    const since = await pageNow(page);
    const line = mute.getByTestId("mute-hold");
    await expect(mute).toHaveAttribute("data-holding", "false");
    await expect(line).toHaveCount(0);

    // A tap (a lift at 200 ms): the hint in the marks line's place,
    // nothing written, the hint gone after its 1.2 s (the recorder's steps,
    // below, show no write either).
    await dispatchPointer(mute, [{ type: "pointerdown" }, { wait: 200 }, { type: "pointerup" }]);
    await expect(line).toHaveText("hold");
    await expect(mute.getByTestId("strip-marks")).toBeHidden();
    await expect(mute).toHaveAttribute("data-holding", "false");
    await expect(line).toHaveCount(0);
    await expect(mute.getByTestId("strip-marks")).toBeAttached();
    expect(await live.get("master", HAND1, "mute")).toBe(false);

    // A hold: filling with its line (read in the page's timer order), then
    // muted with the finger down.
    const on = await dispatchSnapped(mute, [{ type: "pointerdown" }, { wait: 250 }, { snap: true }]);
    expect(on.snaps[0]).toMatchObject({ holding: "true", sub: "hold… mute" });
    expect(await mute.locator(".hold").evaluate((el) => getComputedStyle(el).getPropertyValue("--hold-ms"))).toBe("500ms");
    await until(() => live.get("master", HAND1, "mute"), (v) => v === true, "muted with the finger down");
    await dispatchPointer(mute, [{ type: "pointerup" }]);
    await expect(mute).toHaveAttribute("data-muted", "true");
    await expect(mute).toHaveAttribute("data-holding", "false");
    await expect(line).toHaveCount(0);
    // The band's track of the same name is another instance's (spec F2, X4).
    expect(await live.get("band", HAND1, "mute")).toBe(false);

    // The same hold unmutes.
    const off = await dispatchSnapped(mute, [{ type: "pointerdown" }, { wait: 250 }, { snap: true }]);
    expect(off.snaps[0]).toMatchObject({ holding: "true", sub: "hold… unmute" });
    await until(() => live.get("master", HAND1, "mute"), (v) => v === false, "unmuted with the finger down");
    await dispatchPointer(mute, [{ type: "pointerup" }]);
    await expect(mute).toHaveAttribute("data-muted", "false");

    // The flight recorder: the tap's hint, then each hold's press and act.
    expect(await muteSteps(since, (s) => s.filter((w) => w === "hold").length >= 2)).toEqual([
      "press",
      "hint",
      "press",
      "hold",
      "press",
      "hold",
    ]);
  });

  test("a slide, a hidden page or the next primary finger elsewhere ends a press before its hold's end with nothing written", async ({ page }) => {
    const mute = await guardedMute(page);
    const since = await pageNow(page);
    // Another control: the same strip's fader.
    const other = strip(page, "Hand1 #", "master").getByTestId("fader");
    await ready(other);

    // A slide past 10 px: nothing, no hint, also past the hold's time.
    await dispatchPointer(mute, [
      { type: "pointerdown" },
      { type: "pointermove", dx: 0, dy: 0 },
      { wait: 200 },
      { type: "pointermove", dx: 0, dy: -11 },
      { wait: 600 },
      { type: "pointerup", dy: -11 },
    ]);
    await expect(mute).toHaveAttribute("data-holding", "false");
    await expect(mute.getByTestId("mute-hold")).toHaveCount(0);
    // A hidden page, then a press whose end never came (#124's state) ended
    // by the next primary finger on another control: the down and its end
    // in one go in the page, well inside the 0.5 s.
    await mute.evaluate(async (el) => {
      const down = () =>
        el.dispatchEvent(new PointerEvent("pointerdown", { pointerId: 21, pointerType: "touch", isPrimary: true, bubbles: true, cancelable: true }));
      down();
      await new Promise((done) => setTimeout(done, 200));
      const doc = document as any;
      Object.defineProperty(doc, "hidden", { configurable: true, get: () => true });
      document.dispatchEvent(new Event("visibilitychange", { bubbles: true }));
      delete doc.hidden;
      document.dispatchEvent(new Event("visibilitychange", { bubbles: true }));
      await new Promise((done) => setTimeout(done, 700));
    });
    await expect(mute).toHaveAttribute("data-holding", "false");
    await dispatchPointer(mute, [{ type: "pointerup" }]);
    await other.locator(".fader-cap").evaluate(
      async (cap, button) => {
        const send = (el: Element, type: string, pointerId: number) => {
          const box = el.getBoundingClientRect();
          el.dispatchEvent(
            new PointerEvent(type, {
              pointerId,
              pointerType: "touch",
              isPrimary: true,
              clientX: box.x + box.width / 2,
              clientY: box.y + box.height / 2,
              bubbles: true,
              cancelable: true,
            }),
          );
        };
        send(button as Element, "pointerdown", 21);
        await new Promise((done) => setTimeout(done, 200));
        send(cap, "pointerdown", 22);
        send(cap, "pointerup", 22);
        await new Promise((done) => setTimeout(done, 700));
      },
      await mute.elementHandle(),
    );
    await expect(mute).toHaveAttribute("data-holding", "false");

    expect(await muteSteps(since, (s) => s.filter((w) => w === "lost").length >= 2)).toEqual(["press", "slid", "press", "lost", "press", "lost"]);
    expect(await live.get("master", HAND1, "mute"), "nothing written").toBe(false);
  });

  test("the channel detail's MUTE holds the same way, its line in the label's place", async ({ page }) => {
    await openSurface(page);
    await selectPage(page, "others");
    const detail = await openDetail(page, "Hand1 #", "master");
    const mute = detail.getByTestId("mute");
    await ready(mute);
    await expect(mute).toHaveAttribute("data-guarded", "true");
    const since = await pageNow(page);
    const label = mute.getByTestId("strip-label");
    await expect(label).toBeVisible();
    // A tap: the hint in the label's place, nothing written.
    await dispatchPointer(mute, [{ type: "pointerdown" }, { wait: 100 }, { type: "pointerup" }]);
    await expect(mute.getByTestId("mute-hold")).toHaveText("hold");
    await expect(label).toBeHidden();
    await expect(mute.getByTestId("mute-hold")).toHaveCount(0);
    await expect(label).toBeVisible();
    // A hold mutes with the finger down.
    const held = await dispatchSnapped(mute, [{ type: "pointerdown" }, { wait: 250 }, { snap: true }]);
    expect(held.snaps[0]).toMatchObject({ holding: "true", sub: "hold… mute" });
    await until(() => live.get("master", HAND1, "mute"), (v) => v === true, "muted with the finger down");
    await dispatchPointer(mute, [{ type: "pointerup" }]);
    await expect(mute).toHaveAttribute("data-muted", "true");
    expect(await muteSteps(since, (s) => s.includes("hold"))).toEqual(["press", "hint", "press", "hold"]);
  });

  test("a cancel or a lost capture ends a press with nothing written; a second finger is no press, and the first goes on", async ({ page }) => {
    const mute = await guardedMute(page);
    const since = await pageNow(page);
    const line = mute.getByTestId("mute-hold");

    // A cancel before the hold's end: nothing written, no hint.
    await dispatchPointer(mute, [{ type: "pointerdown" }, { wait: 200 }, { type: "pointercancel" }, { wait: 600 }]);
    await expect(mute).toHaveAttribute("data-holding", "false");
    await expect(line).toHaveCount(0);
    // A lost capture, then the same pointer's lift: nothing.
    await dispatchPointer(mute, [{ type: "pointerdown" }, { wait: 200 }, { type: "lostpointercapture" }, { wait: 600 }, { type: "pointerup" }]);
    await expect(mute).toHaveAttribute("data-holding", "false");
    await expect(line).toHaveCount(0);
    expect(await live.get("master", HAND1, "mute"), "nothing written").toBe(false);

    // A first finger holds; a second (not primary) presses, lifts and
    // cancels on the same button: no press, and the first one's hold goes on
    // and mutes (all in one go in the page, inside the 0.5 s).
    await mute.evaluate(async (el) => {
      const send = (type: string, pointerId: number, isPrimary: boolean) =>
        el.dispatchEvent(new PointerEvent(type, { pointerId, pointerType: "touch", isPrimary, bubbles: true, cancelable: true }));
      send("pointerdown", 21, true);
      for (const [id, end] of [
        [22, "pointerup"],
        [23, "pointercancel"],
      ] as [number, string][]) {
        await new Promise((done) => setTimeout(done, 50));
        send("pointerdown", id, false);
        await new Promise((done) => setTimeout(done, 50));
        send(end, id, false);
      }
    });
    await until(() => live.get("master", HAND1, "mute"), (v) => v === true, "muted by the first finger, still down");
    await dispatchPointer(mute, [{ type: "pointerup" }], 21);

    expect(await muteSteps(since, (s) => s.includes("hold"))).toEqual(["press", "cancel", "press", "cancel", "press", "hold"]);
  });

  test("a press whose track loses its value before its hold's end is refused there with a flash; a down on a mute not ready is no press", async ({ page }) => {
    // The track renamed in Live under a held finger: the hub turns the
    // binding unresolved, so at the hold's end it could not write.
    // The hub's answer is held until the down went, then let through at
    // once, and the press's check comes after it (held below).
    const link = await holdableLink(page);
    const mute = await guardedMute(page);
    const since = await pageNow(page);
    const line = mute.getByTestId("mute-hold");
    try {
      link.hold();
      expect(await hostLine("master", 'rename "Hand1 #" "Hand1 X"')).toBe("RENAMED 1");
      await until(
        async () => link.held().some(muteError),
        (yes) => yes,
        "the hub's error for the renamed track's mute, held",
        5_000,
      );
      await watchLook(mute);
      // The press's one check (520 ms after its down) waits for the error
      // too, so a slow runner's round trip cannot let it come first.
      await page.evaluate(() => {
        const w = window as any;
        w.realTimeout = window.setTimeout;
        w.setTimeout = (run: () => void, ms?: number, ...args: unknown[]) => {
          if (ms !== 520) return w.realTimeout.call(window, run, ms, ...args);
          w.heldCheck = { run, due: performance.now() + ms };
          return 0;
        };
      });
      const press = await dispatchSnapped(mute, [{ type: "pointerdown" }]);
      link.release();
      await expect(mute).toHaveAttribute("data-binding", "unresolved");
      await page.evaluate(() => {
        const w = window as any;
        w.setTimeout = w.realTimeout;
        w.setTimeout(w.heldCheck.run, Math.max(0, w.heldCheck.due - performance.now()));
      });
      await page.waitForTimeout(1500);
      const looks = await watchedLooks(page);
      const flashes = flashStarts(looks).map((t) => t - press.start);
      expect(flashes, "one refusal flash, at the hold's end").toHaveLength(1);
      expect(flashes[0]).toBeGreaterThanOrEqual(500);
      // Its lift does nothing.
      await dispatchPointer(mute, [{ type: "pointerup" }]);
      await expect(line).toHaveCount(0);
      // A down on the mute while it is not ready (unresolved): no press,
      // no fill, no line, and its lift writes nothing.
      await dispatchPointer(mute, [{ type: "pointerdown" }, { wait: 300 }]);
      await expect(mute).toHaveAttribute("data-holding", "false");
      await dispatchPointer(mute, [{ wait: 1000 }, { type: "pointerup" }]);
      await expect(line).toHaveCount(0);
    } finally {
      link.release();
      await hostLine("master", 'rename "Hand1 X" "Hand1 #"');
    }
    await ready(mute);
    expect(await live.get("master", HAND1, "mute"), "nothing written").toBe(false);
    // A tap once ready again: its hint, so the steps before it are all
    // that was recorded.
    await dispatchPointer(mute, [{ type: "pointerdown" }, { wait: 100 }, { type: "pointerup" }]);
    await expect(line).toHaveText("hold");
    expect(await muteSteps(since, (s) => s.includes("hint"))).toEqual(["press", "refused", "press", "hint"]);
  });

  test("a press whose finger is gone with no pointer event of its end writes nothing; a finger still there holds on (#298)", async ({ page }) => {
    const mute = await guardedMute(page);
    const since = await pageNow(page);
    // A `touch` event as the browsers send one: `touches` the fingers left.
    await page.evaluate(() => {
      const w = window as any;
      w.pointer = (el: Element, type: string, pointerId: number, isPrimary: boolean) =>
        el.dispatchEvent(new PointerEvent(type, { pointerId, pointerType: "touch", isPrimary, bubbles: true, cancelable: true }));
      w.sign = (el: Element, type: string, left?: number) => {
        const e = new Event(type, { bubbles: true, cancelable: true });
        if (left !== undefined) Object.defineProperty(e, "touches", { value: Array.from({ length: left }, (_, identifier) => ({ identifier })) });
        el.dispatchEvent(e);
      };
      w.pause = (ms: number) => new Promise((done) => setTimeout(done, ms));
    });
    // The finger is gone: a touch cancelled, the last touch ended, or a
    // pinch's start though the page saw no second finger (the iPad's record
    // of 2026-10-15: 34 ms after the down, and no end).
    await mute.evaluate(async (el) => {
      const w = window as any;
      for (const [type, left] of [["touchcancel", 0], ["touchend", 0], ["gesturestart", undefined]]) {
        w.pointer(el, "pointerdown", 21, true);
        await w.pause(34);
        w.sign(el, type, left);
        await w.pause(700);
      }
    });
    await expect(mute).toHaveAttribute("data-holding", "false");
    await expect(mute.getByTestId("mute-hold")).toHaveCount(0);
    expect(await muteSteps(since, (s) => s.length >= 6)).toEqual(["press", "lost", "press", "lost", "press", "lost"]);
    expect(await live.get("master", HAND1, "mute"), "nothing written").toBe(false);

    // A lift stays a lift whichever of its two events comes first.
    const lifts = await pageNow(page);
    await mute.evaluate(async (el) => {
      const w = window as any;
      for (const touchFirst of [true, false]) {
        w.pointer(el, "pointerdown", 21, true);
        await w.pause(100);
        if (touchFirst) w.sign(el, "touchend", 0);
        w.pointer(el, "pointerup", 21, true);
        if (!touchFirst) w.sign(el, "touchend", 0);
        await w.pause(700);
      }
    });
    expect(await muteSteps(lifts, (s) => s.length >= 4)).toEqual(["press", "hint", "press", "hint"]);
    expect(await live.get("master", HAND1, "mute"), "nothing written").toBe(false);

    // The finger is still there: another one's touch ended, and a real
    // second finger, seen before the pinch's start or right after it.
    const other = await strip(page, "Hand1 #", "master").getByTestId("strip-col").elementHandle();
    for (const [i, how] of (["touch left", "second before", "second after"] as const).entries()) {
      const held = await pageNow(page);
      await mute.evaluate(
        (el, [place, step]) => {
          const w = window as any;
          const second = () => w.pointer(place, "pointerdown", 22, false);
          w.pointer(el, "pointerdown", 21, true);
          if (step === "touch left") return w.sign(el, "touchend", 1);
          if (step === "second before") second();
          w.sign(el, "gesturestart");
          if (step === "second after") second();
        },
        [other, how] as const,
      );
      await until(() => live.get("master", HAND1, "mute"), (v) => v === (i % 2 === 0), `the hold acts (${how})`);
      await dispatchPointer(mute, [{ type: "pointerup" }]);
      await expect(mute).toHaveAttribute("data-muted", String(i % 2 === 0));
      expect(await muteSteps(held, (s) => s.includes("hold")), how).toEqual(["press", "hold"]);
    }
  });

  test("a page that stands still across the hold goes by when the finger really lifted, slid or was cancelled (#298)", async ({ page }) => {
    const mute = await guardedMute(page);
    // One press: `at` ms after its down its next event happens (its own
    // `timeStamp`) while the page is blocked, and the page only gets to it
    // 900 ms after the down, behind the check that fell due meanwhile.
    const stalled = (type: string, at: number, dy = 0) =>
      mute.evaluate(
        async (el, [name, when, up]) => {
          const box = el.getBoundingClientRect();
          const event = (what: string, off = 0) =>
            new PointerEvent(what, {
              pointerId: 21,
              pointerType: "touch",
              isPrimary: true,
              clientX: box.x + box.width / 2,
              clientY: box.y + box.height / 2 - off,
              bubbles: true,
              cancelable: true,
            });
          const block = (until: number) => {
            while (performance.now() < until);
          };
          const start = performance.now();
          el.dispatchEvent(event("pointerdown"));
          el.dispatchEvent(event("pointermove"));
          await new Promise((done) => setTimeout(done, 50));
          block(start + when);
          const late = event(name, up);
          block(start + 900);
          await new Promise<void>((done) =>
            setTimeout(() => {
              el.dispatchEvent(late);
              done();
            }, 0),
          );
        },
        [type, at, dy] as const,
      );
    const since = await pageNow(page);
    // Lifted 250 ms after the down: a tap, however late it is handled.
    await stalled("pointerup", 250);
    await expect(mute.getByTestId("mute-hold")).toHaveText("hold");
    await stalled("pointercancel", 250);
    await stalled("pointermove", 250, 30);
    await page.waitForTimeout(300);
    expect(await muteSteps(since, (s) => s.length >= 6)).toEqual(["press", "hint", "press", "cancel", "press", "slid"]);
    expect(await live.get("master", HAND1, "mute"), "nothing written").toBe(false);
    // Lifted after the hold's end: the hold, once.
    const held = await pageNow(page);
    await stalled("pointerup", 700);
    await until(() => live.get("master", HAND1, "mute"), (v) => v === true, "muted by a real hold");
    await page.waitForTimeout(300);
    expect(await muteSteps(held, (s) => s.includes("hold"))).toEqual(["press", "hold"]);
    expect(await live.get("master", HAND1, "mute")).toBe(true);
  });

  test("a mute another tablet makes during the hold is kept: the hold does what it said at its down (#298)", async ({ page }) => {
    const mute = await guardedMute(page);
    const since = await pageNow(page);
    for (const muted of [true, false]) {
      await holdCheck(page, 520);
      await dispatchPointer(mute, [{ type: "pointerdown" }]);
      await live.set("master", HAND1, "mute", muted);
      await expect(mute).toHaveAttribute("data-muted", String(muted));
      // The words stay those of the down.
      await expect(mute).toHaveAttribute("data-holding", "true");
      await expect(mute.getByTestId("mute-hold")).toHaveText(muted ? "hold… mute" : "hold… unmute");
      await watchLook(mute);
      await runCheck(page);
      await expect(mute).toHaveAttribute("data-holding", "false");
      expect(flashStarts(await watchedLooks(page)), "no flash").toEqual([]);
      await dispatchPointer(mute, [{ type: "pointerup" }]);
      expect(await live.get("master", HAND1, "mute"), "never the opposite").toBe(muted);
    }
    expect(await muteSteps(since, (s) => s.length >= 4)).toEqual(["press", "already", "press", "already"]);
  });

  test("an unguarded mute stays one tap on its down", async ({ page }) => {
    await live.set("band", HAND2, "mute", false);
    try {
      await openSurface(page);
      const mute = strip(page, "Hand2 #").getByTestId("mute");
      await ready(mute);
      await expect(mute).toHaveAttribute("data-guarded", "false");
      await expect(mute.locator(".hold")).toHaveCount(0);
      // The down writes, before any lift.
      await dispatchPointer(mute, [{ type: "pointerdown" }]);
      await until(() => live.get("band", HAND2, "mute"), (v) => v === true, "muted on the down");
      await dispatchPointer(mute, [{ type: "pointerup" }]);
      expect(await mute.getAttribute("data-holding"), "no hold state").toBeNull();
      await expect(mute.getByTestId("mute-hold")).toHaveCount(0);
    } finally {
      await live.set("band", HAND2, "mute", false);
    }
  });
});

/** The values the hub wrote to the mute `key` since `since` (its `set` records), once there are `n`. */
async function muteWrites(key: string, since: number, n: number): Promise<boolean[]> {
  const sets = await until(
    async () => (await hubEvents()).filter((r: any) => r.ev === "set" && r.ts >= since && r.key === key),
    (records: any[]) => records.length >= n,
    `${n} writes of the mute recorded`,
  );
  return sets.map((r: any) => r.value);
}

test.describe("A guarded mute acts when its hold ends (#298)", () => {
  test("a hold writes once at 0.5 s with the finger still down; holding on, a slide and the lift write nothing, and no opposite fill shows", async ({ page }) => {
    const mute = await guardedMute(page);
    const key = JSON.parse((await mute.getAttribute("data-keys"))!)[0] as string;
    const since = Date.now();
    const steps = await pageNow(page);
    for (const to of [true, false]) {
      const word = to ? "mute" : "unmute";
      // Every look of the whole press, the hold's line included.
      await mute.evaluate((el) => {
        const w = window as any;
        w.pressLooks = [];
        const note = () => {
          const look = `${el.getAttribute("data-holding")} ${el.querySelector(".mute-hold")?.textContent ?? "-"}`;
          if (w.pressLooks.at(-1) !== look) w.pressLooks.push(look);
        };
        note();
        w.pressWatch = new MutationObserver(note);
        w.pressWatch.observe(el, { attributes: true, childList: true, characterData: true, subtree: true });
      });
      const held = await dispatchSnapped(mute, [{ type: "pointerdown" }, { wait: 250 }, { snap: true }, { wait: 550 }, { snap: true }]);
      expect(held.snaps[0]).toMatchObject({ holding: "true", sub: `hold… ${word}` });
      expect(held.snaps[1], "the fill is gone after the write").toMatchObject({ holding: "false", sub: "", failed: false });
      // The finger is still down: Live has the mute and the button shows it.
      await until(() => live.get("master", HAND1, "mute"), (v) => v === to, `${word}d with the finger down`);
      await expect(mute).toHaveAttribute("data-muted", String(to));
      // The rest of the press: held on, slid away, lifted.
      await dispatchPointer(mute, [
        { wait: 700 },
        { type: "pointermove" },
        { type: "pointermove", dy: -60 },
        { wait: 50 },
        { type: "pointerup", dy: -60 },
        { type: "lostpointercapture", dy: -60 },
        { wait: 300 },
      ]);
      await expect(mute).toHaveAttribute("data-muted", String(to));
      const looks = await page.evaluate(() => {
        const w = window as any;
        w.pressWatch.disconnect();
        return w.pressLooks;
      });
      expect(looks.filter((l: string) => l !== "true -"), "one fill, its own word").toEqual(["false -", `true hold… ${word}`, "false -"]);
    }
    expect(await muteWrites(key, since, 2), "one write a press").toEqual([true, false]);
    expect(await muteSteps(steps, (s) => s.filter((w) => w === "hold").length >= 2)).toEqual(["press", "hold", "press", "hold"]);
  });

  test("a press ended after its write writes nothing more, and one ended before 0.5 s writes nothing", async ({ page }) => {
    const mute = await guardedMute(page);
    const key = JSON.parse((await mute.getAttribute("data-keys"))!)[0] as string;
    const cap = strip(page, "Hand1 #", "master").getByTestId("fader").locator(".fader-cap");
    const since = Date.now();
    const steps = await pageNow(page);
    /** The ways a press ends without its own lift, and the step each records before the hold. */
    const ends: [string, () => Promise<unknown>][] = [
      ["cancel", () => dispatchPointer(mute, [{ type: "pointercancel" }])],
      ["cancel", () => dispatchPointer(mute, [{ type: "lostpointercapture" }])],
      [
        "lost",
        async () => {
          await setHidden(page, true);
          await setHidden(page, false);
        },
      ],
      ["lost", () => dispatchPointer(cap, [{ type: "pointerdown" }, { wait: 50 }, { type: "pointerup" }], 22)],
    ];
    // Before the hold: down and end in one go, then past the hold's time.
    // The slide and the lost pointers are the page's own events, so no
    // round trip of the runner can outlast the 0.5 s.
    await dispatchPointer(mute, [{ type: "pointerdown" }, { wait: 100 }, { type: "pointercancel" }, { wait: 600 }]);
    await dispatchPointer(mute, [{ type: "pointerdown" }, { wait: 100 }, { type: "lostpointercapture" }, { wait: 600 }]);
    await dispatchPointer(mute, [{ type: "pointerdown" }, { type: "pointermove" }, { wait: 100 }, { type: "pointermove", dy: -11 }, { wait: 600 }]);
    await dispatchPointer(mute, [{ type: "pointerdown" }, { wait: 100 }, { type: "pointerup" }, { wait: 600 }]);
    expect(await live.get("master", HAND1, "mute"), "nothing written").toBe(false);
    // After the write: each end adds nothing.
    let muted = false;
    for (const [, end] of ends) {
      muted = !muted;
      await dispatchPointer(mute, [{ type: "pointerdown" }, { wait: 700 }]);
      await until(() => live.get("master", HAND1, "mute"), (v) => v === muted, "written with the finger down");
      await end();
      await dispatchPointer(mute, [{ wait: 600 }, { type: "pointerup" }]);
      await expect(mute).toHaveAttribute("data-muted", String(muted));
    }
    expect(await muteWrites(key, since, ends.length)).toEqual([true, false, true, false]);
    expect(await muteSteps(steps, (s) => s.filter((w) => w === "hold").length >= ends.length)).toEqual([
      ...["press", "cancel", "press", "cancel", "press", "slid", "press", "hint"],
      ...ends.flatMap(() => ["press", "hold"]),
    ]);
  });

  test("a lift past 0.5 s that no check has seen (a page that stood still) writes once", async ({ page }) => {
    const mute = await guardedMute(page);
    const key = JSON.parse((await mute.getAttribute("data-keys"))!)[0] as string;
    const since = Date.now();
    await mute.evaluate((el) => {
      const send = (type: string) =>
        el.dispatchEvent(new PointerEvent(type, { pointerId: 21, pointerType: "touch", isPrimary: true, bubbles: true, cancelable: true }));
      send("pointerdown");
      const start = performance.now();
      while (performance.now() - start < 600);
      send("pointerup");
    });
    await until(() => live.get("master", HAND1, "mute"), (v) => v === true, "muted at the late lift");
    // The check's own time is long over: a press after it unmutes, and
    // these two are all the writes.
    await dispatchPointer(mute, [{ wait: 300 }, { type: "pointerdown" }, { wait: 700 }, { type: "pointerup" }]);
    await until(() => live.get("master", HAND1, "mute"), (v) => v === false, "unmuted");
    expect(await muteWrites(key, since, 2)).toEqual([true, false]);
  });
});

test.describe("The detail's MUTE hold line (#162)", () => {
  /** A guarded mute's hold lines (behave::mute: hold_text, HOLD_HINT). */
  const HOLD_LINES = ["hold… mute", "hold… unmute", "hold"];
  /** A linked mute's chain counts (#127; the widest a mixed two-digit total). */
  const LINKS = [null, "3", "1/3", "10/12"];

  test("each hold line is whole inside the MUTE and clear of a link's chain, on the tablet and both phones", async ({ page }) => {
    await openSurface(page);
    await selectPage(page, "others");
    const detail = await openDetail(page, "Hand1 #", "master");
    const mute = detail.getByTestId("mute");
    await ready(mute);
    for (const [width, height] of [
      [1194, 834],
      [844, 390],
      [390, 844],
    ]) {
      await page.setViewportSize({ width, height });
      await frames(page);
      // A copy of the real MUTE beside it (the same classes, attributes
      // and column), given each line and each chain as MuteView and
      // LinkMark draw them; the component's own element is left alone.
      const problems = await mute.evaluate(
        async (el, { lines, links }) => {
          await document.fonts.ready;
          const out: string[] = [];
          const copy = el.cloneNode(true) as HTMLElement;
          copy.removeAttribute("data-testid");
          copy.querySelectorAll(".mute-hold, .link-mark").forEach((n) => n.remove());
          el.parentElement!.insertBefore(copy, el);
          try {
            for (const link of links) {
              for (const text of lines) {
                copy.querySelectorAll(".mute-hold, .link-mark").forEach((n) => n.remove());
                const fill = copy.querySelector(".hold");
                let chain: HTMLElement | null = null;
                if (link) {
                  chain = document.createElement("span");
                  chain.className = "link-mark";
                  chain.dataset.state = "mixed";
                  chain.innerHTML = `<span class="link-n">${link}</span>`;
                  copy.insertBefore(chain, fill);
                }
                const said = document.createElement("span");
                said.className = "mute-hold";
                said.textContent = text;
                copy.insertBefore(said, fill);
                copy.setAttribute("data-says", "true");
                const name = `${text} beside ${link ?? "no chain"}`;
                const box = copy.getBoundingClientRect();
                const range = document.createRange();
                range.selectNodeContents(said);
                const t = range.getBoundingClientRect();
                const inside = (r: DOMRect) =>
                  r.left >= box.left - 0.5 && r.right <= box.right + 0.5 && r.top >= box.top - 0.5 && r.bottom <= box.bottom + 0.5;
                if (getComputedStyle(said).display === "none" || t.width === 0) out.push(`${name}: not drawn`);
                if (said.scrollWidth > said.clientWidth) out.push(`${name}: cut (${said.scrollWidth} > ${said.clientWidth})`);
                if (!inside(t)) out.push(`${name}: text outside the MUTE`);
                if (getComputedStyle(copy.querySelector(".strip-label")!).display !== "none") out.push(`${name}: the label still shows`);
                if (chain) {
                  const c = chain.getBoundingClientRect();
                  if (!inside(c)) out.push(`${name}: the chain outside the MUTE`);
                  if (t.left < c.right && t.right > c.left && t.top < c.bottom && t.bottom > c.top) out.push(`${name}: over the chain`);
                }
              }
            }
          } finally {
            copy.remove();
          }
          return out;
        },
        { lines: HOLD_LINES, links: LINKS },
      );
      expect(problems, `${width}x${height}`).toEqual([]);
    }
  });
});
