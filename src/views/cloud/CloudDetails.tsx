import { useEffect, useState, type FormEvent } from "react";
import { Button, EmptyState, Icon, Loading } from "../../components/ui";
import { openExternal } from "../../lib/bridge";
import { useCloud } from "../../lib/cloud/store";
import {
  cloudEpisodeCode,
  cloudMediaKind,
  cloudMediaProgress,
  isCloudMediaWatched,
  preparePercent,
  type CloudPrepareState,
} from "../../lib/cloud/types";
import { useApp } from "../../lib/store";
import { formatTime } from "../../lib/format";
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

/** "1h 32m" for a runtime; empty when the duration is unknown. */
function runtime(seconds: number): string {
  if (!(seconds > 0)) return "";
  const total = Math.round(seconds / 60);
  const hours = Math.floor(total / 60);
  const minutes = total % 60;
  if (!hours) return `${minutes}m`;
  return minutes ? `${hours}h ${minutes}m` : `${hours}h`;
}

function day(ms: number | null | undefined): string {
  if (!ms) return "";
  return new Date(ms).toLocaleDateString(undefined, {
    year: "numeric",
    month: "short",
    day: "numeric",
  });
}

/** The line above a preparation meter. */
function prepareLabel(state: CloudPrepareState): string {
  if (state.phase === "ready") return "Starting…";
  if (state.phase === "cancelled") return "Cancelled";
  if (state.phase === "extracting") return "Extracting…";
  const percent = preparePercent(state);
  return percent !== null ? `Preparing ${percent}%` : "Preparing…";
}

/** The last number in a pasted TMDB id or URL; 0 when there is none. */
function parseTmdbId(value: string): number {
  const groups = value.match(/\d+/g);
  if (!groups || groups.length === 0) return 0;
  const parsed = Number(groups[groups.length - 1]);
  return Number.isSafeInteger(parsed) && parsed > 0 ? parsed : 0;
}

export function CloudDetails() {
  const cloud = useCloud();
  const { notify } = useApp();
  const {
    mediaId,
    selectedMedia,
    mediaLoading,
    showId,
    closeMedia,
    loadShow,
    fixMatch,
    refreshSeries,
    markComplete,
    clearProgress,
    isPending,
    playMedia,
    playingId,
    prepare,
    cancelPrepare,
  } = cloud;

  const [tmdb, setTmdb] = useState("");
  const [fixing, setFixing] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [artFailed, setArtFailed] = useState(false);

  const mediaKey = selectedMedia?.id ?? null;
  const mediaTmdb = selectedMedia?.tmdbId ?? null;

  // A different title (or fresh metadata) reseeds the match form.
  useEffect(() => {
    setTmdb(mediaTmdb ? String(mediaTmdb) : "");
    setArtFailed(false);
  }, [mediaKey, mediaTmdb]);

  if (mediaId === null) return null;

  const back = (
    <button type="button" className="cloud-back" onClick={closeMedia}>
      <Icon name="back" size={15} />
      {showId !== null ? "Back to series" : "Back"}
    </button>
  );

  if (!selectedMedia) {
    return (
      <div className="cloud-details">
        {back}
        {mediaLoading ? (
          <Loading variant="detail" label="Loading that title" />
        ) : cloud.error ? (
          <EmptyState
            icon="info"
            title="Could not load that title"
            body={cloud.error}
            action={
              <Button variant="primary" icon="refresh" onClick={() => void cloud.loadMedia(mediaId)}>
                Try again
              </Button>
            }
          />
        ) : (
          <EmptyState
            icon="info"
            title="That title is no longer in Cloud"
            body="It may have been removed from Drive or rescanned away. Go back and refresh the library."
          />
        )}
      </div>
    );
  }

  const media = selectedMedia;
  const percent = cloudMediaProgress(media);
  const watched = isCloudMediaWatched(media);
  const pending = isPending(media.id);
  const prep = prepare.get(media.id) ?? null;
  const prepPercent = prep ? preparePercent(prep) : null;
  const code = cloudEpisodeCode(media);
  const duration = media.durationSeconds ?? 0;
  const tmdbId = parseTmdbId(tmdb);
  const still = media.stillPath;
  const art = still || media.posterPath;
  const title = media.episodeTitle || media.title;
  // The backend matches movies and shows only; an episode is matched through
  // its series.
  const matchTarget = media.mediaType === "tvepisode" ? media.parentId ?? null : media.id;
  const matchType = media.mediaType === "movie" ? "movie" : "tv";

  const applyMatch = async (event: FormEvent) => {
    event.preventDefault();
    if (!(tmdbId > 0) || fixing || matchTarget === null) return;
    setFixing(true);
    const ok = await fixMatch(matchTarget, tmdbId, matchType);
    setFixing(false);
    notify(
      ok ? "Match applied, metadata refreshed" : "Could not apply that match",
      ok ? "success" : "error",
    );
  };

  const canRefresh =
    Boolean(media.parentId) ||
    (media.mediaType !== "tvepisode" && Boolean(media.tmdbId));
  const refresh = async () => {
    if (!canRefresh || refreshing) return;
    setRefreshing(true);
    const ok = media.parentId
      ? await refreshSeries(media.parentId)
      : await fixMatch(media.id, media.tmdbId as number, matchType);
    setRefreshing(false);
    notify(ok ? "Metadata refreshed" : "Could not refresh metadata", ok ? "success" : "error");
  };

  const openTmdb = async () => {
    const query = [media.title, media.year].filter(Boolean).join(" ");
    try {
      await openExternal(`https://www.themoviedb.org/search?query=${encodeURIComponent(query)}`);
    } catch {
      notify("Could not open TMDB.", "error");
    }
  };

  const facts: Array<[string, string]> = [
    ["Type", `${cloudMediaKind(media)}${code ? ` · ${code}` : ""}`],
    ["Year", media.year ?? "Unknown"],
    ["Runtime", runtime(duration) || "Unknown"],
    ["File size", media.fileSizeBytes ? formatBytes(media.fileSizeBytes) : "Unknown"],
    ["Indexed", day(media.indexedAt) || "Unknown"],
    ["TMDB", media.tmdbId ? String(media.tmdbId) : "Not matched"],
    ["IMDb", media.imdbId ?? "None"],
  ];

  return (
    <div className="cloud-details">
      {back}

      <div className="cloud-details-grid">
        <div className={`cloud-details-art${still ? " is-still" : ""}`}>
          {art && !artFailed ? (
            <img
              src={art}
              alt=""
              loading="lazy"
              decoding="async"
              onError={() => setArtFailed(true)}
            />
          ) : (
            <span className="cloud-art-fallback" aria-hidden="true">
              {title.slice(0, 2).toUpperCase()}
            </span>
          )}
        </div>

        <div className="cloud-details-body">
          <p className="cloud-details-kicker">
            {cloudMediaKind(media)}
            {code ? ` · ${code}` : ""}
          </p>
          <h2>{title}</h2>
          <p className="cloud-details-meta">
            {[media.year, runtime(duration), media.fileSizeBytes ? formatBytes(media.fileSizeBytes) : null]
              .filter(Boolean)
              .join(" · ")}
          </p>
          {media.overview ? <p className="cloud-details-overview">{media.overview}</p> : null}

          {percent > 0 ? (
            <div className="cloud-details-progress">
              <div className="cloud-details-progress-line">
                <span>
                  {watched
                    ? "Watched"
                    : `${runtime(media.resumePositionSeconds)} of ${runtime(duration)}`}
                </span>
                <span>{percent}%</span>
              </div>
              <div
                className="cloud-meter"
                role="progressbar"
                aria-label={`${title} progress`}
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={percent}
              >
                <span style={{ width: `${percent}%` }} />
              </div>
            </div>
          ) : null}

          <dl className="cloud-details-facts">
            {facts.map(([label, value]) => (
              <div key={label}>
                <dt>{label}</dt>
                <dd>{value}</dd>
              </div>
            ))}
            {media.cloudFileId ? (
              <div className="is-wide">
                <dt>Drive file</dt>
                <dd title={media.cloudFileId}>{media.cloudFileId}</dd>
              </div>
            ) : null}
          </dl>

          <div className="cloud-details-actions">
            {media.mediaType === "tvshow" ? (
              <Button
                variant="primary"
                icon="episodes"
                onClick={() => void loadShow(media.id, media)}
              >
                Browse episodes
              </Button>
            ) : prep ? (
              <div
                className="cloud-prepare"
                role="group"
                aria-label={`Preparing ${title}`}
              >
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
                    onClick={() => void cancelPrepare(media.id)}
                    aria-label={`Cancel preparing ${title}`}
                  >
                    Cancel
                  </button>
                ) : null}
              </div>
            ) : (
              <Button
                variant="primary"
                icon="play"
                disabled={playingId !== null}
                onClick={() => void playMedia(media)}
              >
                {playingId === media.id
                  ? "Preparing…"
                  : watched
                    ? "Play again"
                    : percent > 0
                      ? `Resume · ${formatTime(media.resumePositionSeconds)}`
                      : "Play"}
              </Button>
            )}
            {media.mediaType !== "tvshow" && percent > 0 && !watched ? (
              <Button
                variant="text"
                icon="refresh"
                disabled={playingId !== null || prep !== null}
                onClick={() => void playMedia(media, true)}
              >
                Start over
              </Button>
            ) : null}
            <Button
              icon={watched ? "x" : "check"}
              onClick={() => void markComplete(media.id, !watched)}
              disabled={pending}
            >
              {watched ? "Mark as unwatched" : "Mark as watched"}
            </Button>
            <Button
              icon="trash"
              onClick={() => void clearProgress(media.id)}
              disabled={pending || percent === 0}
            >
              Clear progress
            </Button>
            {media.parentId ? (
              <Button
                variant="text"
                icon="tv"
                onClick={() => void loadShow(media.parentId as number)}
              >
                Open series
              </Button>
            ) : null}
          </div>

          <section className="cloud-details-tools" aria-labelledby="cloud-match-title">
            <h3 id="cloud-match-title">Match and metadata</h3>
            <p className="cloud-hint">
              Scans match by filename. If this is the wrong title, paste its TMDB id or a
              TMDB URL and apply.
            </p>

            <form className="cloud-match" onSubmit={(event) => void applyMatch(event)}>
              <label className="field cloud-match-id">
                <span>
                  {matchTarget !== null && matchTarget !== media.id
                    ? "Series TMDB id or URL"
                    : "TMDB id or URL"}
                </span>
                <input
                  value={tmdb}
                  onChange={(event) => setTmdb(event.target.value)}
                  placeholder="e.g. 603 or themoviedb.org/movie/603"
                  inputMode="numeric"
                  autoComplete="off"
                  spellCheck={false}
                />
              </label>
              <Button
                type="submit"
                variant="primary"
                disabled={!(tmdbId > 0) || fixing || matchTarget === null}
              >
                {fixing ? "Applying…" : "Apply match"}
              </Button>
            </form>

            {matchTarget === null ? (
              <p className="cloud-hint">
                This episode has no series yet, so it cannot be re-matched.
              </p>
            ) : media.mediaType === "tvepisode" ? (
              <p className="cloud-hint">Episodes are matched through their series.</p>
            ) : null}

            <div className="cloud-details-tool-row">
              <Button
                icon="refresh"
                onClick={() => void refresh()}
                disabled={!canRefresh || refreshing}
                title={canRefresh ? undefined : "Fix the match first, or open this from a series."}
              >
                {refreshing ? "Refreshing…" : "Refresh metadata"}
              </Button>
              <Button variant="text" icon="external" onClick={() => void openTmdb()}>
                Find the id on TMDB
              </Button>
            </div>
          </section>
        </div>
      </div>

      <CloudResumeDialog />
    </div>
  );
}
