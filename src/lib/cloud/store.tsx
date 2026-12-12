import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { listen } from "@tauri-apps/api/event";
import { api, isTauri } from "../bridge";
import { errorMessage } from "../format";
import { useApp } from "../store";
import type { PlaybackSession } from "../types";
import {
  DEFAULT_CLOUD_SETTINGS,
  EMPTY_CLOUD_STATS,
  IDLE_SCAN_STATUS,
  type CloudCacheInfo,
  type CloudDriveAccount,
  type CloudDriveFolder,
  type CloudDriveStatus,
  type CloudFolder,
  type CloudNotification,
  type CloudLibraryFilter,
  type CloudMedia,
  type CloudPrepareState,
  type CloudScanStatus,
  type CloudSettings,
  type CloudSettingsPatch,
  type CloudStats,
  type CloudStream,
  type DdlSource,
  type DdlValidation,
  type DownloadJob,
  WHOLE_DRIVE_FOLDER_ID,
  isDownloadActive,
} from "./types";

const DESKTOP_ONLY = "Cloud needs the desktop app.";
const DISCONNECTED: CloudDriveStatus = { connected: false, email: null };
const ROW_LIMIT = 12;
const LIBRARY_LIMIT = 500;
const NO_PENDING: ReadonlySet<number> = new Set();
const NO_PREPARE: ReadonlyMap<number, CloudPrepareState> = new Map();
// A finished preparation lingers this long so its meter does not flash away.
const PREPARE_LINGER_MS = 900;
// The Downloads view's folder choice, kept across Cloud mounts.
const DOWNLOAD_DIR_KEY = "duvy.cloud.downloadDir";
// Set when the user removes the whole-Drive folder on purpose: the automatic
// whole-Drive default must not put it straight back.
const WHOLE_DRIVE_OPT_OUT_KEY = "duvy.cloud.wholeDrive.v1";

function wholeDriveOptedOut(): boolean {
  try {
    return localStorage.getItem(WHOLE_DRIVE_OPT_OUT_KEY) === "off";
  } catch {
    return false;
  }
}

function setWholeDriveOptedOut(off: boolean): void {
  try {
    if (off) localStorage.setItem(WHOLE_DRIVE_OPT_OUT_KEY, "off");
    else localStorage.removeItem(WHOLE_DRIVE_OPT_OUT_KEY);
  } catch {
    // Storage unavailable: the default simply re-applies next launch.
  }
}

function storedDownloadDir(): string {
  try {
    return window.localStorage.getItem(DOWNLOAD_DIR_KEY) ?? "";
  } catch {
    return "";
  }
}

type Row = Record<string, unknown>;

function row(value: unknown): Row {
  return value && typeof value === "object" && !Array.isArray(value) ? (value as Row) : {};
}

function readString(value: unknown, fallback = ""): string {
  return typeof value === "string" ? value : fallback;
}

function readNumber(value: unknown, fallback: number): number {
  return typeof value === "number" && Number.isFinite(value) && value >= 0 ? value : fallback;
}

function readOptionalNumber(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function readBoolean(value: unknown, fallback: boolean): boolean {
  return typeof value === "boolean" ? value : fallback;
}

/** Database ids arrive as numbers; a numeric string is accepted, junk is 0. */
function readId(value: unknown): number {
  const parsed =
    typeof value === "number" ? value : typeof value === "string" ? Number(value) : NaN;
  return Number.isFinite(parsed) && parsed > 0 ? Math.trunc(parsed) : 0;
}

/** Epoch seconds, epoch millis or an ISO string, always returned as millis. */
function readTimestamp(value: unknown): number | null {
  if (typeof value === "number" && Number.isFinite(value) && value > 0) {
    return value < 1e12 ? Math.round(value * 1000) : Math.round(value);
  }
  if (typeof value === "string" && value.trim()) {
    const parsed = Date.parse(value);
    return Number.isNaN(parsed) ? null : parsed;
  }
  return null;
}

/** Only real image links; a bare path would render as a broken image. */
function readArt(value: unknown): string | null {
  if (typeof value !== "string") return null;
  const url = value.trim();
  return /^(https?:\/\/|data:image\/)/i.test(url) ? url : null;
}

function readYear(value: unknown): string | null {
  if (typeof value === "number" && Number.isFinite(value) && value > 0) {
    return String(Math.trunc(value));
  }
  const text = readString(value).trim();
  return text || null;
}

function normalizeDrive(value: unknown): CloudDriveStatus {
  const raw = row(value);
  const email = readString(raw.email).trim();
  return { connected: raw.connected === true, email: email || null };
}

function normalizeAccount(value: unknown): CloudDriveAccount {
  const raw = row(value);
  return {
    email: readString(raw.email),
    storageUsed: readNumber(raw.storageUsed, 0),
    storageTotal: readNumber(raw.storageTotal, 0),
  };
}

function normalizeSettings(value: unknown): CloudSettings {
  const raw = row(value);
  const base = DEFAULT_CLOUD_SETTINGS;
  return {
    driveClientId: readString(raw.driveClientId).trim() || base.driveClientId,
    driveClientSecret: readString(raw.driveClientSecret, base.driveClientSecret),
    authServerUrl: readString(raw.authServerUrl, base.authServerUrl),
    archiveCacheDir: readString(raw.archiveCacheDir, base.archiveCacheDir),
    archiveCacheMaxGb: readNumber(raw.archiveCacheMaxGb, base.archiveCacheMaxGb),
    archiveCacheExpiryDays: readNumber(
      raw.archiveCacheExpiryDays,
      base.archiveCacheExpiryDays,
    ),
    resumePrompt: readBoolean(raw.resumePrompt, base.resumePrompt),
    tmdbApiKey: readString(raw.tmdbApiKey, base.tmdbApiKey),
  };
}

function normalizeFolder(value: unknown): CloudFolder | null {
  const raw = row(value);
  const id = readId(raw.id);
  if (!id) return null;
  return {
    id,
    folderId: readString(raw.folderId).trim(),
    folderName: readString(raw.folderName).trim() || "Drive folder",
    autoScan: readBoolean(raw.autoScan, true),
    lastScanned: readTimestamp(raw.lastScanned),
  };
}

function normalizeNotifications(value: unknown): CloudNotification[] {
  if (!Array.isArray(value)) return [];
  const out: CloudNotification[] = [];
  for (const entry of value) {
    const raw = row(entry);
    const id = readId(raw.id);
    if (!id) continue;
    out.push({
      id,
      kind: readString(raw.kind).trim() || "scan",
      title: readString(raw.title).trim() || "Cloud",
      body: readString(raw.body).trim(),
      isRead: readBoolean(raw.isRead, false),
      createdAt: readNumber(raw.createdAt, 0),
    });
  }
  return out;
}

function normalizeFolders(value: unknown): CloudFolder[] {
  if (!Array.isArray(value)) return [];
  const out: CloudFolder[] = [];
  for (const entry of value) {
    const folder = normalizeFolder(entry);
    if (folder) out.push(folder);
  }
  return out;
}

function normalizeDriveFolders(value: unknown): CloudDriveFolder[] {
  if (!Array.isArray(value)) return [];
  const seen = new Set<string>();
  const out: CloudDriveFolder[] = [];
  for (const entry of value) {
    const raw = row(entry);
    const id = readString(raw.id).trim();
    if (!id || seen.has(id)) continue;
    seen.add(id);
    out.push({
      id,
      name: readString(raw.name).trim() || "Untitled folder",
      modifiedTime: readString(raw.modifiedTime).trim() || null,
    });
  }
  return out;
}

function normalizeMedia(value: unknown): CloudMedia | null {
  const raw = row(value);
  const id = readId(raw.id);
  if (!id) return null;
  const kind = readString(raw.mediaType).toLowerCase();
  const seasonNumber = readOptionalNumber(raw.seasonNumber);
  const episodeNumber = readOptionalNumber(raw.episodeNumber);
  const episodeTitle = readString(raw.episodeTitle).trim();
  const title =
    readString(raw.title).trim() ||
    episodeTitle ||
    (episodeNumber !== null ? `Episode ${episodeNumber}` : "Untitled");
  return {
    id,
    parentId: readId(raw.parentId) || null,
    mediaType: kind === "tvshow" || kind === "tvepisode" ? kind : "movie",
    title,
    year: readYear(raw.year),
    overview: readString(raw.overview).trim() || null,
    posterPath: readArt(raw.posterPath),
    seasonNumber,
    episodeNumber,
    episodeTitle: episodeTitle || null,
    stillPath: readArt(raw.stillPath),
    durationSeconds: readNumber(raw.durationSeconds, 0),
    resumePositionSeconds: readNumber(raw.resumePositionSeconds, 0),
    lastWatched: readTimestamp(raw.lastWatched),
    tmdbId: readOptionalNumber(raw.tmdbId),
    imdbId: readString(raw.imdbId).trim() || null,
    isCloud: readBoolean(raw.isCloud, true),
    cloudFileId: readString(raw.cloudFileId).trim() || null,
    fileSizeBytes: readOptionalNumber(raw.fileSizeBytes),
    indexedAt: readTimestamp(raw.indexedAt),
    parentZipId: readString(raw.parentZipId).trim() || null,
    zipEntryPath: readString(raw.zipEntryPath).trim() || null,
    archiveFormat: readString(raw.archiveFormat).trim() || null,
  };
}

function normalizeMediaList(value: unknown): CloudMedia[] {
  if (!Array.isArray(value)) return [];
  const seen = new Set<number>();
  const out: CloudMedia[] = [];
  for (const entry of value) {
    const media = normalizeMedia(entry);
    if (!media || seen.has(media.id)) continue;
    seen.add(media.id);
    out.push(media);
  }
  return out;
}

function normalizeStats(value: unknown): CloudStats {
  const raw = row(value);
  return {
    movies: readNumber(raw.movies, 0),
    shows: readNumber(raw.shows, 0),
    episodes: readNumber(raw.episodes, 0),
    bytes: readNumber(raw.bytes, 0),
  };
}

/// One signature for "the library changed": shared by the poll tick and the
/// event-driven reload so neither re-triggers the other for the same change.
function librarySignature(statsRaw: unknown, recentRaw: unknown): string {
  const counts = normalizeStats(statsRaw);
  const recent = normalizeMediaList(recentRaw);
  return [
    counts.movies,
    counts.shows,
    counts.episodes,
    counts.bytes,
    recent.map((entry) => `${entry.id}@${entry.indexedAt ?? ""}`).join(","),
  ].join("|");
}

function normalizeScanStatus(value: unknown): CloudScanStatus {
  const raw = row(value);
  return {
    running: raw.running === true,
    background: raw.background === true,
    message: readString(raw.message).trim(),
    scanned: readNumber(raw.scanned, 0),
    indexed: readNumber(raw.indexed, 0),
    skipped: readNumber(raw.skipped, 0),
    failed: readNumber(raw.failed, 0),
  };
}

function normalizeStream(value: unknown): CloudStream {
  const raw = row(value);
  return {
    url: readString(raw.url).trim(),
    startAt: readNumber(raw.startAt, 0),
    title: readString(raw.title).trim(),
  };
}

function normalizePrepare(value: unknown): CloudPrepareState | null {
  const raw = row(value);
  const id = readId(raw.id);
  if (!id) return null;
  const phase = readString(raw.phase).toLowerCase();
  return {
    id,
    phase:
      phase === "extracting" || phase === "ready" || phase === "cancelled"
        ? phase
        : "downloading",
    received: readNumber(raw.received, 0),
    total: readNumber(raw.total, 0),
  };
}

function normalizeCacheInfo(value: unknown): CloudCacheInfo {
  const raw = row(value);
  return {
    directory: readString(raw.directory),
    bytes: readNumber(raw.bytes, 0),
    entries: readNumber(raw.entries, 0),
    maxBytes: readNumber(raw.maxBytes, 0),
  };
}

/** DDL ids are opaque strings; a numeric id from an older payload still works. */
function readTextId(value: unknown): string {
  if (typeof value === "string") return value.trim();
  if (typeof value === "number" && Number.isFinite(value)) return String(Math.trunc(value));
  return "";
}

/** The last path segment of a URL, for a source with no filename of its own. */
function filenameFromUrl(url: string): string {
  try {
    const name = new URL(url).pathname.split("/").filter(Boolean).pop();
    return name ? decodeURIComponent(name) : "";
  } catch {
    return "";
  }
}

function normalizeDdlValidation(value: unknown): DdlValidation {
  const raw = row(value);
  return {
    url: readString(raw.url).trim(),
    status: readNumber(raw.status, 0),
    size: readNumber(raw.size, 0),
    acceptsRanges: readBoolean(raw.acceptsRanges, false),
  };
}

function normalizeDdlSource(value: unknown): DdlSource | null {
  const raw = row(value);
  const id = readTextId(raw.id);
  if (!id) return null;
  const url = readString(raw.url).trim();
  const format = readString(raw.archiveFormat).trim();
  return {
    id,
    url,
    filename: readString(raw.filename).trim() || filenameFromUrl(url) || "Direct link",
    fileSize: readNumber(raw.fileSize, 0),
    archiveFormat: format || "archive",
    entryCount: readNumber(raw.entryCount, 0),
    videoCount: readNumber(raw.videoCount, 0),
    createdAt: readTimestamp(raw.createdAt),
    lastVerifiedAt: readTimestamp(raw.lastVerifiedAt),
    isExpired: readBoolean(raw.isExpired, false),
  };
}

function normalizeDdlSources(value: unknown): DdlSource[] {
  if (!Array.isArray(value)) return [];
  const seen = new Set<string>();
  const out: DdlSource[] = [];
  for (const entry of value) {
    const source = normalizeDdlSource(entry);
    if (!source || seen.has(source.id)) continue;
    seen.add(source.id);
    out.push(source);
  }
  return out;
}

/** Known job states, with the spellings other backends use folded in. */
function readDownloadStatus(value: unknown): DownloadJob["status"] {
  const status = readString(value).trim().toLowerCase();
  if (status === "preparing") return "preparing";
  if (status === "downloading" || status === "running" || status === "active") {
    return "downloading";
  }
  if (status === "completed" || status === "complete" || status === "done") return "completed";
  if (status === "failed" || status === "error") return "failed";
  if (status === "cancelled" || status === "canceled") return "cancelled";
  return "queued";
}

function normalizeDownloadJob(value: unknown): DownloadJob | null {
  const raw = row(value);
  const id = readTextId(raw.id);
  if (!id) return null;
  return {
    id,
    mediaId: readId(raw.mediaId) || null,
    title: readString(raw.title).trim() || "Download",
    fileName: readString(raw.fileName).trim(),
    targetPath: readString(raw.targetPath).trim(),
    status: readDownloadStatus(raw.status),
    receivedBytes: readNumber(raw.receivedBytes, 0),
    totalBytes: readNumber(raw.totalBytes, 0),
    speedBytes: readNumber(raw.speedBytes, 0),
    error: readString(raw.error).trim() || null,
    createdAt: readTimestamp(raw.createdAt),
    updatedAt: readTimestamp(raw.updatedAt),
  };
}

function normalizeDownloadJobs(value: unknown): DownloadJob[] {
  if (!Array.isArray(value)) return [];
  const seen = new Set<string>();
  const out: DownloadJob[] = [];
  for (const entry of value) {
    const job = normalizeDownloadJob(entry);
    if (!job || seen.has(job.id)) continue;
    seen.add(job.id);
    out.push(job);
  }
  return out;
}

/** Newest activity first; a job with no stamp sinks to the end. */
function byRecentActivity(a: DownloadJob, b: DownloadJob): number {
  return (b.updatedAt ?? b.createdAt ?? 0) - (a.updatedAt ?? a.createdAt ?? 0);
}

/** The coalesced progress event; a payload without an id cannot be matched. */
function normalizeDownloadEvent(
  value: unknown,
): { id: string; status: DownloadJob["status"]; received: number; total: number; speed: number } | null {
  const raw = row(value);
  const id = readTextId(raw.id);
  if (!id) return null;
  return {
    id,
    status: readDownloadStatus(raw.status),
    received: readNumber(raw.received, 0),
    total: readNumber(raw.total, 0),
    speed: readNumber(raw.speed, 0),
  };
}

/** A resume decision waiting on the dialog. */
export interface CloudPlayChoice {
  media: CloudMedia;
  /** Seconds into the title the resume would start at. */
  startAt: number;
}

export interface CloudStore {
  /** False in the browser preview, where the Cloud commands do not exist. */
  available: boolean;
  settings: CloudSettings;
  drive: CloudDriveStatus;
  account: CloudDriveAccount | null;
  /** A boot load or refresh is in flight. */
  loading: boolean;
  /** The OAuth flow is open, from start until finish or cancel. */
  connecting: boolean;
  /** The last failure, already turned into a readable line. */
  error: string | null;
  /** Starts OAuth and opens the consent page. False when it could not start. */
  connect: () => Promise<boolean>;
  /** Completes a started flow; joins the one connect already waits on. */
  finishConnect: () => Promise<CloudDriveStatus | null>;
  cancelConnect: () => Promise<void>;
  disconnect: () => Promise<void>;
  refreshAccount: () => Promise<CloudDriveAccount | null>;
  /** Merges a patch into the current settings and persists the result. */
  saveSettings: (patch: CloudSettingsPatch) => Promise<CloudSettings | null>;
  /** Reloads settings, Drive status and (when connected) the library. */
  refresh: () => Promise<void>;

  // --- P1 library surface ---
  folders: CloudFolder[];
  /** Background scan events, newest first. */
  notifications: CloudNotification[];
  unreadNotifications: number;
  loadNotifications: () => Promise<void>;
  markNotificationsRead: () => Promise<void>;
  /** Whether the tracked-folder list has loaded at least once. */
  foldersLoaded: boolean;
  /** Every folder in the account, for the picker; empty until loaded. */
  driveFolders: CloudDriveFolder[];
  driveFoldersLoading: boolean;
  loadDriveFolders: () => Promise<void>;
  /** Tracks the whole Drive ("root") if needed, then scans it. */
  scanWholeDrive: () => Promise<void>;
  library: CloudMedia[];
  stats: CloudStats;
  scanStatus: CloudScanStatus;
  /** The backend is scanning, or a scan command is still starting. */
  scanBusy: boolean;
  recentlyAdded: CloudMedia[];
  continueWatching: CloudMedia[];
  /** Non-null while a search is showing its results. */
  searchResults: CloudMedia[] | null;
  searching: boolean;
  libraryLoading: boolean;
  /** The open show, and its episodes. `showId` is set before the rows arrive. */
  showId: number | null;
  selectedShow: CloudMedia | null;
  showEpisodes: CloudMedia[];
  showLoading: boolean;
  /** The open details panel. `mediaId` is set before the info arrives. */
  mediaId: number | null;
  selectedMedia: CloudMedia | null;
  mediaLoading: boolean;
  /** Media ids with a progress mutation in flight. */
  pendingIds: ReadonlySet<number>;
  isPending: (id: number) => boolean;

  addFolder: (url: string) => Promise<boolean>;
  removeFolder: (id: number) => Promise<boolean>;
  scanFolder: (id: number) => Promise<void>;
  scanAll: () => Promise<void>;
  checkChanges: () => Promise<void>;
  cancelScan: () => Promise<void>;
  /** Reloads the library grid, stats and both home rows. True when every read landed. */
  refreshLibrary: () => Promise<boolean>;
  loadFolders: () => Promise<boolean>;
  /** Opens a show (and closes any open details panel). */
  loadShow: (showId: number, seed?: CloudMedia) => Promise<void>;
  closeShow: () => void;
  /** Opens a movie or episode's details panel; a show behind it stays open. */
  loadMedia: (id: number, seed?: CloudMedia) => Promise<boolean>;
  closeMedia: () => void;
  /** Searches the Cloud library; an empty query clears the results. */
  searchLibrary: (query: string) => Promise<void>;
  fixMatch: (id: number, tmdbId: number, mediaType: string) => Promise<boolean>;
  refreshSeries: (showId: number) => Promise<boolean>;
  updateProgress: (id: number, position: number, duration: number) => Promise<void>;
  clearProgress: (id: number) => Promise<void>;
  markComplete: (id: number, watched: boolean) => Promise<void>;
  /**
   * Permanently deletes the Drive file behind one row, after a safeguard
   * confirm. Shows are refused (delete per episode); archive entries warn
   * that the whole archive goes. True when the file is gone.
   */
  deleteFromDrive: (media: CloudMedia) => Promise<boolean>;
  /** Episodes of a show, without opening it (for the delete-selection modal). */
  fetchEpisodes: (showId: number) => Promise<CloudMedia[] | null>;
  /**
   * Permanently deletes the Drive files behind the selected episodes of a
   * show, after a summary confirm. Archive siblings share one file, so the
   * count is distinct files, not episodes.
   */
  deleteEpisodesFromDrive: (
    show: CloudMedia,
    episodes: CloudMedia[],
  ) => Promise<{ cancelled: boolean; deleted: number; failed: string[] }>;

  // --- Playback (P1) ---
  /** The media id whose stream is being prepared, or null. */
  playingId: number | null;
  /** Live preparation of archive entries, keyed by media id. */
  prepare: ReadonlyMap<number, CloudPrepareState>;
  /** Non-null while the resume dialog waits for an answer. */
  resumeChoice: CloudPlayChoice | null;
  /**
   * Play a movie or episode. With the resume prompt on and a saved position
   * past a few seconds, this opens the resume choice instead of starting.
   */
  playMedia: (media: CloudMedia, fromStart?: boolean) => Promise<void>;
  /** Answer the pending resume choice. `fromStart` ignores the saved position. */
  resumePlay: (fromStart: boolean) => Promise<void>;
  /** Dismiss the pending resume choice without starting anything. */
  cancelResume: () => void;
  /** Stops the stream proxy, which also cancels an in-flight preparation. */
  cancelPrepare: (id?: number) => Promise<void>;

  // --- Archive cache (P2) ---
  cacheInfo: CloudCacheInfo | null;
  loadCacheInfo: () => Promise<CloudCacheInfo | null>;
  clearCache: () => Promise<CloudCacheInfo | null>;
  cleanupCache: () => Promise<CloudCacheInfo | null>;

  // --- Direct links (P4) ---
  ddlSources: DdlSource[];
  /** Indexed entries per source id, filled as each source is opened. */
  ddlMedia: Readonly<Record<string, CloudMedia[]>>;
  ddlErrors: Readonly<Record<string, string>>;
  ddlLoading: boolean;
  /** A DDL command is in flight; its buttons should be disabled. */
  ddlBusy: boolean;
  /** The last probe result; the view hides it once the URL changes. */
  ddlValidation: DdlValidation | null;
  loadDdlSources: () => Promise<void>;
  loadDdlMedia: (sourceId: string) => Promise<void>;
  validateDdl: (url: string) => Promise<DdlValidation | null>;
  indexDdl: (url: string) => Promise<DdlSource | null>;
  checkDdl: (id: string) => Promise<DdlSource | null>;
  refreshDdl: (id: string, url: string) => Promise<DdlSource | null>;
  deleteDdl: (id: string) => Promise<boolean>;

  // --- Downloads (P4) ---
  downloads: DownloadJob[];
  downloadsLoading: boolean;
  /** A download command is in flight. */
  downloadBusy: boolean;
  /** Default folder for new downloads; empty uses the backend's Downloads folder. */
  downloadDir: string;
  setDownloadDir: (dir: string) => void;
  loadDownloads: () => Promise<void>;
  /** Starts a download for one Cloud media id; exposed for episode and details rows. */
  startDownload: (mediaId: number, targetDir?: string) => Promise<DownloadJob | null>;
  cancelDownload: (id: string) => Promise<void>;
  deleteDownload: (id: string) => Promise<void>;
  clearDownloads: () => Promise<void>;
  openDownload: (id: string) => Promise<void>;
}

const CloudContext = createContext<CloudStore | null>(null);

export function useCloud(): CloudStore {
  const store = useContext(CloudContext);
  if (!store) throw new Error("useCloud must be used inside <CloudProvider>");
  return store;
}

export function CloudProvider({ children }: { children: ReactNode }) {
  const available = isTauri();
  const { confirm, navigate, playRequest, notify } = useApp();
  const [settings, setSettings] = useState<CloudSettings>(DEFAULT_CLOUD_SETTINGS);
  const [drive, setDrive] = useState<CloudDriveStatus>(DISCONNECTED);
  const [account, setAccount] = useState<CloudDriveAccount | null>(null);
  const [loading, setLoading] = useState(available);
  const [connecting, setConnecting] = useState(false);
  const [error, setError] = useState<string | null>(available ? null : DESKTOP_ONLY);

  const [folders, setFolders] = useState<CloudFolder[]>([]);
  const [foldersLoaded, setFoldersLoaded] = useState(false);
  const [notifications, setNotifications] = useState<CloudNotification[]>([]);
  const [driveFolders, setDriveFolders] = useState<CloudDriveFolder[]>([]);
  const [driveFoldersLoading, setDriveFoldersLoading] = useState(false);
  const [library, setLibrary] = useState<CloudMedia[]>([]);
  const [stats, setStats] = useState<CloudStats>(EMPTY_CLOUD_STATS);
  const [scanStatus, setScanStatus] = useState<CloudScanStatus>(IDLE_SCAN_STATUS);
  const [scanPending, setScanPending] = useState(false);
  const [recentlyAdded, setRecentlyAdded] = useState<CloudMedia[]>([]);
  const [continueWatching, setContinueWatching] = useState<CloudMedia[]>([]);
  const [searchResults, setSearchResults] = useState<CloudMedia[] | null>(null);
  const [searching, setSearching] = useState(false);
  const [libraryLoading, setLibraryLoading] = useState(false);
  const [showId, setShowId] = useState<number | null>(null);
  const [selectedShow, setSelectedShow] = useState<CloudMedia | null>(null);
  const [showEpisodes, setShowEpisodes] = useState<CloudMedia[]>([]);
  const [showLoading, setShowLoading] = useState(false);
  const [mediaId, setMediaId] = useState<number | null>(null);
  const [selectedMedia, setSelectedMedia] = useState<CloudMedia | null>(null);
  const [mediaLoading, setMediaLoading] = useState(false);
  const [pendingIds, setPendingIds] = useState<ReadonlySet<number>>(NO_PENDING);
  const [playingId, setPlayingId] = useState<number | null>(null);
  const [prepare, setPrepare] = useState<ReadonlyMap<number, CloudPrepareState>>(NO_PREPARE);
  const [cacheInfo, setCacheInfo] = useState<CloudCacheInfo | null>(null);
  const [resumeChoice, setResumeChoice] = useState<CloudPlayChoice | null>(null);
  const [ddlSources, setDdlSources] = useState<DdlSource[]>([]);
  const [ddlMedia, setDdlMedia] = useState<Record<string, CloudMedia[]>>({});
  const [ddlErrors, setDdlErrors] = useState<Record<string, string>>({});
  const [ddlLoading, setDdlLoading] = useState(false);
  const [ddlBusy, setDdlBusy] = useState(false);
  const [ddlValidation, setDdlValidation] = useState<DdlValidation | null>(null);
  const [downloads, setDownloads] = useState<DownloadJob[]>([]);
  const [downloadsLoading, setDownloadsLoading] = useState(false);
  const [downloadBusy, setDownloadBusy] = useState(false);
  const [downloadDir, setDownloadDirState] = useState(storedDownloadDir);

  const mounted = useRef(true);
  const settingsRef = useRef(settings);
  const driveRef = useRef(drive);
  const foldersRef = useRef(folders);
  const wholeDriveTriedRef = useRef(false);
  // Only the newest boot/refresh may land.
  const loadingGen = useRef(0);
  // Only the newest account read may land.
  const accountGen = useRef(0);
  // Bumped when a flow starts or is cancelled: an older finish is then stale.
  const flowGen = useRef(0);
  const connectingRef = useRef(false);
  const finishRef = useRef<{ gen: number; promise: Promise<CloudDriveStatus | null> } | null>(
    null,
  );
  const saveQueue = useRef<Promise<unknown>>(Promise.resolve());
  // Bumped by every settings write, so a slow refresh cannot put old values back.
  const saveGen = useRef(0);

  // One generation per read group: only the newest response may land.
  const notificationsGen = useRef(0);
  const scanStatusGen = useRef(0);
  const driveFoldersGen = useRef(0);
  const folderGen = useRef(0);
  const libraryGen = useRef(0);
  const rowsGen = useRef(0);
  const statsGen = useRef(0);
  const showGen = useRef(0);
  const mediaGen = useRef(0);
  const searchGen = useRef(0);
  const ddlSourcesGen = useRef(0);
  const ddlMediaGens = useRef<Map<string, number>>(new Map());
  const downloadsGen = useRef(0);
  const ddlBusyRef = useRef(false);
  const downloadBusyRef = useRef(false);
  // The scan event and the scan commands share these, so no second scan starts.
  const scanRunningRef = useRef(false);
  const scanBackgroundRef = useRef(false);
  // Last library signature the hot-reload poll saw; null until first check.
  const librarySigRef = useRef<string | null>(null);
  const showIdRef = useRef<number | null>(null);
  const mediaIdRef = useRef<number | null>(null);
  const scanPendingRef = useRef(false);
  const pendingRef = useRef<Set<number>>(new Set());
  // Media ids with a Drive deletion in flight.
  const deletingRef = useRef<Set<number>>(new Set());
  const mutationQueue = useRef<Promise<unknown>>(Promise.resolve());
  // One Cloud stream at a time, and one generation so a stale start stands down.
  const playBusy = useRef(false);
  const playGen = useRef(0);
  // The proxy this screen started, until the player has taken it over.
  const streamHandle = useRef<{ gen: number; handedOff: boolean } | null>(null);
  // Prepare meters that finished, waiting out their linger before removal.
  const prepareTimers = useRef<Map<number, number>>(new Map());
  // Set by cancelPrepare so the cancelled start does not report an error.
  const prepareCancelled = useRef(false);

  const fail = useCallback((message: string) => {
    if (mounted.current) setError(message);
  }, []);

  const applySettings = useCallback((next: CloudSettings) => {
    settingsRef.current = next;
    if (mounted.current) setSettings(next);
  }, []);

  const applyDrive = useCallback((next: CloudDriveStatus) => {
    driveRef.current = next;
    if (mounted.current) setDrive(next);
  }, []);

  const applyScanStatus = useCallback((next: CloudScanStatus) => {
    scanRunningRef.current = next.running;
    scanBackgroundRef.current = next.background;
    if (mounted.current) setScanStatus(next);
  }, []);

  /** Marks one prepare entry finished; it is removed after the linger. */
  const settlePrepare = useCallback((id: number) => {
    if (mounted.current) {
      setPrepare((current) => {
        const entry = current.get(id);
        if (!entry || entry.phase === "ready" || entry.phase === "cancelled") {
          return current;
        }
        const copy = new Map(current);
        copy.set(id, { ...entry, phase: "cancelled" });
        return copy;
      });
    }
    const timer = prepareTimers.current.get(id);
    if (timer !== undefined) window.clearTimeout(timer);
    const late = window.setTimeout(() => {
      prepareTimers.current.delete(id);
      if (!mounted.current) return;
      setPrepare((current) => {
        if (!current.has(id)) return current;
        const copy = new Map(current);
        copy.delete(id);
        return copy;
      });
    }, PREPARE_LINGER_MS);
    prepareTimers.current.set(id, late);
  }, []);

  /** Merges one prepare update; a finished entry is dropped after a short linger. */
  const applyPrepare = useCallback(
    (next: CloudPrepareState) => {
      if (!mounted.current) return;
      // A new update supersedes any pending removal of the previous one.
      const timer = prepareTimers.current.get(next.id);
      if (timer !== undefined) {
        window.clearTimeout(timer);
        prepareTimers.current.delete(next.id);
      }
      setPrepare((current) => {
        const copy = new Map(current);
        copy.set(next.id, next);
        return copy;
      });
      if (next.phase === "ready" || next.phase === "cancelled") settlePrepare(next.id);
    },
    [settlePrepare],
  );

  const loadAccount = useCallback(async (): Promise<CloudDriveAccount | null> => {
    if (!available) return null;
    const run = ++accountGen.current;
    try {
      const next = normalizeAccount(await api.cloud.driveAccount());
      if (!mounted.current || run !== accountGen.current) return null;
      setAccount(next);
      return next;
    } catch (e) {
      if (mounted.current && run === accountGen.current) fail(errorMessage(e));
      return null;
    }
  }, [available, fail]);

  const refreshAccount = useCallback(async (): Promise<CloudDriveAccount | null> => {
    if (!available) {
      fail(DESKTOP_ONLY);
      return null;
    }
    if (!driveRef.current.connected) {
      if (mounted.current) setAccount(null);
      return null;
    }
    const next = await loadAccount();
    if (next && mounted.current) setError(null);
    return next;
  }, [available, fail, loadAccount]);

  // --- P1 loaders ---------------------------------------------------------

  const loadFolders = useCallback(async (): Promise<boolean> => {
    if (!available) return false;
    const run = ++folderGen.current;
    try {
      const next = normalizeFolders(await api.cloud.folders());
      if (mounted.current && run === folderGen.current) {
        foldersRef.current = next;
        setFolders(next);
        setError(null);
      }
      return mounted.current && run === folderGen.current;
    } catch (e) {
      if (mounted.current && run === folderGen.current) {
        fail(errorMessage(e, "Could not load Drive folders."));
      }
      return false;
    } finally {
      if (mounted.current && run === folderGen.current) setFoldersLoaded(true);
    }
  }, [available, fail]);

  const loadNotifications = useCallback(async (): Promise<void> => {
    if (!available) return;
    const run = ++notificationsGen.current;
    try {
      const next = normalizeNotifications(await api.cloud.notifications());
      if (mounted.current && run === notificationsGen.current) setNotifications(next);
    } catch {
      // Advisory: the list refreshes again after the next scan.
    }
  }, [available]);

  const markNotificationsRead = useCallback(async (): Promise<void> => {
    if (!available) return;
    try {
      await api.cloud.markNotificationsRead();
      await loadNotifications();
    } catch (e) {
      fail(errorMessage(e, "Could not mark notifications as read."));
    }
  }, [available, fail, loadNotifications]);

  const loadDriveFolders = useCallback(async (): Promise<void> => {
    if (!available) {
      fail(DESKTOP_ONLY);
      return;
    }
    const run = ++driveFoldersGen.current;
    if (mounted.current) setDriveFoldersLoading(true);
    try {
      const next = normalizeDriveFolders(await api.cloud.driveFolders());
      if (mounted.current && run === driveFoldersGen.current) {
        setDriveFolders(next);
        setError(null);
      }
    } catch (e) {
      if (mounted.current && run === driveFoldersGen.current) {
        fail(errorMessage(e, "Could not list your Drive folders."));
      }
    } finally {
      if (mounted.current && run === driveFoldersGen.current) setDriveFoldersLoading(false);
    }
  }, [available, fail]);

  const loadScanStatus = useCallback(async (): Promise<void> => {
    if (!available) return;
    const run = ++scanStatusGen.current;
    try {
      const next = normalizeScanStatus(await api.cloud.scanStatus());
      if (mounted.current && run === scanStatusGen.current) applyScanStatus(next);
    } catch {
      // Advisory: a failed status read leaves the last known state in place.
    }
  }, [available, applyScanStatus]);

  const loadStats = useCallback(async (): Promise<boolean> => {
    if (!available) return false;
    const run = ++statsGen.current;
    try {
      const next = normalizeStats(await api.cloud.stats());
      if (mounted.current && run === statsGen.current) setStats(next);
      return mounted.current && run === statsGen.current;
    } catch (e) {
      if (mounted.current && run === statsGen.current) {
        fail(errorMessage(e, "Could not load Cloud stats."));
      }
      return false;
    }
  }, [available, fail]);

  const runCacheAction = useCallback(
    async (
      action: () => Promise<unknown>,
      failure: string,
    ): Promise<CloudCacheInfo | null> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return null;
      }
      try {
        const next = normalizeCacheInfo(await action());
        if (mounted.current) setCacheInfo(next);
        return next;
      } catch (e) {
        fail(errorMessage(e, failure));
        return null;
      }
    },
    [available, fail],
  );

  const loadCacheInfo = useCallback(
    (): Promise<CloudCacheInfo | null> =>
      runCacheAction(() => api.cloud.cacheInfo(), "Could not read the archive cache."),
    [runCacheAction],
  );

  const clearCache = useCallback(
    (): Promise<CloudCacheInfo | null> =>
      runCacheAction(() => api.cloud.cacheClear(), "Could not clear the archive cache."),
    [runCacheAction],
  );

  const cleanupCache = useCallback(
    (): Promise<CloudCacheInfo | null> =>
      runCacheAction(() => api.cloud.cacheCleanup(), "Could not clean up the archive cache."),
    [runCacheAction],
  );

  const loadHomeRows = useCallback(async (): Promise<boolean> => {
    if (!available) return false;
    const run = ++rowsGen.current;
    let ok = true;
    // Land each row as soon as its own fetch resolves: waiting for both
    // lets one slow invoke stall Recently Added behind the generation
    // guard, which is how the mounted view stayed stale while stats moved.
    const recent = api.cloud.recentlyAdded(ROW_LIMIT).then(
      (value) => {
        if (mounted.current && run === rowsGen.current) {
          setRecentlyAdded(normalizeMediaList(value));
        }
      },
      (error: unknown) => {
        ok = false;
        if (mounted.current && run === rowsGen.current) {
          fail(errorMessage(error, "Could not load the Cloud home rows."));
        }
      },
    );
    const cont = api.cloud.continueWatching(ROW_LIMIT).then(
      (value) => {
        if (mounted.current && run === rowsGen.current) {
          setContinueWatching(normalizeMediaList(value));
        }
      },
      (error: unknown) => {
        ok = false;
        if (mounted.current && run === rowsGen.current) {
          fail(errorMessage(error, "Could not load the Cloud home rows."));
        }
      },
    );
    await Promise.allSettled([recent, cont]);
    return ok && mounted.current && run === rowsGen.current;
  }, [available, fail]);

  const loadLibrary = useCallback(
    async (filter: CloudLibraryFilter = { limit: LIBRARY_LIMIT }): Promise<boolean> => {
      if (!available) return false;
      const run = ++libraryGen.current;
      if (mounted.current) setLibraryLoading(true);
      try {
        const next = normalizeMediaList(await api.cloud.library(filter));
        if (mounted.current && run === libraryGen.current) {
          setLibrary(next);
          setError(null);
        }
        return mounted.current && run === libraryGen.current;
      } catch (e) {
        if (mounted.current && run === libraryGen.current) {
          fail(errorMessage(e, "Could not load the Cloud library."));
        }
        return false;
      } finally {
        if (mounted.current && run === libraryGen.current) setLibraryLoading(false);
      }
    },
    [available, fail],
  );

  const refreshLibrary = useCallback(async (): Promise<boolean> => {
    if (!available) {
      fail(DESKTOP_ONLY);
      return false;
    }
    const results = await Promise.allSettled([
      loadLibrary({ limit: LIBRARY_LIMIT }),
      loadStats(),
      loadHomeRows(),
    ]);
    return results.every((result) => result.status === "fulfilled" && result.value);
  }, [available, fail, loadHomeRows, loadLibrary, loadStats]);

  const loadLibraryData = useCallback(async (): Promise<void> => {
    if (!available) return;
    await Promise.allSettled([
      refreshLibrary(),
      loadFolders(),
      loadScanStatus(),
      loadNotifications(),
    ]);
  }, [available, loadFolders, loadNotifications, loadScanStatus, refreshLibrary]);

  const resetLibraryData = useCallback(() => {
    folderGen.current += 1;
    libraryGen.current += 1;
    rowsGen.current += 1;
    statsGen.current += 1;
    showGen.current += 1;
    mediaGen.current += 1;
    searchGen.current += 1;
    scanRunningRef.current = false;
    scanPendingRef.current = false;
    pendingRef.current.clear();
    if (!mounted.current) return;
    foldersRef.current = [];
    wholeDriveTriedRef.current = false;
    setFolders([]);
    setFoldersLoaded(false);
    setNotifications([]);
    setDriveFolders([]);
    setLibrary([]);
    setStats(EMPTY_CLOUD_STATS);
    setScanStatus(IDLE_SCAN_STATUS);
    setScanPending(false);
    setRecentlyAdded([]);
    setContinueWatching([]);
    setSearchResults(null);
    setSearching(false);
    setLibraryLoading(false);
    setShowId(null);
    setSelectedShow(null);
    setShowEpisodes([]);
    setShowLoading(false);
    setMediaId(null);
    setSelectedMedia(null);
    setMediaLoading(false);
    setPendingIds(NO_PENDING);
    if (!playBusy.current) {
      setPlayingId(null);
      setResumeChoice(null);
      for (const timer of prepareTimers.current.values()) window.clearTimeout(timer);
      prepareTimers.current.clear();
      setPrepare(NO_PREPARE);
    }
  }, []);

  // --- Drive connect (P0) --------------------------------------------------

  const beginFinish = useCallback(
    (gen: number): Promise<CloudDriveStatus | null> => {
      const running = finishRef.current;
      if (running && running.gen === gen) return running.promise;
      const entry: { gen: number; promise: Promise<CloudDriveStatus | null> } = {
        gen,
        promise: Promise.resolve(null),
      };
      if (gen === flowGen.current) {
        connectingRef.current = true;
        if (mounted.current) setConnecting(true);
      }
      entry.promise = (async () => {
        try {
          const status = normalizeDrive(await api.cloud.driveConnectFinish());
          if (mounted.current && gen === flowGen.current) {
            applyDrive(status);
            setError(null);
            if (status.connected) {
              void loadAccount();
              void loadLibraryData();
            }
          }
          return status;
        } catch (e) {
          if (mounted.current && gen === flowGen.current) fail(errorMessage(e));
          return null;
        } finally {
          if (finishRef.current === entry) finishRef.current = null;
          if (gen === flowGen.current) {
            connectingRef.current = false;
            if (mounted.current) setConnecting(false);
          }
        }
      })();
      finishRef.current = entry;
      return entry.promise;
    },
    [applyDrive, fail, loadAccount, loadLibraryData],
  );

  const finishConnect = useCallback(async (): Promise<CloudDriveStatus | null> => {
    if (!available) {
      fail(DESKTOP_ONLY);
      return null;
    }
    if (driveRef.current.connected) return driveRef.current;
    return beginFinish(flowGen.current);
  }, [available, beginFinish, fail]);

  const connect = useCallback(async (): Promise<boolean> => {
    if (!available) {
      fail(DESKTOP_ONLY);
      return false;
    }
    // One connect at a time: a second click must not open a second listener.
    if (connectingRef.current) return false;
    if (driveRef.current.connected) return true;
    connectingRef.current = true;
    const gen = ++flowGen.current;
    if (mounted.current) {
      setConnecting(true);
      setError(null);
    }
    try {
      // The backend opens the consent page itself; the returned URL is informational.
      await api.cloud.driveConnectStart();
      if (!mounted.current || gen !== flowGen.current) return false;
      // Wait for the loopback callback now, so a caller that only invokes
      // connect still completes the flow; finishConnect joins this same run.
      void beginFinish(gen);
      return true;
    } catch (e) {
      if (gen === flowGen.current) {
        connectingRef.current = false;
        if (mounted.current) {
          setConnecting(false);
          fail(errorMessage(e));
        }
      }
      return false;
    }
  }, [available, beginFinish, fail]);

  const cancelConnect = useCallback(async (): Promise<void> => {
    if (!available) {
      fail(DESKTOP_ONLY);
      return;
    }
    const wasConnecting = connectingRef.current;
    // Invalidate the pending finish before the backend closes its listener.
    flowGen.current += 1;
    connectingRef.current = false;
    if (mounted.current) setConnecting(false);
    if (!wasConnecting) return;
    try {
      await api.cloud.driveCancel();
    } catch (e) {
      fail(errorMessage(e));
    }
  }, [available, fail]);

  const disconnect = useCallback(async (): Promise<void> => {
    if (!available) {
      fail(DESKTOP_ONLY);
      return;
    }
    if (connectingRef.current) await cancelConnect();
    try {
      const status = normalizeDrive(await api.cloud.driveDisconnect());
      if (!mounted.current) return;
      applyDrive(status);
      accountGen.current += 1;
      setAccount(null);
      setError(null);
      resetLibraryData();
    } catch (e) {
      fail(errorMessage(e));
    }
  }, [applyDrive, available, cancelConnect, fail, resetLibraryData]);

  // --- P1 actions ---------------------------------------------------------

  const addFolder = useCallback(
    async (url: string): Promise<boolean> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return false;
      }
      try {
        await api.cloud.addFolder(url);
        await loadFolders();
        if (mounted.current) setError(null);
        return true;
      } catch (e) {
        fail(errorMessage(e, "Could not add that folder."));
        return false;
      }
    },
    [available, fail, loadFolders],
  );

  const removeFolder = useCallback(
    async (id: number): Promise<boolean> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return false;
      }
      // Removing the whole-Drive folder is the user's opt-out of the default.
      if (foldersRef.current.find((folder) => folder.id === id)?.folderId === WHOLE_DRIVE_FOLDER_ID) {
        setWholeDriveOptedOut(true);
      }
      try {
        await api.cloud.removeFolder(id);
        await loadFolders();
        if (mounted.current) setError(null);
        return true;
      } catch (e) {
        fail(errorMessage(e, "Could not remove that folder."));
        return false;
      }
    },
    [available, fail, loadFolders],
  );

  const runScan = useCallback(
    async (task: () => Promise<unknown>, failText: string): Promise<void> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return;
      }
      if (scanPendingRef.current) return;
      // A silent background poll may be mid-flight (every few seconds); let
      // it finish instead of silently swallowing the user's Scan click.
      if (scanRunningRef.current && scanBackgroundRef.current) {
        // Claim the wait immediately: a second click must not start a
        // duplicate wait loop polling the same status.
        scanPendingRef.current = true;
        if (mounted.current) setScanPending(true);
        const deadline = Date.now() + 30_000;
        while (mounted.current && scanRunningRef.current && Date.now() < deadline) {
          await new Promise((resolve) => setTimeout(resolve, 250));
          await loadScanStatus();
        }
        scanPendingRef.current = false;
        if (mounted.current) setScanPending(false);
        if (!mounted.current) return;
      }
      if (scanRunningRef.current) return;
      scanPendingRef.current = true;
      if (mounted.current) setScanPending(true);
      try {
        await task();
        if (mounted.current) setError(null);
        await loadScanStatus();
      } catch (e) {
        fail(errorMessage(e, failText));
      } finally {
        scanPendingRef.current = false;
        if (mounted.current) setScanPending(false);
        if (driveRef.current.connected) {
          await Promise.allSettled([loadFolders(), refreshLibrary()]);
        }
      }
    },
    [available, fail, loadFolders, loadScanStatus, refreshLibrary],
  );

  const scanFolder = useCallback(
    (id: number): Promise<void> =>
      runScan(() => api.cloud.scanFolder(id), "Could not scan that folder."),
    [runScan],
  );

  const scanAll = useCallback(
    (): Promise<void> => runScan(() => api.cloud.scanAll(), "Could not start the scan."),
    [runScan],
  );

  const checkChanges = useCallback(
    (): Promise<void> =>
      runScan(() => api.cloud.checkChanges(), "Could not check Drive for changes."),
    [runScan],
  );

  const scanWholeDrive = useCallback(async (): Promise<void> => {
    setWholeDriveOptedOut(false);
    wholeDriveTriedRef.current = true;
    const existing = foldersRef.current.find(
      (folder) => folder.folderId === WHOLE_DRIVE_FOLDER_ID,
    );
    if (existing) {
      await scanFolder(existing.id);
      return;
    }
    const ok = await addFolder(WHOLE_DRIVE_FOLDER_ID);
    if (ok) await scanAll();
  }, [addFolder, scanAll, scanFolder]);

  // Whole Drive is the default scope: once connected with nothing tracked,
  // track "root" and scan it. Removing that folder opts out for good.
  useEffect(() => {
    if (!available || !drive.connected || !foldersLoaded) return;
    if (wholeDriveTriedRef.current || folders.length > 0) return;
    if (wholeDriveOptedOut()) {
      wholeDriveTriedRef.current = true;
      return;
    }
    wholeDriveTriedRef.current = true;
    void (async () => {
      const ok = await addFolder(WHOLE_DRIVE_FOLDER_ID);
      if (ok) await scanAll();
    })();
  }, [available, drive.connected, foldersLoaded, folders.length, addFolder, scanAll]);

  const cancelScan = useCallback(async (): Promise<void> => {
    if (!available) {
      fail(DESKTOP_ONLY);
      return;
    }
    try {
      await api.cloud.cancelScan();
    } catch (e) {
      fail(errorMessage(e, "Could not cancel the scan."));
    } finally {
      await loadScanStatus();
    }
  }, [available, fail, loadScanStatus]);

  const loadShowEpisodes = useCallback(
    async (id: number, readHeader: boolean): Promise<boolean> => {
      const run = ++showGen.current;
      if (mounted.current) {
        setShowLoading(true);
        setError(null);
      }
      const [episodesResult, infoResult] = await Promise.allSettled([
        api.cloud.episodes(id),
        readHeader ? api.cloud.mediaInfo(id) : Promise.resolve(null),
      ]);
      if (!mounted.current || run !== showGen.current) return false;
      if (episodesResult.status === "fulfilled") {
        setShowEpisodes(normalizeMediaList(episodesResult.value));
      }
      if (infoResult.status === "fulfilled") {
        const info = normalizeMedia(infoResult.value);
        if (info) setSelectedShow(info);
      }
      setShowLoading(false);
      const problem = [episodesResult, infoResult].find(
        (result) => result.status === "rejected",
      );
      if (problem && problem.status === "rejected") {
        fail(errorMessage(problem.reason, "Could not load that show."));
      }
      return !problem;
    },
    [fail],
  );

  const loadShow = useCallback(
    async (id: number, seed?: CloudMedia): Promise<void> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return;
      }
      mediaGen.current += 1;
      if (mounted.current) {
        setMediaId(null);
        setSelectedMedia(null);
        setMediaLoading(false);
        setShowId(id);
        setSelectedShow((current) => seed ?? (current?.id === id ? current : null));
      }
      await loadShowEpisodes(id, true);
    },
    [available, fail, loadShowEpisodes],
  );

  const closeShow = useCallback(() => {
    showGen.current += 1;
    mediaGen.current += 1;
    if (!mounted.current) return;
    setShowId(null);
    setSelectedShow(null);
    setShowEpisodes([]);
    setShowLoading(false);
    setMediaId(null);
    setSelectedMedia(null);
    setMediaLoading(false);
  }, []);

  const loadMedia = useCallback(
    async (id: number, seed?: CloudMedia): Promise<boolean> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return false;
      }
      const run = ++mediaGen.current;
      if (mounted.current) {
        setMediaId(id);
        setSelectedMedia((current) => seed ?? (current?.id === id ? current : null));
        setMediaLoading(true);
        setError(null);
      }
      try {
        const next = normalizeMedia(await api.cloud.mediaInfo(id));
        if (!mounted.current || run !== mediaGen.current) return false;
        if (next) setSelectedMedia(next);
        return true;
      } catch (e) {
        if (run === mediaGen.current) {
          fail(errorMessage(e, "Could not load that title."));
        }
        return false;
      } finally {
        if (mounted.current && run === mediaGen.current) setMediaLoading(false);
      }
    },
    [available, fail],
  );

  const closeMedia = useCallback(() => {
    mediaGen.current += 1;
    if (!mounted.current) return;
    setMediaId(null);
    setSelectedMedia(null);
    setMediaLoading(false);
  }, []);

  const searchLibrary = useCallback(
    async (query: string): Promise<void> => {
      if (!available) return;
      const text = query.trim();
      const run = ++searchGen.current;
      if (!text) {
        if (mounted.current) {
          setSearchResults(null);
          setSearching(false);
        }
        return;
      }
      if (mounted.current) setSearching(true);
      try {
        const next = normalizeMediaList(await api.cloud.search(text));
        if (mounted.current && run === searchGen.current) setSearchResults(next);
      } catch (e) {
        if (run === searchGen.current) fail(errorMessage(e, "Could not search Cloud."));
      } finally {
        if (mounted.current && run === searchGen.current) setSearching(false);
      }
    },
    [available, fail],
  );

  /** Replaces one media row everywhere it is already shown. */
  const patchMedia = useCallback((next: CloudMedia) => {
    if (!mounted.current) return;
    const swap = (rows: CloudMedia[]) =>
      rows.map((entry) => (entry.id === next.id ? next : entry));
    setLibrary(swap);
    setShowEpisodes(swap);
    setRecentlyAdded(swap);
    setSearchResults((current) => (current ? swap(current) : current));
    setContinueWatching(swap);
    setSelectedShow((current) => (current?.id === next.id ? next : current));
    setDdlMedia((current) =>
      Object.fromEntries(Object.entries(current).map(([id, rows]) => [id, swap(rows)])),
    );
    setSelectedMedia((current) => (current?.id === next.id ? next : current));
  }, []);

  const runMediaAction = useCallback(
    (id: number, task: () => Promise<unknown>, failText: string): Promise<void> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return Promise.resolve();
      }
      // One mutation per title, and all of them in order.
      if (pendingRef.current.has(id)) return Promise.resolve();
      pendingRef.current.add(id);
      if (mounted.current) setPendingIds(new Set(pendingRef.current));
      const run = mutationQueue.current
        .catch(() => undefined)
        .then(async () => {
          try {
            await task();
            try {
              const fresh = normalizeMedia(await api.cloud.mediaInfo(id));
              if (fresh) patchMedia(fresh);
            } catch {
              // The mutation landed; a failed readback is covered by the next refresh.
            }
            if (driveRef.current.connected) await loadHomeRows();
            if (mounted.current) setError(null);
          } catch (e) {
            fail(errorMessage(e, failText));
          } finally {
            pendingRef.current.delete(id);
            if (mounted.current) setPendingIds(new Set(pendingRef.current));
          }
        });
      mutationQueue.current = run;
      return run;
    },
    [available, fail, loadHomeRows, patchMedia],
  );

  const updateProgress = useCallback(
    (id: number, position: number, duration: number): Promise<void> =>
      runMediaAction(
        id,
        () => api.cloud.updateProgress(id, position, duration),
        "Could not save that progress.",
      ),
    [runMediaAction],
  );

  const clearProgress = useCallback(
    (id: number): Promise<void> =>
      runMediaAction(id, () => api.cloud.clearProgress(id), "Could not clear that progress."),
    [runMediaAction],
  );

  const markComplete = useCallback(
    (id: number, watched: boolean): Promise<void> =>
      runMediaAction(
        id,
        () => api.cloud.markComplete(id, watched),
        "Could not update the watched state.",
      ),
    [runMediaAction],
  );

  // --- Playback (P1) ------------------------------------------------------

  /** Starts the stream, opens the player, and owns the proxy until it does. */
  const startPlayback = useCallback(
    async (media: CloudMedia, startAt: number, fromStart: boolean): Promise<void> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return;
      }
      if (playBusy.current) return;
      playBusy.current = true;
      prepareCancelled.current = false;
      const gen = ++playGen.current;
      if (mounted.current) {
        setPlayingId(media.id);
        setError(null);
      }
      // The proxy is only ours until the player opens; the player stops it after.
      let proxy: { gen: number; handedOff: boolean } | null = null;
      try {
        const stream = normalizeStream(await api.cloud.streamUrl(media.id));
        // A cancel that lands just after the stream resolved must not open
        // the player on a proxy that was already stopped.
        if (gen !== playGen.current || !mounted.current || prepareCancelled.current) {
          await api.cloud.stopStream().catch(() => undefined);
          if (mounted.current) settlePrepare(media.id);
          return;
        }
        if (!stream.url) throw new Error("Cloud did not return a playable stream.");
        proxy = { gen, handedOff: false };
        streamHandle.current = proxy;
        const key = `cloud:${media.id}`;
        const session: PlaybackSession = {
          key,
          metaId: key,
          type: media.mediaType,
          name: media.title,
          poster: media.posterPath ?? null,
          background: media.stillPath ?? media.posterPath ?? null,
          season: media.seasonNumber ?? null,
          episode: media.episodeNumber ?? null,
          episodeTitle: media.episodeTitle ?? null,
          cloudId: media.id,
        };
        // A chosen start wins; otherwise the backend's saved position is the
        // freshest, and the row's own position is the fallback.
        const at = fromStart ? 0 : startAt > 0 ? startAt : Math.max(0, stream.startAt);
        const opened = await playRequest({
          url: stream.url,
          title: stream.title || media.title,
          startAt: at,
          session,
        });
        if (!opened) {
          if (!proxy.handedOff) {
            await api.cloud.stopStream().catch(() => undefined);
            if (streamHandle.current === proxy) streamHandle.current = null;
          }
          return;
        }
        // From here the player owns the stream and stops the proxy itself.
        proxy.handedOff = true;
        if (streamHandle.current === proxy) streamHandle.current = null;
        if (mounted.current) navigate({ name: "player" });
      } catch (e) {
        if (proxy && !proxy.handedOff) {
          await api.cloud.stopStream().catch(() => undefined);
          if (streamHandle.current === proxy) streamHandle.current = null;
        }
        if (mounted.current && gen === playGen.current && !prepareCancelled.current) {
          settlePrepare(media.id);
          fail(errorMessage(e, "Could not start Cloud playback."));
        }
      } finally {
        playBusy.current = false;
        if (mounted.current && gen === playGen.current) setPlayingId(null);
      }
    },
    [available, fail, navigate, playRequest, settlePrepare],
  );

  const playMedia = useCallback(
    async (media: CloudMedia, fromStart = false): Promise<void> => {
      const startAt = fromStart ? 0 : Math.max(0, Math.round(media.resumePositionSeconds));
      // Ask before starting when there is a real position to return to.
      if (!fromStart && settings.resumePrompt && startAt > 5) {
        setResumeChoice({ media, startAt });
        return;
      }
      await startPlayback(media, startAt, fromStart);
    },
    [settings.resumePrompt, startPlayback],
  );

  const resumePlay = useCallback(
    async (fromStart: boolean): Promise<void> => {
      const choice = resumeChoice;
      setResumeChoice(null);
      if (!choice) return;
      await startPlayback(choice.media, choice.startAt, fromStart);
    },
    [resumeChoice, startPlayback],
  );

  const cancelResume = useCallback(() => {
    setResumeChoice(null);
    // The dialog opens before a stream starts; this is the defensive stop for
    // a stream that was already being prepared.
    const handle = streamHandle.current;
    if (!handle || handle.handedOff) return;
    streamHandle.current = null;
    void api.cloud.stopStream().catch(() => undefined);
  }, []);

  const cancelPrepare = useCallback(
    async (id?: number): Promise<void> => {
      if (!available) return;
      prepareCancelled.current = true;
      // The stop command also cancels an extraction in flight; the backend
      // then emits its "cancelled" prepare event.
      try {
        await api.cloud.stopStream();
      } catch {
        // Nothing was running: the cancel is already satisfied.
      }
      if (id !== undefined) settlePrepare(id);
    },
    [available, settlePrepare],
  );

  const fixMatch = useCallback(
    async (id: number, tmdbId: number, mediaType: string): Promise<boolean> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return false;
      }
      if (!(tmdbId > 0)) return false;
      try {
        const fresh = normalizeMedia(await api.cloud.fixMatch(id, tmdbId, mediaType));
        if (fresh) patchMedia(fresh);
        if (showId !== null) await loadShowEpisodes(showId, false);
        // A match on the series also changes the open episode's metadata.
        if (mediaId !== null && mediaId !== id) {
          const selected = normalizeMedia(
            await api.cloud.mediaInfo(mediaId).catch(() => null),
          );
          if (selected) patchMedia(selected);
        }
        if (mounted.current) setError(null);
        return true;
      } catch (e) {
        fail(errorMessage(e, "Could not apply that match."));
        return false;
      }
    },
    [available, fail, loadShowEpisodes, mediaId, patchMedia, showId],
  );

  const refreshSeries = useCallback(
    async (id: number): Promise<boolean> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return false;
      }
      try {
        await api.cloud.refreshSeries(id);
        await loadShowEpisodes(id, true);
        if (mediaId !== null) {
          const fresh = normalizeMedia(await api.cloud.mediaInfo(mediaId).catch(() => null));
          if (fresh) patchMedia(fresh);
        }
        if (mounted.current) setError(null);
        return true;
      } catch (e) {
        fail(errorMessage(e, "Could not refresh that series."));
        return false;
      }
    },
    [available, fail, loadShowEpisodes, mediaId, patchMedia],
  );

  const isPending = useCallback((id: number) => pendingIds.has(id), [pendingIds]);

  // --- P4: direct links ---------------------------------------------------

  /** Puts a fresh source into the list, replacing its old row in place. */
  const applyDdlSource = useCallback((next: DdlSource) => {
    if (!mounted.current) return;
    setDdlSources((current) => {
      const index = current.findIndex((source) => source.id === next.id);
      if (index === -1) return [next, ...current];
      const copy = current.slice();
      copy[index] = next;
      return copy;
    });
  }, []);

  const loadDdlSources = useCallback(async (): Promise<void> => {
    if (!available) return;
    const run = ++ddlSourcesGen.current;
    if (mounted.current) setDdlLoading(true);
    try {
      const next = normalizeDdlSources(await api.cloud.ddlSources());
      if (mounted.current && run === ddlSourcesGen.current) setDdlSources(next);
    } catch (e) {
      if (mounted.current && run === ddlSourcesGen.current) {
        fail(errorMessage(e, "Could not load direct links."));
      }
    } finally {
      if (mounted.current && run === ddlSourcesGen.current) setDdlLoading(false);
    }
  }, [available, fail]);

  const loadDdlMedia = useCallback(
    async (sourceId: string): Promise<void> => {
      if (!available || !sourceId) return;
      const gens = ddlMediaGens.current;
      const run = (gens.get(sourceId) ?? 0) + 1;
      gens.set(sourceId, run);
      try {
        const next = normalizeMediaList(await api.cloud.ddlMedia(sourceId));
        if (mounted.current && gens.get(sourceId) === run) {
          setDdlMedia((current) => ({ ...current, [sourceId]: next }));
          setDdlErrors((current) => {
            if (!(sourceId in current)) return current;
            const copy = { ...current };
            delete copy[sourceId];
            return copy;
          });
        }
      } catch (e) {
        if (mounted.current && gens.get(sourceId) === run) {
          const message = errorMessage(e, "Could not load that archive's entries.");
          fail(message);
          setDdlErrors((current) => ({ ...current, [sourceId]: message }));
        }
      }
    },
    [available, fail],
  );

  /** One DDL command at a time, so two clicks cannot race the same source. */
  const runDdl = useCallback(
    async <T,>(task: () => Promise<T>, failText: string): Promise<T | null> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return null;
      }
      if (ddlBusyRef.current) return null;
      ddlBusyRef.current = true;
      if (mounted.current) setDdlBusy(true);
      try {
        const result = await task();
        if (mounted.current) setError(null);
        return result;
      } catch (e) {
        fail(errorMessage(e, failText));
        return null;
      } finally {
        ddlBusyRef.current = false;
        if (mounted.current) setDdlBusy(false);
      }
    },
    [available, fail],
  );

  const validateDdl = useCallback(
    async (url: string): Promise<DdlValidation | null> => {
      const link = url.trim();
      if (!link) return null;
      if (!/^https:\/\//i.test(link)) {
        fail("Direct links must start with https://.");
        return null;
      }
      const next = await runDdl(
        async () => normalizeDdlValidation(await api.cloud.ddlValidate(link)),
        "Could not validate that link.",
      );
      if (next && mounted.current) setDdlValidation(next);
      return next;
    },
    [fail, runDdl],
  );

  const indexDdl = useCallback(
    async (url: string): Promise<DdlSource | null> => {
      const link = url.trim();
      if (!link) return null;
      const source = await runDdl(
        async () => normalizeDdlSource(await api.cloud.ddlIndex(link)),
        "Could not index that archive.",
      );
      if (!source) return null;
      applyDdlSource(source);
      if (mounted.current) setDdlValidation(null);
      void loadDdlMedia(source.id);
      return source;
    },
    [applyDdlSource, loadDdlMedia, runDdl],
  );

  const checkDdl = useCallback(
    async (id: string): Promise<DdlSource | null> => {
      const source = await runDdl(
        async () => normalizeDdlSource(await api.cloud.ddlCheck(id)),
        "Could not check that link.",
      );
      if (source) applyDdlSource(source);
      return source;
    },
    [applyDdlSource, runDdl],
  );

  const refreshDdl = useCallback(
    async (id: string, url: string): Promise<DdlSource | null> => {
      const link = url.trim();
      if (!link) return null;
      const source = await runDdl(
        async () => normalizeDdlSource(await api.cloud.ddlRefresh(id, link)),
        "Could not refresh that link.",
      );
      if (!source) return null;
      applyDdlSource(source);
      // The old URL's entries may be gone; read them again under the new one.
      if (mounted.current) {
        setDdlMedia((current) => {
          if (!(source.id in current)) return current;
          const copy = { ...current };
          delete copy[source.id];
          return copy;
        });
      }
      void loadDdlMedia(source.id);
      return source;
    },
    [applyDdlSource, loadDdlMedia, runDdl],
  );

  const deleteDdl = useCallback(
    async (id: string): Promise<boolean> => {
      const done = await runDdl(async () => {
        await api.cloud.ddlDelete(id);
        return true;
      }, "Could not delete that link.");
      if (!done) return false;
      if (mounted.current) {
        setDdlSources((current) => current.filter((source) => source.id !== id));
        setDdlMedia((current) => {
          if (!(id in current)) return current;
          const copy = { ...current };
          delete copy[id];
          return copy;
        });
      }
      return true;
    },
    [runDdl],
  );

  // --- P4: downloads ------------------------------------------------------

  const loadDownloads = useCallback(async (): Promise<void> => {
    if (!available) return;
    const run = ++downloadsGen.current;
    if (mounted.current) setDownloadsLoading(true);
    try {
      const next = normalizeDownloadJobs(await api.cloud.downloadsList());
      if (mounted.current && run === downloadsGen.current) {
        setDownloads(next.slice().sort(byRecentActivity));
      }
    } catch (e) {
      if (mounted.current && run === downloadsGen.current) {
        fail(errorMessage(e, "Could not load downloads."));
      }
    } finally {
      if (mounted.current && run === downloadsGen.current) setDownloadsLoading(false);
    }
  }, [available, fail]);

  /** One download command at a time; progress itself arrives on the event. */
  const runDownload = useCallback(
    async <T,>(task: () => Promise<T>, failText: string): Promise<T | null> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return null;
      }
      if (downloadBusyRef.current) return null;
      downloadBusyRef.current = true;
      if (mounted.current) setDownloadBusy(true);
      try {
        const result = await task();
        if (mounted.current) setError(null);
        return result;
      } catch (e) {
        fail(errorMessage(e, failText));
        return null;
      } finally {
        downloadBusyRef.current = false;
        if (mounted.current) setDownloadBusy(false);
      }
    },
    [available, fail],
  );

  const setDownloadDir = useCallback((dir: string) => {
    setDownloadDirState(dir);
    try {
      window.localStorage.setItem(DOWNLOAD_DIR_KEY, dir);
    } catch {
      // Persistence is a nicety; the session still uses the value.
    }
  }, []);

  const startDownload = useCallback(
    async (mediaId: number, targetDir?: string): Promise<DownloadJob | null> => {
      if (!(mediaId > 0)) return null;
      const folder = targetDir?.trim() || downloadDir.trim() || undefined;
      const started = await runDownload(
        async () => normalizeDownloadJob(await api.cloud.downloadStart(mediaId, folder)),
        "Could not start that download.",
      );
      if (!started) return null;
      if (mounted.current) {
        setDownloads((current) => [
          started,
          ...current.filter((job) => job.id !== started.id),
        ]);
      }
      return started;
    },
    [downloadDir, runDownload],
  );

  const cancelDownload = useCallback(
    async (id: string): Promise<void> => {
      const done = await runDownload(async () => {
        await api.cloud.downloadCancel(id);
        return true;
      }, "Could not cancel that download.");
      if (!done || !mounted.current) return;
      setDownloads((current) =>
        current.map((job) =>
          job.id === id
            ? { ...job, status: "cancelled", speedBytes: 0, updatedAt: Date.now() }
            : job,
        ),
      );
    },
    [runDownload],
  );

  const deleteDownload = useCallback(
    async (id: string): Promise<void> => {
      const done = await runDownload(async () => {
        await api.cloud.downloadDelete(id);
        return true;
      }, "Could not delete that download.");
      if (!done || !mounted.current) return;
      setDownloads((current) => current.filter((job) => job.id !== id));
    },
    [runDownload],
  );

  const clearDownloads = useCallback(async (): Promise<void> => {
    const done = await runDownload(async () => {
      await api.cloud.downloadClear();
      return true;
    }, "Could not clear the download history.");
    if (!done || !mounted.current) return;
    // Active transfers stay visible; only the finished history is cleared.
    setDownloads((current) => current.filter((job) => isDownloadActive(job.status)));
  }, [runDownload]);

  const openDownload = useCallback(
    async (id: string): Promise<void> => {
      await runDownload(async () => {
        await api.cloud.downloadOpen(id);
      }, "Could not open that folder.");
    },
    [runDownload],
  );

  // --- P5: SlasshyVault import --------------------------------------------

  // --- Boot, refresh and settings (P0) ------------------------------------

  const refresh = useCallback(async (): Promise<void> => {
    if (!available) {
      if (!mounted.current) return;
      applySettings(DEFAULT_CLOUD_SETTINGS);
      applyDrive(DISCONNECTED);
      setAccount(null);
      setConnecting(false);
      setLoading(false);
      resetLibraryData();
      setError(DESKTOP_ONLY);
      return;
    }
    const run = ++loadingGen.current;
    const savedAtStart = saveGen.current;
    setLoading(true);
    setError(null);
    try {
      const [settingsResult, driveResult] = await Promise.allSettled([
        api.cloud.settingsGet(),
        api.cloud.driveStatus(),
      ]);
      if (!mounted.current || run !== loadingGen.current) return;
      const problems: string[] = [];
      let status: CloudDriveStatus | null = null;
      if (settingsResult.status === "fulfilled" && saveGen.current === savedAtStart) {
        applySettings(normalizeSettings(settingsResult.value));
      } else if (settingsResult.status === "rejected") {
        problems.push(errorMessage(settingsResult.reason, "Could not load Cloud settings."));
      }
      if (driveResult.status === "fulfilled") {
        status = normalizeDrive(driveResult.value);
        applyDrive(status);
      } else {
        problems.push(errorMessage(driveResult.reason, "Could not read the Drive connection."));
      }
      if (status?.connected) {
        const accountRun = ++accountGen.current;
        try {
          const next = normalizeAccount(await api.cloud.driveAccount());
          if (!mounted.current || run !== loadingGen.current || accountRun !== accountGen.current) {
            return;
          }
          setAccount(next);
        } catch (e) {
          if (run === loadingGen.current) {
            problems.push(errorMessage(e, "Could not read the Drive account."));
          }
        }
        void loadLibraryData();
      } else {
        setAccount(null);
        resetLibraryData();
      }
      // Downloads do not need Drive auth, so they load even when it is off.
      void loadDownloads();
      if (problems.length && run === loadingGen.current) setError(problems[0]);
    } finally {
      if (mounted.current && run === loadingGen.current) setLoading(false);
    }
  }, [applyDrive, applySettings, available, loadDownloads, loadLibraryData, resetLibraryData]);

  const saveSettings = useCallback(
    (patch: CloudSettingsPatch): Promise<CloudSettings | null> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return Promise.resolve(null);
      }
      // One write at a time, and each patch merges against the newest saved
      // settings so a slow earlier write cannot put an old value back.
      const task = saveQueue.current
        .catch(() => undefined)
        .then(async () => {
          const next = normalizeSettings({ ...settingsRef.current, ...patch });
          const saved = normalizeSettings(await api.cloud.settingsSet(next));
          saveGen.current += 1;
          applySettings(saved);
          if (mounted.current) setError(null);
          return saved;
        })
        .catch((e: unknown) => {
          fail(errorMessage(e));
          return null;
        });
      saveQueue.current = task;
      return task;
    },
    [applySettings, available, fail],
  );

  useEffect(() => {
    mounted.current = true;
    void refresh();
    return () => {
      mounted.current = false;
      loadingGen.current += 1;
      accountGen.current += 1;
      flowGen.current += 1;
      folderGen.current += 1;
      libraryGen.current += 1;
      rowsGen.current += 1;
      statsGen.current += 1;
      showGen.current += 1;
      mediaGen.current += 1;
      searchGen.current += 1;
      ddlSourcesGen.current += 1;
      ddlMediaGens.current.clear();
      downloadsGen.current += 1;
      ddlBusyRef.current = false;
      downloadBusyRef.current = false;
      connectingRef.current = false;
      for (const timer of prepareTimers.current.values()) window.clearTimeout(timer);
      prepareTimers.current.clear();
    };
  }, [refresh]);

  // A prepared stream that never reached the player must not outlive this screen.
  // Once the player has it, the player stops it on close instead.
  useEffect(
    () => () => {
      playGen.current += 1;
      const handle = streamHandle.current;
      streamHandle.current = null;
      if (handle && !handle.handedOff) void api.cloud.stopStream().catch(() => undefined);
    },
    [],
  );

  useEffect(() => {
    showIdRef.current = showId;
  }, [showId]);

  useEffect(() => {
    mediaIdRef.current = mediaId;
  }, [mediaId]);

  const fetchEpisodes = useCallback(
    async (showId: number): Promise<CloudMedia[] | null> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return null;
      }
      try {
        return normalizeMediaList(await api.cloud.episodes(showId));
      } catch (e) {
        fail(errorMessage(e, "Could not load those episodes."));
        return null;
      }
    },
    [available, fail],
  );

  const deleteEpisodesFromDrive = useCallback(
    async (
      show: CloudMedia,
      episodes: CloudMedia[],
    ): Promise<{ cancelled: boolean; deleted: number; failed: string[] }> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return { cancelled: false, deleted: 0, failed: [DESKTOP_ONLY] };
      }
      // One Drive file per target: archive siblings share their archive.
      const targets = new Map<string, CloudMedia>();
      for (const episode of episodes) {
        if (episode.cloudFileId && !targets.has(episode.cloudFileId)) {
          targets.set(episode.cloudFileId, episode);
        }
      }
      if (targets.size === 0) {
        const message = "None of the selected episodes has a Drive file to delete.";
        fail(message);
        return { cancelled: false, deleted: 0, failed: [message] };
      }
      const archiveCount = [...targets.values()].filter((target) => target.parentZipId).length;
      const body =
        `Permanently delete ${targets.size} Drive file${targets.size === 1 ? "" : "s"} for "${show.title}" ` +
        `(${episodes.length} selected episode${episodes.length === 1 ? "" : "s"})? This cannot be undone.` +
        (archiveCount > 0
          ? ` ${archiveCount} of them are archives: deleting one removes the whole archive file from Drive, including episodes you did not select.`
          : "");
      const ok = await confirm({
        title: "Delete from Drive permanently?",
        body,
        confirmLabel: "Delete permanently",
        danger: true,
      });
      if (!ok) return { cancelled: true, deleted: 0, failed: [] };
      let deleted = 0;
      const failed: string[] = [];
      for (const target of targets.values()) {
        if (deletingRef.current.has(target.id)) continue;
        deletingRef.current.add(target.id);
        try {
          await api.cloud.deleteFromDrive(target.id, true);
          deleted += 1;
          if (mediaIdRef.current === target.id) closeMedia();
        } catch (e) {
          failed.push(
            `${target.episodeTitle || target.title}: ${errorMessage(e, "delete failed")}`,
          );
        } finally {
          deletingRef.current.delete(target.id);
        }
      }
      await Promise.allSettled([refreshLibrary(), loadFolders()]);
      void loadNotifications();
      if (failed.length === 0) {
        if (mounted.current) setError(null);
        notify(
          `Deleted ${deleted} Drive file${deleted === 1 ? "" : "s"} for "${show.title}"`,
          "success",
        );
        return { cancelled: false, deleted, failed: [] };
      }
      // The caller renders the per-file failures inline; the banner keeps the
      // summary for after the modal closes. (A toast would expire unseen
      // behind the modal backdrop.)
      fail(
        `Could not delete ${failed.length} file${failed.length === 1 ? "" : "s"}: ${failed.join(", ")}`,
      );
      return { cancelled: false, deleted, failed };
    },
    [available, closeMedia, confirm, fail, loadFolders, loadNotifications, notify, refreshLibrary],
  );

  /** Reloads every mounted Cloud view after the backend changed library rows. */
  const reloadRunning = useRef(false);
  const reloadQueued = useRef(false);
  const reloadLibraryViews = useCallback(async (): Promise<void> => {
    // Coalesce bursts (scan events land per batch): one run in flight, at
    // most one queued behind it.
    if (reloadRunning.current) {
      reloadQueued.current = true;
      return;
    }
    reloadRunning.current = true;
    try {
      // Stamp the signature BEFORE the jobs run: a change landing during
      // them must surface again on the next tick, not be absorbed here.
      let stamp: string | null = null;
      try {
        const [statsRaw, recentRaw] = await Promise.all([
          api.cloud.stats(),
          api.cloud.recentlyAdded(ROW_LIMIT),
        ]);
        stamp = librarySignature(statsRaw, recentRaw);
      } catch {
        // Advisory: the next tick reconciles.
      }
      const jobs: Promise<unknown>[] = [refreshLibrary(), loadFolders()];
      if (showIdRef.current !== null) {
        jobs.push(loadShowEpisodes(showIdRef.current, false));
      }
      if (mediaIdRef.current !== null) {
        jobs.push(loadMedia(mediaIdRef.current));
      }
      const results = await Promise.allSettled(jobs);
      // Stamp only a reload whose reads all landed. The loaders swallow
      // errors into fail(), so success is their boolean, not settlement:
      // stamping a failed reload absorbs the change and the poll never
      // retries it. Unstamped, the next tick sees the same signature
      // mismatch and reloads again.
      const landed = results.every(
        (result) => result.status === "fulfilled" && result.value === true,
      );
      if (landed && stamp !== null) librarySigRef.current = stamp;
    } finally {
      reloadRunning.current = false;
      if (reloadQueued.current) {
        reloadQueued.current = false;
        void reloadLibraryViews();
      }
    }
  }, [loadFolders, loadMedia, loadShowEpisodes, refreshLibrary]);

  const deleteFromDrive = useCallback(
    async (media: CloudMedia): Promise<boolean> => {
      if (!available) {
        fail(DESKTOP_ONLY);
        return false;
      }
      // A show row spans many files; episodes are deleted one by one.
      if (media.mediaType === "tvshow") {
        fail("Delete individual episodes from the series page.");
        return false;
      }
      if (!media.cloudFileId) {
        fail("This title has no Drive file to delete.");
        return false;
      }
      if (deletingRef.current.has(media.id)) return false;
      const body = media.parentZipId
        ? `"${media.title}" comes from an archive. Deleting it permanently deletes the entire archive file from Google Drive, including every episode indexed from that archive. This cannot be undone.`
        : `"${media.title}" will be permanently deleted from Google Drive and removed from Cloud. This cannot be undone.`;
      const ok = await confirm({
        title: "Delete from Drive permanently?",
        body,
        confirmLabel: "Delete permanently",
        danger: true,
      });
      if (!ok) return false;
      deletingRef.current.add(media.id);
      try {
        const report = await api.cloud.deleteFromDrive(media.id, true);
        deletingRef.current.delete(media.id);
        if (mounted.current) setError(null);
        if (mediaIdRef.current === media.id) closeMedia();
        await reloadLibraryViews();
        void loadNotifications();
        notify(
          report.alreadyGone
            ? `"${report.driveFileName}" was already gone from Drive; removed from Cloud`
            : `Deleted ${report.driveFileName} from Google Drive`,
          "success",
        );
        return true;
      } catch (e) {
        deletingRef.current.delete(media.id);
        fail(errorMessage(e, "Could not delete that file from Drive."));
        notify("Could not delete from Drive", "error");
        return false;
      }
    },
    [available, closeMedia, confirm, fail, loadNotifications, notify, reloadLibraryViews],
  );

  // Phase-1 rows landing mid-scan (SlasshyVault's library-updated): refresh
  // in place right away instead of waiting for enrichment to finish.
  useEffect(() => {
    if (!available) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen("cloud:library", () => {
      if (driveRef.current.connected) void reloadLibraryViews();
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {
        // No event bridge: the scan-finish refresh still covers this.
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [available, reloadLibraryViews]);

  // Hot-reload reconciliation. Events are the fast path, but a missed or
  // mistimed event used to leave the mounted Cloud views stale until the
  // user navigated away and back. While Cloud is mounted, cheap local reads
  // (stats + the Recently Added ids) run every 2s; any signature change -
  // background indexing landing is the usual cause - reloads every view in
  // place. Also checked on window focus / becoming visible again.
  useEffect(() => {
    if (!available) return;
    let ticking = false;
    const tick = async (): Promise<void> => {
      if (ticking || !mounted.current || document.hidden || !driveRef.current.connected) return;
      ticking = true;
      try {
        const [statsRaw, recentRaw] = await Promise.all([
          api.cloud.stats(),
          api.cloud.recentlyAdded(ROW_LIMIT),
        ]);
        if (!mounted.current) return;
        const sig = librarySignature(statsRaw, recentRaw);
        if (librarySigRef.current === sig) return;
        // Baseline only: the initial load covers this signature. Later
        // changes are stamped by reloadLibraryViews once its reads land,
        // so a failed reload stays un-stamped and the next tick retries.
        if (librarySigRef.current === null) {
          librarySigRef.current = sig;
          return;
        }
        void reloadLibraryViews();
        void loadNotifications();
      } catch {
        // Advisory: the next tick (or scan event) covers this.
      } finally {
        ticking = false;
      }
    };
    const onVisible = () => {
      if (document.visibilityState === "visible") void tick();
    };
    const interval = window.setInterval(() => void tick(), 2_000);
    window.addEventListener("focus", tick);
    document.addEventListener("visibilitychange", onVisible);
    void tick();
    return () => {
      window.clearInterval(interval);
      window.removeEventListener("focus", tick);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [available, loadNotifications, reloadLibraryViews]);

  // Live scan progress. The event bridge only exists in the desktop app, and
  // the listener is disposed on unmount or a re-subscribe.
  useEffect(() => {
    if (!available) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<unknown>("cloud:scan", (event) => {
      const next = normalizeScanStatus(event.payload);
      const wasRunning = scanRunningRef.current;
      applyScanStatus(next);
      if (wasRunning && !next.running && driveRef.current.connected) {
        // A finished scan changed rows and the folders' last-scanned stamps.
        // Background polls refresh silently in place (SlasshyVault's
        // library-updated): no toast, the native notification already fired.
        // Idle polls that touched nothing skip the reload entirely.
        const changed =
          next.indexed > 0 || next.failed > 0 || next.scanned > 0 || next.skipped > 0;
        if (!next.background || changed) {
          void reloadLibraryViews();
          void loadNotifications();
        }
        if (!next.background && next.indexed > 0) {
          notify(
            `Indexed ${next.indexed.toLocaleString()} new item${next.indexed === 1 ? "" : "s"} from Google Drive`,
            "success",
          );
        } else if (!next.background && next.failed > 0) {
          notify(`${next.failed.toLocaleString()} Drive items couldn't be indexed`, "error");
        }
      }
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {
        // No event bridge: the status command still reports the scan.
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [applyScanStatus, available, loadNotifications, notify, reloadLibraryViews]);

  // Live archive preparation. Same guard and dispose pattern as the scan feed.
  useEffect(() => {
    if (!available) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<unknown>("cloud:prepare", (event) => {
      const next = normalizePrepare(event.payload);
      if (next) applyPrepare(next);
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {
        // No event bridge: playback still works, just without the meter.
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [applyPrepare, available]);

  // Coalesced download progress. Same isTauri guard and dispose pattern.
  useEffect(() => {
    if (!available) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<unknown>("cloud:download", (event) => {
      const patch = normalizeDownloadEvent(event.payload);
      if (!patch || !mounted.current) return;
      setDownloads((current) => {
        let found = false;
        const next = current.map((job) => {
          if (job.id !== patch.id) return job;
          found = true;
          return {
            ...job,
            status: patch.status,
            receivedBytes: patch.received > 0 ? patch.received : job.receivedBytes,
            totalBytes: patch.total > 0 ? patch.total : job.totalBytes,
            speedBytes: isDownloadActive(patch.status) ? patch.speed : 0,
            // Progress patches must not re-sort the list under the pointer;
            // only a status change earns a fresh timestamp.
            updatedAt: patch.status !== job.status ? Date.now() : job.updatedAt,
          };
        });
        return found ? next : current;
      });
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {
        // No event bridge: the list command still reports the job state.
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [available]);

  // Direct links are Drive-independent, but they load with the Drive boot when
  // one is connected; their view also loads them on mount.
  useEffect(() => {
    if (!available || !drive.connected) return;
    void loadDdlSources();
  }, [available, drive.connected, loadDdlSources]);

  const unreadNotifications = notifications.reduce(
    (count, note) => (note.isRead ? count : count + 1),
    0,
  );

  const value = useMemo<CloudStore>(
    () => ({
      available,
      settings,
      drive,
      account,
      loading,
      connecting,
      error,
      connect,
      finishConnect,
      cancelConnect,
      disconnect,
      refreshAccount,
      saveSettings,
      refresh,
      folders,
      foldersLoaded,
      notifications,
      unreadNotifications,
      loadNotifications,
      markNotificationsRead,
      driveFolders,
      driveFoldersLoading,
      loadDriveFolders,
      scanWholeDrive,
      library,
      stats,
      scanStatus,
      // Background polls never count as busy: no spinner, no disabled Scan.
      scanBusy: (scanStatus.running && !scanStatus.background) || scanPending,
      recentlyAdded,
      continueWatching,
      searchResults,
      searching,
      libraryLoading,
      showId,
      selectedShow,
      showEpisodes,
      showLoading,
      mediaId,
      selectedMedia,
      mediaLoading,
      pendingIds,
      isPending,
      addFolder,
      removeFolder,
      scanFolder,
      scanAll,
      checkChanges,
      cancelScan,
      refreshLibrary,
      loadFolders,
      loadShow,
      closeShow,
      loadMedia,
      closeMedia,
      searchLibrary,
      fixMatch,
      refreshSeries,
      updateProgress,
      clearProgress,
      markComplete,
      deleteFromDrive,
      fetchEpisodes,
      deleteEpisodesFromDrive,
      playingId,
      prepare,
      resumeChoice,
      playMedia,
      resumePlay,
      cancelResume,
      cancelPrepare,
      cacheInfo,
      loadCacheInfo,
      clearCache,
      cleanupCache,
      ddlSources,
      ddlMedia,
      ddlErrors,
      ddlLoading,
      ddlBusy,
      ddlValidation,
      loadDdlSources,
      loadDdlMedia,
      validateDdl,
      indexDdl,
      checkDdl,
      refreshDdl,
      deleteDdl,
      downloads,
      downloadsLoading,
      downloadBusy,
      downloadDir,
      setDownloadDir,
      loadDownloads,
      startDownload,
      cancelDownload,
      deleteDownload,
      clearDownloads,
      openDownload,
    }),
    [
      available,
      settings,
      drive,
      account,
      loading,
      connecting,
      error,
      connect,
      finishConnect,
      cancelConnect,
      disconnect,
      refreshAccount,
      saveSettings,
      refresh,
      folders,
      foldersLoaded,
      notifications,
      unreadNotifications,
      loadNotifications,
      markNotificationsRead,
      driveFolders,
      driveFoldersLoading,
      loadDriveFolders,
      scanWholeDrive,
      library,
      stats,
      scanStatus,
      scanPending,
      recentlyAdded,
      continueWatching,
      searchResults,
      searching,
      libraryLoading,
      showId,
      selectedShow,
      showEpisodes,
      showLoading,
      mediaId,
      selectedMedia,
      mediaLoading,
      pendingIds,
      isPending,
      addFolder,
      removeFolder,
      scanFolder,
      scanAll,
      checkChanges,
      cancelScan,
      refreshLibrary,
      loadFolders,
      loadShow,
      closeShow,
      loadMedia,
      closeMedia,
      searchLibrary,
      fixMatch,
      refreshSeries,
      updateProgress,
      clearProgress,
      markComplete,
      deleteFromDrive,
      fetchEpisodes,
      deleteEpisodesFromDrive,
      playingId,
      prepare,
      resumeChoice,
      playMedia,
      resumePlay,
      cancelResume,
      cancelPrepare,
      cacheInfo,
      loadCacheInfo,
      clearCache,
      cleanupCache,
      ddlSources,
      ddlMedia,
      ddlErrors,
      ddlLoading,
      ddlBusy,
      ddlValidation,
      loadDdlSources,
      loadDdlMedia,
      validateDdl,
      indexDdl,
      checkDdl,
      refreshDdl,
      deleteDdl,
      downloads,
      downloadsLoading,
      downloadBusy,
      downloadDir,
      setDownloadDir,
      loadDownloads,
      startDownload,
      cancelDownload,
      deleteDownload,
      clearDownloads,
      openDownload,
    ],
  );

  return <CloudContext.Provider value={value}>{children}</CloudContext.Provider>;
}
