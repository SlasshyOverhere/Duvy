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
