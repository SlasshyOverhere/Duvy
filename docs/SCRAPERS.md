# Writing Duvy local scrapers

A local scraper is a small JavaScript file that returns direct stream links
for a movie or TV episode. It runs **on the user's device** inside a sandbox:
no server, no account, no build step required on Duvy's side.

Duvy's format is the **Nuvio plugin format**, unchanged:

- A repository URL that works in Nuvio works in Duvy.
- A scraper written to this guide runs in Nuvio unchanged.
- CloudStream (`.cs3`) plugins are **not** accepted right now; see the
  CloudStream section at the end.

This document is the complete contract. Everything in it was verified against
the runtime in `src/lib/scrapers/` and the Rust store in
`src-tauri/src/scrapers.rs`.

## Quick start

1. Decide the shape (details in "The script contract" below):
   - **One website/source** → one `.js` file exporting a plain `getStreams`.
   - **Several websites/sources** → either one file per source, **or one
     combined file** exporting a `scrapers` array with one provider per
     source. Both end up listed independently in Duvy; use whichever is
     easier to maintain. Never merge several sources into a single
     `getStreams` that returns one blended list — each source should stay
     its own entry so users can toggle and read them separately.
2. Write `manifest.json` listing your scrapers (below) — or skip it entirely
   and distribute/import the `.js` file(s) directly (next section).
3. Serve the folder over HTTP (any static host, GitHub, or a LAN server).
4. In Duvy: **Addons** (left rail) → **Scrapers** panel (right column) →
   paste the manifest URL → Install → switch the scraper on. (Or use
   **Import file…** to register `.js` file(s) privately — next section.)
5. Test it with the scraper's **Test** bench before publishing.

A runnable starting point lives in
[`examples/local-scraper/`](../examples/local-scraper). Copy it, point
`BASE_URL` at your source, adapt the watch-page path.

## Installing a repository: accepted URL forms

| You paste | Duvy reads |
| --- | --- |
| `https://raw.githubusercontent.com/owner/repo/main/manifest.json` | that file |
| `https://github.com/owner/repo/blob/main/manifest.json` | the raw file |
| `https://github.com/owner/repo/tree/main/subdir` | `subdir/manifest.json` |
| `https://github.com/owner/repo` | `main`, then `master` |
| `owner/repo` | GitHub `main`, then `master` |
| `https://cdn.jsdelivr.net/gh/owner/repo@main/manifest.json` | that file |
| `http://192.168.1.5:3000/manifest.json` | that file (LAN dev server) |
| any other `https://…/manifest.json` | that file |
| any other directory URL | `manifest.json` appended |

Limits at install: manifest ≤ 256 KiB. Refreshing a repository re-reads its
manifest (new scrapers appear, removed ones leave, your on/off choices
survive). Scripts are cached for a day; scripts served from LAN/local hosts
are re-read on every use, which makes a local server the fastest dev loop.

### Private scrapers from a single file

No repository? **Import file…** in the Scrapers panel accepts `.js`/`.mjs`/
`.cjs` files (several at once works). The file is read on the device and
stored in Duvy's local database under a private `local://` repository — it
is never uploaded, never re-fetched, and appears in the picker like any
other scraper, grouped under its file name. Removing it works exactly like
removing a repository. The file still needs the contract below (a
`getStreams` export, or a `scrapers` array of them, ≤ 2 MiB).

How an import actually works — know this before debugging one:

- Duvy first **probes** the file in the sandbox with the network disabled:
  the file is loaded (top-level code runs!) and Duvy reads the providers it
  declares. Keep top-level code side-effect free — no fetches, no timers
  that matter, no throws.
- A file exporting a `scrapers` array registers **one entry per provider**
  (own toggle, own picker rows, own test bench). A plain `getStreams` file
  registers one entry. If the probe itself fails (syntax error, a `require`
  the runtime doesn't provide, a top-level throw), the file is still
  imported as a single scraper and the real error will show in the test
  bench — use the bench to see it.
- Provider ids are slugified (lowercase, non-alphanumerics → `-`); two
  providers slugifying to the same id get `-2`, `-3` suffixes. Re-importing
  a file with the same base name updates its entries and script in place.

## The manifest

One `manifest.json` per repository:

| Field | Required | Meaning |
| --- | --- | --- |
| `name` | no | Repository display name. Falls back to `owner/repo` or the host. |
| `version` | no | Repository version string, shown in the UI. |
| `scrapers` | **yes** | Array of scraper entries (below). |
| `scrapers[].id` | **yes** | Stable unique id within the repo (used for toggles/cache). |
| `scrapers[].filename` | **yes** | Script path, relative to the manifest (below). |
| `scrapers[].name` | no | Display name. Falls back to `id`. |
| `scrapers[].description` | no | One-line description shown in the UI. |
| `scrapers[].version` | no | Scraper version string. |
| `scrapers[].author` | no | Author shown in the UI. |
| `scrapers[].supportedTypes` | no | `"movie"` and/or `"tv"` (Nuvio spellings — **not** `"series"`). Empty/missing defaults to both. |
| `scrapers[].enabled` | no | Default on/off. Missing = on. |
| `scrapers[].formats` | no | Informational container list, e.g. `["mkv", "mp4", "m3u8"]`. |
| `scrapers[].logo` | no | Logo URL shown in the UI. |
| `scrapers[].contentLanguage` | no | Language codes, e.g. `["en"]`. Informational. |
| `scrapers[].kind` | no | Omit for JavaScript scrapers. `"cloudstream"` entries exist for the parked CloudStream engine and are **not accepted** today. |
| `scrapers[].providerId` | no | For combined files: which provider inside `filename` this entry runs (matches that provider's `id`). Omit for single-`getStreams` files. |

```json
{
  "name": "My scrapers",
  "version": "1.0.0",
  "scrapers": [
    {
      "id": "mysource",
      "name": "MySource",
      "description": "Direct links from mysource.example watch pages",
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

`filename` rules:

- Relative paths resolve against the manifest's directory
  (`providers/mysource.js` next to `manifest.json`).
- It must stay inside the repository: `..`, root-relative (`/x.js`) and
  protocol-relative (`//host/x.js`) paths are refused; use `/` separators.
- An absolute `http(s)://` filename on another host is allowed (CDN-hosted
  scripts), except internal/metadata addresses.
- Maximum script size: **2 MiB**. Unknown manifest fields are ignored.

## The script contract

### The one export

The script must provide `getStreams`. All of these forms work:

```js
// CommonJS (what bundled Nuvio providers ship)
module.exports = { getStreams };

// ESM (rewritten onto the runtime's require shim at load)
export async function getStreams(tmdbId, mediaType, seasonNum, episodeNum) { ... }

// default export object
export default { getStreams };

// legacy global
global.getStreams = getStreams;
```

ESM `import`/`export` in source-style files is rewritten automatically, but
only bare specifiers the runtime provides resolve (next section). Relative
imports (`./helper.js`) do **not** resolve — ship one self-contained file
per scraper, or bundle first (esbuild's usual Nuvio output works as-is).

### Combined files: many providers, one file

One file can also carry several independent providers — four websites in
one file, each listed separately (own toggle, own picker rows), exactly as
if they were four manifest entries:

```js
async function siteA(tmdbId, mediaType, season, episode) { /* … */ }
async function siteB(tmdbId, mediaType, season, episode) { /* … */ }

module.exports = {
  scrapers: [
    { id: "site-a", name: "Site A", getStreams: siteA },
    { id: "site-b", name: "Site B", getStreams: siteB },
  ],
};
```

(ESM works too: `export const scrapers = [ { id, name, getStreams }, … ].`)

- `id` and `name` are optional per entry; missing ids are derived from the
  name (slugified), missing names from the id. Entries whose ids collide
  after slugifying get `-2`, `-3` suffixes — always set explicit ids when
  it matters which provider is which.
- Importing a combined file through **Import file…** registers one entry
  per provider, all under one private repository named after the file.
  Through a manifest, give each entry of the same `filename` a
  `providerId` naming its provider inside the file — entries without one
  use the file's single `getStreams`.
- At runtime Duvy selects the provider by `providerId` and calls only its
  `getStreams`. A `scrapers` array with a single entry behaves like the
  plain form.
- Imported combined entries all default to `supportedTypes: ["movie", "tv"]`
  — a file carries no per-provider type info, so a movie-only provider
  inside a combined file should return `[]` itself when
  `mediaType === "tv"` (and vice versa). Manifest entries can declare
  `supportedTypes` per provider instead.
- Each provider is an independent scraper: it gets its own toggle, its own
  test bench, and its own rows labelled with its `name`. Do not merge
  several websites into one provider that returns one blended list — users
  lose the ability to disable a broken source separately.

### Arguments

| Argument | Type | Notes |
| --- | --- | --- |
| `tmdbId` | string | TMDB id as a decimal string, e.g. `"550"`. Scrapers only run when the title has a known TMDB id. |
| `mediaType` | `"movie"` \| `"tv"` | Nuvio spelling: TV is `"tv"`, never `"series"`. |
| `seasonNum` | number \| null | TV only; `null` for movies. |
| `episodeNum` | number \| null | TV only; `null` for movies. |

### Return value

A Promise (or plain value) resolving to an **array of stream objects**.
Fail soft: return `[]` when the source has nothing for this title instead of
throwing — an exception is shown to the user as a scraper failure.

| Field | Type | Notes |
| --- | --- | --- |
| `url` | string, **required** | Direct `http(s)` media link, or a `magnet:?xt=urn:btih:…` link. Rows without one are dropped. Max 8192 chars. |
| `name` | string | Server/provider label shown in the picker, e.g. `"MySource Server1"`. |
| `title` | string | Human-readable stream title, e.g. `"Movie Title (2024) 1080p"`. |
| `description` | string | Optional extra line. |
| `quality` | string | `"2160p"`, `"1080p"`, `"720p"`, `"480p"`, `"4K"`, `"Auto"`… Parsed/normalised if absent. |
| `size` | number **or** string | Number = bytes. String = display text (`"1.4 GB"`, max 24 chars; `"Unknown"` is discarded). |
| `provider` | string | Fallback label when `name` is empty. |
| `type` | string | Passthrough label (rarely needed). |
| `infoHash` / `info_hash` | string | Torrent info hash (makes the row torrent/debrid playable). |
| `fileIdx` | number | File index inside a multi-file torrent. |
| `externalUrl` / `external_url` | string | External page for the row. |
| `headers` | object | Playback headers for the player (below). |

Unknown fields are dropped. At most **100 rows** per scraper are kept, each
string field capped at 2048 chars. Rows then go through the same ranking as
addon streams (quality, size, cached/debrid heuristics, de-duplication) and
appear in the source picker grouped under your repository's name.

Magnet notes: a magnet glued behind a site URL (`https://site/…magnet:?xt=…`)
is repaired automatically. `{ infoHash, fileIdx }` without a magnet URL is
also accepted downstream.

### Playback headers

`headers: { "Referer": "…", "User-Agent": "…", "Origin": "…", "Cookie": "…" }`
are applied by mpv as `http-header-fields`. Sanitised twice (runtime + Rust):

- at most 20 headers; keys ≤ 64 chars, values ≤ 2048 chars;
- values containing CR/LF are dropped;
- `Host`, `Content-Length` and `Connection` steering is refused;
- a value containing a comma is dropped at playback time (mpv separates
  fields with commas) — don't encode lists in one header.

## The runtime surface

The script runs in a **Web Worker**: no DOM, no Tauri bridge, no filesystem,
no `localStorage`, no Node.js. One fresh worker per run; it is terminated
when `getStreams` settles or after **30 s** (60 s in the test bench), so
module-level state never survives a lookup. Design for that.

### `fetch`

`fetch(url, init)` is a real `Response`-returning fetch, proxied to Rust's
guarded HTTP client (CORS never applies):

- Methods: `GET POST PUT PATCH DELETE HEAD OPTIONS`.
- Bodies: string or `URLSearchParams` (also `ArrayBuffer`/typed arrays).
  `FormData` is **not** supported — send a string.
- You get `ok`, `status`, `statusText`, `url` (final URL after redirects),
  `headers.get(...)`, `text()`, `json()`, `arrayBuffer()`.
- Redirects are followed under Rust's policy: no https→http downgrade, no
  pivot onto local addresses, every hop re-checked; internal and
  cloud-metadata addresses are refused (SSRF guard), each request times out
  after 20 s, responses are capped at 16 MiB, request bodies at 1 MiB.
- The body is decoded as UTF-8 text in Rust (lossy). `text()`/`json()` are
  exact; `arrayBuffer()` returns the UTF-8 bytes of that text, so **binary
  payloads do not survive** — don't fetch binary blobs through scraper fetch.
- `redirect: "manual"` is not distinguishable through the proxy; inspect
  `response.url` and headers (e.g. `hx-redirect`) instead.

### Modules

`require(name)` (and the globals) provide exactly:

| Specifier | What it is |
| --- | --- |
| `cheerio-without-node-native` | The real cheerio (`load(html)`, full `$` API). This is the name bundled Nuvio providers use. |
| `cheerio` | Same library, plain export shape. |
| `crypto-js` | Full crypto-js build; also global `CryptoJS`. |

Anything else throws an error naming the available modules. Bundle every
other dependency into your file.

ESM equivalents work the same:

```js
import cheerio from "cheerio-without-node-native";
import CryptoJS from "crypto-js";
```

### Globals

Standard worker globals are available: `setTimeout`/`clearTimeout`/`setInterval`,
`URL`, `URLSearchParams`, `TextEncoder`/`TextDecoder`, `atob`/`btoa`,
`AbortController`, `console`. `console.log/info/warn/error/debug` output is
captured (max 200 lines, 500 chars each) and shown in the test bench; it
never reaches the app console.

Not available: `document`/`window`, `localStorage`, `process`, Node builtins
(`fs`, `Buffer`, `crypto` node module), top-level `await` if you also target
Nuvio's Hermes runtime (avoid it; wrap in an async function).

## A complete template

Copy [`examples/local-scraper/`](../examples/local-scraper) for the full
working version. The shape of it:

```js
var BASE_URL = "https://example.com";

var HEADERS = {
  "User-Agent":
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
  Referer: BASE_URL + "/",
};

async function getStreams(tmdbId, mediaType, seasonNum, episodeNum) {
  var path =
    mediaType === "tv"
      ? "/watch/tv/" + tmdbId + "/" + (seasonNum || 1) + "/" + (episodeNum || 1)
      : "/watch/movie/" + tmdbId;
  try {
    var response = await fetch(BASE_URL + path, { headers: HEADERS });
    if (!response.ok) return [];
    var html = await response.text();
    // scrape html (cheerio or regex) into direct media links...
    return links.map(function (link) {
      return {
        name: "MySource Server1",
        title: "Example stream",
        url: link.url,
        quality: "1080p",
        headers: HEADERS,
        provider: "mysource",
      };
    });
  } catch (e) {
    return [];
  }
}

module.exports = { getStreams };
```

Authoring rules of thumb:

- Return `[]`, don't throw, for "not found / blocked / changed markup".
- Dedupe URLs yourself; resolve relative links against the page URL.
- Set a browser-like `User-Agent` and the site's `Referer` — many CDNs
  refuse default clients, and playback headers make the player pass.
- Keep the whole run inside the time budget: one or two fetches usually
  beat ten; parallelise independent fetches with `Promise.all`.
- Log sparingly with `console.log` — it is your only debug channel in the
  test bench.

## Troubleshooting: errors you will actually see

| Symptom | Cause | Fix |
| --- | --- | --- |
| `Module "x" is not available in Duvy's scraper runtime` | `require`/`import` of anything besides `cheerio`, `cheerio-without-node-native`, `crypto-js` | Bundle the dependency into your file (esbuild output works), or rewrite that part to `fetch` + cheerio. Relative imports (`./helper.js`) fail the same way — one self-contained file per scraper. |
| `This script does not export getStreams(…)` | No reachable `getStreams`: wrong export shape, or a `scrapers` array whose entry has no `getStreams` function | Use one of the export forms in "The one export"; in a combined file every entry needs its own `getStreams` function. |
| Import succeeds but nothing ever returns streams | Probe fell back to a single import, or the provider throws/returns `[]` at runtime | Open the test bench — it shows the exact error and your `console.log` output. |
| `This scraper timed out after 30s` | Sequential slow fetches, a retry loop, or waiting on something that never resolves | Parallelise independent fetches (`Promise.all`), drop retries, keep the whole run well under 30 s. |
| Empty results for every title | Wrong id space: the script needs a **TMDB** id but is searching by IMDb id (or vice versa); or `mediaType` compared against `"series"` | Use the `tmdbId` argument as given; compare `mediaType` against `"movie"`/`"tv"` only. |
| Episodes return nothing, movies work | Season/episode arguments ignored or built into the URL wrongly | TV path must use both `seasonNum` and `episodeNum` (defaulting each to 1 when null). Test with the bench in TV mode. |
| Works in the browser, fails in Duvy (or reverse) | Page-context assumptions: DOM, `localStorage`, cookies from the page, `FormData`, binary fetch bodies | Use only the runtime surface above; send string bodies; keep everything in the returned rows/`headers`. |
| Garbled text/binary from a fetch | Response bodies are lossy UTF-8 text through the bridge | Scrape text/JSON only; don't fetch binary payloads (images, archives) through scraper `fetch`. |
| Streams appear but won't play | Missing playback `headers` the CDN requires (Referer/User-Agent/Origin), or a header value containing a comma (dropped by mpv) | Put the working browser headers on every row; keep values comma-free. |
| `That file does not look like a scraper` at import | No `getStreams` anywhere in the file text | Export it (see contract) — minified/bundled files are fine as long as the string exists. |
| `That scraper file is too large (2 MiB max)` | File over the cap | Trim dead code, minify, or host it as a repository script instead. |
| SyntaxError at load | Top-level `await`, TypeScript syntax, or a stray `import` of a relative path | Ship plain ES2020-ish JavaScript; wrap async work in `getStreams`. |
| Two providers merged into one entry after import | Same slug after normalization (`Site A` vs `site-a`) | Give explicit distinct `id`s in the `scrapers` array. |
| A movie-only provider gets asked about TV | Imported combined entries default to both types | Return `[]` yourself for the other `mediaType`, or use a manifest with per-entry `supportedTypes`. |

## Authoring checklist (humans and AI agents)

Before calling a scraper done, verify each item against this guide:

- [ ] One source per provider entry; websites are separate providers, never
      blended into one returned list when they should list independently.
- [ ] Single-source file exports `getStreams` (any documented form);
      multi-source file exports `scrapers: [{ id, name, getStreams }, …]`
      with explicit unique ids.
- [ ] `getStreams(tmdbId, mediaType, seasonNum, episodeNum)` signature exact;
      `mediaType` compared to `"movie"`/`"tv"` only.
- [ ] Returns `[]` (not a throw) for not-found/blocked/changed-markup cases;
      throws only for genuine failures the user should see in the bench.
- [ ] Only `fetch`, `cheerio(-without-node-native)`, `crypto-js`, timers and
      standard worker globals are used; no DOM, storage, Node builtins,
      relative imports, `FormData`, or top-level network/timer side effects.
- [ ] Every row has a `url` (direct http(s) or magnet), deduped, with
      `name`/`quality` filled and playback `headers` where the CDN needs them.
- [ ] Runs comfortably inside 30 s; fetches are parallel where independent.
- [ ] Tested in the bench for a movie **and** (if TV) an episode; console
      output explains what the script tried when results are empty.
- [ ] If editing `examples/local-scraper/`, `bun scripts/scrapers.check.ts`
      still passes.

## Testing

- **Test bench:** Addons page → Scrapers panel → your scraper row → **Test**.
  Enter a TMDB id + type (season/episode for TV) and Run. You get the stream
  count/names or the exact error, plus captured console output. 60 s budget.
- **LAN dev loop:** serve the folder (`bunx serve examples/local-scraper`,
  `python -m http.server`, …), install `http://<lan-ip>:<port>/manifest.json`.
  LAN scripts are re-read on every use, so edits apply immediately.
- **Repo guards:** `bun scripts/scrapers.check.ts` runs the example provider
  end-to-end (stubbed fetch, real cheerio) and asserts the sandbox wiring.
  If you edit the example, keep it green.

## Picker sections (grouping rehearsal)

In the sources picker, scrapers answer into their section as they finish —
a fast scraper's rows are playable while slower ones are still running. By
default a repository is one section named after it. On the Addons page,
each scraper row's **section** selector can move a scraper out of that
shared section:

- **All in repository** — the default shared section.
- **Own section** — its own picker section, named after the scraper.
- **New group…** — a named section shared with every scraper in the same
  repository assigned that name.

Sections run independently and in parallel, so pulling a fast scraper into
its own section surfaces its results immediately. Assignments are stored
per scraper and survive repository refreshes.

## CloudStream repositories

> **Currently disabled.** CloudStream URLs are rejected at install time and
> the engine never runs. Don't write `.cs3` plugins for Duvy yet.
> (`CLOUDSTREAM_ENABLED` in `src-tauri/src/scrapers.rs`.)

The parked design, for when it returns: a CloudStream `repo.json` index or
`plugins.json` list, each entry a `.cs3` bundle (manifest + dex), converted
with dex2jar and run by Duvy's clean-room Java host (`cs3-host/`) on a
bundled JRE. Providers search by title text rather than TMDB id, and
WebView-dependent providers would run headless. None of that is active.

## Compatibility and security, briefly

- Files are identical to Nuvio's. Runtime differences that matter:
  Duvy's fetch is Chromium-shaped but goes out over Rustls, so a source
  checking TLS fingerprints may answer differently than from Nuvio; and
  Duvy refuses private/metadata destinations a scraper might probe.
- Target ES2020-ish JavaScript, like Nuvio's Hermes output.
- The desktop app only: the browser preview (`bun run dev`) runs a canned
  example scraper and routes fetches through the page, where CORS applies.
- Script code never touches the page or IPC. All network traffic passes
  through Rust's guarded client (same SSRF/redirect rules as addon
  traffic). Installing a repository only stores its manifest; script bodies
  are fetched lazily, size-capped, and nothing runs until a title lookup or
  a test asks for it.
- A scraper run sends the TMDB id you looked up to the script's fetch
  targets, exactly as opening a title sends requests to your addons. Duvy
  adds no telemetry of its own.
