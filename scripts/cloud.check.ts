// Cloud regression sentinels: structural checks the other suites do not cover.
import { readFileSync } from "node:fs";
import { join } from "node:path";

const root = join(import.meta.dir, "..");
const read = (rel: string) => readFileSync(join(root, rel), "utf8");

let failed = 0;
function run(name: string, fn: () => string[]) {
  let out: string[] = [];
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

/** Brace balance with comments stripped: an unclosed block silently
 *  conditionalizes everything after it (the cloud.css incident). */
function braceBalance(css: string): string[] {
  const problems: string[] = [];
  let depth = 0;
  let i = 0;
  let line = 1;
  let state: "code" | "comment" | "squote" | "dquote" = "code";
  while (i < css.length) {
    const ch = css[i];
    const next = css[i + 1] ?? "";
    if (ch === "\n") line += 1;
    if (state === "comment") {
      if (ch === "*" && next === "/") {
        state = "code";
        i += 2;
        continue;
      }
      i += 1;
      continue;
    }
    if (state === "squote" || state === "dquote") {
      const quote = state === "squote" ? "'" : '"';
      if (ch === "\\") {
        i += 2;
        continue;
      }
      if (ch === quote) state = "code";
      i += 1;
      continue;
    }
    if (ch === "/" && next === "*") {
      state = "comment";
      i += 2;
      continue;
    }
    if (ch === "'") state = "squote";
    else if (ch === '"') state = "dquote";
    else if (ch === "{") depth += 1;
    else if (ch === "}") depth -= 1;
    if (depth < 0) {
      problems.push("unmatched closing brace near line " + line);
      depth = 0;
    }
    i += 1;
  }
  if (depth !== 0) problems.push(depth + " unclosed block(s) at end of file");
  return problems;
}

run("cloud.css blocks are balanced", () => braceBalance(read("src/views/cloud/cloud.css")));

run("command lists agree across build, handler and capability files", () => {
  const problems: string[] = [];
  const build = read("src-tauri/build.rs");
  const commandsBlock = build.slice(build.indexOf("COMMANDS"), build.indexOf("];", build.indexOf("COMMANDS")));
  const fromBuild = new Set([...commandsBlock.matchAll(/"([a-z_][a-z0-9_]*)"/g)].map((m) => m[1]));
  const lib = read("src-tauri/src/lib.rs");
  const handlerBlock = lib.slice(lib.indexOf("generate_handler!["), lib.indexOf("]", lib.indexOf("generate_handler![")));
  const fromHandler = new Set(
    [...handlerBlock.matchAll(/([a-z_][a-z0-9_]*),/g)].map((m) => m[1]),
  );
  const capability = JSON.parse(read("src-tauri/capabilities/default.json")) as {
    permissions: unknown[];
  };
  const fromCapability = new Set(
    capability.permissions
      .filter((p): p is string => typeof p === "string" && p.startsWith("allow-"))
      .map((p) => p.slice("allow-".length).replaceAll("-", "_")),
  );
  const diff = (label: string, a: Set<string>, b: Set<string>) => {
    for (const item of a) if (!b.has(item)) problems.push(label + " only: " + item);
    for (const item of b) if (!a.has(item)) problems.push(label + " missing: " + item);
  };
  diff("build.rs vs handler", fromBuild, fromHandler);
  diff("capability vs handler", fromCapability, fromHandler);
  return problems;
});

run("the auth broker is opt-in, not forced", () => {
  const problems: string[] = [];
  const settings = read("src-tauri/src/cloud/settings.rs");
  if (!settings.includes("return String::new();")) {
    problems.push("sanitize_auth_server_url no longer disables on empty input");
  }
  const types = read("src/lib/cloud/types.ts");
  if (!types.includes("driveClientSecret")) problems.push("CloudSettings lost driveClientSecret");
  if (!types.includes("authServerUrl")) problems.push("CloudSettings lost authServerUrl");
  const store = read("src/lib/cloud/store.tsx");
  if (!store.includes("driveClientSecret: readString")) {
    problems.push("cloud store normalizeSettings drops driveClientSecret");
  }
  return problems;
});

run("no dead cloud language settings remain", () => {
  const problems: string[] = [];
  for (const rel of [
    "src-tauri/src/cloud/settings.rs",
    "src/lib/cloud/types.ts",
    "src/lib/cloud/store.tsx",
    "src/views/cloud/CloudSettings.tsx",
  ]) {
    if (read(rel).includes("preferredAudioLanguage") || read(rel).includes("preferred_audio_language")) {
      problems.push(rel + " still carries the dead preferred-language field");
    }
  }
  return problems;
});

console.log(failed === 0 ? "\nall cloud checks passed" : "\n" + failed + " cloud check(s) failed");
process.exit(failed === 0 ? 0 : 1);
