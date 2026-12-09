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
  const words = name
    .split(/\s+/)
    .map((word) => word.replace(/[^\p{L}\p{N}]/gu, ""))
    .filter(Boolean);
  if (words.length >= 2) return `${words[0][0]}${words[1][0]}`.toUpperCase();
  return (words[0] ?? "").slice(0, 2).toUpperCase();
}

/** One card per show in Continue watching: episodes collapse onto their series. */
function dedupeContinueWatching(rows: CloudMedia[]): CloudMedia[] {
  const seen = new Set<number>();
  return rows.filter((row) => {
    const key = row.parentId ?? row.id;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

function recentCardKey(row: CloudMedia): string {
  if (row.parentId != null) return `show:${row.parentId}`;
  if (row.mediaType === "tvshow") return `show:${row.id}`;
  return `self:${row.id}`;
}

/** Recently added is one card per movie/show; orphan episodes never render. */
function dedupeRecentlyAdded(rows: CloudMedia[]): CloudMedia[] {
  const seen = new Set<string>();
  return rows.filter((row) => {
    if (row.mediaType === "tvepisode" && row.parentId == null) return false;
    const key = recentCardKey(row);
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

/**
 * An episode row stands in for its show: show title, poster and meta, and a
 * tvshow shape so clicking it opens the series instead of one episode.
 */
function recentDisplayMedia(media: CloudMedia, library: CloudMedia[]): CloudMedia {
  if (media.mediaType !== "tvepisode" || media.parentId == null) return media;
  const show = library.find(
    (item) => item.id === media.parentId && item.mediaType === "tvshow",
  );
  const titleWord = media.title.trim();
  const titleIsCode = /^S\d+E\d+$/i.test(titleWord);
  const title =
    show?.title?.trim() ||
    (titleIsCode ? "" : titleWord) ||
    media.episodeTitle?.trim() ||
    "Series";
  return {
    ...media,
    id: media.parentId,
    mediaType: "tvshow",
    title,
    year: show?.year ?? media.year,
    posterPath: show?.posterPath ?? media.posterPath,
    seasonNumber: null,
    episodeNumber: null,
    episodeTitle: null,
  };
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

  const continueItems = dedupeContinueWatching(continueWatching);
  const recentItems = dedupeRecentlyAdded(recentlyAdded).map((media) => ({
    key: recentCardKey(media),
    media: recentDisplayMedia(media, library),
  }));

  const email = account?.email ?? drive.email ?? "Google Drive";
  const plural = (value: number, word: string) =>
    `${value.toLocaleString()} ${word}${value === 1 ? "" : "s"}`;
  const statParts = [
    stats.movies > 0 ? plural(stats.movies, "movie") : null,
    stats.shows > 0 ? plural(stats.shows, "show") : null,
    stats.episodes > 0 ? plural(stats.episodes, "episode") : null,
    stats.bytes > 0 ? `${formatBytes(stats.bytes)} indexed` : null,
  ].filter((part): part is string => part !== null);
  const statsLine =
    statParts.length > 0 ? statParts.join(" · ") : "Nothing indexed yet";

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
        <div className="cloud-pulse-main">
          <div className="cloud-pulse-account">
            <h2 id="cloud-pulse-title" className="cloud-pulse-email" title={email}>
              <Icon name="cloud" size={16} />
              <span>{email}</span>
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
          <p className="cloud-pulse-stats">{statsLine}</p>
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
        </div>

        {folders.length === 0 ? (
          <p className="cloud-pulse-note">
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

      {libraryLoading && library.length === 0 && recentItems.length === 0 ? (
        <Loading variant="rows" label="Loading your Cloud library" />
      ) : (
        <>
          <MediaRow
            title="Continue watching"
            hasItems={continueItems.length > 0}
            detail={
              <span className="row-detail">{continueItems.length} in progress</span>
            }
            empty="Nothing in progress. Resume points show up here once you start watching."
          >
            {continueItems.map((entry) => (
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
            hasItems={recentItems.length > 0}
            detail={<span className="row-detail">Newest first</span>}
            empty="Nothing indexed yet. Scan a Drive folder and its videos appear here."
          >
            {recentItems.map(({ key, media }) => (
              <PosterCard key={key} media={media} onOpen={openMedia} />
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
