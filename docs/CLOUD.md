# Cloud: the SlasshyVault section in Duvy

Status: shipped in 0.1.18 (PR #50). This document is now the as-built record; the plan
sections below describe the original design and are kept for history, with corrections noted
where the shipped code differs.
Sources: SlasshyVault `18c8093` (v3.0.61, 2026-07-22), Duvy `35c0af0` (v0.1.17).

## 1. What Cloud is

Cloud is a self-contained section of Duvy that reproduces SlasshyVault's
Google-Drive-first media library: connect Drive, keep scanning it, index plain videos and
archives, enrich them with metadata, parse episodes out of archive entries, and make all of it
browsable and playable.

Cloud is additive. Duvy's existing Home, Search, Library, Watched, Addons, Debrid, Media servers,
Sync, Settings and Player keep working exactly as they do now. Cloud has its own navigation,
views, Rust modules, SQLite tables, settings and keyring entries. Nothing in an existing Duvy
path changes behavior.

### Decisions locked with the maintainer

| Decision | Choice |
| --- | --- |
| Shape | Separate section named **Cloud**, its own tab/option inside Duvy |
| SlasshyVault behavior | Replicated exactly from the user's point of view |
| Movies | Plain MP4/MKV and other direct video files, not archive-only |
| Archives | Maximum practical format support (ZIP, RAR, TAR, TGZ, 7z, and more through a dispatcher) |
| Playback | Duvy's existing in-process libmpv player |
| Data | Separate Cloud data in the database, never mixed into Duvy's library/progress/watched tables |

## 2. Principles

1. **Additive isolation.** Cloud owns its routes, state, commands, tables, settings and secrets.
   Duvy's existing features are not refactored to make Cloud work.
2. **Behavior parity, adapted internals.** The user-visible outcomes match SlasshyVault. Where
   SlasshyVault's mechanism conflicts with Duvy's stack (external `mpv.exe`, Tauri 1 APIs,
   Tailwind), Cloud reproduces the behavior on Duvy's stack instead of porting the mechanism.
3. **Separate data.** Cloud tables are prefixed `cloud_` and its secrets live under their own
   keyring entries. Duvy's `library`, `progress`, `watched`, `addons` and `settings` are untouched.
4. **Reuse Duvy's infrastructure where it is already better:** the in-process libmpv player, the
   HTTP client and SSRF guards, the OS keyring, the SQLite migration framework, TMDB/Cinemeta
   metadata, the parents guide, notifications and the updater.
5. **No secrets in SQLite or the frontend.** Drive tokens and Cloud API keys go to the OS keyring;
   SQLite stores only a marker.
6. **Format-dispatched archives.** Every archive format is a module behind one interface, so
   adding a format never touches the scanner, the library or the player.
7. **Every long operation is cancellable and observable:** scans, indexing, extraction and
   downloads emit progress events and can be stopped.

## 3. SlasshyVault inventory: what we are replicating

SlasshyVault is a Tauri 1.8 / React 18 / Tailwind 3 / SQLite app at v3.0.61: about 65k lines of
Rust across 39 files, 202 Tauri commands (187 in a single 19k-line `main.rs`), 92 non-test
frontend TS/TSX files (~1.36 MB) and 51 Vitest files.

| Domain | Main modules | Commands | Notes |
| --- | --- | --- | --- |
| App shell, config, tray, updater, logs | `main.rs`, `config.rs`, `log_buffer.rs` | 11 | Tray with Continue Watching, custom GitHub updater, dev console |
| Library + metadata | `database.rs`, `media_manager.rs`, `tmdb.rs`, `cinemeta_api.rs`, `balloonerismm_api.rs`, `imdb_api.rs` | 24 library + 12 metadata | TMDB with Cinemeta/balloonerismm fallback, image cache, fix match |
| Google Drive | `gdrive.rs`, `gdrive_stream_proxy.rs` | 23 | OAuth via hosted Node broker, encrypted tokens, changes API, range streaming |
| Archives | `zip_parser.rs`, `zip_manager.rs`, `archive_manager.rs`, `zip_stream_proxy.rs` | 3 + orchestration | ZIP/TAR/RAR, tail+central-directory indexing, multi-connection range proxy |
| Playback | `mpv_ipc.rs`, `transcoder.rs` | 21 | External `mpv.exe` (Lua progress tracker, PID monitor), VLC, HTML5 + ffmpeg transcoder |
| Downloads and stream cache | `download_manager.rs`, `stream_cache.rs` | 6 + remote cache commands | Parallel range downloads, persistent jobs, background caching |
| Direct links (DDL) | `direct_link_manager.rs` | 9 | Validate URL, index remote ZIP, health, refresh, delete |
| Remote/addon sources | `remote_source.rs`, addon supervisor in `main.rs` | 39 | Stremio stream client, addon binary install/start/watchdog |
| Watch Together + relay | `watch_together.rs`, `watch_together_mpv.rs`, `cf_relay.rs` | 15 | WebSocket rooms, mpv IPC sync, Cloudflare Durable Object relay |
| Stremio addons + debrid | `stremio/*` | 11 | Addon protocol client, JSON stores, 8 debrid providers |
| History, analytics, reminders, watchlist | `database.rs`, `main.rs` | 18 + 10 | Four overlapping progress stores, event log, analytics aggregates, reminders |
| Vendored | `vendor/rar-stream` | - | ~13k lines of RAR parsing/decompression |

## 4. Duvy today: what already exists

| Capability | Duvy state | Where |
| --- | --- | --- |
| Video engine | In-process libmpv, hardware decoding, HDR tone map, custom HUD | `player.rs`, `frame.rs`, `src/views/Player.tsx` |
| Stremio addon client | Full protocol, install/manage, catalog/meta/stream/subtitles | `addons.rs`, `commands.rs`, `src/views/Addons.tsx` |
| Stream aggregation and ranking | Parallel fan-out, deadlines, dedupe, quality/size/seeders/HDR scoring | `commands.rs`, `streams.rs` |
| Debrid | Real-Debrid, AllDebrid, Premiumize, TorBox | `debrid.rs`, `src/views/Debrid.tsx` |
| Media servers | Jellyfin/Emby sign-in, browse, handle-based playback | `servers.rs`, `src/views/settings/MediaServers.tsx` |
| Account sync | Nuvio Cloud, Stremio, Trakt | `nuvio_sync.rs`, `stremio_sync.rs`, `trakt.rs` |
| Library, progress, watched | Local SQLite, continue watching, resume, watched marks | `db.rs`, `src/lib/store.tsx` |
| Metadata | TMDB (+ shared proxy), Cinemeta, IMDb headshots, parents guide | `tmdb.rs`, `meta.rs`, `parental.rs` |
| Secrets | OS keyring, no plaintext fallback | `secret.rs` |
| Updates | Signed updater | `updates.rs` |

| Capability | Duvy state |
| --- | --- |
| Google Drive library, indexing, streaming proxy | Done (Cloud shipped) |
| Archive/ZIP playback | Done (Cloud shipped, all formats) |
| Download manager / offline cache | Done for Cloud (roadmap DL-01 is main-app only) |
| Direct-link library | Done (Cloud shipped) |
| Watch party | None (roadmap WP-01) |
| Reminders, watchlist, calendar, analytics dashboard | None |
| Smart collections, pins | Done for Cloud (shipped) |
| Local addon server / addon binary supervisor | None (Duvy is an HTTP addon client) |
| External player / HTML5 transcoder | None, not needed |

Consequence: Cloud must not duplicate Duvy's addon, debrid, server or sync layers. Those stay
global Duvy features. Cloud is about Drive-indexed content, archives, downloads, direct links and
the SV-adjacent library features.

## 5. Cloud behavior specification

This is the parity contract. Each subsection states the SlasshyVault behavior and how Cloud
implements it.

### 5.1 Connect Google Drive

SlasshyVault: Google is the app's login. OAuth is brokered by a hosted Node server that holds the
client secret; the desktop app opens a loopback listener on `127.0.0.1:8085`, exchanges a nonce,
fetches tokens from the broker, stores them AES-256-GCM encrypted in `gdrive_tokens.json` with a
machine-derived key, refreshes 10 minutes before expiry with single-flight and a background
watchdog, and exposes `unauthenticated | valid | soft_lost` states plus a re-auth banner.

Cloud:

- Google is **not** Duvy's login. Duvy stays usable with no Drive connection. Cloud shows a
  Connect card in its own settings and an empty state elsewhere.
- OAuth is an installed-app flow: authorization-code + PKCE, loopback redirect on an ephemeral
  port (`127.0.0.1:0`), `state` validation, opened through `tauri-plugin-opener`.
- OAuth client decision: a Google **Desktop app** client. Only its client id is used, and it is
  public, so it is embedded as the default and can be overridden in Cloud settings. Direct
  loopback PKCE is the default sign-in. A hosted broker (`auth-server/`) exists and is opt-in
  via a broker URL in Cloud settings (empty = direct); when enabled it holds the web client
  secret server-side and tokens transit it. This reverses the original decision, which had
  dropped the broker.
- Scopes: `https://www.googleapis.com/auth/drive` plus `userinfo.email` for parity with
  SlasshyVault's sharing and deletion features. A read-only variant was considered but did
  not ship. Both are Google restricted scopes: personal use is fine, public distribution needs
  Google verification.
- Tokens go to the keyring entry `cloud.drive`, never to SQLite or the webview. Refresh is
  single-flight, 10 minutes early, with the same watchdog idea; `invalid_grant` moves Cloud into
  a reconnect state instead of silently failing.
- Account card shows email, storage used/total, connect/disconnect, and last scan.
- Deleting Drive files is an admin action kept behind explicit confirmation. Sharing a Drive
  file to an email did not ship.

### 5.2 Tracked folders and continuous scanning

SlasshyVault: the user registers Drive folders (`cloud_folders.folder_id`, `folder_name`,
`auto_scan`, `last_scanned`). A scan recursively lists supported files, retries previously failed
ids, parses names, enriches metadata and inserts rows. A background loop polls Drive `changes.list`
with a persisted page token and applies additions, changes and deletions.

Cloud:

- Same folder registration UI and semantics (`cloud_folders` table).
- Scan triggers: on Cloud startup when a folder is stale, on a schedule, on "Scan now", and when
  a change poll reports new content.
- Change sync uses `changes.list` with a persisted start token per account. An expired token
  triggers a full rescan. Shared drives need their own change scope; if that is unavailable they
  are covered by periodic full scans.
- One scan at a time per folder (scan lock). Files that fail go to `cloud_index_failures` with the
  error and are retried on the next scan.
- The background poll runs every 5 seconds, fixed like SlasshyVault (see 5.11); it is not
  configurable, and it backs off while Drive keeps failing.
- Every scan emits `cloud:scan` progress (folder, files seen, indexed, skipped, failed) and can be
  cancelled.
- Deleting or trashing a file in Drive removes its Cloud rows (and archive children) on the next
  sync. Local rows whose Drive id disappeared are marked and cleaned, not silently resurrected.

### 5.3 What gets indexed

- **Plain videos**: MP4, MKV, WEBM, AVI, MOV, M4V, TS and the other extensions libmpv already
  plays. Filename parsing produces a movie (title + year) or a TV episode (`S01E02`, `1x02`, ...).
- **Archives**: ZIP/ZIP64, RAR, TAR, TAR.GZ/TGZ, 7z and any format added to the dispatcher. Each
  video entry becomes an episode (or a movie if the name parses as one).
- **Metadata**: match the show/movie against TMDB, with Cinemeta and the keyless balloonerismm
  proxy as fallbacks. Cache episode metadata by (series TMDB id, season, episode).
- **Unsupported entries**: encrypted entries without a supplied password, unsupported
  compression, or entries over the size cap are skipped with a stored reason, never silently.

### 5.4 Archive detection and indexing

SlasshyVault: for a ZIP it range-reads the tail (128 KiB), finds the EOCD (ZIP64 aware), reads
the central directory, filters to non-directory video entries that are unencrypted, method 0/8,
under 50 GiB and named `SxxEyy`, then reads each local header to compute the data offset. Caps:
10,000 entries, 256 MiB central directory. Nothing is downloaded.

Cloud keeps the same pipeline behind a format dispatcher:

1. Fetch file metadata (id, name, size, mime) from Drive.
2. Open a `RangeReader`: `Read + Seek` over HTTP ranges with a block cache, so all format
   modules share one remote-access abstraction.
3. Detect the format by magic bytes first, extension second.
4. List entries without downloading the archive when the format allows it.
5. Sanitize every entry path: reject absolute paths, drive letters, UNC prefixes and `..`
   components; normalize separators. This is mandatory for every format.
6. Filter to video entries; record size, method, CRC, compressed size, uncompressed size and the
   payload offset.
7. Parse the episode/movie name, group by show/season, match metadata.
8. Upsert the archive and its child media rows (archive id, entry path, offsets, sizes, CRC,
   method, format).
9. Emit indexing progress and the per-archive skip reasons.

Parity caps are kept: entry count, central-directory size and per-entry size, plus a total
extraction cap. Archive rows are idempotent by (Drive file id, entry path, CRC, size), so a rescan
updates instead of duplicating.

### 5.5 Metadata enrichment and episode parsing

SlasshyVault: title variations, fuzzy similarity scoring with year and popularity weighting,
TMDB search, IMDb id resolution, Cinemeta/balloonerismm fallback, season/episode cache, posters,
stills, cast, overview, air date, ratings, manual Fix Match and series metadata refresh.

Cloud:

- Reuse Duvy's `tmdb.rs` and `meta.rs` for the API surface, and add the SlasshyVault matching
  helpers (normalize title, similarity, title variations, reasonable-match gate) as Cloud code.
- Fallback order: TMDB when available, Cinemeta always, balloonerismm as an optional last resort.
- Each indexed entry stores `tmdb_id`, `imdb_id`, `title`, `year`, `season`, `episode`,
  `episode_title`, `still`, `overview`, `air_date`, `vote_average`.
- Fix Match and "refresh series metadata" are Cloud commands, and only touch Cloud rows.
- Parents guide reuses Duvy's `parental_guide` command.
- Artwork: TMDB/IMDb remote URLs first. A disk image cache is optional later; SlasshyVault cached
  locally, Duvy is remote-first, and Cloud does not need to decide that now.

### 5.6 Playback and streaming

SlasshyVault: for a stored ZIP entry it starts a localhost range proxy (multi-connection prefetch,
disk cache, fresh Drive token per upstream request) and hands the URL to external mpv. For
deflated entries it range-downloads, inflates, CRC-checks and caches the file first. RAR/TAR
either stream stored entries or download and extract. Progress is tracked by a Lua script and a
PID monitor; resume is prompted; completion is 93%.

Cloud, on Duvy's in-process libmpv:

- `player_open` gains one additive branch: a `duvy-cloud://<media-id>` handle is resolved before
  spawning. Resolution picks one of:
  - Drive video file -> start the Drive range proxy (fresh token per upstream request), return
    `http://127.0.0.1:<port>/<session-token>/stream`.
  - Stored archive entry -> start the archive range proxy over the same reader.
  - Compressed/solid entry -> prepare (download, inflate, CRC, cache) with progress, then return
    a local file path.
  - Imported local file -> the path itself.
- The proxy handle lives in Cloud state, is bound to loopback only, uses an unguessable path
  token, and is stopped when playback stops or the app exits.
- `PlaybackSession` gains an optional `cloudId`. When present, `player.rs::persist` writes to
  Cloud tables with SlasshyVault's 93% completion rule instead of Duvy's `progress`/`watched`.
  Sessions started from the main app additionally dual-write Duvy's progress so the title
  appears in the main Continue Watching row. Existing sessions are unchanged.
- Resume prompt, watched marks, next episode and play confirmation are Cloud UI, matching
  SlasshyVault.
- Audio/subtitle tracks come from libmpv as usual. External subtitle search/download did not
  ship in Cloud; addon subtitles stay a Duvy-global feature.
- No transcoder, no VLC, no HTML5 player, no external `mpv.exe`: libmpv already handles every
  format the app opens.

### 5.7 Cloud library UI

Parity with SlasshyVault's information architecture, built from Duvy's design system:

- **Cloud Home**: continue watching, newly added, library stats, quick search.
- **Cloud Library**: Movies / TV / Collections tabs, grid/list toggle, sorting, filters, pins.
- **Show page / Episode browser**: seasons, episode list, watched state, resume, spoiler
  protection, download, context actions.
- **Details panel**: hero art, metadata, cast, parents guide, seasons/episodes, audio/subtitle
  preference pickers, technical details, subtitle search, share, spoiler toggle, refresh
  metadata, Fix Match, play/resume/download.
- **Smart collections**: rule builder (field, operator, value) over Cloud library fields.
- **Command palette**: optional, later.

Cloud does not duplicate Duvy's Home/Search/Library. It has its own Cloud-scoped search.

### 5.8 Downloads

SlasshyVault: persistent download jobs (JSON), parallel ranged chunks from Drive with 8 MiB
chunks and 8 connections, per-chunk token refresh, local copy jobs, cancel/delete/clear, open
target folder, 7-day history pruning and orphan `.part` cleanup. Default target
`Downloads/SlasshyVault`.

Cloud: the same feature with jobs in `cloud_download_jobs` (SQLite, not JSON), progress events,
a Cloud Downloads view, a configurable target directory, cancel/delete/clear/open, and startup
`.part` cleanup. Pause/resume is a natural improvement (Duvy roadmap DL-01 wants it); SlasshyVault
only cancels, so pause/resume is optional parity-plus.

### 5.9 Direct links (DDL)

SlasshyVault: validate a direct URL (HTTPS, reject private IPs, HEAD for size and range support),
index a remote ZIP through range requests, store source + indexed entries, check health, refresh
an expired link after verifying it is the same archive (size + central directory offset/size),
and play through the same proxy.

Cloud: same flow in `cloud_ddl_sources` and child media rows, reusing the Cloud archive parser
and proxy. The UI has add URL, progress, source list, refresh, delete and playback. No Drive auth
is involved; the proxy runs without an auth strategy.

### 5.10 Out of scope (maintainer decision)

Not required in Cloud: watchlist, reminders, calendar, history analytics and Watch Together.
SlasshyVault's playback progress (resume and watched state) is still kept, because it is part of
the library experience; the analytics dashboard and the room-based sync feature are not built.
Downloads are in scope (5.8).

### 5.11 Cloud settings

A Cloud-owned settings surface, separate from Duvy Settings:

- Drive account (connect, disconnect, storage, tracked folders, scan now). The background
  poll runs every 5 seconds, fixed like SlasshyVault; it is not configurable. Past
  notifications live under the bell icon, not in Configure.
- Archive behavior (enabled formats, cache directory, max GB, expiry days, extraction concurrency).
- Playback (resume prompt, completion threshold fixed at 93% for parity, subtitle language,
  preferred audio language, subtitle style defaults).
- Metadata (TMDB key, fallback sources, Fix Match).
- Downloads (directory, history retention).
- About/version/credits.

Duvy's global Settings gain nothing except the Cloud dock entry itself.

### 5.12 Archive support matrix

| Format | List without full download | Stream stored entries | Compressed entries | Password | Multi-volume | Phase |
| --- | --- | --- | --- | --- | --- | --- |
| ZIP / ZIP64 | Yes (tail + central directory) | Yes (range proxy) | Extract to cache (deflate and other methods) | Yes, extract-only | Split ZIP: later | P2 |
| RAR4 / RAR5 | Yes via rar-stream headers | Yes for stored entries | Prepare (solid archives need sequential extraction) | Via `unrar` | Yes via `unrar` when all volumes are reachable | P3 |
| TAR | Sequential header scan, cached | Yes | n/a (stored) | n/a | n/a | P3 |
| TAR.GZ / TGZ | No (must decompress to list) | No | Prepare (decompress) | n/a | n/a | P3 |
| 7z | Header parse via sevenz-rust | Rare (solid blocks) | Prepare | Yes | Where the crate supports it | P3 |
| Single-file gz/bz2/xz | n/a | n/a | Prepare | n/a | n/a | Later |
| ISO and others | - | - | - | - | - | Later via dispatcher |

Honest constraints:

- Streaming is only possible when the archive exposes independent stored entries and the entry's byte range is known. Compressed entries must be materialized; solid archives must be read sequentially.
- Remote solid extraction means downloading (or sequentially range-reading) the archive once. Cloud shows a "Preparing playback" step with bytes, speed, ETA and cancel, and keeps the extracted entry in cache.
- Maximum support is bounded by Rust crates and by the archive's own structure, not by the UI. The dispatcher makes each added format a single module plus tests.

## 6. Architecture

### 6.1 Rust modules

New tree under `src-tauri/src/cloud/` (registered as `mod cloud;` in `lib.rs`):

```
cloud/
  mod.rs          shared types, CloudState, registry, events
  drive.rs        OAuth (PKCE + loopback), token refresh, Drive API client, range reads
  scan.rs         folder tracking, scan lock, indexing pipeline, change sync, failures
  parse.rs        filename and entry parsing, title variations
  enrich.rs       TMDB/Cinemeta matching, episode cache, fix match
  archive/
    mod.rs        format detection, dispatcher traits, assessment
    zip.rs        ZIP/ZIP64 parser, central directory, local headers, extraction
    rar.rs        RAR via rar-stream/unrar
    tar.rs        TAR/TAR.GZ
    sevenz.rs     7z
    entry.rs      path sanitization, entry model, caps
  range.rs        Read + Seek over HTTP ranges with a block cache
  proxy.rs        loopback range proxies (Drive auth, archive entries, disk cache, prefetch)
  cache.rs        content-addressed cache, LRU, expiry, orphan cleanup
  ddl.rs          direct-link validation, indexing, health, refresh
  downloads.rs    download queue and jobs
  library.rs      Cloud library queries, episodes, stats, deletes
```

`AppState` gains one `cloud: CloudState` field holding the Drive client, scan state, proxy
registry, cache config, download manager and watch state. Commands are thin; logic lives in the
modules, matching Duvy's existing style.

### 6.2 Command surface

Every command is prefixed `cloud_` and registered in `lib.rs`, `build.rs` (`COMMANDS`) and
`capabilities/default.json`, exactly like Duvy's existing commands (129 total at ship time:
70 pre-Cloud + 59 Cloud). Groups:

| Group | Representative commands | Approx. count |
| --- | --- | --- |
| Drive/auth | `cloud_drive_status`, `cloud_drive_connect_start`, `cloud_drive_connect_finish`, `cloud_drive_disconnect`, `cloud_drive_account`, `cloud_drive_share` did not ship | 5 |
| Folders/scan | `cloud_folders`, `cloud_add_folder`, `cloud_remove_folder`, `cloud_scan_folder`, `cloud_scan_all`, `cloud_check_changes`, `cloud_scan_status`, `cloud_cancel_scan` | 8 |
| Library | `cloud_library`, `cloud_library_filtered`, `cloud_search`, `cloud_episodes`, `cloud_media_info`, `cloud_recently_added`, `cloud_stats`, `cloud_delete_media`, `cloud_delete_series`, `cloud_fix_match`, `cloud_refresh_series` (the duplicate/sync maintenance tools never shipped a UI and were removed) | 10 |
| Playback | `cloud_update_progress`, `cloud_clear_progress`, `cloud_mark_complete`, `cloud_stop_stream` (`cloud_resume_info` and subtitle search did not ship / were removed) | 4 |
| Archive | none exposed: indexing runs inside scans; cache info/clear ride the settings commands | 0 |
| Downloads | `cloud_downloads_list`, `cloud_download_start`, `cloud_download_cancel`, `cloud_download_delete`, `cloud_download_clear`, `cloud_download_open` | 6 |
| Direct links | `cloud_ddl_validate`, `cloud_ddl_index`, `cloud_ddl_sources`, `cloud_ddl_media`, `cloud_ddl_check`, `cloud_ddl_refresh`, `cloud_ddl_delete` | 7 |

59 Cloud commands shipped in 0.1.18. The list above is representative, not exhaustive;
regenerate it from `build.rs` COMMANDS (the `cloud_*` entries).

### 6.3 Database

Separate `cloud_*` tables in `duvy.db`, added through new append-only migrations (V3 onward) in
`db.rs`. Same-file tables keep one connection, one WAL and one backup story; a separate
`cloud.db` is possible later but not worth the ATTACH complexity now.

```
cloud_folders(id, folder_id UNIQUE, folder_name, auto_scan, last_scanned, created_at)
cloud_index_failures(cloud_file_id PK, file_name, last_error, last_attempt)
cloud_zip_archives(zip_file_id PK, filename, archive_format, file_size_bytes,
                   compression_type, central_dir_offset, central_dir_size,
                   total_entries, video_entries, last_analyzed)
cloud_media(id PK, parent_id, file_path, media_type, title, year, overview, cast_names,
            director, poster_path, season_number, episode_number, episode_title,
            still_path, duration_seconds, resume_position_seconds, last_watched,
            tmdb_id, imdb_id, is_cloud, cloud_file_id, cloud_folder_id,
            archive_format, parent_zip_id, zip_entry_path, zip_local_header_offset,
            zip_data_start_offset, zip_compressed_size, zip_uncompressed_size,
            zip_crc32, zip_compression_method, file_size_bytes, ddl_source_id,
            is_remote_library)
cloud_episode_metadata(id PK, series_tmdb_id, season_number, episode_number,
                       episode_title, overview, still_path, air_date, vote_average,
                       UNIQUE(series_tmdb_id, season_number, episode_number))
cloud_ddl_sources(...)
cloud_download_jobs(...)
cloud_kv(key PK, value)
cloud_notifications(...)
```

`cloud_media` mirrors SlasshyVault's `media` tree deliberately: the section is a replica, and the
existing importer becomes a table copy instead of a lossy identity merge. If a later cleanup
wants normalized `cloud_titles`/`cloud_episodes`, it can happen behind the same commands.

Secrets in the keyring: `cloud.drive` (OAuth tokens) and `cloud.app` (Cloud settings JSON including
the TMDB key).

### 6.4 Frontend

New files under `src/views/cloud/` and `src/lib/cloud/`:

- `views/cloud/CloudShell.tsx` + `cloud.css`: the Cloud frame with its own sidebar (Home,
  Library, Direct Links, Downloads, Settings).
- `CloudHome.tsx`, `CloudLibrary.tsx`, `CloudShow.tsx`, `CloudDetails.tsx` (panel),
  `CloudDirectLinks.tsx`, `CloudDownloads.tsx`, `CloudSettings.tsx`.
- `lib/cloud/store.tsx`: a `CloudProvider` with its own state, boot load and refresh actions,
  mounted only on Cloud routes. It does not touch `useApp()` state.
- `lib/cloud/bridge.ts`: typed `invoke` wrappers and payload readers for `cloud_*` commands.
- `lib/cloud/types.ts`: Cloud DTOs.
- `lib/cloud/format.ts`, `smartCollections.ts`, `archivePlayback.ts`: pure helpers ported from
  SlasshyVault.

Routing: add `{ name: "cloud"; section?: string }` to the `Route` union, `ROUTE_NAMES`,
`validRoute` and `sameRoute`, one lazy import in `App.tsx`, and a Cloud entry in the dock
(`Shell.tsx`). Existing routes are untouched.

### 6.5 Player integration

Additive changes only:

1. `models::PlaybackSession` gains `cloud_id: Option<i64>` (serde default, so old payloads parse).
2. `commands::player_open` resolves `duvy-cloud://<id>` through the Cloud stream resolver,
   analogous to the existing `duvy-srv://` branch.
3. `player.rs::persist` branches: a session with `cloud_id` writes to Cloud tables using the
   93% rule; every other session keeps the current path byte-for-byte.
4. `player_stop` / `player:closed` ask the Cloud state to stop any proxy for that session.
5. Cloud UI passes `start_at` for resume, so Duvy's auto-resume logic is not changed.

Everything else (HUD, subtitles, tracks, speed, volume, fullscreen, skip) is the existing player.

### 6.6 Concurrency and state

- Cloud IPC work runs on Duvy's tokio runtime; SQLite work goes through `db_blocking` and short
  `Db::conn()` scopes, never across an await.
- Scans, extractions and downloads use a bounded semaphore and a cancellation token.
- Proxy sessions are owned per player generation and stopped exactly once.
- The Drive refresh is single-flight with an `AtomicBool`, like SlasshyVault.
- One download queue and one scan per folder; no global "active proxy" singleton (SlasshyVault's
  dead remote proxy had that limitation and it is not replicated).

### 6.7 Security

- Loopback-only proxies, ephemeral ports, unguessable path tokens, short lifetimes.
- Entry paths sanitized for every archive format before touching the filesystem.
- Zip-bomb protection: entry count, per-entry and total extraction caps, CRC verification,
  no symlink or device entries.
- All outbound URLs go through Duvy's `validate_target` and redirect policy; DDL URLs reject
  private ranges; Drive hosts are allowlisted.
- Tokens and full stream URLs never logged; reuse `redact.rs`.
- No credentials in the webview: the frontend only ever sees `duvy-cloud://` handles.

## 7. No data migration

The maintainer decided Cloud replicates SlasshyVault's capabilities, not its data: nothing is
imported from an existing SlasshyVault install. There is no importer, no import tables and no
import UI. An existing library is rebuilt by connecting Drive and scanning it again in Cloud.

## 8. Phased plan

Effort labels follow Duvy's roadmap: S under a day, M 1-3 days, L 1-2 weeks, XL multi-week.

| Phase | Scope | Effort | Exit criteria |
| --- | --- | --- | --- |
| **P0 Foundations** | Cloud route, dock entry, shell/sidebar, CSS; `cloud` Rust module and `AppState.cloud`; first Cloud migration; keyring entries; Google OAuth (PKCE + loopback); Drive client; account card; loopback proxy skeleton; Cloud settings surface | L | Connect/disconnect Drive and see the account inside Cloud; Duvy behaves identically with Cloud never opened; `cargo test` and the script checks pass |
| **P1 Drive library (plain video)** | Folder tracking, scan + changes sync, failures/retries; filename parse; TMDB enrich + episode cache; Cloud Home/Library/Show/Details; playback through `duvy-cloud://`; Cloud progress at 93%; resume prompt; watched marks; history; Cloud search; subtitle search | XL | A Drive folder of MP4/MKV indexes, browses, plays, resumes and marks watched; Duvy's own library is unchanged |
| **P2 ZIP archives** | ZIP parser, remote analysis, entry indexing, per-episode enrich; range proxy with token refresh; store-mode streaming; deflate extraction; cache manager; loading overlay; guide; cache settings | XL | A ZIP of episodes indexes per episode, streams, seeks and resumes; a deflated entry prepares and plays |
| **P3 Maximum archive support** | Format dispatcher; RAR (rar-stream/unrar, multi-volume, password); TAR/TGZ; 7z (password, solid); extraction progress/cancel; security caps | L | The support matrix is covered by tests; solid archives prepare with progress; unsupported cases explain themselves |
| **P4 Downloads + direct links** | Download queue/jobs/view; DDL validate/index/health/refresh/delete; DDL view and playback | L | Download an episode offline and play it; index a direct ZIP URL and stream it |
| **P5 Remaining SV surface** | Smart collections, pins, command palette, tray continue-watching, autostart, duplicate/sync tools | M-L | The parity checklist is fully walked and signed off |
| **P6 Optional polish** | Image cache, beta/nightly surfaces, developer console | M-L | Only if wanted |

Total: multi-month, single developer. P0-P2 deliver the core "watch my Drive" experience; P3-P4
complete the requested SlasshyVault feature set; P5 closes the remaining in-scope surface.
As shipped: P0-P4 done. P5 partially done (smart collections and pins shipped; command
palette, tray and autostart did not). P6 remains optional.

## 9. Risks

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Google OAuth client strategy and scope verification | Users cannot connect without a client id; restricted scopes need verification for distribution | Decide client strategy in P0; PKCE public client; document personal-use setup; optional hosted broker later |
| Drive API quotas and throttling | Slow or failing scans | Changes API instead of rescans, narrow `fields`, bounded concurrency, backoff, failure log and retry |
| Archive streaming performance (multi-connection prefetch, cache, mpv buffering interaction) | Stutter or hangs that only show in real playback | Port SlasshyVault's tuned proxy, add integration tests with a fake range server, tune with libmpv cache settings |
| Solid archives and huge archives | Long prepare step, disk pressure | Sequential extraction with progress/cancel, size caps, explicit "preparing" UI |
| Proxy lifecycle and Windows firewall | Orphaned threads, port conflicts, UAC prompts | Per-session handles, loopback ephemeral port, stop on player close/exit, no fixed port, no UAC |
| Cache growth | Disk fills | Max GB, expiry, LRU, orphan cleanup, disk-full errors surfaced |
| Player progress sink fork | Risk of touching existing playback | One optional session field and one branch in `persist`; existing path unchanged; regression checks cover it |
| Tauri 2 permissions | Commands fail at runtime if unregistered | Duvy's three-place registration (handler, `build.rs`, capabilities) for every command; a test enumerates them |
| Licensing | - | SlasshyVault and Duvy are MIT, same author: keep the copyright notice and add attribution comments in ported files |
| Divergence from Duvy's design | Cloud becomes a second app inside the app | Cloud uses Duvy tokens/components and one CSS file; UI review per phase |

## 10. Open decisions

Settled: OAuth client (public Desktop app id, embedded; broker opt-in, off by default), Cloud
scope (no watchlist, reminders, calendar, history analytics, Watch Together, data import,
command palette, tray or autostart), UI fidelity (Duvy-native styling), archives (ZIP first,
then RAR/TAR/TGZ/7z).

Still open:

1. **Drive scopes**: settled as full `drive` only; the read-only variant did not ship.
2. **Multiple Drive accounts**: one account for parity (recommended) or several.
3. **Image cache**: keep remote artwork URLs (recommended) or replicate SlasshyVault's local cache.

## Appendix A: SlasshyVault module portability

| SlasshyVault module | Verdict | Cloud use |
| --- | --- | --- |
| `database.rs` | Adapt | Schema copied into `cloud_*`; no versioning, so the importer probes capabilities |
| `media_manager.rs` | Adapt | Filename/entry parsing; move to `cloud/parse.rs` |
| `tmdb.rs` | Adapt | Matching helpers; API calls reuse Duvy's `tmdb.rs` |
| `cinemeta_api.rs` | Reuse concept | Duvy's `meta.rs` already covers it |
| `balloonerismm_api.rs` | Optional port | Last-resort keyless fallback |
| `imdb_api.rs` | Drop | Dead service; only an id helper remains |
| `gdrive.rs` | Redesign | PKCE OAuth, keyring tokens, async Drive client |
| `gdrive_stream_proxy.rs` | Adapt | Closest to a direct port; async loopback proxy |
| `zip_parser.rs` | Direct port | Pure parsing, path sanitization |
| `zip_manager.rs` | Adapt | Cache manager ports; Drive analysis becomes generic range reader |
| `archive_manager.rs` | Adapt | Dispatcher; RAR/TAR behind feature modules |
| `zip_stream_proxy.rs` | Adapt | Strip Drive auth into a trait; keep prefetch/cache |
| `remote_stream_proxy.rs` | Drop | Dead code in SlasshyVault |
| `mpv_ipc.rs` | Drop | Duvy embeds libmpv |
| `transcoder.rs` | Drop | HTML5 fallback only |
| `download_manager.rs` | Adapt | SQLite-backed jobs, Duvy events |
| `stream_cache.rs` | Adapt | Cache manager for archive/stream cache |
| `direct_link_manager.rs` | Adapt | Needs the archive parser and proxy |
| `remote_source.rs` | Drop | Duvy's addon client supersedes it |
| `stremio/*` | Partly reuse | Debrid provider shapes for future providers; addon client already in Duvy |
| `watch_together.rs` | Adapt | Fresh protocol; room model and sync ideas |
| `watch_together_mpv.rs` | Drop/Adapt | mpv IPC replaced by `player_control`; drift math ports |
| `cf_relay.rs` | Adapt | Cloudflare deployment calls |
| `config.rs` | Adapt | Cloud settings table + keyring |
| `http_client.rs` | Drop | Duvy's async HTTP layer |
| `log_buffer.rs` | Later | Optional dev console |
| `vendor/rar-stream` | Optional | Only if RAR streaming from ranges is required; `unrar` otherwise |

## Appendix B: Parity checklist

Walk this before declaring Cloud complete. `[x]` means implemented and covered by
Rust or frontend checks; `[~]` means implemented but only verifiable in a live desktop
session with a real Google account.

- [x] Connect, disconnect and reconnect Drive; account and storage shown. (OAuth round trip itself is `[~]`.)
- [x] Register/remove folders; auto-scan, manual scan, change poll, cancel.
- [x] Index plain movie and TV video files; correct metadata and grouping.
- [x] Index a ZIP: per-episode rows, metadata, skipped-entry reasons.
- [x] Stream a stored entry with seeking; prepare and play a deflated entry.
- [x] RAR, TAR, TGZ and 7z indexing and playback.
- [x] Multi-volume and password-protected archives behave or explain why not. (RAR multi-volume is refused with a message; passwords are supported by the extractor, the prompt UI is not built yet.)
- [x] Resume prompt, 93% completion and watched marks.
- [x] Downloads: start, progress, cancel, delete, open folder. (Resume after restart: interrupted jobs are kept; pause/resume is not built.)
- [x] Direct links: validate, index, play, expire, refresh, delete.
- [x] Smart collections and pins.
- [x] Duvy regression: every existing Duvy check passes and no existing screen changed.
- [~] End to end with a real Google account: connect Drive, scan a folder, play a movie and a ZIP episode, in a running desktop build.

Final scope (maintainer): everything from SlasshyVault except watchlist, reminders,
calendar, history analytics, Watch Together and data import. Command palette, tray and
autostart were also dropped.
