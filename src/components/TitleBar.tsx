import { useCallback, useEffect, useRef, useState } from "react";
import {
  currentMonitor,
  getCurrentWindow,
  PhysicalPosition,
  PhysicalSize,
} from "@tauri-apps/api/window";
import { isTauri } from "../lib/bridge";
import { useApp } from "../lib/store";
import { Icon } from "./ui";

// Frameless windows lose the OS resize border, so each edge gets an invisible
// strip that hands the drag back to the window manager.
type Edge =
  | "North"
  | "South"
  | "East"
  | "West"
  | "NorthEast"
  | "NorthWest"
  | "SouthEast"
  | "SouthWest";

const EDGES: Array<[string, Edge]> = [
  ["north", "North"],
  ["south", "South"],
  ["east", "East"],
  ["west", "West"],
  ["north-east", "NorthEast"],
  ["north-west", "NorthWest"],
  ["south-east", "SouthEast"],
  ["south-west", "SouthWest"],
];

// A refused window call must not surface as an unhandled rejection.
const run = (task: Promise<unknown>) => void task.catch(() => {});

export function ResizeEdges() {
  if (!isTauri()) return null;
  const win = getCurrentWindow();
  return (
    <>
      {EDGES.map(([side, direction]) => (
        <div
          key={side}
          className={`resize-edge resize-${side}`}
          aria-hidden="true"
          onPointerDown={(event) => {
            event.preventDefault();
            run(win.startResizeDragging(direction));
          }}
        />
      ))}
    </>
  );
}

/**
 * The window buttons live inline at the end of the app's own header row.
 * `player` drops fullscreen, which the player already owns.
 */
export function WindowControls({ variant = "app" }: { variant?: "app" | "player" }) {
  const { fullscreen, requestFullscreen } = useApp();
  const [maximized, setMaximized] = useState(false);
  const savedRect = useRef<{ size: PhysicalSize; pos: PhysicalPosition } | null>(null);
  const shellControls = variant === "app";

  // Native maximize stops at the work area (above the taskbar), stranding
  // that strip even when the taskbar is auto-hidden. Ours fills the monitor.
  const fillMonitor = useCallback(async () => {
    const win = getCurrentWindow();
    const monitor = await currentMonitor();
    if (!monitor) return false;
    await win.setPosition(new PhysicalPosition(monitor.position.x, monitor.position.y));
    await win.setSize(new PhysicalSize(monitor.size.width, monitor.size.height));
    return true;
  }, []);

  const toggleBig = useCallback(async () => {
    const win = getCurrentWindow();
    if (!maximized) {
      try {
        const [size, pos] = await Promise.all([win.outerSize(), win.outerPosition()]);
        savedRect.current = { size, pos };
      } catch {
        savedRect.current = null;
      }
      if (await fillMonitor()) setMaximized(true);
    } else {
      const saved = savedRect.current;
      if (saved) {
        await win.setPosition(saved.pos);
        await win.setSize(saved.size);
      } else {
        await win.unmaximize();
      }
      setMaximized(false);
    }
  }, [maximized, fillMonitor]);

  // The window opens native-maximized; stretch it over the taskbar strip.
  useEffect(() => {
    if (!isTauri()) return;
    let alive = true;
    void (async () => {
      try {
        if (await getCurrentWindow().isMaximized()) {
          if ((await fillMonitor()) && alive) setMaximized(true);
        }
      } catch {}
    })();
    return () => {
      alive = false;
    };
  }, [fillMonitor]);

  const toggleFullscreen = useCallback(async () => {
    // The shared controller drops a repeat and reports a refusal, so a failed
    // toggle leaves the button on the real state.
    await requestFullscreen(!fullscreen);
  }, [fullscreen, requestFullscreen]);

  useEffect(() => {
    if (!fullscreen || !shellControls) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (document.querySelector('[role="dialog"], [aria-modal="true"]')) return;
      void toggleFullscreen();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [fullscreen, shellControls, toggleFullscreen]);

  // The browser preview has no window to move, so it gets no fake chrome.
  if (!isTauri()) return null;
  const win = getCurrentWindow();

  return (
    <div className="win-bar">
      {shellControls ? (
        <button
          type="button"
          className="win-btn"
          aria-label={fullscreen ? "Exit fullscreen" : "Fullscreen"}
          title={fullscreen ? "Exit fullscreen" : "Fullscreen"}
          onClick={() => void toggleFullscreen()}
        >
          <Icon name={fullscreen ? "compress" : "expand"} size={17} />
        </button>
      ) : null}
      <button
        type="button"
        className="win-btn win-btn-frame"
        aria-label="Minimise"
        title="Minimise"
        onClick={() => run(win.minimize())}
      >
        <svg viewBox="0 0 10 10" aria-hidden="true">
          <path d="M1 5h8" />
        </svg>
      </button>
      <button
        type="button"
        className="win-btn win-btn-frame"
        aria-label={maximized ? "Restore" : "Maximise"}
        title={maximized ? "Restore" : "Maximise"}
        onClick={() => void toggleBig().catch(() => {})}
      >
        <svg viewBox="0 0 10 10" aria-hidden="true">
          {maximized ? <path d="M3 1.5h5.5V7M1.5 3H7v5.5H1.5z" /> : <path d="M1.5 1.5h7v7h-7z" />}
        </svg>
      </button>
      <button
        type="button"
        className="win-btn win-btn-frame is-close"
        aria-label="Close"
        title="Close"
        onClick={() => run(win.close())}
      >
        <svg viewBox="0 0 10 10" aria-hidden="true">
          <path d="M1.5 1.5l7 7M8.5 1.5l-7 7" />
        </svg>
      </button>
    </div>
  );
}
