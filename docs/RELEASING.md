# Releasing

Releases are built and published by CI only (`.github/workflows/release.yml`). Run the workflow
from the Actions tab with the version, the preferred path because it builds on `main` and seeds
the shared build cache:

```bash
gh workflow run release.yml -f version=1.0.0
```

Pushing a `v*` tag also works as a fallback. A tag run can read the cache saved by a dispatch but
cannot save one.

The workflow writes the version into `package.json`, `src-tauri/Cargo.toml` and
`tauri.conf.json`, so they cannot disagree, then builds the MSI and NSIS installers, signs the
updater bundles, writes the release body from merged pull requests and the mainline commits
(`scripts/release-notes.ps1`), publishes the GitHub release and uploads `latest.json` (the
manifest the in-app updater reads). The installers carry `libmpv-2.dll` beside the executable,
so playback works offline.

## One-time setup

The workflow signs with a minisign key that has to match `plugins.updater.pubkey` in
`src-tauri/tauri.conf.json`. Add the private key as a repository secret:

```bash
gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/.tauri/duvy.key
```

`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` is only needed if the key has a password. Keep the key safe:
lose it and every install already in the wild can no longer verify updates.

There is no telemetry or analytics in any build, so no reporting variables need configuring.

## Cloud auth broker (optional)

Cloud sign-in defaults to a direct loopback flow and needs no server. The hosted broker in
`auth-server/` is opt-in: if a release is going to point users at it, deploy it first
(follow `auth-server/README.md`; it needs the Google web client credentials and an
`OAUTH_REDIRECT_URL` matching its deployed host) and only then set it as the default.
The signing secret lives in the protected `release` environment, not just as a plain
repository secret.

## Local builds

The installer takes `src-tauri/libmpv/libmpv-2.dll` and places it next to the executable. Run
`scripts/fetch-libmpv.ps1` before a local build; the file is not committed.

A local `bun run tauri build` still works for smoke tests, but it needs the same key
(`TAURI_SIGNING_PRIVATE_KEY_PATH`) and its artifacts are never published.
