import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type MouseEvent,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";

export type IconName =
  | "home"
  | "search"
  | "library"
  | "puzzle"
  | "settings"
  | "play"
  | "pause"
  | "plus"
  | "check"
  | "x"
  | "back"
  | "forward"
  | "volume"
  | "mute"
  | "subtitle"
  | "external"
  | "trash"
  | "refresh"
  | "sliders"
  | "film"
  | "tv"
  | "chevron"
  | "monitor"
  | "stop"
  | "key"
  | "info"
  | "alert"
  | "download"
  | "expand"
  | "compress"
  | "replay10"
  | "speed"
  | "languages"
  | "aspect"
  | "more"
  | "next"
  | "chapters"
  | "sources"
  | "episodes"
  | "lock"
  | "cloud"
  | "star"
  | "calendar"
  | "clock"
  | "tag"
  | "minus"
  | "bell"
  | "arrowUpRight";

const STROKE: Record<IconName, ReactNode> = {
  replay10: (
    <>
      <path d="M4.6 12a7.4 7.4 0 1 0 2.3-5.3" />
      <path d="M4 4.4v3.8h3.8" />
      <text
        x="12.4"
        y="15.1"
        textAnchor="middle"
        fontSize="7.2"
        fontWeight="600"
        fill="currentColor"
        stroke="none"
      >
        10
      </text>
    </>
  ),
  speed: (
    <>
      <path d="M4.2 17.5a8.4 8.4 0 1 1 15.6 0" />
      <path d="m12 13.6 4.1-4.2" />
      <circle cx="12" cy="14.4" r="1.6" fill="currentColor" stroke="none" />
    </>
  ),
  next: (
    <>
      <path d="M6.5 5.6 15 12l-8.5 6.4z" />
      <path d="M18.6 5.4v13.2" />
    </>
  ),
  languages: (
    <>
      <path d="m5 8 6 6" />
      <path d="m4 14 6-6-2-3" />
      <path d="M2 5h12" />
      <path d="M7 2h1" />
      <path d="m22 22-5-10-5 10" />
      <path d="M14 18h6" />
    </>
  ),
  aspect: (
    <>
      <rect x="3.2" y="5.2" width="17.6" height="13.6" rx="2.2" />
      <path d="M6.4 8.4h11.2M6.4 15.6h11.2" />
    </>
  ),
  more: (
    <>
      <circle cx="5.6" cy="12" r="1.5" fill="currentColor" stroke="none" />
      <circle cx="12" cy="12" r="1.5" fill="currentColor" stroke="none" />
      <circle cx="18.4" cy="12" r="1.5" fill="currentColor" stroke="none" />
    </>
  ),
  expand: (
    <>
      <path d="M8 3H5a2 2 0 0 0-2 2v3" />
      <path d="M21 8V5a2 2 0 0 0-2-2h-3" />
      <path d="M3 16v3a2 2 0 0 0 2 2h3" />
      <path d="M16 21h3a2 2 0 0 0 2-2v-3" />
    </>
  ),
  compress: (
    <>
      <path d="M8 3v3a2 2 0 0 1-2 2H3" />
      <path d="M21 8h-3a2 2 0 0 1-2-2V3" />
      <path d="M3 16h3a2 2 0 0 1 2 2v3" />
      <path d="M16 21v-3a2 2 0 0 1 2-2h3" />
    </>
  ),
  home: (
    <>
      <path d="M3.5 10.5 12 3.5l8.5 7" />
      <path d="M5.5 9.5v10a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-10" />
      <path d="M9.5 20.5v-6h5v6" />
    </>
  ),
  search: (
    <>
      <circle cx="10.8" cy="10.8" r="6.3" />
      <path d="m15.5 15.5 4 4" />
    </>
  ),
  library: (
    <>
      <path d="M4 5.5A1.5 1.5 0 0 1 5.5 4H8a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5.5A1.5 1.5 0 0 1 4 18.5v-13Z" />
      <path d="M11 5h3.5A1.5 1.5 0 0 1 16 6.5v11a1.5 1.5 0 0 1-1.5 1.5H11" />
      <path d="m18 6 2 .6a1 1 0 0 1 .7 1.2l-3 10.6" />
    </>
  ),
  puzzle: (
    <>
      <path d="M9 4.5h2.2a1.3 1.3 0 0 1 1.3 1.3v.9a1.6 1.6 0 0 0 3.2 0v-.9a1.3 1.3 0 0 1 1.3-1.3H19a1 1 0 0 1 1 1v3.2a1.3 1.3 0 0 1-1.3 1.3h-.9a1.6 1.6 0 0 0 0 3.2h.9A1.3 1.3 0 0 1 20 14.5V19a1 1 0 0 1-1 1h-4.4a1.3 1.3 0 0 1-1.3-1.3v-.9a1.6 1.6 0 0 0-3.2 0v.9A1.3 1.3 0 0 1 8.8 20H4.5a1 1 0 0 1-1-1v-4.4a1.3 1.3 0 0 1 1.3-1.3h.9a1.6 1.6 0 0 0 0-3.2h-.9A1.3 1.3 0 0 1 3.5 8.8V5.5a1 1 0 0 1 1-1H9Z" />
    </>
  ),
  settings: (
    <>
      <circle cx="12" cy="12" r="3.1" />
      <path d="M19.4 13.5a7.8 7.8 0 0 0 0-3l1.4-1.1-1.7-3-1.7.7a7.6 7.6 0 0 0-2.6-1.5L14.4 3h-3.4l-.4 2.6a7.6 7.6 0 0 0-2.6 1.5l-1.7-.7-1.7 3 1.4 1.1a7.8 7.8 0 0 0 0 3L4.6 14.6l1.7 3 1.7-.7a7.6 7.6 0 0 0 2.6 1.5l.4 2.6h3.4l.4-2.6a7.6 7.6 0 0 0 2.6-1.5l1.7.7 1.7-3-1.4-1.1Z" />
    </>
  ),
  // A triangle's mass sits a third in from the base, so the path shifts right.
  play: <path d="M8.5 5.2v13.6l11-6.8-11-6.8Z" fill="currentColor" stroke="none" />,
  pause: (
    <>
      <rect x="7" y="5" width="3.4" height="14" rx="1" fill="currentColor" stroke="none" />
      <rect x="13.6" y="5" width="3.4" height="14" rx="1" fill="currentColor" stroke="none" />
    </>
  ),
  plus: <path d="M12 5v14M5 12h14" />,
  check: <path d="m5 12.5 4.5 4.5L19 7" />,
  x: <path d="m6 6 12 12M18 6 6 18" />,
  back: <path d="M15.5 5 8 12l7.5 7" />,
  forward: <path d="M8.5 5 16 12l-7.5 7" />,
  volume: (
    <>
      <polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" />
      <path d="M15.54 8.46a5 5 0 0 1 0 7.07" />
      <path d="M19.07 4.93a10 10 0 0 1 0 14.14" />
    </>
  ),
  mute: (
    <>
      <polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" />
      <path d="m22 9-6 6M16 9l6 6" />
    </>
  ),
  subtitle: (
    <>
      <rect x="3" y="5.5" width="18" height="13" rx="2.5" />
      <path d="M7 12h4M13 12h4M7 15.5h6M15 15.5h2" />
    </>
  ),
  external: (
    <>
      <path d="M13 5h6v6" />
      <path d="M19 5l-8 8" />
      <path d="M18 14v4.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10" />
    </>
  ),
  arrowUpRight: <path d="M7 17 17 7M9 7h8v8" />,
  bell: (
    <>
      <path d="M6 9a6 6 0 1 1 12 0c0 5 2 6 2 6H4s2-1 2-6" />
      <path d="M10 20a2 2 0 0 0 4 0" />
    </>
  ),
  trash: (
    <>
      <path d="M4.5 7h15M9 7V4.5h6V7" />
      <path d="M6.5 7l.8 12a1.5 1.5 0 0 0 1.5 1.4h6.4a1.5 1.5 0 0 0 1.5-1.4L17.5 7" />
      <path d="M10.5 11v5.5M13.5 11v5.5" />
    </>
  ),
  refresh: (
    <>
      <path d="M20 12a8 8 0 1 1-2.4-5.7" />
      <path d="M20 4v5h-5" />
    </>
  ),
  sliders: (
    <>
      <path d="M4 7h9M17 7h3M4 12h3M11 12h9M4 17h11M19 17h1" />
      <circle cx="15" cy="7" r="2" />
      <circle cx="9" cy="12" r="2" />
      <circle cx="17" cy="17" r="2" />
    </>
  ),
  film: (
    <>
      <rect x="3" y="4.5" width="18" height="15" rx="2" />
      <path d="M7.5 4.5v15M16.5 4.5v15M3 12h18M3 8.2h4.5M3 15.8h4.5M16.5 8.2H21M16.5 15.8H21" />
    </>
  ),
  tv: (
    <>
      <rect x="3" y="6.5" width="18" height="12" rx="2" />
      <path d="m8 3.5 4 3 4-3" />
    </>
  ),
  chevron: <path d="m9 6 6 6-6 6" />,
  star: (
    <path
      d="M12 3.6l2.5 5.1 5.6.8-4 3.9.9 5.6-5-2.6-5 2.6.9-5.6-4-3.9 5.6-.8Z"
      fill="currentColor"
      stroke="none"
    />
  ),
  calendar: (
    <>
      <rect x="3.5" y="5" width="17" height="15" rx="2" />
      <path d="M8 3v4M16 3v4M3.5 10h17" />
    </>
  ),
  clock: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 7.5V12l3 1.8" />
    </>
  ),
  tag: (
    <>
      <path d="M12.6 3.4a2 2 0 0 0-1.4-.6H4.4a1.6 1.6 0 0 0-1.6 1.6v6.8a2 2 0 0 0 .6 1.4l7.6 7.6a2 2 0 0 0 2.8 0l6-6a2 2 0 0 0 0-2.8Z" />
      <circle cx="8" cy="8" r="1.2" fill="currentColor" stroke="none" />
    </>
  ),
  stop: <rect x="7" y="7" width="10" height="10" rx="2" fill="currentColor" stroke="none" />,
  monitor: (
    <>
      <rect x="3" y="4.5" width="18" height="12.5" rx="2" />
      <path d="M9 20.5h6M12 17v3.5" />
    </>
  ),
  key: (
    <>
      <circle cx="8" cy="12" r="3.5" />
      <path d="M11.5 12H21M17 12v3M20 12v2.5" />
    </>
  ),
  info: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 11v5.5M12 7.8v.4" />
    </>
  ),
  alert: (
    <>
      <path d="M12 4.2 21 19.4H3L12 4.2Z" />
      <path d="M12 9.8v4.2M12 16.9v.3" />
    </>
  ),
  download: (
    <>
      <path d="M12 4v11M7.5 11l4.5 4.5L16.5 11" />
      <path d="M4.5 19.5h15" />
    </>
  ),
  chapters: (
    <>
      <path d="M9 6.5h11M9 12h11M9 17.5h11" />
      <circle cx="4.6" cy="6.5" r="1.2" fill="currentColor" stroke="none" />
      <circle cx="4.6" cy="12" r="1.2" fill="currentColor" stroke="none" />
      <circle cx="4.6" cy="17.5" r="1.2" fill="currentColor" stroke="none" />
    </>
  ),
  sources: (
    <>
      <path d="M12 3.5 20.5 8 12 12.5 3.5 8 12 3.5Z" />
      <path d="m3.5 12.4 8.5 4.5 8.5-4.5" />
      <path d="m3.5 16.7 8.5 4.5 8.5-4.5" />
    </>
  ),
  episodes: (
    <>
      <rect x="3" y="8" width="18" height="12" rx="2" />
      <path d="M6.5 4.5h11M5.5 6.2h13" />
    </>
  ),
  lock: (
    <>
      <rect x="4.8" y="10.5" width="14.4" height="9.5" rx="2.2" />
      <path d="M8.4 10.5V8a3.6 3.6 0 0 1 7.2 0v2.5" />
    </>
  ),
  minus: <path d="M5 12h14" />,
  cloud: <path d="M18 10h-1.26A8 8 0 1 0 9 20h9a5 5 0 0 0 0-10Z" />,
};

export function Icon({
  name,
  size = 18,
  className,
  style,
}: {
  name: IconName;
  size?: number;
  className?: string;
  style?: CSSProperties;
}) {
  return (
    <svg
      className={className}
      style={style}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={size >= 32 ? 1.2 : size <= 16 ? 2 : 1.6}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {STROKE[name]}
    </svg>
  );
}

export function Button({
  children,
  onClick,
  variant = "ghost",
  icon,
  disabled,
  title,
  type = "button",
  full,
  "aria-expanded": ariaExpanded,
  "aria-controls": ariaControls,
  "aria-pressed": ariaPressed,
  "aria-haspopup": ariaHaspopup,
  autoFocus,
}: {
  children?: ReactNode;
  onClick?: () => void;
  variant?: "primary" | "ghost" | "soft" | "danger" | "text";
  icon?: IconName;
  disabled?: boolean;
  title?: string;
  type?: "button" | "submit";
  full?: boolean;
  "aria-expanded"?: boolean;
  "aria-controls"?: string;
  "aria-pressed"?: boolean;
  "aria-haspopup"?: boolean | "menu" | "dialog" | "true" | "false";
  autoFocus?: boolean;
}) {
  return (
    <button
      type={type}
      className={`btn btn-${variant}${full ? " btn-full" : ""}`}
      onClick={onClick}
      disabled={disabled}
      title={title}
      aria-expanded={ariaExpanded}
      aria-controls={ariaControls}
      aria-pressed={ariaPressed}
      aria-haspopup={ariaHaspopup}
      autoFocus={autoFocus}
    >
      {icon ? <Icon name={icon} size={17} /> : null}
      {children ? <span>{children}</span> : null}
    </button>
  );
}

export function IconButton({
  icon,
  onClick,
  label,
  active,
  disabled,
  size = 18,
  className,
}: {
  icon: IconName;
  onClick?: (event: MouseEvent<HTMLButtonElement>) => void;
  label: string;
  active?: boolean;
  disabled?: boolean;
  size?: number;
  className?: string;
}) {
  return (
    <button
      type="button"
      className={`icon-btn${active ? " is-active" : ""}${className ? ` ${className}` : ""}`}
      onClick={onClick}
      aria-label={label}
      aria-pressed={active === undefined ? undefined : active}
      title={label}
      disabled={disabled}
    >
      <Icon name={icon} size={size} />
    </button>
  );
}

const FOCUSABLE =
  'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';

/** Keeps Tab inside a modal and puts the rest of the app out of reach. */
export function useFocusTrap<T extends HTMLElement = HTMLElement>(active = true) {
  const ref = useRef<T | null>(null);

  useEffect(() => {
    const node = ref.current;
    if (!active || !node) return;

    // Everything beside each ancestor of the dialog is inert while it is open.
    const hidden: HTMLElement[] = [];
    for (let el: HTMLElement | null = node; el && el !== document.body; el = el.parentElement) {
      for (const sibling of Array.from(el.parentElement?.children ?? [])) {
        if (sibling === el || !(sibling instanceof HTMLElement) || sibling.inert) continue;
        sibling.inert = true;
        hidden.push(sibling);
      }
    }

    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Tab") return;
      const items = Array.from(node.querySelectorAll<HTMLElement>(FOCUSABLE));
      if (!items.length) {
        event.preventDefault();
        return;
      }
      const first = items[0];
      const last = items[items.length - 1];
      const at = document.activeElement;
      const inside = Boolean(at && node.contains(at));
      if (event.shiftKey && (!inside || at === first || at === node)) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && (!inside || at === last)) {
        event.preventDefault();
        first.focus();
      }
    };

    node.addEventListener("keydown", onKey);
    return () => {
      node.removeEventListener("keydown", onKey);
      hidden.forEach((el) => (el.inert = false));
    };
  }, [active]);

  return ref;
}

export interface ContextAction {
  label: string;
  icon?: IconName;
  disabled?: boolean;
  danger?: boolean;
  onSelect: () => void;
}

// Right-click menu, portalled so scrollers cannot clip it.
export function ContextMenu({
  x,
  y,
  title,
  actions,
  onClose,
}: {
  x: number;
  y: number;
  title?: string;
  actions: ContextAction[];
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const opener = useRef<HTMLElement | null>(null);
  const [at, setAt] = useState({ left: x, top: y });

  useLayoutEffect(() => {
    const node = ref.current;
    if (!node) return;
    // Remember who opened the menu so focus can go back there on close.
    if (!opener.current) opener.current = document.activeElement as HTMLElement | null;
    const box = node.getBoundingClientRect();
    setAt({
      left: Math.max(8, Math.min(x, window.innerWidth - box.width - 8)),
      top: Math.max(8, Math.min(y, window.innerHeight - box.height - 8)),
    });
    // preventScroll: focusing must not fire the scroll listener that closes the menu.
    // The menu itself takes focus: focusing the first row would paint it as
    // picked before the user has chosen anything.
    node.focus({ preventScroll: true });
  }, [x, y]);

  const keyboardClose = useRef(false);
  useEffect(
    () => () => {
      // Keyboard closes hand focus back to the opener (activeElement is the
      // dying menu at cleanup time, so record the intent when it happens);
      // an outside click already placed focus somewhere deliberate.
      if (keyboardClose.current) {
        opener.current?.focus?.({ preventScroll: true });
        return;
      }
      const at = document.activeElement;
      if (!at || at === document.body) opener.current?.focus?.();
    },
    [],
  );

  useEffect(() => {
    const onPointer = (event: PointerEvent) => {
      if (!ref.current?.contains(event.target as Node)) onClose();
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      // A modal dialog above the menu owns this Escape (same-node capture
      // listeners cannot defer to each other via stopPropagation).
      if (document.querySelector('[aria-modal="true"]')) return;
      event.stopPropagation();
      keyboardClose.current = true;
      onClose();
    };
    window.addEventListener("pointerdown", onPointer, true);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("resize", onClose);
    window.addEventListener("scroll", onClose, true);
    return () => {
      window.removeEventListener("pointerdown", onPointer, true);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("resize", onClose);
      window.removeEventListener("scroll", onClose, true);
    };
  }, [onClose]);

  return createPortal(
    <div
      ref={ref}
      role="menu"
      aria-label={title || "Menu"}
      className="ctx"
      tabIndex={-1}
      style={{ left: at.left, top: at.top }}
      onContextMenu={(event) => event.preventDefault()}
      // Portals bubble through the React tree, so a click here would also hit
      // the card that opened the menu and start playing.
      onClick={(event) => event.stopPropagation()}
      onKeyDown={(event) => {
        if (event.key === "Tab") {
          // Tab leaves the menu and hands focus back to whatever opened it.
          event.preventDefault();
          keyboardClose.current = true;
          onClose();
          return;
        }
        if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
        event.preventDefault();
        const items = Array.from(
          ref.current?.querySelectorAll<HTMLButtonElement>(".ctx-item:not(:disabled)") ?? [],
        );
        if (!items.length) return;
        const index = items.indexOf(document.activeElement as HTMLButtonElement);
        const step = event.key === "ArrowDown" ? 1 : -1;
        // Nothing is focused when the menu opens, so down starts at the top and
        // up starts at the bottom.
        const next =
          index < 0 ? (step > 0 ? 0 : items.length - 1) : (index + step + items.length) % items.length;
        items[next]?.focus();
      }}
    >
      {title ? (
        <div className="ctx-head">
          <p className="ctx-title">{title}</p>
        </div>
      ) : null}
      {actions.map((action, index) => (
        <button
          key={`${index}-${action.label}`}
          type="button"
          role="menuitem"
          className={`ctx-item${action.icon === "play" ? " is-primary" : ""}${action.danger ? " is-danger" : ""}`}
          disabled={action.disabled}
          onClick={(event) => {
            // Only a keyboard activation (detail 0) restores focus to the
            // opener; a mouse pick leaves focus where the action put it.
            if (event.detail === 0) keyboardClose.current = true;
            onClose();
            action.onSelect();
          }}
        >
          {action.icon ? <Icon name={action.icon} size={16} /> : <span className="ctx-gap" />}
          <span className="ctx-label">{action.label}</span>
        </button>
      ))}
    </div>,
    document.body,
  );
}

export function Toggle({
  checked,
  onChange,
  label,
  disabled,
}: {
  checked: boolean;
  onChange: (value: boolean) => void;
  label: string;
  disabled?: boolean;
}) {
  // A handler that returns its save promise disables the switch until the
  // save lands, so rapid clicks cannot re-send the same value or lose intent.
  const [busy, setBusy] = useState(false);
  const click = () => {
    const result: unknown = onChange(!checked);
    if (result instanceof Promise) {
      setBusy(true);
      void result.finally(() => setBusy(false));
    }
  };
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      title={label}
      className={`toggle${checked ? " is-on" : ""}`}
      onClick={click}
      disabled={disabled || busy}
    >
      <span className="toggle-knob" />
    </button>
  );
}

export function Badge({
  children,
  tone = "neutral",
}: {
  children: ReactNode;
  tone?: "neutral" | "accent" | "good" | "warn";
}) {
  return <span className={`badge badge-${tone}`}>{children}</span>;
}

/** IMDb wordmark, inline so it ships offline and stays crisp at any size. */
export function ImdbMark({ height = 12 }: { height?: number }) {
  return (
    <svg
      className="imdb-mark"
      viewBox="0 0 46 22"
      height={height}
      width={height * (46 / 22)}
      role="img"
      aria-label="IMDb"
    >
      <rect width="46" height="22" rx="3" fill="#F5C518" />
      <text
        x="23"
        y="11"
        textAnchor="middle"
        dominantBaseline="central"
        fontFamily="Inter, sans-serif"
        fontSize="13"
        fontWeight="900"
        fill="#000"
      >
        IMDb
      </text>
    </svg>
  );
}

/** The Duvy mark on its own: the app icon, drawn as one filled path. */
export function LogoMark({ size = 72 }: { size?: number }) {
  return (
    <svg viewBox="0 0 100 100" width={size} height={size} aria-hidden="true">
      <path
        fill="var(--accent)"
        fillRule="evenodd"
        d="M23.65 14H44.35A36 36 0 0 1 44.35 86H23.65Z M39.5 28L67 50L39.5 72Z"
      />
    </svg>
  );
}

export function Spinner({ label }: { label?: string }) {
  return (
    <span className="spinner-wrap" role="status" aria-live="polite">
      <span className="spinner" />
      {label ? <span className="spinner-label">{label}</span> : null}
    </span>
  );
}

const times = (count: number) => Array.from({ length: count }, (_, index) => index);

/** A shimmering silhouette of the screen that is arriving, under a bold caption
 * so a wait reads as progress instead of an empty page. */
export function Loading({
  label,
  variant = "grid",
  count = variant === "list" ? 4 : 8,
}: {
  label: string;
  variant?: "detail" | "grid" | "rows" | "list";
  count?: number;
}) {
  return (
    <div className="loading" role="status" aria-live="polite">
      <div className="loading-head">
        <span className="spinner" aria-hidden="true" />
        <p className="loading-label">{label}</p>
      </div>
      <div className="loading-body" aria-hidden="true">
        {variant === "detail" ? (
          <div className="ld-detail">
            <div className="ld-hero">
              <span className="sk ld-poster" />
              <div className="ld-info">
                <span className="sk ld-title" />
                <span className="sk ld-title is-short" />
                <span className="ld-chips">
                  {times(4).map((index) => (
                    <span className="sk" key={index} />
                  ))}
                </span>
                {times(3).map((index) => (
                  <span className={`sk ld-copy${index === 2 ? " is-short" : ""}`} key={index} />
                ))}
                <span className="ld-actions">
                  <span className="sk ld-button" />
                  <span className="sk ld-button is-quiet" />
                </span>
              </div>
            </div>
            <div className="ld-cast">
              {times(6).map((index) => (
                <span className="ld-person" key={index}>
                  <span className="sk ld-face" />
                  <span className="sk ld-name" />
                </span>
              ))}
            </div>
          </div>
        ) : variant === "rows" ? (
          <div className="ld-rows">
            {times(2).map((row) => (
              <div className="ld-section" key={row}>
                <span className="sk ld-head" />
                <div className="ld-strip">
                  {times(6).map((index) => (
                    <span className="sk ld-tile" key={index} />
                  ))}
                </div>
              </div>
            ))}
          </div>
        ) : variant === "list" ? (
          <div className="ld-list">
            {times(count).map((index) => (
              <div className="ld-row" key={index}>
                <span className="sk ld-thumb" />
                <span className="ld-row-text">
                  <span className="sk ld-copy" />
                  <span className="sk ld-copy is-short" />
                </span>
              </div>
            ))}
          </div>
        ) : (
          <div className="ld-grid">
            {times(count).map((index) => (
              <span className="ld-card" key={index}>
                <span className="sk ld-tile" />
                <span className="sk ld-copy" />
                <span className="sk ld-copy is-short" />
              </span>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

export function EmptyState({
  title,
  body,
  action,
  icon = "info",
}: {
  title: string;
  body?: string;
  action?: ReactNode;
  /** `null` for states that should not carry a mark at all. */
  icon?: IconName | null;
}) {
  return (
    <div className="empty-state">
      {icon ? <Icon name={icon} size={26} className="empty-icon" /> : null}
      <h3>{title}</h3>
      {body ? <p>{body}</p> : null}
      {action}
    </div>
  );
}
