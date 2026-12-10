# Roadmap

Planned work for Duvy, audited November 2026, revised December 2026. Shipped features live in
[`FEATURES.md`](./FEATURES.md); this file is only the work queue.

Effort is a rough single-developer estimate, not a promise:
**S** under a day, **M** 1-3 days, **L** 1-2 weeks, **XL** multi-week or needs a backend.

## Recently shipped

| Change |
| --- |
| Local P2P engine removed: torrent rows now play through a debrid account only |
| Cloud section shipped (PR #50): Drive library, archive indexing, direct links, downloads, smart collections |
| All telemetry, analytics and crash reporting removed; local `playback.log` only |
| Cloud section shipped (PR #50): Drive library, archive indexing, direct links, downloads, smart collections |
| All telemetry, analytics and crash reporting removed; local `playback.log` only |
| Startup, playback and network latency pass: parallel fan-out with budgets, cached settings, merged progress writes, lighter Home |
| Player runs in-process on libmpv; the external `mpv.exe` download is gone |
| Subtitle choice remembered per episode; ASS tracks keep their styling until edited |
| Configurable forward and backward cache buffers |
| Separate dev app data directory |
| First-run onboarding with optional account sign-in |
| Community intro/outro lookup with manual overrides |
| Settings rebuilt with grouped navigation and search |
| Account sync with addon dedupe |
| Debrid torrent packs play the requested file |
| Subtitle delay widened to ±60 s; volume to 200 % and remembered; `J` / `L` seek |
| `posterShape` honoured on poster cards |
| Recent searches: last 8, deduped, clickable, removable, clearable |
| Stream drawer remembers the addon filter; per-row copy-link and open-in-browser |
| Addon reorder, manifest refresh and a Configure button from `behaviorHints` |
| Opt-in crash reports with scrubbed events, a masked replay and a local `playback.log` |
| Player chrome hides on an idle watchdog; source lists sort by file size or addon order |
| Person pages with biography and Popular / Latest / Upcoming rails, opened from a cast card |
| Studio, network and franchise sections on details, with draggable episode and cast rails |
| IMDb parents guide card with a severity meter as playback starts |
| Post-credits scene handling: skip labels for intro, outro, credits and post-credits |
| Stream info panel (`I`) with resolution, frame rate, codec, HDR and source facts |
| Fit, fill and stretch video modes, remembered across sessions |
| Wheel volume; title art and runtime on poster and continue-card hover |
| Nuvio Cloud and Stremio sync hardened: base URLs validated before credentials are sent, guarded DNS and redirects, one sync pass at a time |
| One title identity across TMDB and IMDb ids, with catch-up marking up to an episode |

## Start here

The five highest value-per-effort items, in order:

1. **DL-01 downloads + offline** (main-app streams) - the biggest real capability hole. Cloud downloads already shipped.
2. **PF-01 profiles + PIN** - every per-profile feature is blocked behind it.
3. **PL-01 subtitle auto-sync + PL-07 next-episode rules** - the player polish users still feel.
4. **RG-07 deep links + RG-08 window restore** - small, and they unblock party and trailer links.
5. **SP-13 real cached status** - the cache-check command exists and nothing calls it.

## Playback

| # | Gap | What is missing | Effort | Notes |
| --- | --- | --- | --- | --- |
| PL-01 | Subtitle auto-sync | Retiming cues against embedded audio (timeline retime, aggressive/passive mode, "synced" state) | XL | Needs audio fingerprinting or a timing service |
| PL-02 | Subtitle language policy | Preferred + secondary language, forced-only, strip SDH, preferred-only filter | M | One subtitle and one audio language string today |
| PL-03 | Subtitle style depth | Outline width, render scale, font choice | S | Size, bold, colour, outline colour, background, position and delay shipped; ASS tracks keep their own styling until edited |
| PL-04 | Skip providers (rest) | AniSkip / AnimeSkip lookup, id resolution (MAL, Kitsu), provider priority | M | Community lookup shipped for IMDb movies and episodes; manual markers still win |
| PL-05 | Skip button ring | A progress ring on the labelled skip button | S | Labelled button, one-click skip and post-credits landing shipped |
| PL-06 | Auto-skip toggles | Per-type auto-skip, so recap or intro can pass without a click | M | All five segments (recap, intro, outro, credits, post-credits) are recognised; every skip is a click |
| PL-07 | Next-episode rules | Threshold modes (percent or minutes), auto-select timeout, preload next source, binge-group match | L | Hard-coded 45 s lead; resolves only after the current episode ends |
| PL-08 | Next-episode card states | finding / failed / unaired, blurred thumb, manual dismiss | M | Plain label today |
| PL-13 | External player handoff | System player, forward subtitle + skip segments, return progress | L | |
| PL-14 | Desktop picture-in-picture | Always-on-top, aspect-locked mini window | L | mpv paints into the main window; needs a second window |
| PL-15 | In-app trailer player | Embedded playback, multiple trailers, letterbox detection, hero trailer | M | Trailer cards open the system browser today |
| PL-17 | Hold-to-boost speed | Momentary multiplier on hold, plus its setting | S | |
| PL-18 | Fullscreen persistence | Remember window/fullscreen mode across sessions | S | Every playback opens windowed |
| PL-19 | mpv decoder tuning | Engine, video output, decoder priority, software-fallback threads, DV7 to HEVC, VOD cache | M | Buffers, `hwdec-codecs=all` and peak detection shipped; the rest is a hardware toggle only |
| PL-20 | HDR passthrough | `target-colorspace-hint`, `vo` fallback chain | S | HDR is detected and tone-mapped, never signalled to the panel |
| PL-21 | Keyboard depth | Source and episode hotkeys, wheel seek | S | Wheel volume, next-episode and stream-info keys shipped |
| PL-23 | Mobile gestures | Touch, double-tap seek, mobile PiP, iOS presets | - | Out of scope, desktop only |

## Sources, streams, debrid, servers

| # | Gap | What is missing | Effort | Notes |
| --- | --- | --- | --- | --- |
| SP-01 | Regex autoplay engine | 12 presets, match target, validation, addon allow-list, source scope, selection timeout, manual mode | L | `pickSource` prefers the playing pack and addon, then the last source, then the best ranked; no user rules |
| SP-02 | "Finding source" screen | Full-screen per-addon progress with cancel | S | The drawer shows per-addon progress and retry; no cancel and no full-screen view |
| SP-03 | Reuse-last-link cache | TTL setting, per title | M | Every play re-scrapes |
| SP-04 | Binge-group continuity | `bingeGroup` + filename matching across episodes | M | In-memory same-hash preference only, lost on restart |
| SP-05 | Stream behaviour hints | `bingeGroup` and `filename` shown and used | S | `videoSize` badge shipped; the other hints are parsed and discarded |
| SP-06 | Proxy headers | Honour `proxyHeaders` request/response headers | M | Header-gated streams fail today |
| SP-07 | External-only streams | `externalUrl` rows open in the browser | S | Parsed and carried, but the UI never offers it |
| SP-08 | YouTube streams | `ytId` resolution | M | Parsed then discarded |
| SP-09 | Imported badge rules | URL list import, preview, multiple active sources, badge position and size, addon logo | M | Hard-coded regex today |
| SP-10 | Refresh all sources | One action with a spinner | S | Per-addon retry only |
| SP-11 | Debrid device-code auth | TorBox / Premiumize OAuth flows | M | Key paste only |
| SP-12 | Debrid "resolve with" | Explicit provider choice | S | Fixed array order today |
| SP-13 | Real cached status | Call the existing `check_cache` from the UI | S | `cached` is a string heuristic; the command exists and nothing calls it |
| SP-14 | Instant pre-resolution | Pre-resolve the top N candidates | M | First click can wait out a 30 s poll |
| SP-15 | Debrid result rules | Max results, quality floor, DV/HDR/codec filters, size range, required/excluded tags, languages, release groups | L | |
| SP-16 | Debrid name templates | Custom stream name and description formatting | S | |
| SP-17 | Debrid cloud library | Browse and play cloud items; add-to-cloud list with status and delete | L | |
| SP-23 | Random episode shuffle | Shuffle entry points on details, home, playback | M | Whole feature missing |
| SP-24 | Server as catalog source | Media server rows in Home and Library with TMDB matching | L | Settings-page browser only |
| SP-25 | Server progress writeback | START / PROGRESS / PAUSE / RESUME / STOP sessions | M | Static URLs only |
| SP-26 | Server watched sync | Mark played on the server, import watch state | L | |
| SP-27 | Server resume merge | Use the server position when newer | S | |
| SP-28 | Server transcode fallback | Audio and subtitle re-request when direct play fails | M | `static=true` is forced |
| SP-29 | Server per-library selection | Enable/disable libraries, re-auth, status, search, multi-server sync | M | |

## Downloads and offline

Cloud (Drive) downloads shipped separately; the rows below are scoped to main-app stream downloads.

| # | Gap | What is missing | Effort | Notes |
| --- | --- | --- | --- | --- |
| DL-01 | Download engine | Queue, pause, resume with HTTP range, retry, cancel, progress | XL | Main-app downloads still missing; Cloud downloads shipped separately |
| DL-02 | Downloads screen | Grouped active / movies / shows | M | |
| DL-03 | Enqueue from stream picker | Per-row download action | S | Blocked by DL-01 |
| DL-04 | Subtitles alongside | Download the chosen subtitle with the video | S | |
| DL-05 | Offline playback | Play a finished download without a network | M | |
| DL-06 | Open downloads folder | Reveal in Explorer | S | |
| DL-07 | Library badge | Unseen downloads indicator | S | |
| DL-08 | Storage location | Choose the download directory | S | |

## Profiles, accounts, sync

| # | Gap | What is missing | Effort | Notes |
| --- | --- | --- | --- | --- |
| PF-01 | Local profiles | Picker, create/rename/delete (max 6), remember-last | L | Only Nuvio Cloud profile chips today |
| PF-02 | Profile avatars | Catalog + custom URL + colour | M | The profile shape carries only id, name and index |
| PF-03 | Profile backgrounds | Per-profile art | S | |
| PF-04 | Profile PIN | Set, change, clear, verify, lockout, offline hash cache | M | No PIN field or enforcement |
| PF-05 | Per-profile isolation | Addons, settings, credentials, plugins scoped per profile | L | Blocked by PF-01; switching currently inherits the other profile's addons |
| PF-06 | Guest account | Anonymous sign-in | S | |
| PF-07 | Device-link login | Code pairing | M | |
| PF-08 | Trakt browser authorize | Bundled client id, callback flow | M | Requires the user to create an API app today |
| PF-09 | Trakt scrobble depth | Completion scrobble at 80 %, seek stop+restart, retries | M | |
| PF-10 | Trakt auto-refresh | Foreground and periodic pull | M | "Sync now" only |
| PF-11 | Trakt CW window | 7-365 days or all history | S | |
| PF-12 | Trakt watchlist + lists | Library tabs, add/remove | L | |
| PF-13 | Trakt library source | Trakt vs local switch | M | |
| PF-14 | Trakt progress source | Provider choice with fallback | M | |
| PF-15 | Trakt related source | Provider rails for more-like-this | S | |
| PF-16 | Trakt comments | With an enable toggle | M | |
| PF-17 | Trakt public lists | Import a list as a catalog source | M | |
| PF-18 | Trakt episode mapping | Absolute / special numbering | M | |
| PF-19 | Trakt resume import | Create entries from `/sync/playback` for unseen titles | S | Only updates existing rows |
| PF-20 | Trakt up-next seeding | Next episode from watched-show snapshots | M | |
| PF-21 | Simkl | Auth (PIN + PKCE), delta sync, scrobbles, anime id preference, anime fallback | XL | Whole integration |
| PF-22 | MDBList | Auth, ratings providers, lists as library tabs, progress sync | XL | Whole integration |
| PF-23 | Settings cloud sync | Theme, player, poster, CW, Trakt settings per profile | L | All machine-local |
| PF-24 | Collections cloud sync | Depends on CL-01 | M | |
| PF-25 | Media server cloud sync | Server list per account | M | |
| PF-26 | Credential cloud sync | TMDB, debrid, MDBList per profile | M | |
| PF-27 | Addon push to cloud | Local addon edits reaching other devices | M | Nuvio addons are pull-only; Stremio pushes the merged union |
| PF-28 | Delta sync + tombstones | Cursors, deletions propagating | L | Full pull every time; deletions never leave the device |
| PF-29 | Conflict resolution | Dirty-key set, per-source snapshot, preserve unsynced local edits | L | Plain timestamp LWW today |
| PF-30 | Bulk watched editing | Season, series, multi-select, unwatch push-back | M | Single-item toggle works |

## Addons, catalogs, library, details

| # | Gap | What is missing | Effort | Notes |
| --- | --- | --- | --- | --- |
| AD-01 | Plugin runtime | Sandboxed script host, fetch, DOM/cheerio bridge, crypto, timers, per-plugin settings forms | XL | Whole subsystem; addon protocol only today |
| AD-02 | Plugin repositories | Add repo, 6 h refresh, delete, per-scraper enable, global toggle | L | |
| AD-03 | Local addon install | File or zip on disk | M | New work, not part of the protocol |
| AD-04 | Addon overview card | Counts of addons, active, catalogs | S | |
| CT-01 | Discover screen | Addon catalogs by type, catalog and genre, with pagination and a persisted selection | L | Backend `catalog` exists and is dead code |
| CT-02 | Catalog genre arg | Pass the `genre` extra through | S | Unreachable today |
| CT-03 | "See all" per row | Paginated grid with scroll restore | M | `commands.rs::catalog` + `api.catalog` already exist |
| CT-04 | Home row control | Hide, reorder, rename, pin, per-row toggles | L | One total row cap today |
| CT-05 | Hero source selection | Choose up to 2 source rows, or disable the hero | S | Hard-coded to row 0 |
| CT-06 | Upcoming row | Next-up releases | M | |
| CT-07 | Hover previews | Card hover preview and trailer, with sound toggle | L | Needs a preview pipeline |
| CT-08 | Search grouping | Per-catalog results with addon attribution, no 80-item cut | M | Three flat buckets today |
| CT-09 | Library custom lists | Create, rename, delete, privacy, membership filter | L | One flat list |
| CT-10 | Library sort + layout | 7 sorts (needs a released-date column), layout modes, per-type sections | M | 2 sorts today |
| CT-11 | Library source tabs | Trakt, Simkl, MDBList, servers, cloud | L | Blocked by PF-12 / PF-21 / PF-22 |
| CL-01 | Collections | Folder builder, cover/emoji/shape, addon + TMDB + Trakt sources, discover filters, home rows | XL | Nothing exists in the main library (Cloud-only smart collections/pins shipped) |
| DT-01 | Details section control | Hide and reorder 9 sections | M | |
| DT-02 | Details presentation | Episode card style, blur unwatched, tabbed layout, background mode | M | |
| DT-03 | Season view mode | Poster grid vs text, season posters | S | |
| DT-04 | Company and network pages | Studios and networks are labels, not links | M | Cast cards open a person page |
| DT-05 | Episode stills from TMDB | `videos` is always empty | S | Stills only when an addon supplies them |
| DT-06 | Episode ratings | Field exists, never populated | M | |
| DT-07 | TMDB language | Locale setting and localized art | M | `en-US` hardcoded in 5 places |
| DT-08 | TMDB module toggles | 11 enrichment switches | M | |
| DT-09 | Anime absolute numbering | Season+episode equality breaks absolute-numbered shows | M | |
| DT-10 | Specials order | Sort specials last | S | Sorted first today |
| DT-11 | More-like-this depth | Provider rails, caching, section toggle | M | Genre-only, uncached |

## Shell, settings, theme, i18n

| # | Gap | What is missing | Effort | Notes |
| --- | --- | --- | --- | --- |
| UI-01 | Custom theme editor | Hex accent, solid or 3-stop gradient, derived surfaces, live preview | L | 4 fixed accents today |
| UI-02 | Built-in palettes | 13 palettes that replace background, elevated, card and focus | M | Accents only |
| UI-03 | App icon packs | 6 packs, window + shortcut icon swap, restart flow | M | One static icon set |
| UI-04 | i18n | 26 languages, resource files, locale switching | XL | All strings hardcoded English |
| UI-05 | RTL | `dir` handling for Arabic, Hebrew, Urdu | M | Blocked by UI-04 |
| UI-07 | Navigation layout | Sidebar option alongside the top dock | S | |
| UI-08 | Navigation bar styles | adaptive / expanded / compact / classic, glow toggle, preview | M | |
| UI-09 | Per-profile settings | Theme, language, playback prefs scoped per profile | M | Blocked by PF-01 |
| UI-10 | Poster customization | Card width, radius, hide labels, clearlogo, animated art, card depth | L | |
| UI-11 | Streams display settings | Badge size and position, player badges, background, addon logo | M | |
| UI-12 | Continue watching options | Card style, thumbnails, blur, up-next, sorting | M | |
| UI-13 | Settings sync | Across devices | M | See PF-23 |
| UI-14 | About depth | Licences list, privacy link, credits | S | |
| UI-15 | Cache management | Clear image, metadata and CW caches, with sizes | S | |
| UI-16 | UI scaling | Density and font scale, user zoom | M | |
| UI-17 | Keep-awake outside playback | Inhibit while paused or idle in the UI | S | Only mpv covers it |
| UI-18 | Middle-click autoscroll / precise wheel | Unverified whether WebView2 already does this | S | Test first |

## Watch party (backend epic)

A shared-session backend plus a realtime channel. This is a backend project before it is a client
feature.

| # | Gap | What is missing | Effort | Notes |
| --- | --- | --- | --- | --- |
| WP-01 | Party backend | create, join, preview, heartbeat, update, leave, end, kick, chat, clock, kill-switch | XL | Nothing self-hostable client-side |
| WP-02 | Sync engine | 1.5 s seek threshold, 5 % rate nudge, pause tolerance, buffering gate | L | |
| WP-03 | Presence | Member status and "behind by Xs" | M | |
| WP-04 | Chat | History, dedupe, client ids | M | |
| WP-05 | Host controls | Host-only control mode, kick, end | S | |
| WP-06 | Shared stream | Host hands the playable URL to guests; refuses localhost | M | |
| WP-07 | Companion seat | Second device as remote and chat | M | |

## Platform, updates, release

| # | Gap | What is missing | Effort | Notes |
| --- | --- | --- | --- | --- |
| RG-01 | Update channels | Stable/beta selection | S | Signed updater, skip-version and 5-minute checks shipped; single channel only |
| RG-03 | Delta updates | zsync metadata | M | |
| RG-04 | Crash reporting | Sentry (or equivalent), DSN, opt-out, PII scrubbing | M | Removed: no telemetry or crash reporting ships; re-adding would need explicit opt-in, a DSN/key decision and scrubbing tests |
| RG-06 | Installer signing | Authenticode certificate | M | Updater bundles are signed in CI; the installer itself is unsigned |
| RG-07 | Deep links | `duvy://` registration, launch args, routing to meta / downloads / party | M | Nothing registered |
| RG-08 | Window state restore | Geometry, maximized, fullscreen on relaunch | S | Recreates 1440x920 every launch |
| RG-09 | Discord rich presence | IPC integration | M | |
| RG-10 | Windows renderer choice | OpenGL vs default WebView2 | S | |
| RG-11 | libmpv embedding | Render-API bridge instead of a separate `mpv.exe` on `--wid` | XL | Shipped: playback is in-process libmpv, no external player |
| RG-12 | Linux / macOS builds | Packaging and platform player code | - | Out of scope, Windows-only |

---

## Not planned

Deliberately out of scope. Do not reopen these without a specific reason:

- Addon store browsing, local zip install and an addon permissions screen.
- Light theme and a light/dark/system switch. The app is dark-only.
- Notifications and account deletion beyond the update notification.
- Tray, minimize-to-tray, single instance, always-on-top, media keys, gamepad/TV navigation,
  backup/restore, export and rebindable shortcuts.
- Screenshot, sleep timer and a playback stats graph.
- In-picker sort and a download storage picker. (Storage location is still worth adding on its own
  merits, DL-08.)

## Suggested milestones

1. **Playback polish** - PL-01, PL-03, PL-05, PL-06, PL-08, PL-17, PL-18, PL-20, PL-21.
2. **Sources** - SP-01..03, SP-06..13, SP-23.
3. **Downloads** - DL-01..08.
4. **Profiles** - PF-01..07, then UI-09.
5. **Platform basics** - RG-03, RG-06, RG-07, RG-08.
6. **Tracking** - PF-09..20, then PF-21, PF-22.
7. **Catalog surface** - CT-01..08, DT-01..07.
8. **Localization** - UI-04, UI-05.
9. **Watch party** - WP-01..07, backend first.
10. **Customization** - UI-01, UI-02, UI-10..12.
