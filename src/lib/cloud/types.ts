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
  /** Google OAuth desktop client id, supplied by the user in Cloud settings. */
  driveClientId: string;
  /** Seconds between Drive change polls. */
  scanIntervalSeconds: number;
  /** Where prepared archive entries are cached; empty uses the app data dir. */
  archiveCacheDir: string;
  archiveCacheMaxGb: number;
  archiveCacheExpiryDays: number;
  /** Ask before resuming an unfinished title. */
  resumePrompt: boolean;
  preferredAudioLanguage: string;
  preferredSubtitleLanguage: string;
  /** Optional own TMDB key; empty uses Duvy's built-in catalog. */
  tmdbApiKey: string;
}

/** The backend's defaults, also used when a payload is missing a field. */
export const DEFAULT_CLOUD_SETTINGS: CloudSettings = {
  driveClientId: "",
  scanIntervalSeconds: 60,
  archiveCacheDir: "",
  archiveCacheMaxGb: 20,
  archiveCacheExpiryDays: 7,
  resumePrompt: true,
  preferredAudioLanguage: "",
  preferredSubtitleLanguage: "",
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
  message: string;
  scanned: number;
  indexed: number;
  skipped: number;
  failed: number;
}

export const IDLE_SCAN_STATUS: CloudScanStatus = {
  running: false,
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
