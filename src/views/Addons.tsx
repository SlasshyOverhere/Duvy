import { useEffect, useMemo, useRef, useState } from "react";
import { api, openExternal } from "../lib/bridge";
import { probeScraperProviders, runScraper } from "../lib/scrapers/runtime";
import type { ScraperInfo } from "../lib/scrapers/types";
import { useApp } from "../lib/store";
import type { AddonInfo } from "../lib/types";
import { errorMessage } from "../lib/format";
import { cachedFeed } from "../lib/feed";
import {
  Badge,
  Button,
  EmptyState,
  Icon,
  Loading,
  Toggle,
  useFocusTrap,
  type IconName,
} from "../components/ui";

const RESOURCE_LABELS: Record<string, string> = {
  catalog: "Catalogs",
  stream: "Streams",
  subtitles: "Subtitles",
  meta: "Metadata",
};

// Cinemeta is the app's own default: it is seeded on first launch and the app
// has built-in paths for it, so it never gets a switch.
const BUILTIN_ADDON_ID = "com.linvo.cinemeta";

function isBuiltin(addon: AddonInfo): boolean {
  return addon.addonId === BUILTIN_ADDON_ID;
}

function normalizeUrl(raw: string): string {
  const value = raw.trim();
  if (!value) throw new Error("Enter an addon URL");
  // The backend accepts the stremio:// shorthand, so the field must too.
  const withScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(value)
    ? value.replace(/^stremio:\/\//i, "https://")
    : `https://${value}`;
  let parsed: URL;
  try {
    parsed = new URL(withScheme);
  } catch {
    throw new Error(`"${value}" is not a valid URL`);
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new Error("Addon URL must start with http:// or https://");
  }
  if (parsed.username || parsed.password) {
    throw new Error("Remove the username and password from the addon URL");
  }
  // Mirror the backend: query and fragment never belong in the base, the
  // manifest suffix is appended later, and LAN hosts need no dot.
  parsed.search = "";
  parsed.hash = "";
  let path = parsed.pathname.replace(/\/+$/, "");
  if (path.endsWith("/manifest.json")) path = path.slice(0, -"/manifest.json".length);
  parsed.pathname = path;
  return parsed.href.replace(/\/+$/, "");
}

function catalogCount(addon: AddonInfo): string {
  if (!addon.resources.includes("catalog")) return "";
  const count = addon.catalogs.length;
  return `${count} ${count === 1 ? "catalog" : "catalogs"}`;
}

function CardButton({
  icon,
  label,
  disabled,
  rotate,
  onClick,
}: {
  icon: IconName;
  label: string;
  disabled?: boolean;
  rotate?: number;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className="icon-btn"
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={onClick}
    >
      <Icon name={icon} size={16} style={rotate ? { transform: `rotate(${rotate}deg)` } : undefined} />
    </button>
  );
}

type ScraperTestState = {
  open: boolean;
  tmdbId: string;
  mediaType: string;
  season: string;
  episode: string;
  busy: boolean;
  result: string | null;
  error: string | null;
  logs: string[];
};

const emptyTest = (): ScraperTestState => ({
  open: false,
  tmdbId: "",
  mediaType: "movie",
  season: "1",
  episode: "1",
  busy: false,
  result: null,
  error: null,
  logs: [],
});

// Local scrapers: Nuvio-format repositories whose JavaScript runs on this
// device. Same install shape as Nuvio, so a repository URL from there drops
// straight in.
export function LocalScrapersPanel() {
  const { scrapers, booting, refreshScrapers, notify } = useApp();
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [pendingKey, setPendingKey] = useState<string | null>(null);
  const [confirmRepoUrl, setConfirmRepoUrl] = useState<string | null>(null);
  const [tests, setTests] = useState<Record<string, ScraperTestState>>({});
  const [groupDrafts, setGroupDrafts] = useState<Record<string, string>>({});
  const [groupEditingKey, setGroupEditingKey] = useState<string | null>(null);
  // Repo cards start collapsed; expanded ones preview five scrapers and the
  // rest open in the scrollable Show more popup.
  const [expandedRepos, setExpandedRepos] = useState<Record<string, boolean>>({});
  const [showAllRepoUrl, setShowAllRepoUrl] = useState<string | null>(null);
  const showAllRepo = showAllRepoUrl
    ? (scrapers.find((repo) => repo.url === showAllRepoUrl) ?? null)
    : null;
  const showAllTrap = useFocusTrap<HTMLDivElement>(Boolean(showAllRepo));

  useEffect(() => {
    if (!showAllRepo) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      setShowAllRepoUrl(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [showAllRepo]);

  const reload = () =>
    refreshScrapers().catch((e: unknown) => notify(errorMessage(e), "error"));

  const install = async (raw: string) => {
    setBusy(true);
    setError(null);
    try {
      const repo = await api.scrapers.install(raw.trim());
      await reload();
      setUrl("");
      notify(`${repo.name} installed`);
    } catch (e) {
      const message = errorMessage(e);
      setError(message);
      notify(message, "error");
    } finally {
      setBusy(false);
    }
  };

  const fileRef = useRef<HTMLInputElement>(null);

  // Private import: the file body is read here and stored locally by Rust;
  // nothing is uploaded or fetched ever again for this scraper.
  const importFiles = async (files: FileList | null) => {
    if (!files?.length) return;
    setBusy(true);
    setError(null);
    for (const file of Array.from(files)) {
      if (file.size > 2 * 1024 * 1024) {
        notify(`"${file.name}" is too large (2 MiB max)`, "error");
        continue;
      }
      try {
        const source = await file.text();
        const base = file.name.replace(/\.(js|mjs|cjs)$/i, "");
        // A combined file declares its providers; a plain file probes empty
        // and imports as the single scraper it is.
        const providers = await probeScraperProviders(source).catch(() => []);
        const repo = await api.scrapers.importFile(
          base,
          source,
          providers.length ? providers : undefined,
        );
        notify(
          providers.length > 1
            ? `${repo.name} imported (${providers.length} scrapers)`
            : `${repo.name} imported`,
        );
      } catch (e) {
        notify(errorMessage(e), "error");
      }
    }
    await reload();
    setBusy(false);
  };

  const setEnabled = async (scraper: ScraperInfo, enabled: boolean) => {
    const key = `${scraper.repoUrl}#${scraper.id}`;
    setPendingKey(key);
    try {
      await api.scrapers.setEnabled(scraper.repoUrl, scraper.id, enabled);
      await reload();
    } catch (e) {
      notify(errorMessage(e), "error");
    } finally {
      setPendingKey(null);
    }
  };

  const setGroup = async (scraper: ScraperInfo, group: string | null) => {
    const key = `${scraper.repoUrl}#${scraper.id}`;
    setPendingKey(key);
    try {
      await api.scrapers.setGroup(scraper.repoUrl, scraper.id, group);
      await reload();
    } catch (e) {
      notify(errorMessage(e), "error");
    } finally {
      setPendingKey(null);
    }
  };

  const refreshRepo = async (repoUrl: string, name: string) => {
    setPendingKey(repoUrl);
    try {
      await api.scrapers.refresh(repoUrl);
      await reload();
      notify(`${name} refreshed`);
    } catch (e) {
      notify(errorMessage(e), "error");
    } finally {
      setPendingKey(null);
    }
  };

  const removeRepo = async (repoUrl: string, name: string) => {
    setPendingKey(repoUrl);
    try {
      await api.scrapers.remove(repoUrl);
      setConfirmRepoUrl(null);
      await reload();
      notify(`${name} removed`);
    } catch (e) {
      notify(errorMessage(e), "error");
    } finally {
      setPendingKey(null);
    }
  };

  const patchTest = (key: string, patch: Partial<ScraperTestState>) =>
    setTests((current) => ({
      ...current,
      [key]: { ...(current[key] ?? emptyTest()), ...patch },
    }));

  const runTest = async (scraper: ScraperInfo) => {
    const key = `${scraper.repoUrl}#${scraper.id}`;
    const state = tests[key] ?? emptyTest();
    if (scraper.kind === "cloudstream") {
      const query = state.tmdbId.trim();
      if (!query) {
        patchTest(key, { error: "Enter a title to search for." });
        return;
      }
      patchTest(key, { busy: true, error: null, result: null, logs: [] });
      try {
        const rows = await api.cloudstream.test({ repoUrl: scraper.repoUrl, id: scraper.id, query });
        const lines = rows.slice(0, 5).map((row) => `${row.name ?? "Source"}${row.quality && row.quality !== "Auto" ? ` · ${row.quality}` : ""}`);
        patchTest(key, {
          busy: false,
          result:
            rows.length === 0
              ? "No streams returned for this title."
              : `${rows.length} ${rows.length === 1 ? "stream" : "streams"}: ${lines.join("; ")}${rows.length > 5 ? "; ..." : ""}`,
        });
      } catch (e) {
        patchTest(key, { busy: false, error: errorMessage(e) });
      }
      return;
    }
    const tmdbId = state.tmdbId.trim();
    if (!/^\d+$/.test(tmdbId)) {
      patchTest(key, { error: "Enter a numeric TMDB id to test against." });
      return;
    }
    const season = state.mediaType === "tv" ? Number(state.season) || null : null;
    const episode = state.mediaType === "tv" ? Number(state.episode) || null : null;
    patchTest(key, { busy: true, error: null, result: null, logs: [] });
    try {
      const source = await api.scrapers.script(scraper.repoUrl, scraper.id);
      const result = await runScraper(
        source,
        { tmdbId, mediaType: state.mediaType, season, episode },
        { timeoutMs: 60_000, providerId: scraper.providerId ?? null },
      );
      const lines = result.streams.slice(0, 5).map((stream) => {
        const name = typeof stream.name === "string" ? stream.name : "Source";
        const quality = typeof stream.quality === "string" ? ` · ${stream.quality}` : "";
        return `${name}${quality}`;
      });
      patchTest(key, {
        busy: false,
        logs: result.logs,
        result:
          result.streams.length === 0
            ? "No streams returned for this title."
            : `${result.streams.length} ${result.streams.length === 1 ? "stream" : "streams"}: ${lines.join("; ")}${result.streams.length > 5 ? "; ..." : ""}`,
      });
    } catch (e) {
      patchTest(key, { busy: false, error: errorMessage(e) });
    }
  };

  const renderScraperRow = (scraper: ScraperInfo) => {
                    const key = `${scraper.repoUrl}#${scraper.id}`;
                    const test = tests[key] ?? emptyTest();
                    const groupNames = [
                      ...new Set(
                        (
                          scrapers.find((repo) => repo.url === scraper.repoUrl)?.scrapers ?? []
                        )
                          .map((entry) => entry.pickerGroup?.trim())
                          .filter(
                            (group): group is string =>
                              Boolean(group && group !== "all" && group !== "own"),
                          ),
                      ),
                    ];
                    const currentGroup = scraper.pickerGroup?.trim() ?? "";
                    const groupValue =
                      groupEditingKey === key
                        ? "__new__"
                        : !currentGroup || currentGroup === "all"
                          ? "__all__"
                          : currentGroup === "own"
                            ? "__own__"
                            : currentGroup;
                    const saveGroupName = () => {
                      const name = (groupDrafts[key] ?? "").trim().slice(0, 40);
                      setGroupEditingKey(null);
                      if (name) void setGroup(scraper, name);
                    };
                    const meta = [
                      scraper.kind === "cloudstream"
                        ? "Cloudstream · disabled in this build"
                        : null,
                      scraper.supportedTypes.length
                        ? scraper.supportedTypes.join(", ")
                        : null,
                      scraper.contentLanguage.length
                        ? scraper.contentLanguage.join(", ")
                        : null,
                      scraper.formats.length ? scraper.formats.join(", ") : null,
                      scraper.author ? `by ${scraper.author}` : null,
                    ]
                      .filter(Boolean)
                      .join(" · ");
                    return (
                      <li className="scraper-row" key={key}>
                        <div className="scraper-mark" aria-hidden="true">
                          {scraper.logo ? (
                            <img src={scraper.logo} alt="" />
                          ) : (
                            <span>{scraper.name.slice(0, 1)}</span>
                          )}
                        </div>
                        <div className="scraper-main">
                          <div className="addon-title">
                            <h3>{scraper.name}</h3>
                            {scraper.version ? (
                              <span className="addon-version">v{scraper.version}</span>
                            ) : null}
                          </div>
                          {scraper.description ? (
                            <p className="addon-desc">{scraper.description}</p>
                          ) : null}
                          {meta ? <p className="addon-count">{meta}</p> : null}
                          <div className="scraper-group-line">
                            <select
                              className="scraper-group-select"
                              aria-label={`Sources section for ${scraper.name}`}
                              title="Where this scraper appears in the sources picker"
                              value={groupValue}
                              disabled={pendingKey !== null || scraper.kind === "cloudstream"}
                              onChange={(event) => {
                                const value = event.target.value;
                                if (value === "__new__") {
                                  setGroupEditingKey(key);
                                  setGroupDrafts((current) => ({ ...current, [key]: "" }));
                                } else if (value === "__all__") {
                                  void setGroup(scraper, null);
                                } else if (value === "__own__") {
                                  void setGroup(scraper, "own");
                                } else {
                                  void setGroup(scraper, value);
                                }
                              }}
                            >
                              <option value="__all__">All in repository</option>
                              <option value="__own__">Own section</option>
                              {groupNames.map((group) => (
                                <option key={group} value={group}>
                                  {group}
                                </option>
                              ))}
                              <option value="__new__">New group…</option>
                            </select>
                            {groupEditingKey === key ? (
                              <>
                                <input
                                  className="scraper-group-input"
                                  value={groupDrafts[key] ?? ""}
                                  placeholder="Group name"
                                  aria-label={`New group name for ${scraper.name}`}
                                  autoFocus
                                  onChange={(event) =>
                                    setGroupDrafts((current) => ({
                                      ...current,
                                      [key]: event.target.value,
                                    }))
                                  }
                                  onKeyDown={(event) => {
                                    if (event.key === "Enter") saveGroupName();
                                    if (event.key === "Escape") setGroupEditingKey(null);
                                  }}
                                />
                                <Button onClick={saveGroupName}>Save</Button>
                              </>
                            ) : null}
                          </div>
                          {test.open ? (
                            <div className="scraper-test">
                              <label>
                                {scraper.kind === "cloudstream" ? "Title to search" : "TMDB id"}
                                <input
                                  value={test.tmdbId}
                                  onChange={(event) =>
                                    patchTest(key, { tmdbId: event.target.value })
                                  }
                                  placeholder={scraper.kind === "cloudstream" ? "Fight Club" : "550"}
                                  inputMode={scraper.kind === "cloudstream" ? undefined : "numeric"}
                                  aria-label={
                                    scraper.kind === "cloudstream"
                                      ? `Title for testing ${scraper.name}`
                                      : `TMDB id for testing ${scraper.name}`
                                  }
                                />
                              </label>
                              {scraper.kind === "cloudstream" ? null : (
                              <label>
                                Type
                                <select
                                  value={test.mediaType}
                                  onChange={(event) =>
                                    patchTest(key, { mediaType: event.target.value })
                                  }
                                  aria-label={`Media type for testing ${scraper.name}`}
                                >
                                  <option value="movie">Movie</option>
                                  <option value="tv">TV</option>
                                </select>
                              </label>
                              )}
                              {test.mediaType === "tv" ? (
                                <>
                                  <label>
                                    Season
                                    <input
                                      type="number"
                                      min={1}
                                      value={test.season}
                                      onChange={(event) =>
                                        patchTest(key, { season: event.target.value })
                                      }
                                      aria-label="Season number"
                                    />
                                  </label>
                                  <label>
                                    Episode
                                    <input
                                      type="number"
                                      min={1}
                                      value={test.episode}
                                      onChange={(event) =>
                                        patchTest(key, { episode: event.target.value })
                                      }
                                      aria-label="Episode number"
                                    />
                                  </label>
                                </>
                              ) : null}
                              <Button
                                icon="play"
                                disabled={test.busy || !test.tmdbId.trim()}
                                onClick={() => void runTest(scraper)}
                              >
                                {test.busy ? "Running…" : "Run"}
                              </Button>
                            </div>
                          ) : null}
                          {test.error ? (
                            <p className="scraper-result is-error" role="status">
                              {test.error}
                            </p>
                          ) : null}
                          {test.result ? (
                            <p className="scraper-result" role="status">
                              {test.result}
                            </p>
                          ) : null}
                          {test.logs.length ? (
                            <pre className="scraper-logs">{test.logs.join("\n")}</pre>
                          ) : null}
                        </div>
                        <div className="scraper-controls">
                          <Toggle
                            checked={scraper.enabled}
                            label={`${scraper.enabled ? "Disable" : "Enable"} ${scraper.name}`}
                            disabled={pendingKey !== null}
                            onChange={(value) => void setEnabled(scraper, value)}
                          />
                          <Button
                            icon={test.open ? "x" : "play"}
                            title={
                              scraper.kind === "cloudstream"
                                ? "Cloudstream support is disabled in this build"
                                : undefined
                            }
                            disabled={pendingKey === key || scraper.kind === "cloudstream"}
                            onClick={() =>
                              patchTest(key, { open: !test.open, error: null, result: null })
                            }
                          >
                            {test.open ? "Close" : "Test"}
                          </Button>
                        </div>
                      </li>
                    );
  };

  return (
    <div className="scrapers-section">
      <div className="scrapers-head">
        <h2>Scrapers</h2>
      </div>
      <section className="install-card">
        <div className="install-copy">
          <p>
            Nuvio-format repositories: JavaScript scrapers that run on this device instead of on an
            addon server. Paste a manifest.json link, a GitHub repository, or a LAN address from a
            local dev server — or import a single .js file straight from disk for a private scraper
            nobody else can see. Then switch on what you want.
          </p>
        </div>
        <form
          className="install-form"
          onSubmit={(event) => {
            event.preventDefault();
            if (!busy && url.trim()) void install(url);
          }}
        >
          <input
            value={url}
            onChange={(event) => setUrl(event.target.value)}
            placeholder="https://raw.githubusercontent.com/owner/repo/main/manifest.json"
            aria-label="Scraper repository URL"
            aria-invalid={error ? true : undefined}
            spellCheck={false}
            disabled={busy}
          />
          <Button type="submit" variant="primary" icon="download" disabled={busy || !url.trim()}>
            {busy ? "Installing…" : "Install"}
          </Button>
          <Button
            type="button"
            variant="ghost"
            disabled={busy}
            onClick={() => fileRef.current?.click()}
          >
            Import file…
          </Button>
          <input
            ref={fileRef}
            type="file"
            accept=".js,.mjs,.cjs,text/javascript"
            multiple
            hidden
            aria-label="Import a scraper .js file"
            onChange={(event) => {
              void importFiles(event.target.files);
              event.target.value = "";
            }}
          />
        </form>
        <p className="install-copy">
          <span>
            Scrapers are third-party programs: they run locally with network access through Duvy,
            and only ever return stream links. Install only repositories you trust, the same as in
            Nuvio.
          </span>
        </p>
        {error ? (
          <p className="form-error" role="alert">
            {error}
          </p>
        ) : null}
      </section>

      {booting && scrapers.length === 0 ? (
        <Loading variant="list" label="Loading scrapers" />
      ) : null}

      {!booting && scrapers.length === 0 ? (
        <EmptyState
          icon="puzzle"
          title="No scrapers installed"
          body="Add a Nuvio scraper repository above and its scrapers join the source picker next to your addons."
        />
      ) : null}

      <div className="addon-list">
        {scrapers.map((repo) => {
          const confirming = confirmRepoUrl === repo.url;
          const pending = pendingKey === repo.url;
          const expanded = expandedRepos[repo.url] ?? false;
          return (
            <article className="addon-card" key={repo.url}>
              <div className="addon-logo" aria-hidden="true">
                <Icon name="puzzle" size={26} />
              </div>
              <div className="addon-main">
                <div className="addon-title">
                  <h3>{repo.name}</h3>
                  {repo.version ? <span className="addon-version">v{repo.version}</span> : null}
                </div>
                <p className="addon-url" title={repo.url}>
                  {repo.url}
                </p>
                <p className="addon-count">
                  {repo.scrapers.length}{" "}
                  {repo.scrapers.length === 1 ? "scraper" : "scrapers"}
                </p>
                {expanded ? (
                  <>
                    <ul className="scraper-list">
                      {repo.scrapers.slice(0, 5).map(renderScraperRow)}
                    </ul>
                    {repo.scrapers.length > 5 ? (
                      <div className="scraper-more">
                        <Button onClick={() => setShowAllRepoUrl(repo.url)}>
                          Show more ({repo.scrapers.length - 5} more)
                        </Button>
                      </div>
                    ) : null}
                  </>
                ) : null}
              </div>
              <div className="addon-actions">
                {confirming ? (
                  <>
                    <Button
                      variant="danger"
                      icon="trash"
                      disabled={pendingKey !== null}
                      onClick={() => void removeRepo(repo.url, repo.name)}
                    >
                      {pending ? "Removing…" : "Remove"}
                    </Button>
                    <Button
                      disabled={pendingKey !== null}
                      onClick={() => setConfirmRepoUrl(null)}
                    >
                      Cancel
                    </Button>
                  </>
                ) : (
                  <>
                    <CardButton
                      icon="chevron"
                      label={`${expanded ? "Collapse" : "Expand"} ${repo.name}`}
                      rotate={expanded ? 180 : 0}
                      onClick={() =>
                        setExpandedRepos((current) => ({
                          ...current,
                          [repo.url]: !expanded,
                        }))
                      }
                    />
                    <CardButton
                      icon="refresh"
                      label={`Refresh ${repo.name}`}
                      disabled={pendingKey !== null}
                      onClick={() => void refreshRepo(repo.url, repo.name)}
                    />
                    <button
                      type="button"
                      className="icon-btn danger"
                      aria-label={`Remove ${repo.name}`}
                      disabled={pendingKey !== null}
                      onClick={() => setConfirmRepoUrl(repo.url)}
                    >
                      <Icon name="trash" size={17} />
                    </button>
                  </>
                )}
              </div>
            </article>
          );
        })}
      </div>

      {showAllRepo ? (
        <div
          className="scraper-modal-backdrop"
          onClick={() => setShowAllRepoUrl(null)}
        >
          <div
            ref={showAllTrap}
            className="scraper-modal-card"
            role="dialog"
            aria-modal="true"
            aria-label={`${showAllRepo.name} scrapers`}
            onClick={(event) => event.stopPropagation()}
          >
            <div className="scraper-modal-head">
              <div>
                <h2>{showAllRepo.name}</h2>
                <p className="addon-count">
                  {showAllRepo.scrapers.length}{" "}
                  {showAllRepo.scrapers.length === 1 ? "scraper" : "scrapers"}
                </p>
              </div>
              <button
                type="button"
                className="icon-btn"
                autoFocus
                aria-label="Close"
                onClick={() => setShowAllRepoUrl(null)}
              >
                <Icon name="x" size={18} />
              </button>
            </div>
            <ul className="scraper-list scraper-modal-list">
              {showAllRepo.scrapers.map(renderScraperRow)}
            </ul>
          </div>
        </div>
      ) : null}
    </div>
  );
}

/** Full-width addons page (rail route): addons left, scrapers right. */
export function AddonsPage() {
  const feedErrors = useMemo(
    () => [...new Set(cachedFeed()?.addonErrors ?? [])],
    [],
  );
  return (
    <div className="page addons-page">
      {feedErrors.length ? (
        <div className="notice">
          <Icon name="info" size={16} />
          <span>{feedErrors.join(" · ")}</span>
        </div>
      ) : null}
      <div className="addons-split">
        <div className="addons-split-main">
          <AddonsPanel hideScrapers hideFeedErrors />
        </div>
        <div className="addons-split-side">
          <LocalScrapersPanel />
        </div>
      </div>
    </div>
  );
}

// Addon management lives in Settings, so this is the body without a page shell.
export function AddonsPanel({
  hideScrapers = false,
  hideFeedErrors = false,
}: {
  hideScrapers?: boolean;
  hideFeedErrors?: boolean;
}) {
  const { addons, booting, refreshAddons, notify } = useApp();
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [pendingUrl, setPendingUrl] = useState<string | null>(null);
  const [confirmUrl, setConfirmUrl] = useState<string | null>(null);
  const removeOpener = useRef<HTMLElement | null>(null);
  const [refreshError, setRefreshError] = useState<{ url: string; message: string } | null>(null);
  const [showAllAddons, setShowAllAddons] = useState(false);
  const [filterMode, setFilterMode] = useState<"installed" | "enabled" | "disabled">("installed");
  const [typeFilter, setTypeFilter] = useState("all");
  const [searchQuery, setSearchQuery] = useState("");
  const [addModalOpen, setAddModalOpen] = useState(false);
  const [shareAddon, setShareAddon] = useState<AddonInfo | null>(null);
  const [detailsAddon, setDetailsAddon] = useState<AddonInfo | null>(null);
  const addonsTrap = useFocusTrap<HTMLDivElement>(showAllAddons);
  const addTrap = useFocusTrap<HTMLDivElement>(addModalOpen);
  const shareTrap = useFocusTrap<HTMLDivElement>(Boolean(shareAddon));
  const detailsTrap = useFocusTrap<HTMLDivElement>(Boolean(detailsAddon));

  useEffect(() => {
    if (!showAllAddons && !addModalOpen && !shareAddon && !detailsAddon) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      if (detailsAddon) setDetailsAddon(null);
      else if (shareAddon) setShareAddon(null);
      else if (addModalOpen) setAddModalOpen(false);
      else setShowAllAddons(false);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [showAllAddons, addModalOpen, shareAddon, detailsAddon]);

  // Catalog failures from the last feed (e.g. 401s), shown here instead of Home.
  const feedErrors = useMemo(
    () => [...new Set(cachedFeed()?.addonErrors ?? [])],
    [addons],
  );

  const typeOptions = [...new Set(addons.flatMap((addon) => addon.types))];
  const query = searchQuery.trim().toLowerCase();
  const filteredAddons = addons.filter(
    (addon) =>
      (filterMode === "installed" ||
        (filterMode === "enabled" ? addon.enabled : !addon.enabled)) &&
      (typeFilter === "all" || addon.types.includes(typeFilter)) &&
      (!query ||
        `${addon.name} ${addon.url} ${addon.description ?? ""}`.toLowerCase().includes(query)),
  );

  const focusInstall = () => {
    setError(null);
    setAddModalOpen(true);
  };

  // A failed list reload must not read as a failed action, and must not reject
  // into a `void`ed call.
  const reload = () =>
    refreshAddons().catch((e: unknown) => notify(errorMessage(e), "error"));

  const install = async (raw: string) => {
    setBusy(true);
    setError(null);
    try {
      const target = normalizeUrl(raw);
      const installed = await api.addons.install(target);
      await reload();
      setUrl("");
      setAddModalOpen(false);
      notify(`${installed.name} installed`, "success");
    } catch (e) {
      const message = errorMessage(e);
      setError(message);
      notify(message, "error");
    } finally {
      setBusy(false);
    }
  };

  const setEnabled = async (addon: AddonInfo, enabled: boolean) => {
    setPendingUrl(addon.url);
    try {
      await api.addons.setEnabled(addon.url, enabled);
      await reload();
      notify(`${addon.name} ${enabled ? "switched on" : "switched off"}`);
    } catch (e) {
      notify(errorMessage(e), "error");
      await reload();
    } finally {
      setPendingUrl(null);
    }
  };

  const remove = async (addon: AddonInfo) => {
    setPendingUrl(addon.url);
    try {
      await api.addons.remove(addon.url);
      await reload();
      setConfirmUrl(null);
      notify(`${addon.name} removed`);
    } catch (e) {
      notify(errorMessage(e), "error");
    } finally {
      setPendingUrl(null);
    }
  };

  const copyAddonUrl = async (addon: AddonInfo) => {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(addon.url);
      } else {
        // WebViews without the async clipboard API: select-and-copy fallback.
        const area = document.createElement("textarea");
        area.value = addon.url;
        area.style.position = "fixed";
        area.style.opacity = "0";
        document.body.appendChild(area);
        area.select();
        const ok = document.execCommand("copy");
        area.remove();
        if (!ok) throw new Error("copy unavailable");
      }
      notify("Addon link copied");
    } catch {
      notify("Could not copy the addon link", "error");
    }
  };

  const move = async (addon: AddonInfo, delta: number) => {
    setPendingUrl(addon.url);
    try {
      await api.addons.move(addon.url, delta);
      await reload();
    } catch (e) {
      notify(errorMessage(e), "error");
    } finally {
      setPendingUrl(null);
    }
  };

  const refresh = async (addon: AddonInfo) => {
    setPendingUrl(addon.url);
    setRefreshError(null);
    try {
      await api.addons.refresh(addon.url);
      await reload();
    } catch (e) {
      setRefreshError({ url: addon.url, message: errorMessage(e) });
    } finally {
      setPendingUrl(null);
    }
  };

  const loading = booting || (busy && addons.length === 0);
  const detailsConfigureUrl =
    detailsAddon && detailsAddon.configureUrl && /^https?:\/\//i.test(detailsAddon.configureUrl)
      ? detailsAddon.configureUrl
      : null;

  const renderAddonCard = (addon: AddonInfo, _index: number) => {
          const pending = pendingUrl === addon.url;
          const pendingAny = pendingUrl !== null;
          const confirming = confirmUrl === addon.url;
          const typeParts = addon.types.map(
            (type) => type.charAt(0).toUpperCase() + type.slice(1),
          );
          const typeLabel =
            typeParts.length > 1
              ? `${typeParts.slice(0, -1).join(", ")} & ${typeParts[typeParts.length - 1]}`
              : (typeParts[0] ?? "");
          const meta = [
            typeLabel || null,
            ...addon.resources
              .filter((resource) => RESOURCE_LABELS[resource])
              .map((resource) => RESOURCE_LABELS[resource]),
            catalogCount(addon),
          ]
            .filter(Boolean)
            .join(" · ");
          // A manifest is remote input: only an http(s) link goes to the OS.
          const configureUrl =
            addon.configureUrl && /^https?:\/\//i.test(addon.configureUrl)
              ? addon.configureUrl
              : null;
          const builtin = isBuiltin(addon);
          const fullIndex = addons.findIndex((entry) => entry.url === addon.url);
          const showGear = Boolean(configureUrl) && !addon.configurationRequired;
          const mainConfigure = Boolean(configureUrl) && addon.configurationRequired;

          return (
            <article
              className={`addon-card addon-card-row${addon.enabled ? "" : " is-off"}`}
              key={addon.url}
              tabIndex={0}
              role="button"
              aria-label={`${addon.name} details`}
              onClick={(event) => {
                if ((event.target as HTMLElement).closest("button, a, input, select")) return;
                setDetailsAddon(addon);
              }}
              onKeyDown={(event) => {
                if (event.key !== "Enter" && event.key !== " ") return;
                if ((event.target as HTMLElement).closest("button, a, input, select")) return;
                event.preventDefault();
                setDetailsAddon(addon);
              }}
            >
              <div className="addon-logo">
                {addon.logo ? (
                  <img src={addon.logo} alt="" />
                ) : (
                  <Icon name="puzzle" size={46} />
                )}
              </div>
              <div className="addon-main">
                <div className="addon-title">
                  <h3>{addon.name}</h3>
                  {addon.version ? <span className="addon-version">v{addon.version}</span> : null}
                  {addon.configurationRequired ? <Badge tone="warn">Setup required</Badge> : null}
                </div>
                {meta ? <p className="addon-count">{meta}</p> : null}
                {addon.description ? <p className="addon-desc">{addon.description}</p> : null}
                <p className="addon-url" title={addon.url}>
                  {addon.url}
                </p>
                <div className="addon-switch">
                  {builtin && addon.enabled ? null : (
                    <Toggle
                      checked={addon.enabled}
                      label={`${addon.enabled ? "Disable" : "Enable"} ${addon.name}`}
                      disabled={pendingAny}
                      onChange={(value) => void setEnabled(addon, value)}
                    />
                  )}
                  <span className="addon-switch-state">
                    {addon.enabled ? "Enabled" : "Disabled"}
                  </span>
                  <span className="addon-switch-hint">
                    {builtin
                      ? addon.enabled
                        ? "Installed by default."
                        : "Installed by default, but switched off."
                      : addon.enabled
                        ? "Used for catalogs, metadata and streams."
                        : "Installed, but switched off."}
                  </span>
                </div>
                {refreshError && refreshError.url === addon.url ? (
                  <p className="form-error" role="alert">
                    {refreshError.message}
                  </p>
                ) : null}
              </div>
              <div className="addon-side">
                {confirming ? (
                  <>
                    <Button
                      variant="danger"
                      full
                      disabled={pendingAny}
                      onClick={() => void remove(addon)}
                    >
                      {pending ? "Removing…" : "Remove"}
                    </Button>
                    <Button
                      variant="ghost"
                      full
                      disabled={pendingAny}
                      autoFocus
                      onClick={() => {
                        setConfirmUrl(null);
                        requestAnimationFrame(() => removeOpener.current?.focus());
                      }}
                    >
                      Cancel
                    </Button>
                  </>
                ) : (
                  <>
                    <div className="addon-side-top">
                      {showGear ? (
                        <button
                          type="button"
                          className="addon-gear"
                          aria-label={`Configure ${addon.name}`}
                          title="Configure"
                          disabled={pendingAny}
                          onClick={() =>
                            void openExternal(configureUrl!).catch(() =>
                              notify("Could not open the addon settings", "error"),
                            )
                          }
                        >
                          <Icon name="settings" size={32} />
                        </button>
                      ) : null}
                      {mainConfigure ? (
                        <Button
                          variant="primary"
                          disabled={pendingAny}
                          onClick={() =>
                            void openExternal(configureUrl!).catch(() =>
                              notify("Could not open the addon settings", "error"),
                            )
                          }
                        >
                          Configure
                        </Button>
                      ) : (
                        <Button
                          variant="ghost"
                          disabled={pendingAny}
                          onClick={() => {
                            removeOpener.current =
                              document.activeElement instanceof HTMLElement
                                ? document.activeElement
                                : null;
                            setConfirmUrl(addon.url);
                          }}
                        >
                          {pending ? "Removing…" : "Uninstall"}
                        </Button>
                      )}
                    </div>
                    <div className="addon-side-links">
                      <CardButton
                        icon="chevron"
                        label={`Move ${addon.name} up`}
                        rotate={-90}
                        disabled={pendingAny || fullIndex === 0}
                        onClick={() => void move(addon, -1)}
                      />
                      <CardButton
                        icon="chevron"
                        label={`Move ${addon.name} down`}
                        rotate={90}
                        disabled={pendingAny || fullIndex === addons.length - 1}
                        onClick={() => void move(addon, 1)}
                      />
                      <CardButton
                        icon="refresh"
                        label={`Refresh ${addon.name}`}
                        disabled={pendingAny}
                        onClick={() => void refresh(addon)}
                      />
                      <button
                        type="button"
                        className="addon-text-link addon-share"
                        disabled={pendingAny}
                        onClick={() => setShareAddon(addon)}
                      >
                        <Icon name="arrowUpRight" size={24} />
                        <span>Share addon</span>
                      </button>
                    </div>
                  </>
                )}
              </div>
            </article>
          );
  };

  return (
    <>
      {!hideFeedErrors && feedErrors.length ? (
        <div className="notice">
          <Icon name="info" size={16} />
          <span>{feedErrors.join(" · ")}</span>
        </div>
      ) : null}

      <div className="addon-toolbar">
        <div className="addon-toolbar-left">
          <select
            className="addon-filter-select"
            value={filterMode}
            onChange={(event) =>
              setFilterMode(event.target.value as "installed" | "enabled" | "disabled")
            }
            aria-label="Filter addons by state"
          >
            <option value="installed">Installed</option>
            <option value="enabled">Enabled</option>
            <option value="disabled">Disabled</option>
          </select>
          <select
            className="addon-filter-select"
            value={typeFilter}
            onChange={(event) => setTypeFilter(event.target.value)}
            aria-label="Filter addons by type"
          >
            <option value="all">All</option>
            {typeOptions.map((type) => (
              <option key={type} value={type}>
                {type.charAt(0).toUpperCase() + type.slice(1)}
              </option>
            ))}
          </select>
        </div>
        <div className="addon-toolbar-right">
          <Button variant="primary" onClick={focusInstall}>
            + Add addon
          </Button>
          <div className="addon-search">
            <Icon name="search" size={15} />
            <input
              value={searchQuery}
              onChange={(event) => setSearchQuery(event.target.value)}
              placeholder="Search addons"
              aria-label="Search addons"
              spellCheck={false}
            />
          </div>
        </div>
      </div>

      {loading ? <Loading variant="list" label="Loading addons" /> : null}

      {!loading && addons.length > 0 && filteredAddons.length === 0 ? (
        <EmptyState
          icon="search"
          title="No addons match"
          body="Try a different search or filter."
        />
      ) : null}

      {!loading && addons.length === 0 ? (
        <EmptyState
          icon="puzzle"
          title="No addons installed"
          body="Without a catalog addon the home screen stays empty. Without a stream addon, playback has no sources."
        />
      ) : null}

      <div className="addon-list">
        {filteredAddons.slice(0, 5).map(renderAddonCard)}
      </div>
      {filteredAddons.length > 5 ? (
        <div className="scraper-more">
          <Button onClick={() => setShowAllAddons(true)}>
            Show more ({filteredAddons.length - 5} more)
          </Button>
        </div>
      ) : null}

      {showAllAddons ? (
        <div className="list-modal-backdrop" onClick={() => setShowAllAddons(false)}>
          <div
            ref={addonsTrap}
            className="list-modal-card"
            role="dialog"
            aria-modal="true"
            aria-label="All addons"
            onClick={(event) => event.stopPropagation()}
          >
            <div className="list-modal-head">
              <div>
                <h2>All addons</h2>
                <p className="addon-count">{filteredAddons.length} installed</p>
              </div>
              <button
                type="button"
                className="icon-btn"
                autoFocus
                aria-label="Close"
                onClick={() => setShowAllAddons(false)}
              >
                <Icon name="x" size={18} />
              </button>
            </div>
            <div className="addon-list list-modal-list">
              {filteredAddons.map(renderAddonCard)}
            </div>
          </div>
        </div>
      ) : null}

      {addModalOpen ? (
        <div className="list-modal-backdrop" onClick={() => setAddModalOpen(false)}>
          <div
            ref={addTrap}
            className="list-modal-card addon-dialog-card"
            role="dialog"
            aria-modal="true"
            aria-label="Add addon"
            onClick={(event) => event.stopPropagation()}
          >
            <h2 className="addon-dialog-title">Add addon</h2>
            <p className="addon-dialog-notice">
              Paste an addon link. A trailing manifest.json is resolved automatically.
            </p>
            <form
              onSubmit={(event) => {
                event.preventDefault();
                if (!busy && url.trim()) void install(url);
              }}
            >
              <input
                className="addon-dialog-input"
                autoFocus
                value={url}
                onChange={(event) => {
                  setUrl(event.target.value);
                  setError(null);
                }}
                placeholder="Paste addon URL"
                aria-label="Addon URL"
                aria-invalid={error ? true : undefined}
                spellCheck={false}
                disabled={busy}
              />
              {error ? (
                <p className="form-error" role="alert">
                  {error}
                </p>
              ) : null}
              <div className="addon-dialog-actions">
                <Button variant="text" onClick={() => setAddModalOpen(false)}>
                  Cancel
                </Button>
                <Button type="submit" variant="primary" disabled={busy || !url.trim()}>
                  {busy ? "Adding…" : "Add addon"}
                </Button>
              </div>
            </form>
            <div className="addon-dialog-quick">
              <button
                type="button"
                className="addon-text-link"
                disabled={busy}
                onClick={() => void install("https://v3-cinemeta.strem.io")}
              >
                Add Cinemeta (metadata only)
              </button>
            </div>
          </div>
        </div>
      ) : null}

      {shareAddon ? (
        <div className="list-modal-backdrop" onClick={() => setShareAddon(null)}>
          <div
            ref={shareTrap}
            className="list-modal-card addon-dialog-card"
            role="dialog"
            aria-modal="true"
            aria-label="Share addon"
            onClick={(event) => event.stopPropagation()}
          >
            <h2 className="addon-dialog-title">Share addon</h2>
            <div className="addon-share-head">
              <div className="addon-share-logo">
                {shareAddon.logo ? (
                  <img src={shareAddon.logo} alt="" />
                ) : (
                  <Icon name="puzzle" size={64} />
                )}
              </div>
              <div>
                <div className="addon-share-name">{shareAddon.name}</div>
                {shareAddon.version ? (
                  <div className="addon-share-version">v{shareAddon.version}</div>
                ) : null}
              </div>
            </div>
            <div className="addon-share-box">
              <input
                readOnly
                value={shareAddon.url}
                aria-label="Addon link"
                onFocus={(event) => event.currentTarget.select()}
              />
              <Button variant="primary" onClick={() => void copyAddonUrl(shareAddon)}>
                Copy
              </Button>
            </div>
          </div>
        </div>
      ) : null}

      {detailsAddon ? (
        <div className="list-modal-backdrop" onClick={() => setDetailsAddon(null)}>
          <div
            ref={detailsTrap}
            className="list-modal-card addon-dialog-card"
            role="dialog"
            aria-modal="true"
            aria-label={`${detailsAddon.name} details`}
            onClick={(event) => event.stopPropagation()}
          >
            <div className="addon-share-head">
              <div className="addon-share-logo">
                {detailsAddon.logo ? (
                  <img src={detailsAddon.logo} alt="" />
                ) : (
                  <Icon name="puzzle" size={64} />
                )}
              </div>
              <div>
                <div className="addon-share-name">{detailsAddon.name}</div>
                {detailsAddon.version ? (
                  <div className="addon-share-version">v{detailsAddon.version}</div>
                ) : null}
              </div>
            </div>
            {detailsAddon.types.length ? (
              <p className="addon-count">
                {detailsAddon.types
                  .map((type) => type.charAt(0).toUpperCase() + type.slice(1))
                  .join(", ")}
              </p>
            ) : null}
            {detailsAddon.description ? (
              <p className="addon-desc addon-details-desc">{detailsAddon.description}</p>
            ) : null}
            <div className="addon-share-box">
              <input
                readOnly
                value={detailsAddon.url}
                aria-label="Addon link"
                title={detailsAddon.url}
                onFocus={(event) => event.currentTarget.select()}
              />
              <Button variant="ghost" onClick={() => void copyAddonUrl(detailsAddon)}>
                Copy link
              </Button>
            </div>
            <div className="addon-details-actions">
              {detailsConfigureUrl ? (
                <Button
                  variant="ghost"
                  onClick={() =>
                    void openExternal(detailsConfigureUrl).catch(() =>
                      notify("Could not open the addon settings", "error"),
                    )
                  }
                >
                  Configure
                </Button>
              ) : null}
              <Button
                variant="ghost"
                onClick={() => {
                  setShareAddon(detailsAddon);
                  setDetailsAddon(null);
                }}
              >
                Share addon
              </Button>
              <Button
                variant="danger"
                onClick={() => {
                  setConfirmUrl(detailsAddon.url);
                  setDetailsAddon(null);
                }}
              >
                Uninstall
              </Button>
            </div>
          </div>
        </div>
      ) : null}

      {hideScrapers ? null : <LocalScrapersPanel />}

      <footer className="page-note">
        <Icon name="info" size={15} />
        <span>
          Stream addons and local scrapers supply the sources. Debrid keys and media servers are
          set up in Settings.
        </span>
      </footer>
    </>
  );
}