# duvy-rune conventions

Native rewrite of Duvy in Rust + Rune (no Tauri, no WebView).

- Reference clone of Rune: `C:\Users\suman\.local\share\opencode\files\reference\rune` (dev rev e821b30).
- Original app for look/behavior reference: repo root (`src/`, `src-tauri/`).
- `crates/duvy-core`: portable backend, no UI dependencies.
- `crates/duvy-app`: Rune UI. Views own one file each under `src/views/`.

## Toolchain

Rust 1.99.1 is used through `duvy-rune/.cargo/config.toml` (`build.rustc`). Rune is pinned in the workspace Cargo.toml.

## App architecture

- `state.rs`: `App` holds route, back stack, theme, toasts, confirm and one state struct per view.
- `route.rs`: the Route enum and SettingsSection.
- `views/mod.rs`: `root()` picks onboarding, player or the shell.
- `views/shell.rs`: top bar (88pt), routed page, footer, in a vertical scroll.
- Each view module exports `pub struct XState` (Default) and `pub fn view(s: &App, cx: &mut Cx<App>, ...) -> El`.

## Shared components

`components/ui.rs`: `button`, `icon_button`, `pill`, `card`, `section_head`, `empty`, `input`, `switch`, `toasts`, `ButtonKind`.
`components/media.rs`: `poster_card`, `continue_card`, `rail`, `hero`.
`components/icons.rs`: `IconName` (47 variants), `icon(name, size)`, `logo_mark(size)`.

Use these instead of re-inventing primitives. If a shared component needs a new capability, add it in your own view file first; only edit shared files if your assignment says you own them.

## Design tokens

`theme.rs`: `Theme` (bg, bg_2, surface, surface_2, line, line_strong, text, muted, faint, accent, accent_ink, good, warn, danger), `Accent`, `RADIUS_LG/RADIUS/RADIUS_SM/PILL`, `NAV_H`, `PAGE_MAX`.

## Rules

- Never edit another agent's file. Shared files (main.rs, state.rs, route.rs, views/mod.rs, views/shell.rs, components/mod.rs, Cargo.toml) are coordinator-owned.
- Keep the original look: same colors, spacing, type scale, layout structure from `src/styles.css`.
- No dead controls: every button/tab/toggle must do something.
- Verify with `cargo check -p duvy-app` from `duvy-rune`, and render a scene headlessly when useful: `cargo run -p duvy-app -- --snap target/<name>.png`.
