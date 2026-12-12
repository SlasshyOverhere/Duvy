import { useEffect, useState } from "react";
import { Badge, Button, EmptyState, Icon, Loading } from "../../components/ui";
import { useCloud } from "../../lib/cloud/store";
import {
  cloudEpisodeCode,
  cloudMediaKind,
  ddlFormatLabel,
  ddlValidationOk,
  formatBytes,
  type CloudMedia,
  type DdlSource,
} from "../../lib/cloud/types";
import { timeAgo } from "../../lib/format";
import { useApp } from "../../lib/store";

/** One archive entry: opens the shared details panel through loadMedia. */
function DdlEntry({ entry, onOpen }: { entry: CloudMedia; onOpen: () => void }) {
  const art = entry.stillPath ?? entry.posterPath;
  const meta = [
    cloudEpisodeCode(entry) || cloudMediaKind(entry),
    entry.fileSizeBytes ? formatBytes(entry.fileSizeBytes) : "",
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <button type="button" className="cloud-ddl-entry" onClick={onOpen} title={entry.title}>
      <span className="cloud-ddl-entry-art">
        {art ? <img src={art} alt="" loading="lazy" /> : <Icon name="film" size={20} />}
      </span>
      <span className="cloud-ddl-entry-copy">
        <span className="cloud-ddl-entry-title">{entry.title}</span>
        <span className="cloud-ddl-entry-meta">{meta || "Video"}</span>
      </span>
    </button>
  );
}

/** The entries indexed from one source, read the first time it is opened. */
function DdlEntries({ source }: { source: DdlSource }) {
  const cloud = useCloud();
  const entries = cloud.ddlMedia[source.id];
  const loadError = cloud.ddlErrors[source.id];
  if (loadError && !entries) {
    return (
      <div className="cloud-ddl-entries-note" role="alert">
        <p>{loadError}</p>
        <Button variant="text" onClick={() => void cloud.loadDdlMedia(source.id)}>
          Try again
        </Button>
      </div>
    );
  }
  if (!entries) {
    return (
      <p className="cloud-ddl-entries-note" role="status">
        <span className="spinner" aria-hidden="true" />
        Reading entries…
      </p>
    );
  }
  if (entries.length === 0) {
    return <p className="cloud-ddl-entries-note">This archive has no playable entries.</p>;
  }
  return (
    <div className="cloud-ddl-entries">
      {loadError ? (
        <p className="cloud-ddl-entries-note" role="alert">
          {loadError}{" "}
          <Button variant="text" onClick={() => void cloud.loadDdlMedia(source.id)}>
            Try again
          </Button>
        </p>
      ) : null}
      {entries.map((entry) => (
        <DdlEntry
          key={entry.id}
          entry={entry}
          onOpen={() => void cloud.loadMedia(entry.id, entry)}
        />
      ))}
    </div>
  );
}

export function CloudDirectLinks() {
  const cloud = useCloud();
  const { confirm, notify } = useApp();
  const [url, setUrl] = useState("");
  const [validating, setValidating] = useState(false);
  const [indexing, setIndexing] = useState(false);
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(() => new Set());
  const [refreshId, setRefreshId] = useState<string | null>(null);
  const [refreshUrl, setRefreshUrl] = useState("");

  const loadDdlSources = cloud.loadDdlSources;
  useEffect(() => {
    void loadDdlSources();
  }, [loadDdlSources]);

  const link = url.trim();
  const validation = cloud.ddlValidation;
  const shownValidation = validation && validation.url === link ? validation : null;
  const busy = validating || indexing || cloud.ddlBusy;
  const canIndex = Boolean(link) && !busy && (!shownValidation || ddlValidationOk(shownValidation));

  const validate = async () => {
    if (!link || busy) return;
    setValidating(true);
    await cloud.validateDdl(link);
    setValidating(false);
  };

  const index = async () => {
    if (!canIndex) return;
    setIndexing(true);
    const source = await cloud.indexDdl(link);
    setIndexing(false);
    if (!source) return;
    setUrl("");
    setExpanded((current) => new Set(current).add(source.id));
    notify("Archive indexed", "success");
  };

  const toggle = (source: DdlSource) => {
    const open = expanded.has(source.id);
    if (!open && !cloud.ddlMedia[source.id]) void cloud.loadDdlMedia(source.id);
    setExpanded((current) => {
      const next = new Set(current);
      if (open) next.delete(source.id);
      else next.add(source.id);
      return next;
    });
  };

  const check = async (source: DdlSource) => {
    const next = await cloud.checkDdl(source.id);
    if (!next) return;
    notify(
      next.isExpired ? "That link is expired." : "Link is healthy.",
      next.isExpired ? "error" : "success",
    );
  };

  const startRefresh = (source: DdlSource) => {
    setRefreshId(source.id);
    setRefreshUrl(source.url);
  };

  const submitRefresh = async (source: DdlSource) => {
    const next = await cloud.refreshDdl(source.id, refreshUrl);
    if (!next) return;
    setRefreshId(null);
    setRefreshUrl("");
    notify("Link refreshed", "success");
  };

  const remove = async (source: DdlSource) => {
    const ok = await confirm({
      title: `Remove ${source.filename}?`,
      body: "Its indexed entries are deleted from Cloud. Files you already downloaded stay on this machine.",
      confirmLabel: "Remove link",
      danger: true,
    });
    if (!ok) return;
    const removed = await cloud.deleteDdl(source.id);
    notify(
      removed ? "Direct link removed" : "Could not remove the link.",
      removed ? "success" : "error",
    );
  };

  return (
    <div className="cloud-ddl">
      {cloud.error ? (
        <div className="cloud-notice is-error" role="alert">
          <Icon name="alert" size={15} />
          <span>{cloud.error}</span>
          <Button variant="text" onClick={() => void cloud.loadDdlSources()}>
            Try again
          </Button>
        </div>
      ) : null}

      <section className="cloud-ddl-add" aria-label="Add a direct link">
        <form
          className="cloud-ddl-form"
          onSubmit={(event) => {
            event.preventDefault();
            if (shownValidation && ddlValidationOk(shownValidation)) void index();
            else void validate();
          }}
        >
          <label className="field">
            <span>Archive URL</span>
            <input
              value={url}
              onChange={(event) => setUrl(event.target.value)}
              placeholder="https://host.example/archive.zip"
              autoComplete="off"
              spellCheck={false}
              disabled={busy}
            />
          </label>
          <div className="cloud-ddl-form-actions">
            <Button variant="soft" onClick={() => void validate()} disabled={!link || busy}>
              {validating ? "Validating…" : "Validate"}
            </Button>
            <Button
              variant="primary"
              icon="plus"
              onClick={() => void index()}
              disabled={!canIndex}
              title={!canIndex && shownValidation ? "The link must accept byte ranges." : undefined}
            >
              {indexing ? "Indexing…" : "Index"}
            </Button>
          </div>
        </form>

        <p className="cloud-field-note">
          Only HTTPS links to archives that support byte ranges work: Cloud reads the
          archive's index without downloading it. ZIP is supported today.
        </p>

        {shownValidation ? (
          <div
            className={`cloud-ddl-validation${ddlValidationOk(shownValidation) ? " is-ok" : " is-bad"}`}
            role="status"
          >
            <Icon name={ddlValidationOk(shownValidation) ? "check" : "alert"} size={15} />
            <span>HTTP {shownValidation.status || "?"}</span>
            <span aria-hidden="true">·</span>
            <span>{shownValidation.size > 0 ? formatBytes(shownValidation.size) : "Size unknown"}</span>
            <span aria-hidden="true">·</span>
            <span>{shownValidation.acceptsRanges ? "Ranges supported" : "No range support"}</span>
          </div>
        ) : null}
      </section>

      <section className="cloud-ddl-sources" aria-label="Indexed direct links">
        {cloud.ddlLoading && cloud.ddlSources.length === 0 ? (
          <Loading label="Loading direct links…" variant="list" count={3} />
        ) : cloud.ddlSources.length === 0 ? (
          <EmptyState
            icon="tag"
            title="No direct links yet"
            body="Paste a hosted archive URL above, validate it, then index it to stream its files without downloading the whole archive."
          />
        ) : (
          cloud.ddlSources.map((source) => {
            const isOpen = expanded.has(source.id);
            return (
              <article className="cloud-ddl-source" key={source.id}>
                <header className="cloud-ddl-source-head">
                  <div className="cloud-ddl-source-title">
                    <Icon name="tag" size={16} />
                    <h2 title={source.filename}>{source.filename}</h2>
                    <Badge>{ddlFormatLabel(source)}</Badge>
                    {source.isExpired ? <Badge tone="warn">Expired</Badge> : null}
                  </div>
                  <p className="cloud-ddl-source-url" title={source.url}>
                    {source.url}
                  </p>
                  <p className="cloud-ddl-source-meta">
                    <span>{source.entryCount.toLocaleString()} entries</span>
                    <span aria-hidden="true">·</span>
                    <span>{source.videoCount.toLocaleString()} videos</span>
                    <span aria-hidden="true">·</span>
                    <span>{source.fileSize > 0 ? formatBytes(source.fileSize) : "Size unknown"}</span>
                    <span aria-hidden="true">·</span>
                    <span>
                      {source.lastVerifiedAt
                        ? `Verified ${timeAgo(source.lastVerifiedAt)}`
                        : "Never verified"}
                    </span>
                  </p>
                </header>

                <div className="cloud-ddl-source-actions">
                  <Button icon="refresh" onClick={() => void check(source)} disabled={cloud.ddlBusy}>
                    Check
                  </Button>
                  <Button icon="key" onClick={() => startRefresh(source)} disabled={cloud.ddlBusy}>
                    Refresh
                  </Button>
                  <Button icon="tag" onClick={() => toggle(source)}>
                    {isOpen ? "Hide entries" : "Show entries"}
                  </Button>
                  <Button
                    variant="danger"
                    icon="trash"
                    onClick={() => void remove(source)}
                    disabled={cloud.ddlBusy}
                  >
                    Remove
                  </Button>
                </div>

                {refreshId === source.id ? (
                  <form
                    className="cloud-ddl-refresh"
                    onSubmit={(event) => {
                      event.preventDefault();
                      void submitRefresh(source);
                    }}
                  >
                    <label className="field">
                      <span>Fresh URL for the same archive</span>
                      <input
                        value={refreshUrl}
                        onChange={(event) => setRefreshUrl(event.target.value)}
                        placeholder="https://host.example/archive.zip"
                        autoComplete="off"
                        spellCheck={false}
                        disabled={cloud.ddlBusy}
                      />
                    </label>
                    <div className="cloud-ddl-refresh-actions">
                      <Button
                        variant="text"
                        onClick={() => {
                          setRefreshId(null);
                          setRefreshUrl("");
                        }}
                        disabled={cloud.ddlBusy}
                      >
                        Cancel
                      </Button>
                      <Button
                        type="submit"
                        variant="primary"
                        disabled={!refreshUrl.trim() || cloud.ddlBusy}
                      >
                        Verify & refresh
                      </Button>
                    </div>
                  </form>
                ) : null}

                {isOpen ? <DdlEntries source={source} /> : null}
              </article>
            );
          })
        )}
      </section>
    </div>
  );
}
