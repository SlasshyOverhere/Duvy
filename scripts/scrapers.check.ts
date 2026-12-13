// Local-scraper runtime guards: the example provider runs against a stubbed
// fetch and the real cheerio build, result cleaning holds its caps, and the
// sandbox wiring (worker isolation, CSP, guarded fetch) stays in place.
// Run with: bun scripts/scrapers.check.ts
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import * as cheerio from "cheerio";
import { cleanStreams, nuvioMediaType, scraperTmdbId } from "../src/lib/scrapers/runtime.ts";
import { transformImports } from "../src/lib/scrapers/transform.ts";

const root = fileURLToPath(new URL("../", import.meta.url));
const read = (rel: string) => readFileSync(root + rel, "utf8");

let failures = 0;
function check(name: string, condition: boolean, detail?: string) {
  if (condition) {
    console.log(`ok - ${name}`);
  } else {
    failures += 1;
    console.error(`FAIL - ${name}${detail ? `: ${detail}` : ""}`);
  }
}

// --- pure helpers -----------------------------------------------------------

check("series maps to the Nuvio tv type", nuvioMediaType("series") === "tv");
check("movie passes through", nuvioMediaType("movie") === "movie");
check("tmdb id from details", scraperTmdbId("tt123", 550) === "550");
check("tmdb id from tmdb: id", scraperTmdbId("tmdb:tv:1399", null) === "1399");
check("imdb-only title has no scraper id", scraperTmdbId("tt123", null) === null);

const cleaned = cleanStreams([
  null,
  "nope",
  { name: "no url" },
  {
    name: "Good",
    url: " https://cdn.example/x.mkv ",
    quality: "1080p",
    size: 42,
    headers: { Referer: "https://x/", Bad: "a\r\nb", Num: 3 },
    extra: "dropped",
  },
  { url: "https://cdn.example/y.mp4" },
]);
check("cleanStreams keeps only usable rows", cleaned.length === 2, JSON.stringify(cleaned));
check(
  "cleanStreams trims and types fields",
  cleaned[0]?.url === "https://cdn.example/x.mkv" && cleaned[0]?.size === 42,
);
check(
  "cleanStreams drops CRLF and non-string headers",
  JSON.stringify(cleaned[0]?.headers) === JSON.stringify({ Referer: "https://x/" }),
);
check("cleanStreams drops unknown fields", !("extra" in (cleaned[0] ?? {})));
const many = cleanStreams(
  Array.from({ length: 150 }, (_, i) => ({ url: `https://x/${i}.mp4` })),
);
check("cleanStreams caps the row count", many.length === 100);

// --- the example provider, end to end on a stubbed fetch --------------------

const exampleSource = read("examples/local-scraper/providers/example.js");
const manifest = JSON.parse(read("examples/local-scraper/manifest.json")) as {
  scrapers: { id: string; filename: string; supportedTypes: string[] }[];
};
check(
  "example manifest points at the example script",
  manifest.scrapers[0]?.filename === "providers/example.js" &&
    manifest.scrapers[0]?.supportedTypes.includes("tv"),
);

const fixtureHtml = [
  "<html><body>",
  '<a href="https://cdn.example/movie-1080p.mkv">Download 1080p</a>',
  '<a href="/movie-720p.mp4">720p mirror</a>',
  '<a href="https://cdn.example/movie-1080p.mkv">duplicate</a>',
  '<a href="https://example.com/about">About</a>',
  "</body></html>",
].join("");

let fetchedUrl = "";
const stubFetch = async (url: string) => {
  fetchedUrl = url;
  return {
    ok: true,
    status: 200,
    text: async () => fixtureHtml,
  };
};
const stubRequire = (name: string) => {
  if (name === "cheerio-without-node-native") return cheerio;
  throw new Error(`unexpected module ${name}`);
};

type GetStreams = (
  tmdbId: string,
  mediaType: string,
  season?: number | null,
  episode?: number | null,
) => Promise<Record<string, unknown>[]>;

const moduleShim: { exports: Record<string, unknown> } = { exports: {} };
const evaluate = new Function("module", "exports", "require", "fetch", exampleSource);
evaluate(moduleShim, moduleShim.exports, stubRequire, stubFetch);
const getStreams = moduleShim.exports.getStreams as GetStreams;
check("example exports getStreams", typeof getStreams === "function");

const movie = await getStreams("550", "movie");
check(
  "example builds the movie watch path",
  fetchedUrl === "https://example.com/watch/movie/550",
  fetchedUrl,
);
check("example dedupes and resolves links", movie.length === 2, JSON.stringify(movie));
check(
  "example rows carry quality and headers",
  movie[0]?.quality === "1080p" &&
    (movie[0]?.headers as Record<string, string>)?.Referer === "https://example.com/",
);
check(
  "example rows are clean enough for the picker",
  cleanStreams(movie).length === 2,
);

const moduleShim2: { exports: Record<string, unknown> } = { exports: {} };
new Function("module", "exports", "require", "fetch", exampleSource)(
  moduleShim2,
  moduleShim2.exports,
  stubRequire,
  stubFetch,
);
await (moduleShim2.exports.getStreams as GetStreams)("1399", "tv", 2, 5);
check(
  "example builds the episode watch path",
  fetchedUrl === "https://example.com/watch/tv/1399/2/5",
  fetchedUrl,
);

// --- sandbox wiring guards --------------------------------------------------

const worker = read("src/lib/scrapers/worker.ts");
check("worker loads scripts with dynamic import", worker.includes("await import("));
check("worker offers cheerio-without-node-native", worker.includes("cheerio-without-node-native"));
check(
  "worker has no DOM or Tauri reach",
  !worker.includes("document.") && !worker.includes("__TAURI") && !worker.includes("invoke("),
);
const runtime = read("src/lib/scrapers/runtime.ts");
check("runtime uses a module worker", runtime.includes('type: "module"'));
const drawer = read("src/components/StreamDrawer.tsx");
check(
  "picker groups scrapers by repository",
  drawer.includes("repo:${repo.url}") && drawer.includes("name: repo.name"),
);
const addonsView = read("src/views/Addons.tsx");
check(
  "repo cards start collapsed with a five-row preview and Show more popup",
  addonsView.includes("expandedRepos[repo.url] ?? false") &&
    addonsView.includes("slice(0, 5)") &&
    addonsView.includes("Show more") &&
    addonsView.includes("scraper-modal-card"),
);
check(
  "addon list shows five by default with a Show more popup",
  addonsView.includes("filteredAddons.slice(0, 5)") &&
    addonsView.includes("list-modal-card") &&
    addonsView.includes("addon-card-row"),
);
check(
  "addon toolbar has filters, add button, and search",
  addonsView.includes("addon-toolbar") &&
    addonsView.includes("+ Add addon") &&
    addonsView.includes("Search addons") &&
    addonsView.includes("Share addon"),
);

// --- ESM provider sources load through the transform --------------------------

const esmSource = [
  'import cheerio from "cheerio-without-node-native";',
  'import CryptoJS from "crypto-js";',
  "export async function getStreams(tmdbId, mediaType) {",
  '  const response = await fetch("https://example.com/?q=" + tmdbId);',
  "  const html = await response.text();",
  "  const title = cheerio.load(html)('title').text();",
  '  const stamp = CryptoJS.MD5(tmdbId).toString().slice(0, 6);',
  "  return [{ name: 'Esm', title, url: 'https://cdn.example/' + stamp + '.mp4', quality: '720p' }];",
  "}",
].join("\n");
const transformed = transformImports(esmSource);
check("transform rewrites bare imports", !transformed.includes("import cheerio"));
const inlineTransformed = transformImports(
  'var x=1;import cheerio from "cheerio-without-node-native";var y=2;',
);
check(
  "transform rewrites mid-line imports from minified files",
  !inlineTransformed.includes("import cheerio") && inlineTransformed.includes("__duvyRequire"),
);
check("transform keeps the export reachable", transformed.includes("__duvyRegisterExport"));

const esmExports: Record<string, unknown> = {};
const globals = globalThis as unknown as Record<string, unknown>;
globals.__duvyRequire = (name: string) => {
  if (name === "cheerio-without-node-native") return cheerio;
  if (name === "crypto-js") return { MD5: (text: string) => ({ toString: () => text + text }) };
  throw new Error("unexpected module " + name);
};
globals.__duvyRegisterExport = (name: string, value: unknown) => {
  esmExports[name] = value;
};
new Function("fetch", transformed)(stubFetch);
const esmGetStreams = esmExports.getStreams as GetStreams;
check("esm provider registers getStreams", typeof esmGetStreams === "function");
const esmRows = await esmGetStreams("42", "movie");
check(
  "esm provider runs through the transform",
  esmRows.length === 1 && esmRows[0]?.url === "https://cdn.example/4242.mp4",
  JSON.stringify(esmRows),
);
delete globals.__duvyRequire;
delete globals.__duvyRegisterExport;
check("runtime forwards fetch to the bridge", runtime.includes("api.scrapers"));
const tauriConf = read("src-tauri/tauri.conf.json");
check(
  "CSP allows blob workers and nothing wider",
  tauriConf.includes("worker-src 'self' blob:") && !tauriConf.includes("'unsafe-eval'"),
);
check("frames stay forbidden", tauriConf.includes("frame-src 'none'"));
const rustScrapers = read("src-tauri/src/scrapers.rs");
check("Rust guards scraper fetch targets", rustScrapers.includes("validate_target"));
check("Rust caps script bodies", rustScrapers.includes("MAX_SCRIPT_BODY"));
const libRs = read("src-tauri/src/lib.rs");
check("scraper commands are registered", libRs.includes("scrapers::scraper_http_fetch"));
check(
  "private file import command is registered",
  libRs.includes("scrapers::scraper_import_file"),
);

// --- CloudStream engine guards ----------------------------------------------

const hostJava = read("cs3-host/src/dev/duvy/cs3/Host.java");
check("host exposes the probe op", hostJava.includes('"probe"'));
check("host keeps Kotlin internal names", hostJava.includes("dontSanitizeNames(true)"));
const fetchScript = read("scripts/fetch-cs3-runtime.ps1");
check("runtime fetch builds the host jar", fetchScript.includes("host.jar"));
check("runtime fetch includes zipfs for dex2jar", fetchScript.includes("jdk.zipfs"));
check(
  "cloudstream commands are registered",
  libRs.includes("cs3::cloudstream_streams") && libRs.includes("cs3::cloudstream_test"),
);
check(
  "cloudstream support stays disabled until deliberately re-enabled",
  read("src-tauri/src/scrapers.rs").includes("CLOUDSTREAM_ENABLED: bool = false"),
);
const cs3Rs = read("src-tauri/src/cs3.rs");
check("cs3 downloads are hash-checked", cs3Rs.includes("sha256_hex"));
check("cs3 runtime resolves beside the app", cs3Rs.includes("cs3-runtime"));

if (failures > 0) {
  console.error(`${failures} scraper check(s) failed`);
  process.exit(1);
}
console.log("all scraper checks passed");
