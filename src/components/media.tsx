import {
  Fragment,
  memo,
  useEffect,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent as KeyEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { api } from "../lib/bridge";
import { useApp } from "../lib/store";
import type { Details, MetaPreview, ProgressItem } from "../lib/types";
import {
  airsLabel,
  formatReleaseDateForDisplay,
  formatRuntimeForDisplay,
  mediaStatusLabel,
  placeholderGradient,
  progressPercent,
  remainingLabel,
} from "../lib/format";
import { ContextMenu, Icon, IconButton, type ContextAction } from "./ui";

function initials(name: string) {
  return name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((word) => word[0]?.toUpperCase() ?? "")
    .join(" · ");
}

// The frame is the click surface; this transparent button carries the click so
// the card never nests a play button inside a button role.
const OPEN_LAYER: CSSProperties = {
  position: "absolute",
  inset: 0,
  padding: 0,
  border: 0,
  background: "transparent",
  // The frame draws the focus ring; a second square one inside it reads wrong.
  outline: "none",
};

/** Keyboard path for the right-click menu: ContextMenu key or Shift+F10. */
export function menuFromKey(event: KeyEvent<HTMLElement>) {
  if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return null;
  event.preventDefault();
  const box = event.currentTarget.getBoundingClientRect();
  return { x: box.left + 16, y: box.top + 16 };
}

// Mounted only while the menu is open, so the card itself stays unsubscribed.
function PosterMenu({
  x,
  y,
  item,
  entry,
  onPlay,
  onClose,
}: {
  x: number;
  y: number;
  item: MetaPreview;
  entry?: ProgressItem;
  onPlay?: () => void;
  onClose: () => void;
}) {
  const { playItem, progress: history, markWatched, refreshProgress, notify, watched } = useApp();
  const marked = watched.some((row) => row.metaId === item.id);
  // Cards may not carry an entry; the lookup only costs anything while open.
  const hit = entry ?? history.find((row) => row.metaId === item.id);
  // A finished title is not a resume target.
  const current = marked ? undefined : hit;

  const setWatched = (next: boolean) => {
    const apply = async () => {
      if (next) {
        // A show with no resume point has no episode to mark; the action is
        // hidden in that case, so this only runs for a movie or a real episode.
        const key = current?.key ?? item.id;
        await markWatched(key, item.id, true);
        return;
      }
      // Unmarking a show has to clear every episode, not just the newest one.
      const marks = await api.watched.marks(item.id);
      const keys = marks.length ? marks.map(([key]) => key) : current ? [current.key] : [];
      for (const key of keys) await api.progress.setWatched(key, item.id, false);
      await refreshProgress();
    };
    void apply()
      .then(() => notify(`${item.name} marked as ${next ? "watched" : "unwatched"}`))
      .catch(() => notify("Could not update that", "error"));
  };

  const actions: ContextAction[] = [
    {
      label: current ? "Resume" : "Play",
      icon: "play",
      onSelect: () => (onPlay ? onPlay() : void playItem(item)),
    },
  ];
  if (current) {
    actions.push({
      label: "Start from beginning",
      icon: "replay10",
      onSelect: () => void playItem(item, true),
    });
  }
  // A series with no episode to point at cannot be marked from a card.
  if (marked || current || item.type === "movie") {
    actions.push({
      label: marked ? "Mark as unwatched" : "Mark as watched",
      icon: marked ? "x" : "check",
      onSelect: () => setWatched(!marked),
    });
  }
  if (current) {
    actions.push({
      label: "Remove from continue watching",
      icon: "trash",
      onSelect: () => {
        const rows = history.filter((row) => row.metaId === item.id);
        void Promise.all(rows.map((row) => api.progress.clear(row.key)))
          .then(() => {
            notify(`Removed ${item.name} from continue watching`);
            return refreshProgress();
          })
          .catch(() => notify("Could not clear that progress", "error"));
      },
    });
  }

  return <ContextMenu x={x} y={y} title={item.name} actions={actions} onClose={onClose} />;
}

export const PosterCard = memo(function PosterCard({
  item,
  onOpen,
  onPlay,
  entry,
  caption = false,
  wide = false,
}: {
  item: MetaPreview;
  onOpen: () => void;
  onPlay?: () => void;
  entry?: ProgressItem;
  caption?: boolean;
  wide?: boolean;
}) {
  const [failed, setFailed] = useState(false);
  // Wide cards are landscape rows: the backdrop is the art, poster cropped.
  const artSrc = wide ? item.background ?? item.poster : item.poster;
  // A corrected URL for the same card gets a fresh attempt.
  useEffect(() => setFailed(false), [artSrc]);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const gradient = placeholderGradient(item.name);
  const percent = entry ? progressPercent(entry.position, entry.duration) : 0;
  const shape = item.posterShape?.toLowerCase();
  const shapeClass = shape === "square" || shape === "landscape" ? `is-${shape}` : "is-poster";

  return (
    <article className={`poster-card${wide ? " is-wide" : ""}`}>
      <div
        className={`poster-frame ${shapeClass}`}
        style={{ background: gradient } as CSSProperties}
        onContextMenu={(event) => {
          event.preventDefault();
          setMenu({ x: event.clientX, y: event.clientY });
        }}
      >
        {artSrc && !failed ? (
          <img
            src={artSrc}
            alt=""
            loading="lazy"
            decoding="async"
            onError={() => setFailed(true)}
          />
        ) : (
          <div className="poster-fallback" aria-hidden="true">
            {initials(item.name)}
          </div>
        )}
        {percent > 0 ? (
          <div className="poster-progress">
            <span style={{ width: `${Math.min(100, percent)}%` }} />
          </div>
        ) : null}
        <button
          type="button"
          aria-label={`Open ${item.name}`}
          style={OPEN_LAYER}
          onClick={onOpen}
          onKeyDown={(event) => {
            const at = menuFromKey(event);
            if (at) setMenu(at);
          }}
        />
      </div>
      {caption ? (
        <div className="poster-caption">
          <span className="poster-name">{item.name}</span>
          <span className="poster-sub">
            {[item.releaseInfo, item.type === "series" ? "Show" : "Movie"]
              .filter(Boolean)
              .join(" · ")}
          </span>
        </div>
      ) : null}
      {menu ? (
        <PosterMenu
          x={menu.x}
          y={menu.y}
          item={item}
          entry={entry}
          onPlay={onPlay}
          onClose={() => setMenu(null)}
        />
      ) : null}
    </article>
  );
});

/** Grab-and-drag a scroller like a touch surface; a drag never opens a card. */
export function useDragScroll(ref: RefObject<HTMLElement | null>, rebind?: unknown) {
  useEffect(() => {
    const node = ref.current;
    if (!node) return;
    let start: { x: number; left: number } | null = null;
    let moved = false;

    const down = (event: PointerEvent) => {
      if (event.button !== 0 || event.pointerType !== "mouse") return;
      start = { x: event.clientX, left: node.scrollLeft };
      moved = false;
    };
    const up = () => {
      start = null;
      node.classList.remove("is-dragging");
    };
    const move = (event: PointerEvent) => {
      if (!start) return;
      // A pointer released outside the window never reaches pointerup.
      if (!event.buttons) {
        up();
        return;
      }
      const dx = event.clientX - start.x;
      if (!moved && Math.abs(dx) < 6) return;
      if (!moved) {
        moved = true;
        node.classList.add("is-dragging");
      }
      event.preventDefault();
      node.scrollLeft = start.left - dx;
    };
    const click = (event: MouseEvent) => {
      // Keyboard activation carries no detail, so a stale drag flag cannot eat it.
      if (!event.detail) {
        moved = false;
        return;
      }
      if (!moved) return;
      event.preventDefault();
      event.stopPropagation();
      moved = false;
    };
    const dragStart = (event: DragEvent) => event.preventDefault();

    node.addEventListener("pointerdown", down);
    node.addEventListener("click", click, true);
    node.addEventListener("dragstart", dragStart);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
    return () => {
      node.removeEventListener("pointerdown", down);
      node.removeEventListener("click", click, true);
      node.removeEventListener("dragstart", dragStart);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
  }, [ref, rebind]);
}

export function Row({
  title,
  detail,
  children,
  scrollKey,
}: {
  title: string;
  detail?: ReactNode;
  children: ReactNode;
  /** When this changes, the row jumps back to its first card. */
  scrollKey?: string | null;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  const [atStart, setAtStart] = useState(true);
  const [atEnd, setAtEnd] = useState(false);
  const prevScrollKey = useRef<string | null | undefined>(undefined);

  // A new first card (newest-first rows) must land in view: without this,
  // scroll-snap re-aligns to the previously first card and hides it.
  useEffect(() => {
    const prev = prevScrollKey.current;
    prevScrollKey.current = scrollKey;
    if (prev !== undefined && prev !== scrollKey) {
      scroller.current?.scrollTo({ left: 0, behavior: "auto" });
    }
  }, [scrollKey]);

  const measure = () => {
    const node = scroller.current;
    if (!node) return;
    setAtStart(node.scrollLeft < 8);
    setAtEnd(node.scrollLeft + node.clientWidth >= node.scrollWidth - 8);
  };

  // Cards arrive after the first paint, so the arrows re-measure with them.
  useEffect(measure, [children]);

  const scroll = (direction: number) => {
    const node = scroller.current;
    if (!node) return;
    node.scrollBy({
      left: direction * node.clientWidth * 0.82,
      behavior: reducedMotion() ? "auto" : "smooth",
    });
  };

  // Grab-and-drag the row like a touch surface; a drag never opens a card.
  useDragScroll(scroller);

  return (
    <section className="row">
      <header className="row-head">
        <h2>{title}</h2>
        {detail ? <div className="row-head-right">{detail}</div> : null}
      </header>
      <div className="row-track">
        <div className="row-scroller" ref={scroller} onScroll={measure}>
          {children}
        </div>
        <div className="row-arrows">
          <IconButton
            icon="back"
            label={`Scroll ${title} left`}
            size={18}
            className={atStart ? "is-edge is-hidden" : "is-edge"}
            onClick={() => scroll(-1)}
          />
          <IconButton
            icon="forward"
            label={`Scroll ${title} right`}
            size={18}
            className={atEnd ? "is-edge is-hidden" : "is-edge"}
            onClick={() => scroll(1)}
          />
        </div>
      </div>
    </section>
  );
}

export function ContinueCard({
  entry,
  poster,
  background,
  name,
  subtitle,
  position,
  duration,
  next = false,
  airAt = null,
  onDetails,
  onPlay,
}: {
  entry: ProgressItem;
  poster?: string | null;
  background?: string | null;
  name: string;
  subtitle?: string;
  position: number;
  duration: number;
  next?: boolean;
  /** Release time of the next episode, when it has not aired yet. */
  airAt?: number | null;
  onDetails: () => void;
  onPlay: () => void;
}) {
  const [still, setStill] = useState(poster ?? background ?? null);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const { playItem, progress: history, markWatched, refreshProgress, notify } = useApp();
  const raw = progressPercent(position, duration);
  const percent = Number.isFinite(raw) ? raw : 0;
  const left = duration - position;
  const airs = airAt == null ? null : airsLabel(airAt);
  useEffect(() => {
    setStill(poster ?? background ?? null);
  }, [poster, background]);

  const drop = (label: string, task: Promise<unknown>) => {
    void task
      .then(() => {
        notify(label);
        // The parent list drops the card once the refresh lands; hiding it here
        // would strand it invisible if the readback failed.
        return refreshProgress();
      })
      .catch(() => notify("That did not stick. Try again.", "error"));
  };

  const actions: ContextAction[] = [
    { label: "Go to details", icon: "info", onSelect: onDetails },
    { label: next ? "Play next episode" : "Resume", icon: "play", onSelect: onPlay },
    {
      label: "Start from beginning",
      icon: "replay10",
      onSelect: () =>
        void playItem(
          { id: entry.metaId, type: entry.type, name: entry.name, poster: entry.poster },
          true,
        ),
    },
    {
      label: "Mark as watched",
      icon: "check",
      onSelect: () =>
        drop(`Marked ${name} as watched`, markWatched(entry.key, entry.metaId, true)),
    },
    {
      label: "Remove from continue watching",
      icon: "trash",
      onSelect: () => {
        const keys = history.filter((row) => row.metaId === entry.metaId).map((row) => row.key);
        drop(
          `Removed ${name} from continue watching`,
          Promise.all((keys.length ? keys : [entry.key]).map((key) => api.progress.clear(key))),
        );
      },
    },
  ];

  return (
    <div className="continue-item">
      <div className="continue-frame">
        <button
          type="button"
          className="continue-card"
          aria-label={`${name}${next ? ", next up" : ""}`}
          onClick={onPlay}
          onContextMenu={(event) => {
            event.preventDefault();
            setMenu({ x: event.clientX, y: event.clientY });
          }}
          onKeyDown={(event) => {
            const at = menuFromKey(event);
            if (at) setMenu(at);
          }}
          style={{ background: placeholderGradient(name) } as CSSProperties}
        >
          {still ? (
            <img
              src={still}
              alt=""
              loading="lazy"
              decoding="async"
              // A dead poster falls back to the still, then to the gradient.
              onError={() => setStill(still === poster ? (background ?? null) : null)}
            />
          ) : null}
          {airs ? <span className="continue-air">{airs}</span> : null}
          {next ? <span className="continue-next">Next Up</span> : null}
          {next ? null : (
            <span className="continue-progress">
              <span style={{ width: `${percent}%` }} />
            </span>
          )}
        </button>
        <IconButton
          className="continue-more"
          icon="more"
          size={16}
          label={`More options for ${name}`}
          onClick={(event) => {
            const box = event.currentTarget.getBoundingClientRect();
            setMenu({ x: box.left, y: box.bottom + 8 });
          }}
        />
        {menu ? (
          <ContextMenu
            x={menu.x}
            y={menu.y}
            title={name}
            actions={actions}
            onClose={() => setMenu(null)}
          />
        ) : null}
      </div>
      <div className="continue-caption">
        <span className="continue-name">{name}</span>
        <span className="continue-sub">
          {subtitle ? <>{subtitle} · </> : null}
          {next ? "Next up" : Number.isFinite(left) && left > 0 ? remainingLabel(left) : null}
        </span>
      </div>
    </div>
  );
}

/// The OS setting or the in-app Reduce motion toggle: JS-driven motion
/// (smooth scrolls, hero rotation) must honour both, not just CSS.
function reducedMotion(): boolean {
  return (
    document.documentElement.dataset.motion === "reduced" ||
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

// How long a featured title holds the hero. The dot progress reads from this.
const SLIDE_MS = 9000;

// Hero details, fetched once per title (Nuvio enriches hero rows the same
// way): status, certification and language only exist on the detail record.
const heroDetailCache = new Map<string, Details>();

export function Hero({
  item,
  onOpen,
  onPlay,
  onLibrary,
  inLibrary,
  onNext,
  onSelect,
  index,
  count,
}: {
  item: MetaPreview;
  onOpen: () => void;
  onPlay: () => void;
  onLibrary: () => void;
  inLibrary: boolean;
  onNext?: () => void;
  onSelect?: (index: number) => void;
  index?: number;
  count?: number;
}) {
  const [failed, setFailed] = useState(false);
  const [logoFailed, setLogoFailed] = useState(false);
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const [held, setHeld] = useState(false);
  const paused = hovered || focused || held;
  const [heroDetail, setHeroDetail] = useState<Details | null>(
    () => heroDetailCache.get(`${item.type}:${item.id}`) ?? null,
  );
  useEffect(() => {
    const key = `${item.type}:${item.id}`;
    const cached = heroDetailCache.get(key);
    if (cached) {
      setHeroDetail(cached);
      return;
    }
    let alive = true;
    const timer = window.setTimeout(() => {
      api
        .details(item.id, item.type)
        .then((details) => {
          heroDetailCache.set(key, details);
          if (alive) setHeroDetail(details);
        })
        .catch(() => {});
    }, 400);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [item.id, item.type]);
  // Nuvio's meta rows, ported: details win over the catalog row when present.
  const isSeries = item.type === "series" || item.type === "tv";
  const heroGenre =
    (heroDetail?.genres?.length ? heroDetail.genres : item.genres)?.[0]?.trim() || null;
  const heroRuntime = formatRuntimeForDisplay(heroDetail?.runtime || item.runtime);
  const heroRelease = item.releaseInfo?.trim()
    ? formatReleaseDateForDisplay(item.releaseInfo)
    : null;
  const heroStatusRaw =
    heroDetail?.status?.trim() || item.status?.trim() || null;
  const heroBadges = [
    heroDetail?.certification?.trim() || item.certification?.trim() || null,
    heroStatusRaw ? mediaStatusLabel(heroStatusRaw) : null,
  ].filter(Boolean) as string[];
  const heroLanguage =
    (heroDetail?.originalLanguage || item.originalLanguage)?.trim()?.toUpperCase() || null;
  const heroImdbNum = Number(item.imdbRating);
  const heroImdb =
    Number.isFinite(heroImdbNum) && heroImdbNum > 0 ? heroImdbNum.toFixed(1) : null;
  // Movies with no badges carry the rating on line one; series never do.
  const heroPrimaryImdb = !isSeries && heroBadges.length === 0 ? heroImdb : null;
  const heroSecondaryImdb = heroPrimaryImdb ? null : heroImdb;
  const heroTypeLabel = isSeries
    ? "Series"
    : item.type === "movie"
      ? "Movie"
      : item.type
        ? item.type[0].toUpperCase() + item.type.slice(1)
        : null;
  const heroLineOne = [heroTypeLabel, heroGenre, heroRuntime, heroRelease].filter(
    Boolean,
  ) as string[];
  // Bumped whenever the rotation clock restarts, to replay the dot fill.
  const [run, setRun] = useState(0);
  // The outgoing artwork stays under the incoming one so the crossfade never
  // dips through the black hero background. The first one does not fade in:
  // the hero is already the first frame on screen.
  const [layers, setLayers] = useState<{ item: MetaPreview; animate: boolean }[]>([
    { item, animate: false },
  ]);

  useEffect(() => {
    setLayers((current) =>
      current[current.length - 1]?.item.id === item.id
        ? current
        : [...current.slice(-1), { item, animate: true }],
    );
  }, [item]);

  // A new featured title gets a clean attempt at its artwork.
  useEffect(() => {
    setFailed(false);
    setLogoFailed(false);
  }, [item.id]);
  useEffect(() => setFailed(false), [item.background]);
  useEffect(() => setLogoFailed(false), [item.logo]);

  // Rotate the featured titles; hovering, focusing, an explicit pause, or
  // reduced motion holds the current one.
  useEffect(() => {
    if (!onNext || paused || reducedMotion()) return;
    // Every restart of the clock restarts the dot fill, so the bar always
    // measures the time that is actually left.
    setRun((value) => value + 1);
    const timer = setTimeout(() => {
      if (!reducedMotion()) onNext();
    }, SLIDE_MS);
    return () => clearTimeout(timer);
  }, [item.id, paused, onNext]);

  return (
    <section
      className="hero"
      style={{ "--hero-slide": `${SLIDE_MS}ms` } as CSSProperties}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onFocus={() => setFocused(true)}
      onBlur={(event) => {
        // Moving between the hero's own controls is not leaving the hero.
        if (
          event.relatedTarget instanceof Node &&
          event.currentTarget.contains(event.relatedTarget)
        ) {
          return;
        }
        setFocused(false);
      }}
    >
      {layers.map((layer) => {
        const current = layer.item.id === item.id;
        return (
          <div
            key={layer.item.id}
            className={`hero-cross${layer.animate ? " is-current" : ""}`}
            style={{ background: placeholderGradient(layer.item.name) } as CSSProperties}
            onAnimationEnd={layer.animate ? () => setLayers((all) => all.slice(-1)) : undefined}
          >
            {layer.item.background && !(current && failed) ? (
              <img
                className="hero-backdrop"
                src={layer.item.background}
                alt=""
                fetchPriority="high"
                onError={current ? () => setFailed(true) : undefined}
              />
            ) : null}
            <div className="hero-scrim" />
          </div>
        );
      })}

      <div className="hero-body">
        <div key={item.id} className="hero-enter">
          <h1 className="hero-title">
            {item.logo && !logoFailed ? (
              <img
                className="hero-logo"
                src={item.logo}
                alt={item.name}
                draggable={false}
                onError={() => setLogoFailed(true)}
              />
            ) : (
              item.name
            )}
          </h1>
          <div className="hero-copy">
            <div className="hero-meta">
              {heroLineOne.length || heroPrimaryImdb ? (
                <div className="hero-meta-row">
                  {heroLineOne.map((part, index) => (
                    <Fragment key={index}>
                      {index > 0 ? <span className="hero-meta-sep">•</span> : null}
                      <span>{part}</span>
                    </Fragment>
                  ))}
                  {heroPrimaryImdb ? (
                    <>
                      {heroLineOne.length ? <span className="hero-meta-sep">•</span> : null}
                      <span className="hero-imdb">
                        <span className="imdb-chip">IMDb</span>
                        <span className="hero-imdb-rating">{heroPrimaryImdb}</span>
                      </span>
                    </>
                  ) : null}
                </div>
              ) : null}
              {heroBadges.length || heroSecondaryImdb || heroLanguage ? (
                <div className="hero-meta-row hero-meta-row-2">
                  {heroBadges.length ? (
                    <span className="hero-status-pill">
                      <b>{heroBadges[0]}</b>
                      {heroBadges[1] ? (
                        <>
                          <i>|</i>
                          <b>{heroBadges[1]}</b>
                        </>
                      ) : null}
                    </span>
                  ) : null}
                  {heroSecondaryImdb ? (
                    <>
                      {heroBadges.length ? <span className="hero-meta-sep">•</span> : null}
                      <span className="hero-imdb">
                        <span className="imdb-chip">IMDb</span>
                        <span className="hero-imdb-rating">{heroSecondaryImdb}</span>
                      </span>
                    </>
                  ) : null}
                  {heroLanguage ? (
                    <>
                      {heroBadges.length || heroSecondaryImdb ? (
                        <span className="hero-meta-sep">•</span>
                      ) : null}
                      <span className="hero-lang">{heroLanguage}</span>
                    </>
                  ) : null}
                </div>
              ) : null}
            </div>
            {item.description ? <p className="hero-overview">{item.description}</p> : null}
            <div className="hero-actions">
              <button type="button" className="btn btn-primary" onClick={onPlay}>
                <Icon name="play" size={17} />
                <span>Watch</span>
              </button>
              <button
                type="button"
                className={`hero-icon-btn${inLibrary ? " is-on" : ""}`}
                onClick={onLibrary}
                title={inLibrary ? "Remove from library" : "Add to library"}
                aria-label={inLibrary ? "Remove from library" : "Add to library"}
                aria-pressed={inLibrary}
              >
                <Icon name="library" size={19} />
              </button>
              <button
                type="button"
                className="hero-icon-btn"
                onClick={onOpen}
                title="More info"
                aria-label="More info"
              >
                <Icon name="info" size={19} />
              </button>
            </div>
          </div>
        </div>
      </div>

      {onSelect && typeof index === "number" && typeof count === "number" && count > 1 ? (
        <div className={`hero-pager${paused ? " is-paused" : ""}`}>
          <button
            type="button"
            className="hero-pager-btn"
            aria-label="Previous featured title"
            onClick={() => onSelect((index - 1 + count) % count)}
          >
            <Icon name="back" size={15} />
          </button>
          <div key={run} className="hero-dots" role="group" aria-label="Featured titles">
            {Array.from({ length: count }, (_, dot) => (
              <button
                key={dot}
                type="button"
                className={dot === index ? "hero-dot is-active" : "hero-dot"}
                aria-current={dot === index}
                aria-label={`Featured title ${dot + 1} of ${count}`}
                onClick={() => onSelect(dot)}
              />
            ))}
          </div>
          <button
            type="button"
            className="hero-pager-btn"
            aria-label="Next featured title"
            onClick={() => onSelect((index + 1) % count)}
          >
            <Icon name="forward" size={15} />
          </button>
          {onNext ? (
            <button
              type="button"
              className="hero-pager-btn"
              onClick={(event) => {
                const next = !held;
                setHeld(next);
                // Releasing the hold must actually resume rotation: blur so
                // the focus pause does not keep it frozen on "Resume".
                if (!next) event.currentTarget.blur();
              }}
              aria-pressed={held}
              title={held ? "Resume featured titles" : "Pause featured titles"}
              aria-label={held ? "Resume featured titles" : "Pause featured titles"}
            >
              <Icon name={held ? "play" : "pause"} size={13} />
            </button>
          ) : null}
        </div>
      ) : null}
    </section>
  );
}
