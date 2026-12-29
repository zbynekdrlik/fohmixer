---
paths:
  - "crates/fohmixer-hub/src/review.rs"
  - "crates/fohmixer-hub/src/review/**"
  - "crates/fohmixer-hub/src/router/review.rs"
  - "crates/fohmixer-hub/src/router/review/**"
  - "crates/fohmixer-hub/src/router/hall.rs"
  - "crates/fohmixer-hub/src/router/hall/**"
  - "crates/fohmixer-hub/src/rules/hall.rs"
  - "crates/fohmixer-hub/src/rules/hall/**"
  - "crates/fohmixer-hub/src/routes/review.rs"
  - "crates/fohmixer-hub/src/listen/slots.rs"
  - "crates/fohmixer-hub/src/listen/slots/**"
  - "crates/fohmixer-hub/tests/it/hall.rs"
  - "crates/fohmixer-hub/tests/it/review.rs"
  - "crates/fohmixer-hub/tests/it/review_reads.rs"
  - "crates/fohmixer-proto/src/review.rs"
  - "crates/fohmixer-proto/src/review/**"
  - "crates/fohmixer-proto/src/layout/review.rs"
  - "crates/fohmixer-ui/review.css"
  - "crates/fohmixer-ui/src/behave/review.rs"
  - "crates/fohmixer-ui/src/behave/review/**"
  - "crates/fohmixer-ui/src/pages/review.rs"
  - "crates/fohmixer-ui/src/pages/review/**"
  - "crates/fohmixer-ui/src/store/live/hall.rs"
  - "crates/fohmixer-ui/src/store/live/review.rs"
  - "e2e/harness/review_files.py"
  - "e2e/tests/review.spec.ts"
---

# The recording of the band's mix with its faders (#320)

What is recorded and when is in the ticket's ROZHODNUTÉ comments of 25.12.2026 (the band's mix, not the whole PA mix: hand mics and CG are not in it); the module docs (`review.rs`, `review/*.rs`, `router/review.rs`) say how. Here is what the code cannot show, and the files' format for whoever reads them.

- **`[review]` is written by hand on the PC** (it holds real track names and the site's folder, so never a copy here) and the installer keeps it (`Resolve-FohReview`). `path` must stay an inline array: the installer takes a `[[review.path]]` for the next table and would drop it. Without `[review]` the hub follows no fader for this and opens no file.
- **The tap and the way are names.** `track` (with its Listen device) and every entry of `path` may be a track, a return track or the main track; the hub finds which one in the set's own lists. A name that is there twice, or not at all, reads as "the mute of … is not known" in `/api/status` `review` `why`, and nothing is recorded. The lists carry a track's name as of their last change: after a rename in Live the hub knows the new name once a track is added, moved or deleted, or the script reconnects.
- **The folder is the recordings' alone.** Files of any other name there are never touched. The oldest DAY goes first, today's never.
- **A file's time is wall time.** Sound that only comes late is no hole: a late matrix waits up to a second for the ones behind it, and at a file's end only a second late is a hole (`place.rs`; on a loaded box both had made false holes of 100 to 240 ms, with no sound lost). To check a real file: its length against the next file's `started_ms`. Faders and places are stamped when the hub heard them, sound when its matrix reached the hub: both a few tens of ms after Live, which one more is for the PC to show.
- **Who moved a fader** is judged by the hub's own writes of the last 500 ms to that key. A raw command of a page (`cmd` with `set_prop`, no `set`) is not seen as the hub's and reads `live`; the app's faders and mutes all go by `set`. A move of Live's automation within that half second reads as the page's.
- **The strips are the served layout's** (`Layout::review_strips`). A track only a button or a linked fader controls, with no strip of its own, is not in the history.
- **Listening costs Live only while a file is written** (the rack is on then); the values are followed all the time the hub runs, one listener a fader and mute, shared with the pages.
- **A mute on the way when a song starts is no recording of it until it opens**, the next song's too: the file then starts where the song is, not at its beginning.
- **A hub stopped while it writes a file leaves the Listen rack on** (its LOM queue ends with it, as for a page that listens); the end of the next recording switches it off.

## The page

`/review`, the owner's approved `docs/mockups/service-review-v2.html` and, for what it shows of a song, `docs/mockups/review-tidy-v1.html` (#344: the worship leader had far too many faders in view and boxes nobody could read): the same bundle, the hub's `GET /api/review/*` and one `PUT`, the choice of faders; the mixer's socket only while its PA key is on. What is not in the code:

- **One choice of faders for everybody** (#344): `review-view.json` in the hub's data folder names the strips the page leaves out, by Live and label, so it holds for every page, day and song, and a new strip shows until somebody hides it. FADERS opens the choice, DONE sends it.
- **`unheard = ["<label>"]` of `[review]`** names strips that are on the mix's way but not to be heard on the recording, the reverb that goes to the stream alone: they are never offered, nor told in the overview. The page finds by itself what else is not to be heard: every strip of the band's set counts, of the other Lives only the tracks the mix goes through.
- **The overview says only what a hand did** and what the band can do something about: a fader away from its 0 dB by 2 dB or more for 5 s or longer (`behave/review/changed.rs`), a hand's mutes, the microphones that came in off their target that day, the backing tracks against the other songs. The automation's own moves and the rules' are not told; a hidden fader's are.
- **The day's list** (the owner's approved `docs/mockups/review-list-v1.html`, #344): under each song the time it was recorded, and the rehearsal behind one line that a tap opens, since what everybody comes for is the service.
- **Two keys of `[review]` are the page's:** `services = ["sun 10:00", "thu 19:00"]` (the default; the PC's own local time) tells the rehearsal's songs from the service's: a song that starts more than five minutes before it is the rehearsal's, and a day without a service is one block. `backing = "<label>"` names the strip of the backing tracks; without it, or without a LUFS device on that track, the page says that no loudness of them is known.
- **It is reached from the mixer** (the owner, 27.12.2026: no PIN of its own): `REVIEW` in the column's list of pages, where the hub has `[review]`, `MIXER` back, both with no reload; or by its address. The engineer's login, no other: 2.4.0 to 2.8.1 had a third one, for which no PIN was ever set. The turn writes no history entry on purpose (`app.rs` `Turn`): on an iPad a swipe from the edge goes back, and faders lie there. It leaves the surface with no reload, so what a page keeps for itself outlives it (the flight recorder, the reports, a key held down): whatever a new store needs clean goes into `LiveStore::stop` or the control's `on_cleanup`.
- **Nothing it shows is made up.** A recording has no strip's level, so the meters stay empty (the mockup drew them); it has no time signature, so a bar is four beats from the song's locator, and a song in 3/4 or 6/8 counts bars Live does not. A fader whose Live went away stands where it stood, dimmed. The loudness history keeps a year of days (`KEEP_DAYS`), as `[review] keep_days` by default: a recording kept longer loses the numbers beside its faders and the backing tracks' card, the mics' verdict stays. The graph's list of days looks through the newest 15 files only (`LISTED_DAYS`): each is read whole.
- **Who set a fader is told only since the song began:** the history says nothing of who had set what it starts with.
- **The strip is the surface's own** (`StripView` with `read_only`), fed by a `LiveStore` that is never started. A new thing on a strip that asks Live for a value shows as waiting here, or needs `read_only`. The one exception is `NOW`, the PA's own strip while the key is on (`pages/review/hall.rs`): a store of its own, started and stopped with the key, and everything on that strip works.
- **The gain is on a WebAudio node,** never the player's `volume`, which iPadOS ignores; it follows every fader and mute from the tapped track on. A way above 0 dB is played at 0 dB at its loudest place and everything else by as much lower.
- **Ogg Opus plays on iOS and iPadOS from 18.4 on.** An older one gets a sentence that says so, no decoder of ours.
- **WebKit's player sticks now and then when it is taken to a place while it starts** (28.12.2026, Playwright's WebKit, one player and one click: to 0:00 2 of 303 starts, to 1:45 2 of 1087, nowhere 0 of 506); pause and play frees it. So a file that is to begin at 0:00 is taken nowhere (`show::begin`). A start in the middle after a lost connection still can: a test that fails so once is this.
- **Its tests** make their recordings with `e2e/harness/review_files.py` (`POST /hub/review {"on": true}`; the mockup's own service, one steady tone as the sound, so a change of what is heard is the page's gain).

## In the hall (#344)

The PA key of the page, the owner's approved `docs/mockups/review-pa-v1.html`: the open song from the master Live instead of from the page. Who may start it and what ends it: the module doc of `rules/hall.rs`. What is not in the code:

- **The track is made by hand on the PC, once, and saved with the master set:** the name in `[review] hall`, output `Sends Only`, its send to the PA at 0 dB, no device, nothing in its first slot (the hub deletes what it finds there at every connection of that Live). A new track of Live's goes to the main output with that send closed. The key needs `[happening]` too: without it nobody can say that the hall is quiet, and the hub does not start.
- **How Live's own clip behaves** (measured on the real set, 28.12.2026; SimLive does the same): `create_audio_clip` of a minute of WAV takes 21 ms and gives an unwarped clip whose times are seconds; a fire starts it within 30 ms and starts the set's transport; a jump is `loop_start`, then a fire (33 to 50 ms), while `start_marker` or `move_playing_pos` alone moves nothing; at the file's end the clip stops by itself and the transport runs on; Live writes an `.asd` beside the sound.
- **The file lies in `hall` in the recordings' folder**, not in the hub's data: on the PC the master Live runs as another Windows account, which the data folder is shut to, and Live then calls a sound it cannot read "not a valid audio file" (29.12.2026). So that account must be able to read `[review] folder`, and write there (Live's `.asd`).
- **The file is 32-bit float** and as loud as the day was, a fader over 0 dB included; the page's own player lowers such a song instead. At the same PA fader the song is as loud as it was then.
- **Quiet is asked before a start only.** Our own song in the mics is music by #334's rule, so the hub does not ask again while it plays, nor for twelve seconds after it. A mic with no reading counts as silent there as in that rule.
- **A page somebody looks at must be heard all the time:** two seconds without it end the sound. That is meant. **A hidden one need not be** (29.12.2026: a song ended by itself 61 s after its page went to the background, where a browser runs a page's timers once a minute): its song plays on to its end, a locked iPad's too, and the page takes it up again when it is seen.
- **A socket says little about a page.** A woken iPad's is often dead and still open, so what is sent into it is lost, or comes when its page has long said something else over the next one. So every ask of a page has a number (`first_number`: 33 random bits, then its count), a song has the number of the ask that opened it, and of two words of one page the later one counts, whichever comes first. A pause and an end reach every song that page had asked for by then and no other page's (`reaches`). What makes a sound says when it was pressed, on the hub's clock (`now_ms` in every word of the hub), and is void after 5 s (`LATE_MS`); a song that only stands may be older, but takes the hall from no other page then. The page measures all this on the wall clock (`dom::wall_now`): `performance.now()` stands on some devices while they sleep, and a press of before would look new. The page asks for silence until the hub says it is silent: over the socket, and by a request at once and again every 3 s (`/api/review/hall/hush`, `insist`; a 401 is no answer), also once the page is left. A page that is hidden, leaves, or was not heard yet since it was seen again keeps in its tab the number that ends its song, and the program's next page there sends that end (`settle`); a page in use keeps none, as "Duplicate tab" copies it. A closed socket ends nothing by itself, the next may be there within the second; a login that ends does (`HallMsg::Barred`).
- **A change here is judged by `tests/it/hall_page.rs`**: the hub's rule and the page's key as they are, over a link that stalls and drops, with sleep, reloads, crashes and hub restarts, two thousand random runs in 5 s. It found what three reviews by reading had not. After a change run it once with many more seeds (`(0..2_000)` → 40,000 takes about a minute and a half). It models the glue (`Hall::change`, `insist`), so what is wrong only there it cannot see: `review-hall.spec.ts` can (a pause whose request looked at the state before it was set, #344).
- **A muted PA is not silence:** the ceiling's loudspeakers are fed before the PA's mute, so the page says `PA is muted · hold MUTED to open it`, never that nothing is heard.
- **The line on `NOW`** is where the PA's own strip stood in the recording (`StripView`'s `stood`): the owner sets the hall as loud as that day by it. In an empty hall that is too loud (24.12.2026), so the page only shows it and moves nothing.
- **Its tests:** `POST /hub/review {"on": true, "hall": true}` with the master host on the site `hall`; the hub needs 8 s after its start before it calls the hall quiet.

## The files

The types are `fohmixer_proto::review`; read and write them through serde, never by hand. Every time is ms since the file's start unless it says UTC, every place is beats of the songs' set's arrangement, a volume is Live's own 0 to 1 (`fohmixer_proto` has the dB curve), a mute a bool; `null` is "not known" (its Live went away: all of that set's values are `null` until it is back).

- `<name>.opus`: Ogg Opus, 48 kHz stereo, 20 ms packets, a page a second; a player leaves out its first `PRE_SKIP` samples (120, `opus_file.rs`: what the shared encoder is late by, #325). The sound of the tapped track **before its own fader and mute**.
- `<name>.jsonl`: the history. `<name>` is `song-YYYY-MM-DD-HHMMSSmmm`, the start in UTC.
- `recordings.jsonl`: the index, a line a finished file. The file being written is not in it; it is in `/api/status` `review`. A file no sound ever came for is deleted, it is in no index.

**An index line** (`Recording`): `{"day":"2026-12-27","file":"song-2026-12-27-091500123","song":{"number":12,"name":"First Song","start":64.0},"started_ms":1798362900123,"len_ms":241020,"bytes":4100000,"lead_ms":320,"holes":1,"hole_ms":1000,"dropped":0,"ended":"next_song"}`

- `day` and `file` are UTC, `started_ms` is UTC ms: turn them into local time for people.
- `ended`: `next_song`, `no_song` (5 minutes without one), `full` (3 hours; the song goes on in the next file), `hub_stopped`, `cut_off` (the hub went down or the disk refused the rest; the line comes at the hub's next start, or once the disk works, and has no `lead_ms`, `holes`, `hole_ms`, `dropped`: nobody counted them).
- `lead_ms`: silence before the first sound (the rack is switched on first), no hole. `holes`/`hole_ms`: 100 ms or more lost, silence stands there; the file's last second counts only a stream that stopped a second or more before the end (less is silence too, but no hole: that sound may only be late and is in the next file). `dropped`: packets a full queue lost or that were too many for the clock.

**The history's first line** (`ReviewHead`): `{"v":1,"hub":"2.2.0","started_ms":…,"song":{…},"mark":{…},"path":[{"instance":"band","track":"To Hall","volume":0.85,"mute":false},…],"tap":1,"strips":[{"instance":"band","track":"Vox 1","label":"VOX","kind":"standard","volume":0.7,"mute":false},…]}`

- `path` is the mix's way to the hall in its order, `tap` the place in it of the track recorded. What came to the hall is the sound with the fader and the mute of `path[tap]` **and of every one behind it** applied; those before it are in the sound already.
- `song.start` is the song's first beat; `mark` is the place at 0 ms.

**Every other line** (`ReviewLine`) has `t` and any of these. A last line may be cut off (the hub went down): drop a line that does not parse.

- `c`, the changes since the line before, at most one line a 200 ms, each key's last value: `{"t":4200,"c":[{"strip":0,"p":"volume","v":0.72,"by":"page 3"},{"path":2,"p":"mute","v":true,"by":"live"}]}`. `strip` counts in the last list of strips, `path` in the head's.
- `by`: `page <client>` (a tablet; the number changes with every reload), `rule:reverb`, `rule:scenes`, `rule:stage_aut`, or `live` (its automation, the mouse). So a gesture is a run of one key's lines with the same `page`/`rule`, and `live` is never a gesture.
- `strips`: the layout or the tracks' names changed: the whole list again, with its whole state; later `strip` numbers count in this one.
- `marks`, the places since the line before (`ReviewMark`): `{"t":980,"beat":67.46,"tempo":120.0,"playing":true}`, with `"jump":true` where the set did not play on from the mark before (a jump, a loop), `"beat":null` from where it is not known. `fohmixer_proto::review::position(marks, t)` gives the place at any `t` from the head's `mark` and all of these in their order; never interpolate by hand.
- `rms`, a line of its own: how loud the second that ends at `t` is, dBFS over both channels, before the encoder; `-100.0` is silence; the file's last one may be shorter. For the wave: no decoding.
- `hole_ms`, a line of its own: from `t` on the sound was lost for this long. The lead is no such line.
- `rms` and `hole_ms` are written by the disk's thread, up to about a second behind the others: sort by `t` if the order matters.

## On the PC (the main session's)

The proof of the design: dasio's missed and late blocks with the recording off and on over both Lives, a file of 30 minutes within 0.1 s of the clock, a fader moved and heard at the same moment, the place of a known bar against the band's Live, 🎧 on and off without a hole, `/api/status` `review` after it.

Of the hall (#344), first silent (the PA's way muted): the `hall` records of a song played, paused, jumped and ended, the clip's `playing_position` after a jump against the page's time, the slot empty afterwards (the last file stays in the recordings' `hall` folder until the next song or start), dasio's blocks over a long song; then aloud.
