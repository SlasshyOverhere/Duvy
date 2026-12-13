import { useEffect, useMemo, useState, type ReactNode } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Badge, Button, Icon, Toggle } from "../../components/ui";
import { useCloud } from "../../lib/cloud/store";
import { api } from "../../lib/bridge";
import type {
  CloudFolder,
  LocalFolder,
  CloudSettings as CloudSettingsData,
  CloudSettingsPatch,
} from "../../lib/cloud/types";
import { WHOLE_DRIVE_FOLDER_ID } from "../../lib/cloud/types";
import { useApp } from "../../lib/store";

interface Draft {
  archiveCacheDir: string;
  archiveCacheMaxGb: string;
  archiveCacheExpiryDays: string;
  resumePrompt: boolean;
  driveClientSecret: string;
  authServerUrl: string;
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
    archiveCacheDir: settings.archiveCacheDir,
    archiveCacheMaxGb: String(settings.archiveCacheMaxGb),
    archiveCacheExpiryDays: String(settings.archiveCacheExpiryDays),
    resumePrompt: settings.resumePrompt,
    driveClientSecret: settings.driveClientSecret,
    authServerUrl: settings.authServerUrl,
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
  const cacheDir = draft.archiveCacheDir.trim();
  if (cacheDir !== settings.archiveCacheDir) patch.archiveCacheDir = cacheDir;
  const maxGb = toNumber(draft.archiveCacheMaxGb, settings.archiveCacheMaxGb);
  if (maxGb !== settings.archiveCacheMaxGb) patch.archiveCacheMaxGb = maxGb;
  const expiry = toNumber(draft.archiveCacheExpiryDays, settings.archiveCacheExpiryDays);
  if (expiry !== settings.archiveCacheExpiryDays) patch.archiveCacheExpiryDays = expiry;
  if (draft.resumePrompt !== settings.resumePrompt) patch.resumePrompt = draft.resumePrompt;
  const broker = draft.authServerUrl.trim();
  if (broker !== settings.authServerUrl) patch.authServerUrl = broker;
  // Blank or the read mask means "keep the stored secret".
  if (draft.driveClientSecret && draft.driveClientSecret !== settings.driveClientSecret) {
    patch.driveClientSecret = draft.driveClientSecret;
  }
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
  const [localFolders, setLocalFolders] = useState<LocalFolder[]>([]);
  const [removingLocal, setRemovingLocal] = useState<number | null>(null);
  const [cacheBusy, setCacheBusy] = useState(false);

  const loadCacheInfo = cloud.loadCacheInfo;

  useEffect(() => {
    void loadCacheInfo();
  }, [loadCacheInfo]);

  const loadLocalFolders = async () => {
    try {
      setLocalFolders(await api.cloud.localFolders());
    } catch {
      // Advisory: the list reloads on the next visit; scans surface errors.
    }
  };

  useEffect(() => {
    void loadLocalFolders();
    // Only on mount: later changes come from the actions below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const patch = useMemo(() => toPatch(saved, draft), [saved, draft]);
  const dirty = Object.keys(patch).length > 0;

  // Boot loads settings behind this panel: adopt them until the viewer has
  // actually edited something, instead of showing (and saving) defaults.
  useEffect(() => {
    if (!dirty) setDraft(toDraft(saved));
    // Only a new saved snapshot resyncs; edits must not retrigger this.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [saved]);

  function setField<K extends keyof Draft>(key: K, value: Draft[K]) {
    setDraft((current) => ({ ...current, [key]: value }));
  }

  const problem = (): string | null => {
    const maxGb = Number(draft.archiveCacheMaxGb);
    if (!Number.isInteger(maxGb) || maxGb < 1)
      return "Archive cache size must be a whole number of GB (at least 1).";
    const expiry = Number(draft.archiveCacheExpiryDays);
    if (!Number.isInteger(expiry) || expiry < 1)
      return "Cache expiry must be a whole number of days (at least 1).";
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

  const addLocalFolder = async () => {
    let picked: unknown;
    try {
      picked = await open({
        directory: true,
        multiple: false,
        title: "Choose a local folder to index",
      });
    } catch {
      notify("Could not open the folder picker.", "error");
      return;
    }
    if (typeof picked !== "string") return;
    try {
      const folder = await api.cloud.addLocalFolder(picked);
      setLocalFolders((current) => [
        ...current.filter((entry) => entry.id !== folder.id),
        folder,
      ]);
      notify("Local folder added. Scan it to index its videos.", "success");
    } catch (e) {
      notify(e instanceof Error ? e.message : "Could not add that folder", "error");
    }
  };

  const removeLocalFolder = async (folder: LocalFolder) => {
    if (removingLocal !== null) return;
    const ok = await confirm({
      title: `Stop tracking ${folder.name}?`,
      body: "Cloud stops indexing this folder. Media already indexed stays in the library until it is removed.",
      confirmLabel: "Remove folder",
      danger: true,
    });
    if (!ok) return;
    setRemovingLocal(folder.id);
    try {
      setLocalFolders(await api.cloud.removeLocalFolder(folder.id));
      notify("Folder removed", "success");
    } catch {
      notify("Could not remove that folder", "error");
    }
    setRemovingLocal(null);
  };

  const scanLocalFolder = async (folder: LocalFolder) => {
    try {
      await api.cloud.scanLocalFolder(folder.id);
      await loadLocalFolders();
    } catch (e) {
      notify(e instanceof Error ? e.message : "Could not scan that folder", "error");
    }
  };

  const scanAllLocal = async () => {
    try {
      await api.cloud.scanLocalAll();
      await loadLocalFolders();
    } catch (e) {
      notify(e instanceof Error ? e.message : "Could not scan local folders", "error");
    }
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
          </>
        )}
      </Group>

      <Group
        title="Local folders"
        hint="Videos and ZIP, RAR, TAR and 7z archives on this computer, indexed exactly like Drive content. A 100 GB season ZIP indexes from its tail alone, stored episodes stream in place, and matched titles appear in the main app's source picker."
      >
        <div className="cloud-scan-actions">
          <Button icon="plus" onClick={() => void addLocalFolder()}>
            Choose folder
          </Button>
          <Button
            icon="refresh"
            onClick={() => void scanAllLocal()}
            disabled={cloud.scanBusy || localFolders.length === 0}
          >
            Scan all local folders
          </Button>
        </div>

        {localFolders.length === 0 ? (
          <p className="cloud-folder-empty">
            No local folders tracked yet. Choose one above: a downloads folder holding
            season ZIPs works as it is.
          </p>
        ) : (
          <ul className="cloud-folder-list">
            {localFolders.map((folder) => (
              <li className="cloud-folder" key={folder.id}>
                <div className="cloud-folder-copy">
                  <h3>{folder.name}</h3>
                  <p className="cloud-folder-id">{folder.path}</p>
                  <p className="cloud-folder-flags">
                    <Icon name="refresh" size={12} />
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
                  aria-label={`Local folder actions for ${folder.name}`}
                >
                  <Button
                    onClick={() => void scanLocalFolder(folder)}
                    disabled={cloud.scanBusy}
                  >
                    Scan
                  </Button>
                  <Button
                    variant="danger"
                    onClick={() => void removeLocalFolder(folder)}
                    disabled={removingLocal === folder.id}
                  >
                    {removingLocal === folder.id ? "Removing…" : "Remove"}
                  </Button>
                </div>
              </li>
            ))}
          </ul>
        )}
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
        title="Google sign-in"
        hint="Direct sign-in runs on this machine with the built-in desktop client. A broker URL routes it through a hosted sign-in server instead."
      >
        <div className="field-grid">
          <label className="field">
            <span>Auth broker URL (optional)</span>
            <input
              value={draft.authServerUrl}
              onChange={(event) => setField("authServerUrl", event.target.value)}
              placeholder="Empty = direct sign-in"
              spellCheck={false}
              autoComplete="off"
            />
          </label>
          <label className="field">
            <span>OAuth client secret</span>
            <input
              type="password"
              value={draft.driveClientSecret}
              onChange={(event) => setField("driveClientSecret", event.target.value)}
              placeholder="Saved secret stays unless you type a new one"
              autoComplete="off"
              spellCheck={false}
            />
          </label>
        </div>
      </Group>

      <Group
        title="Playback"
        hint="Cloud playback uses Duvy's own player, language preferences included."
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
      </Group>

      <Group
        title="Metadata"
        hint="Cloud matches Drive files against TMDB, with Cinemeta as the fallback."
      >
        <label className="field">
          <span>TMDB API key</span>
          <input
            type="password"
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
