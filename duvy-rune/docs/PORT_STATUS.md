# Port status

The native rewrite lives in `duvy-rune/` (Rust + Rune, no Tauri, no WebView).
The original Tauri app at the repository root is untouched and remains the
reference until the rewrite reaches parity.

## Done

- Workspace pinned to Rune `dev` e821b30 with every `[patch.crates-io]` entry at
  the same rev; builds on Windows/DX12 with Rust 1.99.1.
- `duvy-core`: the whole Tauri backend ported with no Tauri, WebView or libmpv
  dependency. SQLite store (same schema and `duvy.db`), settings, secrets,
  addon protocol, stream ranking, metadata, TMDB, parental guide, debrid,
  media servers, skip markers, playback session, Trakt, Nuvio and Stremio sync.
  172 library tests pass (2 live-network tests ignored).
- `duvy-app`: Rune UI shell with the floating dock, routed pages, footer,
  right-click menu, toasts and confirm sheets.
- Views: Home, Search, Details, Person, Library, Watched, Settings (local
  sections + integrations), Onboarding, native Player with video surface, HUD,
  scrub bar, volume, speed, aspect, full screen and keyboard controls.
- Components: Duvy design tokens, 47-icon set, buttons, pills, cards, switches,
  text fields, poster/continue cards, rails, hero, stream drawer, artwork cache.
- `duvy-app` opens `duvy-core` at launch (settings, accent, onboarding state,
  event bus) and keeps its data in `%APPDATA%\app.duvy.desktop.dev` for debug builds.

## Screens

Every screen matches the original Tauri layout: same tokens, type scale,
spacing and composition, with real artwork loaded from the addons.

## In progress

- Subtitle track management and the full player panel set (audio tracks,
  chapters) where Rune's player exposes them.

## Not yet

- Subtitle track management and the full player panel set (audio, subtitle
  styling, chapters, keyboard sheet).
- Update checks (the Tauri updater is intentionally dropped; the Rune app owns
  distribution).
- Removing the original Tauri app from the repository root once parity is
  accepted.

## Checks

```powershell
cargo check -p duvy-app
cargo test -p duvy-core
cargo test -p duvy-app
scripts\snap-all.ps1
```
