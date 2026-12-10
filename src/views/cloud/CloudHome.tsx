import { useState, type ReactNode } from "react";
import { Button, EmptyState, Icon, Loading } from "../../components/ui";
import { Row, menuFromKey } from "../../components/media";
import { useCloud } from "../../lib/cloud/store";
import {
  cloudEpisodeCode,
  cloudMediaKind,
  cloudMediaProgress,
  cloudMediaSubtitle,
  isCloudMediaWatched,
  type CloudMedia,
} from "../../lib/cloud/types";
import { CloudDeleteShowModal } from "./CloudDeleteShowModal";
import { CloudMediaMenu } from "./CloudMediaMenu";
import { CloudResumeDialog } from "./CloudResumeDialog";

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
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [deleteShow, setDeleteShow] = useState<CloudMedia | null>(null);
  const percent = cloudMediaProgress(media);
  const watched = isCloudMediaWatched(media);
  return (
    <>
      <button
        type="button"
        className="cloud-poster"
        aria-label={`Open ${media.title}`}
        onClick={() => onOpen(media)}
        onContextMenu={(event) => {
          event.preventDefault();
          setMenu({ x: event.clientX, y: event.clientY });
        }}
        onKeyDown={(event) => {
          const at = menuFromKey(event);
          if (at) setMenu(at);
        }}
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
      {menu ? (
        <CloudMediaMenu
          media={media}
          x={menu.x}
          y={menu.y}
          onClose={() => setMenu(null)}
          onOpen={onOpen}
          onDeleteShow={setDeleteShow}
        />
      ) : null}
      {deleteShow ? (
        <CloudDeleteShowModal show={deleteShow} onClose={() => setDeleteShow(null)} />
      ) : null}
    </>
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
  scrollKey,
  children,
}: {
  title: string;
  hasItems: boolean;
  detail?: ReactNode;
  empty: ReactNode;
  scrollKey?: string | null;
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
    <Row title={title} detail={detail} scrollKey={scrollKey}>
      {children}
    </Row>
  );
}

export function CloudHome({ onOpenSettings }: { onOpenSettings: () => void }) {
  const cloud = useCloud();
  const {
    drive,
    loading,
    error,
    stats,
    recentlyAdded,
    continueWatching,
    library,
    libraryLoading,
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

  const openMedia = (media: CloudMedia) => {
    if (media.mediaType === "tvshow") void cloud.loadShow(media.id, media);
    else void cloud.loadMedia(media.id, media);
  };

  const continueItems = dedupeContinueWatching(continueWatching);
  const recentItems = dedupeRecentlyAdded(recentlyAdded).map((media) => ({
    key: recentCardKey(media),
    media: recentDisplayMedia(media, library),
  }));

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
            scrollKey={recentItems[0]?.key ?? null}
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
              {(stats ? stats.movies + stats.shows : library.length).toLocaleString()} title
              {(stats ? stats.movies + stats.shows : library.length) === 1 ? "" : "s"} indexed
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
