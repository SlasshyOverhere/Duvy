import { Component, Suspense, lazy, useEffect, useRef, useState, type ReactNode } from "react";
import { Rail, TopBar } from "./components/Shell";
import { ResizeEdges, WindowControls } from "./components/TitleBar";
import { isBrowserPreview } from "./lib/bridge";
import { StoreProvider, useApp } from "./lib/store";
import { CloudProvider } from "./lib/cloud/store";
import { ConfirmHost } from "./components/Confirm";
import { UpdatePrompt } from "./components/UpdatePrompt";
import { AppMenu } from "./components/AppMenu";
import { Icon, LogoMark } from "./components/ui";
import { HomeView } from "./views/Home";

// Home ships in the entry chunk because it is the first screen. Everything
// else is fetched on open; the player is prewarmed below.
const Onboarding = lazy(() => import("./views/Onboarding").then((m) => ({ default: m.Onboarding })));
const PlayerView = lazy(() => import("./views/Player").then((m) => ({ default: m.PlayerView })));
const SearchView = lazy(() => import("./views/Search").then((m) => ({ default: m.SearchView })));
const DetailsView = lazy(() => import("./views/Details").then((m) => ({ default: m.DetailsView })));
const PersonView = lazy(() => import("./views/Person").then((m) => ({ default: m.PersonView })));
const LibraryView = lazy(() => import("./views/Library").then((m) => ({ default: m.LibraryView })));
const WatchedView = lazy(() => import("./views/Watched").then((m) => ({ default: m.WatchedView })));
const SettingsView = lazy(() =>
  import("./views/Settings").then((m) => ({ default: m.SettingsView })),
);
const AddonsView = lazy(() => import("./views/Addons").then((m) => ({ default: m.AddonsPage })));
const CloudView = lazy(() =>
  import("./views/cloud/CloudShell").then((m) => ({ default: m.CloudShell })),
);

/** Shown while a lazy screen loads: the window keeps its mark instead of going dark. */
function BootFallback() {
  return (
    <div className="boot" role="status" aria-label="Loading Duvy">
      <div className="boot-mark">
        <LogoMark />
      </div>
    </div>
  );
}

// Idle-prewarm the player chunk so clicking play never waits on the network.
const prewarmPlayer = () => void import("./views/Player").catch(() => {});
if (typeof requestIdleCallback === "function") {
  requestIdleCallback(prewarmPlayer, { timeout: 4000 });
} else {
  setTimeout(prewarmPlayer, 1500);
}

// A render error or a failed lazy chunk would otherwise unmount the whole tree
// and leave an empty window, so each screen is wrapped on its own: the shell,
// the library and playback history keep working while one view recovers.
class ErrorBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  private chunk = false;

  static getDerivedStateFromError() {
    return { failed: true };
  }

  componentDidCatch(error: unknown) {
    // React caches a rejected chunk, so only a reload can retry a failed import.
    this.chunk =
      error instanceof Error &&
      /dynamically imported module|Importing a module script|ChunkLoadError/i.test(error.message);
  }

  render() {
    if (!this.state.failed) return this.props.children;
    return (
      <div className="empty-state empty-state-fill">
        <h3>This screen hit a snag</h3>
        <p>
          Something in this view stopped rendering. Your library, addons and playback history are
          untouched.
        </p>
        <div className="empty-actions">
          <button
            type="button"
            className="btn btn-primary"
            onClick={() => (this.chunk ? window.location.reload() : this.setState({ failed: false }))}
          >
            Try again
          </button>
          <button type="button" className="btn btn-text" onClick={() => window.location.reload()}>
            Reload app
          </button>
        </div>
      </div>
    );
  }
}

function Toasts() {
  const { toasts, dismissToast } = useApp();
  // The live region stays mounted so a toast that arrives is announced.
  return (
    <div className="toasts" role="status" aria-live="polite">
      {toasts.map((toast) => (
        <div
          key={toast.id}
          className={`toast toast-${toast.tone}`}
        >
          <Icon
            name={toast.tone === "success" ? "check" : toast.tone === "error" ? "alert" : "info"}
            size={16}
          />
          <span className="toast-copy">
            <span>{toast.text}</span>
            {toast.detail ? <span className="toast-detail">{toast.detail}</span> : null}
          </span>
          <button type="button" onClick={() => dismissToast(toast.id)} aria-label="Dismiss">
            <Icon name="x" size={14} />
          </button>
        </div>
      ))}
    </div>
  );
}

function SiteFooter() {
  return (
    <footer className="site-footer">
      <span className="footer-mark">Duvy</span>
      <p className="footer-note">
        Duvy does not host, store, or distribute any media files. All content is
        sourced from third-party providers.
      </p>
    </footer>
  );
}

function Screen() {
  const { route, booting, bootError, settings, navigate } = useApp();
  const [preview, setPreview] = useState(false);

  // Dev builds can replay first run from Settings without touching saved state.
  useEffect(() => {
    if (!import.meta.env.DEV) return;
    const show = () => setPreview(true);
    const key = (event: KeyboardEvent) => {
      if (event.key === "Escape") setPreview(false);
    };
    window.addEventListener("duvy:preview-onboarding", show);
    window.addEventListener("keydown", key);
    return () => {
      window.removeEventListener("duvy:preview-onboarding", show);
      window.removeEventListener("keydown", key);
    };
  }, []);

  // While something is playing the window shows the native video surface, so
  // the document itself has to stop painting its background.
  useEffect(() => {
    if (route.name === "player") document.documentElement.dataset.video = "true";
    else delete document.documentElement.dataset.video;
  }, [route.name]);

  // Route changes move focus into the new view instead of dropping it on body.
  // Typing in an input (the top search box opens search on the first
  // keystroke) must never lose focus to the page container.
  const mainRef = useRef<HTMLElement | null>(null);
  const firstRoute = useRef(true);
  useEffect(() => {
    if (firstRoute.current) {
      firstRoute.current = false;
      return;
    }
    const active = document.activeElement;
    if (
      active instanceof HTMLInputElement ||
      active instanceof HTMLTextAreaElement ||
      (active as HTMLElement | null)?.isContentEditable
    ) {
      return;
    }
    mainRef.current?.focus({ preventScroll: true });
  }, [route]);

  if (booting) {
    return (
      <div className="boot">
        <div className="boot-mark">
          <LogoMark />
        </div>
        <p className="boot-title">Duvy</p>
      </div>
    );
  }

  if (bootError) {
    return (
      <div className="boot">
        <p className="boot-title">Duvy could not start</p>
        <p className="boot-sub">{bootError}</p>
        <button type="button" className="btn btn-primary" onClick={() => window.location.reload()}>
          Reload
        </button>
      </div>
    );
  }

  // First run owns the window until it is answered or skipped.
  if (settings && !settings.onboarded) {
    return (
      <Suspense fallback={<BootFallback />}>
        <Onboarding />
      </Suspense>
    );
  }

  if (route.name === "player") {
    return (
      <ErrorBoundary>
        <Suspense fallback={<BootFallback />}>
          <PlayerView />
        </Suspense>
      </ErrorBoundary>
    );
  }

  const viewKey = `${route.name}-${
    route.name === "details"
      ? `${route.id}-${route.type}`
      : route.name === "person"
        ? route.id
        : ""
  }`;

  return (
    <div className="app">
      {isBrowserPreview() ? (
        <p className="preview-bar">
          Preview backend: catalogs, sources and playback are fixtures. Install the desktop app
          for real addons.
        </p>
      ) : null}
      <div className="shell">
        <Rail />
        <div className="main">
          <TopBar />
          <main className="view" id="content" tabIndex={-1} ref={mainRef} key={viewKey}>
            <ErrorBoundary key={viewKey}>
              <Suspense fallback={<div className="view-loading" aria-hidden="true" />}>
                {route.name === "home" ? <HomeView /> : null}
                {route.name === "search" ? <SearchView query={route.query} /> : null}
                {route.name === "library" ? <LibraryView /> : null}
                {route.name === "watched" ? <WatchedView /> : null}
                {route.name === "settings" ? <SettingsView section={route.section} /> : null}
                {route.name === "addons" ? <AddonsView /> : null}
                {route.name === "details" ? <DetailsView id={route.id} type={route.type} preview={route.preview} /> : null}
                {route.name === "person" ? <PersonView id={route.id} /> : null}
                {route.name === "cloud" ? (
                  <CloudProvider>
                    <CloudView
                      section={route.section}
                      onSection={(section) => navigate({ name: "cloud", section })}
                    />
                  </CloudProvider>
                ) : null}
              </Suspense>
            </ErrorBoundary>
            <SiteFooter />
          </main>
        </div>
      </div>
      {preview ? (
        <div className="ob-preview">
          <Suspense fallback={<BootFallback />}>
            <Onboarding preview onExit={() => setPreview(false)} />
          </Suspense>
        </div>
      ) : null}
    </div>
  );
}

// The header carries the window buttons once the shell is up; boot, a failed
// boot and first run have no header, so they get the same strip in the corner.
function WindowChrome() {
  const { route, booting, bootError, settings } = useApp();
  const shell = !booting && !bootError && !(settings && !settings.onboarded);
  if (shell || route.name === "player") return null;
  return (
    <div className="chrome-fixed">
      <WindowControls />
    </div>
  );
}

export default function App() {
  return (
    <StoreProvider>
      <Screen />
      <WindowChrome />
      {/* One set of grips for the whole window, player included. */}
      <ResizeEdges />
      {/* Outside the shell so boot and onboarding can report failures too. */}
      <Toasts />
      <ConfirmHost />
      <UpdatePrompt />
      <AppMenu />
    </StoreProvider>
  );
}
