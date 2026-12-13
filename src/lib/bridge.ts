import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { rememberLogos } from "./art";
import type {
  CloudCacheInfo,
  CloudDeleteReport,
  CloudDriveAccount,
  CloudDriveStatus,
  CloudDriveFolder,
  CloudFolder,
  LocalFolder,
  CloudNotification,
  CloudLibraryFilter,
  CloudMedia,
  CloudScanStatus,
  CloudSettings,
  CloudStats,
  CloudDriveSource,
  CloudStream,
  DdlSource,
  DdlValidation,
  DownloadJob,
} from "./cloud/types";
import type {
  ScraperHttpRequest,
  ScraperHttpResponse,
  ScraperInfo,
  ScraperRepoInfo,
} from "./scrapers/types";
import type {
  AddonInfo,
  AppInfo,
  CastMember,
  Details,
  DebridProvider,
  HomeFeed,
  HomeRow,
  LibraryItem,
  MetaPreview,
  NuvioProfile,
  NuvioStatus,
  NuvioSyncReport,
  ParentalEntry,
  PersonDetails,
  PlayRequest,
  PlayerSnapshot,
  ProgressItem,
  SeasonSummary,
  Settings,
  StreamOption,
  StremioStatus,
  StremioSyncReport,
  SubtitleTrack,
  TrailerLink,
  TraktStatus,
  UpdateInfo,
  Video,
  WatchedItem,
  Network,
} from "./types";

/** Fixtures are dev-only: a release build always talks to Rust. */
const PREVIEW = import.meta.env.DEV;

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function isBrowserPreview(): boolean {
  return PREVIEW && !isTauri();
}

// Addon responses are third-party JSON and stored rows can predate this build,
// so every payload the views render is read through here first.
const META_LIMIT = 300;

type Dict = Record<string, unknown>;

function dict(value: unknown): Dict {
  return value && typeof value === "object" && !Array.isArray(value) ? (value as Dict) : {};
}

function text(value: unknown): string {
  return typeof value === "string" ? value : "";
}

function textOrNull(value: unknown): string | null {
  return typeof value === "string" && value ? value : null;
}

function blockedImageHost(hostname: string): boolean {
  let host = hostname.toLowerCase().replace(/^\[|\]$/g, "");
  if (host === "metadata.google.internal" || host === "metadata.google.com" || host === "0.0.0.0") {
    return true;
  }
  if (host.includes(":")) {
    // IPv6 literals: loopback, unspecified, link-local and unique-local are
    // internal; a v4-mapped tail is judged by the IPv4 rules below.
    if (host === "::1" || host === "::") return true;
    const first = parseInt(host.split(":")[0] || "0", 16);
    if ((first & 0xffc0) === 0xfe80 || (first & 0xfe00) === 0xfc00) return true;
    const mapped = host.match(/(\d+)\.(\d+)\.(\d+)\.(\d+)$/);
    if (!mapped) return false;
    host = mapped.slice(1).join(".");
  }
  const ipv4 = host.match(/^(\d+)\.(\d+)\.(\d+)\.(\d+)$/);
  if (ipv4) {
    const a = Number(ipv4[1]);
    const b = Number(ipv4[2]);
    const c = Number(ipv4[3]);
    return (
      a === 0 ||
      (a === 169 && b === 254) ||
      (a === 100 && b >= 64 && b <= 127) ||
      (a === 192 && b === 0) ||
      (a === 198 && (b === 18 || b === 19 || (b === 51 && c === 100))) ||
      (a === 203 && b === 0 && c === 113) ||
      a >= 240
    );
  }
  return false;
}

function localImageHost(hostname: string): boolean {
  const host = hostname.toLowerCase().replace(/^\[|\]$/g, "");
  if (host.includes(":")) {
    // IPv6 literal: only loopback, unique-local and link-local qualify.
    if (host === "::1") return true;
    const first = parseInt(host.split(":")[0] || "0", 16);
    return (first & 0xffc0) === 0xfe80 || (first & 0xfe00) === 0xfc00;
  }
  if (host === "localhost" || host.endsWith(".localhost")) return true;
  const ipv4 = host.match(/^(\d+)\.(\d+)\.(\d+)\.(\d+)$/);
  if (ipv4) {
    const a = Number(ipv4[1]);
    const b = Number(ipv4[2]);
    return a === 10 || a === 127 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168);
  }
  // Single-label and .local/.lan names are LAN servers by construction.
  return !host.includes(".") || host.endsWith(".local") || host.endsWith(".lan");
}

/// Artwork hosts are fetched by the webview with no click: https anywhere,
/// http only to loopback/LAN literals, internal addresses never.
function imageOrNull(value: unknown): string | null {
  const url = textOrNull(value);
  if (!url) return null;
  if (/^data:image\/(?:png|jpe?g|gif|webp|avif)[;,]/i.test(url)) return url;
  try {
    const parsed = new URL(url);
    if (parsed.protocol === "https:") return blockedImageHost(parsed.hostname) ? null : url;
    if (parsed.protocol !== "http:") return null;
    if (blockedImageHost(parsed.hostname)) return null;
    return localImageHost(parsed.hostname) ? url : null;
  } catch {
    return null;
  }
}

function num(value: unknown): number {
  return typeof value === "number" && Number.isFinite(value) ? value : 0;
}

function numOrNull(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function arr(value: unknown): unknown[] {
  return Array.isArray(value) ? value : [];
}

function strings(value: unknown): string[] {
  return arr(value).filter((item): item is string => typeof item === "string");
}

/** Coerced fields over the raw row, so keys the views read still ride along. */
function shaped<T>(raw: Dict, fields: Dict): T {
  return { ...raw, ...fields } as unknown as T;
}

function readMeta(value: unknown): MetaPreview {
  const meta = dict(value);
  return shaped<MetaPreview>(meta, {
    id: text(meta.id),
    type: text(meta.type),
    name: text(meta.name),
    poster: imageOrNull(meta.poster),
    background: imageOrNull(meta.background),
    logo: imageOrNull(meta.logo),
    genres: Array.isArray(meta.genres) ? strings(meta.genres) : null,
  });
}

function readMetas(value: unknown): MetaPreview[] {
  return arr(value)
    .map(readMeta)
    .filter((meta) => meta.id && meta.type && meta.name)
    .slice(0, META_LIMIT);
}

function readRow(value: unknown): HomeRow {
  const row = dict(value);
  return shaped<HomeRow>(row, {
    id: text(row.id),
    title: text(row.title),
    type: text(row.type),
    catalogId: text(row.catalogId),
    items: readMetas(row.items),
  });
}

function readProgress(value: unknown): ProgressItem {
  const item = dict(value);
  return shaped<ProgressItem>(item, {
    key: text(item.key),
    metaId: text(item.metaId),
    type: text(item.type),
    name: text(item.name),
    poster: imageOrNull(item.poster),
    background: imageOrNull(item.background),
    season: numOrNull(item.season),
    episode: numOrNull(item.episode),
    episodeTitle: textOrNull(item.episodeTitle),
    position: num(item.position),
    duration: num(item.duration),
    updatedAt: num(item.updatedAt),
  });
}

function readProgressList(value: unknown): ProgressItem[] {
  return arr(value)
    .map(readProgress)
    .filter((item) => item.key && item.metaId);
}

function readWatchedList(value: unknown): WatchedItem[] {
  return arr(value)
    .map((entry) => {
      const item = dict(entry);
      return shaped<WatchedItem>(item, {
        key: text(item.key),
        metaId: text(item.metaId),
        type: text(item.type),
        name: text(item.name),
        poster: imageOrNull(item.poster),
        background: imageOrNull(item.background),
        season: numOrNull(item.season),
        episode: numOrNull(item.episode),
        watchedAt: num(item.watchedAt),
      });
    })
    .filter((item) => item.key && item.metaId);
}

function readLibrary(value: unknown): LibraryItem[] {
  return arr(value)
    .map((entry) => {
      const item = dict(entry);
      return shaped<LibraryItem>(item, {
        id: text(item.id),
        type: text(item.type),
        name: text(item.name),
        poster: imageOrNull(item.poster),
        background: imageOrNull(item.background),
        addedAt: num(item.addedAt),
        meta: item.meta ? readMeta(item.meta) : null,
      });
    })
    .filter((item) => item.id);
}

function readDetails(value: unknown): Details {
  const details = dict(value);
  return shaped<Details>(details, {
    id: text(details.id),
    type: text(details.type),
    name: text(details.name),
    poster: imageOrNull(details.poster),
    background: imageOrNull(details.background),
    logo: imageOrNull(details.logo),
    imdbId: textOrNull(details.imdbId),
    genres: strings(details.genres),
    videos: arr(details.videos).map((entry) => {
      const video = dict(entry);
      return shaped<Video>(video, {
        id: text(video.id),
        title: textOrNull(video.title),
        season: numOrNull(video.season),
        episode: numOrNull(video.episode),
        number: numOrNull(video.number),
        thumbnail: imageOrNull(video.thumbnail),
      });
    }),
    cast: arr(details.cast).map((entry) => {
      const member = dict(entry);
      return shaped<CastMember>(member, {
        name: text(member.name),
        character: text(member.character),
        photo: imageOrNull(member.photo),
        personId: numOrNull(member.personId),
      });
    }),
    director: strings(details.director),
    writer: strings(details.writer),
    composer: strings(details.composer),
    country: strings(details.country),
    trailers: arr(details.trailers)
      .map((entry) => {
        const trailer = dict(entry);
        return shaped<TrailerLink>(trailer, {
          name: text(trailer.name),
          url: text(trailer.url),
          thumbnail: imageOrNull(trailer.thumbnail),
          year: textOrNull(trailer.year),
        });
      })
      .filter((trailer) => trailer.url),
    seasons: arr(details.seasons)
      .map((entry) => {
        const season = dict(entry);
        return shaped<SeasonSummary>(season, {
          number: num(season.number),
          name: text(season.name),
          poster: imageOrNull(season.poster),
          episodes: num(season.episodes),
        });
      })
      .filter((season) => season.number >= 0),
    networks: arr(details.networks)
      .map((entry) => {
        const network = dict(entry);
        return shaped<Network>(network, {
          name: text(network.name),
          logo: imageOrNull(network.logo),
        });
      })
      .filter((network) => network.name),
    description: textOrNull(details.description),
    releaseInfo: textOrNull(details.releaseInfo),
    year: textOrNull(details.year),
    rating: textOrNull(details.rating),
    runtime: textOrNull(details.runtime),
    status: textOrNull(details.status),
    trailer: textOrNull(details.trailer),
    tmdbId: numOrNull(details.tmdbId),
    source: text(details.source),
    collectionName: textOrNull(details.collectionName),
    companies: arr(details.companies)
      .map((entry) => {
        const company = dict(entry);
        return shaped<Network>(company, {
          name: text(company.name),
          logo: imageOrNull(company.logo),
        });
      })
      .filter((company) => company.name),
    collectionItems: readMetas(details.collectionItems),
    certification: textOrNull(details.certification),
    originCountry: strings(details.originCountry),
    originalLanguage: textOrNull(details.originalLanguage),
  });
}

function readPerson(value: unknown): PersonDetails {
  const person = dict(value);
  return shaped<PersonDetails>(person, {
    id: num(person.id),
    name: text(person.name),
    photo: imageOrNull(person.photo),
    department: textOrNull(person.department),
    birthday: textOrNull(person.birthday),
    deathday: textOrNull(person.deathday),
    placeOfBirth: textOrNull(person.placeOfBirth),
    biography: textOrNull(person.biography),
    credits: num(person.credits),
    since: textOrNull(person.since),
    popular: readMetas(person.popular),
    latest: readMetas(person.latest),
    upcoming: readMetas(person.upcoming),
  });
}

function readHeaders(value: unknown): Record<string, string> | null {
  const headers = dict(value);
  const out: Record<string, string> = {};
  for (const [key, entry] of Object.entries(headers)) {
    if (Object.keys(out).length >= 20) break;
    if (typeof entry === "string" && entry && !/[\r\n]/.test(entry)) out[key] = entry;
  }
  return Object.keys(out).length ? out : null;
}

function readScraperInfo(value: unknown): ScraperInfo {
  const scraper = dict(value);
  return shaped<ScraperInfo>(scraper, {
    repoUrl: text(scraper.repoUrl),
    id: text(scraper.id),
    name: text(scraper.name),
    description: textOrNull(scraper.description),
    version: textOrNull(scraper.version),
    author: textOrNull(scraper.author),
    supportedTypes: strings(scraper.supportedTypes),
    filename: text(scraper.filename),
    scriptUrl: text(scraper.scriptUrl),
    logo: imageOrNull(scraper.logo),
    contentLanguage: strings(scraper.contentLanguage),
    formats: strings(scraper.formats),
    enabled: scraper.enabled === true,
    hasScript: scraper.hasScript === true,
    kind: text(scraper.kind) || "js",
    providerId: textOrNull(scraper.providerId),
    pickerGroup: textOrNull(scraper.pickerGroup),
  });
}

function readScraperRepos(value: unknown): ScraperRepoInfo[] {
  return arr(value)
    .map((entry) => {
      const repo = dict(entry);
      return shaped<ScraperRepoInfo>(repo, {
        url: text(repo.url),
        name: text(repo.name),
        version: textOrNull(repo.version),
        scrapers: arr(repo.scrapers).map(readScraperInfo),
      });
    })
    .filter((repo) => repo.url);
}

function readStreams(value: unknown): StreamOption[] {
  return arr(value)
    .filter((entry) => Boolean(entry) && typeof entry === "object")
    .map((entry) => {
      const stream = dict(entry);
      return shaped<StreamOption>(stream, {
        addon: text(stream.addon),
        name: textOrNull(stream.name),
        title: textOrNull(stream.title),
        description: textOrNull(stream.description),
        url: textOrNull(stream.url),
        infoHash: textOrNull(stream.infoHash),
        fileIdx: numOrNull(stream.fileIdx),
        externalUrl: textOrNull(stream.externalUrl),
        quality: text(stream.quality),
        size: textOrNull(stream.size),
        sizeBytes: numOrNull(stream.sizeBytes),
        seeders: numOrNull(stream.seeders),
        languages: strings(stream.languages),
        badges: strings(stream.badges),
        cached: stream.cached === true,
        playable: stream.playable === true,
        score: num(stream.score),
        headers: readHeaders(stream.headers),
      });
    });
}

function readSubtitles(value: unknown): SubtitleTrack[] {
  return arr(value)
    .map((entry) => {
      const track = dict(entry);
      return shaped<SubtitleTrack>(track, {
        id: text(track.id),
        url: text(track.url),
        lang: text(track.lang),
        label: text(track.label),
        addon: text(track.addon),
      });
    })
    .filter((track) => track.url);
}

/** A release notice the UI can render; anything without a version is dropped. */
export function validUpdate(value: unknown): UpdateInfo | null {
  const update = dict(value);
  const version = text(update.version).trim();
  if (!version) return null;
  return shaped<UpdateInfo>(update, {
    version,
    currentVersion: text(update.currentVersion),
    notes: textOrNull(update.notes),
    date: textOrNull(update.date),
  });
}

const readers: Record<string, (value: unknown) => unknown> = {
  home_feed: (value) => {
    const feed = dict(value);
    return {
      continueWatching: readProgressList(feed.continueWatching),
      // A row without an id cannot be keyed; it would repeat in the grid.
      rows: arr(feed.rows)
        .map(readRow)
        .filter((row) => row.id),
      addonErrors: strings(feed.addonErrors),
    };
  },
  recommendations: (value) => arr(value).map(readRow),
  catalog: (value) => ({ metas: readMetas(dict(value).metas) }),
  search: readMetas,
  similar: readMetas,
  meta_details: readDetails,
  person_details: readPerson,
  streams: readStreams,
  scraper_normalize: readStreams,
  cloudstream_streams: readStreams,
  cloudstream_test: readStreams,
  scrapers_list: readScraperRepos,
  scrapers_install: (value) => readScraperRepos([value])[0] ?? null,
  scrapers_refresh: (value) => readScraperRepos([value])[0] ?? null,
  subtitles: readSubtitles,
  library_list: readLibrary,
  progress_list: readProgressList,
  watched_list: readWatchedList,
  watched_keys: strings,
  update_check: validUpdate,
  update_cached: validUpdate,
};

export function readPayload(command: string, value: unknown): unknown {
  const read = readers[command];
  return read ? read(value) : value;
}

export async function openExternal(url: string): Promise<void> {
  // Addon manifests supply these links, so only web URLs may leave the app.
  if (!/^https?:\/\//i.test(url)) throw new Error("That link is not a web address");
  // The opener capability matches glob patterns textually, so enforce the
  // host policy on the parsed URL here: no internal literals anywhere, and
  // plain http only to loopback/LAN hosts (userinfo tricks included).
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    throw new Error("That link is not a web address");
  }
  if (blockedImageHost(parsed.hostname)) {
    throw new Error("That link points inside this network");
  }
  if (parsed.protocol === "http:" && !localImageHost(parsed.hostname)) {
    throw new Error("That link is not a local address");
  }
  if (isTauri()) {
    await openUrl(url);
    return;
  }
  window.open(url, "_blank", "noopener,noreferrer");
}

/** Every rejected command reaches callers as an Error, never a bare string. */
export function toCommandError(command: string, reason: unknown): Error {
  if (reason instanceof Error) {
    const known = reason as Error & { command?: string };
    try {
      known.command = command;
    } catch {
      // A frozen Error still reports its own message.
    }
    return known;
  }
  const fromObject =
    reason && typeof reason === "object" && "message" in reason
      ? (reason as { message?: unknown }).message
      : null;
  const message =
    typeof reason === "string" && reason.trim()
      ? reason
      : typeof fromObject === "string" && fromObject.trim()
        ? fromObject
        : `Command ${command} failed`;
  const error = new Error(message) as Error & { command?: string; cause?: unknown };
  error.name = "CommandError";
  error.command = command;
  error.cause = reason;
  return error;
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    if (PREVIEW && !isTauri()) {
      // Loaded at runtime only: the desktop app never imports these fixtures.
      // Preview results pass the same readers as real ones, cloned so store
      // state never aliases the mock internals.
      const { mock } = await import("./mock");
      const result = await mock(command, args);
      let cloned: unknown = result;
      try {
        cloned = result === undefined ? result : structuredClone(result);
      } catch {
        cloned = result;
      }
      return readPayload(command, cloned) as T;
    }
    const raw = await invoke<unknown>(command, args);
    return readPayload(command, raw) as T;
  } catch (error) {
    throw toCommandError(command, error);
  }
}

export const api = {
  appInfo: () => call<AppInfo>("app_info"),
  /** Requests per host since the last read; reading clears the counter. */
  playbackLog: (lines?: number) => call<string[]>("playback_log", { lines }),

  settings: {
    get: () => call<Settings>("settings_get"),
    set: (patch: Partial<Settings>) => call<Settings>("settings_set", { patch }),
  },

  updates: {
    /** `null` when the running build is the newest release. */
    check: () => call<UpdateInfo | null>("update_check"),
    /** The release a previous launch found; no network round trip. */
    cached: () => call<UpdateInfo | null>("update_cached"),
    /** Only after the user asks: download, install, restart. */
    /** Downloads and installs, then the installer restarts the app. */
    install: () => call<null>("update_install"),
  },

  scrapers: {
    list: () => call<ScraperRepoInfo[]>("scrapers_list"),
    install: (url: string) => call<ScraperRepoInfo>("scrapers_install", { url }),
    /** Private import: the file body is stored locally and never uploaded. */
    importFile: (
      name: string,
      source: string,
      providers?: Array<{ id: string; name: string }> | null,
    ) => call<ScraperRepoInfo>("scraper_import_file", { name, source, providers: providers ?? null }),
    refresh: (url: string) => call<ScraperRepoInfo>("scrapers_refresh", { url }),
    remove: (url: string) => call<null>("scrapers_remove", { url }),
    setEnabled: (repoUrl: string, id: string, enabled: boolean) =>
      call<null>("scrapers_set_enabled", { repoUrl, id, enabled }),
    /** Picker section for one scraper: null = repository group, "own" = its
     * own section, anything else names a custom section. */
    setGroup: (repoUrl: string, id: string, group: string | null) =>
      call<null>("scrapers_set_group", { repoUrl, id, group }),
    /** The script body, fetched and cached by Rust; LAN scripts re-read fresh. */
    script: (repoUrl: string, id: string) =>
      call<string>("scraper_script", { repoUrl, id }),
    /** The guarded HTTP round trip behind a scraper worker's fetch(). */
    httpFetch: async (request: ScraperHttpRequest): Promise<ScraperHttpResponse> => {
      if (!isTauri()) {
        // Browser preview: the page's own fetch, CORS rules and all.
        const response = await fetch(request.url, {
          method: request.method,
          headers: request.headers,
          body: request.body ?? undefined,
        });
        const headers: Record<string, string> = {};
        response.headers.forEach((value, key) => {
          headers[key] = value;
        });
        return {
          status: response.status,
          statusText: response.statusText,
          url: response.url,
          headers,
          body: await response.text(),
        };
      }
      return call<ScraperHttpResponse>("scraper_http_fetch", { request });
    },
    /** Rank raw provider records with the same rules addon streams get. */
    normalize: (label: string, streams: Record<string, unknown>[]) =>
      call<StreamOption[]>("scraper_normalize", { label, streams }),
  },

  cloudstream: {
    /** Streams for a title from one CloudStream plugin, via the JVM engine. */
    streams: (args: {
      repoUrl: string;
      id: string;
      title: string;
      year?: number | null;
      mediaType: string;
      season?: number | null;
      episode?: number | null;
    }) => call<StreamOption[]>("cloudstream_streams", args),
    /** Test bench: search a title through one plugin and return its links. */
    test: (args: { repoUrl: string; id: string; query: string }) =>
      call<StreamOption[]>("cloudstream_test", args),
  },

  addons: {
    list: () => call<AddonInfo[]>("addons_list"),
    install: (url: string) => call<AddonInfo>("addons_install", { url }),
    remove: (url: string) => call<null>("addons_remove", { url }),
    setEnabled: (url: string, enabled: boolean) =>
      call<null>("addons_set_enabled", { url, enabled }),
    move: (url: string, delta: number) => call<AddonInfo[]>("addons_move", { url, delta }),
    refresh: (url: string) => call<AddonInfo>("addons_refresh", { url }),
  },

  home: async () => {
    const feed = await call<HomeFeed>("home_feed");
    // Every card on the page knows its logo, so a later start has it at once.
    rememberLogos(
      (feed.rows ?? []).flatMap((row) =>
        (row.items ?? []).map((meta) => ({ id: meta.id, logo: meta.logo })),
      ),
    );
    return feed;
  },
  recommendations: () => call<HomeRow[]>("recommendations"),
  catalog: (args: {
    addonUrl: string;
    mediaType: string;
    catalogId: string;
    query?: string;
    skip?: number;
  }) => call<{ metas: MetaPreview[] }>("catalog", args),
  search: (query: string, runId?: number) => call<MetaPreview[]>("search", { query, runId }),

  details: async (id: string, type: string) => {
    const details = await call<Details>("meta_details", { id, mediaType: type });
    // The same title answers to its addon id, its source id and its imdb id.
    rememberLogos([
      { id, logo: details.logo },
      { id: details.id, logo: details.logo },
      { id: details.imdbId, logo: details.logo },
    ]);
    return details;
  },
  castPhotos: (names: string[], title: string) =>
    call<Record<string, string>>("cast_photos", { names, title }),
  person: (id: number) => call<PersonDetails>("person_details", { id }),
  similar: (mediaType: string, genre: string, exclude: string, tmdbId?: number | null) =>
    call<MetaPreview[]>("similar", { mediaType, genre, exclude, tmdbId: tmdbId ?? null }),
  streams: (args: {
    id: string;
    mediaType: string;
    season?: number | null;
    episode?: number | null;
    imdbId?: string | null;
    addon?: string | null;
  }) => call<StreamOption[]>("streams", args),
  subtitles: (args: {
    id: string;
    mediaType: string;
    season?: number | null;
    episode?: number | null;
  }) => call<SubtitleTrack[]>("subtitles", args),
  /** IMDb parents guide, worst category first. Empty means nothing to warn about. */
  parentalGuide: (imdbId: string) =>
    call<ParentalEntry[]>("parental_guide", { imdbId }),

  library: {
    list: () => call<LibraryItem[]>("library_list"),
    toggle: (item: LibraryItem) => call<boolean>("library_toggle", { item }),
  },

  progress: {
    list: () => call<ProgressItem[]>("progress_list"),
    clear: (key: string) => call<null>("progress_clear", { key }),
    setWatched: (key: string, metaId: string, watched: boolean) =>
      call<null>("watched_set", { key, metaId, watched }),
  },

  watched: {
    list: () => call<WatchedItem[]>("watched_list"),
    /** Every explicit mark for one title, per episode. `list` keeps one row per title. */
    marks: (metaId: string) => call<Array<[string, number]>>("watched_marks", { metaId }),
    /** Every marked key, per episode. `list` keeps one row per title. */
    keys: () => call<string[]>("watched_keys"),
  },

  window: {
    fullscreen: (on: boolean) => call<null>("window_fullscreen", { on }),
  },

  player: {
    open: (request: PlayRequest) => call<PlayerSnapshot>("player_open", { request }),
    state: () => call<PlayerSnapshot | null>("player_state"),
    control: (action: string, value?: number | string | boolean | null) =>
      call<null>("player_control", { action, value }),
    stop: () => call<null>("player_stop"),
    subtitle: (url: string, label?: string) =>
      call<null>("player_subtitle", { url, label }),
    /** One still of the picture at `seconds`, as a data URL, for the seek preview. */
    frame: (seconds: number) => call<string>("player_frame", { seconds }),
  },

  nuvio: {
    status: () => call<NuvioStatus>("nuvio_status"),
    signIn: (email: string, password: string, signUp = false) =>
      call<NuvioStatus>("nuvio_sign_in", { email, password, signUp }),
    signOut: () => call<null>("nuvio_sign_out"),
    setProfile: (index: number) => call<null>("nuvio_set_profile", { index }),
    profiles: () => call<NuvioProfile[]>("nuvio_profiles"),
    syncNow: () => call<NuvioSyncReport>("nuvio_sync_now"),
  },

  stremio: {
    status: () => call<StremioStatus>("stremio_status"),
    signIn: (email: string, password: string) =>
      call<StremioStatus>("stremio_sign_in", { email, password }),
    signOut: () => call<null>("stremio_sign_out"),
    syncNow: () => call<StremioSyncReport>("stremio_sync_now"),
  },

  /** One pass across Stremio and Nuvio, in the order that converges both. */
  sync: {
    all: () => call<null>("sync_all"),
  },

  debrid: {
    providers: () => call<DebridProvider[]>("providers"),
    setKey: (provider: string, key: string) =>
      call<null>("set_key", { provider, key }),
    resolve: (url: string) => call<string>("resolve", { url }),
  },

  trakt: {
    status: () => call<TraktStatus>("status"),
    begin: (clientId?: string, clientSecret?: string) =>
      call<TraktStatus>("begin", { clientId, clientSecret }),
    poll: () => call<TraktStatus>("poll"),
    disconnect: () => call<null>("disconnect"),
    sync: () => call<{ pulled?: number; pushed?: number }>("sync"),
    scrobble: (action: string, key: string, progress: number) =>
      call<null>("scrobble", { action, key, progress }),
  },

  /**
   * The Cloud section's commands. The backend is the source of truth for the
   * shapes; `lib/cloud/store` normalizes every payload before rendering it.
   */
  cloud: {
    driveStatus: () => call<CloudDriveStatus>("cloud_drive_status"),
    /** Starts OAuth on a loopback listener and returns the authorization URL. */
    driveConnectStart: () => call<string>("cloud_drive_connect_start"),
    /** Waits for the browser callback and returns the linked account. */
    driveConnectFinish: () => call<CloudDriveStatus>("cloud_drive_connect_finish"),
    driveCancel: () => call<null>("cloud_drive_cancel"),
    driveDisconnect: () => call<CloudDriveStatus>("cloud_drive_disconnect"),
    driveAccount: () => call<CloudDriveAccount>("cloud_drive_account"),
    settingsGet: () => call<CloudSettings>("cloud_settings_get"),
    settingsSet: (settings: CloudSettings) =>
      call<CloudSettings>("cloud_settings_set", { settings }),

    // --- Folders and scanning (P1) ---
    folders: () => call<CloudFolder[]>("cloud_folders"),
    notifications: () => call<CloudNotification[]>("cloud_notifications"),
    markNotificationsRead: () => call<number>("cloud_notifications_mark_read"),
    /** Every folder in the connected Drive account, for the picker. */
    driveFolders: () => call<CloudDriveFolder[]>("cloud_drive_folders"),
    /** `input` is a Drive folder URL or a bare folder id. */
    addFolder: (input: string) => call<CloudFolder>("cloud_add_folder", { input }),
    removeFolder: (id: number) => call<CloudFolder[]>("cloud_remove_folder", { id }),
    /** Folders on this computer to index like Drive folders. */
    localFolders: () => call<LocalFolder[]>("cloud_local_folders"),
    addLocalFolder: (path: string) => call<LocalFolder>("cloud_add_local_folder", { path }),
    removeLocalFolder: (id: number) =>
      call<LocalFolder[]>("cloud_remove_local_folder", { id }),
    scanLocalFolder: (id: number) => call<unknown>("cloud_scan_local_folder", { id }),
    scanLocalAll: () => call<unknown>("cloud_scan_local_all"),
    scanFolder: (id: number) => call<unknown>("cloud_scan_folder", { id }),
    scanAll: () => call<unknown>("cloud_scan_all"),
    checkChanges: () => call<unknown>("cloud_check_changes"),
    scanStatus: () => call<CloudScanStatus>("cloud_scan_status"),
    cancelScan: () => call<null>("cloud_cancel_scan"),

    // --- Library (P1) ---
    library: (filter: CloudLibraryFilter = {}) =>
      call<CloudMedia[]>("cloud_library", { filter }),
    episodes: (showId: number) => call<CloudMedia[]>("cloud_episodes", { showId }),
    mediaInfo: (id: number) => call<CloudMedia>("cloud_media_info", { id }),
    recentlyAdded: (limit: number) =>
      call<CloudMedia[]>("cloud_recently_added", { limit }),
    continueWatching: (limit: number) =>
      call<CloudMedia[]>("cloud_continue_watching", { limit }),
    stats: () => call<CloudStats>("cloud_stats"),
    search: (query: string) => call<CloudMedia[]>("cloud_search", { query }),

    // --- Playback (P1) ---
    /**
     * Starts the Cloud stream for one media id and returns its loopback URL.
     * The proxy must be stopped when playback ends; `stopStream` does that.
     */
    streamUrl: (id: number) => call<CloudStream>("cloud_stream_url", { id }),
    /**
     * Drive copies of a title, matched by TMDB/IMDb id, for the source picker.
     * Title/year ride along as a fallback for metadata with no shared id
     * (an anime addon's `kitsu:` id carries neither TMDB nor IMDb).
     */
    streamsFor: (
      metaId: string,
      imdbId?: string | null,
      season?: number | null,
      episode?: number | null,
      title?: string | null,
      year?: number | null,
    ) =>
      call<CloudDriveSource[]>("cloud_streams_for", {
        metaId,
        imdbId: imdbId ?? null,
        season: season ?? null,
        episode: episode ?? null,
        title: title ?? null,
        year: year ?? null,
      }),
    /** Stops any Cloud stream proxy. Safe when nothing is running. */
    stopStream: () => call<null>("cloud_stop_stream"),

    // --- Archive cache (P2) ---
    cacheInfo: () => call<CloudCacheInfo>("cloud_cache_info"),
    cacheClear: () => call<CloudCacheInfo>("cloud_cache_clear"),
    cacheCleanup: () => call<CloudCacheInfo>("cloud_cache_cleanup"),

    // --- Progress and metadata (P1) ---
    updateProgress: (id: number, position: number, duration: number) =>
      call<null>("cloud_update_progress", { id, position, duration }),
    clearProgress: (id: number) => call<null>("cloud_clear_progress", { id }),
    markComplete: (id: number, watched: boolean) =>
      call<null>("cloud_mark_complete", { id, watched }),
    fixMatch: (id: number, tmdbId: number, mediaType: string) =>
      call<CloudMedia>("cloud_fix_match", { id, tmdbId, mediaType }),
    /** Permanently deletes the Drive file behind one Cloud row (backend re-validates). */
    deleteFromDrive: (id: number, confirmed: boolean) =>
      call<CloudDeleteReport>("cloud_delete_from_drive", { mediaId: id, confirmed }),
    /** Re-enriches every episode of a show; the result is best read back. */
    refreshSeries: async (showId: number) => {
      await call<unknown>("cloud_refresh_series", { showId });
    },

    // --- Direct links (P4) ---
    /** Probes a URL: HTTP status, remote size and byte-range support. */
    ddlValidate: (url: string) => call<DdlValidation>("cloud_ddl_validate", { url }),
    /** Indexes a validated remote archive; its entries become CloudMedia rows. */
    ddlIndex: (url: string) => call<DdlSource>("cloud_ddl_index", { url }),
    ddlSources: () => call<DdlSource[]>("cloud_ddl_sources"),
    ddlMedia: (sourceId: string) =>
      call<CloudMedia[]>("cloud_ddl_media", { sourceId }),
    ddlCheck: (id: string) => call<DdlSource>("cloud_ddl_check", { id }),
    /** Re-probes an expired link; the URL must point at the same archive. */
    ddlRefresh: (id: string, url: string) =>
      call<DdlSource>("cloud_ddl_refresh", { id, url }),
    ddlDelete: (id: string) => call<null>("cloud_ddl_delete", { id }),

    // --- Downloads (P4) ---
    downloadsList: () => call<DownloadJob[]>("cloud_downloads_list"),
    /** `targetDir` empty or omitted uses the backend's default folder. */
    downloadStart: (mediaId: number, targetDir?: string) =>
      call<DownloadJob>("cloud_download_start", { mediaId, targetDir }),
    downloadCancel: (id: string) => call<null>("cloud_download_cancel", { id }),
    downloadDelete: (id: string) => call<null>("cloud_download_delete", { id }),
    downloadClear: () => call<null>("cloud_download_clear"),
    /** Opens the finished file's folder in the OS file manager. */
    downloadOpen: (id: string) => call<null>("cloud_download_open", { id }),
  },
};

/** The addon name the main source picker groups Drive copies under. */
export const DRIVE_SOURCE_ADDON = "Google Drive";

/** A Drive copy as a picker row; `url` is a `duvy-cloud://<id>` handle. */
export function cloudStreamOption(source: CloudDriveSource): StreamOption {
  const local = source.kind === "local";
  return {
    addon: DRIVE_SOURCE_ADDON,
    name: source.label,
    title: source.label,
    description: local ? "Your local copy" : "Your Google Drive copy",
    url: `duvy-cloud://${source.cloudId}`,
    quality: local ? "Local" : "Drive",
    sizeBytes: source.sizeBytes ?? null,
    languages: [],
    badges: [],
    cached: false,
    playable: true,
    score: 1000,
  };
}

/** The media id behind a `duvy-cloud://<id>` picker row, or null. */
export function cloudIdFromUrl(url: string | null | undefined): number | null {
  const match = url ? /^duvy-cloud:\/\/(\d+)$/.exec(url.trim()) : null;
  return match ? Number(match[1]) : null;
}
