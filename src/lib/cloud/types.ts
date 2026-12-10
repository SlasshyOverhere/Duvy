/** Whether Google Drive is linked, and the account it is linked as. */
export interface CloudDriveStatus {
  connected: boolean;
  email: string | null;
}

/** Storage figures for the connected Drive account, in bytes. */
export interface CloudDriveAccount {
  email: string;
  storageUsed: number;
  storageTotal: number;
}

/** Cloud-owned settings, stored by the backend, never in Duvy's settings. */
export interface CloudSettings {
  /** Google OAuth desktop client id; built-in default, user-overridable. */
  driveClientId: string;
  /** Google OAuth client secret; masked on read, empty keeps the stored value. */
  driveClientSecret: string;
  /** Hosted sign-in broker base URL; empty means direct loopback sign-in. */
  authServerUrl: string;
  /** Where prepared archive entries are cached; empty uses the app data dir. */
  archiveCacheDir: string;
  archiveCacheMaxGb: number;
  archiveCacheExpiryDays: number;
  /** Ask before resuming an unfinished title. */
  resumePrompt: boolean;
  /** Optional own TMDB key; empty uses Duvy's built-in catalog. */
  tmdbApiKey: string;
}

/** The backend's defaults, also used when a payload is missing a field. */
export const DEFAULT_CLOUD_SETTINGS: CloudSettings = {
  driveClientId:
    "857685953420-m7r1thueekha6vhm0ff85k82n8stuv5k.apps.googleusercontent.com",
  driveClientSecret: "",
  authServerUrl: "",
  archiveCacheDir: "",
  archiveCacheMaxGb: 20,
  archiveCacheExpiryDays: 7,
  resumePrompt: true,
  tmdbApiKey: "",
};

/** A partial update; the store merges it over the current settings. */
export type CloudSettingsPatch = Partial<CloudSettings>;

/** The Cloud sidebar's destinations. */
export type CloudSection = "home" | "library" | "direct-links" | "downloads" | "settings";

/** A Drive folder Cloud indexes. `lastScanned` is epoch milliseconds, or null. */
export interface CloudFolder {
  id: number;
  folderId: string;
  folderName: string;
  autoScan: boolean;
  lastScanned?: number | null;
}

/** One background event (scan finished, failures) kept for later review. */
export interface CloudNotification {
  id: number;
  kind: string;
  title: string;
  body: string;
  isRead: boolean;
  createdAt: number;
}

/** One folder that exists in Drive, offered by the folder picker. */
export interface CloudDriveFolder {
  id: string;
  name: string;
  modifiedTime?: string | null;
}

/** The tracked-folder id for the whole of My Drive. */
export const WHOLE_DRIVE_FOLDER_ID = "root";

/** What one scan did. `folderId` is absent for a scan-all or change sync. */
export interface CloudScanReport {
  folderId?: number | null;
  scanned: number;
  indexed: number;
  skipped: number;
  failed: number;
  message: string;
}

/** Live scan state, mirrored from the `cloud:scan` event. */
export interface CloudScanStatus {
  running: boolean;
  /** A silent background poll: no scanning banner, no toast. */
  background: boolean;
  message: string;
  scanned: number;
  indexed: number;
  skipped: number;
  failed: number;
}

export const IDLE_SCAN_STATUS: CloudScanStatus = {
  running: false,
  background: false,
  message: "",
  scanned: 0,
  indexed: 0,
  skipped: 0,
  failed: 0,
};

/** The filter `cloud_library` accepts. Omitted fields mean no restriction. */
export interface CloudLibraryFilter {
  mediaType?: string;
  query?: string;
  parentId?: number;
  limit?: number;
}

export const EMPTY_LIBRARY_FILTER: CloudLibraryFilter = {};

/** SlasshyVault's media kinds: a movie, a series, or one episode of one. */
export type CloudMediaType = "movie" | "tvshow" | "tvepisode";

/**
 * One indexed Cloud entry. The backend sends TMDB/IMDb metadata already
 * resolved; art fields are full remote URLs when present.
 */
export interface CloudMedia {
  id: number;
  parentId?: number | null;
  mediaType: CloudMediaType;
  title: string;
  year?: string | null;
  overview?: string | null;
  posterPath?: string | null;
  seasonNumber?: number | null;
  episodeNumber?: number | null;
  episodeTitle?: string | null;
  stillPath?: string | null;
  durationSeconds?: number;
  resumePositionSeconds: number;
  lastWatched?: number | null;
  tmdbId?: number | null;
  imdbId?: string | null;
  isCloud: boolean;
  cloudFileId?: string | null;
  fileSizeBytes?: number | null;
  indexedAt?: number | null;
  /** Drive archive this row lives in; set only for archive entries. */
  parentZipId?: string | null;
  zipEntryPath?: string | null;
  archiveFormat?: string | null;
}

/** What the backend permanent-delete command removed. */
export interface CloudDeleteReport {
  driveFileId: string;
  driveFileName: string;
  wasArchive: boolean;
  removedRows: number;
  alreadyGone: boolean;
}

/** Stable pin key for one title: `<mediaType>:<id>`. */
export function cloudMediaKey(media: Pick<CloudMedia, "mediaType" | "id">): string {
  return `${media.mediaType}:${media.id}`;
}

/** Library totals across Drive. `bytes` is the indexed media size. */
export interface CloudStats {
  movies: number;
  shows: number;
  episodes: number;
  bytes: number;
}

export const EMPTY_CLOUD_STATS: CloudStats = {
  movies: 0,
  shows: 0,
  episodes: 0,
  bytes: 0,
};

/** Where an unfinished title left off. */
export interface CloudResume {
  position: number;
  duration: number;
  percent: number;
}

/**
 * A prepared Cloud stream. `url` is the loopback proxy, `startAt` the resume the
 * backend has saved, and `title` what the player should call it.
 */
export interface CloudStream {
  url: string;
  startAt: number;
  title: string;
}

/** One Drive copy of a title, offered in the main Duvy source picker. */
export interface CloudDriveSource {
  cloudId: number;
  label: string;
  sizeBytes?: number | null;
}

/** The stages a deflated archive entry goes through before playback. */
export type CloudPreparePhase = "downloading" | "extracting" | "ready" | "cancelled";

/** Live preparation of one archive entry, mirrored from the `cloud:prepare` event. */
export interface CloudPrepareState {
  /** The cloud_media id being prepared. */
  id: number;
  phase: CloudPreparePhase;
  received: number;
  total: number;
}

/**
 * 0-100 for the preparation meter, or null when the total is unknown.
 * `received` may exceed the total while extracting, so it is clamped.
 */
export function preparePercent(
  state: Pick<CloudPrepareState, "received" | "total">,
): number | null {
  if (!(state.total > 0)) return null;
  const received = Math.max(0, Math.min(state.received, state.total));
  return Math.min(100, Math.round((received / state.total) * 100));
}

/** The extracted-entry cache's size and limits, from `cloud_cache_info`. */
export interface CloudCacheInfo {
  directory: string;
  bytes: number;
  entries: number;
  maxBytes: number;
}

/** SlasshyVault's completion rule, kept for parity: 93% counts as watched. */
export const CLOUD_COMPLETE_PERCENT = 93;

/** 0-100, rounded; a title with no known runtime reads as 0. */
export function cloudMediaProgress(
  media: Pick<CloudMedia, "resumePositionSeconds" | "durationSeconds">,
): number {
  const duration = media.durationSeconds ?? 0;
  const position = media.resumePositionSeconds;
  if (!(duration > 0) || !(position > 0)) return 0;
  return Math.min(100, Math.round((position / duration) * 100));
}

/**
 * A title at or past the 93% mark counts as watched, like SlasshyVault. The
 * backend clears the resume position once a title is watched, so a cleared
 * position with a last-watched stamp is a finished title too.
 */
export function isCloudMediaWatched(
  media: Pick<CloudMedia, "resumePositionSeconds" | "durationSeconds" | "lastWatched">,
): boolean {
  return (
    cloudMediaProgress(media) >= CLOUD_COMPLETE_PERCENT ||
    (media.resumePositionSeconds === 0 && media.lastWatched != null)
  );
}

/** "S01E02" for an episode, empty for anything without both numbers. */
export function cloudEpisodeCode(
  media: Pick<CloudMedia, "seasonNumber" | "episodeNumber">,
): string {
  const season = media.seasonNumber;
  const episode = media.episodeNumber;
  if (season == null || episode == null) return "";
  return `S${String(season).padStart(2, "0")}E${String(episode).padStart(2, "0")}`;
}

/** "Movie", "Series" or "Episode", for a quiet meta line. */
export function cloudMediaKind(media: Pick<CloudMedia, "mediaType">): string {
  if (media.mediaType === "tvshow") return "Series";
  if (media.mediaType === "tvepisode") return "Episode";
  return "Movie";
}

/** The line a card shows under its title: year, then the kind. */
export function cloudMediaSubtitle(media: CloudMedia): string {
  const code = cloudEpisodeCode(media);
  return [media.year, code || cloudMediaKind(media)].filter(Boolean).join(" · ");
}

/** Bytes in binary units, the one formatter every Cloud screen shares. */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB", "PB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value >= 100 || unit === 0 ? Math.round(value) : value.toFixed(1)} ${units[unit]}`;
}

// --- P4: direct links ------------------------------------------------------

/** What a URL probe found: reachability, size and range support. */
export interface DdlValidation {
  url: string;
  /** HTTP status of the probe; 0 when the backend did not report one. */
  status: number;
  size: number;
  acceptsRanges: boolean;
}

export const EMPTY_DDL_VALIDATION: DdlValidation = {
  url: "",
  status: 0,
  size: 0,
  acceptsRanges: false,
};

/** One indexed direct-link archive. Entries are ordinary CloudMedia rows. */
export interface DdlSource {
  id: string;
  url: string;
  filename: string;
  fileSize: number;
  archiveFormat: string;
  entryCount: number;
  videoCount: number;
  /** Epoch milliseconds, or null when the backend sent nothing usable. */
  createdAt: number | null;
  lastVerifiedAt: number | null;
  isExpired: boolean;
}

// --- P4: downloads ---------------------------------------------------------

export type DownloadStatus =
  | "queued"
  | "preparing"
  | "downloading"
  | "completed"
  | "failed"
  | "cancelled";

/** One persistent download job, as the backend stores it. */
export interface DownloadJob {
  id: string;
  mediaId: number | null;
  title: string;
  fileName: string;
  targetPath: string;
  status: DownloadStatus;
  receivedBytes: number;
  totalBytes: number;
  /** Current transfer rate; 0 when the job is not moving. */
  speedBytes: number;
  error: string | null;
  createdAt: number | null;
  updatedAt: number | null;
}

/** The coalesced `cloud:download` event payload. */
export interface DownloadEvent {
  id: string;
  status: DownloadStatus;
  received: number;
  total: number;
  speed: number;
}

export const DOWNLOAD_STATUS_LABELS: Record<DownloadStatus, string> = {
  queued: "Queued",
  preparing: "Preparing",
  downloading: "Downloading",
  completed: "Completed",
  failed: "Failed",
  cancelled: "Cancelled",
};

export function downloadStatusLabel(status: DownloadStatus): string {
  return DOWNLOAD_STATUS_LABELS[status] ?? "Queued";
}

const ACTIVE_DOWNLOAD_STATUSES: ReadonlySet<DownloadStatus> = new Set([
  "queued",
  "preparing",
  "downloading",
]);

export function isDownloadActive(status: DownloadStatus): boolean {
  return ACTIVE_DOWNLOAD_STATUSES.has(status);
}

export function isDownloadFinished(status: DownloadStatus): boolean {
  return status === "completed" || status === "failed" || status === "cancelled";
}

/** 0-100 for a download's meter, or null when the total is unknown. */
export function downloadPercent(
  job: Pick<DownloadJob, "receivedBytes" | "totalBytes">,
): number | null {
  if (!(job.totalBytes > 0)) return null;
  const received = Math.max(0, Math.min(job.receivedBytes, job.totalBytes));
  return Math.min(100, Math.round((received / job.totalBytes) * 100));
}

/** Seconds still to go at the current speed, or null when it cannot be known. */
export function downloadEtaSeconds(
  job: Pick<DownloadJob, "receivedBytes" | "totalBytes" | "speedBytes" | "status">,
): number | null {
  if (job.status !== "downloading" || !(job.speedBytes > 0) || !(job.totalBytes > 0)) {
    return null;
  }
  const remaining = job.totalBytes - job.receivedBytes;
  if (!(remaining > 0)) return null;
  return Math.ceil(remaining / job.speedBytes);
}

/** True when a probe reached the archive and it can be read by byte ranges. */
export function ddlValidationOk(validation: DdlValidation | null): boolean {
  return Boolean(
    validation &&
      validation.acceptsRanges &&
      validation.status >= 200 &&
      validation.status < 400,
  );
}

/** The format a source card shows, e.g. "ZIP". */
export function ddlFormatLabel(source: Pick<DdlSource, "archiveFormat">): string {
  const format = source.archiveFormat.trim();
  return format ? format.toUpperCase() : "ARCHIVE";
}
