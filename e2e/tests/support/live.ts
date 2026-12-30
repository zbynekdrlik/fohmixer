import { readFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { expect, type BrowserContext, type Locator, type Page, type WebSocketRoute } from "@playwright/test";

// The E2E world: the hub (E2E_BASE_URL) with two SimLive hosts (band, master)
// started by e2e/harness/harness.py, whose control API (E2E_HARNESS_URL) can
// stall, rename, restart a host, restart the hub and swap the layout. The
// engineer PIN comes from the job (E2E_PIN, masked). The layout is the import
// tool's synthetic fixture (tools/import-tosc/fixtures/expected-layout.json).

export const BASE = process.env.E2E_BASE_URL || "http://127.0.0.1:8480";
export const HARNESS = process.env.E2E_HARNESS_URL || "http://127.0.0.1:39190";
// The pages' way to the hub (#43): the harness's impair proxy, which a test can
// stall, drop and block (`impair`). The test's own `LiveClient` and API calls
// use BASE, the hub itself, so they never lose their link.
export const PIN = process.env.E2E_PIN || "";
// The MBC hub (#184): a second hub on the MBC set (SimLive `mbc`), whose
// instance link the harness's FOH hub dials; the same engineer PIN. Another
// host than BASE's: cookies have no port, so under one name the two hubs'
// pages would take each other's login (the real ones are two PCs).
export const MBC_BASE = process.env.E2E_MBC_URL || "http://localhost:8490";
// The Tuner markers of the MBC set (`sim/fixtures/mbc-site.json`, one per
// strip): the FOH hub finds them through its link, so its `markers.found`
// counts them beside a test's own band and master Tuners.
export const MBC_MARKERS = 12;
// The FOH hub's own Lives (#184: `mbc` is linked, served by the MBC hub).
export const FOH_LIVES = ["band", "master"];

/** The LOM target of a track by name (the layout's binding form). */
export const track = (name: string) => `live_set tracks[name=${name}]`;
/** The LOM target of a return track by name. */
export const ret = (name: string) => `live_set return_tracks[name=${name}]`;
export const volume = (target: string) => `${target} mixer_device volume`;
export const panning = (target: string) => `${target} mixer_device panning`;

/**
 * The page hidden (another app, a locked iPad) or shown again, with the
 * `visibilitychange` a browser fires: it bubbles to the window.
 */
export async function setHidden(page: Page, hidden: boolean) {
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

/** Calls the harness's control API. */
export async function harness(path: string, body: object = {}): Promise<any> {
  const response = await fetch(`${HARNESS}${path}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const answer = await response.json();
  if (!response.ok) throw new Error(`harness ${path}: ${response.status} ${JSON.stringify(answer)}`);
  return answer;
}

/**
 * The impair proxy between the pages and the hub (#43, `e2e/harness/impair.py`):
 * `stall` holds both directions for `ms`, `drop` resets every connection,
 * `block` holds new connections until it is lifted, `rate` lets the pages'
 * bytes to the hub through at most `bytesPerS` a second (a slow link; 0 lifts it).
 */
export const impair = {
  stall: (ms: number) => harness("/link/stall", { ms }),
  drop: () => harness("/link/drop"),
  block: (on: boolean) => harness("/link/block", { on }),
  rate: (bytesPerS: number) => harness("/link/rate", { bytes_per_s: bytesPerS }),
  /** The hub's bytes to the pages at most this fast (#71 PR J; 0 lifts it). */
  downRate: (bytesPerS: number) => harness("/link/down_rate", { bytes_per_s: bytesPerS }),
};

/** The fake Companion's state (#52): `connections`, `devices`, `presses`, `down`, `failing`. */
async function companionState(): Promise<any> {
  const response = await fetch(`${HARNESS}/companion`);
  if (!response.ok) throw new Error(`harness /companion: ${response.status}`);
  return response.json();
}

/**
 * The harness's fake Companion (#52, `e2e/harness/fake_companion.py`): its
 * presses as it got them (`key`, `pressed`, `at` epoch ms), and its faults:
 * `down` (every connection closed, new ones closed at once), `up`, `fail`
 * (presses answered ERROR), `clear` (the presses forgotten). `reset` puts it
 * all back (up, not failing, nothing recorded or held, and the hub's
 * `[companion]` if a test took it away) and resolves once the hub's Stream
 * Deck is registered at the fake again: the hub reconnects with a backoff of
 * at most 2 s.
 */
export const companion = {
  state: companionState,
  down: () => harness("/companion/down"),
  up: () => harness("/companion/up"),
  fail: (on: boolean) => harness("/companion/fail", { on }),
  clear: () => harness("/companion/clear"),
  reset: async () => {
    await harness("/companion/reset");
    await until(
      async () => (await companionState()).devices.length,
      (n) => n >= 1,
      "the hub's Stream Deck registered at the fake Companion again",
      10_000,
    );
  },
};

/**
 * The harness's fake AbleSet (#90 B3b, `e2e/harness/fake_ableset.py`), the
 * hub's `[ableset]` upstream: `state()` (`port`, `down`, `sockets`, `presses`,
 * `hits`: each request it got, `link` true for the hub's own read of its index
 * every 5 s), `down` (AbleSet stopped: a connect is refused), `up`, `clear`
 * (the hits forgotten).
 */
export const fakeAbleSet = {
  state: async (): Promise<any> => {
    const response = await fetch(`${HARNESS}/ableset`);
    if (!response.ok) throw new Error(`harness /ableset: ${response.status}`);
    return response.json();
  },
  down: () => harness("/ableset/down"),
  up: () => harness("/ableset/up"),
  clear: () => harness("/ableset/clear"),
};

/**
 * The harness's fake iemmixer (#166, `e2e/harness/fake_iem.py`), its own
 * origin over HTTPS: `state()` (`port`, `loads`: its page's own requests,
 * `hits`), `clear` (the hits forgotten).
 */
export const fakeIem = {
  state: async (): Promise<any> => {
    const response = await fetch(`${HARNESS}/iem`);
    if (!response.ok) throw new Error(`harness /iem: ${response.status}`);
    return response.json();
  },
  clear: () => harness("/iem/clear"),
};

/** The fake AbleSet's hits of pages: the hub's own link reads left out. */
export function pageHits(hits: any[]): any[] {
  return hits.filter((hit) => !hit.link);
}

/**
 * The hub's simulated window backend (#71 PR E, `[eq] backend = "sim"` in the
 * harness's config): `records()` reads what it did, in order (`GET /sim/eq`:
 * `{op: "take" | "press_and_hold" | "touch" | "resize" | "release" | "close", window, phase?, x?, y?, quiet?}`, a
 * touch's point in the picture's pixels), `clear()` forgets them.
 */
export const simEq = {
  records: async (): Promise<any[]> => {
    const response = await fetch(`${HARNESS}/sim/eq`);
    if (!response.ok) throw new Error(`harness /sim/eq: ${response.status}`);
    return (await response.json()).records;
  },
  clear: () => harness("/sim/eq/clear"),
};

/** A Stream Deck key of the page by its number (#52). */
export function deckKey(page: Page, key: number): Locator {
  return page.locator(`[data-testid="deck-key"][data-key="${key}"]`);
}

/**
 * Opens the Stream Deck tab and waits for its `keys` keys, each with
 * Companion's image, and for Companion online (a press then goes) (#52).
 */
export async function openDeck(page: Page, keys = 32) {
  const tab = page.getByTestId("deck-tab");
  await tab.click();
  await expect(tab).toHaveAttribute("data-selected", "true");
  await expect(page.getByTestId("deck-key")).toHaveCount(keys);
  await expect(page.locator('[data-testid="deck-key"] img')).toHaveCount(keys);
  await expect(tab).toHaveAttribute("data-offline", "false");
}

/**
 * Waits until the hub knows the clock of a page opened since `since` (#52):
 * a `ping` record of it with an `offset_ms`. Until then the hub's late gate
 * counts every down on time, so a test of a late press waits for it
 * (`openSurface` no longer waits a second for a refresh, #58).
 */
export async function clockKnown(since: number) {
  await until(
    async () => (await hubEvents()).some((r: any) => r.ev === "ping" && r.ts >= since && typeof r.offset_ms === "number"),
    (known) => known,
    "the hub's clock offset of the page",
  );
}

/** Every record of the hub's event log (#43), oldest first. */
export async function hubEvents(): Promise<any[]> {
  const response = await fetch(`${HARNESS}/hub/events`);
  if (!response.ok) throw new Error(`harness /hub/events: ${response.status}`);
  return (await response.json()).events;
}

/**
 * The page events of the hub's `trace` records, each once, in record order:
 * a batch resent after a lost socket can be logged twice, and the forensics
 * timeline reads it once too (#43 PR E).
 */
export function pageEvents(records: any[]): any[] {
  const seen = new Set<string>();
  const events: any[] = [];
  for (const r of records) {
    if (r.ev !== "trace") continue;
    for (const e of r.events) {
      const id = JSON.stringify(e);
      if (!seen.has(id)) {
        seen.add(id);
        events.push(e);
      }
    }
  }
  return events;
}

/** The layout the hub serves now (`GET /api/layout`). */
export async function servedLayout(): Promise<any> {
  const response = await fetch(`${BASE}/api/layout`, { headers: { cookie: await login() } });
  if (!response.ok) throw new Error(`layout: ${response.status}`);
  return (await response.json()).layout;
}

/** The harness's layout: the import tool's synthetic fixture. */
export const FIXTURE_LAYOUT = join(__dirname, "..", "..", "..", "tools", "import-tosc", "fixtures", "expected-layout.json");

/**
 * The fixture as the frame the harness gives the hub, to change and push
 * (#184): never the served layout, which holds the views the markers made
 * (the linked MBC set's `view-MBC`), refused in a frame.
 */
export function fixtureLayout(): any {
  return JSON.parse(readFileSync(FIXTURE_LAYOUT, "utf-8"));
}

/**
 * The fixture layout with touch-idle after `seconds` (#51: its
 * `config.idle_after_s`), served by the hub when this returns. A test that
 * sets it puts the fixture back with `resetLayout` in its `finally`.
 */
export async function setIdleAfter(seconds: number) {
  const layout = JSON.parse(readFileSync(FIXTURE_LAYOUT, "utf-8"));
  layout.config = { ...layout.config, idle_after_s: seconds };
  await harness("/hub/layout", { layout });
  await until(servedLayout, (l) => l.config?.idle_after_s === seconds, "the hub serving the touch-idle layout");
}

/** Every group of a layout: the rows' and every pager sub-page's. */
function allGroups(layout: any): any[] {
  return layout.pages.flatMap((page: any) =>
    page.rows.flatMap((row: any) =>
      row.sections.flatMap((s: any) => (s.kind === "pager" ? s.pages.flatMap((sub: any) => sub.sections) : [s])),
    ),
  );
}

/**
 * What the tests change in a layout, on the fixture's own pages (the served
 * layout has the views the markers made too): touch-idle, the rails, the
 * groups' titles and colours.
 */
function changeable(layout: any, fixture: any) {
  const pages = fixture.pages.map((own: any) => layout.pages.find((p: any) => p.id === own.id) ?? { rail: [], rows: [] });
  return {
    idle: layout.config?.idle_after_s,
    rails: pages.map((p: any) => p.rail),
    groups: allGroups({ pages }).map((g: any) => [g.id, g.title, g.color]),
  };
}

/** The fixture layout back, served by the hub when this returns: the hub polls the file, so the layout before it is served a while longer. */
export async function resetLayout() {
  await harness("/hub/layout/reset");
  const fixture = fixtureLayout();
  const own = changeable(fixture, fixture);
  await until(servedLayout, (l) => isDeepStrictEqual(changeable(l, fixture), own), "the hub serving the fixture layout again");
}

/** What a test gives a fixture group: a title, a colour. */
export type GroupFields = { title?: string; color?: string };

/**
 * The fixture layout with these groups' fields set (#127: the fixture's runs
 * that start with no strip have no title to show, so no line keeps the
 * titles' room, and its blocks have no colour; a title or a colour makes
 * one), served by the hub when this returns. Generic titles only (a public
 * repo). A test that sets it puts the fixture back with `resetGroups` in its
 * `finally`.
 */
export async function setGroups(changes: Record<string, GroupFields>) {
  const layout = JSON.parse(readFileSync(FIXTURE_LAYOUT, "utf-8"));
  for (const group of allGroups(layout)) Object.assign(group, changes[group.id] ?? {});
  await harness("/hub/layout", { layout });
  await until(
    servedLayout,
    (l) =>
      Object.entries(changes).every(([id, fields]) => {
        const group = allGroups(l).find((g) => g.id === id);
        return Object.entries(fields).every(([key, value]) => group?.[key] === value);
      }),
    "the hub serving the changed groups",
  );
}

/**
 * The fixture layout again after `setGroups`, served by the hub when this
 * returns (the fixture gives these groups no title and no colour).
 */
export async function resetGroups(ids: string[]) {
  await harness("/hub/layout/reset");
  await until(
    servedLayout,
    (l) =>
      ids.every((id) => {
        const group = allGroups(l).find((g) => g.id === id);
        return group?.title === undefined && group?.color === undefined;
      }),
    "the hub serving the fixture layout again",
  );
}

/**
 * The name on the side of the first strip of `inner`'s group's run (#127:
 * its title, or an untitled group's shared Live set): the first one among
 * the group's strips.
 */
export async function groupLabelOf(page: Page, inner: Locator): Promise<Locator> {
  const id = await inner.evaluate((e) => e.closest("[data-group]")?.getAttribute("data-group") ?? "");
  return page.locator(`.slot[data-group="${id}"] [data-testid="group-side"]`).first();
}

/** A fader's identity in the fader sectors (#148): its Live set and its label (a frame strip: its anchor's name). */
export type StripRef = { instance: string; label: string };
/**
 * One named layout of a sector (#148): a title of at most 8 characters, its
 * slots in order, each a fader or null (an empty slot, the slot model of
 * 1.24.0).
 */
export type SectorLayout = { id: string; title: string; strips: (StripRef | null)[] };
/** `sectors.json` (#148): the sectors `lu`, `ld`, `ru`, `rd` and their layouts. */
export type SectorsDoc = { rev: number; sectors: Partial<Record<"lu" | "ld" | "ru" | "rd", SectorLayout[]>> };

/** How many layouts a sectors document holds. */
function layoutCount(doc: SectorsDoc): number {
  return Object.values(doc.sectors).reduce((n, list) => n + (list?.length ?? 0), 0);
}

/**
 * Writes `doc` as the hub's `sectors.json` (#148, a hand edit) and returns
 * once the hub serves it (`/api/status` `sectors`: a newer revision with its
 * layouts and no error; the hub polls the file at the layout poll's tick).
 * The spec puts the empty document back with `resetSectors` after each test.
 */
export async function setSectors(doc: SectorsDoc) {
  const cookie = await login();
  const before = (await hubStatus(cookie)).sectors;
  await harness("/hub/sectors", { doc });
  const layouts = layoutCount(doc);
  await until(
    async () => (await hubStatus(cookie)).sectors,
    (s: any) => s.rev > before.rev && s.layouts === layouts && !s.error,
    "the hub serving the sectors document",
  );
}

/**
 * The harness's empty `sectors.json` again (#148: sectors off, the FOH page
 * as before), served by the hub when this returns.
 */
export async function resetSectors() {
  const cookie = await login();
  const before = (await hubStatus(cookie)).sectors;
  await harness("/hub/sectors/reset");
  await until(
    async () => (await hubStatus(cookie)).sectors,
    (s: any) => s.layouts === 0 && !s.error && (before.layouts === 0 || s.rev > before.rev),
    "the hub serving the empty sectors document",
  );
}

/**
 * The MBC hub's `sectors.json` replaced by `doc` (#184: its page without
 * sectors) once it has seeded its own, served by it when this returns. A spec
 * that calls it puts the seeded document back with `restoreMbcSectors`.
 */
export async function setMbcSectors(doc: SectorsDoc) {
  const cookie = await login(MBC_BASE);
  const status = async () => (await hubStatus(cookie, MBC_BASE)).sectors;
  const seeded = await until(status, (s: any) => s.layouts > 0 && !s.error, "the MBC hub seeding its sectors");
  await harness("/mbc-hub/sectors", { doc });
  const layouts = layoutCount(doc);
  await until(
    status,
    (s: any) => s.rev > seeded.rev && s.layouts === layouts && !s.error,
    "the MBC hub serving the sectors document",
  );
}

/** The MBC hub's seeded sectors back (#184), served by it when this returns. */
export async function restoreMbcSectors() {
  const cookie = await login(MBC_BASE);
  const status = async () => (await hubStatus(cookie, MBC_BASE)).sectors;
  const before = await status();
  await harness("/mbc-hub/sectors/restore");
  await until(
    status,
    (s: any) => s.layouts > 0 && !s.error && (before.layouts > 0 || s.rev > before.rev),
    "the MBC hub serving its seeded sectors",
  );
}

/** The strips' colours as `colors.json` holds them (#164): instance → label → palette key. */
export type ColorsDoc = { colors: Record<string, Record<string, string>> };

/**
 * Writes `doc` as the hub's `colors.json` (#164, a hand edit) and returns
 * once the hub serves as many colours as it holds (`/api/status` `colors`,
 * no `error`; the hub polls the file at the layout poll's tick). A spec that
 * sets colours puts the empty document back with `resetColors`.
 */
export async function setColors(doc: ColorsDoc) {
  const cookie = await login();
  await harness("/hub/colors", { doc });
  const n = Object.values(doc.colors).reduce((sum, labels) => sum + Object.keys(labels).length, 0);
  await until(
    async () => (await hubStatus(cookie)).colors,
    (c: any) => c !== undefined && c.strips === n && !c.error,
    "the hub serving the colours",
  );
}

/** The harness's empty `colors.json` again (#164: every strip NONE), served when this returns. */
export async function resetColors() {
  await setColors({ colors: {} });
}

/** The mute alarm's marks as `mute_alarms.json` holds them (#188): instance → labels. */
export type MuteAlarmsDoc = { mute_alarms: Record<string, string[]> };

/**
 * Writes `doc` as the hub's `mute_alarms.json` (#188, a hand edit) and
 * returns once the hub serves as many marks as it holds (`/api/status`
 * `mute_alarms`, no `error`). A spec that marks strips puts the empty
 * document back with `resetMuteAlarms`.
 */
export async function setMuteAlarms(doc: MuteAlarmsDoc) {
  const cookie = await login();
  await harness("/hub/mute_alarms", { doc });
  const n = Object.values(doc.mute_alarms).reduce((sum, labels) => sum + labels.length, 0);
  await until(
    async () => (await hubStatus(cookie)).mute_alarms,
    (c: any) => c !== undefined && c.strips === n && !c.error,
    "the hub serving the mute alarm's marks",
  );
}

/** The harness's empty `mute_alarms.json` again (#188: no strip marked), served when this returns. */
export async function resetMuteAlarms() {
  await setMuteAlarms({ mute_alarms: {} });
}

/** The mute guard's marks as `mute_guards.json` holds them (#203): instance → labels. */
export type MuteGuardsDoc = { mute_guards: Record<string, string[]> };

/**
 * Writes `doc` as the hub's `mute_guards.json` (#203, a hand edit) and
 * returns once the hub serves as many marks as it holds (`/api/status`
 * `mute_guards`, no `error`). A spec that guards strips puts the empty
 * document back with `resetMuteGuards`.
 */
export async function setMuteGuards(doc: MuteGuardsDoc) {
  const cookie = await login();
  await harness("/hub/mute_guards", { doc });
  const n = Object.values(doc.mute_guards).reduce((sum, labels) => sum + labels.length, 0);
  await until(
    async () => (await hubStatus(cookie)).mute_guards,
    (c: any) => c !== undefined && c.strips === n && !c.error,
    "the hub serving the mute guard's marks",
  );
}

/** The harness's empty `mute_guards.json` again (#203: no strip guarded by the tablet), served when this returns. */
export async function resetMuteGuards() {
  await setMuteGuards({ mute_guards: {} });
}

/** A control line on a host's stdin (`stall <ms>`, `rename "<a>" "<b>"`): its answer. */
export async function hostLine(instance: string, line: string): Promise<string | null> {
  return (await harness(`/host/${instance}/line`, { line })).answer;
}

/** A fresh login of the engineer at the hub (`base`: another hub, #184): the `Cookie` header it gives. */
export async function login(base = BASE): Promise<string> {
  const response = await fetch(`${base}/api/login`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ pin: PIN }),
  });
  if (!response.ok) throw new Error(`login with the E2E PIN failed: ${response.status}`);
  return response.headers.get("set-cookie")!.split(";")[0];
}

/**
 * Gives the browser of `context` the login `cookie` (`login`), as if its page
 * had typed the PIN: at `base`, or at the hub's own address (a cookie has no
 * port, so the impair proxy's pages have it too) and at its public name.
 */
export async function seed(context: BrowserContext, cookie: string, base?: string) {
  const value = cookie.slice(cookie.indexOf("=") + 1);
  const urls = base ? [base] : [BASE, process.env.E2E_HTTPS_URL].filter((url) => url !== undefined);
  await context.addCookies(
    urls.map((url) => ({ name: cookieName(url), value, url, httpOnly: true, sameSite: "Strict" as const })),
  );
}

/** The login's cookie under `url` (over HTTPS one that only its own host can set). */
export const cookieName = (url: string) => (url.startsWith("https:") ? "__Host-fohmixer" : "fohmixer");

/** The page on which somebody logs in, the one that all our programs share (wstack-look). */
export const pinPage = (page: Page) => page.locator(".ws-pin");

/** Presses `pin` on the login page's keypad. */
export async function typePin(page: Page, pin: string) {
  const keys = pinPage(page).getByRole("group", { name: "Keypad" });
  for (const digit of pin) await keys.getByRole("button", { name: digit, exact: true }).click();
}

/** The `Cookie` header of the login that the page's browser holds; none: "". */
export async function loginOf(page: Page): Promise<string> {
  const its = (await page.context().cookies(page.url())).find((c) => c.name === cookieName(page.url()));
  return its ? `${its.name}=${its.value}` : "";
}

/** `GET /api/status` (with `cookie`, a login taken once: every one hashes the PIN). */
export async function hubStatus(cookie?: string, base = BASE): Promise<any> {
  const response = await fetch(`${base}/api/status`, { headers: { cookie: cookie ?? (await login(base)) } });
  if (!response.ok) throw new Error(`status: ${response.status}`);
  return response.json();
}

/** Every client subscription the hub holds, over all instances. */
export async function hubSubscriptions(): Promise<number> {
  const status = await hubStatus();
  return status.instances.reduce((n: number, i: any) => n + i.subscriptions, 0);
}

/** How long the test's client waits for a command's answer. */
const CMD_TIMEOUT_MS = 10_000;

/**
 * A second client of the hub (the test's own): reads and writes Live the way
 * the surface does, to set up a state and to check what the surface wrote.
 */
/** When a test asks for a sound in the hall, on the hub's clock. */
const NEVER_LATE = Number.MAX_SAFE_INTEGER;

export class LiveClient {
  private ws: WebSocket;
  private next = 0;
  private waiting = new Map<string, (msg: any) => void>();
  hub = new Map<string, unknown>();
  /** The hub's last REVERB state (#130: `ServerMsg::Reverb`, told to every client). */
  reverb: any = null;
  /** The hub's last AUTOTUNE state (#104: `ServerMsg::Autotune`, told to every client). */
  autotune: any = null;
  /** The hub's last recording watch (#172: `ServerMsg::Rec`, told to every client). */
  rec: any = null;
  /** The hub's last fader sectors (#148: `ServerMsg::Sectors`, `{doc}`, told to every client). */
  sectors: any = null;
  /** What hears the hub's next words on the hall (#344: `ServerMsg::Hall`). */
  private hears: ((state: any) => void)[] = [];
  private holds: ReturnType<typeof setInterval> | undefined;
  private asks = 0;

  private constructor(ws: WebSocket) {
    this.ws = ws;
    ws.addEventListener("message", (event) => {
      const msg = JSON.parse(String(event.data));
      if (msg.type === "hub") this.hub.set(msg.key, msg.value);
      if (msg.type === "reverb") this.reverb = msg;
      if (msg.type === "autotune") this.autotune = msg;
      if (msg.type === "rec") this.rec = msg;
      if (msg.type === "sectors") this.sectors = msg;
      if (msg.type === "hall") for (const hear of this.hears.splice(0)) hear(msg);
      if ((msg.type === "result" || msg.type === "error") && msg.id && this.waiting.has(msg.id)) {
        this.waiting.get(msg.id)!(msg);
        this.waiting.delete(msg.id);
      }
    });
    // A closed socket (a hub restart) answers every waiting command with an
    // error instead of leaving it hanging.
    ws.addEventListener("close", () => {
      for (const [id, done] of this.waiting) done({ type: "error", id, message: "the test client's socket closed" });
      this.waiting.clear();
    });
  }

  static async open(): Promise<LiveClient> {
    const ws = new WebSocket(`${BASE.replace(/^http/, "ws")}/ws?proto=2`, {
      // Node's own option (a browser's socket takes protocols only).
      headers: { cookie: await login() },
    } as any);
    const client = new LiveClient(ws);
    await new Promise<void>((resolve, reject) => {
      ws.addEventListener("message", () => resolve(), { once: true });
      ws.addEventListener("error", () => reject(new Error("the test client could not connect")), { once: true });
    });
    return client;
  }

  close() {
    this.ws.close();
  }

  /**
   * A request the hub answers by its `id` (a `cmd`, #148's `sector_tick`,
   * `sector_edit`): `msg` with a fresh `id`, and the hub's
   * `result` or `error` for it (an error is returned, not thrown).
   */
  async ask(msg: Record<string, unknown>): Promise<any> {
    if (this.ws.readyState !== WebSocket.OPEN) throw new Error("the test client's socket is not open");
    const id = `e2e${++this.next}`;
    const answer = new Promise<any>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.waiting.delete(id);
        reject(new Error(`no answer to ${JSON.stringify(msg)} within ${CMD_TIMEOUT_MS} ms`));
      }, CMD_TIMEOUT_MS);
      this.waiting.set(id, (reply) => {
        clearTimeout(timer);
        resolve(reply);
      });
    });
    this.ws.send(JSON.stringify({ ...msg, id }));
    return answer;
  }

  /** A command batch on an instance: the script's result slots. */
  async cmd(instance: string, commands: object[]): Promise<any[]> {
    const msg = await this.ask({ type: "cmd", instance, commands });
    if (msg.type === "error") throw new Error(`cmd ${JSON.stringify(commands)}: ${msg.message}`);
    return msg.data;
  }

  /** Calls `name` on a target; its data (the slot must be ok). */
  async call(instance: string, target: string, name: string, args: object = {}): Promise<any> {
    const [slot] = await this.cmd(instance, [{ target, name, args }]);
    if (!slot.ok) throw new Error(`${name} ${target}: ${JSON.stringify(slot)}`);
    return slot.data;
  }

  get(instance: string, target: string, prop: string): Promise<any> {
    return this.call(instance, target, "get_prop", { prop });
  }

  set(instance: string, target: string, prop: string, value: unknown): Promise<any> {
    return this.call(instance, target, "set_prop", { prop, value });
  }

  /** Live's display string of a parameter's value. */
  display(instance: string, target: string, value: number): Promise<string> {
    return this.call(instance, target, "str_for_value", { value });
  }

  setHub(key: string, value: unknown) {
    this.ws.send(JSON.stringify({ type: "set_hub", key, value }));
  }

  /** Asks for the hall (#344: `HallAsk`); what the hub then says of it. */
  hall(ask: object): Promise<any> {
    const said = new Promise((resolve) => this.hears.push(resolve));
    this.ws.send(JSON.stringify({ type: "hall", ...ask }));
    return said;
  }

  /**
   * The newest recording loaded in the hall for this client, not played. It
   * holds the hall until `leaveHall`: it keeps telling the hub it is there.
   */
  async playInHall(): Promise<any> {
    const cookie = await login();
    const read = async (url: string) => (await fetch(`${BASE}/api/review/${url}`, { headers: { cookie } })).json();
    const { days } = await read("days");
    const { songs } = await read(`songs?day=${days[0]}`);
    clearInterval(this.holds);
    this.holds = setInterval(() => this.ws.send(JSON.stringify({ type: "ping", n: 0, t: 0 })), 500);
    // A page's number is 33 bits and its count 20 (`review::hall`).
    const n = (this.asks = Math.floor(Math.random() * 2 ** 33) * 2 ** 20 + 1);
    return this.hall({ ask: "open", n, file: songs[songs.length - 1].file, at_ms: 0, play: false, asked_ms: NEVER_LATE });
  }

  /** What `playInHall` put there sounds. */
  soundInHall = () => this.hall({ ask: "play", n: ++this.asks, asked_ms: NEVER_LATE });

  async leaveHall() {
    clearInterval(this.holds);
    await this.hall({ ask: "off", n: ++this.asks });
  }
}

/** Waits until `read()` satisfies `ok`; its last value. */
export async function until<T>(read: () => Promise<T>, ok: (v: T) => boolean, what: string, timeout = 8000): Promise<T> {
  const deadline = Date.now() + timeout;
  let last = await read();
  while (!ok(last)) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}; last: ${JSON.stringify(last)}`);
    await new Promise((r) => setTimeout(r, 50));
    last = await read();
  }
  return last;
}

/**
 * Opens the surface logged in, connected to the hub; `base` opens another
 * hub's (#184: `MBC_BASE`) by its own address.
 */
export async function openSurface(page: Page, { base }: { base?: string } = {}) {
  await seed(page.context(), await login(base), base);
  await page.goto(base ? `${base}/` : "/");
  await expect(page.getByTestId("stage")).toBeVisible();
  await expect(page.getByTestId("surface")).toHaveAttribute("data-connected", "true");
}

/**
 * A Live volume's dB on the strips' law, spelled as the page's
 * `behave::fader::value2db` (TouchOSC's `value2db`; SimLive's `volume_to_db`
 * is the same curve): above 1 (or no number) 0 dB, the line from 0.4, the
 * parabola from 0.15, the power curve below it, −∞ at −70 dB and under. The
 * backing-tracks fader's tests (#58, `params.spec.ts`) check it against the
 * page's own `data-db` of the same volumes.
 */
export function value2db(v: number): number {
  if (v > 1 || Number.isNaN(v)) return 0;
  if (v >= 0.4) return 40 * v - 34;
  if (v >= 0.15) return -((399.751894 * v - 201.871345) ** 2 + 12630.61132) / 799.503788;
  const gamma = 7504 / 5567;
  const db = 118.426374 * v ** (1 / gamma) - 70;
  return db <= -70 ? -Infinity : db;
}

/**
 * Live's display string in the strip readout's form (#21, TouchOSC's): one
 * decimal rounded half away from zero, no unit, a real minus, "−∞" for
 * silence.
 */
export function dbForm(display: string): string {
  const n = display.trim().replace(/dB$/, "").trim();
  if (/^-inf$/i.test(n)) return "−∞";
  const x = Number(n);
  const tenths = (Math.sign(x) * Math.round(Math.abs(x) * 10)) / 10;
  if (tenths === 0) return "0.0";
  return tenths < 0 ? `−${(-tenths).toFixed(1)}` : tenths.toFixed(1);
}

/** A strip by its track name and instance. */
export function strip(page: Page, name: string, instance = "band"): Locator {
  return page.locator(`[data-testid="strip"][data-track="${name}"][data-instance="${instance}"]`);
}

/**
 * The title of the group that holds `inner` (#63: a line lists each group's
 * title before its run of cells, and a cell's slot names its group; the
 * first title when the column cuts the group).
 */
export async function groupOf(page: Page, inner: Locator): Promise<Locator> {
  const id = await inner.evaluate((e) => e.closest("[data-group]")?.getAttribute("data-group") ?? "");
  return page.locator(`[data-testid="group"][data-group="${id}"]`).first();
}

/** Selects a tab by its page id. */
export async function selectPage(page: Page, id: string) {
  const tab = page.locator(`[data-testid="tab"][data-page="${id}"]`);
  await tab.click();
  await expect(tab).toHaveAttribute("data-selected", "true");
}

/**
 * Opens the channel detail of `name`'s strip (#71, F27): a hold on its SEL
 * key (#151; it was ☰),
 * a touch held 600 ms (the hold is 500 ms) dispatched in the page as
 * `dispatchPointer` times it; the detail, once it shows that strip and its
 * opening guard is over (`data-guard`: for 400 ms its parts take no touch,
 * so a real mouse or finger on them would reach nothing).
 */
export async function openDetail(page: Page, name: string, instance = "band"): Promise<Locator> {
  const menu = strip(page, name, instance).getByTestId("detail-key");
  await expect(menu).toBeVisible();
  await dispatchPointer(menu, [{ type: "pointerdown" }, { wait: 600 }, { type: "pointerup" }]);
  const detail = page.getByTestId("detail");
  await expect(detail).toHaveAttribute("data-track", name);
  await expect(detail).toHaveAttribute("data-instance", instance);
  await expect(detail).toHaveAttribute("data-guard", "false");
  return detail;
}

/** Waits until a control shows Live's value (I8: then it takes input). */
export async function ready(control: Locator) {
  await expect(control).toHaveAttribute("aria-disabled", "false");
}

/** The centre of an element on the page. */
export async function centre(control: Locator): Promise<{ x: number; y: number }> {
  const box = await control.boundingBox();
  if (!box) throw new Error("the control is not on screen");
  return { x: Math.round(box.x + box.width / 2), y: Math.round(box.y + box.height / 2) };
}

/**
 * One step of `dispatchPointer`: a pointer event `dy` px above the control's
 * centre and `dx` px right of it (a pan's drag, #124), a wait, or a snapshot
 * of the control's look (`dispatchSnapped`).
 */
export type PointerStep =
  | { type: "pointerdown" | "pointermove" | "pointerup" | "pointercancel" | "lostpointercapture"; dx?: number; dy?: number }
  | { wait: number }
  | { snap: true };

/**
 * A rail button's or a guarded mute's look at a `{ snap: true }` step, read
 * in the page (PR #133's review, M1): `at` ms after the sequence started, its
 * `data-holding`, its second line (`.btn-sub`; a guarded
 * mute's hold line `.mute-hold`, #162) and whether it flashes `failed`.
 */
export type ButtonSnap = { at: number; holding: string | null; sub: string; failed: boolean };

/**
 * `dispatchPointer`, which also gives the page clock (`performance.now()`)
 * when the sequence started and the control's look at each `{ snap: true }`
 * step. A snap is read in the page's own timer order (PR #133's review, M1): one
 * 300 ms after a down always comes before a check the down set for 1020 ms,
 * one 1300 ms after it always after, however slow the runner (a read of its
 * own after the call returns lands one Playwright round trip later).
 */
export async function dispatchSnapped(
  control: Locator,
  steps: PointerStep[],
  pointerId = 21,
  primary = true,
): Promise<{ start: number; end: number; snaps: ButtonSnap[] }> {
  const { x, y } = await centre(control);
  return control.evaluate(
    async (el, { clientX, clientY, list, id, isPrimary }) => {
      const start = performance.now();
      const snaps: { at: number; holding: string | null; sub: string; failed: boolean }[] = [];
      for (const step of list) {
        if ("wait" in step) {
          await new Promise((done) => setTimeout(done, step.wait));
          continue;
        }
        if ("snap" in step) {
          snaps.push({
            at: performance.now() - start,
            holding: el.getAttribute("data-holding"),
            sub: el.querySelector(".btn-sub, .mute-hold")?.textContent ?? "",
            failed: el.classList.contains("failed"),
          });
          continue;
        }
        el.dispatchEvent(
          new PointerEvent(step.type, {
            pointerId: id,
            pointerType: "touch",
            isPrimary,
            clientX: clientX + (step.dx ?? 0),
            clientY: clientY - (step.dy ?? 0),
            bubbles: true,
            cancelable: true,
          }),
        );
      }
      return { start, end: performance.now(), snaps };
    },
    { clientX: x, clientY: y, list: steps, id: pointerId, isPrimary: primary },
  );
}

/**
 * Pointer events of one finger (a touch, `pointerId`) dispatched on `control`
 * inside the page, at its centre or `dy` px above it (and `dx` right of it),
 * with the waits timed in the page: exact timing in both engines (one real
 * click takes ~160 ms in WebKit on the CI runner), and a finger that can stay
 * down while the real mouse does something else. The page clock
 * (`performance.now()`) after the last step. `primary`: the finger is the
 * first one down (`isPrimary`, as a browser marks a touch while no other is
 * down); a second finger passes false (a dispatched event's own default is
 * false).
 */
export async function dispatchPointer(control: Locator, steps: PointerStep[], pointerId = 21, primary = true): Promise<number> {
  return (await dispatchSnapped(control, steps, pointerId, primary)).end;
}

/**
 * Holds back a press's one check (#298): from here on the page keeps the
 * next timer of exactly `ms` (520 for a guarded mute, 1020 for a rail
 * button or a hold key) instead of starting it, so a value can change
 * during the hold however slow the runner's round trips are. Change no
 * transport meanwhile: STAGE's settle timer is 520 ms too. `runCheck`
 * runs it, never before its own time.
 */
export async function holdCheck(page: Page, ms: number) {
  await page.evaluate((wanted) => {
    const w = window as any;
    w.realTimeout = window.setTimeout;
    w.setTimeout = (run: () => void, after?: number, ...args: unknown[]) => {
      if (after !== wanted) return w.realTimeout.call(window, run, after, ...args);
      w.heldCheck = { run, due: performance.now() + after };
      return 0;
    };
  }, ms);
}

/** Runs the check `holdCheck` kept, once it is due, then 300 ms more. */
export async function runCheck(page: Page) {
  await page.evaluate(async () => {
    const w = window as any;
    w.setTimeout = w.realTimeout;
    await new Promise((done) => setTimeout(done, Math.max(0, w.heldCheck.due - performance.now())));
    w.heldCheck.run();
    await new Promise((done) => setTimeout(done, 300));
  });
}

/**
 * Two taps on a control, `gapMs` from the first release to the second press,
 * timed inside the page: the fader's double tap wants its releases 50–250 ms
 * apart, which two real clicks cannot hit in both engines. The taps are the
 * same pointer events a finger sends (the WebKit multi-touch path sends them too).
 * First it waits until a touch just before can be no first tap any more (250 ms
 * from its release): a scripted drag that is back where it began within 200 ms
 * is one, the double tap was then complete at the first of these two, and the
 * second stopped the glide (#321, the run of 2.8.0 on master).
 */
export async function doubleTap(control: Locator, gapMs = 100) {
  await dispatchPointer(control, [
    { wait: 260 },
    { type: "pointerdown" },
    { wait: 20 },
    { type: "pointerup" },
    { wait: gapMs },
    { type: "pointerdown" },
    { wait: 20 },
    { type: "pointerup" },
  ]);
}

/**
 * A toggle's double tap (TouchOSC's 200 ms window between the two presses):
 * the two presses as one double click. Two separate clicks with a pause can
 * miss the window in WebKit, where one click takes ~160 ms on the CI runner.
 */
export async function toggleDoubleTap(page: Page, control: Locator) {
  const { x, y } = await centre(control);
  await page.mouse.dblclick(x, y);
}

/** The value a fader or pan shows (its `data-value`, Live's units). */
/**
 * Waits `n` animation frames in the page. The surface draws a control (its
 * `data-value` too) in its animation frame, so a pointer move shows at the
 * next frame: read a control after its last move only once this returns.
 */
export async function frames(page: Page, n = 2): Promise<void> {
  await page.evaluate(
    (count) =>
      new Promise<void>((resolve) => {
        const step = (left: number) => {
          if (left === 0) resolve();
          else requestAnimationFrame(() => step(left - 1));
        };
        step(count);
      }),
    n,
  );
}

export async function shown(control: Locator): Promise<number> {
  return Number(await control.getAttribute("data-value"));
}

/**
 * How an element's text is cut off by its box ([] when the whole text fits):
 * the box's scroll size against its client size, and the laid-out text's
 * rectangle against the box's (both in the page, so the stage's scale and
 * any rotation count). An element that is not drawn says so: none of its
 * sizes would find anything (#348: a key behind the marks or MORE).
 */
export async function clipped(el: Locator): Promise<string[]> {
  return el.evaluate((node: Element) => {
    const box = node as HTMLElement;
    const out: string[] = [];
    if (box.getClientRects().length === 0) out.push("not drawn");
    if (box.scrollWidth > box.clientWidth) out.push(`scrollWidth ${box.scrollWidth} > clientWidth ${box.clientWidth}`);
    if (box.scrollHeight > box.clientHeight) out.push(`scrollHeight ${box.scrollHeight} > clientHeight ${box.clientHeight}`);
    const range = document.createRange();
    range.selectNodeContents(box);
    const t = range.getBoundingClientRect();
    const b = box.getBoundingClientRect();
    const slack = 0.5;
    if (t.left < b.left - slack || t.right > b.right + slack || t.top < b.top - slack || t.bottom > b.bottom + slack) {
      const r = (x: DOMRect) => `(${x.left.toFixed(1)}, ${x.top.toFixed(1)}, ${x.width.toFixed(1)} x ${x.height.toFixed(1)})`;
      out.push(`text ${r(t)} outside the box ${r(b)}`);
    }
    return out;
  });
}

/**
 * Whether `el` can be seen (#127): drawn (not `display: none`, not hidden,
 * a box of its own) and inside every box that clips it (an `overflow` other
 * than `visible`) up to its strip, so a mark that the name button's corner
 * wrapped out of its line is not seen.
 */
export async function seen(el: Locator): Promise<boolean> {
  return el.evaluate((node: Element) => {
    const b = node.getBoundingClientRect();
    const cs = getComputedStyle(node);
    if (cs.display === "none" || cs.visibility !== "visible" || b.width === 0 || b.height === 0) return false;
    const strip = node.closest('[data-testid="strip"]');
    for (let a = node.parentElement; a && a !== strip?.parentElement; a = a.parentElement) {
      if (getComputedStyle(a).overflow === "visible") continue;
      const c = a.getBoundingClientRect();
      if (b.left < c.left - 0.5 || b.right > c.right + 0.5 || b.top < c.top - 0.5 || b.bottom > c.bottom + 0.5) return false;
    }
    return true;
  });
}

/** The laid-out text's width and height (page px). */
export async function textSize(el: Locator): Promise<{ w: number; h: number }> {
  return el.evaluate((node: Element) => {
    const range = document.createRange();
    range.selectNodeContents(node);
    const t = range.getBoundingClientRect();
    return { w: t.width, h: t.height };
  });
}

/**
 * The page's hub socket (`page.routeWebSocket(HUB_SOCKET, …)`): a `/ws?`
 * at an origin's root, whatever the origin (the link proxy, the hub, the
 * https name: the specs open the surface on each). Since 1.37.0 the
 * column's stage miniature frames Presenter's stage page, whose
 * `/live/ws?…` socket (through the hub) a bare `/ws?` matched too. Another
 * site's root `/ws?` would match as well; no spec opens one.
 */
export const HUB_SOCKET = /^wss?:\/\/[^/]+\/ws\?/;

/**
 * Routes the page's sockets to the hub: the first one as it is, every later
 * one with all but the hub values (as if the hub had not sent STAGE AUT or a
 * fader link's switch yet: `connection.spec.ts`, `fader-link.spec.ts`). The
 * routes, in order.
 */
export async function withoutHubValuesAfterTheFirst(page: Page): Promise<WebSocketRoute[]> {
  const sockets: WebSocketRoute[] = [];
  await page.routeWebSocket(HUB_SOCKET, (ws) => {
    sockets.push(ws);
    const server = ws.connectToServer();
    if (sockets.length === 1) return;
    server.onMessage((message) => {
      if (JSON.parse(String(message)).type !== "hub") ws.send(message);
    });
  });
  return sockets;
}

/** Where the page keeps its last handshake reload (wall clock ms). */
export const RELOAD_KEY = "fohmixer_proto_reload_at";

/** Every page load of `page`, counted. */
export function countLoads(page: Page): () => number {
  let loads = 0;
  page.on("load", () => (loads += 1));
  return () => loads;
}

/**
 * The column's head and foot (#148, the owner's ruling of 29.10.2026; the head
 * by use since #348), read in the page: what is wrong, none when right. The
 * head's keys (the mixer pages' `tab`s, ABLESET, DECK, MORE) stand two by two,
 * each half as wide as the head or a whole row, their titles centred in them
 * (the text's left and right gaps within 1 px); the mixer pages come first, in
 * a larger face than the others; the status (the counter, the version) is the
 * column's last part, under all that takes a touch; and nothing in the column
 * overflows it (its scroll height its client height, every part inside its
 * box).
 */
export async function columnHeadAndFoot(page: Page): Promise<string[]> {
  return page.getByTestId("column").evaluate((column) => {
    const out: string[] = [];
    const box = (el: Element) => el.getBoundingClientRect();
    const col = box(column);
    const bar = column.querySelector('[data-testid="tabbar"][data-level="0"]');
    if (!bar) return ["no pages' bar"];
    const keys = [...bar.querySelectorAll(":scope > button")];
    const name = (key: Element) => key.getAttribute("data-page") ?? key.getAttribute("data-testid");
    const tabs = keys.filter((key) => key.getAttribute("data-testid") === "tab");
    const others = keys.filter((key) => !tabs.includes(key));
    if (tabs.length === 0) out.push("no page tab");
    if (others.length === 0) out.push("no key beside the page tabs");
    const pads = getComputedStyle(bar);
    const inner = bar.clientWidth - parseFloat(pads.paddingLeft) - parseFloat(pads.paddingRight);
    keys.forEach((key, at) => {
      const b = box(key);
      const sharing = keys.filter((o) => o !== key && Math.abs(box(o).top - b.top) < b.height / 2).length;
      if (sharing > 1) out.push(`${name(key)}: ${sharing + 1} in its row`);
      const wide = sharing === 1 ? (inner - 3) / 2 : inner;
      if (Math.abs(b.width - wide) > 1) out.push(`${name(key)}: ${b.width.toFixed(1)} px wide, not ${wide.toFixed(1)}`);
      const range = document.createRange();
      range.selectNodeContents(key);
      const text = range.getBoundingClientRect();
      const gaps = Math.abs(text.left - b.left - (b.right - text.right));
      if (gaps > 1) out.push(`${name(key)}: its title ${gaps.toFixed(2)} px off its centre`);
      if (at > 0 && b.top < box(keys[at - 1]).top - 0.5) out.push(`${name(key)} above ${name(keys[at - 1])}`);
    });
    for (const tab of tabs) {
      const size = parseFloat(getComputedStyle(tab).fontSize);
      for (const other of others) {
        const theirs = parseFloat(getComputedStyle(other).fontSize);
        if (!(size > theirs)) out.push(`${name(tab)}: ${size} px, not larger than ${name(other)}'s ${theirs} px`);
        if (keys.indexOf(other) < keys.indexOf(tab)) out.push(`${name(other)} before ${name(tab)}`);
      }
    }
    const foot = column.querySelector('[data-testid="column-foot"]');
    const rail = column.querySelector('[data-testid="rail"]');
    if (!foot || !rail) return [...out, "no status foot or no rail"];
    if (column.lastElementChild !== foot) out.push("the status is not the column's last part");
    if (box(foot).top < box(rail).bottom - 0.5) out.push("the status above the rail's end");
    for (const id of ["dropouts", "version"]) {
      if (!foot.querySelector(`[data-testid="${id}"]`)) out.push(`${id} not in the status`);
    }
    if (column.scrollHeight > column.clientHeight) out.push(`the column overflows by ${column.scrollHeight - column.clientHeight} px`);
    for (const part of [...column.children]) {
      const b = box(part);
      if (getComputedStyle(part).display === "none" || b.height === 0) continue;
      if (b.bottom > col.bottom + 0.5 || b.top < col.top - 0.5 || b.right > col.right + 0.5 || b.left < col.left - 0.5)
        out.push(`${part.className || part.tagName}: outside the column`);
    }
    return out;
  });
}

/**
 * The right half stays live beside an extra tab (#148 review): the first
 * bound strip (any kind, a return's too) of `strips` whole on the screen, Live's volume set
 * to 0.5 and shown, its cap's centre hit-tested (`elementFromPoint` there
 * is the cap or inside it: nothing, the deck's or AbleSet's pane included,
 * lies over it), then dragged up 80 px with the real mouse (trusted input,
 * hit-tested at every event; both projects, as strip.spec.ts' and
 * group-side.spec.ts' cap drags): the drag's sets reach the hub under the
 * strip's volume key and Live's volume rises. Live put back.
 * `strips` is a CSS selector: the pick queries and reads in one task inside
 * the page (#198), as the extra tab's opening may still be re-creating
 * strips (`evaluateAll`'s two round trips would read a removed one, whose
 * box is all zeros and so "whole on the screen").
 */
export async function rightHalfLive(page: Page, strips: string) {
  const pick = await page.evaluate((selector) => {
    for (const s of document.querySelectorAll(selector)) {
      const r = s.getBoundingClientRect();
      const fader = s.querySelector('[data-testid="fader"]');
      const whole = r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight;
      const ready = fader?.getAttribute("aria-disabled") === "false";
      if (whole && ready && !s.hasAttribute("data-mark") && s.querySelector('[data-testid="fader-cap"]')) {
        s.setAttribute("data-e2e-live", "1");
        return fader!.getAttribute("data-keys")!;
      }
    }
    return null;
  }, strips);
  expect(pick, "a bound strip of the right half whole on the screen").not.toBeNull();
  const key: string = JSON.parse(pick!)[0];
  const [instance, target, prop] = key.split("|");
  const picked = page.locator('[data-e2e-live="1"]');
  const fader = picked.getByTestId("fader");
  const cap = picked.getByTestId("fader-cap");
  const live = await LiveClient.open();
  const before = await live.get(instance, target, prop);
  try {
    await live.set(instance, target, prop, 0.5);
    await until(() => shown(fader), (v) => Math.abs(v - 0.5) < 0.01, "the fader at Live's 0.5");
    await frames(page);
    const c = await centre(cap);
    const hit = await cap.evaluate((el, [x, y]) => {
      const at = document.elementFromPoint(x, y);
      return at === null ? "nothing" : at === el || el.contains(at) ? "cap" : `${at.tagName.toLowerCase()}.${at.className}`;
    }, [c.x, c.y]);
    expect(hit, "the cap's centre is the cap's, nothing over it").toBe("cap");
    const since = Date.now();
    await page.mouse.move(c.x, c.y);
    await page.mouse.down();
    for (let i = 1; i <= 10; i++) await page.mouse.move(c.x, c.y - 8 * i);
    await page.mouse.up();
    await until(
      async () => (await hubEvents()).filter((r: any) => r.ev === "set" && r.ts >= since && r.key === key),
      (sets) => sets.length > 0,
      "the drag's sets at the hub",
    );
    await until(() => live.get(instance, target, prop), (v) => typeof v === "number" && v > 0.5, "Live's volume raised");
  } finally {
    await live.set(instance, target, prop, before);
    live.close();
    await picked.evaluate((s) => s.removeAttribute("data-e2e-live"));
  }
}

/**
 * An extra tab on a phone (#148 review), the surface open at a phone's
 * size: ☰, MORE where the tab lies behind it (#348), then the tab (`tab`, its
 * `pointerdown`, as column.spec.ts' page tabs) opens it and closes the column; `items` (the deck's keys, AbleSet's
 * frame) then lie inside the screen and left of the thin strip, which
 * stands at the screen's right edge; every strip is hidden; ☰ opens the
 * column in the screen's middle over the pane, nothing in it clipped or
 * overflowing; a page's tab there closes the extra tab (`pane` gone, or
 * hidden for iemmixer's, whose frame lives on).
 * `ready` waits for what the pane shows once open.
 */
export async function extraOnAPhone(page: Page, tab: Locator, pane: Locator, items: Locator, ready: () => Promise<void>) {
  const viewport = page.viewportSize()!;
  const burger = page.getByTestId("thin-burger");
  const column = page.getByTestId("column");
  const body = page.getByTestId("page");
  await burger.dispatchEvent("pointerdown");
  await expect(body).toHaveAttribute("data-column-open", "true");
  if (await tab.evaluate((el) => el.closest(".more-item") !== null)) await page.getByTestId("more").click();
  await expect(tab).toBeInViewport({ ratio: 1 });
  await tab.dispatchEvent("pointerdown");
  await expect(tab).toHaveAttribute("data-selected", "true");
  await expect(body).toHaveAttribute("data-column-open", "false");
  await expect(column).toBeHidden();
  await ready();
  await frames(page);
  // The thin strip at the screen's right edge, the pane and its items left of it.
  const thin = (await page.getByTestId("thin").boundingBox())!;
  expect(thin.width).toBe(34);
  expect(Math.abs(thin.x + thin.width - (viewport.width - 6)), "the thin strip at the right edge (px off)").toBeLessThan(1);
  const box = (await pane.boundingBox())!;
  expect(box.x, "the pane from the screen's left").toBeGreaterThanOrEqual(0);
  expect(box.x + box.width, "the pane left of the thin strip").toBeLessThanOrEqual(thin.x + 0.5);
  expect(box.width, "the pane takes the screen but the thin strip").toBeGreaterThan(viewport.width - thin.width - 30);
  expect(box.y).toBeGreaterThanOrEqual(0);
  expect(box.y + box.height).toBeLessThanOrEqual(viewport.height + 0.5);
  const boxes = await items.evaluateAll((all) =>
    all.map((e) => {
      const r = e.getBoundingClientRect();
      return { x: r.x, y: r.y, w: r.width, h: r.height };
    }),
  );
  expect(boxes.length).toBeGreaterThan(0);
  for (const b of boxes) {
    expect(b.w, "an item drawn").toBeGreaterThan(0);
    expect(b.x).toBeGreaterThanOrEqual(box.x - 0.5);
    expect(b.x + b.w, "an item left of the thin strip").toBeLessThanOrEqual(thin.x + 0.5);
    expect(b.y).toBeGreaterThanOrEqual(-0.5);
    expect(b.y + b.h, "an item inside the screen").toBeLessThanOrEqual(viewport.height + 0.5);
  }
  // No strip shows under it. Read in one task inside the page (#198): the
  // tab's opening re-arranges the page, and a strip removed between
  // `evaluateAll`'s query and its read has an empty computed style, so it
  // would never count as shown.
  const strips = await page.evaluate(() =>
    [...document.querySelectorAll('[data-testid="strip"]')]
      .filter((s) => getComputedStyle(s).visibility === "visible")
      .map((s) => s.getAttribute("data-track")),
  );
  expect(strips, "strips shown beside an extra tab on a phone").toEqual([]);
  // ☰ opens the column over the pane, in the screen's middle, whole.
  await burger.dispatchEvent("pointerdown");
  await expect(column).toBeVisible();
  const col = (await column.boundingBox())!;
  expect(Math.abs(col.x + col.width / 2 - viewport.width / 2), "the column's centre (px off the screen's)").toBeLessThan(1);
  expect(col.x).toBeGreaterThanOrEqual(box.x);
  expect(col.x + col.width).toBeLessThanOrEqual(box.x + box.width + 0.5);
  const hit = await column.evaluate((el, [x, y]) => {
    const at = document.elementFromPoint(x, y);
    return at !== null && (at === el || el.contains(at));
  }, [col.x + col.width / 2, col.y + col.height / 2]);
  expect(hit, "the open column over the pane").toBe(true);
  expect(await columnHeadAndFoot(page)).toEqual([]);
  const tabs = column.locator('[data-testid="tabbar"][data-level="0"] > button');
  for (let i = 0; i < (await tabs.count()); i++) {
    expect(await clipped(tabs.nth(i)), await tabs.nth(i).innerText()).toEqual([]);
  }
  // A page's tab closes the extra tab and the column.
  await column.locator('[data-testid="tabbar"][data-level="0"] [data-testid="tab"]').first().dispatchEvent("pointerdown");
  await expect(pane).toBeHidden();
  await expect(body).toHaveAttribute("data-extra", "none");
  await expect(column).toBeHidden();
  await expect(tab).toHaveAttribute("data-selected", "false");
}

/**
 * What is wrong with the visible texts `selector` names under `root`: each one
 * cut off by its own box (along its line, a text on its side too) or outside `root`'s, and each two that lie over each
 * other (over half a pixel).
 */
export function crowded(root: Locator, selector: string): Promise<string[]> {
  return root.evaluate((el, selector) => {
    const outer = el.getBoundingClientRect();
    const all = [...el.querySelectorAll<HTMLElement>(selector)].filter((e) => e.offsetParent !== null && (e.textContent ?? "").trim() !== "");
    const wrong = all.flatMap((e) => {
      const upright = getComputedStyle(e).writingMode.startsWith("vertical");
      const box = e.getBoundingClientRect();
      const text = document.createRange();
      text.selectNodeContents(e);
      // Across its line a text's rectangle is the face's, wider than its glyphs.
      const ink = upright ? box : text.getBoundingClientRect();
      const [whole, shown] = upright ? [e.scrollHeight, e.clientHeight] : [e.scrollWidth, e.clientWidth];
      const cut = whole > shown + 1 && shown > 0;
      const out = [box, ink].some((b) => b.left < outer.left - 0.5 || b.right > outer.right + 0.5);
      const why = [cut ? `cut (${whole} px in ${shown}): ` : "", out ? "outside: " : ""].join("");
      return why === "" ? [] : [`${why}${e.textContent}`];
    });
    all.forEach((a, i) => {
      const x = a.getBoundingClientRect();
      for (const b of all.slice(i + 1)) {
        const y = b.getBoundingClientRect();
        const over = Math.min(x.right, y.right) - Math.max(x.left, y.left) > 0.5 && Math.min(x.bottom, y.bottom) - Math.max(x.top, y.top) > 0.5;
        if (over) wrong.push(`over each other: ${a.textContent} | ${b.textContent}`);
      }
    });
    return wrong;
  }, selector);
}
