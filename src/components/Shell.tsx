import { useEffect, useRef, useState } from "react";
import { useApp, usePlayer, type Route } from "../lib/store";
import { WindowControls } from "./TitleBar";
import { Icon, IconButton, type IconName } from "./ui";

const RAIL: { route: Route; label: string; icon: IconName }[] = [
  { route: { name: "home" }, label: "Home", icon: "home" },
  { route: { name: "library" }, label: "Library", icon: "library" },
  { route: { name: "watched" }, label: "Watched", icon: "calendar" },
  { route: { name: "addons" }, label: "Addons", icon: "puzzle" },
];

// A title page keeps Home lit, and watched history lives inside Library.
function isActive(route: Route, target: Route) {
  if (target.name === "home")
    return route.name === "home" || route.name === "details" || route.name === "person";
  if (target.name === "library") return route.name === "library";
  if (target.name === "addons") return route.name === "addons";
  return route.name === target.name;
}

/** Icon-only left rail: navigation centered, settings pinned to the bottom. */
export function Rail() {
  const { navigate, route } = useApp();
  return (
    <nav className="rail" aria-label="Primary">
      <span className="rail-spacer" aria-hidden="true" />
      {RAIL.map((item) => {
        const active = isActive(route, item.route);
        return (
          <button
            key={item.label}
            type="button"
            className={`rail-btn${active ? " is-active" : ""}`}
            onClick={() => navigate(item.route)}
            aria-current={active ? "page" : undefined}
            aria-label={item.label}
            title={item.label}
          >
            <Icon name={item.icon} size={23} />
          </button>
        );
      })}
      <span className="rail-spacer" aria-hidden="true" />
      <button
        type="button"
        className={`rail-btn${route.name === "settings" ? " is-active" : ""}`}
        onClick={() => navigate({ name: "settings" })}
        aria-current={route.name === "settings" ? "page" : undefined}
        aria-label="Settings"
        title="Settings"
      >
        <Icon name="settings" size={23} />
      </button>
    </nav>
  );
}

// Isolated so player ticks do not re-render the whole header.
function NowPlaying() {
  const { navigate } = useApp();
  const player = usePlayer();
  if (!player) return null;
  return (
    <button type="button" className="now-playing" onClick={() => navigate({ name: "player" })}>
      <span className="now-playing-dot" />
      <span className="now-playing-title">{player.session?.name ?? player.title ?? "Playing"}</span>
    </button>
  );
}

export function TopBar() {
  const { navigate, back, route, addons, confirmRequest, fullscreen, requestFullscreen } =
    useApp();
  const [text, setText] = useState("");
  const searchRef = useRef<HTMLInputElement | null>(null);
  const liveTimer = useRef<number | undefined>(undefined);

  // The search page's own box drives the route on submit; while the top box
  // holds focus it is the source of truth, so syncing would trim mid-word.
  useEffect(() => {
    if (route.name === "search" && document.activeElement !== searchRef.current) {
      setText(route.query ?? "");
    }
  }, [route]);

  useEffect(() => () => window.clearTimeout(liveTimer.current), []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || confirmRequest) return;
      const target = event.target as HTMLElement | null;
      const typing =
        target?.tagName === "INPUT" ||
        target?.tagName === "TEXTAREA" ||
        target?.tagName === "SELECT" ||
        target?.isContentEditable;
      if (typing) return;
      if (
        (event.key === "/" && !event.ctrlKey && !event.metaKey && !event.altKey) ||
        (event.key.toLowerCase() === "k" && (event.ctrlKey || event.metaKey))
      ) {
        event.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [confirmRequest]);

  return (
    <header
      className={`topbar${route.name === "details" ? " topbar-detail" : ""}`}
      data-tauri-drag-region
    >
      <a
        className="skip-link"
        href="#content"
        onClick={(event) => {
          event.preventDefault();
          document.getElementById("content")?.focus({ preventScroll: true });
        }}
      >
        Skip to content
      </a>
      <div className="topbar-left" data-tauri-drag-region>
        {route.name !== "home" ? <IconButton icon="back" label="Back" onClick={back} /> : null}
      </div>

      <form
        className="topbar-search"
        role="search"
        onSubmit={(event) => {
          event.preventDefault();
          const query = text.trim();
          navigate({ name: "search", query: query || undefined });
        }}
      >
        <input
          ref={searchRef}
          value={text}
          // Clicking alone opens nothing. Typing (or pasting a link) opens
          // the search page; continued typing updates it live, debounced.
          onChange={(event) => {
            const next = event.target.value;
            setText(next);
            window.clearTimeout(liveTimer.current);
            const query = next.trim();
            if (query.includes("://")) {
              navigate({ name: "search", query });
              return;
            }
            if (route.name !== "search" && query) navigate({ name: "search" });
            if (route.name === "search" || query) {
              liveTimer.current = window.setTimeout(() => {
                navigate({ name: "search", query: query || undefined });
              }, 250);
            }
          }}
          placeholder="Search or paste link"
          aria-label="Search or paste link"
          spellCheck={false}
        />
        <Icon name="search" size={18} />
      </form>

      <div className="topbar-right" data-tauri-drag-region>
        {addons.length === 0 ? (
          <button
            type="button"
            className="pill pill-warn"
            onClick={() => navigate({ name: "settings", section: "addons" })}
          >
            <Icon name="puzzle" size={14} /> No addons
          </button>
        ) : null}
        <NowPlaying />
        <IconButton
          icon="expand"
          label={fullscreen ? "Exit full screen" : "Full screen"}
          onClick={() => void requestFullscreen(!fullscreen)}
        />
        <WindowControls />
      </div>
    </header>
  );
}
