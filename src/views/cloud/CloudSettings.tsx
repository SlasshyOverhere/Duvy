import { useEffect, useMemo, useState, type ReactNode } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Badge, Button, Icon, Toggle } from "../../components/ui";
import { useCloud } from "../../lib/cloud/store";
import type {
  CloudFolder,
  CloudSettings as CloudSettingsData,
  CloudSettingsPatch,
} from "../../lib/cloud/types";
import { WHOLE_DRIVE_FOLDER_ID } from "../../lib/cloud/types";
import { useApp } from "../../lib/store";

interface Draft {
  scanIntervalSeconds: string;
  archiveCacheDir: string;
  archiveCacheMaxGb: string;
  archiveCacheExpiryDays: string;
  resumePrompt: boolean;
  preferredAudioLanguage: string;
  preferredSubtitleLanguage: string;
  tmdbApiKey: string;
}

function formatBytes(bytes: number): string {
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

function toDraft(settings: CloudSettingsData): Draft {
  return {
    scanIntervalSeconds: String(settings.scanIntervalSeconds),
    archiveCacheDir: settings.archiveCacheDir,
    archiveCacheMaxGb: String(settings.archiveCacheMaxGb),
    archiveCacheExpiryDays: String(settings.archiveCacheExpiryDays),
    resumePrompt: settings.resumePrompt,
    preferredAudioLanguage: settings.preferredAudioLanguage,
    preferredSubtitleLanguage: settings.preferredSubtitleLanguage,
    tmdbApiKey: settings.tmdbApiKey,
  };
}

/** Blank keeps the saved value; junk becomes NaN so the form stays dirty and save explains it. */
function toNumber(value: string, fallback: number): number {
  const trimmed = value.trim();
  if (!trimmed) return fallback;
  return Number(trimmed);
}

function toPatch(settings: CloudSettingsData, draft: Draft): CloudSettingsPatch {
  const patch: CloudSettingsPatch = {};
  const scan = toNumber(draft.scanIntervalSeconds, settings.scanIntervalSeconds);
  if (scan !== settings.scanIntervalSeconds) patch.scanIntervalSeconds = scan;
  const cacheDir = draft.archiveCacheDir.trim();
  if (cacheDir !== settings.archiveCacheDir) patch.archiveCacheDir = cacheDir;
  const maxGb = toNumber(draft.archiveCacheMaxGb, settings.archiveCacheMaxGb);
  if (maxGb !== settings.archiveCacheMaxGb) patch.archiveCacheMaxGb = maxGb;
  const expiry = toNumber(draft.archiveCacheExpiryDays, settings.archiveCacheExpiryDays);
  if (expiry !== settings.archiveCacheExpiryDays) patch.archiveCacheExpiryDays = expiry;
  if (draft.resumePrompt !== settings.resumePrompt) patch.resumePrompt = draft.resumePrompt;
  const audio = draft.preferredAudioLanguage.trim();
  if (audio !== settings.preferredAudioLanguage) patch.preferredAudioLanguage = audio;
  const subs = draft.preferredSubtitleLanguage.trim();
  if (subs !== settings.preferredSubtitleLanguage) patch.preferredSubtitleLanguage = subs;
  const tmdb = draft.tmdbApiKey.trim();
  if (tmdb !== settings.tmdbApiKey) patch.tmdbApiKey = tmdb;
  return patch;
}

function Group({
  title,
  hint,
  children,
}: {
  title: string;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <section className="cloud-group">
      <h2>{title}</h2>
      {hint ? <p className="cloud-hint">{hint}</p> : null}
      {children}
    </section>
  );
}

function Row({
  title,
  hint,
  control,
}: {
  title: string;
  hint?: string;
  control?: ReactNode;
}) {
  return (
    <div className="cloud-row">
      <div className="cloud-row-copy">
        <h3>{title}</h3>
        {hint ? <p>{hint}</p> : null}
      </div>
      {control ? <div className="cloud-row-control">{control}</div> : null}
    </div>
  );
}

export function CloudSettings() {
  const cloud = useCloud();
  const { notify, confirm } = useApp();
  const saved = cloud.settings;
  const [draft, setDraft] = useState<Draft>(() => toDraft(saved));
  const [saving, setSaving] = useState(false);
  const [folderUrl, setFolderUrl] = useState("");
  const [browseOpen, setBrowseOpen] = useState(false);
  const [folderQuery, setFolderQuery] = useState("");
  const [addingFolder, setAddingFolder] = useState(false);
  const [removingFolder, setRemovingFolder] = useState<number | null>(null);
  const [cacheBusy, setCacheBusy] = useState(false);

  const loadCacheInfo = cloud.loadCacheInfo;

  useEffect(() => {
    void loadCacheInfo();
  }, [loadCacheInfo]);

  const patch = useMemo(() => toPatch(saved, draft), [saved, draft]);
  const dirty = Object.keys(patch).length > 0;

  function setField<K extends keyof Draft>(key: K, value: Draft[K]) {
    setDraft((current) => ({ ...current, [key]: value }));
  }

  const problem = (): string | null => {
    const scan = Number(draft.scanIntervalSeconds);
    if (!Number.isFinite(scan) || scan < 5) return "Scan interval must be at least 5 seconds.";
    const maxGb = Number(draft.archiveCacheMaxGb);
    if (!Number.isFinite(maxGb) || maxGb < 0) return "Archive cache size cannot be negative.";
    const expiry = Number(draft.archiveCacheExpiryDays);
    if (!Number.isFinite(expiry) || expiry < 0) return "Cache expiry cannot be negative.";
    return null;
  };

  const save = async () => {
    if (!dirty || saving) return;
    const invalid = problem();
    if (invalid) {
      notify(invalid, "error");
      return;
    }
    setSaving(true);
    const result = await cloud.saveSettings(patch);
    setSaving(false);
    if (result) {
      setDraft(toDraft(result));
      notify("Cloud settings saved", "success");
    } else {
      notify("Could not save Cloud settings.", "error");
    }
  };

  const startConnect = async () => {
    if (cloud.connecting || !cloud.available) return;
    await cloud.connect();
  };

  const disconnect = async () => {
    const ok = await confirm({
      title: "Disconnect Google Drive?",
      body: "Cloud stops scanning and streaming your Drive until you connect again. Indexed media stays on this machine.",
      confirmLabel: "Disconnect",
      danger: true,
    });
    if (!ok) return;
    await cloud.disconnect();
  };

  const chooseFolder = async () => {
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        title: "Choose the archive cache folder",
      });
      if (typeof picked === "string") setField("archiveCacheDir", picked);
    } catch {
      notify("Could not open the folder picker.", "error");
    }
  };

  const addFolder = async () => {
    const url = folderUrl.trim();
    if (!url || addingFolder) return;
    setAddingFolder(true);
    const ok = await cloud.addFolder(url);
    setAddingFolder(false);
    if (ok) {
      setFolderUrl("");
      notify("Drive folder added", "success");
    } else {
      notify("Could not add that folder", "error");
    }
  };

  const addFolderById = async (folderId: string) => {
    if (addingFolder) return;
    setAddingFolder(true);
    const ok = await cloud.addFolder(folderId);
    setAddingFolder(false);
    notify(
      ok ? "Drive folder added" : "Could not add that folder",
      ok ? "success" : "error",
    );
  };

  const toggleBrowse = () => {
    const next = !browseOpen;
    setBrowseOpen(next);
    if (next) void cloud.loadDriveFolders();
  };

  const removeFolder = async (folder: CloudFolder) => {
    if (removingFolder !== null) return;
    const ok = await confirm({
      title: `Stop tracking ${folder.folderName}?`,
      body: "Cloud stops indexing this folder. Media already indexed stays in the library until it is removed.",
      confirmLabel: "Remove folder",
      danger: true,
    });
    if (!ok) return;
    setRemovingFolder(folder.id);
    const removed = await cloud.removeFolder(folder.id);
    setRemovingFolder(null);
    notify(
      removed ? "Folder removed" : "Could not remove that folder",
      removed ? "success" : "error",
    );
  };

  const refreshCache = async () => {
    if (cacheBusy) return;
    setCacheBusy(true);
    await cloud.loadCacheInfo();
    setCacheBusy(false);
  };

  const cleanupCache = async () => {
    if (cacheBusy) return;
    setCacheBusy(true);
    const next = await cloud.cleanupCache();
    setCacheBusy(false);
    notify(
      next ? "Expired cache entries removed" : "Could not clean up the cache",
      next ? "success" : "error",
    );
  };

  const clearCache = async () => {
    if (cacheBusy) return;
    const ok = await confirm({
      title: "Clear the archive cache?",
      body: "Every extracted archive entry is deleted. Titles that need one are prepared again on their next play; nothing in your library is removed.",
      confirmLabel: "Clear cache",
      danger: true,
    });
    if (!ok) return;
    setCacheBusy(true);
    const next = await cloud.clearCache();
    setCacheBusy(false);
    notify(next ? "Archive cache cleared" : "Could not clear the cache", next ? "success" : "error");
  };

  const cache = cloud.cacheInfo;
  const used = cloud.account?.storageUsed ?? 0;
  const total = cloud.account?.storageTotal ?? 0;
  const percent = total > 0 ? Math.min(100, Math.round((used / total) * 100)) : null;

  const wholeDrive = cloud.folders.find((folder) => folder.folderId === WHOLE_DRIVE_FOLDER_ID);
  const listedFolders = cloud.folders.filter(
    (folder) => folder.folderId !== WHOLE_DRIVE_FOLDER_ID,
  );
  const trackedFolderIds = new Set(cloud.folders.map((folder) => folder.folderId));
  const folderQueryText = folderQuery.trim().toLowerCase();
  const visibleDriveFolders = (
    folderQueryText
      ? cloud.driveFolders.filter((folder) =>
          folder.name.toLowerCase().includes(folderQueryText),
        )
      : cloud.driveFolders
  ).slice(0, 200);

  return (
    <div className="cloud-settings">
      {cloud.error ? (
        <div className="cloud-notice is-error" role="alert">
          <Icon name="alert" size={15} />
          <span>{cloud.error}</span>
          <Button variant="text" onClick={() => void cloud.refresh()}>
            Try again
          </Button>
        </div>
      ) : null}

      <Group
        title="Google Drive"
        hint="Cloud reads Drive through an installed-app OAuth flow. The token is stored in the OS keyring, never in the database or this page."
      >
        {cloud.drive.connected ? (
          <div className="cloud-drive">
            <div className="cloud-drive-id">
              <Icon name="cloud" size={20} className="cloud-drive-icon" />
              <div className="cloud-drive-copy">
                <h3>Google Drive</h3>
                <p>{cloud.account?.email ?? cloud.drive.email ?? "Connected account"}</p>
              </div>
              <Badge tone="good">Connected</Badge>
            </div>

            {percent !== null ? (
              <div className="cloud-storage">
                <div className="cloud-storage-line">
                  <span>
                    {formatBytes(used)} of {formatBytes(total)} used
                  </span>
                  <span>{percent}%</span>
                </div>
                <div
                  className="cloud-meter"
                  role="progressbar"
                  aria-label="Google Drive storage used"
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={percent}
                >
                  <span style={{ width: `${percent}%` }} />
                </div>
              </div>
            ) : null}

            <div className="cloud-account-actions">
              <Button
                icon="refresh"
                onClick={() => void cloud.refreshAccount()}
                disabled={cloud.loading}
              >
                {cloud.loading ? "Refreshing…" : "Refresh account"}
              </Button>
              <Button variant="danger" onClick={() => void disconnect()}>
                Disconnect
              </Button>
            </div>
          </div>
        ) : cloud.connecting ? (
          <div className="cloud-connect-wait" role="status" aria-live="polite">
            <span className="spinner" aria-hidden="true" />
            <span>Waiting for Google sign-in in your browser. This card updates when it returns.</span>
            <div className="cloud-connect-actions">
              <Button variant="text" onClick={() => void cloud.cancelConnect()}>
                Cancel sign-in
              </Button>
            </div>
          </div>
        ) : (
          <>
            <div className="cloud-account-actions">
              <Button
                variant="primary"
                icon="cloud"
                onClick={() => void startConnect()}
                disabled={!cloud.available}
              >
                Connect Google Drive
              </Button>
            </div>
          </>
        )}
      </Group>

      <Group
        title="Notifications"
        hint="Background events from the Drive poll: new media indexed and anything that failed. Native notifications also appear while Duvy is in the background."
      >
        {cloud.notifications.length === 0 ? (
          <p className="cloud-hint">
            Nothing yet. When background indexing finds new media, it shows up here.
          </p>
        ) : (
          <>
            <div className="cloud-notif-head">
              <p className="cloud-hint">
                {cloud.unreadNotifications > 0
                  ? `${cloud.unreadNotifications} unread`
                  : "All caught up"}
              </p>
              {cloud.unreadNotifications > 0 ? (
                <Button variant="text" onClick={() => void cloud.markNotificationsRead()}>
                  Mark all read
                </Button>
              ) : null}
            </div>
            <ul className="cloud-notif-list">
              {cloud.notifications.slice(0, 20).map((note) => (
                <li key={note.id} className={`cloud-notif${note.isRead ? "" : " is-unread"}`}>
                  <Icon
                    name={note.kind === "scan_failed" ? "alert" : "check"}
                    size={15}
                    className={`cloud-notif-icon${note.kind === "scan_failed" ? " is-failed" : ""}`}
                  />
                  <div className="cloud-notif-copy">
                    <p className="cloud-notif-title">{note.title}</p>
                    <p className="cloud-notif-body">{note.body}</p>
                    <p className="cloud-notif-time">
                      {new Date(note.createdAt).toLocaleString(undefined, {
                        month: "short",
                        day: "numeric",
                        hour: "numeric",
                        minute: "2-digit",
                      })}
                    </p>
                  </div>
                  {!note.isRead ? <span className="cloud-notif-dot" aria-label="Unread" /> : null}
                </li>
              ))}
            </ul>
          </>
        )}
      </Group>

      <Group
        title="Drive folders"
        hint="By default Cloud scans your whole Drive. Track specific folders below instead, or as well. Folder changes apply immediately, separate from the saved settings below."
      >
        {!cloud.drive.connected ? (
          <p className="cloud-hint">Connect Google Drive above to track folders.</p>
        ) : (
          <>
            <div className="cloud-folder cloud-whole-drive">
              <div className="cloud-folder-copy">
                <h3>Whole Drive</h3>
                <p className="cloud-folder-id">
                  {wholeDrive
                    ? `Scanning everything in My Drive${
                        wholeDrive.lastScanned
                          ? ` · last scanned ${new Date(wholeDrive.lastScanned).toLocaleDateString()}`
                          : ""
                      }`
                    : "Not tracked. Cloud scans your whole Drive by default once connected."}
                </p>
              </div>
              <div className="cloud-folder-actions" role="group" aria-label="Whole Drive actions">
                {wholeDrive ? (
                  <>
                    <Button onClick={() => void cloud.scanFolder(wholeDrive.id)} disabled={cloud.scanBusy}>
                      Scan
                    </Button>
                    <Button
                      variant="danger"
                      onClick={() => void removeFolder(wholeDrive)}
                      disabled={removingFolder === wholeDrive.id}
                    >
                      {removingFolder === wholeDrive.id ? "Removing…" : "Remove"}
                    </Button>
                  </>
                ) : (
                  <Button
                    variant="primary"
                    icon="cloud"
                    onClick={() => void cloud.scanWholeDrive()}
                    disabled={cloud.scanBusy}
                  >
                    Scan whole Drive
                  </Button>
                )}
              </div>
            </div>

            <div className="cloud-drive-browse">
              <Button icon="cloud" onClick={toggleBrowse} aria-expanded={browseOpen}>
                {browseOpen ? "Hide Drive folders" : "Browse Drive folders"}
              </Button>
              {browseOpen ? (
                <>
                  <label className="field">
                    <span>Search folders</span>
                    <input
                      value={folderQuery}
                      onChange={(event) => setFolderQuery(event.target.value)}
                      placeholder="Folder name"
                      autoComplete="off"
                      spellCheck={false}
                    />
                  </label>
                  {cloud.driveFoldersLoading ? (
                    <p className="cloud-hint" role="status">Listing your Drive folders…</p>
                  ) : visibleDriveFolders.length === 0 ? (
                    <p className="cloud-hint">
                      {cloud.driveFolders.length === 0
                        ? "No folders found in Drive yet."
                        : "No folders match that search."}
                    </p>
                  ) : (
                    <ul className="cloud-drive-folder-list">
                      {visibleDriveFolders.map((folder) => {
                        const tracked = trackedFolderIds.has(folder.id);
                        return (
                          <li key={folder.id} className="cloud-drive-folder">
                            <span className="cloud-drive-folder-name">{folder.name}</span>
                            <Button
                              variant="text"
                              disabled={tracked || addingFolder}
                              onClick={() => void addFolderById(folder.id)}
                            >
                              {tracked ? "Tracked" : "Add"}
                            </Button>
                          </li>
                        );
                      })}
                    </ul>
                  )}
                </>
              ) : null}
            </div>

            <form
              className="cloud-folder-add"
              onSubmit={(event) => {
                event.preventDefault();
                void addFolder();
              }}
            >
              <label className="field">
                <span>Drive folder URL or id</span>
                <input
                  value={folderUrl}
                  onChange={(event) => setFolderUrl(event.target.value)}
                  placeholder="https://drive.google.com/drive/folders/… or the folder id"
                  autoComplete="off"
                  spellCheck={false}
                />
              </label>
              <Button
                type="submit"
                variant="primary"
                icon="plus"
                disabled={!folderUrl.trim() || addingFolder}
              >
                {addingFolder ? "Adding…" : "Add folder"}
              </Button>
            </form>

            {listedFolders.length === 0 ? (
              <p className="cloud-folder-empty">
                {wholeDrive
                  ? "Only the whole Drive is tracked. Browse or paste a folder above to also track a specific one."
                  : "No folders tracked yet. Scan the whole Drive above, browse folders, or paste one."}
              </p>
            ) : (
              <ul className="cloud-folder-list">
                {listedFolders.map((folder) => (
                  <li className="cloud-folder" key={folder.id}>
                    <div className="cloud-folder-copy">
                      <h3>{folder.folderName}</h3>
                      <p className="cloud-folder-id">
                        {folder.folderId || `Folder ${folder.id}`}
                      </p>
                      <p className="cloud-folder-flags">
                        <Icon name="refresh" size={12} />
                        <span>{folder.autoScan ? "Auto-scan on" : "Auto-scan off"}</span>
                        <span aria-hidden="true">·</span>
                        <span>
                          {folder.lastScanned
                            ? `Last scanned ${new Date(folder.lastScanned).toLocaleDateString()}`
                            : "Never scanned"}
                        </span>
                      </p>
                    </div>
                    <div
                      className="cloud-folder-actions"
                      role="group"
                      aria-label={`Folder actions for ${folder.folderName}`}
                    >
                      <Button
                        onClick={() => void cloud.scanFolder(folder.id)}
                        disabled={cloud.scanBusy}
                      >
                        Scan
                      </Button>
                      <Button
                        variant="danger"
                        onClick={() => void removeFolder(folder)}
                        disabled={removingFolder === folder.id}
                      >
                        {removingFolder === folder.id ? "Removing…" : "Remove"}
                      </Button>
                    </div>
                  </li>
                ))}
              </ul>
            )}

            <div className="cloud-scan-actions">
              <Button
                icon="refresh"
                onClick={() => void cloud.scanAll()}
                disabled={cloud.scanBusy || cloud.folders.length === 0}
              >
                Scan all folders
              </Button>
              <Button
                variant="text"
                icon="cloud"
                onClick={() => void cloud.checkChanges()}
                disabled={cloud.scanBusy || cloud.folders.length === 0}
              >
                Check Drive for changes
              </Button>
            </div>

            {cloud.scanBusy ? (
              <div className="cloud-scan" role="status" aria-live="polite">
                <span className="spinner" aria-hidden="true" />
                <div className="cloud-scan-copy">
                  <p>{cloud.scanStatus.message || "Scanning Google Drive…"}</p>
                  <p className="cloud-scan-counts">
                    {cloud.scanStatus.scanned.toLocaleString()} seen ·{" "}
                    {cloud.scanStatus.indexed.toLocaleString()} indexed ·{" "}
                    {cloud.scanStatus.skipped.toLocaleString()} skipped ·{" "}
                    {cloud.scanStatus.failed.toLocaleString()} failed
                  </p>
                </div>
                {cloud.scanStatus.running ? (
                  <Button
                    variant="text"
                    icon="stop"
                    onClick={() => void cloud.cancelScan()}
                  >
                    Cancel
                  </Button>
                ) : null}
              </div>
            ) : null}
          </>
        )}
      </Group>

      <Group
        title="Scanning"
        hint="Cloud polls Drive for changes instead of rescanning everything. A longer interval protects your Drive quota."
      >
        <Row
          title="Scan interval"
          hint="Seconds between background Drive change checks. 5 is the default, like SlasshyVault."
          control={
            <label className="field cloud-inline-field">
              <input
                type="number"
                min={5}
                step={5}
                value={draft.scanIntervalSeconds}
                onChange={(event) => setField("scanIntervalSeconds", event.target.value)}
                aria-label="Scan interval in seconds"
              />
            </label>
          }
        />
      </Group>

      <Group
        title="Archive cache"
        hint="Compressed archive entries are prepared here before playback. Stored entries stream without touching the cache."
      >
        <div className="field-row cloud-path">
          <label className="field">
            <span>Cache directory</span>
            <input
              value={draft.archiveCacheDir}
              onChange={(event) => setField("archiveCacheDir", event.target.value)}
              placeholder="App data folder"
              spellCheck={false}
            />
          </label>
          <Button onClick={() => void chooseFolder()}>Choose folder</Button>
        </div>
        <div className="field-grid cloud-cache-fields">
          <label className="field">
            <span>Maximum size (GB)</span>
            <input
              type="number"
              min={0}
              step={1}
              value={draft.archiveCacheMaxGb}
              onChange={(event) => setField("archiveCacheMaxGb", event.target.value)}
            />
          </label>
          <label className="field">
            <span>Expiry (days)</span>
            <input
              type="number"
              min={0}
              step={1}
              value={draft.archiveCacheExpiryDays}
              onChange={(event) => setField("archiveCacheExpiryDays", event.target.value)}
            />
          </label>
        </div>

        <div className="cloud-cache-status">
          <dl className="cloud-cache-stats">
            <div>
              <dt>Current size</dt>
              <dd>{cache ? formatBytes(cache.bytes) : "Unknown"}</dd>
            </div>
            <div>
              <dt>Entries</dt>
              <dd>{cache ? cache.entries : "Unknown"}</dd>
            </div>
            <div>
              <dt>Maximum size</dt>
              <dd>{cache ? formatBytes(cache.maxBytes) : "Unknown"}</dd>
            </div>
            <div className="is-wide">
              <dt>Directory</dt>
              <dd title={cache?.directory}>{cache?.directory || "Unknown"}</dd>
            </div>
          </dl>
          <div className="cloud-cache-actions">
            <Button icon="refresh" onClick={() => void refreshCache()} disabled={cacheBusy}>
              {cacheBusy ? "Working…" : "Refresh"}
            </Button>
            <Button
              icon="trash"
              onClick={() => void cleanupCache()}
              disabled={cacheBusy || !cache}
            >
              Clean up expired
            </Button>
            <Button
              variant="danger"
              icon="trash"
              onClick={() => void clearCache()}
              disabled={cacheBusy || !cache || cache.entries === 0}
            >
              Clear cache
            </Button>
          </div>
        </div>
      </Group>

      <Group
        title="Playback"
        hint="Cloud playback uses Duvy's own player. Language fields take an ISO 639-2 code such as eng or jpn."
      >
        <Row
          title="Resume prompt"
          hint="Ask before continuing an unfinished title. A title counts as finished at 93%."
          control={
            <Toggle
              checked={draft.resumePrompt}
              onChange={(value) => setField("resumePrompt", value)}
              label="Resume prompt"
            />
          }
        />
        <div className="field-grid">
          <label className="field">
            <span>Preferred audio language</span>
            <input
              value={draft.preferredAudioLanguage}
              onChange={(event) => setField("preferredAudioLanguage", event.target.value)}
              placeholder="eng"
              spellCheck={false}
            />
          </label>
          <label className="field">
            <span>Preferred subtitle language</span>
            <input
              value={draft.preferredSubtitleLanguage}
              onChange={(event) => setField("preferredSubtitleLanguage", event.target.value)}
              placeholder="eng"
              spellCheck={false}
            />
          </label>
        </div>
      </Group>

      <Group
        title="Metadata"
        hint="Cloud matches Drive files against TMDB, with Cinemeta as the fallback."
      >
        <label className="field">
          <span>TMDB API key</span>
          <input
            value={draft.tmdbApiKey}
            onChange={(event) => setField("tmdbApiKey", event.target.value)}
            placeholder="Leave blank to use the built-in catalog"
            autoComplete="off"
            spellCheck={false}
          />
        </label>
      </Group>

      <div className="cloud-savebar" role="group" aria-label="Save Cloud settings">
        <p>{dirty ? "Unsaved changes." : "All Cloud settings are saved."}</p>
        <div className="cloud-savebar-actions">
          <Button
            variant="text"
            onClick={() => setDraft(toDraft(saved))}
            disabled={!dirty || saving}
          >
            Discard
          </Button>
          <Button variant="primary" onClick={() => void save()} disabled={!dirty || saving}>
            {saving ? "Saving…" : "Save changes"}
          </Button>
        </div>
      </div>
    </div>
  );
}
