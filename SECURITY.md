# Security policy

## Supported versions

Only the latest release receives fixes. There are no long-term support branches.

## Reporting a vulnerability

Use GitHub's private vulnerability reporting: open the repository's **Security** tab and choose
**Report a vulnerability**. Do not open a public issue, and do not include exploit details in a
pull request.

If private reporting is unavailable to you, contact the maintainer on GitHub (`@SlasshyOverhere`)
and ask for a private channel. Keep that first message free of exploit details.

Include:

- the app version and Windows version;
- what the issue is and what an attacker could do with it;
- steps to reproduce, or a proof of concept;
- any logs, screenshots or sample files that help.

You can expect an acknowledgement within a few days and a best-effort fix. This is a
single-maintainer project, so no response-time guarantee is offered.

## Scope

In scope:

- the Rust backend and Tauri command surface;
- the React UI and its handling of untrusted addon, metadata and subtitle data;
- credential storage and the local database;
- the update path.

Out of scope:

- vulnerabilities in mpv, WebView2, Windows, or a third-party addon or service;
- anything that requires the user to install a malicious addon or run untrusted code they chose
  to run;
- missing hardening headers with no demonstrated impact.

## What the app already does

- Credentials live in Windows Credential Manager through the OS keyring; the database stores only
  a marker, and rows from older builds are migrated on first read. Addon URLs are the exception:
  they can carry tokens and are stored in the addons table, as the protocol requires.
- Addon JSON traffic is checked before a request, on every redirect hop and at name
  resolution, and reply bodies are size-capped. Stream, subtitle and artwork URLs refuse
  internal literal addresses, but mpv resolves those itself, so DNS-level promises do not
  extend there. URLs in error text are reduced to scheme and host; the local playback/mpv
diagnostic logs are not redacted and can contain stream URLs.
- The WebView runs under a Content Security Policy and can call only the commands listed in its
  capability file; the opener accepts https URLs, plus http only to loopback/private hosts, and
the bridge enforces the same policy on the parsed URL (capability patterns are textual globs).
- The database and playback log are owner-only where the platform supports it (Unix mode 0600;
  on Windows the per-user app-data directory provides it), and a second launch focuses the
  running instance.
- Main-app playback needs no local server: libmpv decodes in-process, and a stream comes from
  a configured backend or a local file. Cloud playback resolves its handles through a
  loopback-only HTTP proxy on an ephemeral port with an unguessable path token, stopped when
  the player closes.
- Update bundles are signature-verified before install.
- Drive sign-in defaults to a direct loopback OAuth flow on this machine. The hosted broker
  in `auth-server/` is opt-in (a broker URL in Cloud settings); when enabled, Google
  tokens transit that server, which holds the web client secret.
- There is no telemetry, analytics or crash reporting in any build. `playback.log` is a
  local diagnostic file, exposed read-only in Settings, Privacy; a Rust panic is written
  there (lib.rs) and never leaves the device.
