import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, isTauri } from "../lib/bridge";
import { errorMessage, megabytes } from "../lib/format";
import { useApp } from "../lib/store";
import { Button, Icon } from "./ui";

// Dismissal outlives the card, so opening the player and coming back is quiet.
let dismissed = "";

/** A corner card, so an update never blocks the screen the user is on. */
export function UpdatePrompt() {
  const { update, route } = useApp();
  if (!update || route.name === "player") return null;
  // Keyed, so a newer release reopens a card that was dismissed earlier.
  return <Prompt key={update.version} version={update.version} current={update.currentVersion} />;
}

function Prompt({ version, current }: { version: string; current: string }) {
  const [progress, setProgress] = useState<{ got: number; total: number | null } | null>(null);
  const [installing, setInstalling] = useState(false);
  const [installed, setInstalled] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [closed, setClosed] = useState(dismissed === version);
  const busy = useRef(false);
  busy.current = installing;

  const dismiss = () => {
    dismissed = version;
    setClosed(true);
  };

  useEffect(() => {
    if (!isTauri()) return;
    let disposed = false;
    let stop: (() => void) | undefined;
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || busy.current) return;
      // Escape belongs to whatever dialog or drawer is open, not to this card.
      if (document.querySelector('[role="dialog"], [aria-modal="true"]')) return;
      dismiss();
    };
    window.addEventListener("keydown", escape);
    void listen<{ downloaded: number; total: number | null }>("update:progress", (event) => {
      setProgress({ got: event.payload.downloaded, total: event.payload.total });
    })
      .then((unlisten) => {
        if (disposed) unlisten();
        else stop = unlisten;
      })
      .catch(() => {
        // Without the event bridge the install still runs, just without a meter.
      });
    return () => {
      disposed = true;
      stop?.();
      window.removeEventListener("keydown", escape);
    };
  }, []);

  if (closed) return null;

  const share = progress?.total ? Math.min(100, (progress.got / progress.total) * 100) : null;

  const install = async () => {
    setInstalling(true);
    setError(null);
    try {
      await api.updates.install();
      // Remember the install so coming back from the player does not offer
      // the same update again.
      dismissed = version;
      setInstalling(false);
      setInstalled(true);
    } catch (e) {
      setError(errorMessage(e));
      setInstalling(false);
    }
  };

  return (
    <aside className="update-card" role="status" aria-live="polite">
      <button
        type="button"
        className="update-close"
        onClick={dismiss}
        disabled={installing}
        aria-label="Dismiss"
      >
        <Icon name="x" size={14} />
      </button>
      <div className="update-card-head">
        <Icon name="download" size={16} />
        <h2>Duvy {version} is available</h2>
      </div>
      <p>
        You are on {current}. Downloads and installs only when you ask, and the window reopens on
        the new version.
      </p>
      {installing ? (
        <>
          <div
            className="update-meter"
            role="progressbar"
            aria-label="Update download"
            aria-valuemin={share != null ? 0 : undefined}
            aria-valuemax={share != null ? 100 : undefined}
            aria-valuenow={share ?? undefined}
          >
            <span
              className={share == null ? "update-indeterminate" : undefined}
              style={share == null ? undefined : { transform: `scaleX(${share / 100})` }}
            />
          </div>
          <p className="update-bytes">
            {progress?.total
              ? `Downloaded ${megabytes(progress.got)} of ${megabytes(progress.total)}.`
              : "Downloading the installer."}
          </p>
        </>
      ) : null}
      {error ? (
        <p className="update-bytes" role="alert">
          {error}
        </p>
      ) : null}
      {installed ? (
        <p className="update-bytes" role="status">
          Installed. Restart Duvy to finish.
        </p>
      ) : null}
      <div className="update-actions">
        <Button
          variant="primary"
          icon="download"
          disabled={installing || installed}
          onClick={() => void install()}
        >
          {installed ? "Installed" : installing ? "Installing" : "Update now"}
        </Button>
        <Button variant="text" disabled={installing} onClick={dismiss}>
          Later
        </Button>
      </div>
    </aside>
  );
}
