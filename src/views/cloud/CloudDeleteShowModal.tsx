import { useEffect, useMemo, useRef, useState } from "react";
import { Button, Icon, useFocusTrap } from "../../components/ui";
import { useCloud } from "../../lib/cloud/store";
import { cloudEpisodeCode, type CloudMedia } from "../../lib/cloud/types";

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

/**
 * Pick which episodes of a series to permanently delete from Drive.
 * Nothing is selected by default; episodes sharing one archive move together
 * because deleting any of them deletes the whole archive file.
 */
export function CloudDeleteShowModal({
  show,
  onClose,
}: {
  show: CloudMedia;
  onClose: () => void;
}) {
  const { fetchEpisodes, deleteEpisodesFromDrive } = useCloud();
  const [episodes, setEpisodes] = useState<CloudMedia[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState(false);
  const [loadAttempt, setLoadAttempt] = useState(0);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [selected, setSelected] = useState<ReadonlySet<number>>(new Set());
  const [busy, setBusy] = useState(false);
  const cancelRef = useRef<HTMLButtonElement | null>(null);
  const trap = useFocusTrap<HTMLDivElement>(true);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setLoadError(false);
    void fetchEpisodes(show.id).then((rows) => {
      if (cancelled) return;
      if (rows === null) {
        // A failed load is not an empty series.
        setEpisodes([]);
        setLoadError(true);
      } else {
        setEpisodes(rows);
        setSelected(new Set());
      }
      setLoading(false);
    });
    return () => {
      cancelled = true;
    };
  }, [fetchEpisodes, show.id, loadAttempt]);

  // Focus the cancel button once, on mount only: parents pass a fresh
  // onClose every render, and re-focusing on each would yank the keyboard.
  useEffect(() => {
    cancelRef.current?.focus({ preventScroll: true });
  }, []);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || busy) return;
      event.preventDefault();
      event.stopPropagation();
      closeRef.current();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [busy]);

  const selectable = useMemo(
    () => episodes.filter((episode) => Boolean(episode.cloudFileId)),
    [episodes],
  );

  const archiveCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const episode of episodes) {
      if (episode.parentZipId) {
        counts.set(episode.parentZipId, (counts.get(episode.parentZipId) ?? 0) + 1);
      }
    }
    return counts;
  }, [episodes]);

  const seasons = useMemo(() => {
    const map = new Map<number, CloudMedia[]>();
    for (const episode of episodes) {
      const season = episode.seasonNumber ?? 1;
      const list = map.get(season) ?? [];
      list.push(episode);
      map.set(season, list);
    }
    return [...map.entries()]
      .sort((a, b) => a[0] - b[0])
      .map(([number, list]) => ({
        number,
        episodes: [...list].sort((a, b) => (a.episodeNumber ?? 0) - (b.episodeNumber ?? 0)),
      }));
  }, [episodes]);

  const fileCount = useMemo(() => {
    const files = new Set<string>();
    for (const episode of selectable) {
      if (selected.has(episode.id) && episode.cloudFileId) files.add(episode.cloudFileId);
    }
    return files.size;
  }, [selectable, selected]);

  const toggle = (episode: CloudMedia) => {
    if (!episode.cloudFileId || busy) return;
    const group = episode.parentZipId
      ? selectable
          .filter((entry) => entry.parentZipId === episode.parentZipId)
          .map((entry) => entry.id)
      : [episode.id];
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(episode.id)) {
        for (const id of group) next.delete(id);
      } else {
        for (const id of group) next.add(id);
      }
      return next;
    });
  };

  const runDelete = async () => {
    const chosen = selectable.filter((episode) => selected.has(episode.id));
    if (chosen.length === 0 || busy) return;
    setBusy(true);
    setDeleteError(null);
    try {
      const result = await deleteEpisodesFromDrive(show, chosen);
      if (result.cancelled) return;
      if (result.failed.length === 0) {
        onClose();
        return;
      }
      // Partly failed: name every failure here (a toast would expire behind
      // this backdrop), refresh the list, and keep confirmed deletions gone.
      setDeleteError(result.failed.join("\n"));
      const fresh = await fetchEpisodes(show.id);
      if (fresh !== null) setEpisodes(fresh);
      else setLoadError(true);
      setSelected(new Set());
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="cloud-delshow"
      onClick={(event) => {
        if (event.target === event.currentTarget && !busy) onClose();
      }}
    >
      <div
        ref={trap}
        className="cloud-delshow-card"
        role="dialog"
        aria-modal="true"
        aria-labelledby="cloud-delshow-title"
      >
        <div className="cloud-delshow-head">
          <h2 id="cloud-delshow-title">
            <Icon name="trash" size={17} className="cloud-delshow-trash" />
            Delete from Drive - {show.title}
          </h2>
          <p>
            {archiveCounts.size > 0
              ? "Episodes inside an archive are deleted together with the whole archive file. Files are permanently deleted from Google Drive and cannot be recovered."
              : "Selected episodes will be permanently deleted from Google Drive and cannot be recovered."}
          </p>
        </div>

        <div className="cloud-delshow-tools">
          <span>
            {selected.size} of {selectable.length} selected
            {fileCount !== selected.size ? ` · ${fileCount} Drive file${fileCount === 1 ? "" : "s"}` : ""}
          </span>
          <span className="cloud-delshow-tools-actions">
            <Button
              variant="text"
              onClick={() => setSelected(new Set(selectable.map((episode) => episode.id)))}
              disabled={busy || selectable.length === 0}
            >
              Select all
            </Button>
            <Button
              variant="text"
              onClick={() => setSelected(new Set())}
              disabled={busy || selected.size === 0}
            >
              Clear
            </Button>
          </span>
        </div>

        <div className="cloud-delshow-list">
          {loading ? (
            <p className="cloud-hint">Loading episodes…</p>
          ) : loadError ? (
            <div className="cloud-hint">
              <p>Could not load those episodes.</p>
              <Button variant="text" onClick={() => setLoadAttempt((value) => value + 1)}>
                Try again
              </Button>
            </div>
          ) : episodes.length === 0 ? (
            <p className="cloud-hint">No episodes found for this series.</p>
          ) : (
            seasons.map((season) => (
              <section key={season.number} className="cloud-delshow-season">
                <h3>Season {season.number}</h3>
                {season.episodes.map((episode) => {
                  const code = cloudEpisodeCode(episode) || `E${episode.episodeNumber ?? "?"}`;
                  const title = episode.episodeTitle || episode.title;
                  const isArchive = Boolean(episode.parentZipId);
                  const archiveCount = episode.parentZipId
                    ? (archiveCounts.get(episode.parentZipId) ?? 0)
                    : 0;
                  const meta = [
                    episode.fileSizeBytes ? formatBytes(episode.fileSizeBytes) : null,
                    isArchive
                      ? `Archive · ${archiveCount} episode${archiveCount === 1 ? "" : "s"} share this file`
                      : null,
                    episode.cloudFileId ? null : "No Drive file",
                  ]
                    .filter(Boolean)
                    .join(" · ");
                  return (
                    <label
                      key={episode.id}
                      className={`cloud-delshow-row${selected.has(episode.id) ? " is-selected" : ""}${episode.cloudFileId ? "" : " is-disabled"}`}
                    >
                      <input
                        type="checkbox"
                        checked={selected.has(episode.id)}
                        disabled={!episode.cloudFileId || busy}
                        onChange={() => toggle(episode)}
                      />
                      <span className="cloud-delshow-copy">
                        <span className="cloud-delshow-name">
                          {code} - {title}
                        </span>
                        {meta ? <span className="cloud-delshow-meta">{meta}</span> : null}
                      </span>
                    </label>
                  );
                })}
              </section>
            ))
          )}
        </div>

        {deleteError ? (
          <p className="form-error" role="alert" style={{ whiteSpace: "pre-line" }}>
            {deleteError}
          </p>
        ) : null}
        <div className="cloud-delshow-foot">
          <button
            ref={cancelRef}
            type="button"
            className="btn btn-text"
            onClick={onClose}
            disabled={busy}
          >
            Cancel
          </button>
          <Button
            variant="danger"
            icon="trash"
            onClick={() => void runDelete()}
            disabled={busy || selected.size === 0}
          >
            {busy
              ? "Deleting…"
              : `Delete ${fileCount} Drive file${fileCount === 1 ? "" : "s"} permanently`}
          </Button>
        </div>
      </div>
    </div>
  );
}
