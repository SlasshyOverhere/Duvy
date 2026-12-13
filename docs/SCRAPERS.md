# Local scrapers

Local scrapers are the Nuvio plugin format: small JavaScript files that run on
your device, fetch pages, and return direct stream links. Unlike Stremio
addons, there is no server in between: the scraping logic is the script
itself. Duvy installs the same repositories Nuvio does, runs the same files,
and returns their results through the same ranked source picker. A repository
URL that works in Nuvio works here, and a scraper written for Duvy runs in
Nuvio unchanged.

Duvy ships no scrapers. You install repositories yourself, and only those you
trust: a scraper is a program, and it gets network access (through Duvy's
guarded client, below) for as long as it runs.

## Installing a repository

Settings → Addons → **Local scrapers** → paste a URL → Install, then switch on
the scrapers you want. Accepted forms:

| You paste | Duvy reads |
| --- | --- |
| `https://raw.githubusercontent.com/owner/repo/main/manifest.json` | that file |
| `https://raw.githubusercontent.com/owner/repo/refs/heads/main/` | `…/main/manifest.json` |
| `https://github.com/owner/repo` | `main`, then `master` |
| `https://github.com/owner/repo/blob/main/manifest.json` | the raw file |
| `owner/repo` | `main`, then `master` on GitHub |
| `https://cdn.jsdelivr.net/gh/owner/repo@main/manifest.json` | that file |
| `http://192.168.1.5:3000/manifest.json` | that file (LAN dev server) |
| any other `https://…/manifest.json` | that file |

The manifest is capped at 256 KiB, each script at 2 MiB. Refreshing a
repository re-reads its manifest: new scrapers appear, removed ones leave,
your on/off choices survive, and a cached script is dropped only when its URL
changes. Scripts from LAN hosts are re-read on every use, so a local dev
server always serves your latest edit; remote scripts are cached for a day.

Pasting a scraper repository into the addon field (or an addon manifest into
the scraper field) gives an error naming the right panel.

## The repository format

`manifest.json` at the repository root:

```json
{
  "name": "My scrapers",
  "version": "1.0.0",
  "scrapers": [
    {
      "id": "mysource",
      "name": "MySource",
      "description": "What it does, in one line",
      "version": "1.0.0",
      "author": "Your name",
      "supportedTypes": ["movie", "tv"],
      "filename": "providers/mysource.js",
      "enabled": true,
      "formats": ["mkv", "mp4"],
      "logo": "https://example.com/logo.png",
      "contentLanguage": ["en"]
    }
  ]
}
```

`filename` is resolved against the manifest's directory. It may not escape
the repository (`..`, root-relative and protocol-relative paths are refused);
an absolute `https://` filename on another host is allowed. Unknown manifest
fields are preserved and ignored.

## The script contract

A scraper is a single classic script. It must export one function:

```js
// tmdbId: string ("550") · mediaType: "movie" | "tv"
// season/episode: number or null (TV only)
function getStreams(tmdbId, mediaType, seasonNum, episodeNum) {
  // Promise of an array of stream objects. Fail soft: return [] on error.
}
module.exports = { getStreams };   // or: global.getStreams = getStreams;
```

Both `async`/`await` and `.then()` chains work. The return value is plain
data:

```js
[{
  name: "MySource Server1",          // provider + server label (shown in the picker)
  title: "Movie Title (2024)",       // human title
  url: "https://cdn.example/x.mkv",  // direct http(s) link
  quality: "1080p",                  // 720p, 1080p, 4K, Auto... (parsed when absent)
  size: "1.4 GB",                    // or a byte count as a number
  headers: { "Referer": "https://source.example/" },  // playback headers, see below
  provider: "mysource"
}]
```

Rows go through the same ranking as addon streams (quality, size, cached
heuristics, de-duplication). At most 100 rows per scraper are kept.

### What the runtime provides

The script runs in a Web Worker: no DOM, no Tauri bridge, no filesystem, no
`localStorage`. That isolation is the security boundary, and it is also why
the available surface is exactly the one Nuvio's Hermes sandbox offers:

- `fetch(url, init)`: `GET/POST/PUT/PATCH/DELETE/HEAD/OPTIONS`; string or
  `URLSearchParams` bodies; `Headers`/record/array header forms. Responses
  expose `ok`, `status`, `statusText`, `url` (the final URL after redirects),
  `headers.get()`, `text()`, `json()` and `arrayBuffer()`. Requests are proxied
  to Rust's addon HTTP client: the same redirect policy (no https→http
  downgrade, no pivot onto local addresses), the same refusal of internal and
  cloud-metadata addresses, a 20 s timeout and a 16 MiB body cap. CORS never
  applies, since the request never comes from the page. `FormData` bodies are
  not supported; send a string.
- `require("cheerio-without-node-native")` and `require("cheerio")`: the
  real cheerio library (`load(html)` plus the usual `$` API).
- `require("crypto-js")` and a global `CryptoJS`: the full crypto-js build,
  for the AES/DES/obfuscation work many sources need.
- `console.log/warn/error/info/debug`: captured and shown in the test bench.
- Timers (`setTimeout`/`clearTimeout`), `URL`, `TextEncoder`, `atob`/`btoa`,
  `AbortController`: the standard worker globals.

Anything else `require`d throws with a line naming the available modules, so
a script that bundles its own dependencies (the usual esbuild output) works,
and one that expects a Node builtin fails loudly in the test bench instead of
silently returning nothing.

One run gets one fresh worker, terminated when `getStreams` settles or after
30 seconds (60 in the test bench). Top-level state therefore starts clean on
every lookup; module-level caches in a script only live for that call.

### Playback headers

`headers` on a returned stream are applied by the player (`Referer`,
`User-Agent`, `Origin`, `Cookie`, …) as mpv `http-header-fields`. Keys and
values are sanitized in Rust: no CRLF, no `Host`/`Content-Length`/`Connection`
steering, at most 20 headers. A value containing a comma is dropped at
playback time because mpv separates fields with commas.

### TMDB ids

Scrapers key on TMDB ids. Duvy calls a scraper only when the title has a known
TMDB id (from its details record); otherwise that scraper's group in the
picker explains why it did not run. `supportedTypes` is honoured: a
movie-only scraper is not asked about series.

## Testing a scraper

Each scraper row in Settings → Addons → Local scrapers has a **Test** bench:
enter a TMDB id, a type (and season/episode for TV), and Run. You get the
stream count and names, or the exact error, plus everything the script logged
with `console.log`: the same loop Nuvio's Plugin Tester gives you.

There is also a runnable starting point in
[`examples/local-scraper/`](../examples/local-scraper): serve that folder with
any static server (`bunx serve examples/local-scraper`, `python -m http.server`,
…) and add `http://<lan-ip>:<port>/manifest.json` in Duvy (or in Nuvio, to
confirm a script behaves the same in both).

## CloudStream repositories

> **Currently disabled.** CloudStream URLs are rejected at install time and
> the engine never runs, until the JVM work is revisited. (`CLOUDSTREAM_ENABLED`
> in `src-tauri/src/scrapers.rs`.) The notes below describe the parked design.

CloudStream's own plugin format works here too, through a JVM engine. Paste a
CloudStream repository index (`repo.json`, which points at `plugins.json`
lists) or a `plugins.json` URL into the same Local scrapers install field.
Each entry is a `.cs3` bundle: a ZIP with a `manifest.json` and compiled
Android bytecode (`classes.dex`).

At install time Duvy only stores the plugin list. On first use a plugin is
downloaded (hash-checked against the list when one is published), converted
from dex to JVM bytecode with dex2jar (Apache-2.0), and run by the bundled
host in `cs3-host/` on a trimmed Temurin JRE. The host is a clean-room
reimplementation of the CloudStream provider API in Java: providers subclass
its `MainAPI`, and their `search`/`load`/`loadLinks` calls run against it,
with HTTP through the same OkHttp-based client shape providers expect.
Converted plugins are cached on disk keyed by their download URL.

Differences from JS scrapers to expect:

- CloudStream providers search by title text, not TMDB id. Duvy searches with
  the title (and year when known) and picks the closest match; a provider
  with no close match reports that in its picker group instead of guessing.
- The test bench for a CloudStream plugin takes a title, not a TMDB id.
- Plugins that need Android UI (settings screens, WebView-based bot solving)
  run headless: their UI calls are inert stubs, so a provider whose only path
  to links goes through a WebView challenge may return nothing. Plain
  HTTP/API providers work as they do in CloudStream.
- The engine ships as app resources built by
  `scripts/fetch-cs3-runtime.ps1` (JRE download, dependency jars, host
  compile); release and CI builds run it before packaging.

## Compatibility notes and limits

- Files are identical to Nuvio's: `providers/*.js` built bundles with
  `module.exports = { getStreams }` run as-is. The two runtime differences
  that matter in practice: Duvy's fetch is Chromium-grade (full `Response`
  API) but goes out over Rustls, so a source whose anti-bot checks the TLS
  fingerprint may answer differently than it does from Nuvio's React Native
  stack; and Duvy refuses private/metadata destinations a scraper might
  otherwise probe.
- `redirect: "manual"` is not distinguishable through the proxy: redirects
  are followed under the policy above, and the final URL plus headers (for
  example `hx-redirect`) are exposed on the response, which covers the
  providers that inspect them.
- Scripts should target ES2020-ish JavaScript, like Nuvio's Hermes output:
  no top-level `await`, no ESM `import` in the shipped file (bundle first).
- The picker in the desktop app only: the browser preview (`bun run dev`)
  runs a canned example scraper and routes script fetches through the page's
  own `fetch`, where CORS applies.

## Security model, briefly

- Script code never touches the page: it runs in a classic Web Worker created
  from Duvy's own bundle. The CSP was widened by exactly `worker-src 'self'
  blob:` and `blob:` in `script-src` so the worker (and its script blob) can
  load; `frame-src 'none'` and the ban on `unsafe-eval` in the page are
  unchanged. The worker has no DOM and no IPC handle.
- All script network traffic passes through Rust's guarded client
  (`scraper_http_fetch`): typed-URL installs from a human, literal internal
  addresses refused, DNS answers that point at this machine or its network
  refused for public names, every redirect hop re-checked.
- Playback headers can never steer mpv into sending a forged `Host` or
  smuggling CRLF; header values never reach the playback log.
- Installing a repository only stores its manifest. Script bodies are fetched
  lazily, size-capped, and cached locally; nothing runs until a title lookup
  or a test asks for it.

## Privacy

A scraper run sends the TMDB id of the title you open to the script's fetch
targets, exactly as opening a title sends requests to your addons. Duvy itself
adds nothing: no telemetry, and the script's own console output stays on this
device (test bench only).
