# Duvy (Rune)

The native rewrite of Duvy: Rust + [Rune](https://github.com/anomalyco/rune), with no Tauri
and no WebView. The original Tauri app at the repository root stays as the reference until
this one reaches parity.

## Layout

```
crates/duvy-core   portable backend: SQLite store, addon protocol, metadata,
                   sources, accounts, playback progress. No UI dependencies.
crates/duvy-app    the Rune UI: shell, views, shared components, native player.
```

`duvy-core` opens the same `duvy.db` schema the Tauri app uses, so an existing install's
library, addons, progress and settings carry over. Debug builds use the
`app.duvy.desktop.dev` data directory so they never touch a real install.

## Run

```powershell
cargo run -p duvy-app
```

The first build compiles Rune and its GPU stack (several minutes).

## Headless checks

Every screen is a named scene, rendered to PNG without a window:

```powershell
cargo run -p duvy-app -- --snap target/home.png --scene home
cargo run -p duvy-app -- --tree target/tree.json --scene settings
scripts\snap-all.ps1   # every scene into target\snaps
```

## Checks

```powershell
cargo check -p duvy-app
cargo test -p duvy-core
cargo test -p duvy-app
```

## Toolchain

Rune's `dev` revision is pinned in `Cargo.toml` together with every `[patch.crates-io]`
entry at the same rev. The workspace `.cargo/config.toml` points cargo at the local
Rust 1.99.1 install because Rune requires a newer compiler than the system default.
