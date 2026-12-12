import { useCallback, useEffect, useState } from "react";
import { api } from "../../lib/bridge";
import { useApp } from "../../lib/store";
import { errorMessage } from "../../lib/format";
import { Badge, Button, Icon, Loading, Toggle } from "../../components/ui";
import type { NuvioProfile, NuvioStatus } from "../../lib/types";

/**
 * Nuvio Cloud account panel.
 *
 * Signs in to the same backend the official Nuvio apps use, so watched flags,
 * resume points and the library converge across Nuvio mobile, Nuvio Desktop and
 * Duvy on the next sync.
 */
export function NuvioSync() {
  const { settings, saveSettings, refreshProgress, refreshLibrary, refreshAddons } = useApp();
  const [status, setStatus] = useState<NuvioStatus | null>(null);
  const [profiles, setProfiles] = useState<NuvioProfile[]>([]);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState<"in" | "up" | "sync" | "out" | "switch" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const next = await api.nuvio.status();
      setStatus(next);
      setError(null);
      setEmail((current) => current || next.email);
      if (next.signedIn) {
        setProfiles(
          await api.nuvio.profiles().catch((e: unknown) => {
            setError(errorMessage(e));
            return [];
          }),
        );
      } else {
        setProfiles([]);
      }
    } catch (e) {
      setError(errorMessage(e));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const submit = async (signUp: boolean) => {
    setBusy(signUp ? "up" : "in");
    setError(null);
    setNote(null);
    try {
      setStatus(await api.nuvio.signIn(email.trim(), password, signUp));
      setPassword("");
      // The backend starts the first sync but does not fail sign-in when it
      // trips, so the sync timestamp, not this note, says whether it landed.
      setNote("Signed in.");
      try {
        await Promise.all([refreshProgress(), refreshLibrary(), refreshAddons()]);
      } catch {
        setNote("Signed in, but the library did not refresh.");
      }
      await refresh();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  };

  const sync = async () => {
    setBusy("sync");
    setError(null);
    setNote(null);
    try {
      const report = await api.nuvio.syncNow();
      setNote(
        `Pulled ${report.progress} progress, ${report.watched} watched, ${report.library} library rows and ${report.addons} addons; pushed ${report.pushed}.`,
      );
      await Promise.all([refreshProgress(), refreshLibrary(), refreshAddons()]);
      await refresh();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  };

  const signOut = async () => {
    setBusy("out");
    setError(null);
    setNote(null);
    try {
      await api.nuvio.signOut();
      await refresh();
    } catch (e) {
      const message = errorMessage(e);
      if (!/cancelled/i.test(message)) setError(message);
    } finally {
      setBusy(null);
    }
  };

  const pickProfile = async (profile: NuvioProfile) => {
    if (busy !== null || status?.profile === profile.profileIndex) return;
    const name = profile.name || `Profile ${profile.profileIndex}`;
    setBusy("switch");
    setError(null);
    setNote(null);
    try {
      await api.nuvio.setProfile(profile.profileIndex);
      setNote(`${name} loaded. The previous profile's history was saved to Nuvio first.`);
      await Promise.all([refreshProgress(), refreshLibrary(), refreshAddons()]);
      await refresh();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  };

  if (!status) {
    if (!error) return <Loading variant="list" label="Reading Nuvio account" count={2} />;
    return (
      <>
        <p className="form-error" role="alert">
          {error}
        </p>
        <section className="settings-group">
          <h2>Nuvio Cloud</h2>
          <Button icon="refresh" onClick={() => void refresh()}>
            Try again
          </Button>
        </section>
      </>
    );
  }

  return (
    <>
      {error ? (
        <p className="form-error" role="alert" id="nuvio-signin-error">
          {error}
        </p>
      ) : null}

      {status && !status.signedIn ? (
        <section className="settings-group">
          <h2>Nuvio Cloud</h2>
          <p className="settings-hint">
            Use the email and password of your Nuvio account. Everything Nuvio already knows about your
            watching lands here on the first sync, and anything you watch here goes back.
          </p>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              if (busy === null && email.trim() && password) void submit(false);
            }}
          >
            <div className="field-grid">
              <label className="field">
                <span>Email</span>
                <input
                  type="email"
                  value={email}
                  onChange={(event) => setEmail(event.target.value)}
                  placeholder="you@example.com"
                  autoComplete="username"
                  spellCheck={false}
                  required
                  aria-invalid={error ? true : undefined}
                  aria-describedby={error ? "nuvio-signin-error" : undefined}
                />
              </label>
              <label className="field">
                <span>Password</span>
                <input
                  type="password"
                  value={password}
                  onChange={(event) => setPassword(event.target.value)}
                  placeholder="Never stored on this machine"
                  autoComplete="off"
                  required
                  aria-invalid={error ? true : undefined}
                  aria-describedby={error ? "nuvio-signin-error" : undefined}
                />
              </label>
            </div>
            <div className="field-row">
              <Button
                type="submit"
                variant="primary"
                icon="key"
                disabled={busy !== null || !email.trim() || !password}
              >
                {busy === "in" ? "Signing in…" : "Sign in"}
              </Button>
              <button
                type="button"
                className="link-button"
                onClick={() => void submit(true)}
                disabled={busy !== null || !email.trim() || !password}
              >
                {busy === "up" ? "Creating…" : "Create an account"}
              </button>
            </div>
          </form>
          <p className="settings-note">
            <Icon name="info" size={14} />
            <span>
              The session token is kept in the local database; the password is only sent once to the
              Nuvio auth endpoint. Backend <code>{status?.baseUrl}</code>.
            </span>
          </p>
        </section>
      ) : null}

      {status?.signedIn ? (
        <section className="settings-group">
          <h2>Nuvio Cloud</h2>
          <div className="settings-row">
            <div>
              <h3>{status.email}</h3>
              <p>
                {status.lastSync
                  ? `Last sync ${new Date(status.lastSync).toLocaleString()}`
                  : "Never synced from this desktop."}
              </p>
            </div>
            <Badge tone="good">connected</Badge>
          </div>

          {profiles.length > 1 ? (
            <div className="settings-row">
              <div>
                <h3>Profile</h3>
                <p>
                  Each Nuvio profile keeps its own history. Switching saves this profile's history to
                  Nuvio first, clears the local copy, then loads the selected profile.
                </p>
              </div>
              <div>
                <div
                  className="field-row"
                  style={{ margin: 0 }}
                  aria-busy={busy === "switch"}
                >
                  {profiles.map((profile) => (
                    <button
                      key={profile.id || profile.profileIndex}
                      type="button"
                      className={`chip${status.profile === profile.profileIndex ? " is-active" : ""}`}
                      onClick={() => void pickProfile(profile)}
                      disabled={busy !== null}
                      aria-pressed={status.profile === profile.profileIndex}
                    >
                      {profile.name || `Profile ${profile.profileIndex}`}
                    </button>
                  ))}
                </div>
                {busy === "switch" ? (
                  <p className="settings-hint" style={{ margin: "10px 0 0", textAlign: "right" }}>
                    Saving this profile, then loading the selected one…
                  </p>
                ) : null}
              </div>
            </div>
          ) : null}

          <div className="settings-row">
            <div>
              <h3>Sync automatically</h3>
              <p>Pull on launch and every few minutes while the app is open.</p>
            </div>
            <Toggle
              checked={settings?.nuvioAutoSync ?? false}
              onChange={(value) =>
                saveSettings({ nuvioAutoSync: value }).catch((e) => setError(errorMessage(e)))
              }
              label="Sync automatically"
            />
          </div>

          {note ? (
            <p
              className="settings-hint"
              role="status"
              style={{ marginTop: 14, marginBottom: 0 }}
            >
              {note}
            </p>
          ) : null}

          <div className="field-row">
            <Button icon="refresh" onClick={() => void sync()} disabled={busy !== null}>
              {busy === "sync" ? "Syncing…" : "Sync now"}
            </Button>
            <Button
              variant="danger"
              icon="trash"
              onClick={() => void signOut()}
              disabled={busy !== null}
            >
              {busy === "out" ? "Signing out…" : "Sign out"}
            </Button>
          </div>
          <p className="settings-note">
            <Icon name="info" size={14} />
            <span>
              Merges are newest-write-wins on both sides. Watched flags and resume points are uploaded
              after every pull, so deleting and re-installing this app is safe.
            </span>
          </p>
        </section>
      ) : null}
    </>
  );
}

export default NuvioSync;
