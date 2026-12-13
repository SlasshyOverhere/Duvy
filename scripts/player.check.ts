// Player HUD regression checks. Run with: bun scripts/player.check.ts
import { readFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const read = (rel: string) => readFileSync(root + rel, "utf8");
const lineAt = (text: string, index: number) => text.slice(0, index).split("\n").length;

type Rule = { selector: string; parts: string[]; decls: Record<string, string>; media: string };

function parseCss(css: string): Rule[] {
  const src = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const rules: Rule[] = [];
  const stack: string[] = [];
  let i = 0;
  let start = 0;
  while (i < src.length) {
    const ch = src[i];
    if (ch === "{") {
      const prelude = src.slice(start, i).trim().replace(/\s+/g, " ");
      if (prelude.startsWith("@")) {
        stack.push(prelude);
        i += 1;
        start = i;
        continue;
      }
      const end = src.indexOf("}", i);
      if (end < 0) break;
      const decls: Record<string, string> = {};
      for (const chunk of src.slice(i + 1, end).split(";")) {
        const at = chunk.indexOf(":");
        if (at < 0) continue;
        decls[chunk.slice(0, at).trim().toLowerCase()] = chunk.slice(at + 1).trim().replace(/\s+/g, " ");
      }
      rules.push({
        selector: prelude,
        parts: prelude.split(",").map((p) => p.trim().replace(/\s+/g, " ")).filter(Boolean),
        decls,
        media: stack.join(" "),
      });
      i = end + 1;
      start = i;
      continue;
    }
    if (ch === "}") {
      stack.pop();
      i += 1;
      start = i;
      continue;
    }
    i += 1;
  }
  return rules;
}

// Walk a JSX opening tag starting at `<Name`, respecting quotes, template
// literals, comments and brace depth.
function openingTag(src: string, from: number): { tag: string; end: number } | null {
  let depth = 0;
  let quote = "";
  for (let i = from; i < src.length; i += 1) {
    const ch = src[i];
    if (quote) {
      if (ch === "\\") i += 1;
      else if (ch === quote) quote = "";
      continue;
    }
    if (ch === "/" && src[i + 1] === "*") {
      const end = src.indexOf("*/", i + 2);
      if (end < 0) return null;
      i = end + 1;
      continue;
    }
    if (ch === "/" && src[i + 1] === "/") {
      const end = src.indexOf("\n", i);
      if (end < 0) return null;
      i = end;
      continue;
    }
    if (ch === '"' || ch === "'" || ch === "`") quote = ch;
    else if (ch === "{") depth += 1;
    else if (ch === "}") depth -= 1;
    else if (ch === ">" && depth === 0) return { tag: src.slice(from, i + 1), end: i + 1 };
  }
  return null;
}

const playerCssRaw = read("src/components/player/player.css");
const playerCss = parseCss(playerCssRaw);
const pageCss = parseCss(read("src/styles.css"));
const playerTsx = read("src/views/Player.tsx");
const uiTsx = read("src/components/ui.tsx");

const seekSelectors = [".pv-trackrail", ".pv-buffer", ".pv-played"];
const isSeekLayer = (rule: Rule) => seekSelectors.some((s) => rule.parts.some((p) => p.includes(s)));

const checks: Array<{ name: string; fn: () => string[] | Promise<string[]> }> = [];
const run = (name: string, fn: () => string[] | Promise<string[]>) => checks.push({ name, fn });

run("seek-bar layers share one rail", () => {
  const out: string[] = [];
  const shared = playerCss.find(
    (r) =>
      seekSelectors.every((s) => r.parts.some((p) => p.includes(s))) && r.decls["top"] === "50%",
  );
  if (!shared) out.push("player.css: no shared .pv-trackrail/.pv-buffer/.pv-played rule with top: 50%");
  if (!playerCss.some(isSeekLayer)) out.push("player.css: no seek-bar layer rules parsed");

  for (const rule of playerCss.filter(isSeekLayer)) {
    const where = `${rule.selector}${rule.media ? ` ${rule.media}` : ""}`;
    if (/translateY/.test(rule.decls["transform"] ?? "")) {
      out.push(`${where}: transform: ${rule.decls["transform"]} lifts the bar off the rail`);
    }
    if (rule.decls["top"] && rule.decls["top"] !== "50%") {
      out.push(`${where}: top: ${rule.decls["top"]} disagrees with the shared top: 50%`);
    }
    const marginTop = rule.decls["margin-top"];
    if (marginTop) {
      const height = rule.decls["height"] ? parseFloat(rule.decls["height"]) : 6;
      const want = -height / 2;
      if (!Number.isFinite(parseFloat(marginTop)) || Math.abs(parseFloat(marginTop) - want) > 0.01) {
        out.push(`${where}: margin-top: ${marginTop} does not centre a ${height}px bar (want ${want}px)`);
      }
    }
  }
  for (const rule of pageCss) {
    const hit = rule.parts.find((p) => p.includes(".pv-played") || p.includes(".pv-buffer"));
    if (hit) out.push(`styles.css: ${hit} still styled here, the timeline lives in player.css`);
  }
  return out;
});

run("centre transport is centred", () => {
  const out: string[] = [];
  // The transport lives in the bottom bar now; the old `.pv-center` overlay is gone.
  const rules = playerCss.filter((r) => r.parts.includes(".pv .pv-controls"));
  if (!rules.length) return ["player.css: no .pv .pv-controls rule"];
  if (!rules.some((r) => r.decls["align-items"] === "center")) {
    out.push(".pv .pv-controls: transport is not vertically centred");
  }
  return out;
});

run("panels fit the viewport", () => {
  const out: string[] = [];
  const body = playerCss.filter((r) => r.parts.includes(".pv .pv-overlay-body"));
  const bounded = body.some((r) => /(100vh|100dvh|100%)/.test(r.decls["max-height"] ?? ""));
  // Either the body scrolls, or its content wrapper does while Close stays put.
  const scrolls = [...body, ...playerCss.filter((r) => r.parts.includes(".pv .pv-overlay-scroll"))].some(
    (r) => ["overflow", "overflow-y"].some((k) => /(auto|scroll|hidden)/.test(r.decls[k] ?? "")),
  );
  if (!bounded || !scrolls) {
    out.push(".pv .pv-overlay-body: needs a bounded max-height and a scrolling body or .pv-overlay-scroll");
  }

  for (const selector of [".pv .pv-rails", ".pv .pv-rail"]) {
    const rules = playerCss.filter((r) => r.parts.includes(selector));
    if (!rules.some((r) => r.decls["min-height"] === "0")) {
      out.push(`${selector}: missing min-height: 0`);
    }
  }

  for (const rule of playerCss.filter((r) => r.parts.some((p) => p.includes(".pv-rail")))) {
    const cap = rule.decls["max-height"];
    // A viewport-relative cap can never outgrow the window; only a fixed px cap can.
    if (cap && /px/.test(cap) && !/(vh|vw|%)/.test(cap)) {
      out.push(`${rule.selector}: max-height: ${cap} can exceed the panel-to-window space`);
    }
  }

  const overlays = playerCss.filter((r) => r.parts.includes(".pv .pv-overlay"));
  if (!overlays.length) out.push(".pv .pv-overlay: rule missing");
  for (const rule of overlays) {
    const padding = rule.decls["padding"];
    if (!padding) continue;
    const v = padding.split(" ");
    const bottom = v.length >= 3 ? v[2] : v.length === 2 ? v[1] : v[0];
    const px = parseFloat(bottom);
    const where = `.pv .pv-overlay${rule.media ? ` ${rule.media}` : ""}`;
    if (!/px$/.test(bottom) || !Number.isFinite(px) || px < 24) {
      out.push(`${where}: bottom padding ${bottom} is under 24px`);
    }
  }
  return out;
});

run("the tag scanner survives comments and template strings", () => {
  const out: string[] = [];
  const cases = [
    '<Icon name={paused ? "pause" : "play"} size={26} />',
    '<button /* a > in a comment */ type="button" aria-label={`Play ${title} > now`}>',
    '<button type="button" title="a > b">',
    "<button // a > in a line comment\n type=\"button\">",
  ];
  for (const source of cases) {
    const got = openingTag(source, 0);
    if (!got) out.push(`no tag found in ${JSON.stringify(source)}`);
    else if (got.tag !== source) out.push(`cut at ${JSON.stringify(got.tag)}`);
  }
  return out;
});

run("pause is deterministic", () => {
  const out: string[] = [];
  if (/toggl[ea]-pause/.test(playerTsx)) out.push('Player.tsx still sends "toggle-pause"');

  // One sender, and it sends a state value: a toggle sent from two places is
  // what cancels itself out.
  const sites = [...playerTsx.matchAll(/send\(\s*["']pause["']\s*,\s*([^)]*)\)/g)];
  if (sites.length !== 1) {
    return [...out, `${sites.length} send("pause") sites, want exactly 1`];
  }
  const arg = sites[0][1].trim();
  if (!/^!?\s*[A-Za-z_$][\w$]*(?:\.[\w$]+)*$/.test(arg) || /^(?:true|false|null|undefined)$/.test(arg)) {
    out.push(`send("pause", ${arg}) sends a constant instead of the target state`);
  }

  let helper = "";
  for (const m of playerTsx.matchAll(/send\(\s*["']pause["']/g)) {
    const before = playerTsx.slice(Math.max(0, (m.index ?? 0) - 600), m.index);
    const decls = [...before.matchAll(/(?:const|let|function)\s+(\w+)/g)];
    if (decls.length) {
      helper = decls[decls.length - 1][1];
      break;
    }
  }
  if (!helper) return [...out, 'no pause helper: expected a helper that sends "pause" with a boolean'];
  if (!/send\(\s*["']pause["']\s*,\s*[^)\s]/.test(playerTsx)) {
    out.push(`helper ${helper} sends "pause" without a boolean value`);
  }

  const calls = (text: string) => new RegExp(`\\b${helper}(?:\\s*\\(|\\s*\\})`).test(text);
  const keyboard = playerTsx.indexOf('case "K":');
  if (keyboard < 0) out.push('keyboard: no case "K": branch');
  else {
    // The branch may contain early breaks, so end it at the next case label.
    const end = playerTsx.indexOf('case "ArrowLeft":', keyboard);
    const branch = playerTsx.slice(keyboard, end < 0 ? keyboard + 600 : end);
    if (!calls(branch)) out.push(`keyboard Space/K branch does not call ${helper}()`);
    else if (/\bsend\(\s*["']pause["']/.test(branch))
      out.push("keyboard Space/K branch calls the sender directly");
  }

  const surface = playerTsx.indexOf("target.closest(\"button, input, [role='slider'], a\")");
  if (surface < 0) out.push("surface click handler not found");
  else {
    const handler = playerTsx.slice(Math.max(0, surface - 400), surface + 1200);
    if (!calls(handler)) out.push(`surface click handler does not call ${helper}()`);
    else if (/\bsend\(\s*["']pause["']/.test(handler))
      out.push("surface click handler calls the sender directly");
  }

  const centre = playerTsx.search(/aria-label=\{(?:local\.)?paused \? "Play" : "Pause"\}/);
  if (centre < 0) out.push("centre play/pause button not found");
  else {
    const open = playerTsx.lastIndexOf("<button", centre);
    const tag = open < 0 ? null : openingTag(playerTsx, open);
    if (!tag) out.push("centre pause button tag not parsed");
    else if (!calls(tag.tag)) out.push(`centre pause button does not call ${helper}()`);
    else if (/\bsend\(\s*["']pause["']/.test(tag.tag))
      out.push("centre pause button calls the sender directly");
  }
  return out;
});

run("icon names exist", () => {
  const union = uiTsx.match(/export type IconName =([\s\S]*?);/);
  if (!union) return ["ui.tsx: IconName union not found"];
  const names = new Set([...union[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]));
  const out: string[] = [];
  const tags = [...playerTsx.matchAll(/<Icon\b/g)];
  if (!tags.length) out.push("Player.tsx: no <Icon> usages found");
  for (const m of tags) {
    const tag = openingTag(playerTsx, m.index ?? 0);
    if (!tag) continue;
    const at = tag.tag.search(/\bname\s*=/);
    if (at < 0) continue;
    const value = tag.tag.slice(at + 5).trimStart();
    let literals: string[] = [];
    if (value.startsWith('"')) {
      literals = [value.slice(1, value.indexOf('"', 1))];
    } else if (value.startsWith("{")) {
      let depth = 0;
      let end = 0;
      for (let i = 0; i < value.length; i += 1) {
        if (value[i] === "{") depth += 1;
        else if (value[i] === "}") {
          depth -= 1;
          if (depth === 0) {
            end = i;
            break;
          }
        }
      }
      const expr = value.slice(1, end);
      literals = [...expr.matchAll(/["']([^"']+)["']/g)].map((x) => x[1]);
    }
    for (const name of literals) {
      if (!names.has(name)) {
        out.push(`Player.tsx:${lineAt(playerTsx, m.index ?? 0)} Icon name "${name}" is not in IconName`);
      }
    }
  }
  return out;
});

run("buttons declare type", () => {
  const out: string[] = [];
  const tags = [...playerTsx.matchAll(/<button\b/g)];
  if (!tags.length) return ["Player.tsx: no <button> tags found"];
  for (const m of tags) {
    const tag = openingTag(playerTsx, m.index ?? 0);
    if (!tag) continue;
    if (!/\btype\s*=\s*["']button["']/.test(tag.tag)) {
      out.push(`Player.tsx:${lineAt(playerTsx, m.index ?? 0)} <button> without type="button"`);
    }
  }
  return out;
});

run("no glass over video", () => {
  const css = playerCssRaw.replace(/\/\*[\s\S]*?\*\//g, "");
  return /backdrop-filter/.test(css)
    ? ["player.css: backdrop-filter cannot sample a native mpv surface"]
    : [];
});

run("buffer maths", async () => {
  const out: string[] = [];
  const mod = (await import(pathToFileURL(root + "src/lib/format.ts").href)) as Record<string, unknown>;
  const bufferPercent = mod.bufferPercent;
  if (typeof bufferPercent !== "function") {
    return ['src/lib/format.ts does not export bufferPercent(position, buffered, duration)'];
  }
  const fn = bufferPercent as (p: number, b: number, d: number) => number;
  const cases: Array<[string, number, number]> = [
    ["(100, 50, 200)", fn(100, 50, 200), 75],
    ["overshoot (100, 500, 200)", fn(100, 500, 200), 100],
    ["duration 0", fn(100, 50, 0), 0],
    ["NaN position", fn(Number.NaN, 50, 200), 0],
    ["Infinity duration", fn(100, 50, Number.POSITIVE_INFINITY), 0],
  ];
  for (const [label, got, want] of cases) {
    if (!Number.isFinite(got) || Math.abs(got - want) > 1e-9) {
      out.push(`bufferPercent ${label} = ${got}, want ${want}`);
    }
  }
  return out;
});

run("subtitle variants keep their context", async () => {
  const out: string[] = [];
  const mod = (await import(pathToFileURL(root + "src/components/player/hud.ts").href)) as Record<
    string,
    unknown
  >;
  type Variant = { label: string };
  type Group = { lang: string; variants: Variant[] };
  const group = mod.groupSubtitles as (tracks: unknown[], addons: unknown[]) => Group[];
  const language = mod.langLabel as (value: string) => string;
  if (typeof group !== "function" || typeof language !== "function") {
    return ["hud.ts does not export groupSubtitles and langLabel"];
  }

  const groups = group([], [
    { id: "a", url: "a.srt", lang: "English SDH", addon: "OpenSubtitles" },
    { id: "b", url: "b.srt", lang: "English", label: "English [CC]", addon: "OpenSubtitles" },
  ]);
  if (groups.length !== 1 || groups[0].lang !== "English") {
    out.push(`groups = ${JSON.stringify(groups.map((group) => group.lang))}, want ["English"]`);
  }
  const labels = new Set(groups[0]?.variants.map((variant) => variant.label));
  for (const want of ["English SDH", "English [CC]"]) {
    if (!labels.has(want)) out.push(`missing variant label ${want}`);
  }
  if (language("Spanish (Latin America)") !== "Spanish") {
    out.push("langLabel('Spanish (Latin America)') does not reduce to Spanish");
  }
  return out;
});

run("the loaded addon owns its external track", async () => {
  const out: string[] = [];
  const mod = (await import(pathToFileURL(root + "src/components/player/hud.ts").href)) as Record<
    string,
    unknown
  >;
  type Row = { id: number; label: string; external: boolean };
  const filter = mod.withoutLoadedAddon as (tracks: Row[], label?: string) => Row[];
  if (typeof filter !== "function") return ["hud.ts does not export withoutLoadedAddon"];
  const tracks: Row[] = [
    { id: 1, label: "English SDH", external: false },
    { id: 2, label: "English SDH", external: true },
    { id: 3, label: "English (CC)", external: true },
    { id: 4, label: "Comments.srt", external: true },
  ];
  const exact = filter(tracks, "English SDH").map((track) => track.id);
  if (exact.join() !== "1,3,4") out.push(`exact labels = ${exact.join()}, want 1,3,4`);
  const suffix = filter(tracks, "CC").map((track) => track.id);
  if (suffix.join() !== "1,2,4") out.push(`suffix labels = ${suffix.join()}, want 1,2,4`);
  return out;
});

run("catch-up marking spans seasons", async () => {
  const out: string[] = [];
  const mod = (await import(pathToFileURL(root + "src/lib/format.ts").href)) as Record<string, unknown>;
  const upTo = mod.episodesUpTo;
  if (typeof upTo !== "function") {
    return ["src/lib/format.ts does not export episodesUpTo(videos, target)"];
  }
  const fn = upTo as (videos: Array<{ id: string }>, target: { id: string }) => Array<{ id: string }>;
  // Six seasons of three, shuffled, plus Specials (season 0).
  const show = [
    { id: "s2e3", season: 2, episode: 3 },
    { id: "s1e1", season: 1, episode: 1 },
    { id: "s0e1", season: 0, episode: 1 },
    { id: "s1e2", season: 1, episode: 2 },
    { id: "s6e2", season: 6, episode: 2 },
    { id: "s3e1", season: 3, episode: 1 },
  ];
  const cases: Array<[string, { season: number; episode: number }, string[]]> = [
    ["end of season 1", { season: 1, episode: 2 }, ["s1e1", "s1e2"]],
    ["start of season 2", { season: 2, episode: 3 }, ["s1e1", "s1e2", "s2e3"]],
    ["late season 6", { season: 6, episode: 2 }, ["s1e1", "s1e2", "s2e3", "s3e1", "s6e2"]],
    // A special only marks other specials, never the whole show.
    ["a special", { season: 0, episode: 1 }, ["s0e1"]],
  ];
  for (const [label, target, want] of cases) {
    const got = fn(show, target).map((video) => video.id).sort();
    if (got.join() !== want.slice().sort().join()) {
      out.push(`episodesUpTo ${label} = [${got}], want [${want}]`);
    }
  }
  return out;
});

let failed = 0;
for (const { name, fn } of checks) {
  let detail: string[];
  try {
    detail = await fn();
  } catch (error) {
    detail = [`threw: ${(error as Error).message}`];
  }
  if (detail.length === 0) {
    console.log(`PASS  ${name}`);
  } else {
    failed += 1;
    console.log(`FAIL  ${name}`);
    for (const line of detail) console.log(`      - ${line}`);
  }
}
console.log(`\n${checks.length - failed} passed, ${failed} failed`);
process.exit(failed === 0 ? 0 : 1);
