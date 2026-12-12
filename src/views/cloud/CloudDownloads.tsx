import { useEffect, useMemo } from "react";
import { Button, EmptyState, Icon, Loading } from "../../components/ui";
import { useCloud } from "../../lib/cloud/store";
import {
  downloadEtaSeconds,
  downloadPercent,
  downloadStatusLabel,
  formatBytes,
  isDownloadActive,
  type DownloadJob,
} from "../../lib/cloud/types";
import { remainingLabel } from "../../lib/format";
import { useApp } from "../../lib/store";

function DownloadRow({ job }: { job: DownloadJob }) {
  const cloud = useCloud();
  const { confirm } = useApp();
  const active = isDownloadActive(job.status);
  const percent = downloadPercent(job);
  const eta = downloadEtaSeconds(job);
  const etaLabel = eta !== null ? remainingLabel(eta) : "";

  return (
    <article className="cloud-dl-job">
      <div className="cloud-dl-head">
        <div className="cloud-dl-title-wrap">
          <h3 className="cloud-dl-title" title={job.title}>
            {job.title}
          </h3>
          {job.fileName ? (
            <p className="cloud-dl-file" title={job.fileName}>
              {job.fileName}
            </p>
          ) : null}
        </div>
        <span className={`cloud-dl-status is-${job.status}`}>
          {downloadStatusLabel(job.status)}
        </span>
      </div>

      <div className="cloud-dl-meterline">
        <div
          className="cloud-meter"
          role="progressbar"
          aria-label={`${job.title} download`}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={percent ?? undefined}
        >
          <span style={{ width: `${percent ?? 0}%` }} />
        </div>
        <span className="cloud-dl-percent">
          {percent !== null ? `${percent}%` : active ? "…" : ""}
        </span>
      </div>

      <p className="cloud-dl-stats">
        <span>
          {formatBytes(job.receivedBytes)}
          {job.totalBytes > 0 ? ` of ${formatBytes(job.totalBytes)}` : ""}
        </span>
        {active && job.speedBytes > 0 ? <span>{formatBytes(job.speedBytes)}/s</span> : null}
        {active && etaLabel ? <span>{etaLabel}</span> : null}
      </p>

      {job.error ? (
        <p className="cloud-dl-error" role="alert">
          {job.error}
        </p>
      ) : null}

      <div className="cloud-dl-actions">
        {active ? (
          <Button
            variant="text"
            icon="stop"
            onClick={() => void cloud.cancelDownload(job.id)}
            disabled={cloud.downloadBusy}
          >
            Cancel
          </Button>
        ) : null}
        {job.targetPath ? (
          <Button
            variant="text"
            icon="external"
            onClick={() => void cloud.openDownload(job.id)}
            disabled={cloud.downloadBusy}
          >
            Open folder
          </Button>
        ) : null}
        <Button
          variant="text"
          icon="trash"
          onClick={async () => {
            const ok = await confirm({
              title: "Remove this download?",
              body: active
                ? "The download stops and its partial file is deleted. Files already saved stay on this machine."
                : "This removes the job from the list. The downloaded file stays on this machine.",
              confirmLabel: active ? "Stop and remove" : "Remove from list",
              danger: true,
            });
            if (ok) await cloud.deleteDownload(job.id);
          }}
          disabled={cloud.downloadBusy}
        >
          {active ? "Stop" : "Remove"}
        </Button>
      </div>
    </article>
  );
}

function DownloadGroup({ title, jobs }: { title: string; jobs: DownloadJob[] }) {
  if (jobs.length === 0) return null;
  return (
    <section className="cloud-dl-group" aria-label={title}>
      <h2 className="cloud-dl-group-head">
        {title}
        <span>{jobs.length}</span>
      </h2>
      <div className="cloud-dl-list">
        {jobs.map((job) => (
          <DownloadRow key={job.id} job={job} />
        ))}
      </div>
    </section>
  );
}

export function CloudDownloads() {
  const cloud = useCloud();
  const { confirm } = useApp();
  const loadDownloads = cloud.loadDownloads;

  useEffect(() => {
    void loadDownloads();
  }, [loadDownloads]);

  const { active, finished } = useMemo(() => {
    const active: DownloadJob[] = [];
    const finished: DownloadJob[] = [];
    for (const job of cloud.downloads) {
      (isDownloadActive(job.status) ? active : finished).push(job);
    }
    const newest = (a: DownloadJob, b: DownloadJob) =>
      (b.createdAt ?? b.updatedAt ?? 0) - (a.createdAt ?? a.updatedAt ?? 0) ||
      (b.updatedAt ?? 0) - (a.updatedAt ?? 0);
    active.sort(newest);
    finished.sort(newest);
    return { active, finished };
  }, [cloud.downloads]);

  const clearHistory = async () => {
    const ok = await confirm({
      title: "Clear download history?",
      body: "Finished jobs leave this list. Files already saved stay on this machine.",
      confirmLabel: "Clear history",
      danger: true,
    });
    if (ok) await cloud.clearDownloads();
  };

  return (
    <div className="cloud-dl">
      {cloud.error ? (
        <div className="cloud-notice is-error" role="alert">
          <Icon name="alert" size={15} />
          <span>{cloud.error}</span>
          <Button variant="text" onClick={() => void cloud.loadDownloads()}>
            Try again
          </Button>
        </div>
      ) : null}

      <div className="cloud-dl-dir-row">
        <label className="field cloud-dl-dir">
          <span>Download folder</span>
          <input
            value={cloud.downloadDir}
            onChange={(event) => cloud.setDownloadDir(event.target.value)}
            placeholder="Default Downloads folder"
            spellCheck={false}
          />
        </label>
        <p className="cloud-dl-dir-note">
          Used for downloads started from Cloud. Leave it blank to use the default folder.
        </p>
      </div>

      <div className="cloud-dl-toolbar">
        <p className="cloud-dl-summary">
          {active.length} active · {finished.length} finished
        </p>
        <Button
          variant="text"
          icon="trash"
          onClick={() => void clearHistory()}
          disabled={finished.length === 0 || cloud.downloadBusy}
        >
          Clear history
        </Button>
      </div>

      {cloud.downloadsLoading && cloud.downloads.length === 0 ? (
        <Loading label="Loading downloads…" variant="list" count={3} />
      ) : cloud.downloads.length === 0 ? (
        <EmptyState
          icon="download"
          title="No downloads yet"
          body="Download an episode from the Cloud library or a direct link and it appears here with live progress."
        />
      ) : (
        <>
          <DownloadGroup title="Active" jobs={active} />
          <DownloadGroup title="Finished" jobs={finished} />
        </>
      )}
    </div>
  );
}
