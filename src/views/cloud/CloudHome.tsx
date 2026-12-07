import { useState, type ReactNode } from "react";
import { Button, EmptyState, Icon, Loading } from "../../components/ui";
import { Row } from "../../components/media";
import { useCloud } from "../../lib/cloud/store";
import {
  cloudEpisodeCode,
  cloudMediaKind,
  cloudMediaProgress,
  cloudMediaSubtitle,
  isCloudMediaWatched,
  type CloudMedia,
} from "../../lib/cloud/types";
import { CloudResumeDialog } from "./CloudResumeDialog";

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

function initials(name: string): string {
  return name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((word) => word[0]?.toUpperCase() ?? "")
    .join("");
}

/** Artwork that falls back to a flat tonal block with initials, never a torn icon. */
function Artwork({
  src,
  label,
  className,
  children,
}: {
  src: string | null | undefined;
  label: string;
  className: string;
  children?: ReactNode;
}) {
  const [failed, setFailed] = useState(false);
  const show = Boolean(src) && !failed;
  return (
    <span className={className}>
      {show ? (
        <img
          src={src as string}
          alt=""
          loading="lazy"
          decoding="async"
          onError={() => setFailed(true)}
        />
      ) : (
        <span className="cloud-art-fallback" aria-hidden="true">
          {initials(label)}
        </span>
      )}
      {children}
    </span>
  );
}

function ContinueCard({
  entry,
  busy,
  onPlay,
}: {
  entry: CloudMedia;
  busy: boolean;
  onPlay: (media: CloudMedia) => void;
}) {
  const percent = cloudMediaProgress(entry);
  const code = cloudEpisodeCode(entry);
  const label = entry.episodeTitle || entry.title;
  const sub = [code, percent > 0 ? `${percent}% watched` : cloudMediaKind(entry)]
    .filter(Boolean)
    .join(" · ");
  return (
    <button
      type="button"
      className="cloud-continue"
      disabled={busy}
      aria-label={`Resume ${label}${code ? `, ${code}` : ""}${percent > 0 ? `, ${percent}% watched` : ""}`}
      onClick={() => onPlay(entry)}
    >
      <Artwork src={entry.stillPath || entry.posterPath} label={label} className="cloud-continue-art">
        {percent > 0 ? (
          <span className="cloud-continue-bar" aria-hidden="true">
            <span style={{ width: `${percent}%` }} />
          </span>
        ) : null}
        <span className="cloud-continue-play" aria-hidden="true">
          <Icon name="play" size={15} />
        </span>
      </Artwork>
      <span className="cloud-continue-copy">
        <span className="cloud-continue-title">{label}</span>
        <span className="cloud-continue-sub">{sub}</span>
      </span>
    </button>
  );
}

function PosterCard({
  media,
  onOpen,
}: {
  media: CloudMedia;
  onOpen: (media: CloudMedia) => void;
}) {
  const percent = cloudMediaProgress(media);
  const watched = isCloudMediaWatched(media);
  return (
    <button
      type="button"
      className="cloud-poster"
      aria-label={`Open ${media.title}`}
      onClick={() => onOpen(media)}
    >
      <Artwork src={media.posterPath} label={media.title} className="cloud-poster-art">
        {percent > 0 && !watched ? (
          <span className="cloud-poster-bar" aria-hidden="true">
            <span style={{ width: `${percent}%` }} />
          </span>
        ) : null}
      </Artwork>
      <span className="cloud-poster-name">{media.title}</span>
      <span className="cloud-poster-meta">{cloudMediaSubtitle(media)}</span>
    </button>
  );
}

function RowEmpty({ children }: { children: ReactNode }) {
  return <p className="cloud-row-empty">{children}</p>;
}

/** A Row with items, or a plain heading and one line when there is nothing. */
function MediaRow({
  title,
  hasItems,
  detail,
  empty,
  children,
}: {
  title: string;
  hasItems: boolean;
  detail?: ReactNode;
  empty: ReactNode;
  children: ReactNode;
}) {
  if (!hasItems) {
    return (
      <section className="cloud-row-section">
        <h2>{title}</h2>
        <RowEmpty>{empty}</RowEmpty>
      </section>
    );
  }
  return (
    <Row title={title} detail={detail}>
      {children}
    </Row>
  );
}

export function CloudHome({ onOpenSettings }: { onOpenSettings: () => void }) {
  const cloud = useCloud();
  const {
    drive,
    account,
    loading,
    error,
    stats,
    scanStatus,
    scanBusy,
    recentlyAdded,
    continueWatching,
    folders,
    library,
    libraryLoading,
    scanAll,
    cancelScan,
    playMedia,
    playingId,
  } = cloud;

  if (loading) {
    return <Loading variant="list" label="Checking Google Drive" count={2} />;
  }

  if (!drive.connected) {
    return (
      <div className="cloud-home">
        {error ? (
          <div className="cloud-notice is-error" role="alert">
            <Icon name="alert" size={15} />
            <span>{error}</span>
          </div>
        ) : null}
        <EmptyState
          icon="cloud"
          title="Cloud is your Drive library, inside Duvy"
          body="Connect Google Drive and Cloud indexes the videos and archives you already keep there, then plays them with Duvy's own player. Nothing is uploaded or moved, and the Drive token stays in the OS keyring."
          action={
            <Button variant="primary" icon="settings" onClick={onOpenSettings}>
              Open Cloud settings
            </Button>
          }
        />
      </div>
    );
  }

  const used = account?.storageUsed ?? 0;
  const total = account?.storageTotal ?? 0;
  const storagePercent = total > 0 ? Math.min(100, Math.round((used / total) * 100)) : null;
  const scanning = scanStatus.running || scanBusy;

  const openMedia = (media: CloudMedia) => {
    if (media.mediaType === "tvshow") void cloud.loadShow(media.id, media);
    else void cloud.loadMedia(media.id, media);
  };

  const counts = [
    { label: "Movies", value: stats.movies.toLocaleString() },
    { label: "Shows", value: stats.shows.toLocaleString() },
    { label: "Episodes", value: stats.episodes.toLocaleString() },
    { label: "On Drive", value: formatBytes(stats.bytes) },
  ];

  return (
    <div className="cloud-home">
      {error ? (
        <div className="cloud-notice is-error" role="alert">
          <Icon name="alert" size={15} />
          <span>{error}</span>
          <Button variant="text" onClick={() => void cloud.refresh()}>
            Try again
          </Button>
        </div>
      ) : null}

      <section className="cloud-pulse" aria-labelledby="cloud-pulse-title">
        <header className="cloud-pulse-head">
          <div className="cloud-pulse-copy">
            <h2 id="cloud-pulse-title">
              <Icon name="cloud" size={16} />
              {account?.email ?? drive.email ?? "Google Drive"}
            </h2>
            {storagePercent !== null ? (
              <div className="cloud-pulse-storage">
                <span>
                  {formatBytes(used)} of {formatBytes(total)} used
                </span>
                <div
                  className="cloud-meter"
                  role="progressbar"
                  aria-label="Google Drive storage used"
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={storagePercent}
                >
                  <span style={{ width: `${storagePercent}%` }} />
                </div>
              </div>
            ) : (
              <p className="cloud-pulse-sub">Connected account</p>
            )}
          </div>
          <div className="cloud-pulse-actions">
            <Button
              variant="primary"
              icon="refresh"
              onClick={() => void scanAll()}
              disabled={scanning || folders.length === 0}
              title={folders.length === 0 ? "Add a Drive folder in Manage first" : undefined}
            >
              {scanning ? "Scanning…" : "Scan now"}
            </Button>
            <Button variant="text" icon="settings" onClick={onOpenSettings}>
              Manage
            </Button>
          </div>
        </header>

        <dl className="cloud-stats">
          {counts.map((item) => (
            <div className="cloud-stat" key={item.label}>
              <dt>{item.label}</dt>
              <dd>{item.value}</dd>
            </div>
          ))}
        </dl>

        {folders.length === 0 ? (
          <p className="cloud-pulse-sub">
            No Drive folders tracked yet. Add one in Manage, then scan it.
          </p>
        ) : null}

        {scanning ? (
          <div className="cloud-scan" role="status" aria-live="polite">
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
      </section>

      {libraryLoading && library.length === 0 && recentlyAdded.length === 0 ? (
        <Loading variant="rows" label="Loading your Cloud library" />
      ) : (
        <>
          <MediaRow
            title="Continue watching"
            hasItems={continueWatching.length > 0}
            detail={
              <span className="row-detail">{continueWatching.length} in progress</span>
            }
            empty="Nothing in progress. Resume points show up here once you start watching."
          >
            {continueWatching.map((entry) => (
              <ContinueCard
                key={entry.id}
                entry={entry}
                busy={playingId !== null}
                onPlay={(media) => void playMedia(media)}
              />
            ))}
          </MediaRow>

          <MediaRow
            title="Recently added"
            hasItems={recentlyAdded.length > 0}
            detail={<span className="row-detail">Newest first</span>}
            empty="Nothing indexed yet. Scan a Drive folder and its videos appear here."
          >
            {recentlyAdded.map((media) => (
              <PosterCard key={media.id} media={media} onOpen={openMedia} />
            ))}
          </MediaRow>

          <section className="cloud-home-foot" aria-label="Library shortcuts">
            <p className="cloud-home-note">
              {library.length.toLocaleString()} title{library.length === 1 ? "" : "s"} indexed
            </p>
            <Button variant="text" icon="library" onClick={() => void cloud.refreshLibrary()}>
              Refresh library
            </Button>
          </section>
        </>
      )}

      <CloudResumeDialog />
    </div>
  );
}
