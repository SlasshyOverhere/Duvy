# Duvy

A lightweight desktop media hub for Windows: addons, library and playback in one fast window.

[![CI](https://github.com/SlasshyOverhere/Duvy/actions/workflows/ci.yml/badge.svg)](https://github.com/SlasshyOverhere/Duvy/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

> **Independent.** Duvy is an independent project. It is not affiliated with Trakt,
> Jellyfin, Emby, any debrid provider, or any addon author. See [NOTICE](NOTICE).

![Duvy home screen](docs/home.jpg)

## Why this exists

Most desktop media hubs run the whole app, player included, on one runtime. Duvy keeps the video
path native:

- **Playback is in-process.** libmpv decodes with `hwdec=auto-safe` and paints into the app
  window, with a transparent web layer above it for the controls. There is no player process and
  no video through the WebView, so a large remux cannot stall the interface.
- **Rust owns I/O and parsing.** Streams are ranked in a tested native module, and addon catalogs,
  search, streams and subtitles fan out on parallel Tokio tasks.
- **One local SQLite file in WAL mode** holds addons, library, progress and settings, while
  credentials go to Windows Credential Manager through the OS keyring. No account is required.
  There is no telemetry, analytics or crash reporting in any build; diagnostics stay on this
  machine in `playback.log`.

## What it does

- Addon protocol browsing, global search, details with cast, studios and franchise rails, person
  pages, and a stream picker that ranks quality, size, seeders, cache and HDR.
- Library, Continue Watching, Watched, and resume per episode.
- In-app libmpv playback: hardware decoding, cache buffers, audio/subtitle tracks, subtitle styling
  and delay, intro/outro skipping, seek-bar previews, speed and volume.
- Sources: direct HTTP(S), local files, four debrid providers, and Jellyfin or Emby. Torrent rows
  play through a connected debrid account only.
- Optional TMDB enrichment, IMDb parents guide, Trakt scrobbling, and Nuvio Cloud or Stremio
  account sync; signed updates.
- Four accent themes, settings with grouped navigation and search.
- Cloud (optional): connect Google Drive, index plain videos and ZIP/RAR/TAR/TGZ/7z archives,
  direct links and downloads in a separate section with its own library, resume (93%) and
  smart collections. Local folders can be tracked instead of (or besides) Drive: a season
  ZIP on disk indexes from its tail alone and stored episodes stream in place, with no
  unzipping. See `docs/CLOUD.md`. Cloud enrichment also has a built-in
  TMDB key fallback, so it works with no key at all.

Status per feature, including what is narrower or not built, is in
[docs/FEATURES.md](docs/FEATURES.md). Planned work is in [docs/ROADMAP.md](docs/ROADMAP.md).

## Requirements

- Windows 10 or 11, x64, with WebView2 (preinstalled on Windows 11)
- [Rust](https://rustup.rs) 1.85 or newer
- [Bun](https://bun.sh) 1.2 or newer

Playback runs on libmpv loaded into the app process. The import library and the runtime DLL live
in `src-tauri/libmpv/`, which is not committed; `bun run app` fetches them once per checkout, or
run the script yourself:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/fetch-libmpv.ps1
```

Installers bundle `libmpv-2.dll` next to the executable, so a released app needs no download and
no separate player install. The bundled build's license is a shipping decision: see
[NOTICE](NOTICE).

## Setup

```bash
bun install
bun run app        # desktop app (Tauri dev)
bun run dev        # Vite only, with an in-browser mock backend
```

The first launch shows onboarding; playback is ready as soon as the app opens. Development builds
use the `app.duvy.desktop.dev` identifier, so their database lives beside, not inside, a
production install.

## Checks

```bash
bun run check      # tsc --noEmit
bun run build      # tsc && vite build
bun run test       # player HUD, regression and cloud checks
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

CI runs all of these on Windows, plus a self-test of the libmpv fetch and release-notes scripts.
Interactive playback and third-party services are not covered by automated tests.

## Bring your own content

Duvy ships no media, no catalogs, no addons and no scrapers. Everything comes from addon URLs you
add, servers you connect, or files you open:

- **Metadata and catalogs:** Cinemeta is installed on first launch; add more from the Addons panel.
- **Streams:** an addon returning HTTP(S) links, magnets or info hashes. A magnet or info hash is
  resolved by a connected debrid account; with none connected the row is reported as unplayable.
- **Local scrapers:** Nuvio-format plugin repositories (Settings → Addons → Local scrapers).
  Their JavaScript runs on this device in a worker sandbox and returns direct links, with any
  playback headers applied by the player. The same repository URLs work in Nuvio; see
  [docs/SCRAPERS.md](docs/SCRAPERS.md). (CloudStream `.cs3` support is in tree but currently
  disabled.)
- **Cloud playback** resolves its own library through a loopback-only proxy on an ephemeral
  port; the player itself stays in-process.
- **Optional keys and accounts:** TMDB, a debrid provider, Trakt, a Nuvio Cloud account or a
  Stremio account. Each uses that provider's backend and may break without notice.

Addon support follows the documented protocol: `manifest.json`, `/catalog/{type}/{id}`, `/meta`,
`/stream`, `/subtitles`, including `skip`/`search` extras and `tt123:1:2` episode ids.

You are responsible for the addons, servers, accounts and sources you configure, and for
complying with the law and the terms of those services where you live. Duvy runs no torrent engine
and never joins a swarm, so playing a torrent source does not expose your address to peers. Debrid
accounts have their own terms.

## Privacy and local data

- Everything is stored locally in one SQLite file. There is no telemetry, analytics or crash
  reporting in any build. Diagnostics stay on this machine: Settings, Privacy shows the local
  `playback.log` and nothing leaves the device.
- Credentials are written to Windows Credential Manager, not to the database, so a copied
  `duvy.db` carries no secret values.
- Network requests go to the addons and services you configure, plus IntroDB for skip markers,
  IMDb for the parents guide, GitHub for the update feed, TMDB through Duvy's built-in proxy (or your own key),
and Google Drive (plus the optional
  sign-in broker in `auth-server/`) for Cloud. Nothing about usage,
  playback or failures is sent anywhere.
- Data lives in `%APPDATA%\app.duvy.desktop`: `duvy.db`, `mpv.log` and `playback.log`. Seek-bar
  preview frames go to the system temp directory. Cloud downloads go to a `downloads`
  folder there, and the archive cache lives under `%LOCALAPPDATA%\Duvy\cloud-cache`.
  Delete the database to reset the app.

What stays local, and how credentials are kept out of logs, is described in
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#privacy-and-trust-boundaries).

## Project layout

```
src/            React + TypeScript UI: views, components, typed bridge, store
src-tauri/src/  Rust core: addons, streams, metadata, player, sources, sync, db, commands
scripts/        libmpv fetch and the check suites
docs/           architecture, features, roadmap, releasing
```

The module-by-module breakdown is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Releasing

Releases are built and published by CI only: dispatch the release workflow with a version (or
push a `v*` tag) and it builds and publishes the installers and `latest.json`, signing the updater
bundles so in-app updates verify. The installers themselves carry no Authenticode signature. Setup
and the signing key are covered in [docs/RELEASING.md](docs/RELEASING.md).

## Contributing

Issues and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) for the setup,
checks and commit conventions, and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) for the ground rules.
Security problems go through [SECURITY.md](SECURITY.md), not the public issue tracker.

## License

MIT for this repository's code. Duvy is an independent implementation; no third-party client
code is included here.

Installers bundle a Windows build of libmpv, which also contains FFmpeg, libplacebo and other
libraries, each under its own license. The build fetched by `scripts/fetch-libmpv.ps1` is
GPL-2.0-or-later; shipping it inside a closed-source installer requires either a libmpv built with
`--enable-lgpl` or GPL compliance for the distributed work. See [NOTICE](NOTICE) for the exact
disclosure and licenses.

Metadata is provided by the addons you install and, optionally, TMDB. This product uses the TMDB
API but is not endorsed or certified by TMDB.
