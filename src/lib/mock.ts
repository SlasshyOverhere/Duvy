/**
 * Dev-only mock backend.
 *
 * `bun run dev` in a normal browser has no Tauri runtime, so the bridge routes
 * commands here instead. Metadata is canned, but the poster art is fetched from
 * picsum.photos, so the preview does reach the network. The desktop build always
 * talks to Rust.
 */
import type { ScraperRepoInfo } from "./scrapers/types";
import type {
  AddonInfo,
  AppInfo,
  Details,
  HomeFeed,
  HomeRow,
  LibraryItem,
  MetaPreview,
  ParentalEntry,
  PlayerSnapshot,
  ProgressItem,
  Settings,
  StreamOption,
  SubtitleTrack,
} from "./types";

const MINUTE = 60_000;

const now = Date.now();

const TITLES_MOVIES = [
  ["Nightfall Protocol", 2024],
  ["The Cartographer", 2023],
  ["Salt & Static", 2025],
  ["Blue Hour", 2022],
  ["Oblique", 2024],
  ["The Long Quiet", 2021],
  ["Ceremony", 2023],
  ["North of Zero", 2025],
  ["Paper Tigers", 2020],
  ["Signal Fires", 2024],
  ["Hollow Coast", 2022],
  ["The Understudy", 2023],
] as const;

const TITLES_SERIES = [
  ["Vantage", 2024],
  ["Slow Machines", 2025],
  ["The Archive", 2022],
  ["Golden State", 2023],
  ["Grain", 2024],
  ["Terminal City", 2021],
  ["Lowlight", 2025],
  ["Common Ground", 2023],
  ["The Wavelength", 2024],
  ["Field Notes", 2022],
  ["Verso", 2025],
  ["Last Light", 2021],
] as const;

const GENRES = ["Drama", "Thriller", "Sci-Fi", "Mystery", "Adventure"];

/** Canned rows, real artwork: these URLs are fetched from picsum. */
function poster(seed: string) {
  return `https://picsum.photos/seed/${encodeURIComponent(seed)}/440/660`;
}

function backdrop(seed: string) {
  return `https://picsum.photos/seed/${encodeURIComponent(seed)}-wide/1600/900`;
}

function makeItems(
  titles: readonly (readonly [string, number])[],
  type: "movie" | "series",
  prefix: string,
): MetaPreview[] {
  return titles.map(([name, year], index) => ({
    id: `${prefix}${1000 + index}`,
    type,
    name,
    poster: poster(name),
    background: backdrop(name),
    description:
      "A patient, atmospheric story about the people who stay behind when everything else moves on.",
    releaseInfo: String(year),
    imdbRating: (6.4 + ((index * 7) % 30) / 10).toFixed(1),
    genres: [GENRES[index % GENRES.length]],
    runtime: type === "movie" ? `${96 + index * 4} min` : `${3 + (index % 2)} seasons`,
    posterShape: "poster",
  }));
}

const MOVIES = makeItems(TITLES_MOVIES, "movie", "tt1");
const SERIES = makeItems(TITLES_SERIES, "series", "tt2");

const ROWS: HomeRow[] = [
  { id: "mock:movie:top", title: "Featured movies", addon: "Cinemeta", type: "movie", catalogId: "top", items: MOVIES.slice(0, 10) },
  { id: "mock:series:top", title: "Shows everyone is watching", addon: "Cinemeta", type: "series", catalogId: "top", items: SERIES.slice(0, 10) },
  { id: "mock:movie:year", title: "New this year", addon: "Cinemeta", type: "movie", catalogId: "year", items: [...MOVIES].reverse().slice(0, 10) },
  { id: "mock:series:year", title: "Fresh seasons", addon: "Cinemeta", type: "series", catalogId: "year", items: [...SERIES].reverse().slice(0, 10) },
];

let settings: Settings = {
  tmdbApiKey: "",
  accent: "ember",
  preferredQuality: "auto",
  sourceSort: "size",
  autoResume: true,
  subtitleLanguage: "eng",
  subtitleLanguage2: "",
  audioLanguage: "eng",
  hardwareDecoding: true,
  seekStep: 10,
  reduceMotion: false,
  homeRowsLimit: 8,
  interfaceZoom: 100,
  trackProgress: true,
  playerWindow: "mpv",
  nuvioAutoSync: true,
  stremioAutoSync: true,
  nuvioBaseUrl: "",
  nuvioApiKey: "",
  bufferForwardValue: 256,
  bufferForwardUnit: "mb",
  bufferBackwardValue: 75,
  bufferBackwardUnit: "mb",
  traktScrobble: true,
  autoUpdateCheck: true,
  ignoredUpdateVersion: "",
  defaultsSeeded: true,
  onboarded: true,
};

let addons: AddonInfo[] = [
  {
    url: "https://v3-cinemeta.strem.io",
    addonId: "com.linvo.cinemeta",
    name: "Cinemeta",
    version: "3.0.14",
    description: "Metadata and catalogs for movies and series.",
    logo: null,
    enabled: true,
    types: ["movie", "series"],
    resources: ["catalog", "meta"],
    catalogs: [
      { type: "movie", id: "top", name: "Popular", extra: [], genres: null },
      { type: "series", id: "top", name: "Popular", extra: [], genres: null },
    ],
  },
  {
    url: "https://example-addon.dev/streams",
    addonId: "dev.example.streams",
    name: "Demo Streams",
    version: "1.2.0",
    description: "Sample direct-link provider used by the browser preview.",
    logo: null,
    enabled: true,
    types: ["movie", "series"],
    resources: ["stream"],
    catalogs: [],
  },
];

const SCRAPER_REPO_URL = "https://raw.githubusercontent.com/Duvy/example-scrapers/main/manifest.json";

let scraperRepos: ScraperRepoInfo[] = [
  {
    url: SCRAPER_REPO_URL,
    name: "Duvy example scrapers",
    version: "1.0.0",
    scrapers: [
      {
        repoUrl: SCRAPER_REPO_URL,
        id: "example",
        name: "Example (preview)",
        description: "Returns one canned stream so the preview can show the picker.",
        version: "1.0.0",
        author: "Duvy",
        supportedTypes: ["movie", "tv"],
        filename: "providers/example.js",
        scriptUrl: "https://raw.githubusercontent.com/Duvy/example-scrapers/main/providers/example.js",
        logo: null,
        contentLanguage: ["en"],
        formats: ["mp4"],
        enabled: true,
        hasScript: true,
        kind: "js",
      },
      {
        repoUrl: SCRAPER_REPO_URL,
        id: "cloudstream-example",
        name: "Cloudstream example (preview)",
        description: "Canned Cloudstream plugin for the browser preview.",
        version: "1.0.0",
        author: "Duvy",
        supportedTypes: ["movie", "tv"],
        filename: "ExampleProvider.cs3",
        scriptUrl: "https://example.com/plugins/ExampleProvider.cs3",
        logo: null,
        contentLanguage: ["en"],
        formats: [],
        enabled: true,
        hasScript: false,
        kind: "cloudstream",
      },
    ],
  },
];

const library: LibraryItem[] = [
  {
    id: MOVIES[1].id,
    type: "movie",
    name: MOVIES[1].name,
    poster: MOVIES[1].poster,
    background: MOVIES[1].background,
    addedAt: now - 3 * 24 * 60 * MINUTE,
    meta: MOVIES[1],
  },
];

const progress: ProgressItem[] = [
  {
    key: `${SERIES[0].id}:1:3`,
    metaId: SERIES[0].id,
    type: "series",
    name: SERIES[0].name,
    poster: SERIES[0].poster,
    background: SERIES[0].background,
    season: 1,
    episode: 3,
    episodeTitle: "The Long Way Around",
    position: 1840,
    duration: 3120,
    updatedAt: now - 2 * 60 * MINUTE,
  },
  // An earlier episode kept behind: finishing episode 3 is exactly when the
  // card used to fall back to this row.
  {
    key: `${SERIES[0].id}:1:2`,
    metaId: SERIES[0].id,
    type: "series",
    name: SERIES[0].name,
    poster: SERIES[0].poster,
    background: SERIES[0].background,
    season: 1,
    episode: 2,
    episodeTitle: "The Cartographer's Apprentice",
    position: 1200,
    duration: 3120,
    updatedAt: now - 3 * 60 * MINUTE,
  },
  {
    key: MOVIES[2].id,
    metaId: MOVIES[2].id,
    type: "movie",
    name: MOVIES[2].name,
    poster: MOVIES[2].poster,
    background: MOVIES[2].background,
    season: null,
    episode: null,
    episodeTitle: null,
    position: 2260,
    duration: 6300,
    updatedAt: now - 26 * 60 * MINUTE,
  },
];

/** Explicit watched marks, the preview's stand-in for the `watched` table. */
const marks = new Map<string, { metaId: string; at: number }>();

function allItems() {
  return [...MOVIES, ...SERIES];
}

function findMeta(id: string): MetaPreview | undefined {
  return allItems().find((item) => item.id === id);
}

function detailsFor(id: string): Details {
  const meta = findMeta(id);
  if (!meta) throw new Error("That title is not in the preview catalog");
  const isSeries = meta.type === "series";
  const videos = isSeries
    ? Array.from({ length: 8 }, (_, index) => ({
        id: `${meta.id}:1:${index + 1}`,
        title: [
          "Cold Open",
          "The Long Way Around",
          "Paper Walls",
          "Interference",
          "Quiet Hours",
          "The Return",
          "Signal Lost",
          "Afterglow",
        ][index],
        season: 1,
        episode: index + 1,
        number: index + 1,
        overview:
          "An hour of slow-burn tension, a few difficult conversations, and one decision nobody can take back.",
        thumbnail: backdrop(`${meta.name}-ep-${index}`),
        released: new Date(now - (8 - index) * 7 * 24 * 60 * MINUTE).toISOString(),
        rating: (7 + (index % 3) * 0.4).toFixed(1),
      }))
    : [];

  return {
    id: meta.id,
    type: meta.type,
    name: meta.name,
    poster: meta.poster,
    background: meta.background,
    description:
      "A patient, atmospheric story about the people who stay behind when everything else moves on. Shot on location over three seasons, with a score recorded in a decommissioned power station.",
    releaseInfo: meta.releaseInfo,
    year: meta.releaseInfo,
    rating: meta.imdbRating,
    genres: meta.genres ?? [],
    runtime: meta.runtime,
    status: isSeries ? "Returning series" : "Released",
    videos,
    cast: [
      { name: "Mira Okafor", character: "Lead", photo: null },
      { name: "Tomas Weber", character: "Supporting", photo: null },
      { name: "Aiko Tanaka", character: "Supporting", photo: null },
      { name: "Daniel Reyes", character: "Guest", photo: null },
    ],
    director: ["J. Marchetti"],
    writer: ["J. Marchetti", "Lena Hart"],
    composer: ["Iris Vane"],
    country: ["United States"],
    trailer: null,
    trailers: [],
    seasons: [],
    networks: [],
    companies: [],
    collectionName: null,
    collectionItems: [],
    certification: null,
    originCountry: ["United States"],
    originalLanguage: "en",
    imdbId: meta.id,
    tmdbId: null,
    source: "mock",
  };
}

function streamsFor(id: string): StreamOption[] {
  return [
    {
      addon: "Demo Streams",
      name: "Remux · 4K HDR",
      title: `${id} · 2160p · HDR10 · DTS-HD`,
      description: "BluRay remux · 42.6 GB · cached",
      url: "https://example.com/stream/remux.mkv",
      infoHash: null,
      fileIdx: null,
      externalUrl: null,
      quality: "4K",
      size: "42.6 GB",
      seeders: 182,
      languages: ["English", "Multi"],
      badges: ["REMUX", "HDR", "DDP"],
      cached: true,
      playable: true,
      score: 118,
    },
    {
      addon: "Demo Streams",
      name: "WEB-DL · 1080p",
      title: `${id} · 1080p · DD+ 5.1`,
      description: "WEB-DL · 8.4 GB · cached",
      url: "https://example.com/stream/1080p.mkv",
      infoHash: null,
      fileIdx: null,
      externalUrl: null,
      quality: "1080p",
      size: "8.4 GB",
      seeders: 240,
      languages: ["English"],
      badges: ["x265"],
      cached: true,
      playable: true,
      score: 101,
    },
    {
      addon: "Demo Streams",
      name: "WEB-DL · 720p",
      title: `${id} · 720p`,
      description: "WEB-DL · 2.1 GB",
      url: "https://example.com/stream/720p.mkv",
      infoHash: null,
      fileIdx: null,
      externalUrl: null,
      quality: "720p",
      size: "2.1 GB",
      seeders: 94,
      languages: ["English"],
      badges: [],
      cached: false,
      playable: true,
      score: 68,
    },
    {
      addon: "Demo Streams",
      name: "Torrent · 2160p",
      title: `${id} · 2160p · torrent`,
      description: "Peer-to-peer · 19.2 GB",
      url: null,
      infoHash: "8f2c1d9b7a6e5f40312233445566778899aabbcc",
      fileIdx: 0,
      externalUrl: null,
      quality: "4K",
      size: "19.2 GB",
      seeders: 312,
      languages: ["English"],
      badges: ["HDR"],
      cached: false,
      playable: false,
      score: 96,
    },
  ];
}

let player: {
  start: number;
  offset: number;
  paused: boolean;
  duration: number;
  title: string;
  volume: number;
  speed: number;
  muted: boolean;
  session?: PlayerSnapshot["session"];
} | null = null;

function snapshot(): PlayerSnapshot | null {
  if (!player) return null;
  const elapsed = player.paused ? player.offset : player.offset + (Date.now() - player.start) / 1000;
  return {
    playing: true,
    paused: player.paused,
    started: elapsed > 0,
    position: Math.min(elapsed, player.duration),
    duration: player.duration,
    buffered: 0,
    buffering: false,
    title: player.title,
    volume: player.volume,
    muted: player.muted,
    speed: player.speed,
    ended: elapsed >= player.duration,
    cutShort: false,
    error: null,
    audioTracks: [{ id: 1, label: "English · 5.1", lang: "eng", selected: true, external: false, forced: false }],
    subTracks: [
      { id: 1, label: "English", lang: "eng", selected: true, external: false, forced: false },
      { id: 2, label: "English SDH", lang: "eng", selected: false, external: true, forced: false },
    ],
    activeAudio: 1,
    activeSub: 1,
    chapters: [],
    media: null,
    session: player.session ?? null,
    generation: 1,
  };
}

const delay = (ms = 90) => new Promise((resolve) => setTimeout(resolve, ms));

export async function mock(command: string, args?: Record<string, unknown>): Promise<unknown> {
  await delay();
  const payload = (args ?? {}) as Record<string, unknown>;

  switch (command) {
    case "app_info":
      return {
        version: "0.1.0-preview",
        platform: "browser preview",
        dataDir: "~/Duvy",
      } satisfies AppInfo;

    case "settings_get":
      return settings;
    case "settings_set":
      settings = { ...settings, ...(payload.patch as Partial<Settings> | undefined) };
      return settings;

    // Account sync talks to real backends, so the preview reports signed out.
    case "stremio_status":
      return { signedIn: false, email: "", lastSync: 0 };
    case "stremio_sign_in":
      throw new Error("Stremio sign-in needs the desktop app");
    case "stremio_sign_out":
      return null;
    case "stremio_sync_now":
      throw new Error("Stremio sync needs the desktop app");
    case "sync_all":
      return null;

    // The preview has no release feed to ask, and a fake update would offer a
    // button that cannot install anything.
    case "update_check":
      return null;
    case "update_install":
      throw new Error("Updates need the desktop app");

    case "addons_list":
      return addons;
    case "addons_install": {
      const url = String(payload.url ?? "").trim();
      if (!url) throw new Error("Enter an addon URL");
      const installed: AddonInfo = {
        url,
        addonId: `custom.${Date.now()}`,
        name: "Custom addon",
        version: "1.0.0",
        description: "Installed in the browser preview.",
        logo: null,
        enabled: true,
        types: ["movie", "series"],
        resources: ["catalog", "meta", "stream"],
        catalogs: [{ type: "movie", id: "top", name: "Popular", extra: [], genres: null }],
      };
      addons = [installed, ...addons];
      return installed;
    }
    case "addons_remove":
      addons = addons.filter((addon) => addon.url !== String(payload.url ?? ""));
      return null;
    case "addons_set_enabled":
      addons = addons.map((addon) =>
        addon.url === String(payload.url ?? "")
          ? { ...addon, enabled: Boolean(payload.enabled) }
          : addon,
      );
      return null;

    case "scrapers_list":
      return scraperRepos;
    case "scrapers_install":
    case "scrapers_refresh":
      return scraperRepos[0];
    case "scrapers_remove":
      scraperRepos = scraperRepos.filter((repo) => repo.url !== String(payload.url ?? ""));
      return null;
    case "scrapers_set_enabled":
      scraperRepos = scraperRepos.map((repo) => ({
        ...repo,
        scrapers: repo.scrapers.map((scraper) =>
          scraper.repoUrl === String(payload.repoUrl ?? "") && scraper.id === String(payload.id ?? "")
            ? { ...scraper, enabled: Boolean(payload.enabled) }
            : scraper,
        ),
      }));
      return null;
    case "scrapers_set_group":
      scraperRepos = scraperRepos.map((repo) => ({
        ...repo,
        scrapers: repo.scrapers.map((scraper) =>
          scraper.repoUrl === String(payload.repoUrl ?? "") && scraper.id === String(payload.id ?? "")
            ? { ...scraper, pickerGroup: typeof payload.group === "string" ? payload.group : null }
            : scraper,
        ),
      }));
      return null;
    case "scraper_script":
      return [
        "function getStreams(tmdbId, mediaType, seasonNum, episodeNum) {",
        "  return Promise.resolve([{",
        "    name: 'Example preview',",
        "    title: 'Preview stream',",
        "    url: 'https://commondatastorage.googleapis.com/gtv-videos-bucket/sample/BigBuckBunny.mp4',",
        "    quality: '1080p',",
        "    provider: 'example'",
        "  }]);",
        "}",
        "if (typeof module !== 'undefined' && module.exports) module.exports = { getStreams };",
      ].join("\n");
    case "scraper_http_fetch":
      throw new Error("Scraper network calls need the desktop app");
    case "cloudstream_streams":
    case "cloudstream_test":
      return [
        {
          addon: "Cloudstream example (preview)",
          name: "Example 720p",
          title: "Preview stream",
          description: null,
          url: "https://commondatastorage.googleapis.com/gtv-videos-bucket/sample/BigBuckBunny.mp4",
          infoHash: null,
          fileIdx: null,
          externalUrl: null,
          quality: "720p",
          size: null,
          sizeBytes: null,
          seeders: null,
          languages: [],
          badges: [],
          cached: false,
          playable: true,
          score: 30,
          headers: null,
        },
      ] satisfies StreamOption[];
    case "scraper_normalize": {
      const label = String(payload.label ?? "Scraper");
      const raw = Array.isArray(payload.streams) ? payload.streams : [];
      return raw
        .map((entry) => entry as Record<string, unknown>)
        .filter((entry) => typeof entry.url === "string" && entry.url)
        .map((entry, index) => ({
          addon: label,
          name: typeof entry.name === "string" ? entry.name : null,
          title: typeof entry.title === "string" ? entry.title : null,
          description: typeof entry.description === "string" ? entry.description : null,
          url: entry.url as string,
          infoHash: null,
          fileIdx: null,
          externalUrl: null,
          quality: typeof entry.quality === "string" ? entry.quality : "Auto",
          size: typeof entry.size === "string" ? entry.size : null,
          sizeBytes: null,
          seeders: null,
          languages: [],
          badges: [],
          cached: false,
          playable: /^https?:\/\//i.test(entry.url as string),
          score: 40 - index,
          headers:
            entry.headers && typeof entry.headers === "object" && !Array.isArray(entry.headers)
              ? (entry.headers as Record<string, string>)
              : null,
        })) satisfies StreamOption[];
    }

    case "home_feed":
      return {
        continueWatching: progress,
        rows: ROWS,
        addonErrors: [],
      } satisfies HomeFeed;

    case "recommendations":
      return ROWS.slice(0, 2);

    case "catalog": {
      const source = payload.mediaType === "series" ? SERIES : MOVIES;
      const skip = Number(payload.skip ?? 0);
      return { metas: [...source, ...source].slice(skip, skip + 24) };
    }

    case "search": {
      const query = String(payload.query ?? "").toLowerCase();
      if (!query) return [];
      return allItems().filter((item) => item.name.toLowerCase().includes(query));
    }

    case "meta_details":
      return detailsFor(String(payload.id));

    case "parental_guide":
      return [
        { category: "violence", severity: "severe" },
        { category: "profanity", severity: "moderate" },
        { category: "nudity", severity: "mild" },
        { category: "alcohol", severity: "none" },
        { category: "frightening", severity: "none" },
      ] satisfies ParentalEntry[];

    case "streams": {
      const rows = streamsFor(String(payload.id));
      const only = payload.addon;
      if (typeof only !== "string") return rows;
      // The UI filters by addon URL; fixture rows are labelled by addon name.
      const addon = addons.find((entry) => entry.url === only);
      return rows.filter((row) => row.addon === (addon?.name ?? only));
    }

    case "subtitles":
      return [
        { id: "sub-1", url: "https://example.com/sub/en.srt", lang: "English", addon: "OpenSubtitles" },
        { id: "sub-2", url: "https://example.com/sub/en.sdh.srt", lang: "English SDH", addon: "OpenSubtitles" },
        {
          id: "sub-3",
          url: "https://example.com/sub/en.cc.srt",
          lang: "English",
          label: "English [CC]",
          addon: "OpenSubtitles",
        },
        { id: "sub-4", url: "https://example.com/sub/es.srt", lang: "Spanish", addon: "OpenSubtitles" },
      ] satisfies SubtitleTrack[];

    case "library_list":
      return library;
    case "library_toggle": {
      const item = payload.item as LibraryItem;
      const exists = library.some((entry) => entry.id === item.id);
      if (exists) {
        library.splice(0, library.length, ...library.filter((entry) => entry.id !== item.id));
        return false;
      }
      library.unshift({ ...item, addedAt: Date.now() });
      return true;
    }

    case "progress_list":
      return progress;
    case "progress_clear": {
      const index = progress.findIndex((entry) => entry.key === payload.key);
      if (index >= 0) progress.splice(index, 1);
      return null;
    }
    case "watched_set": {
      const key = String(payload.key ?? "");
      if (!key) return null;
      if (payload.watched) {
        marks.set(key, { metaId: String(payload.metaId ?? ""), at: Date.now() });
      } else {
        marks.delete(key);
      }
      return null;
    }
    case "watched_marks": {
      const metaId = String(payload.metaId ?? "");
      return [...marks]
        .filter(([, mark]) => mark.metaId === metaId)
        .map(([key, mark]) => [key, mark.at] as [string, number]);
    }
    case "watched_keys": {
      const finished = progress
        .filter((entry) => entry.duration > 0 && entry.position >= entry.duration * 0.9)
        .map((entry) => entry.key);
      return [...new Set([...marks.keys(), ...finished])];
    }
    case "cast_photos":
      return {};
    case "similar":
      return [];
    case "watched_list": {
      // Marks and finished progress both count, newest per title wins: the
      // mock must not hide titles the user only marked.
      const byTitle = new Map<string, ReturnType<typeof Object.assign> & Record<string, unknown>>();
      const offer = (row: Record<string, unknown>, metaId: string) => {
        const current = byTitle.get(metaId) as { watchedAt?: number } | undefined;
        if (!current || Number(row.watchedAt) > (current.watchedAt ?? 0)) {
          byTitle.set(metaId, row as never);
        }
      };
      for (const [key, mark] of marks) {
        const row = progress.find((entry) => entry.key === key);
        offer(
          row
            ? {
                key,
                metaId: mark.metaId,
                type: row.type,
                name: row.name,
                poster: row.poster ?? null,
                background: row.background ?? null,
                season: row.season ?? null,
                episode: row.episode ?? null,
                watchedAt: mark.at,
              }
            : {
                key,
                metaId: mark.metaId,
                type: key.split(":").length >= 3 ? "series" : "movie",
                name: mark.metaId,
                poster: null,
                background: null,
                season: null,
                episode: null,
                watchedAt: mark.at,
              },
          mark.metaId,
        );
      }
      for (const entry of progress.filter(
        (row) => row.duration > 0 && row.position >= row.duration * 0.9,
      )) {
        offer(
          {
            key: entry.key,
            metaId: entry.metaId,
            type: entry.type,
            name: entry.name,
            poster: entry.poster ?? null,
            background: entry.background ?? null,
            season: entry.season ?? null,
            episode: entry.episode ?? null,
            watchedAt: entry.updatedAt,
          },
          entry.metaId,
        );
      }
      return [...byTitle.values()].sort(
        (a, b) => Number(b.watchedAt ?? 0) - Number(a.watchedAt ?? 0),
      );
    }

    case "player_open": {
      const request = payload.request as { url: string; title: string; startAt?: number; session?: PlayerSnapshot["session"] };
      player = {
        start: Date.now(),
        offset: request.startAt ?? 0,
        paused: false,
        duration: request.session?.type === "series" ? 3120 : 6300,
        title: request.title,
        volume: 100,
        speed: 1,
        muted: false,
        session: request.session,
      };
      return snapshot();
    }
    case "player_state":
      return snapshot();
    case "player_control": {
      if (!player) return null;
      const action = String(payload.action ?? "");
      const value = payload.value as number | null;
      if (action === "toggle-pause") {
        player.offset = snapshot()?.position ?? player.offset;
        player.start = Date.now();
        player.paused = !player.paused;
      }
      if (action === "seek" && value != null) {
        player.offset = value;
        player.start = Date.now();
      }
      if (action === "seek-rel" && value != null) {
        const position = snapshot()?.position ?? 0;
        player.offset = Math.max(0, position + value);
        player.start = Date.now();
      }
      if (action === "pause" && typeof value === "boolean") {
        player.offset = snapshot()?.position ?? player.offset;
        player.start = Date.now();
        player.paused = value;
      }
      if (action === "volume" && typeof value === "number") {
        player.volume = Math.min(200, Math.max(0, value));
      }
      if (action === "mute" && typeof value === "boolean") {
        player.muted = value;
      }
      if (action === "speed" && typeof value === "number") {
        player.speed = value;
      }
      if (action === "stop") player = null;
      // The bridge declares this command as a plain acknowledgement.
      return null;
    }
    case "player_stop":
      player = null;
      return null;
    case "player_subtitle":
      return null;
    // The preview lives in a browser tab, so the window is already the tab.
    case "window_fullscreen":
      return null;

    // Signed-out shapes so the preview shows the same empty states as the
    // desktop app instead of throwing.
    case "nuvio_status":
      return { signedIn: false, email: "", profile: 1, lastSync: 0, baseUrl: "" };
    case "stremio_status":
      return { signedIn: false, email: "", lastSync: 0 };
    case "status":
      return { connected: false, username: "", lastSync: 0, userCode: "", verificationUrl: "" };
    case "providers":
      return [
        { id: "realdebrid", name: "Real-Debrid", connected: false },
        { id: "alldebrid", name: "AllDebrid", connected: false },
        { id: "premiumize", name: "Premiumize", connected: false },
        { id: "torbox", name: "TorBox", connected: false },
      ];
    case "update_cached":
      return null;

    default:
      throw new Error("That needs the desktop app");
  }
}
