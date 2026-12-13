# Features

What works in Duvy 0.1.18 beta, and where each area stops. This is a per-area snapshot, not
a delivery promise. Planned work lives in [`ROADMAP.md`](./ROADMAP.md).

Legend: **Done** works in the beta · **Partial** works but is narrower · **Planned** not built.

## Browsing

| Capability | Status | Notes |
| --- | --- | --- |
| Catalog browsing | **Done** | Home rows from installed addons, drag-to-scroll, auto-rotating art-led hero; no dedicated Discover browser |
| Global search | **Done** | Every addon with a `search` extra, plus TMDB (built-in proxy by default; a user key overrides it); addon results stream in |
| Recent searches | **Done** | Last eight, deduped, clickable and removable |
| Title details | **Done** | Artwork and title logos, ratings, cast photos, trailer cards, similar titles, plus studio (film) or network (show) and the film's franchise rail |
| Episode browser | **Done** | Season tabs, a draggable episode rail, per-episode progress and right-click watched actions |
| Person pages | **Done** | Portrait, birth and death dates, birthplace, biography and Popular / Latest / Upcoming rails; opened from a cast card and cached for a revisit. Works key-less through the built-in TMDB proxy |
| Addon protocol | **Done** | Catalog, meta, stream and subtitle endpoints; install, remove, enable, disable |
| Addon management | **Partial** | Reorder, manifest refresh and a Configure button from `behaviorHints`; a user-installed addon can be switched off without being removed, and a switched-off addon is never asked. Cinemeta is the built-in default and has no switch. No permissions, collections or per-catalog toggles |
| Stream picker | **Done** | Quality, size, seeds, cached, HDR, languages, addon filter, size-first or addon-order sorting, copy link and open in browser; no presets or regex autoplay |
| Library | **Done** | Toggle from any title, filters, local SQLite |
| Continue watching | **Done** | One row per title, per-episode resume, updates live |
| Resume and autoplay next | **Done** | Configurable, uses the best playable source |
| Keyboard shortcuts | **Partial** | Search shortcuts, dialog dismissal and player keys; no gamepad or full map |
| Themes | **Partial** | Four accent palettes and reduce motion; no custom theme editor |
| Settings search | **Done** | Grouped navigation plus a search field over every section |
| App icons | **Planned** | Single built-in icon set |
| Translations | **Planned** | English only; the audio and subtitle language pickers are not UI translations |

## Playback

| Capability | Status | Notes |
| --- | --- | --- |
| Video engine | **Done** | libmpv in-process paints into the app window behind a transparent web layer on Windows; own window elsewhere |
| Hardware decoding | **Done** | `hwdec=auto-safe`, toggleable |
| Audio/subtitle tracks | **Done** | Read from mpv and switchable from the player console |
| External subtitles | **Done** | Addon tracks and a local file picker; the choice is remembered per episode |
| Subtitle styling | **Partial** | Size, bold, colour, outline colour, background opacity, position and delay, persisted; ASS tracks keep their own styling until edited. No custom font, outline width or render scale |
| Subtitle delay | **Done** | ±60s in 0.1s steps, applied to mpv and remembered with the rest of the style |
| Subtitle auto-sync | **Planned** | No analysis or automatic offset |
| Cache buffers | **Done** | Forward and backward demuxer buffers in seconds, minutes or megabytes from Settings |
| Speed, volume, seek | **Done** | Player console controls; volume is applied immediately |
| In-player overlay | **Done** | Custom HUD with track, subtitle, skip and style panels, hidden by an idle watchdog; `I` opens a stream info panel and a paused picture shows the title, source, runtime and synopsis |
| Start screen | **Done** | Backdrop and title logo while the source resolves, then the first frame |
| Seek-bar previews | **Done** | Frame previews from a scratch in-process libmpv |
| Skip recap/intro/outro | **Partial** | Community markers (recap, intro, outro) plus manual per-show overrides; a labelled button also skips credits and lands on a post-credits scene. No auto-skip |
| Parents guide | **Done** | IMDb parents guide for the title as the picture starts: nudity, violence, profanity, alcohol and frightening with a severity meter, shown once; no setting and no other guide source |
| Video fit modes | **Done** | Fit, fill and stretch, remembered between sessions |
| Watch party | **Planned** | Needs a sync backend |

## Sources

| Capability | Status | Notes |
| --- | --- | --- |
| Direct HTTP streams | **Done** | Plays anything mpv can fetch |
| Local files | **Done** | Settings -> Playback -> Open a video file |
| P2P / torrent streaming | **Removed** | No local engine. Torrent rows play through a debrid account only |
| Debrid | **Done** | Real-Debrid, AllDebrid, Premiumize and TorBox keys; link unrestricting; torrent packs play the requested file; no debrid cloud browser (the Drive Cloud section is separate) or rule engine |
| Media servers (Jellyfin, Emby) | **Done** | Sign-in, library browse, artwork and direct playback; progress stays local |
| Cloud (Google Drive) | **Done** | Optional section: Drive connect (direct loopback sign-in, broker opt-in), tracked folders, plain videos and ZIP/RAR/TAR/TGZ/7z archives, direct-link libraries, downloads, smart collections and delete-from-Drive; resume at 93%. Tracked local folders (Cloud settings) index plain videos and archives on disk the same way; matched copies appear in the main source picker beside Drive copies |
| Downloads (Cloud) | **Done** | Drive and direct-link files download to a local folder with progress, cancel and per-job cleanup |
| Downloads / offline (main-app streams) | **Planned** | Nothing is stored on disk for offline playback of addon streams yet (see ROADMAP DL-01) |

## Integrations

| Capability | Status | Notes |
| --- | --- | --- |
| TMDB | **Done** | Optional key; discovery rows, search, artwork, cast. Cloud enrichment has a built-in key fallback, so it works key-less |
| Trakt | **Done** | User-supplied API app, device-code auth, scrobbling, watched/progress sync |
| Nuvio Cloud sync | **Done (best effort)** | Email and password sign-in to the Nuvio backend: profiles, watch progress, watched items, library and addons, merged by timestamp; addons are pull-only and deletions are not pushed |
| Stremio sync | **Done (best effort)** | Account sign-in over `api.strem.io`: addons and library pulled and pushed, deduped by manifest URL; only the latest watched episode is imported |
| Profiles | **Partial** | Only Nuvio Cloud profile selection; no local profiles or PIN |
| Simkl | **Planned** | Not built |
| MDBList | **Planned** | Not built |
| Notifications | **Partial** | Desktop notification for new releases, plus in-app Cloud notifications (bell) for background indexing results; no notification service or per-event controls |
| Diagnostics | **Done** | Local `playback.log` only, shown in Settings, Privacy; there is no telemetry or crash reporting in any build |
| Discord rich presence | **Planned** | Not built |
| Plugin runtime | **Done** | Nuvio-format local scrapers in a worker sandbox (fetch bridged through Rust, cheerio and crypto-js provided). CloudStream `.cs3` support exists in tree (JVM engine in `cs3-host/`) but is currently disabled at install and runtime; see [SCRAPERS.md](SCRAPERS.md) |
| Auto-updater | **Done** | Signed and verified, single channel, launch and 5-minute checks, installs only when asked |

## Platform

| Capability | Status | Notes |
| --- | --- | --- |
| Windows | **Done** | MSI and NSIS built and released by CI (workflow dispatch, then tag); updater bundles are signed, the installers carry no Authenticode signature |
| Player | **Done** | libmpv bundled with the app, no download and no external player |
| macOS / Linux | Untested | CI builds Windows only; libmpv's own window fallback elsewhere |
| Android / iOS / TV | Out of scope | Desktop only |

## Design choices

- **No account required, no bundled content.** Every integration is optional and uses credentials
  the user supplies. There is no telemetry or crash reporting in any build; diagnostics stay
  local in `playback.log`.
- **Rust owns I/O.** Addon fan-out runs in parallel Tokio tasks; the UI never parses stream
  strings.
- **libmpv is linked in, not spawned.** Video decodes in-process and paints into the app window's
  client area while the web layer above it renders transparent. The UI stays responsive on large
  remuxes and video never travels through the WebView.
- **Local scrapers are opt-in.** Only the open addon protocol runs by default; Nuvio-format
  scraper repositories are installed by the user and execute locally in a sandbox with no DOM,
  filesystem or app access, behind the same guarded HTTP client as addons. The user supplies
  every source either way.
- **No local torrent engine.** Torrent rows are resolved by a debrid account; the app never joins
  a swarm, so it never exposes the user's IP address.
- **The player ships with the app.** libmpv is bundled, so installs stay self-contained and there
  is no first-run download to wait on.
- **Sync is best effort and optional.** Both account integrations use their providers' backends
  with the user's own session, and may break without notice.
