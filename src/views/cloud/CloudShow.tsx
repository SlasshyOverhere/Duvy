import { useMemo, useState } from "react";
import {
  Button,
  ContextMenu,
  EmptyState,
  Icon,
  IconButton,
  Loading,
  type ContextAction,
} from "../../components/ui";
import { menuFromKey } from "../../components/media";
import { openExternal } from "../../lib/bridge";
import { useCloud } from "../../lib/cloud/store";
import {
  cloudEpisodeCode,
  cloudMediaProgress,
  isCloudMediaWatched,
  preparePercent,
  type CloudMedia,
  type CloudPrepareState,
} from "../../lib/cloud/types";
import { formatTime } from "../../lib/format";
import { useApp } from "../../lib/store";
import { CloudResumeDialog } from "./CloudResumeDialog";

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value >= 100 || unit === 0 ? Math.round(value) : value.toFixed(1)} ${units[unit]}`;
}

/** The line above a preparation meter. */
function prepareLabel(state: CloudPrepareState): string {
  if (state.phase === "ready") return "Starting…";
  if (state.phase === "cancelled") return "Cancelled";
  if (state.phase === "extracting") return "Extracting…";
  const percent = preparePercent(state);
  return percent !== null ? `Preparing ${percent}%` : "Preparing…";
}

function EpisodeRow({ episode }: { episode: CloudMedia }) {
  const {
    loadMedia,
    markComplete,
    clearProgress,
    isPending,
    playMedia,
    playingId,
    prepare,
    cancelPrepare,
    deleteFromDrive,
  } = useCloud();
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [failed, setFailed] = useState(false);

  const code = cloudEpisodeCode(episode) || `E${episode.episodeNumber ?? "?"}`;
  const title = episode.episodeTitle || episode.title;
  const percent = cloudMediaProgress(episode);
  const watched = isCloudMediaWatched(episode);
  const pending = isPending(episode.id);
  const still = episode.stillPath;
  const duration = episode.durationSeconds ?? 0;
  const prep = prepare.get(episode.id) ?? null;
  const prepPercent = prep ? preparePercent(prep) : null;
  const preparing = prep !== null || playingId === episode.id;
  const starting = playingId !== null || prep !== null;
  const playLabel = watched ? "Play again" : percent > 0 ? "Resume" : "Play";

  const actions: ContextAction[] = [
    {
      label: preparing ? "Preparing…" : playLabel,
      icon: "play",
      disabled: starting,
      onSelect: () => void playMedia(episode),
    },
    {
      label: "Open details",
      icon: "info",
      onSelect: () => void loadMedia(episode.id, episode),
    },
    {
      label: watched ? "Mark as unwatched" : "Mark as watched",
      icon: watched ? "x" : "check",
      disabled: pending,
      onSelect: () => void markComplete(episode.id, !watched),
    },
  ];
  if (percent > 0) {
    actions.push(
      {
        label: "Play from start",
        icon: "refresh",
        disabled: starting,
        onSelect: () => void playMedia(episode, true),
      },
      {
        label: "Clear progress",
        icon: "trash",
        disabled: pending,
        onSelect: () => void clearProgress(episode.id),
      },
    );
  }
  if (episode.cloudFileId) {
    actions.push({
      label: "Delete from Drive",
      icon: "trash",
      danger: true,
      disabled: pending,
      onSelect: () => void deleteFromDrive(episode),
    });
  }

  return (
    <article
      className="cloud-ep"
      onContextMenu={(event) => {
        event.preventDefault();
        setMenu({ x: event.clientX, y: event.clientY });
      }}
    >
      <button
        type="button"
        className="cloud-ep-main"
        aria-label={`Open ${code} ${title}`}
        onClick={() => void loadMedia(episode.id, episode)}
        onKeyDown={(event) => {
          const at = menuFromKey(event);
          if (at) setMenu(at);
        }}
      >
        <span className="cloud-ep-still">
          {still && !failed ? (
            <img
              src={still}
              alt=""
              loading="lazy"
              decoding="async"
              onError={() => setFailed(true)}
            />
          ) : (
            <span className="cloud-art-fallback" aria-hidden="true">
              {episode.episodeNumber ?? "•"}
            </span>
          )}
          {watched ? (
            <span className="cloud-ep-done" aria-hidden="true">
              <Icon name="check" size={11} />
            </span>
          ) : null}
        </span>

        <span className="cloud-ep-copy">
          <span className="cloud-ep-top">
            <span className="cloud-ep-code">{code}</span>
            <span className="cloud-ep-title">{title}</span>
          </span>
          {episode.overview ? (
            <span className="cloud-ep-overview">{episode.overview}</span>
          ) : null}
          <span className="cloud-ep-meta">
            {watched ? (
              <span className="cloud-watched">Watched</span>
            ) : percent > 0 ? (
              `${percent}% · ${formatTime(episode.resumePositionSeconds)}${
                duration > 0 ? ` of ${formatTime(duration)}` : ""
              }`
            ) : (
              "Not started"
            )}
            {duration > 0 && percent === 0 ? ` · ${formatTime(duration, duration >= 3600)}` : ""}
            {episode.fileSizeBytes ? ` · ${formatBytes(episode.fileSizeBytes)}` : ""}
          </span>
          {percent > 0 && !watched ? (
            <span
              className="cloud-meter"
              role="progressbar"
              aria-label={`${title} progress`}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={percent}
            >
              <span style={{ width: `${percent}%` }} />
            </span>
          ) : null}
        </span>
      </button>

      {prep ? (
        <div className="cloud-prepare" role="group" aria-label={`Preparing ${code} ${title}`}>
          <span className="cloud-prepare-copy">
            <span className="cloud-prepare-label">{prepareLabel(prep)}</span>
            {prepPercent !== null ? (
              <span
                className="cloud-meter"
                role="progressbar"
                aria-label={`${title} preparation`}
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={prepPercent}
              >
                <span style={{ width: `${prepPercent}%` }} />
              </span>
            ) : null}
          </span>
          {prep.phase === "downloading" || prep.phase === "extracting" ? (
            <button
              type="button"
              className="cloud-prepare-cancel"
              onClick={() => void cancelPrepare(episode.id)}
              aria-label={`Cancel preparing ${code} ${title}`}
            >
              Cancel
            </button>
          ) : null}
        </div>
      ) : (
        <button
          type="button"
          className="cloud-ep-play"
          disabled={starting}
          onClick={() => void playMedia(episode)}
          aria-label={`${playLabel} ${code} ${title}`}
        >
          {preparing ? (
            <span className="spinner" aria-hidden="true" />
          ) : (
            <Icon name="play" size={14} />
          )}
          <span>{preparing ? "Preparing…" : playLabel}</span>
        </button>
      )}

      <IconButton
        className="cloud-ep-more"
        icon="more"
        label={`More options for ${title}`}
        disabled={pending}
        onClick={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          setMenu({ x: box.left, y: box.bottom + 8 });
        }}
      />

      {menu ? (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          title={title}
          actions={actions}
          onClose={() => setMenu(null)}
        />
      ) : null}
    </article>
  );
}

export function CloudShow() {
  const cloud = useCloud();
  const { notify } = useApp();
  const {
    showId,
    selectedShow,
    showEpisodes,
    showLoading,
    scanBusy,
    scanAll,
    refreshSeries,
    closeShow,
    loadShow,
    error,
  } = cloud;
  const [refreshing, setRefreshing] = useState(false);
  const [posterFailed, setPosterFailed] = useState(false);

  const seasons = useMemo(() => {
    const map = new Map<number, CloudMedia[]>();
    for (const episode of showEpisodes) {
      const season = episode.seasonNumber ?? 1;
      const list = map.get(season) ?? [];
      list.push(episode);
      map.set(season, list);
    }
    return [...map.entries()]
      .sort((a, b) => a[0] - b[0])
      .map(([number, episodes]) => ({
        number,
        episodes: [...episodes].sort(
          (a, b) => (a.episodeNumber ?? 0) - (b.episodeNumber ?? 0),
        ),
      }));
  }, [showEpisodes]);

  if (showId === null) return null;

  const refresh = async () => {
    if (refreshing || showId === null) return;
    setRefreshing(true);
    const ok = await refreshSeries(showId);
    setRefreshing(false);
    notify(
      ok ? "Series metadata refreshed" : "Could not refresh the series",
      ok ? "success" : "error",
    );
  };

  const openTmdb = async () => {
    if (!selectedShow?.tmdbId) return;
    try {
      await openExternal(`https://www.themoviedb.org/tv/${selectedShow.tmdbId}`);
    } catch {
      notify("Could not open TMDB.", "error");
    }
  };

  const watchedCount = showEpisodes.filter(isCloudMediaWatched).length;

  return (
    <div className="cloud-show">
      <button type="button" className="cloud-back" onClick={closeShow}>
        <Icon name="back" size={15} />
        Back
      </button>

      {selectedShow ? (
        <header className="cloud-show-head">
          <span className="cloud-show-art">
            {selectedShow.posterPath && !posterFailed ? (
              <img
                src={selectedShow.posterPath}
                alt=""
                loading="lazy"
                decoding="async"
                onError={() => setPosterFailed(true)}
              />
            ) : (
              <span className="cloud-art-fallback" aria-hidden="true">
                {selectedShow.title.slice(0, 2).toUpperCase()}
              </span>
            )}
          </span>
          <div className="cloud-show-copy">
            <h2>{selectedShow.title}</h2>
            <p className="cloud-show-meta">
              {[
                "Series",
                selectedShow.year,
                seasons.length
                  ? `${seasons.length} season${seasons.length === 1 ? "" : "s"}`
                  : null,
                showEpisodes.length
                  ? `${showEpisodes.length} episode${showEpisodes.length === 1 ? "" : "s"}${
                      watchedCount ? ` · ${watchedCount} watched` : ""
                    }`
                  : null,
              ]
                .filter(Boolean)
                .join(" · ")}
            </p>
            {selectedShow.overview ? (
              <p className="cloud-show-overview">{selectedShow.overview}</p>
            ) : null}
            <div className="cloud-show-actions">
              <Button
                icon="refresh"
                onClick={() => void refresh()}
                disabled={refreshing || showLoading}
              >
                {refreshing ? "Refreshing…" : "Refresh metadata"}
              </Button>
              {selectedShow.tmdbId ? (
                <Button variant="text" icon="external" onClick={() => void openTmdb()}>
                  View on TMDB
                </Button>
              ) : null}
            </div>
          </div>
        </header>
      ) : showLoading ? (
        <Loading variant="detail" label="Loading that show" />
      ) : (
        <EmptyState
          icon="info"
          title="Could not load that show"
          body={error ?? "This series is no longer in Cloud."}
          action={
            <Button variant="primary" icon="refresh" onClick={() => void loadShow(showId)}>
              Try again
            </Button>
          }
        />
      )}

      {showLoading && showEpisodes.length === 0 ? (
        <Loading variant="list" label="Loading episodes" count={4} />
      ) : seasons.length === 0 && error ? (
        <EmptyState
          icon="info"
          title="Could not load those episodes"
          body={error}
          action={
            <Button variant="primary" icon="refresh" onClick={() => void loadShow(showId)}>
              Try again
            </Button>
          }
        />
      ) : seasons.length === 0 ? (
        <EmptyState
          icon="episodes"
          title="No episodes indexed yet"
          body="This series has no episode rows in Cloud. Scan the Drive folder that holds it, then come back."
          action={
            <Button
              variant="primary"
              icon="refresh"
              onClick={() => void scanAll()}
              disabled={scanBusy}
            >
              {scanBusy ? "Scanning…" : "Scan now"}
            </Button>
          }
        />
      ) : (
        seasons.map((season) => {
          const watched = season.episodes.filter(isCloudMediaWatched).length;
          return (
            <section
              className="cloud-season"
              key={season.number}
              aria-labelledby={`cloud-season-${season.number}`}
            >
              <header className="cloud-season-head">
                <h3 id={`cloud-season-${season.number}`}>Season {season.number}</h3>
                <span className="cloud-season-count">
                  {season.episodes.length} episode{season.episodes.length === 1 ? "" : "s"}
                  {watched ? ` · ${watched} watched` : ""}
                </span>
              </header>
              <div className="cloud-ep-list">
                {season.episodes.map((episode) => (
                  <EpisodeRow key={episode.id} episode={episode} />
                ))}
              </div>
            </section>
          );
        })
      )}

      <CloudResumeDialog />
    </div>
  );
}
