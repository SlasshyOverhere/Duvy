/* Title logo art, cached by meta id so the player can show it on the first
   frame instead of waiting for a metadata round trip. */

const ART_KEY = "duvy:logos";
const ART_LIMIT = 300;

/** Remote art is only ever a raster image; anything else is dropped on the way in. */
function usableLogo(logo: string | null | undefined): logo is string {
  if (!logo) return false;
  return /^(https?:\/\/|data:image\/(?:png|jpe?g|gif|webp|avif)[;,])/i.test(logo);
}

// Session copy: the player asks for a logo on every tick, and re-parsing the
// whole store each time is the one thing that made this a hot path.
let memory: Record<string, string> | null = null;

function readArt(): Record<string, string> {
  if (memory) return memory;
  try {
    const raw = window.localStorage.getItem(ART_KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : null;
    memory =
      parsed && typeof parsed === "object" && !Array.isArray(parsed)
        ? (parsed as Record<string, string>)
        : {};
  } catch {
    memory = {};
  }
  return memory;
}

function writeArt(all: Record<string, string>) {
  try {
    const keys = Object.keys(all);
    for (const stale of keys.slice(0, Math.max(0, keys.length - ART_LIMIT))) delete all[stale];
    memory = all;
    window.localStorage.setItem(ART_KEY, JSON.stringify(all));
  } catch {
    // Storage can be blocked; the player falls back to the title text.
  }
}

/** One read and one write for a whole feed instead of one per card. */
export function rememberLogos(
  entries: Array<{ id: string | null | undefined; logo: string | null | undefined }>,
): void {
  const all = readArt();
  let changed = false;
  for (const entry of entries) {
    if (!entry.id || !usableLogo(entry.logo)) continue;
    if (all[entry.id] === entry.logo) continue;
    all[entry.id] = entry.logo;
    changed = true;
  }
  if (changed) writeArt(all);
}

export function rememberedLogo(metaId: string | null | undefined): string | null {
  if (!metaId) return null;
  const hit: unknown = readArt()[metaId];
  return typeof hit === "string" && usableLogo(hit) ? hit : null;
}
