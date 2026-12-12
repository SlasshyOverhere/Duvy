import { useEffect, useRef, useState } from "react";
import {
  Menu,
  MenuContent,
  MenuItem,
  MenuItemIcon,
  MenuSeparator,
  MenuTrigger,
} from "@ui-sdk/react/menu";
import { Tabs, TabsIndicator, TabsList, TabsTab, TabsTabIcon } from "@ui-sdk/react/tabs";
import { Button, Icon, type IconName } from "../../components/ui";
import { useCloud } from "../../lib/cloud/store";
import { useApp } from "../../lib/store";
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
    label: "Configure",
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
  const [bellOpen, setBellOpen] = useState(false);
  const bellRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!bellOpen) return;
    const onPointer = (event: PointerEvent) => {
      if (!bellRef.current?.contains(event.target as Node)) setBellOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setBellOpen(false);
    };
    window.addEventListener("pointerdown", onPointer, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("pointerdown", onPointer, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [bellOpen]);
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
    disconnect,
    notifications,
    unreadNotifications,
    loadNotifications,
    markNotificationsRead,
    showId,
    mediaId,
    closeShow,
    closeMedia,
    error,
    refreshLibrary,
    loadFolders,
  } = useCloud();

  const acctEmail = account?.email ?? drive.email ?? "Google Drive";
  const acctInitial = (acctEmail.trim()[0] ?? "G").toUpperCase();
  // scanBusy already excludes silent background polls.
  const scanning = scanBusy;
  const plural = (value: number, word: string) =>
    `${value.toLocaleString()} ${word}${value === 1 ? "" : "s"}`;
  const statsLine = [
    stats.movies > 0 ? plural(stats.movies, "movie") : null,
    stats.shows > 0 ? plural(stats.shows, "show") : null,
    stats.episodes > 0 ? plural(stats.episodes, "episode") : null,
    stats.bytes > 0 ? `${formatBytes(stats.bytes)} indexed` : null,
    account && account.storageTotal > 0
      ? `${formatBytes(account.storageUsed)} of ${formatBytes(account.storageTotal)} Drive space used`
      : null,
  ]
    .filter((part): part is string => part !== null)
    .join(" · ");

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
  const { confirm } = useApp();

  const disconnectDrive = async () => {
    const ok = await confirm({
      title: "Disconnect Google Drive?",
      body: "Cloud stops scanning and streaming your Drive until you connect again. Indexed media stays on this machine.",
      confirmLabel: "Disconnect",
      danger: true,
    });
    if (ok) await disconnect();
  };

  return (
    <div className="cloud">
      <div className="cloud-frame">
        <section
          className="cloud-main"
          aria-label={showId !== null || mediaId !== null ? "Cloud" : undefined}
          aria-labelledby={
            showId === null && mediaId === null ? "cloud-section-title" : undefined
          }
        >
          {showId === null && mediaId === null ? (
            <header className="cloud-head cloud-head-top">
              <div>
                <h1 id="cloud-section-title">{current.label}</h1>
                <p>{current.blurb}</p>
                {drive.connected && statsLine ? (
                  <p className="cloud-head-stats">{statsLine}</p>
                ) : null}
              </div>
              {drive.connected ? (
                <div className="cloud-head-actions">
                  <div className="cloud-bell-wrap" ref={bellRef}>
                    <button
                      type="button"
                      className="cloud-bell-btn"
                      aria-label={
                        unreadNotifications > 0
                          ? `Notifications, ${unreadNotifications} unread`
                          : "Notifications"
                      }
                      aria-expanded={bellOpen}
                      aria-controls={bellOpen ? "cloud-notif-panel" : undefined}
                      onClick={() => {
                        setBellOpen((open) => !open);
                        void loadNotifications();
                      }}
                    >
                      <Icon name="bell" size={17} />
                      {unreadNotifications > 0 ? (
                        <span className="cloud-bell-badge" aria-hidden="true">
                          {unreadNotifications}
                        </span>
                      ) : null}
                    </button>
                    {bellOpen ? (
                      <div
                        className="cloud-bell-panel"
                        id="cloud-notif-panel"
                        role="dialog"
                        aria-label="Notifications"
                      >
                        <div className="cloud-bell-head">
                          <p className="cloud-bell-title">Notifications</p>
                          {unreadNotifications > 0 ? (
                            <Button
                              variant="text"
                              onClick={() => void markNotificationsRead()}
                            >
                              Mark all read
                            </Button>
                          ) : null}
                        </div>
                        {notifications.length === 0 ? (
                          <p className="cloud-hint">
                            No notifications yet. Background indexing results will appear here.
                          </p>
                        ) : (
                          <ul className="cloud-notif-list">
                            {notifications.slice(0, 20).map((note) => (
                              <li
                                key={note.id}
                                className={`cloud-notif${note.isRead ? "" : " is-unread"}`}
                              >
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
                                {!note.isRead ? (
                                  <>
                                    <span className="cloud-notif-dot" aria-hidden="true" />
                                    <span className="sr-only">unread</span>
                                  </>
                                ) : null}
                              </li>
                            ))}
                          </ul>
                        )}
                      </div>
                    ) : null}
                  </div>
                  <div className="cloud-acct-chip">
                  <Menu
                    onAction={(value) => {
                      if (value === "manage") select("settings");
                      if (value === "disconnect") void disconnectDrive();
                    }}
                  >
                    <MenuTrigger className="cloud-acct-trigger" aria-label="Google Drive account">
                      <span className="cloud-avatar" aria-hidden="true">
                        {acctInitial}
                      </span>
                      <span className="cloud-acct-email-text">{acctEmail}</span>
                      <span className="cloud-acct-chev" aria-hidden="true">
                        <Icon name="chevron" size={13} />
                      </span>
                    </MenuTrigger>
                    <MenuContent className="cloud-acct-menu" align="end" sideOffset={8}>
                      <div className="cloud-acct-menu-head">
                        <p className="cloud-acct-menu-email">{acctEmail}</p>
                        {account && account.storageTotal > 0 ? (
                          <p className="cloud-acct-menu-sub">
                            {formatBytes(account.storageUsed)} of{" "}
                            {formatBytes(account.storageTotal)} used
                          </p>
                        ) : null}
                      </div>
                      <MenuSeparator className="cloud-acct-menu-sep" />
                      <MenuItem value="manage" className="cloud-acct-menu-item">
                        <MenuItemIcon>
                          <Icon name="settings" size={14} />
                        </MenuItemIcon>
                        Configure folders &amp; settings
                      </MenuItem>
                      <MenuSeparator className="cloud-acct-menu-sep" />
                      <MenuItem value="disconnect" destructive className="cloud-acct-menu-item">
                        <MenuItemIcon>
                          <Icon name="x" size={14} />
                        </MenuItemIcon>
                        Disconnect Drive
                      </MenuItem>
                    </MenuContent>
                  </Menu>
                  <Button
                    variant="primary"
                    icon="refresh"
                    onClick={() => void scanAll()}
                    disabled={scanning || folders.length === 0}
                    title={folders.length === 0 ? "Add a Drive folder in Settings first" : undefined}
                  >
                    {scanning ? "Scanning…" : "Scan"}
                  </Button>
                  </div>
                </div>
              ) : (
                <Button variant="text" icon="cloud" onClick={() => select("settings")}>
                  Connect Drive
                </Button>
              )}
            </header>
          ) : null}

          <Tabs
            value={active}
            onValueChange={(next) => {
              if (next) select(next as CloudSection);
            }}
          >
            <TabsList aria-label="Cloud sections" className="cloud-pills">
              {SECTIONS.map((item) => (
                <TabsTab key={item.id} value={item.id} className="cloud-pill">
                  <TabsTabIcon>
                    <Icon name={item.icon} size={14} />
                  </TabsTabIcon>
                  <span>{item.label}</span>
                </TabsTab>
              ))}
              <TabsIndicator className="cloud-pill-indicator" />
            </TabsList>
          </Tabs>

          {error ? (
            <div className="cloud-banner" role="alert">
              <Icon name="alert" size={16} />
              <p>{error}</p>
              <Button
                variant="text"
                onClick={() => {
                  void refreshLibrary();
                  void loadFolders();
                }}
              >
                Retry
              </Button>
            </div>
          ) : null}

          {scanning ? (
            <div className="cloud-scan cloud-top-scan" role="status" aria-live="polite">
              <span className="spinner" aria-hidden="true" />
              <div className="cloud-scan-copy">
                <p title={scanStatus.message || undefined}>
                  {scanStatus.message || "Scanning Google Drive…"}
                </p>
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
