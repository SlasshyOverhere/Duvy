// Parent side of the scraper sandbox: one short-lived Worker per run, fetch
// requests forwarded to Rust, results cleaned into plain stream records.
//
// The script source and its arguments are the only inputs. A worker with no
// DOM, no Tauri bridge and a fetch that only Rust answers is the whole
// boundary, the same shape Nuvio's Hermes sandbox gives its providers.
import { api } from "../bridge";

export interface ScraperRunArgs {
  tmdbId: string;
  mediaType: string;
  season?: number | null;
  episode?: number | null;
}

export interface ScraperRunResult {
  /** Plain records, already field-checked; Rust turns them into picker rows. */
  streams: Record<string, unknown>[];
  logs: string[];
}

const MAX_STREAMS = 100;
const MAX_LOGS = 200;
const STREAM_FIELDS = [
  "name",
  "title",
  "description",
  "url",
  "quality",
  "size",
  "provider",
  "type",
  "infoHash",
  "info_hash",
  "fileIdx",
  "externalUrl",
] as const;

/** Duvy says "series"; Nuvio providers say "tv". */
export function nuvioMediaType(mediaType: string): string {
  return mediaType === "series" ? "tv" : mediaType;
}

/** The TMDB id a scraper needs, from a details record or a `tmdb:` id. */
export function scraperTmdbId(id: string, tmdbId?: number | null): string | null {
  if (tmdbId != null && Number.isFinite(tmdbId) && tmdbId > 0) return String(Math.floor(tmdbId));
  const match = /^tmdb:(?:movie|tv|series):(\d+)$/.exec(id.trim());
  return match ? match[1] : null;
}

function text(value: unknown): string {
  return typeof value === "string" ? value : "";
}

function cleanHeaders(value: unknown): Record<string, string> | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value)) return undefined;
  const out: Record<string, string> = {};
  for (const [key, entry] of Object.entries(value as Record<string, unknown>)) {
    if (Object.keys(out).length >= 20) break;
    if (typeof entry !== "string" || /[\r\n]/.test(entry)) continue;
    out[key.slice(0, 64)] = entry.slice(0, 2048);
  }
  return Object.keys(out).length ? out : undefined;
}

/**
 * A provider's return value is untrusted: keep plain records with a url,
 * string fields only, and playback headers within the caps Rust re-checks.
 */
export function cleanStreams(value: unknown): Record<string, unknown>[] {
  if (!Array.isArray(value)) return [];
  const out: Record<string, unknown>[] = [];
  for (const entry of value) {
    if (out.length >= MAX_STREAMS) break;
    if (!entry || typeof entry !== "object" || Array.isArray(entry)) continue;
    const raw = entry as Record<string, unknown>;
    const url = text(raw.url).trim();
    if (!url) continue;
    const stream: Record<string, unknown> = { url: url.slice(0, 8192) };
    for (const field of STREAM_FIELDS) {
      if (field === "url") continue;
      const fieldValue = raw[field];
      if (typeof fieldValue === "string" && fieldValue) stream[field] = fieldValue.slice(0, 2048);
      else if (typeof fieldValue === "number" && field === "size") stream.size = fieldValue;
      else if (typeof fieldValue === "number" && field === "fileIdx" && Number.isFinite(fieldValue))
        stream.fileIdx = Math.floor(fieldValue);
    }
    if (typeof raw.size === "number" && Number.isFinite(raw.size)) stream.size = raw.size;
    const headers = cleanHeaders(raw.headers);
    if (headers) stream.headers = headers;
    out.push(stream);
  }
  return out;
}

interface WorkerReply {
  type?: unknown;
  id?: unknown;
  streams?: unknown;
  message?: unknown;
  text?: unknown;
  url?: unknown;
  method?: unknown;
  headers?: unknown;
  body?: unknown;
  bodyBase64?: unknown;
  response?: unknown;
}

const DEFAULT_TIMEOUT_MS = 30_000;

/**
 * Run one provider script to completion. The worker always ends with the
 * call, success or not: a hung script is terminated at the timeout.
 */
export function runScraper(
  source: string,
  args: ScraperRunArgs,
  options?: { timeoutMs?: number; providerId?: string | null },
): Promise<ScraperRunResult> {
  const timeoutMs = options?.timeoutMs ?? DEFAULT_TIMEOUT_MS;
  if (typeof Worker === "undefined") {
    return Promise.reject(new Error("Scrapers need a browser worker, which this context has none"));
  }
  const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
  const logs: string[] = [];

  return new Promise<ScraperRunResult>((resolvePromise, rejectPromise) => {
    let settled = false;
    const finish = (settle: () => void) => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      worker.terminate();
      settle();
    };
    const timer = window.setTimeout(() => {
      finish(() => rejectPromise(new Error(`This scraper timed out after ${Math.round(timeoutMs / 1000)}s`)));
    }, timeoutMs);

    worker.onmessage = (event: MessageEvent) => {
      const data = (event.data ?? {}) as WorkerReply;
      if (data.type === "log") {
        if (logs.length < MAX_LOGS && typeof data.text === "string") logs.push(data.text);
        return;
      }
      if (data.type === "fetch") {
        const id = Number(data.id);
        const headers =
          data.headers && typeof data.headers === "object" && !Array.isArray(data.headers)
            ? (data.headers as Record<string, unknown>)
            : {};
        api.scrapers
          .httpFetch({
            url: String(data.url ?? ""),
            method: String(data.method ?? "GET"),
            headers: Object.fromEntries(
              Object.entries(headers).map(([key, value]) => [key, String(value)]),
            ),
            body: typeof data.body === "string" ? data.body : null,
            bodyBase64: typeof data.bodyBase64 === "string" ? data.bodyBase64 : null,
          })
          .then((response) => {
            if (!settled) worker.postMessage({ type: "fetch-result", id, response });
          })
          .catch((error: unknown) => {
            if (settled) return;
            const message = error instanceof Error ? error.message : String(error);
            worker.postMessage({ type: "fetch-error", id, message });
          });
        return;
      }
      if (data.type === "done") {
        const streams = cleanStreams(data.streams);
        finish(() => resolvePromise({ streams, logs }));
        return;
      }
      if (data.type === "error") {
        const message = typeof data.message === "string" ? data.message : "This scraper failed";
        finish(() => rejectPromise(new Error(message)));
      }
    };
    worker.onerror = (event: ErrorEvent) => {
      finish(() => rejectPromise(new Error(event.message || "This scraper failed to start")));
    };

    worker.postMessage({
      type: "run",
      source,
      providerId: options?.providerId ?? null,
      args: [
        args.tmdbId,
        nuvioMediaType(args.mediaType),
        args.season ?? null,
        args.episode ?? null,
      ],
    });
  });
}

export interface ProbedProvider {
  id: string;
  name: string;
}

/**
 * Load a file in the sandbox without running it and list the providers it
 * declares (`scrapers: [{ id, name, getStreams }, …]`). Empty for a plain
 * single-`getStreams` file. Network is disabled during the probe.
 */
export function probeScraperProviders(source: string): Promise<ProbedProvider[]> {
  if (typeof Worker === "undefined") return Promise.resolve([]);
  const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
  return new Promise((resolvePromise, rejectPromise) => {
    let settled = false;
    const finish = (settle: () => void) => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      worker.terminate();
      settle();
    };
    const timer = window.setTimeout(() => {
      finish(() => rejectPromise(new Error("Inspecting that file timed out")));
    }, 10_000);
    worker.onmessage = (event: MessageEvent) => {
      const data = (event.data ?? {}) as WorkerReply & { providers?: unknown };
      if (data.type === "probe-result") {
        const providers = Array.isArray(data.providers)
          ? data.providers
              .filter(
                (entry): entry is ProbedProvider =>
                  !!entry &&
                  typeof entry === "object" &&
                  typeof (entry as ProbedProvider).name === "string",
              )
              .map((entry) => ({
                id: typeof entry.id === "string" ? entry.id : "",
                name: entry.name,
              }))
          : [];
        finish(() => resolvePromise(providers));
      } else if (data.type === "error") {
        finish(() =>
          rejectPromise(
            new Error(typeof data.message === "string" ? data.message : "That file could not be read"),
          ),
        );
      }
    };
    worker.onerror = (event: ErrorEvent) => {
      finish(() => rejectPromise(new Error(event.message || "That file could not be read")));
    };
    worker.postMessage({ type: "probe", source });
  });
}
