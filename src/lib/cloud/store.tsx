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
import { api, isTauri } from "../bridge";
import { errorMessage } from "../format";
import {
  DEFAULT_CLOUD_SETTINGS,
  type CloudDriveAccount,
  type CloudDriveStatus,
  type CloudSettings,
  type CloudSettingsPatch,
} from "./types";

const DESKTOP_ONLY = "Cloud needs the desktop app.";
const DISCONNECTED: CloudDriveStatus = { connected: false, email: null };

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

function readBoolean(value: unknown, fallback: boolean): boolean {
  return typeof value === "boolean" ? value : fallback;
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
    driveClientId: readString(raw.driveClientId, base.driveClientId),
    scanIntervalSeconds: readNumber(raw.scanIntervalSeconds, base.scanIntervalSeconds),
    archiveCacheDir: readString(raw.archiveCacheDir, base.archiveCacheDir),
    archiveCacheMaxGb: readNumber(raw.archiveCacheMaxGb, base.archiveCacheMaxGb),
    archiveCacheExpiryDays: readNumber(
      raw.archiveCacheExpiryDays,
      base.archiveCacheExpiryDays,
    ),
    resumePrompt: readBoolean(raw.resumePrompt, base.resumePrompt),
    preferredAudioLanguage: readString(
      raw.preferredAudioLanguage,
      base.preferredAudioLanguage,
    ),
    preferredSubtitleLanguage: readString(
      raw.preferredSubtitleLanguage,
      base.preferredSubtitleLanguage,
    ),
    tmdbApiKey: readString(raw.tmdbApiKey, base.tmdbApiKey),
  };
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
  /** Reloads settings, Drive status and (when connected) the account. */
  refresh: () => Promise<void>;
}

const CloudContext = createContext<CloudStore | null>(null);

export function useCloud(): CloudStore {
  const store = useContext(CloudContext);
  if (!store) throw new Error("useCloud must be used inside <CloudProvider>");
  return store;
}

export function CloudProvider({ children }: { children: ReactNode }) {
  const available = isTauri();
  const [settings, setSettings] = useState<CloudSettings>(DEFAULT_CLOUD_SETTINGS);
  const [drive, setDrive] = useState<CloudDriveStatus>(DISCONNECTED);
  const [account, setAccount] = useState<CloudDriveAccount | null>(null);
  const [loading, setLoading] = useState(available);
  const [connecting, setConnecting] = useState(false);
  const [error, setError] = useState<string | null>(available ? null : DESKTOP_ONLY);

  const mounted = useRef(true);
  const settingsRef = useRef(settings);
  const driveRef = useRef(drive);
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
            if (status.connected) void loadAccount();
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
    [applyDrive, fail, loadAccount],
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
    } catch (e) {
      fail(errorMessage(e));
    }
  }, [applyDrive, available, cancelConnect, fail]);

  const refresh = useCallback(async (): Promise<void> => {
    if (!available) {
      if (!mounted.current) return;
      applySettings(DEFAULT_CLOUD_SETTINGS);
      applyDrive(DISCONNECTED);
      setAccount(null);
      setConnecting(false);
      setLoading(false);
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
      } else {
        setAccount(null);
      }
      if (problems.length && run === loadingGen.current) setError(problems[0]);
    } finally {
      if (mounted.current && run === loadingGen.current) setLoading(false);
    }
  }, [applyDrive, applySettings, available]);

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
      connectingRef.current = false;
    };
  }, [refresh]);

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
    ],
  );

  return <CloudContext.Provider value={value}>{children}</CloudContext.Provider>;
}
