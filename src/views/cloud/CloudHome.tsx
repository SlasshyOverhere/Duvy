import { Badge, Button, EmptyState, Icon, Loading } from "../../components/ui";
import { useCloud } from "../../lib/cloud/store";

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

export function CloudHome({ onOpenSettings }: { onOpenSettings: () => void }) {
  const { drive, account, loading, error, refreshAccount } = useCloud();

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
  const percent = total > 0 ? Math.min(100, Math.round((used / total) * 100)) : null;

  return (
    <div className="cloud-home">
      {error ? (
        <div className="cloud-notice is-error" role="alert">
          <Icon name="alert" size={15} />
          <span>{error}</span>
        </div>
      ) : null}

      <section className="cloud-account" aria-labelledby="cloud-account-title">
        <header className="cloud-account-head">
          <Icon name="cloud" size={22} className="cloud-account-icon" />
          <div className="cloud-account-copy">
            <h2 id="cloud-account-title">Google Drive</h2>
            <p>{account?.email ?? drive.email ?? "Connected account"}</p>
          </div>
          <Badge tone="good">Connected</Badge>
        </header>

        {percent !== null ? (
          <div className="cloud-storage">
            <div className="cloud-storage-line">
              <span>
                {formatBytes(used)} of {formatBytes(total)} used
              </span>
              <span>{percent}%</span>
            </div>
            <div
              className="cloud-meter"
              role="progressbar"
              aria-label="Google Drive storage used"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={percent}
            >
              <span style={{ width: `${percent}%` }} />
            </div>
          </div>
        ) : (
          <p className="cloud-storage-none">Storage details were not returned by the account.</p>
        )}

        <div className="cloud-account-actions">
          <Button icon="refresh" onClick={() => void refreshAccount()} disabled={loading}>
            {loading ? "Refreshing…" : "Refresh account"}
          </Button>
          <Button variant="text" onClick={onOpenSettings}>
            Cloud settings
          </Button>
        </div>
      </section>

      <div className="cloud-blocks">
        <section className="cloud-placeholder" aria-labelledby="cloud-continue-title">
          <Icon name="play" size={17} className="cloud-placeholder-icon" />
          <h2 id="cloud-continue-title">Continue watching</h2>
          <p>Resume points from Drive playback land here in P1, once the library scanner exists.</p>
        </section>

        <section className="cloud-placeholder" aria-labelledby="cloud-recent-title">
          <Icon name="clock" size={17} className="cloud-placeholder-icon" />
          <h2 id="cloud-recent-title">Recently added</h2>
          <p>Newly indexed movies, episodes and archives appear here in P1.</p>
        </section>

        <section className="cloud-placeholder" aria-labelledby="cloud-library-title">
          <Icon name="library" size={17} className="cloud-placeholder-icon" />
          <h2 id="cloud-library-title">Your library</h2>
          <p>
            Movies, shows and collections from Drive, with pins and filters, arrive in P1.
          </p>
        </section>
      </div>
    </div>
  );
}
