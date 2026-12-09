import { useEffect, useRef, useState } from "react";
import { Button, Icon, type IconName } from "../../components/ui";
import { useCloud } from "../../lib/cloud/store";
import type { CloudSection } from "../../lib/cloud/types";
import { CloudDirectLinks } from "./CloudDirectLinks";
import { CloudDetails } from "./CloudDetails";
import { CloudDownloads } from "./CloudDownloads";
import { CloudHome } from "./CloudHome";
import { CloudLibrary } from "./CloudLibrary";
import { CloudSettings } from "./CloudSettings";
import { CloudShow } from "./CloudShow";
import "./cloud.css";

const SECTIONS: ReadonlyArray<{
  id: CloudSection;
  label: string;
  icon: IconName;
  blurb: string;
}> = [
  { id: "home", label: "Home", icon: "home", blurb: "Your Drive library at a glance." },
  {
    id: "library",
    label: "Library",
    icon: "library",
    blurb: "Movies, shows and collections indexed from Drive.",
  },
  {
    id: "direct-links",
    label: "Direct links",
    icon: "tag",
    blurb: "Stream an archive straight from a URL.",
  },
  {
    id: "downloads",
    label: "Downloads",
    icon: "download",
    blurb: "Keep Cloud media on this machine.",
  },
  {
    id: "settings",
    label: "Settings",
    icon: "settings",
    blurb: "Drive, scanning, cache, playback and metadata.",
  },
];

function known(value?: string): CloudSection | null {
  return SECTIONS.find((item) => item.id === value)?.id ?? null;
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

/**
 * The Cloud frame. `section` is route-owned: it seeds the view and is applied
 * whenever it changes, while clicks still navigate locally and report through
 * `onSection`. Both props are optional, so the shell also works standalone.
 */
export function CloudShell({
  section,
  onSection,
}: {
  section?: string;
  onSection?: (section: CloudSection) => void;
}) {
  const [active, setActive] = useState<CloudSection>(() => known(section) ?? "home");
  const routeSection = useRef(section);
  const {
    drive,
    account,
    stats,
    scanStatus,
    scanBusy,
    folders,
    scanAll,
    cancelScan,
    showId,
    mediaId,
    closeShow,
    closeMedia,
  } = useCloud();

  const railEmail = account?.email ?? drive.email ?? "Google Drive";
  const railUsed = account?.storageUsed ?? 0;
  const railTotal = account?.storageTotal ?? 0;
  const railPercent =
    railTotal > 0 ? Math.min(100, Math.round((railUsed / railTotal) * 100)) : null;
  const railScanning = scanStatus.running || scanBusy;
  const railStatRows = [
    stats.movies > 0 ? { label: "Movies", value: stats.movies.toLocaleString() } : null,
    stats.shows > 0 ? { label: "Shows", value: stats.shows.toLocaleString() } : null,
    stats.episodes > 0 ? { label: "Episodes", value: stats.episodes.toLocaleString() } : null,
    stats.bytes > 0 ? { label: "Indexed", value: formatBytes(stats.bytes) } : null,
  ].filter((row): row is { label: string; value: string } => row !== null);

  useEffect(() => {
    if (section === routeSection.current) return;
    routeSection.current = section;
    const next = known(section);
    if (next) setActive(next);
  }, [section]);

  const select = (next: CloudSection) => {
    // A section click leaves any open show or details panel.
    closeShow();
    closeMedia();
    setActive(next);
    onSection?.(next);
  };

  const current = SECTIONS.find((item) => item.id === active) ?? SECTIONS[0];

  return (
    <div className="cloud">
      <div className="cloud-frame">
        <aside className="cloud-rail">
          <div className="cloud-rail-head">
            <p className="cloud-rail-kicker">
              <Icon name="cloud" size={15} />
              Cloud
            </p>
            <p className="cloud-rail-sub">Your Google Drive library</p>
          </div>

          <nav className="cloud-nav" aria-label="Cloud sections">
            {SECTIONS.map((item) => (
              <button
                key={item.id}
                type="button"
                aria-current={active === item.id ? "page" : undefined}
                onClick={() => select(item.id)}
              >
                <Icon name={item.icon} size={16} />
                <span>{item.label}</span>
              </button>
            ))}
          </nav>

          {drive.connected ? (
            <div className="cloud-rail-account">
              <p className="cloud-rail-email" title={railEmail}>
                <Icon name="check" size={13} />
                <span>{railEmail}</span>
              </p>
              {railPercent !== null ? (
                <>
                  <p className="cloud-rail-storage">
                    {formatBytes(railUsed)} of {formatBytes(railTotal)} used
                  </p>
                  <div
                    className="cloud-meter"
                    role="progressbar"
                    aria-label="Google Drive storage used"
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-valuenow={railPercent}
                  >
                    <span style={{ width: `${railPercent}%` }} />
                  </div>
                </>
              ) : null}
              {railStatRows.length > 0 ? (
                <dl className="cloud-rail-stats">
                  {railStatRows.map((row) => (
                    <div key={row.label}>
                      <dt>{row.label}</dt>
                      <dd>{row.value}</dd>
                    </div>
                  ))}
                </dl>
              ) : (
                <p className="cloud-rail-stats-empty">Nothing indexed yet</p>
              )}
              <div className="cloud-rail-actions">
                <Button
                  variant="primary"
                  icon="refresh"
                  full
                  onClick={() => void scanAll()}
                  disabled={railScanning || folders.length === 0}
                  title={folders.length === 0 ? "Add a Drive folder in Manage first" : undefined}
                >
                  {railScanning ? "Scanning…" : "Scan now"}
                </Button>
                <Button variant="text" icon="settings" full onClick={() => select("settings")}>
                  Manage
                </Button>
              </div>
              {railScanning ? (
                <div className="cloud-scan cloud-rail-scan" role="status" aria-live="polite">
                  <span className="spinner" aria-hidden="true" />
                  <div className="cloud-scan-copy">
                    <p>{scanStatus.message || "Scanning Google Drive…"}</p>
                    <p className="cloud-scan-counts">
                      {scanStatus.scanned.toLocaleString()} seen ·{" "}
                      {scanStatus.indexed.toLocaleString()} indexed ·{" "}
                      {scanStatus.skipped.toLocaleString()} skipped ·{" "}
                      {scanStatus.failed.toLocaleString()} failed
                    </p>
                  </div>
                  {scanStatus.running ? (
                    <Button variant="text" icon="stop" onClick={() => void cancelScan()}>
                      Cancel
                    </Button>
                  ) : null}
                </div>
              ) : null}
            </div>
          ) : (
            <p className="cloud-rail-foot">
              <Icon name="cloud" size={13} />
              <span>Drive not connected</span>
            </p>
          )}
        </aside>

        <section
          className="cloud-main"
          aria-label={showId !== null || mediaId !== null ? "Cloud" : undefined}
          aria-labelledby={
            showId === null && mediaId === null ? "cloud-section-title" : undefined
          }
        >
          {showId === null && mediaId === null ? (
            <header className="cloud-head">
              <div>
                <h1 id="cloud-section-title">{current.label}</h1>
                <p>{current.blurb}</p>
              </div>
            </header>
          ) : null}

          {mediaId !== null ? (
            <CloudDetails key={mediaId} />
          ) : showId !== null ? (
            <CloudShow key={showId} />
          ) : (
            <>
              {active === "home" ? <CloudHome onOpenSettings={() => select("settings")} /> : null}
              {active === "library" ? (
                <CloudLibrary onOpenSettings={() => select("settings")} />
              ) : null}
              {active === "direct-links" ? <CloudDirectLinks /> : null}
              {active === "downloads" ? <CloudDownloads /> : null}
              {active === "settings" ? <CloudSettings /> : null}
            </>
          )}
        </section>
      </div>
    </div>
  );
}
