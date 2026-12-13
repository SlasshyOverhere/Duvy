// Incident suite for the Cloud-in-Sources bugs, one named case per break:
//
// 1. Takopi's Original Sin showed "No sources from Google Drive": its
//    catalogue lists a season-0 special first, Play defaulted to S00E01,
//    and Drive copies filed under S01 never matched. The play defaults in
//    Details/store now go through firstRegularEpisode (behavior below);
//    the backend title fallback covers metadata with no shared TMDB/IMDb
//    id at all (e.g. an anime addon's `kitsu:` id).
// 2. "A Call to Spy 2020 · S01E265": a codec `265` was once parsed as an
//    episode and the stale numbers stuck on the movie row. The parser
//    guards, the repair pass, and the subtitle gate each get a case here.
// 3. `bun run app` died on `Get-FileHash` not being recognized under
//    `powershell -NoProfile`: the libmpv fetch must hash via .NET only.
//
// Backend behavior (matching, enrichment, repair selection) is covered by
// the Rust unit tests named in the sentinel case; this suite pins the
// TypeScript half behaviorally and fails loudly if a guard disappears.
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { firstRegularEpisode } from "../src/lib/format.ts";
import { cloudEpisodeCode, cloudMediaSubtitle, type CloudMedia } from "../src/lib/cloud/types.ts";

const root = join(import.meta.dir, "..");
const read = (rel: string) => readFileSync(join(root, rel), "utf8");

let failed = 0;
function run(name: string, fn: () => string[]) {
  let out: string[];
  try {
    out = fn();
  } catch (error) {
    out = ["threw: " + (error instanceof Error ? error.message : String(error))];
  }
  if (out.length) {
    failed += 1;
    console.log("FAIL  " + name);
    for (const line of out) console.log("      - " + line);
  } else {
    console.log("PASS  " + name);
  }
}

function eq(problems: string[], label: string, actual: unknown, expected: unknown) {
  if (actual !== expected) {
    problems.push(`${label}: expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`);
  }
}

type V = { season?: number | null; episode?: number | null; number?: number | null; name: string };
const code = (v: V | undefined) =>
  v === undefined ? "(none)" : `S${String(v.season ?? 1).padStart(2, "0")}E${String(v.episode ?? v.number ?? 0).padStart(2, "0")}`;

run("default episode: a season-0 special listed first never leads (Takopi S00E01)", () => {
  const problems: string[] = [];
  // Cinemeta's shape for tt36988358: the compilation special comes first.
  const videos: V[] = [
    { season: 0, episode: 1, name: "Thank You, See You Tomorrow (special)" },
    { season: 1, episode: 1, name: "To You in 2016" },
    { season: 1, episode: 2, name: "Takopi's Salvation" },
    { season: 1, episode: 6, name: "To All of You in 2016" },
  ];
  eq(problems, "first regular episode", code(firstRegularEpisode(videos)), "S01E01");
  eq(problems, "picked video", firstRegularEpisode(videos)?.name, "To You in 2016");
  return problems;
});

run("default episode: unsorted, null-season, specials-only and empty lists", () => {
  const problems: string[] = [];
  eq(
    problems,
    "unsorted seasons",
    code(
      firstRegularEpisode([
        { season: 2, episode: 1, name: "s2e1" },
        { season: 1, episode: 3, name: "s1e3" },
        { season: 1, episode: 1, name: "s1e1" },
      ]),
    ),
    "S01E01",
  );
  eq(
    problems,
    "null season reads as season 1",
    code(
      firstRegularEpisode([
        { season: null, episode: 2, name: "e2" },
        { season: null, number: 1, name: "e1" },
      ]),
    ),
    "S01E01",
  );
  eq(
    problems,
    "specials-only show still defaults somewhere",
    code(
      firstRegularEpisode([
        { season: 0, episode: 2, name: "ova2" },
        { season: 0, episode: 1, name: "ova1" },
      ]),
    ),
    "S00E01",
  );
  eq(problems, "empty list", firstRegularEpisode([]), undefined);
  return problems;
});

run("movie subtitle: stray S/E numbers never render (A Call to Spy S01E265)", () => {
  const problems: string[] = [];
  const movie = {
    mediaType: "movie",
    year: 2020,
    seasonNumber: 1,
    episodeNumber: 265,
  } as unknown as CloudMedia;
  eq(problems, "movie episode code", cloudEpisodeCode(movie), "");
  eq(problems, "movie subtitle", cloudMediaSubtitle(movie), "2020 · Movie");

  const show = {
    mediaType: "tvshow",
    year: 2025,
    seasonNumber: 1,
    episodeNumber: 265,
  } as unknown as CloudMedia;
  eq(problems, "show episode code", cloudEpisodeCode(show), "");
  return problems;
});

run("episode subtitle: real episodes still render their code", () => {
  const problems: string[] = [];
  const episode = {
    mediaType: "tvepisode",
    year: 2025,
    seasonNumber: 1,
    episodeNumber: 2,
  } as unknown as CloudMedia;
  eq(problems, "episode code", cloudEpisodeCode(episode), "S01E02");
  eq(problems, "episode subtitle", cloudMediaSubtitle(episode), "2025 · S01E02");
  return problems;
});

run("sources wiring: Details and the play hunt both default via firstRegularEpisode", () => {
  const problems: string[] = [];
  const details = read("src/views/Details.tsx");
  if (!details.includes("firstRegularEpisode(details.videos)")) {
    problems.push("Details.tsx firstEpisode does not use firstRegularEpisode");
  }
  if (!/at < 0\s*\?\s*\(firstEpisode\(details\)/.test(details)) {
    problems.push("Details.tsx resumeTarget no-progress branch does not go through firstEpisode");
  }
  const store = read("src/lib/store.tsx");
  if (!store.includes("firstRegularEpisode(details.videos)")) {
    problems.push("store.tsx play hunt does not default via firstRegularEpisode");
  }
  const format = read("src/lib/format.ts");
  if (!format.includes("(video.season ?? 1) > 0")) {
    problems.push("format.ts firstRegularEpisode lost its regular-season filter");
  }
  return problems;
});

run("backend guards stay in place (enrich, title fallback, repair, spy parse)", () => {
  const problems: string[] = [];
  const enrich = read("src-tauri/src/cloud/enrich.rs");
  if (!enrich.includes("eligible.len() == 1")) {
    problems.push("enrich.rs ranked() lost the lone-candidate acceptance for romanized titles");
  }
  if (!enrich.includes("a_lone_candidate_matches_despite_a_translated_title")) {
    problems.push("enrich.rs lost the romanized-title regression test");
  }
  const playback = read("src-tauri/src/cloud/playback.rs");
  if (!playback.includes("normalize_title(parent) == wanted")) {
    problems.push("playback.rs drive_sources_for lost the title fallback");
  }
  if (!playback.includes("drive_sources_fall_back_to_title_when_no_id_is_shared")) {
    problems.push("playback.rs lost the title-fallback regression test");
  }
  const library = read("src-tauri/src/cloud/library.rs");
  if (!library.includes("m.media_type = 'movie'") || !library.includes("m.season_number IS NOT NULL")) {
    problems.push("library.rs suspicious_top_level no longer flags movies carrying episode numbers");
  }
  if (!read("src-tauri/src/cloud_tests.rs").includes("file-mismatched")) {
    problems.push("cloud_tests.rs lost the mismatched-movie repair test");
  }
  if (!read("src-tauri/src/cloud/parse.rs").includes("a_call_to_spy_is_a_movie_not_s01e265")) {
    problems.push("parse.rs lost the A Call to Spy S01E265 regression test");
  }
  return problems;
});

run("libmpv fetch: no Get-FileHash dependency and SelfTest passes under -NoProfile", () => {
  const problems: string[] = [];
  const script = read("scripts/fetch-libmpv.ps1");
  const codeLines = script
    .split("\n")
    .filter((line) => !line.trimStart().startsWith("#"));
  if (codeLines.some((line) => line.includes("Get-FileHash"))) {
    problems.push("fetch-libmpv.ps1 calls Get-FileHash again (breaks `bun run app` under -NoProfile)");
  }
  if (!script.includes("function Get-Sha256")) {
    problems.push("fetch-libmpv.ps1 lost the .NET Get-Sha256 helper");
  }
  const result = spawnSync(
    "powershell",
    ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", join(root, "scripts/fetch-libmpv.ps1"), "-SelfTest"],
    { encoding: "utf8", timeout: 60_000 },
  );
  if (result.error) {
    const err = result.error as NodeJS.ErrnoException;
    if (err.code === "ENOENT") {
      console.log("      (powershell not found here; SelfTest skipped)");
      return problems;
    }
    problems.push("SelfTest spawn failed: " + err.message);
    return problems;
  }
  if (result.status !== 0) {
    problems.push(
      "fetch-libmpv.ps1 -SelfTest exited " + result.status + ": " + (result.stdout + result.stderr).trim().slice(-300),
    );
  }
  return problems;
});

console.log(failed === 0 ? "\nall cloud-sources checks passed" : "\n" + failed + " cloud-sources check(s) failed");
process.exit(failed === 0 ? 0 : 1);
