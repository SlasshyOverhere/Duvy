// Scraper worker: runs one Nuvio-compatible script in a module Web Worker.
//
// A worker has no DOM and no Tauri bridge, which is the point: script code
// gets fetch (below), cheerio, crypto-js and timers, and nothing else. The
// parent page answers fetch requests through Rust's guarded HTTP client, so
// CORS never applies and the SSRF rules hold for scraper traffic too. Module
// workers load in both Vite dev and production builds, and provider scripts
// are loaded with a dynamic import of a blob URL.
import * as cheerio from "cheerio";
import { transformImports } from "./transform";
import CryptoJS from "crypto-js";

type Dict = Record<string, unknown>;

interface Scope {
  onmessage: ((event: MessageEvent) => void) | null;
  postMessage(message: unknown): void;
  fetch: typeof fetch;
  console: Console;
  CryptoJS: typeof CryptoJS;
  require: (name: string) => unknown;
  module: { exports: Dict };
  exports: Dict;
  global: Scope;
  getStreams?: unknown;
  [key: string]: unknown;
}

const scope = self as unknown as Scope;

const MAX_LOGS = 200;
let logLines = 0;

function formatLog(args: unknown[]): string {
  return args
    .map((arg) => {
      if (typeof arg === "string") return arg;
      if (arg instanceof Error) return arg.message;
      try {
        return String(arg);
      } catch {
        return "";
      }
    })
    .join(" ")
    .slice(0, 500);
}

function capture(level: string) {
  return (...args: unknown[]) => {
    if (logLines >= MAX_LOGS) return;
    logLines += 1;
    scope.postMessage({ type: "log", text: `${level}: ${formatLog(args)}` });
  };
}

// Script console output goes to the parent as test logs; it never reaches the
// app console, so a chatty scraper cannot flood the real one.
scope.console = {
  log: capture("log"),
  info: capture("info"),
  warn: capture("warn"),
  error: capture("error"),
  debug: capture("debug"),
} as Console;

// The modules Nuvio preloads for its Hermes runtime. Built provider files
// call require("cheerio-without-node-native") and require("crypto-js") and
// read them through esbuild's __toESM interop, so the cheerio entry carries
// both the named exports and a default pointing at itself.
const cheerioModule = { ...cheerio, default: cheerio };
const availableModules: Record<string, unknown> = {
  cheerio,
  "cheerio-without-node-native": cheerioModule,
  "crypto-js": CryptoJS,
};

scope.require = (name: string) => {
  if (name in availableModules) return availableModules[name];
  throw new Error(
    `Module "${name}" is not available in Duvy's scraper runtime (available: cheerio-without-node-native, crypto-js)`,
  );
};
scope.CryptoJS = CryptoJS;
scope.global = scope;

interface PendingFetch {
  resolve: (value: Dict) => void;
  reject: (error: Error) => void;
}

const pending = new Map<number, PendingFetch>();
let nextFetchId = 1;

function headersToRecord(input: Headers | [string, string][] | Dict | undefined): Dict {
  const out: Dict = {};
  if (!input) return out;
  if (input instanceof Headers) {
    input.forEach((value, key) => {
      out[key] = value;
    });
    return out;
  }
  if (Array.isArray(input)) {
    for (const [key, value] of input) out[String(key)] = String(value);
    return out;
  }
  for (const [key, value] of Object.entries(input)) {
    if (value != null) out[key] = String(value);
  }
  return out;
}

function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  for (let at = 0; at < bytes.length; at += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
  }
  return btoa(binary);
}

function base64ToBytes(text: string): Uint8Array {
  const binary = atob(text);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

// Text bodies ride as text; binary bodies (sealed RPC payloads) as base64 so
// no byte is mangled by a UTF-8 round trip through Rust.
async function bodyToWire(body: unknown): Promise<{ text?: string; base64?: string }> {
  if (body == null) return {};
  if (typeof body === "string") return { text: body };
  if (body instanceof URLSearchParams) return { text: body.toString() };
  if (body instanceof ArrayBuffer) return { base64: bytesToBase64(new Uint8Array(body)) };
  if (ArrayBuffer.isView(body)) {
    const view = body as ArrayBufferView;
    return { base64: bytesToBase64(new Uint8Array(view.buffer, view.byteOffset, view.byteLength)) };
  }
  if (typeof FormData !== "undefined" && body instanceof FormData) {
    throw new Error("FormData request bodies are not supported in Duvy scrapers; send a string body");
  }
  return { text: String(body) };
}

let probing = false;

/** fetch() backed by the parent page: every request round-trips to Rust. */
const bridgedFetch: typeof fetch = async (input, init) => {
  // Probing only reads exports; a top-level fetch there would hang the import.
  if (probing) throw new Error("Network is disabled while inspecting a scraper file");
  let url: string;
  let method = init?.method ?? "GET";
  let headers = headersToRecord(
    init?.headers as Headers | [string, string][] | Dict | undefined,
  );
  let body = init?.body as unknown;

  if (typeof input === "string") {
    url = input;
  } else if (input instanceof URL) {
    url = input.href;
  } else if (input instanceof Request) {
    url = input.url;
    method = init?.method ?? input.method;
    if (!init?.headers) headers = headersToRecord(input.headers);
    if (body == null && method !== "GET" && method !== "HEAD") {
      body = await input.clone().text();
    }
  } else {
    url = String(input);
  }

  const wire = await bodyToWire(body);
  const id = nextFetchId++;
  const signal = init?.signal;
  const payload = await new Promise<Dict>((resolvePromise, rejectPromise) => {
    const fail = (error: Error) => {
      pending.delete(id);
      rejectPromise(error);
    };
    pending.set(id, { resolve: resolvePromise, reject: fail });
    if (signal) {
      if (signal.aborted) {
        fail(new Error("The request was aborted"));
        return;
      }
      signal.addEventListener(
        "abort",
        () => fail(new Error("The request was aborted")),
        { once: true },
      );
    }
    scope.postMessage({
      type: "fetch",
      id,
      url,
      method: method.toUpperCase(),
      headers,
      body: wire.text ?? null,
      bodyBase64: wire.base64 ?? null,
    });
  });

  const status = typeof payload.status === "number" ? payload.status : 200;
  const responseHeaders = new Headers();
  const rawHeaders = (payload.headers ?? {}) as Dict;
  for (const [key, value] of Object.entries(rawHeaders)) {
    if (value != null) responseHeaders.set(key, String(value));
  }
  const nullBody = status === 204 || status === 304;
  const bodyBytes =
    !nullBody && typeof payload.bodyBase64 === "string" && payload.bodyBase64
      ? base64ToBytes(payload.bodyBase64)
      : null;
  const response = new Response(
    nullBody ? null : bodyBytes ? (bodyBytes.buffer as ArrayBuffer) : String(payload.body ?? ""),
    {
      status: status >= 200 && status <= 599 ? status : 200,
      statusText: typeof payload.statusText === "string" ? payload.statusText : "",
      headers: responseHeaders,
    },
  );
  // A constructed Response reports an empty url; scrapers read the final one.
  try {
    Object.defineProperty(response, "url", {
      value: typeof payload.url === "string" ? payload.url : url,
      configurable: true,
    });
  } catch {
    // The constructor's url stands; headers still carry the redirect trail.
  }
  return response;
};

scope.fetch = bridgedFetch;

function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message || error.name;
  return String(error);
}

scope.__duvyRequire = scope.require;
(scope as unknown as Dict).__duvyRegisterExport = (name: string, value: unknown) => {
  scope.module.exports[name] = value;
};

interface Holders {
  moduleExports: Dict;
  namespace: Dict;
}

async function loadHolders(source: string): Promise<Holders> {
  scope.module = { exports: {} };
  scope.exports = scope.module.exports;
  const blob = new Blob([transformImports(source)], { type: "text/javascript" });
  const scriptUrl = URL.createObjectURL(blob);
  let namespace: Dict = {};
  try {
    namespace = (await import(/* @vite-ignore */ scriptUrl)) as Dict;
  } finally {
    URL.revokeObjectURL(scriptUrl);
  }
  return { moduleExports: scope.module.exports, namespace };
}

/** The providers a combined file declares, when it declares them that way. */
function scrapersArray(holders: Holders): Dict[] | null {
  const candidates: unknown[] = [
    holders.moduleExports.scrapers,
    holders.namespace.scrapers,
    (holders.namespace.default as Dict | undefined)?.scrapers,
  ];
  for (const candidate of candidates) {
    if (Array.isArray(candidate)) {
      return candidate.filter(
        (entry): entry is Dict =>
          !!entry &&
          typeof entry === "object" &&
          typeof (entry as Dict).getStreams === "function",
      );
    }
  }
  return null;
}

/** Import inspection: report the providers a file declares, run nothing. */
async function probe(source: string): Promise<void> {
  probing = true;
  try {
    const holders = await loadHolders(source);
    const providers = (scrapersArray(holders) ?? []).map((entry) => ({
      id: typeof entry.id === "string" ? entry.id : "",
      name: typeof entry.name === "string" ? entry.name : "",
    }));
    scope.postMessage({ type: "probe-result", providers });
  } finally {
    probing = false;
  }
}

async function run(source: string, args: unknown[], providerId?: unknown): Promise<void> {
  const holders = await loadHolders(source);
  const { namespace } = holders;
  let fn: unknown;
  if (typeof providerId === "string" && providerId) {
    fn = scrapersArray(holders)?.find((entry) => entry.id === providerId)?.getStreams;
  }
  if (typeof fn !== "function") {
    const exported = holders.moduleExports.getStreams;
    fn =
      typeof exported === "function"
        ? exported
        : typeof namespace.getStreams === "function"
          ? namespace.getStreams
          : typeof (namespace.default as Dict | undefined)?.getStreams === "function"
            ? (namespace.default as Dict).getStreams
            : scope.getStreams;
  }
  if (typeof fn !== "function") {
    throw new Error(
      "This script does not export getStreams(tmdbId, mediaType, season, episode)",
    );
  }
  const result = await (fn as (...values: unknown[]) => unknown)(...args);
  // Only plain data crosses back: functions and class instances drop out here
  // instead of failing the structured clone on the way.
  const streams: unknown = result == null ? [] : JSON.parse(JSON.stringify(result));
  scope.postMessage({ type: "done", streams });
}

scope.onmessage = (event: MessageEvent) => {
  const data = (event.data ?? {}) as Dict;
  if (data.type === "fetch-result") {
    const id = Number(data.id);
    pending.get(id)?.resolve((data.response ?? {}) as Dict);
    pending.delete(id);
    return;
  }
  if (data.type === "fetch-error") {
    const id = Number(data.id);
    pending.get(id)?.reject(new Error(String(data.message ?? "Request failed")));
    pending.delete(id);
    return;
  }
  if (data.type === "probe") {
    logLines = 0;
    probe(String(data.source ?? ""))
      .then(() => undefined)
      .catch((error: unknown) => {
        scope.postMessage({ type: "error", message: errorMessage(error) });
      });
    return;
  }
  if (data.type === "run") {
    logLines = 0;
    run(String(data.source ?? ""), Array.isArray(data.args) ? data.args : [], data.providerId)
      .then(() => undefined)
      .catch((error: unknown) => {
        scope.postMessage({ type: "error", message: errorMessage(error) });
      });
  }
};
