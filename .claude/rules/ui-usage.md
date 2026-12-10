---
paths:
  - "crates/fohmixer-ui/src/usage.rs"
  - "crates/fohmixer-ui/src/usage/**"
  - "crates/fohmixer-hub/src/usage.rs"
  - "crates/fohmixer-hub/src/usage/**"
  - "crates/fohmixer-hub/src/routes/usage.rs"
  - "crates/fohmixer-hub/src/routes/usage/**"
  - "crates/fohmixer-proto/src/usage.rs"
  - "e2e/tests/ui-usage.spec.ts"
---

# The per-control UI usage log (#291, the fleet rule of airuleset#1450)

- **No per-control code:** `fohmixer-ui` `usage.rs` listens on the window in the capture phase (`pointerdown`, `change`, `submit`; never `click`, which a prevented `touchstart` suppresses on the iPad) and takes the closest `usage::CONTROL` element (`[data-keys]` = an `owns_touches` root, `button`, `a[href]`, form fields, ARIA button/tab/switch/option/menuitem). Its id is ITS OWN `data-testid` (never an ancestor's), its label the nearest `data-label` else `data-track`, its page `location.pathname` plus `#<data-page>`. A new control only needs its own `data-testid`: one without it is sent as `?<tag>` and warns once (`UI usage: a control has no data-testid …`), which fails every E2E console guard; `ui-usage.spec.ts` also scans the login page, the surface and a channel detail. A new actionable kind (another ARIA role) goes into `CONTROL` in `usage.rs` AND the spec's copy.
- **Automation:** Playwright's pages have `navigator.webdriver` true in both engines (checked locally): their batches are `automation: true`, kept marked (`auto`) and left out of the summary unless `automation=1`. So on CI the plain summary is always empty (the spec asserts it), and a post-deploy check made with Playwright against the PC never pollutes the owner's numbers: read it with `?automation=1`.
- **Hub:** `POST /api/ui-usage` (open, 64 KiB (32 KiB in the design, raised: 200 uses of multibyte 64-character fields pass 32), the client reports' `Budget` per peer, 204 always, also for an over-limit or unreadable body, whose words go to a warn line: a 4xx is a console error on the page) → `usage::lines_of` (200 uses a batch, fields `clean`ed to 64 chars, `ts` = hub clock − `age_ms` clamped 0..10 min) → a bounded queue (4096) → day files `<data>/usage/usage-YYYY-MM-DD.jsonl` through `day_files.rs` (400 days, 16 MB a day). `GET /api/ui-usage/summary?days=1..400&automation=1` (engineer token; 400 `BAD_DAYS`) reads the window's files line by line on the blocking pool into a `Tally`: per (page, control, label) `count`, `days` (UTC), `first_ms`, `last_ms`, `live` (uses while the band Live set played, from the page's `ServerMsg::Rec`), `actions`; plus `dropped` (queue full since start) and `skipped_lines` (torn lines).
- **Read it on the PC:** `curl -H "Authorization: Bearer <engineer token from POST /api/auth>" http://<FOH hub>:8480/api/ui-usage/summary?days=30`. A layout decision (add, move or remove a control) is judged from it (the fleet rule).
- **A spec that restarts the hub under an open page** declares the page's failed loads by URL (`ableset.spec.ts` `PAGE_API`, `iem.spec.ts`): `/api/ui-usage` is among them, since a tap within 2 s before the restart leaves a batch to send at `pagehide`/hidden. The live flag is cleared when the hub socket closes (`store/live.rs`), unknown until the next `rec`.
