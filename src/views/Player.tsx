import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import type {
  CSSProperties,
  PointerEvent as ReactPointerEvent,
  ReactNode,
  RefObject,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import { api, isBrowserPreview, isTauri } from "../lib/bridge";
import {
  noSourceError,
  pickSource,
  rememberSource,
  rememberSubtitle,
  rememberedPack,
  rememberedSource,
  rememberedSubtitle,
  type SubtitleMemory,
  useApp,
  usePlayer,
} from "../lib/store";
import { rememberedLogo } from "../lib/art";
import type {
  Details,
  ParentalEntry,
  PlayerSnapshot,
  ProgressItem,
  StreamOption,
  SubtitleTrack,
  Video,
} from "../lib/types";
import { ContextMenu, Icon, LogoMark, Spinner, useFocusTrap } from "../components/ui";
import { WindowControls } from "../components/TitleBar";
import { findSkip, type SkipEntry } from "../components/player/skip";
import {
  bufferPercent,
  byFileSize,
  episodeCode,
  formatTime,
  progressPercent,
  runtimeLabel,
  seasonLabel,
} from "../lib/format";
import "../components/player/player.css";

import {
  SPEEDS,
  NEXT_LEAD,
  NEXT_DELAY,
  SUB_STYLE_KEY,
  VIDEO_MODE_KEY,
  VOLUME_KEY,
  MAX_VOLUME,
  OFF,
  SUB_COLORS,
  OUTLINE_COLORS,
  VIDEO_MODES,
  VideoMode,
  Surface,
  SubtitleStyle,
  Hud,
  DEFAULT_SUB_STYLE,
  customStyle,
  NO_VARIANTS,
  langLabel,
  readVideoMode,
  readVolume,
  SubVariant,
  SubGroup,
  groupSubtitles,
  withoutLoadedAddon,
  whole,
  tenths,
  mpvBackground,
  mpvColor,
  delayLabel,
  readSubtitleStyle,
  sameSource,
  magnetFor,
  useReturnFocus,
} from "../components/player/hud";

type LoadedSub = { lang: string; label?: string; url: string; addon?: string };

const GUIDE_LABELS: Record<ParentalEntry["category"], string> = {
  nudity: "Sex & nudity",
  violence: "Violence & gore",
  profanity: "Profanity",
  alcohol: "Alcohol & drugs",
  frightening: "Frightening",
};

/** IMDb's parents guide, shown once as the picture starts. */
function ParentalGuide({
  warnings,
  leaving,
  onGone,
}: {
  warnings: ParentalEntry[];
  leaving: boolean;
  onGone: () => void;
}) {
  return (
    <aside
      className={leaving ? "pv-guide is-leaving" : "pv-guide"}
      aria-label="Parents guide"
      // Only the card's own exit ends it; the rows animate too, and they bubble.
      onAnimationEnd={(event) => {
        if (leaving && event.target === event.currentTarget) onGone();
      }}
    >
      <ul className="pv-guide-list">
        {warnings.map((warning, index) => (
          <li
            key={warning.category}
            className="pv-guide-row"
            data-severity={warning.severity}
            style={{ "--row": index } as CSSProperties}
          >
            <span className="pv-guide-label">{GUIDE_LABELS[warning.category]}</span>
            {/* Severity as a meter: three ticks, colour for the tone. The word
                stays for screen readers, which cannot count ticks. */}
            <span className="pv-guide-meter" aria-hidden="true">
              <i />
              <i />
              <i />
            </span>
            <span className="pv-guide-say">{warning.severity}</span>
          </li>
        ))}
      </ul>
    </aside>
  );
}

function Overlay({
  label,
  onClose,
  children,
}: {
  label: string;
  onClose: () => void;
  children: ReactNode;
}) {
  // Trap first: its cleanup lifts inert before focus is handed back.
  const trap = useFocusTrap<HTMLElement>();
  useReturnFocus();
  return (
    <div
      className="pv-overlay"
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <section
        ref={trap}
        className="pv-overlay-body"
        role="dialog"
        aria-label={label}
        aria-modal="true"
        onClick={(event) => {
          if (event.target === event.currentTarget) onClose();
        }}
      >
        <header className="pv-overlay-head">
          <h2 className="pv-overlay-title">{label}</h2>
          <button
            type="button"
            className="pv-overlay-close"
            onClick={onClose}
            aria-label="Close"
            title="Close"
            autoFocus
          >
            <Icon name="x" size={18} />
          </button>
        </header>
        <div className="pv-overlay-scroll">{children}</div>
      </section>
    </div>
  );
}

/** Bits per second, in the unit a person would say out loud. */
// Playback runs at the chosen speed, so the wall clock is what the viewer plans by.
const ENDS_AT = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });

function bitrateLabel(bits: number): string {
  if (bits >= 1e9) return `${(bits / 1e9).toFixed(1)} Gbps`;
  if (bits >= 1e6) return `${(bits / 1e6).toFixed(1)} Mbps`;
  return `${Math.round(bits / 1e3)} kbps`;
}

/** The cinema name for a display aspect, when it has one. */
function aspectLabel(aspect: number): string | null {
  const near = (target: number) => Math.abs(aspect - target) < 0.06;
  if (near(2.39) || near(2.4) || near(2.35)) return "Scope";
  if (near(1.85) || near(1.86)) return "Flat";
  if (near(16 / 9)) return "16:9";
  if (near(4 / 3)) return "4:3";
  if (near(2)) return "2:1";
  return null;
}

/** One readout group: a quiet caption and its label/value lines. */
function InfoGroup({
  title,
  rows,
}: {
  title: string;
  rows: Array<[string, string | null | undefined]>;
}) {
  const shown = rows.filter(([, value]) => value);
  if (shown.length === 0) return null;
  return (
    <section className="pv-info-group">
      <h3>{title}</h3>
      <dl>
        {shown.map(([label, value]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd title={value ?? undefined}>{value}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

/** Side sheet from the right, the shape Nuvio uses for sources and episodes. */
function SidePanel({
  label,
  title,
  onClose,
  onReload,
  reloadBusy,
  children,
}: {
  label: string;
  title: string;
  onClose: () => void;
  onReload?: () => void;
  reloadBusy?: boolean;
  children: ReactNode;
}) {
  // Trap first: its cleanup lifts inert before focus is handed back.
  const trap = useFocusTrap<HTMLElement>();
  useReturnFocus();
  return (
    <div
      className="pv-side-scrim"
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <aside ref={trap} className="pv-side" role="dialog" aria-label={label} aria-modal="true">
        <header className="pv-side-head">
          <h2>{title}</h2>
          {onReload ? (
            <div className="pv-side-actions">
              <button
                type="button"
                className="pv-side-action"
                onClick={onReload}
                disabled={reloadBusy}
                autoFocus
              >
                {reloadBusy ? "Reloading" : "Reload"}
              </button>
              <button type="button" className="pv-side-action" onClick={onClose}>
                Close
              </button>
            </div>
          ) : (
            <button
              type="button"
              className="pv-overlay-close"
              onClick={onClose}
              aria-label="Close"
              title="Close"
              autoFocus
            >
              <Icon name="x" size={18} />
            </button>
          )}
        </header>
        <div className="pv-side-body">{children}</div>
      </aside>
    </div>
  );
}

function Stepper({
  value,
  onDown,
  onUp,
  downLabel,
  upLabel,
}: {
  value: string;
  onDown: () => void;
  onUp: () => void;
  downLabel: string;
  upLabel: string;
}) {
  return (
    <div className="pv-stepper">
      <button type="button" onClick={onDown} aria-label={downLabel}>
        <Icon name="minus" size={16} />
      </button>
      <b>{value}</b>
      <button type="button" onClick={onUp} aria-label={upLabel}>
        <Icon name="plus" size={16} />
      </button>
    </div>
  );
}

function StyleSection({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="pv-style-section">
      <h4>{title}</h4>
      {children}
    </div>
  );
}

/**
 * Seek bar. Owns the hover tip and its still, so pointer moves repaint this row
 * instead of the whole screen.
 */
const SeekTrack = memo(function SeekTrack({
  duration,
  shownPosition,
  percent,
  bufferedPercent,
  step,
  resetKey,
  dragging,
  frameCache,
  frameBucket,
  onSeek,
  onSeekRel,
  onScrub,
  onBump,
}: {
  duration: number;
  shownPosition: number;
  percent: number;
  bufferedPercent: number;
  step: number;
  resetKey: string | undefined;
  dragging: RefObject<boolean>;
  frameCache: RefObject<Map<number, string>>;
  frameBucket: RefObject<number>;
  onSeek: (target: number) => void;
  onSeekRel: (delta: number) => void;
  onScrub: (value: number | null) => void;
  onBump: () => void;
}) {
  const [hover, setHover] = useState<{ time: number; ratio: number } | null>(null);
  const [frame, setFrame] = useState<{ time: number; src: string } | null>(null);
  // Measured once per gesture: a rect read on every move forces a sync layout.
  const rect = useRef<DOMRect | null>(null);
  const frameSeq = useRef(0);
  const raf = useRef(0);
  const queued = useRef<{ ratio: number; drag: boolean } | null>(null);

  // A new episode or source invalidates both the tip and its still.
  useEffect(() => {
    frameSeq.current += 1;
    setHover(null);
    setFrame(null);
  }, [resetKey]);

  useEffect(() => () => window.cancelAnimationFrame(raf.current), []);

  const ratioAt = (clientX: number, element: HTMLDivElement) => {
    const box = rect.current ?? element.getBoundingClientRect();
    // A zero-width bar would divide to NaN and poison the held position.
    if (!box.width) return 0;
    return Math.min(1, Math.max(0, (clientX - box.left) / box.width));
  };

  // One state write per frame, however fast the pointer reports.
  const queue = (event: ReactPointerEvent<HTMLDivElement>) => {
    const ratio = ratioAt(event.clientX, event.currentTarget);
    queued.current = { ratio, drag: dragging.current };
    if (raf.current) return;
    raf.current = window.requestAnimationFrame(() => {
      raf.current = 0;
      const next = queued.current;
      if (!next) return;
      setHover({ time: next.ratio * duration, ratio: next.ratio });
      if (next.drag) onScrub(next.ratio * duration);
    });
  };

  // One still per five seconds of the bar, and only once the pointer rests.
  useEffect(() => {
    if (dragging.current || !hover) return;
    const bucket = Math.min(Math.round(hover.time / 5) * 5, duration);
    const cached = frameCache.current.get(bucket);
    if (bucket < 5 || duration - bucket < 5) return;
    if (!cached && bucket === frameBucket.current) return;
    if (cached) {
      frameBucket.current = bucket;
      setFrame({ time: bucket, src: cached });
      return;
    }
    const seq = ++frameSeq.current;
    const timer = window.setTimeout(() => {
      void api.player
        .frame(bucket)
        .then((src) => {
          if (!src || frameSeq.current !== seq) return;
          // Marked only once it lands: a cancelled hover must retry this bucket.
          frameBucket.current = bucket;
          frameCache.current.set(bucket, src);
          if (frameCache.current.size > 8) {
            const oldest = frameCache.current.keys().next().value;
            if (oldest != null) frameCache.current.delete(oldest);
          }
          setFrame({ time: bucket, src });
        })
        .catch(() => undefined);
    }, 300);
    return () => window.clearTimeout(timer);
  }, [frameBucket, frameCache, hover]);

  const hoverBucket = hover ? Math.round(hover.time / 5) * 5 : 0;
  const shot = frame && frame.time === hoverBucket ? frame.src : null;

  return (
    <div
      className={`pv-track${dragging.current ? " is-dragging" : ""}`}
      role="slider"
      tabIndex={0}
      aria-label="Seek"
      aria-valuemin={0}
      aria-valuemax={Math.round(duration)}
      aria-valuenow={Math.round(shownPosition)}
      aria-valuetext={formatTime(shownPosition)}
      onPointerEnter={(event) => {
        rect.current = event.currentTarget.getBoundingClientRect();
      }}
      onPointerDown={(event) => {
        // Only the primary button seeks; the right button opens the menu.
        if (!duration || event.button !== 0) return;
        rect.current = event.currentTarget.getBoundingClientRect();
        dragging.current = true;
        event.currentTarget.setPointerCapture(event.pointerId);
        const ratio = ratioAt(event.clientX, event.currentTarget);
        setHover({ time: ratio * duration, ratio });
        onScrub(ratio * duration);
      }}
      onPointerMove={(event) => {
        if (!duration) return;
        queue(event);
      }}
      onPointerLeave={() => {
        // A queued move must not bring the tip back after the pointer left.
        queued.current = null;
        if (!dragging.current) setHover(null);
      }}
      onPointerUp={(event) => {
        if (!dragging.current) return;
        dragging.current = false;
        const target = ratioAt(event.clientX, event.currentTarget) * duration;
        // Held at the target until the seek echo catches up.
        onScrub(target);
        setHover(null);
        onSeek(target);
        onBump();
      }}
      onPointerCancel={() => {
        dragging.current = false;
        onScrub(null);
        setHover(null);
      }}
      onLostPointerCapture={() => {
        // Capture is also lost on a normal release; only an early loss aborts.
        if (!dragging.current) return;
        dragging.current = false;
        onScrub(null);
        setHover(null);
      }}
      onKeyDown={(event) => {
        if (event.key === "Home" || event.key === "End") {
          event.preventDefault();
          onBump();
          onSeek(event.key === "Home" ? 0 : duration);
          return;
        }
        if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
        event.preventDefault();
        onBump();
        onSeekRel((event.key === "ArrowLeft" ? -1 : 1) * (event.shiftKey ? 60 : step));
      }}
    >
      <span className="pv-trackrail" />
      <span className="pv-buffer" style={{ width: `${bufferedPercent}%` }} />
      <span className="pv-played" style={{ width: `${percent}%` }} />
      <span className="pv-knob" style={{ left: `${percent}%` }} aria-hidden="true" />

      {hover ? (
        <span
          className="pv-tip"
          style={{ left: `clamp(92px, ${hover.ratio * 100}%, calc(100% - 92px))` }}
        >
          {shot ? (
            <span className="pv-tip-shot">
              <img src={shot} alt="" draggable={false} />
            </span>
          ) : null}
          <b>{formatTime(hover.time)}</b>
        </span>
      ) : null}
    </div>
  );
});

const SourcesPanel = memo(function SourcesPanel({
  heading,
  sources,
  visibleSources,
  addonNames,
  addonLogos,
  sourceBusy,
  sourceFilter,
  playingSource,
  onFilter,
  onRefresh,
  onPick,
  onClose,
}: {
  heading: string;
  sources: StreamOption[] | null;
  visibleSources: StreamOption[];
  addonNames: string[];
  addonLogos: Record<string, string | null>;
  sourceBusy: boolean;
  sourceFilter: string | null;
  playingSource: StreamOption | null;
  onFilter: (addon: string | null) => void;
  onRefresh: () => void;
  onPick: (stream: StreamOption) => void;
  onClose: () => void;
}) {
  return (
    <SidePanel label="Sources" title="Sources" onClose={onClose} onReload={onRefresh} reloadBusy={sourceBusy}>
      <p className="pv-side-sub">{heading}</p>
      <div className="pv-filters">
        <button
          type="button"
          className={`pv-filter${sourceFilter === null ? " is-on" : ""}`}
          aria-pressed={sourceFilter === null}
          onClick={() => onFilter(null)}
        >
          All
        </button>
        {addonNames.map((addon) => (
          <button
            key={addon}
            type="button"
            className={`pv-filter${sourceFilter === addon ? " is-on" : ""}`}
            aria-pressed={sourceFilter === addon}
            onClick={() => onFilter(addon)}
          >
            {addon}
          </button>
        ))}
      </div>
      <div className="pv-side-list">
        {sourceBusy && !sources ? (
          <Spinner label="Finding sources" />
        ) : visibleSources.length === 0 ? (
          <p className="pv-side-empty">No sources returned for this episode.</p>
        ) : (
          visibleSources.map((stream, at) => {
            const current = sameSource(playingSource, stream);
            const detail = (stream.description || stream.title || "").trim();
            const label = stream.name?.trim() || detail.split("\n")[0].trim() || "Source";
            const body = detail.startsWith(label) ? detail.slice(label.length).trim() : detail;
            const showQuality =
              stream.quality !== "Auto" &&
              !label.toLowerCase().includes(stream.quality.toLowerCase()) &&
              !(
                /2160p|1080p|720p|480p|360p|4k|uhd/.test(label.toLowerCase()) &&
                /^(4k|1080p|720p|480p|cam)$/i.test(stream.quality)
              );
            const bodyLines = body
              ? body
                  .split("\n")
                  .map((line) => line.replace(/\s+/g, " ").trim())
                  .filter(Boolean)
              : [];
            const detailHasAudio = bodyLines.some((line) => /audio\s*:/i.test(line));
            const audio = detailHasAudio
              ? null
              : stream.languages.length
                ? stream.languages.includes("Multi")
                  ? "Multi audio"
                  : stream.languages.slice(0, 3).join(", ")
                : null;
            const hasMeta = Boolean(
              stream.size || stream.seeders != null || stream.badges.length || stream.cached,
            );
            const shownLines = bodyLines.filter((line) => {
              const upper = line.toUpperCase();
              const looksMeta = /👤|💾|⚙️/.test(line) && upper.includes("GB") || /SEED/.test(upper) && upper.includes("GB");
              return !looksMeta;
            });
            const shown = shownLines.length ? shownLines : bodyLines;
            const addonLogo = addonLogos[stream.addon] ?? null;
            return (
              <button
                key={`${stream.addon}-${stream.infoHash ?? stream.url ?? at}-${at}`}
                type="button"
                className={`pv-source-row${current ? " is-on" : ""}`}
                disabled={!stream.playable || sourceBusy}
                onClick={() => onPick(stream)}
                title={stream.playable ? undefined : "This source has no playing link"}
              >
                <span className="pv-source-main">
                  <span className="pv-source-text">
                    <span className="pv-source-title">{label}</span>
                    {showQuality ? <span className="pv-source-title-2">{stream.quality}</span> : null}
                    {current ? <span className="pv-source-playing">Playing</span> : null}
                    {shown.length ? (
                      <span className="pv-source-details">
                        {shown.map((line, at) => (
                          <span className="pv-source-note" key={at}>
                            {line}
                          </span>
                        ))}
                      </span>
                    ) : null}
                    {hasMeta ? (
                      <span className="pv-source-meta">
                        {stream.seeders != null ? (
                          <span className="pv-source-seeds">👤 {stream.seeders.toLocaleString()}</span>
                        ) : null}
                        {stream.size ? <span className="pv-source-size">💾 {stream.size}</span> : null}
                        {stream.badges.map((badge) => (
                          <span key={badge}>{badge}</span>
                        ))}
                        {stream.cached ? <span className="pv-source-cached">Cached</span> : null}
                      </span>
                    ) : null}
                    {audio ? <span className="pv-source-audio">{audio}</span> : null}
                  </span>
                  <span className="pv-source-brand" aria-hidden="true">
                    {addonLogo ? (
                      <img
                        className="pv-source-brand-logo"
                        src={addonLogo}
                        alt=""
                        onError={(event) => {
                          event.currentTarget.style.display = "none";
                        }}
                      />
                    ) : (
                      <span className="pv-source-brand-mark">
                        {stream.addon.trim().charAt(0).toUpperCase()}
                      </span>
                    )}
                    <span className="pv-source-brand-name">{stream.addon}</span>
                  </span>
                </span>
              </button>
            );
          })
        )}
      </div>
    </SidePanel>
  );
});

const EpisodesPanel = memo(function EpisodesPanel({
  queue,
  season,
  currentSeason,
  currentEpisode,
  metaId,
  progress,
  watchedKeys,
  busy,
  onSeason,
  onPick,
  onClose,
}: {
  queue: Video[];
  season: number | null;
  currentSeason: number | null;
  currentEpisode: number | null;
  metaId: string;
  progress: Map<string, ProgressItem>;
  watchedKeys: Set<string>;
  busy: boolean;
  onSeason: (value: number) => void;
  onPick: (video: Video) => void;
  onClose: () => void;
}) {
  const seasonOptions = useMemo(
    () =>
      [...new Set(queue.map((video) => video.season ?? 0))].sort(
        (a, b) => (a === 0 ? 1 : b === 0 ? -1 : a - b),
      ),
    [queue],
  );
  const seasonEpisodes = useMemo(
    () => queue.filter((video) => (video.season ?? 0) === (season ?? 0)),
    [queue, season],
  );

  return (
    <SidePanel label="Episodes" title="Episodes" onClose={onClose}>
      {seasonOptions.length > 0 ? (
        <div className="pv-filters">
          {seasonOptions.map((value) => (
            <button
              key={value}
              type="button"
              className={`pv-filter${(season ?? 0) === value ? " is-on" : ""}`}
              aria-pressed={(season ?? 0) === value}
              onClick={() => onSeason(value)}
            >
              {value === 0 ? "Specials" : `Season ${value}`}
            </button>
          ))}
        </div>
      ) : null}
      <div className="pv-side-list">
        {seasonEpisodes.length === 0 ? (
          <p className="pv-side-empty">No episodes available.</p>
        ) : (
          seasonEpisodes.map((video) => {
            const episode = video.episode ?? video.number ?? 0;
            const on = currentSeason === (video.season ?? 0) && currentEpisode === episode;
            const key =
              video.season != null ? `${metaId}:${video.season}:${episode}` : metaId;
            const saved = key ? progress.get(key) : undefined;
            // Same 90% the watched list uses: an episode finished at 91% still
            // counts when the credits stopped the ticker.
            const watched =
              watchedKeys.has(key) ||
              progressPercent(saved?.position ?? 0, saved?.duration ?? 0) >= 90;
            const pct =
              saved && saved.duration > 0
                ? Math.min(100, (saved.position / saved.duration) * 100)
                : 0;
            return (
              <button
                key={video.id}
                type="button"
                className={`pv-episode-row${on ? " is-on" : ""}`}
                disabled={busy}
                onClick={() => onPick(video)}
              >
                {video.thumbnail ? (
                  <img src={video.thumbnail} alt="" loading="lazy" decoding="async" />
                ) : (
                  <span className="pv-episode-blank" aria-hidden="true" />
                )}
                <span className="pv-episode-text">
                  <span className="pv-episode-code">
                    {episodeCode({ season: video.season, episode })}
                    {on ? <em>Playing</em> : watched ? <em>Watched</em> : null}
                  </span>
                  <span className="pv-episode-name">
                    {video.title || `Episode ${episode}`}
                  </span>
                  {video.overview ? (
                    <span className="pv-episode-note">{video.overview}</span>
                  ) : null}
                  {pct > 0 && !watched ? (
                    <span className="pv-episode-progress" aria-hidden="true">
                      <span style={{ width: `${pct}%` }} />
                    </span>
                  ) : null}
                </span>
              </button>
            );
          })
        )}
      </div>
    </SidePanel>
  );
});

const SubtitlesPanel = memo(function SubtitlesPanel({
  subs,
  groups,
  canFetch,
  offSelected,
  currentLang,
  currentVariants,
  styleOn,
  activeSub,
  loadedSub,
  subStyle,
  onLang,
  onChoose,
  onOff,
  onReload,
  onLoadFile,
  onPatch,
  onNudge,
  onReset,
  onClose,
}: {
  subs: SubtitleTrack[] | null;
  groups: SubGroup[];
  /** False when the addon hunt cannot run for this session (Cloud). */
  canFetch: boolean;
  offSelected: boolean;
  currentLang: string | null;
  currentVariants: SubVariant[];
  styleOn: boolean;
  activeSub: number | null;
  loadedSub: LoadedSub | null;
  subStyle: SubtitleStyle;
  onLang: (lang: string | null) => void;
  onChoose: (variant: SubVariant) => void;
  onOff: () => void;
  onReload: () => void;
  onLoadFile: () => void;
  onPatch: (patch: Partial<SubtitleStyle>) => void;
  onNudge: (delta: number) => void;
  onReset: () => void;
  onClose: () => void;
}) {
  return (
    <Overlay label="Subtitles" onClose={onClose}>
      <div className="pv-rails">
        <section className="pv-rail pv-rail--lang">
          <h3>Languages</h3>
          <div className="pv-rail-list" role="group" aria-label="Subtitle language">
            <button
              type="button"
              aria-pressed={offSelected}
              className={`pv-rail-row${offSelected ? " is-on" : ""}`}
              onClick={onOff}
            >
              <span className="pv-rail-row-text">
                <span className="pv-rail-row-title">None</span>
              </span>
              {offSelected ? <Icon name="check" size={20} /> : null}
            </button>
            {groups.map((group) => {
              const on = !offSelected && currentLang === group.lang;
              return (
                <button
                  key={group.lang}
                  type="button"
                  aria-pressed={on}
                  className={`pv-rail-row${on ? " is-on" : ""}`}
                  onClick={() => onLang(group.lang)}
                >
                  <span className="pv-rail-row-text">
                    <span className="pv-rail-row-title">{group.lang}</span>
                  </span>
                  <span className="pv-count">{group.variants.length}</span>
                </button>
              );
            })}
          </div>
        </section>

        <section className="pv-rail pv-rail--variants">
          <h3>Subtitles</h3>
          {subs === null && currentVariants.length === 0 ? (
            <Spinner label="Finding subtitles" />
          ) : currentVariants.length === 0 ? (
            <div className="pv-rail-empty">
              <p>
                {canFetch
                  ? "No subtitles in this language."
                  : "Addon subtitles are not available for Cloud playback."}
              </p>
              {canFetch ? (
                <button type="button" className="pv-text-action" onClick={onReload}>
                  Find subtitles
                </button>
              ) : null}
            </div>
          ) : (
            <div className="pv-rail-list" role="group" aria-label="Subtitle variant">
              {currentVariants.map((variant) => {
                const on =
                  variant.trackId != null
                    ? activeSub === variant.trackId
                    : loadedSub?.url === variant.url;
                return (
                  <button
                    key={variant.key}
                    type="button"
                    aria-pressed={on}
                    className={`pv-rail-row pv-rail-row--stack${on ? " is-on" : ""}`}
                    onClick={() => onChoose(variant)}
                  >
                    <span className="pv-rail-row-text">
                      <span className="pv-source-tag">{variant.source}</span>
                      <span className="pv-rail-row-title">
                        {variant.label}
                        {variant.forced ? " · Forced" : ""}
                      </span>
                    </span>
                    {on ? <Icon name="check" size={20} /> : null}
                  </button>
                );
              })}
            </div>
          )}
          <button type="button" className="pv-text-action" onClick={onLoadFile}>
            <Icon name="plus" size={14} /> Load a file
          </button>
        </section>

        {styleOn ? (
          <section className="pv-rail pv-rail--style">
            <h3>Style</h3>
            <div className="pv-style">
              <StyleSection title="Delay">
                <Stepper
                  value={delayLabel(subStyle.delay)}
                  onDown={() => onNudge(-0.1)}
                  onUp={() => onNudge(0.1)}
                  downLabel="Subtitles 0.1 seconds earlier"
                  upLabel="Subtitles 0.1 seconds later"
                />
                <button
                  type="button"
                  className="pv-text-action"
                  onClick={() => onPatch({ delay: 0 })}
                >
                  Reset
                </button>
              </StyleSection>

              <StyleSection title="Font size">
                <Stepper
                  value={`${subStyle.size}`}
                  onDown={() => onPatch({ size: whole(subStyle.size - 2, 10, 90, 46) })}
                  onUp={() => onPatch({ size: whole(subStyle.size + 2, 10, 90, 46) })}
                  downLabel="Smaller subtitles"
                  upLabel="Larger subtitles"
                />
              </StyleSection>

              <StyleSection title="Bold">
                <button
                  type="button"
                  className={`pv-toggle${subStyle.bold ? " is-on" : ""}`}
                  aria-label="Bold subtitles"
                  aria-pressed={subStyle.bold}
                  onClick={() => onPatch({ bold: !subStyle.bold })}
                >
                  {subStyle.bold ? "On" : "Off"}
                </button>
              </StyleSection>

              <StyleSection title="Colour">
                <div className="pv-swatches">
                  {SUB_COLORS.map((option) => (
                    <button
                      key={option.value}
                      type="button"
                      className={`pv-swatch${subStyle.color === option.value ? " is-on" : ""}`}
                      style={{ background: option.value }}
                      aria-label={option.label}
                      aria-pressed={subStyle.color === option.value}
                      onClick={() => onPatch({ color: option.value })}
                    />
                  ))}
                </div>
              </StyleSection>

              <StyleSection title="Text opacity">
                <Stepper
                  value={`${subStyle.opacity}%`}
                  onDown={() => onPatch({ opacity: whole(subStyle.opacity - 10, 0, 100, 100) })}
                  onUp={() => onPatch({ opacity: whole(subStyle.opacity + 10, 0, 100, 100) })}
                  downLabel="Subtitles more transparent"
                  upLabel="Subtitles more opaque"
                />
              </StyleSection>

              <StyleSection title="Background">
                <Stepper
                  value={`${subStyle.background}%`}
                  onDown={() => onPatch({ background: whole(subStyle.background - 10, 0, 100, 55) })}
                  onUp={() => onPatch({ background: whole(subStyle.background + 10, 0, 100, 55) })}
                  downLabel="Lighter subtitle background"
                  upLabel="Darker subtitle background"
                />
              </StyleSection>

              <StyleSection title="Outline">
                <button
                  type="button"
                  className={`pv-toggle${subStyle.outline ? " is-on" : ""}`}
                  aria-label="Subtitle outline"
                  aria-pressed={subStyle.outline}
                  onClick={() => onPatch({ outline: !subStyle.outline })}
                >
                  {subStyle.outline ? "On" : "Off"}
                </button>
                <div className="pv-swatches">
                  {OUTLINE_COLORS.map((option) => (
                    <button
                      key={option.value}
                      type="button"
                      className={`pv-swatch${subStyle.outlineColor === option.value ? " is-on" : ""}`}
                      style={{ background: option.value }}
                      aria-label={`${option.label} outline`}
                      aria-pressed={subStyle.outlineColor === option.value}
                      onClick={() => onPatch({ outlineColor: option.value, outline: true })}
                    />
                  ))}
                </div>
              </StyleSection>

              <StyleSection title="Position">
                <Stepper
                  value={`${subStyle.position}%`}
                  onDown={() => onPatch({ position: whole(subStyle.position - 5, 25, 100, 96) })}
                  onUp={() => onPatch({ position: whole(subStyle.position + 5, 25, 100, 96) })}
                  downLabel="Move subtitles up"
                  upLabel="Move subtitles down"
                />
              </StyleSection>

              <button type="button" className="pv-text-action" onClick={onReset}>
                Reset defaults
              </button>
            </div>
          </section>
        ) : null}
      </div>
    </Overlay>
  );
});


/**
 * Playback screen.
 *
 * The picture is painted into the window behind this layer, so the page itself
 * has to stay transparent. Only the shade gradients and the HUD on top of them
 * are visible; everything else is the video.
 */
export function PlayerView() {
  const {
    settings,
    notify,
    navigate,
    route,
    fullscreen,
    setFullscreen,
    requestFullscreen,
    playRequest,
    buildSession,
    resolveStream,
    addons,
    playingSource,
    playingUrl,
    progressFor,
    progressByKey,
    leavePlayer,
    stopPlayer,
    markWatched,
    watchedKeys,
    playerControl,
    starting,
    cancelStart,
  } = useApp();
  const player = usePlayer();
  // The browser preview has no Tauri events, so its poll is its own source.
  const [preview, setPreview] = useState<PlayerSnapshot | null>(null);
  const snapshot = player ?? preview;
  // Held so the closing render keeps its session instead of flashing empty.
  const lastSnap = useRef<PlayerSnapshot | null>(snapshot);
  if (snapshot) lastSnap.current = snapshot;
  const local = snapshot ?? lastSnap.current;
  // Optimistic pause and mute: the icons must not wait up to a tick for the echo.
  const [pending, setPending] = useState<{ paused?: boolean; muted?: boolean }>({});
  const [surface, setSurface] = useState<Surface>(null);
  const [chrome, setChrome] = useState(true);
  const [locked, setLocked] = useState(false);
  const [scrub, setScrub] = useState<number | null>(null);
  const [subs, setSubs] = useState<SubtitleTrack[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [retryError, setRetryError] = useState<string | null>(null);
  // A spinner that never resolves must not trap the viewer.
  const [stuck, setStuck] = useState(false);
  // The player generation that failed, so only a newer picture clears the card.
  const retryGen = useRef(-1);

  const [hud, setHud] = useState<Hud | null>(null);
  // Stremio's centre card: the level moved, so show it big for a moment.
  const [volOsd, setVolOsd] = useState(false);
  // The slider is driven locally; a tick from mpv would yank the thumb back
  // mid-drag, which is what made the control feel heavy.
  const [volLevel, setVolLevel] = useState(() => readVolume());
  const [subStyle, setSubStyle] = useState<SubtitleStyle>(readSubtitleStyle);
  const [nextOff, setNextOff] = useState(false);
  const [videoMode, setVideoMode] = useState<VideoMode>(readVideoMode);
  const [selectedLang, setSelectedLang] = useState<string | null>(null);
  const [loadedSub, setLoadedSub] = useState<LoadedSub | null>(null);
  const [sourceGen, setSourceGen] = useState(0);
  const subSeq = useRef(0);
  const wasExternalSub = useRef(false);
  const manualSub = useRef<string | null>(null);
  const pendingAudio = useRef<{ key: string; lang: string } | null>(null);
  // Subtitle loads and picks run one at a time, so a late addon cannot undo a
  // newer pick.
  const subQueue = useRef<Promise<unknown>>(Promise.resolve());
  const queueSub = useCallback((task: () => Promise<unknown>) => {
    const next = subQueue.current.then(task, task);
    subQueue.current = next.then(
      () => undefined,
      () => undefined,
    );
    return next;
  }, []);
  const [sources, setSources] = useState<StreamOption[] | null>(null);
  const [sourceFilter, setSourceFilter] = useState<string | null>(null);
  const [sourceBusy, setSourceBusy] = useState(false);
  const [season, setSeason] = useState<number | null>(null);
  // Stills for the seek tip live in SeekTrack; only the cache is shared.
  const frameCache = useRef(new Map<number, string>());
  const frameBucket = useRef(0);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const [badArt, setBadArt] = useState<string[]>([]);
  const [markers, setMarkers] = useState<SkipEntry | null>(null);
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number } | null>(null);

  const dragging = useRef(false);
  const bumpAt = useRef(0);
  // Last pointer activity. The chrome follows it; keyboard focus is checked
  // separately, because focus lands after the key that caused it.
  const actAt = useRef(Date.now());
  // The pointer sits on the timeline, so the preview is worth keeping.
  const overTrack = useRef(false);
  // A single click waits 220ms: a second click inside the window is the
  // universal fullscreen gesture, not a pause flicker (Stremio/Nuvio pattern).
  const clickTimer = useRef<number | null>(null);
  // Pointer-hold boost: holding the picture down past 400ms runs at 2x until
  // release. The base speed is kept here, not in speedRef.
  const holdTimer = useRef<number | null>(null);
  const holdBoosted = useRef(false);
  // When the seek bar was last moved, so a lost echo cannot hold the thumb.
  const scrubAt = useRef(0);
  const scrubTimer = useRef<number | null>(null);
  const wasPlaying = useRef(false);
  const volRef = useRef(readVolume());
  const speedRef = useRef(1);
  const posRef = useRef(0);
  const hudTimer = useRef<number | null>(null);
  const hudOutTimer = useRef<number | null>(null);
  const volOsdTimer = useRef<number | null>(null);
  const volSeen = useRef<number | null>(null);
  // When the level was last set here, so stale ticks cannot fight the slider.
  const volTouched = useRef(0);
  // One engine write per frame, however fast the slider is dragged.
  const volFrame = useRef(0);
  const wheelAt = useRef(0);
  // Trakt scrobble bookkeeping: the last action sent for which key, when, and
  // how far in, so repeated states and idle ticks are not sent twice.
  const traktRef = useRef<{ key: string | null; action: string; at: number; pct: number }>({
    key: null,
    action: "",
    at: 0,
    pct: -1,
  });
  const livePct = useRef(0);
  // False once the screen closes, so a slow open cannot navigate back into it.
  const alive = useRef(true);
  // A slow reply must not land its track list on the next episode.
  const subsSeq = useRef(0);
  const sourceSeq = useRef(0);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  // A control sent to a player that already exited must not turn into an
  // unhandled rejection; the next snapshot is the source of truth anyway.
  const send = useCallback(
    (action: string, value?: number | string | boolean | null) => {
      return playerControl(action, value);
    },
    [playerControl],
  );

  const pushSubStyle = useCallback(() => {
    // ASS tracks carry their own fonts and colours; they only listen to these
    // once the user has actually moved a control.
    send("sub-ass-override", customStyle(subStyle));
    send("sub-font-size", subStyle.size);
    send("sub-color", mpvColor(subStyle.color, subStyle.opacity));
    send("sub-back-color", mpvBackground(subStyle.background));
    send("sub-delay", subStyle.delay);
    send("sub-pos", subStyle.position);
    send("sub-bold", subStyle.bold);
    send("sub-border-size", subStyle.outline ? 2 : 0);
    send("sub-border-color", subStyle.outlineColor);
  }, [send, subStyle]);

  // A new mpv starts at defaults, so a source switch pushes every preference again.
  const pushPlaybackPrefs = useCallback(() => {
    send("volume", volRef.current);
    send("mute", Boolean(local?.muted));
    send("speed", speedRef.current);
    send("video-mode", videoMode);
    pushSubStyle();
  }, [local?.muted, pushSubStyle, send, videoMode]);

  // Playback can end behind the overlay. When the store clears the player we
  // return to the title instead of leaving a dead screen behind.
  useEffect(() => {
    if (player) {
      wasPlaying.current = true;
      return;
    }
    if (!wasPlaying.current) return;
    wasPlaying.current = false;
    // The store already leaves the player route; navigating again pushes twice.
    if (route.name !== "player") return;
    const session = local?.session;
    navigate(
      session?.cloudId != null
        ? { name: "cloud" }
        : session
          ? { name: "details", id: session.metaId, type: session.type }
          : { name: "home" },
    );
  }, [player, local?.session, navigate, route.name]);

  // A tick that agrees settles the override; the timer covers a refused one.
  useEffect(() => {
    if (!local) return;
    setPending((current) => {
      let changed = false;
      const next = { ...current };
      if (next.paused !== undefined && local.paused === next.paused) {
        delete next.paused;
        changed = true;
      }
      if (next.muted !== undefined && local.muted === next.muted) {
        delete next.muted;
        changed = true;
      }
      return changed ? next : current;
    });
  }, [local]);

  // No tick arrives while the state is unchanged, so a refusal expires here.
  useEffect(() => {
    if (pending.paused === undefined && pending.muted === undefined) return;
    const timer = window.setTimeout(() => setPending({}), 1200);
    return () => window.clearTimeout(timer);
  }, [pending]);

  // The browser preview has no Tauri events, so poll the mock backend.
  useEffect(() => {
    if (!isBrowserPreview()) return;
    const timer = window.setInterval(() => {
      void api.player
        .state()
        .then(setPreview)
        .catch(() => undefined);
    }, 800);
    return () => window.clearInterval(timer);
  }, []);

  const session = local?.session ?? null;
  // The session object is rebuilt every tick; callbacks read the latest here.
  const sessionRef = useRef(session);
  sessionRef.current = session;
  // A Cloud session plays Cloud's own stream: addon ids, subtitles, sources
  // and up-next cannot resolve for it, so those paths stand down below.
  const cloudSession = session?.cloudId != null;
  const [details, setDetails] = useState<Details | null>(null);

  useEffect(() => {
    if (!session || cloudSession) return;
    let alive = true;
    api
      .details(session.metaId, session.type)
      .then((result) => {
        if (alive) setDetails(result);
      })
      .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, [session?.metaId, session?.type, cloudSession]);

  // The guide is per title, so one fetch serves every episode of it.
  const [guide, setGuide] = useState<ParentalEntry[]>([]);
  const [guideSeen, setGuideSeen] = useState(false);
  // Kept mounted through its exit so it can animate out instead of blinking off.
  const [guideLeaving, setGuideLeaving] = useState(false);
  const guideId = details?.imdbId ?? (cloudSession ? null : session?.metaId) ?? null;
  useEffect(() => {
    if (!guideId) return;
    let alive = true;
    api
      .parentalGuide(guideId)
      .then((rows) => {
        if (alive) setGuide(rows);
      })
      .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, [guideId]);

  const queue = useMemo<Video[]>(() => {
    if (!details || details.type !== "series") return [];
    return [...details.videos].sort(
      (a, b) =>
        (a.season ?? 0) - (b.season ?? 0) ||
        (a.episode ?? a.number ?? 0) - (b.episode ?? b.number ?? 0),
    );
  }, [details]);

  const index = useMemo(() => {
    if (!session || session.season == null) return -1;
    return queue.findIndex(
      (video) =>
        video.season === session.season &&
        (video.episode ?? video.number) === session.episode,
    );
  }, [queue, session?.season, session?.episode, session?.key]);

  const nextEpisode = index >= 0 ? queue[index + 1] ?? null : null;

  const duration = local?.duration ?? 0;
  const position = local?.position ?? 0;
  // The override wins until a tick settles it.
  const paused = pending.paused ?? local?.paused ?? false;
  const muted = pending.muted ?? local?.muted ?? false;
  const shownPosition = scrub ?? position;
  const remaining = Math.max(0, duration - shownPosition);
  // A source that died well before the credits: retried, never called over.
  const dropped = Boolean(local?.cutShort);
  // mpv could not open or continue the source at all.
  const dead = Boolean(local?.error);
  // While the source can still be re-resolved, a dead stream is recovered
  // silently: the failure card appears only once that recovery has given up.
  const recoverable = Boolean(playingSource && session);
  const failed = retryError ?? (dead && recoverable ? null : local?.error);
  // mpv drained its cache: the picture is frozen on the network, not on us.
  const buffering = Boolean(local?.buffering) && !paused && !failed;
  // Past this long the source is not slow, it is gone: offer the way out.
  useEffect(() => {
    if (!buffering) {
      setStuck(false);
      return;
    }
    const timer = window.setTimeout(() => setStuck(true), 20_000);
    return () => window.clearTimeout(timer);
  }, [buffering]);
  // The first painted frame; every snapshot carries the flag.
  const firstFrame = local?.started === true;
  // A live stream never reports a duration, so only silence before the first
  // frame counts as loading.
  const loading = Boolean(local && !local.ended && !local.error && !firstFrame && duration <= 0);
  // Once the picture is up, the card has its say and then gets out of the way.
  const guideWanted = guide.length > 0 && !guideSeen && !loading && !failed && Boolean(local);
  // Dismissing starts the exit; the card unmounts when its own animation ends.
  const guideOn = guideWanted || guideLeaving;
  useEffect(() => {
    if (!guideWanted) return;
    const timer = window.setTimeout(() => setGuideLeaving(true), 8000);
    return () => window.clearTimeout(timer);
  }, [guideWanted]);
  // Reduced motion skips the exit animation, so nothing would fire its end.
  useEffect(() => {
    if (!guideLeaving) return;
    const timer = window.setTimeout(() => {
      setGuideLeaving(false);
      setGuideSeen(true);
    }, 700);
    return () => window.clearTimeout(timer);
  }, [guideLeaving]);
  // A zero level is silent too, so the icon and label must agree with it.
  const silent = muted || volLevel === 0;
  const audioTracks = local?.audioTracks ?? [];
  const subTracks = local?.subTracks ?? [];
  const chapters = local?.chapters ?? [];

  // Track ids are the cheap signature: the array identity changes every tick.
  const subKey = subTracks.map((track) => `${track.id}:${track.label}`).join();
  const pickerTracks = useMemo(
    () => withoutLoadedAddon(subTracks, loadedSub?.label),
    [subKey, loadedSub?.label],
  );
  const subGroups = useMemo(() => groupSubtitles(pickerTracks, subs), [pickerTracks, subs]);

  const addonNames = useMemo(
    () => [...new Set((sources ?? []).map((entry) => entry.addon))],
    [sources],
  );
  const addonLogos = useMemo(() => {
    const map: Record<string, string | null> = {};
    for (const addon of addons) {
      if (!(addon.name in map)) map[addon.name] = addon.logo ?? null;
    }
    return map;
  }, [addons]);
  const visibleSources = useMemo(() => {
    if (!sources) return [];
    const rows = sourceFilter ? sources.filter((entry) => entry.addon === sourceFilter) : sources;
    // Biggest file first keeps the source most likely to hold the quality up top.
    return settings?.sourceSort !== "addon" ? [...rows].sort(byFileSize) : rows;
  }, [sources, sourceFilter, settings?.sourceSort]);

  const activeSub = subTracks.find((track) => track.id === local?.activeSub) ?? null;
  const activeAudio = audioTracks.find((track) => track.id === local?.activeAudio) ?? null;
  const mode = VIDEO_MODES.find((entry) => entry.id === videoMode) ?? VIDEO_MODES[0];
  const step = settings?.seekStep ?? 10;
  // Up next is offered once the episode is effectively over: from the credits
  // marker when there is one, otherwise in the last stretch of the file. It is
  // never an action, so there is no countdown and nothing starts on its own.
  const outroAt = markers?.outroStart;
  const nextAt =
    duration > 0 && outroAt != null && outroAt > 0 && outroAt < duration - 2
      ? outroAt
      : duration > 60
        ? duration - NEXT_LEAD
        : null;
  // The credits (or the end of the file) are the end of the episode; a dropped
  // stream is not.
  const overTheCredits = Boolean(local?.ended) || (nextAt != null && position >= nextAt);
  const nextDue = Boolean(nextEpisode && !nextOff && overTheCredits && !failed && !dropped);
  // The card lands a beat after the credits, so it does not cut into the scene.
  const [showNext, setShowNext] = useState(false);
  useEffect(() => {
    if (!nextDue) {
      setShowNext(false);
      return;
    }
    const timer = window.setTimeout(() => setShowNext(true), NEXT_DELAY * 1000);
    return () => window.clearTimeout(timer);
  }, [nextDue]);
  // Offered while the playhead sits inside a marker; never applied on its own.
  const skipSegment = findSkip(markers, position, duration);
  // At the credits the up-next card (or the end of the file) is the action, so
  // the skip button would only duplicate it. It stays for a movie, and for a
  // last episode until the file ends.
  const outroCovered =
    skipSegment?.kind === "outro" &&
    (Boolean(local?.ended) || (showNext && nextEpisode != null && !nextOff));

  const playVideo = useCallback(
    async (video: Video) => {
      if (!details) return;
      // The credits are the end of this episode, so leaving for the next one is
      // a finish: the ticker stops before its 92% and would never mark it.
      const leaving =
        overTheCredits &&
        !failed &&
        !dropped &&
        nextEpisode != null &&
        episodeCode(video) === episodeCode(nextEpisode)
          ? sessionRef.current
          : null;
      setBusy(true);
      try {
        const nextSession = buildSession(details, video);
        const memory = rememberedSource(nextSession.key);
        const request = {
          id: details.imdbId ?? details.id,
          mediaType: details.type,
          season: video.season,
          episode: video.episode ?? video.number,
          imdbId: details.imdbId,
        };
        // The all-addon fan-out stops at the first answer, so the addon that is
        // playing can be missing from the next episode's list; ask it alone
        // first so a binge never falls back to a source the viewer left.
        const home = playingSource
          ? addons.find((addon) => addon.enabled && addon.name === playingSource.addon)?.url
          : undefined;
        const choose = (rows: StreamOption[]) =>
          pickSource(
            rows,
            settings?.preferredQuality ?? "auto",
            playingSource,
            memory,
            rememberedPack(nextSession.key),
          );
        let sources: StreamOption[] = home
          ? await api.streams({ ...request, addon: home }).catch(() => [])
          : [];
        let source = choose(sources);
        if (!source) {
          sources = await api.streams(request);
          source = choose(sources);
        }
        if (!source) throw noSourceError(sources);
        const url = await resolveStream(source);
        // A pending open that resolves after the screen closed must bail.
        if (!alive.current) return;
        const saved = progressFor(nextSession.key);
        const startAt =
          saved && saved.duration > 0 && saved.position / saved.duration < 0.9
            ? saved.position
            : 0;
        const opened = await playRequest({
          url,
          title: `${details.name} · ${seasonLabel(video.season, video.episode ?? video.number)}`,
          startAt,
          session: nextSession,
        });
        // After the open: the killed player's own final save would clear this.
        if (opened && leaving) {
          void markWatched(leaving.key, leaving.metaId, true).catch(() => undefined);
        }
        if (opened) rememberSource(nextSession.key, source);
        if (!alive.current) return;
        pushPlaybackPrefs();
      } catch (e) {
        notify(e instanceof Error ? e.message : String(e), "error");
      } finally {
        setBusy(false);
      }
    },
    [
      addons,
      buildSession,
      details,
      dropped,
      failed,
      markWatched,
      nextEpisode,
      notify,
      overTheCredits,
      playRequest,
      progressFor,
      pushPlaybackPrefs,
      resolveStream,
      settings?.preferredQuality,
      playingSource,
    ],
  );

  // Browser fullscreen would outlive the screen. The desktop window keeps
  // whatever it had, so leaving the player never snaps back to a window.
  const dropBrowserFullscreen = useCallback(() => {
    if (!document.fullscreenElement) return;
    void document.exitFullscreen().catch(() => undefined);
    setFullscreen(false);
  }, [setFullscreen]);

  const leaveFullscreen = useCallback(() => {
    dropBrowserFullscreen();
    // The shared controller drops this when the exit is already in flight, so
    // closing right after pressing Escape cannot toggle the window twice.
    void requestFullscreen(false);
  }, [dropBrowserFullscreen, requestFullscreen]);

  // The browser can leave fullscreen on its own (Esc, gesture), so state follows it.
  useEffect(() => {
    const onChange = () => setFullscreen(Boolean(document.fullscreenElement));
    document.addEventListener("fullscreenchange", onChange);
    // In the desktop app an OS-level exit fires no DOM event: re-sync from
    // the window itself so the icon and drag affordance stay truthful.
    let remove: (() => void)[] = [];
    if (isTauri()) {
      const win = getCurrentWindow();
      const sync = () =>
        void win
          .isFullscreen()
          .then((value) => setFullscreen(value))
          .catch(() => undefined);
      sync();
      window.addEventListener("focus", sync);
      window.addEventListener("resize", sync);
      remove = [
        () => window.removeEventListener("focus", sync),
        () => window.removeEventListener("resize", sync),
      ];
    }
    return () => {
      document.removeEventListener("fullscreenchange", onChange);
      remove.forEach((off) => off());
    };
  }, [setFullscreen]);

  const stop = useCallback(() => {
    alive.current = false;
    dropBrowserFullscreen();
    // Leave the screen first: a stuck IPC call must not trap the user.
    // A Cloud playback belongs to the Cloud screen, not a Duvy title page.
    if (cloudSession) navigate({ name: "cloud" });
    else leavePlayer();
    stopPlayer();
  }, [cloudSession, dropBrowserFullscreen, leavePlayer, navigate, stopPlayer]);

  // Never leave the window frameless after the overlay goes away.
  useEffect(() => () => dropBrowserFullscreen(), [dropBrowserFullscreen]);

  // mpv gets the target state, not a toggle: two senders can never cancel out.
  const togglePause = useCallback(() => {
    setPending((current) => ({ ...current, paused: !paused }));
    send("pause", !paused);
  }, [paused, send]);

  const seekTo = useCallback(
    (target: number) => {
      // The last second reads as the end of the file, so it is not a target.
      const upper = duration > 0 ? Math.max(0, duration - 1) : Number.POSITIVE_INFINITY;
      send("seek", Math.min(upper, Math.max(0, target)));
    },
    [duration, send],
  );

  const seekRel = useCallback(
    (delta: number) => {
      send("seek-rel", delta);
    },
    [send],
  );

  // Every seek-bar move stamps the hold, so a release gets a fresh window.
  const holdScrub = useCallback((value: number | null) => {
    scrubAt.current = Date.now();
    setScrub(value);
    if (scrubTimer.current) window.clearTimeout(scrubTimer.current);
    // A refused seek never echoes, so the hold must expire on its own.
    scrubTimer.current =
      value == null ? null : window.setTimeout(() => setScrub(null), 1500);
  }, []);

  const setVolume = useCallback(
    (value: number) => {
      // The ref moves now so a burst of events lands on the last value; the
      // state, storage and engine writes happen once per frame.
      volRef.current = Math.min(MAX_VOLUME, Math.max(0, Math.round(value)));
      volTouched.current = Date.now();
      if (volFrame.current) return;
      volFrame.current = window.requestAnimationFrame(() => {
        volFrame.current = 0;
        const next = volRef.current;
        setVolLevel(next);
        setVolOsd(true);
        if (volOsdTimer.current) window.clearTimeout(volOsdTimer.current);
        volOsdTimer.current = window.setTimeout(() => setVolOsd(false), 1200);
        try {
          window.localStorage.setItem(VOLUME_KEY, String(next));
        } catch {
          // Storage can be blocked; the level still applies to this session.
        }
        send("volume", next);
      });
    },
    [send],
  );

  const toggleFullscreen = useCallback(async () => {
    if (!isTauri()) {
      if (document.fullscreenElement) {
        await document.exitFullscreen().catch(() => undefined);
      } else {
        await document.documentElement.requestFullscreen().catch(() => undefined);
      }
      // The event listener normally syncs this; a refused request must not.
      setFullscreen(Boolean(document.fullscreenElement));
      return;
    }
    const ok = await requestFullscreen(!fullscreen);
    if (!ok) notify("The window could not change fullscreen.", "error");
  }, [fullscreen, notify, requestFullscreen]);

  const showHud = useCallback((label: string, value: string) => {
    if (hudTimer.current) window.clearTimeout(hudTimer.current);
    if (hudOutTimer.current) window.clearTimeout(hudOutTimer.current);
    setHud({ label, value, out: false });
    hudTimer.current = window.setTimeout(() => {
      setHud((current) => (current ? { ...current, out: true } : current));
    }, 1200);
    hudOutTimer.current = window.setTimeout(() => setHud(null), 1500);
  }, []);

  useEffect(
    () => () => {
      if (hudTimer.current) window.clearTimeout(hudTimer.current);
      if (hudOutTimer.current) window.clearTimeout(hudOutTimer.current);
      if (volOsdTimer.current) window.clearTimeout(volOsdTimer.current);
      if (scrubTimer.current) window.clearTimeout(scrubTimer.current);
      if (volFrame.current) {
        window.cancelAnimationFrame(volFrame.current);
        volFrame.current = 0;
        void send("volume", volRef.current).catch(() => undefined);
        // The last level change inside one frame must not vanish with the
        // cancelled frame: persist it synchronously on the way out.
        try {
          window.localStorage.setItem(VOLUME_KEY, String(volRef.current));
        } catch {
          // Storage can be blocked; the session still applied what it got.
        }
      }
    },
    [],
  );

  // The level changed: flash the centre card, the way Stremio does.
  useEffect(() => {
    const level = local?.volume ?? null;
    if (level != null && volSeen.current != null && level !== volSeen.current) {
      setVolOsd(true);
      if (volOsdTimer.current) window.clearTimeout(volOsdTimer.current);
      volOsdTimer.current = window.setTimeout(() => setVolOsd(false), 1500);
    }
    volSeen.current = level;
  }, [local?.volume]);

  const changeVolume = useCallback(
    (delta: number) => {
      // Keyboard and wheel volume is an unmute too, like the slider drag:
      // raising a muted level must become audible, not look dead.
      if (muted) {
        setPending((current) => ({ ...current, muted: false }));
        send("mute", false);
      }
      setVolume(volRef.current + delta);
    },
    [muted, send, setVolume],
  );

  // Dragging the slider is an unmute: a muted track must not swallow the level.
  const dragVolume = useCallback(
    (value: number) => {
      if (muted) {
        setPending((current) => ({ ...current, muted: false }));
        send("mute", false);
      }
      setVolume(value);
    },
    [muted, send, setVolume],
  );

  const toggleMute = useCallback(() => {
    // A zero level is already silent, so muting it again would do nothing.
    if (silent && Math.round(local?.volume ?? 0) === 0) {
      const restored = Math.round(MAX_VOLUME / 4);
      volRef.current = restored;
      setVolume(restored);
      setPending((current) => ({ ...current, muted: false }));
      send("mute", false);
      return;
    }
    // Send the target, not a toggle: mpv cycles and two senders would cancel.
    const next = !silent;
    setPending((current) => ({ ...current, muted: next }));
    send("mute", next);
  }, [local?.volume, send, setVolume, silent]);

  const changeSpeed = useCallback(
    (direction: 1 | -1) => {
      const found = SPEEDS.findIndex((speed) => Math.abs(speed - speedRef.current) < 0.01);
      const from = found === -1 ? SPEEDS.indexOf(1) : found;
      const next = SPEEDS[Math.min(SPEEDS.length - 1, Math.max(0, from + direction))];
      speedRef.current = next;
      send("speed", next);
      showHud("Speed", `${next}×`);
    },
    [send, showHud],
  );

  // Nuvio's speed control cycles through the list and wraps.
  const cycleSpeed = useCallback(() => {
    const found = SPEEDS.findIndex((speed) => Math.abs(speed - speedRef.current) < 0.01);
    const next = SPEEDS[(found === -1 ? SPEEDS.indexOf(1) : found + 1) % SPEEDS.length];
    speedRef.current = next;
    send("speed", next);
    showHud("Speed", `${next}×`);
  }, [send, showHud]);

  const cycleSub = useCallback(() => {
    if (subTracks.length === 0) return;
    manualSub.current = sessionRef.current?.key ?? null;
    const from =
      local?.activeSub != null
        ? subTracks.findIndex((track) => track.id === local.activeSub)
        : -1;
    const track = from + 1 >= subTracks.length ? null : subTracks[from + 1];
    subSeq.current += 1;
    const keepsAddon =
      track?.external === true &&
      loadedSub?.label != null &&
      track.label.trim().toLowerCase() === loadedSub.label.trim().toLowerCase();
    if (!keepsAddon) setLoadedSub(null);
    setSelectedLang(track ? langLabel(track.lang, track.label) : OFF);
    void queueSub(() => send("sub", track?.id ?? null));
    rememberSubtitle(
      sessionRef.current?.key,
      track
        ? { lang: langLabel(track.lang, track.label), trackId: track.id }
        : { lang: "", off: true },
    );
  }, [loadedSub?.label, local?.activeSub, queueSub, send, subTracks]);

  const cycleAudio = useCallback(() => {
    if (audioTracks.length === 0) return;
    pendingAudio.current = null;
    const from =
      local?.activeAudio != null
        ? audioTracks.findIndex((track) => track.id === local.activeAudio)
        : -1;
    send("audio", audioTracks[(from + 1) % audioTracks.length].id);
  }, [audioTracks, local?.activeAudio, send]);

  const cycleVideoMode = useCallback(() => {
    const at = VIDEO_MODES.findIndex((mode) => mode.id === videoMode);
    const next = VIDEO_MODES[(at + 1) % VIDEO_MODES.length];
    setVideoMode(next.id);
    try {
      window.localStorage.setItem(VIDEO_MODE_KEY, next.id);
    } catch {
      // Storage can be blocked; the mode still applies to this session.
    }
    send("video-mode", next.id);
    showHud("Picture", next.label);
  }, [send, showHud, videoMode]);

  const toggleSurface = useCallback((next: Exclude<Surface, null>) => {
    setSurface((current) => (current === next ? null : next));
  }, []);

  const loadSubtitles = useCallback(
    async (force = false) => {
      // Without a session the panel would spin forever on a null list. Cloud
      // sessions have no addon identity, so only local subtitle files apply.
      if (!session || cloudSession) {
        setSubs([]);
        return;
      }
      if (subs && !force) return;
      const seq = ++subsSeq.current;
      setSubs(null);
      try {
        const result = await api.subtitles({
          id: session.metaId,
          mediaType: session.type,
          season: session.season,
          episode: session.episode,
        });
        if (seq === subsSeq.current) setSubs(result);
      } catch {
        if (seq === subsSeq.current) setSubs([]);
      }
    },
    [session?.metaId, session?.type, session?.season, session?.episode, subs, cloudSession],
  );

  const loadSources = useCallback(
    async (force = false): Promise<StreamOption[] | null> => {
      if (!session || cloudSession || (sources && !force)) return sources ?? null;
      const seq = ++sourceSeq.current;
      setSourceBusy(true);
      try {
        const result = await api.streams({
          id: details?.imdbId ?? details?.id ?? session.metaId,
          mediaType: session.type,
          season: session.season,
          episode: session.episode,
          imdbId: details?.imdbId,
        });
        if (seq === sourceSeq.current) {
          setSources(result);
          return result;
        }
        return null;
      } catch (e) {
        if (seq === sourceSeq.current) {
          notify(e instanceof Error ? e.message : String(e), "error");
        }
        return null;
      } finally {
        if (seq === sourceSeq.current) setSourceBusy(false);
      }
    },
    [cloudSession, details?.id, details?.imdbId, notify, session?.metaId, session?.type, session?.season, session?.episode, sources],
  );

  const openSubs = useCallback(() => {
    if (surface === "subs") {
      setSurface(null);
      return;
    }
    setSurface("subs");
    void loadSubtitles();
    setSelectedLang(
      activeSub ? langLabel(activeSub.lang, activeSub.label) : loadedSub ? langLabel(loadedSub.lang) : null,
    );
  }, [activeSub?.lang, activeSub?.label, loadSubtitles, loadedSub?.lang, surface]);

  const chooseSub = useCallback(
    (variant: SubVariant) => {
      const previous = loadedSub;
      // The same addon is already the live track, so leave it alone.
      if (variant.url && previous?.url === variant.url && activeSub?.external) return;
      manualSub.current = sessionRef.current?.key ?? null;
      const seq = ++subSeq.current;
      setSelectedLang(variant.lang);
      if (variant.trackId != null) {
        setLoadedSub(null);
        void queueSub(() => send("sub", variant.trackId));
        rememberSubtitle(sessionRef.current?.key, { lang: variant.lang, trackId: variant.trackId });
        return;
      }
      if (!variant.url) return;
      const url = variant.url;
      const title = variant.label ?? variant.lang;
      const choice: LoadedSub = {
        lang: variant.lang,
        label: title,
        url,
        addon: variant.source,
      };
      setLoadedSub(choice);
      void queueSub(() => api.player.subtitle(url, title))
        .then(() => {
          if (!alive.current || seq !== subSeq.current) return;
          rememberSubtitle(sessionRef.current?.key, choice);
          notify("Subtitles loaded", "success", `Subtitles from ${variant.source ?? "Addons"} loaded`);
        })
        .catch((error) => {
          // A subtitle that lost its player to a close is not a failure to show.
          if (!alive.current || seq !== subSeq.current) return;
          setLoadedSub(previous);
          setSelectedLang(
            activeSub ? langLabel(activeSub.lang, activeSub.label) : previous ? previous.lang : null,
          );
          notify(error instanceof Error ? error.message : String(error), "error");
        });
    },
    [activeSub, loadedSub, notify, queueSub, send],
  );

  const turnSubsOff = useCallback(() => {
    manualSub.current = sessionRef.current?.key ?? null;
    subSeq.current += 1;
    setLoadedSub(null);
    setSelectedLang(OFF);
    void queueSub(() => send("sub", null));
    rememberSubtitle(sessionRef.current?.key, { lang: "", off: true });
  }, [queueSub, send]);

  const openEpisodes = useCallback(() => {
    setSeason(session?.season ?? queue[0]?.season ?? null);
    toggleSurface("episodes");
  }, [queue, session?.season, toggleSurface]);

  const switchSource = useCallback(
    async (stream: StreamOption) => {
      const session = sessionRef.current;
      if (!session) return;
      const priorLoaded = loadedSub;
      const priorLang = selectedLang;
      setSourceBusy(true);
      try {
        const url = await resolveStream(stream);
        if (!alive.current) return;
        const opened = await playRequest({
          url,
          title: local?.title || session.name,
          startAt: posRef.current,
          session,
        });
        if (!opened) return;
        rememberSource(session.key, stream);
        if (!alive.current) return;
        // The same session object is reused, so nothing else re-applies the
        // settings to the new mpv, which also has no addon subtitle track.
        setLoadedSub(null);
        setSelectedLang(null);
        frameCache.current.clear();
        frameBucket.current = 0;
        pushPlaybackPrefs();
        setSurface(null);
        setSourceGen((value) => value + 1);
        // Re-apply choices through the pending-restore paths: they wait for
        // the new file's tracks, so nothing races its FileLoaded. The live
        // selection (not just the remembered one) is what carries over.
        const saved = rememberedSubtitle(session.key);
        if (priorLoaded?.url) {
          pendingRestore.current = {
            key: session.key,
            saved: {
              lang: priorLoaded.lang,
              label: priorLoaded.label,
              url: priorLoaded.url,
              addon: priorLoaded.addon,
            },
          };
        } else if (priorLang === OFF || saved?.off) {
          pendingRestore.current = { key: session.key, saved: { lang: "", off: true } };
        } else if (priorLang) {
          const active = subTracks.find((track) => track.selected);
          pendingRestore.current = {
            key: session.key,
            saved: { lang: priorLang, trackId: active?.id },
          };
        } else if (saved && saved.trackId != null && !saved.url) {
          pendingRestore.current = { key: session.key, saved };
        }
        const activeAudio = audioTracks.find((track) => track.selected);
        if (activeAudio) {
          pendingAudio.current = {
            key: session.key,
            lang: langLabel(activeAudio.lang, activeAudio.label),
          };
        }
      } catch (e) {
        notify(e instanceof Error ? e.message : String(e), "error");
      } finally {
        setSourceBusy(false);
      }
    },
    [
      audioTracks,
      loadedSub,
      local?.title,
      notify,
      playRequest,
      pushPlaybackPrefs,
      queueSub,
      resolveStream,
      selectedLang,
      send,
      subTracks,
    ],
  );

  // A source that dies is re-resolved from its addon and reopened at the same
  // spot, silently: the token may simply have expired. A second failure within
  // a minute is not a blip, so that one surfaces.
  const lastRetry = useRef(0);
  const retrying = useRef(false);
  // Sources that have died this session, by identity (addon + url/hash), so
  // the fallback walk never re-picks the corpse or another copy of it.
  const deadSources = useRef<Set<string>>(new Set());
  const sourceIdentity = useCallback((stream: StreamOption) => {
    const id = stream.infoHash ?? stream.url ?? stream.name ?? "";
    return `${stream.addon}\u0000${id}`;
  }, []);
  const resumeDropped = useCallback(async () => {
    const session = sessionRef.current;
    const source = playingSource;
    const priorLoaded = loadedSub;
    const priorLang = selectedLang;
    if (!session || !source) return false;
    try {
      const url = await resolveStream(source);
      if (!alive.current) return false;
      const ok = await playRequest({
        url,
        title: local?.title || session.name,
        startAt: posRef.current,
        session,
      });
      if (ok) {
        // The dead player's addon track is gone with it; restore the live
        // subtitle/audio choices onto the reopened file like a source switch.
        setLoadedSub(null);
        setSourceGen((value) => value + 1);
        if (priorLoaded?.url) {
          pendingRestore.current = {
            key: session.key,
            saved: {
              lang: priorLoaded.lang,
              label: priorLoaded.label,
              url: priorLoaded.url,
              addon: priorLoaded.addon,
            },
          };
        } else if (priorLang === OFF) {
          pendingRestore.current = { key: session.key, saved: { lang: "", off: true } };
        } else if (priorLang) {
          const active = subTracks.find((track) => track.selected);
          pendingRestore.current = {
            key: session.key,
            saved: { lang: priorLang, trackId: active?.id },
          };
        }
        const activeAudio = audioTracks.find((track) => track.selected);
        if (activeAudio) {
          pendingAudio.current = {
            key: session.key,
            lang: langLabel(activeAudio.lang, activeAudio.label),
          };
        }
      }
      return ok;
    } catch {
      return false;
    }
  }, [
    audioTracks,
    local?.title,
    loadedSub,
    playRequest,
    playingSource,
    resolveStream,
    selectedLang,
    subTracks,
  ]);

  useEffect(() => {
    if ((!dropped && !dead) || retrying.current) return;
    const now = Date.now();
    // Cloud has one stream and no addon to re-hunt: closing and starting again
    // from the Cloud screen is the only retry.
    if (cloudSession || now - lastRetry.current < 60_000) {
      retryGen.current = local?.generation ?? -1;
      setRetryError(
        cloudSession
          ? "The Cloud stream stopped. Close the player and start it again."
          : "The stream keeps dropping. Choose another source.",
      );
      return;
    }
    lastRetry.current = now;
    retrying.current = true;
    const deadSource = playingSource;
    if (deadSource) {
      deadSources.current.add(sourceIdentity(deadSource));
      if (deadSource.infoHash) {
        // Other copies of the same torrent die with it.
        deadSources.current.add(`\u0000${deadSource.infoHash}`);
      }
    }
    void resumeDropped().then(async (ok) => {
      retrying.current = false;
      if (ok) return;
      // The same source is really dead: walk untried candidates (fresh list
      // first, so signed URLs are new) instead of surfacing an error.
      if (deadSource && sessionRef.current && !cloudSession) {
        try {
          const refreshed = await loadSources(true);
          const fresh = refreshed ?? sources ?? [];
          const next = fresh.find(
            (option) =>
              option.playable !== false &&
              !deadSources.current.has(sourceIdentity(option)) &&
              !(option.infoHash && deadSources.current.has(`\u0000${option.infoHash}`)) &&
              (option.url?.startsWith("http") || option.infoHash),
          );
          if (next) {
            await switchSource(next);
            return;
          }
        } catch {
          // Fall through to the error card below.
        }
      }
      retryGen.current = local?.generation ?? -1;
      setRetryError("The stream ended early and could not be resumed. Choose another source.");
    });
  }, [cloudSession, dead, dropped, loadSources, playingSource, resumeDropped, sourceIdentity, sources, switchSource]);

  // A retry failure stays until a newer player reports a healthy picture.
  useEffect(() => {
    if (!retryError) return;
    if ((local?.generation ?? -1) === retryGen.current) return;
    if (local?.error || local?.cutShort) return;
    setRetryError(null);
  }, [local?.generation, local?.error, local?.cutShort, retryError]);

  // While a control holds keyboard focus the chrome stays, so the focus ring
  // does not vanish mid-keyboard navigation.
  const controlFocused = useCallback(() => {
    const active = document.activeElement;
    return Boolean(
      active instanceof HTMLElement &&
        active !== document.body &&
        rootRef.current?.contains(active) &&
        active.matches("button, input, [role='slider'], a") &&
        active.matches(":focus-visible"),
    );
  }, []);

  const bump = useCallback(() => {
    // Pointer moves arrive far faster than the chrome needs to react.
    const now = Date.now();
    if (now - bumpAt.current < 150) return;
    bumpAt.current = now;
    actAt.current = now;
    if (locked) return;
    setChrome(true);
  }, [locked]);

  // Keep the close controls on screen while a source is opening or has failed,
  // and while paused: a paused frame with vanished controls reads as frozen.
  // The guide is part of the opening moment, so the chrome stays up with it.
  const holdChrome = Boolean(
    loading || failed || local?.ended || surface || guideOn || paused,
  );

  // The HUD only needs a countdown while it is on screen, and the poll only
  // runs then: a hidden HUD asking every 100ms is a wakeup for nothing.
  useEffect(() => {
    if (holdChrome || locked || !chrome) return;
    actAt.current = Date.now();
    const tick = window.setInterval(() => {
      if (Date.now() - actAt.current < 3000) return;
      if (dragging.current || overTrack.current) return;
      // :focus-visible is the keyboard signal; a mouse-clicked slider does not
      // match it, or it would hold the controls forever.
      if (controlFocused()) return;
      setChrome(false);
    }, 100);
    return () => {
      window.clearInterval(tick);
    };
  }, [holdChrome, locked, chrome, controlFocused]);

  // A panel belongs to the chrome; when the chrome leaves, so does the panel.
  useEffect(() => {
    if (!chrome) setSurface(null);
  }, [chrome]);

  // An open panel holds the chrome on screen while it is open.
  useEffect(() => {
    if (!surface) return;
    actAt.current = Date.now();
    setChrome(true);
  }, [surface]);

  // Locking hides every control; a panel cannot stay open over the lock.
  useEffect(() => {
    if (!locked) return;
    setChrome(false);
    setSurface(null);
  }, [locked]);

  const dismissNext = useCallback(() => {
    setNextOff(true);
  }, []);

  // Each episode is a fresh session: clear everything that belonged to the
  // previous one, including a dismissed next-episode card.
  useEffect(() => {
    // Anything still loading for the old episode must not write here.
    subsSeq.current += 1;
    sourceSeq.current += 1;
    setSubs(null);
    setSources(null);
    setSourceFilter(null);
    setSelectedLang(null);
    setNextOff(false);
    setBadArt([]);
    setSurface(null);
    setLoadedSub(null);
    setScrub(null);
    if (scrubTimer.current) window.clearTimeout(scrubTimer.current);
    setPending({});
    setCtxMenu(null);
    setHud(null);
    setVolOsd(false);
    frameCache.current.clear();
    frameBucket.current = 0;
  }, [session?.key]);

  // Warm the addon subtitle hunt while the episode plays, so the panel opens
  // with the list already in. Only the session restarts it, not `subs`.
  useEffect(() => {
    if (session?.key && !cloudSession) void loadSubtitles(true);
  }, [session?.key, cloudSession]);

  // The notice names the track that actually took the slot, once the picture is
  // up, so it can never claim a subtitle that is not on screen.
  const subTold = useRef<string | null>(null);
  useEffect(() => {
    const key = session?.key;
    if (!key || subTold.current === key || !firstFrame) return;
    if (activeSub?.selected && !activeSub.external) {
      subTold.current = key;
      notify(
        "Subtitles loaded",
        "success",
        `Embedded ${langLabel(activeSub.lang, activeSub.label)} track`,
      );
      return;
    }
    if (!loadedSub || !activeSub?.external) return;
    subTold.current = key;
    notify("Subtitles loaded", "success", `Subtitles from ${loadedSub.addon ?? "addons"} loaded`);
  }, [session?.key, firstFrame, activeSub, loadedSub, notify]);

  // Markers are stored per episode, keyed like the session. The command still
  // names the argument `metaId`. With no hand-set markers, IntroDB supplies the
  // community timestamps, so most shows skip without any setup.
  const imdbId = details?.imdbId ?? null;
  useEffect(() => {
    setMarkers(null);
    const key = session?.key;
    if (!key || !isTauri()) return;
    let live = true;
    invoke<SkipEntry | null>("skip_get", { metaId: key })
      .then(
        (entry) =>
          entry ??
          (cloudSession
            ? null
            : invoke<SkipEntry | null>("skip_lookup", {
                imdbId,
                season: session?.season ?? null,
                episode: session?.episode ?? null,
              })),
      )
      .then((entry) => {
        if (live) setMarkers(entry);
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [session?.key, imdbId, session?.season, session?.episode, cloudSession]);

  // The saved level is pushed once per session, then echoes keep the ref true.
  const volumeSession = useRef<string | null>(null);
  useEffect(() => {
    if (!local) return;
    const key = session?.key ?? "";
    if (volumeSession.current !== key) {
      volumeSession.current = key;
      const next = readVolume();
      volRef.current = next;
      setVolLevel(next);
      send("volume", next);
      return;
    }
    // A tick that predates the last set here must not rewind the slider.
    if (Date.now() - volTouched.current < 800) return;
    volRef.current = Math.round(local.volume);
    setVolLevel(Math.round(local.volume));
  }, [local?.volume, send, session?.key]);

  useEffect(() => {
    speedRef.current = local?.speed ?? speedRef.current;
  }, [local?.speed]);

  useEffect(() => {
    posRef.current = position;
    livePct.current = duration > 0 ? Math.min(100, (position / duration) * 100) : 0;
  }, [duration, position]);

  // Trakt scrobbling: start on open, pause on pause, stop on end or close, and
  // a throttled start now and then to carry the playhead. Failures are dropped
  // because the account may not be connected and playback must not wait.
  const traktKey = session?.key ?? null;
  // Cloud keys are not Trakt ids; scrobbling belongs to Duvy's own sessions.
  const traktOn = Boolean(settings?.traktScrobble && traktKey && !cloudSession);
  const scrobbleLive = Boolean(local && !local.paused && !local.ended);

  const pushScrobble = useCallback((key: string, action: "start" | "pause" | "stop") => {
    traktRef.current = { key, action, at: Date.now(), pct: livePct.current };
    void api.trakt.scrobble(action, key, livePct.current).catch(() => undefined);
  }, []);

  const reportScrobble = useCallback(
    (action: "start" | "pause" | "stop") => {
      if (!traktKey || !traktOn) return;
      const last = traktRef.current;
      if (last.key === traktKey && last.action === action) return;
      pushScrobble(traktKey, action);
    },
    [pushScrobble, traktKey, traktOn],
  );

  useEffect(() => {
    if (!traktOn || !local) return;
    reportScrobble(local.ended ? "stop" : local.paused ? "pause" : "start");
  }, [traktOn, local?.paused, local?.ended, reportScrobble]);

  useEffect(() => {
    if (!traktOn || !scrobbleLive) return;
    const timer = window.setInterval(() => {
      const last = traktRef.current;
      if (!last.key || Date.now() - last.at < 25000) return;
      if (Math.abs(livePct.current - last.pct) < 1) return;
      pushScrobble(last.key, "start");
    }, 5000);
    return () => window.clearInterval(timer);
  }, [traktOn, scrobbleLive, pushScrobble]);

  // Closing the player, changing episode, or leaving the screen ends it.
  useEffect(() => {
    if (!traktOn) return;
    return () => {
      const last = traktRef.current;
      if (last.key && last.action !== "stop") pushScrobble(last.key, "stop");
    };
  }, [traktOn, traktKey, pushScrobble]);

  // The thumb stays where it was dropped until the seek echo catches up; a
  // refused seek expires on the next tick after the hold window.
  useEffect(() => {
    if (scrub == null || dragging.current) return;
    if (Math.abs(position - scrub) < 1.5 || Date.now() - scrubAt.current > 1500) setScrub(null);
  }, [position, scrub]);

  // The preview above is only a preview: mpv draws the real subtitles, so the
  // same values are pushed to it, debounced so dragging a slider stays cheap.
  useEffect(() => {
    const timer = window.setTimeout(pushSubStyle, 150);
    return () => window.clearTimeout(timer);
  }, [session?.key, pushSubStyle]);

  // A session comes back with the subtitle it was left on, once per open.
  const subRestored = useRef<string | null>(null);
  const pendingRestore = useRef<{ key: string; saved: SubtitleMemory } | null>(null);

  // After a source switch (or a dropped-stream resume) the new file's tracks
  // arrive over a few ticks: apply the pending choice once they land.
  // Embedded picks match by language first, never by blindly re-sending the
  // old file's numeric id; nothing may race the new file's FileLoaded, so
  // addon/off restores also wait for playback to be live. A pending entry
  // expires on session change, on a manual pick, or once settled tracks
  // hold no match, so it can never fire stale over a later choice.
  useEffect(() => {
    const pending = pendingRestore.current;
    if (!pending) return;
    const key = session?.key;
    if (!key || pending.key !== key) {
      pendingRestore.current = null;
      return;
    }
    if (manualSub.current === key) {
      pendingRestore.current = null;
      return;
    }
    const saved = pending.saved;
    if (saved.url) {
      if (!local?.playing) return;
      pendingRestore.current = null;
      const choice: LoadedSub = {
        lang: saved.lang,
        label: saved.label,
        url: saved.url,
        addon: saved.addon,
      };
      setLoadedSub(choice);
      setSelectedLang(saved.lang);
      void queueSub(() => api.player.subtitle(saved.url as string, saved.label ?? saved.lang)).catch(
        () => {
          if (alive.current) setLoadedSub(null);
        },
      );
      return;
    }
    if (saved.off) {
      if (!local?.playing) return;
      pendingRestore.current = null;
      setLoadedSub(null);
      setSelectedLang(OFF);
      void queueSub(() => send("sub", null));
      return;
    }
    if (subTracks.length === 0) return;
    const track =
      subTracks.find(
        (candidate) =>
          !candidate.external && saved.lang && langLabel(candidate.lang, candidate.label) === saved.lang,
      ) ??
      subTracks.find(
        (candidate) =>
          !candidate.external && !saved.lang && saved.trackId != null && candidate.id === saved.trackId,
      );
    pendingRestore.current = null;
    if (!track) return;
    setLoadedSub(null);
    setSelectedLang(langLabel(track.lang, track.label));
    void queueSub(() => send("sub", track.id));
  }, [session?.key, subTracks, local?.playing, queueSub, send]);

  // The audio counterpart: re-pick the live audio language on the new file.
  useEffect(() => {
    const pending = pendingAudio.current;
    if (!pending) return;
    const key = session?.key;
    if (!key || pending.key !== key) {
      pendingAudio.current = null;
      return;
    }
    if (audioTracks.length === 0 || !local?.playing) return;
    const matches = (candidate: (typeof audioTracks)[number]) =>
      langLabel(candidate.lang, candidate.label) === pending.lang;
    const track = audioTracks.find(matches);
    const already = audioTracks.some((candidate) => candidate.selected && matches(candidate));
    pendingAudio.current = null;
    if (track && !already) void send("audio", track.id);
  }, [session?.key, audioTracks, local?.playing, send]);
  const playerReady = Boolean(local);
  useEffect(() => {
    const key = session?.key;
    if (!key || !playerReady || subRestored.current === key) return;
    subRestored.current = key;
    const saved = rememberedSubtitle(key);
    if (!saved) return;
    if (saved.off) {
      setLoadedSub(null);
      setSelectedLang(OFF);
      void queueSub(() => send("sub", null));
      return;
    }
    setSelectedLang(langLabel(saved.lang));
    if (saved.trackId != null) {
      if (subTracks.length === 0) {
        // Tracks have not landed yet: sending the old file's id now would be
        // rejected (or pick a different language). Wait for them instead.
        pendingRestore.current = { key, saved };
        return;
      }
      const track =
        subTracks.find(
          (candidate) =>
            !candidate.external && saved.lang && langLabel(candidate.lang, candidate.label) === saved.lang,
        ) ?? subTracks.find((candidate) => candidate.id === saved.trackId);
      setLoadedSub(null);
      void queueSub(() => send("sub", track?.id ?? saved.trackId));
      return;
    }
    if (!saved.url) return;
    const url = saved.url;
    setLoadedSub({ lang: saved.lang, label: saved.label, url, addon: saved.addon });
    void queueSub(() => api.player.subtitle(url, saved.label ?? saved.lang)).catch(() => {
      // A failed restore must not keep claiming the track is loaded.
      setLoadedSub(null);
    });
  }, [session?.key, playerReady, queueSub, send, subTracks]);

  // The addon hunt runs beside the stream, so the track it found is handed over
  // as the file opens. mpv turns away a track until a file is live, so each
  // refusal is retried while the stream settles.
  const autoSub = useRef<string | null>(null);
  useEffect(() => {
    const key = session?.key;
    if (!key || cloudSession || autoSub.current === key || !playerReady || !subs?.length)
      return;
    // An explicit choice, including off, outranks any guess of ours.
    if (rememberedSubtitle(key)) {
      autoSub.current = key;
      return;
    }
    // The file's own track is better synced than anything an addon offers.
    if (subTracks.some((track) => track.selected && !track.external)) {
      autoSub.current = key;
      return;
    }
    const want = (settings?.subtitleLanguage ?? "").trim().toLowerCase().slice(0, 2);
    if (!want) return;
    const track = subs.find(
      (entry) => (entry.lang ?? "").trim().toLowerCase().slice(0, 2) === want,
    );
    if (!track) return;
    autoSub.current = key;
    const seq = subSeq.current;
    const handOver = async (attempt: number): Promise<void> => {
      // A manual pick during a retry always wins, and a session that moved
      // on during the backoff must never receive the old episode's track.
      if (manualSub.current === key || rememberedSubtitle(key)) return;
      if (sessionRef.current?.key !== key || seq !== subSeq.current) return;
      try {
        await queueSub(() => api.player.subtitle(track.url, track.label ?? track.lang));
      } catch (error) {
        if (attempt >= 3 || sessionRef.current?.key !== key || seq !== subSeq.current) throw error;
        await new Promise((resolve) => window.setTimeout(resolve, 700));
        return handOver(attempt + 1);
      }
      if (sessionRef.current?.key !== key || seq !== subSeq.current) return;
      setSelectedLang(langLabel(track.lang, track.label));
      setLoadedSub({
        lang: langLabel(track.lang, track.label),
        label: track.label ?? track.lang,
        url: track.url,
        addon: track.addon,
      });
    };
    void handOver(1).catch(() => undefined);
  }, [session?.key, cloudSession, playerReady, queueSub, subs, subKey, settings?.subtitleLanguage]);

  // A file handover or an embedded pick drops the addon track underneath it.
  useEffect(() => {
    if (activeSub?.external) {
      wasExternalSub.current = true;
      return;
    }
    if (activeSub && wasExternalSub.current) {
      wasExternalSub.current = false;
      setLoadedSub(null);
    }
  }, [activeSub?.external, activeSub?.id]);

  // The picture mode lives on the mpv process, so each new one gets it again.
  useEffect(() => {
    send("video-mode", videoMode);
    // Only on a new session: the cycle button already pushes its own change.
  }, [send, session?.key]);

  // Local storage is the persistence layer for the whole style, delay included.
  useEffect(() => {
    try {
      window.localStorage.setItem(SUB_STYLE_KEY, JSON.stringify(subStyle));
    } catch {
      // Storage can be full or blocked; the panel still works for this session.
    }
  }, [subStyle]);

  const patchSubStyle = useCallback((patch: Partial<SubtitleStyle>) => {
    setSubStyle((current) => ({ ...current, ...patch }));
  }, []);

  const nudgeDelay = useCallback((delta: number) => {
    setSubStyle((current) => ({ ...current, delay: tenths(current.delay + delta, current.delay) }));
  }, []);

  // Up next is an offer, never an action: the next episode starts only when
  // the viewer asks for it.

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      const target = event.target as HTMLElement | null;
      // A slider keeps focus after a drag; it must not swallow the shortcuts.
      const typing =
        target instanceof HTMLElement &&
        (target.isContentEditable ||
          (["INPUT", "SELECT", "TEXTAREA"].includes(target.tagName) &&
            !(target instanceof HTMLInputElement && target.type === "range")));
      if (typing) return;
      // Any key wakes the chrome, even one with no shortcut: Tab/Shift from
      // body focus never reach the player root's own key handler.
      bump();
      const key = event.key;
      // A focused range input owns its arrows; seeking from here would fight it.
      if (target instanceof HTMLInputElement && target.type === "range") {
        const up = key === "ArrowUp" || key === "ArrowRight";
        const down = key === "ArrowDown" || key === "ArrowLeft";
        if (up || down) {
          event.preventDefault();
          changeVolume(up ? 5 : -5);
          bump();
          return;
        }
      }
      if (locked && key !== "Escape") return;
      // A panel owns the keyboard; Escape still closes it.
      if (surface && key !== "Escape") return;
      // An open context menu owns its keys (Escape/Tab/arrows) too.
      if (ctxMenu) return;
      // Holding a seek or volume key keeps stepping; every other key acts once.
      const seeks = /^(Arrow(Left|Right|Up|Down)|j|J|l|L)$/.test(key);
      if (event.repeat && !seeks) return;
      let handled = true;
      switch (key) {
        case " ":
        case "k":
        case "K":
          // Space on a focused player button is already a click; that path owns it.
          if (key === " " && target instanceof HTMLButtonElement && target.closest(".pv")) break;
          if (event.repeat) break;
          event.preventDefault();
          togglePause();
          break;
        case "ArrowLeft":
        case "ArrowRight":
          event.preventDefault();
          seekRel((key === "ArrowLeft" ? -1 : 1) * (event.shiftKey ? 60 : step));
          break;
        case "j":
        case "J":
          event.preventDefault();
          seekRel(-10);
          break;
        case "l":
        case "L":
          event.preventDefault();
          seekRel(10);
          break;
        case "ArrowUp":
        case "ArrowDown":
          event.preventDefault();
          changeVolume(key === "ArrowUp" ? 5 : -5);
          break;
        case "m":
        case "M":
          toggleMute();
          break;
        case "f":
        case "F":
          void toggleFullscreen();
          break;
        case "s":
        case "S":
          cycleSub();
          break;
        case "a":
        case "A":
          cycleAudio();
          break;
        case "+":
        case "=":
          changeSpeed(1);
          break;
        case "-":
        case "_":
          changeSpeed(-1);
          break;
        case "n":
        case "N":
          if (nextEpisode && !busy) void playVideo(nextEpisode);
          break;
        case "i":
        case "I":
          toggleSurface("info");
          break;
        case "?":
          toggleSurface("keys");
          break;
        case "Escape":
          if (locked) {
            setLocked(false);
            setChrome(true);
          } else if (surface) setSurface(null);
          else if (showNext) dismissNext();
          else if (fullscreen) leaveFullscreen();
          // Escape never ends playback; leaving is the explicit Close.
          else setChrome(false);
          return;
        default:
          handled = false;
      }
      if (handled) bump();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [
    bump,
    busy,
    changeSpeed,
    changeVolume,
    ctxMenu,
    cycleAudio,
    cycleSub,
    dismissNext,
    fullscreen,
    leaveFullscreen,
    locked,
    nextEpisode,
    playVideo,
    seekRel,
    showNext,
    step,
    surface,
    toggleFullscreen,
    toggleMute,
    togglePause,
    toggleSurface,
  ]);

  // Wheel over the picture changes the level, the way a media player does.
  const playing = Boolean(local);
  useEffect(() => {
    if (!playing) return;
    const onWheel = (event: WheelEvent) => {
      // Panels own their scrolling; only the bare picture takes the wheel.
      if (surface || locked) return;
      // One step per gesture beat, or a trackpad floods the engine.
      const at = Date.now();
      if (at - wheelAt.current < 60) return;
      wheelAt.current = at;
      event.preventDefault();
      bump();
      changeVolume(event.deltaY < 0 ? 5 : -5);
    };
    window.addEventListener("wheel", onWheel, { passive: false });
    return () => window.removeEventListener("wheel", onWheel);
  }, [bump, changeVolume, locked, playing, surface]);

  const loadSubtitleFile = useCallback(async () => {
    if (!isTauri()) {
      notify("Picking a subtitle file needs the desktop app", "error");
      return;
    }
    const session = sessionRef.current?.key ?? null;
    let seq = subSeq.current;
    try {
      const selected = await open({
        multiple: false,
        filters: [{ name: "Subtitles", extensions: ["srt", "ass", "ssa", "vtt", "sub"] }],
      });
      if (typeof selected !== "string") return;
      if (!alive.current || session !== (sessionRef.current?.key ?? null)) return;
      manualSub.current = session;
      const name = selected.split(/[\\/]/).pop() ?? "Subtitle";
      seq = ++subSeq.current;
      await queueSub(() => api.player.subtitle(selected, name));
      if (!alive.current || seq !== subSeq.current) return;
      if (session !== (sessionRef.current?.key ?? null)) return;
      setLoadedSub({ lang: name, label: name, url: selected, addon: "File" });
      setSelectedLang(name);
      rememberSubtitle(session, { lang: name, url: selected, label: name });
      notify(`Loaded ${name}`, "success");
    } catch (e) {
      // The picker can outlive the screen, and its failure is then expected.
      if (!alive.current || seq !== subSeq.current) return;
      if (session !== (sessionRef.current?.key ?? null)) return;
      notify(e instanceof Error ? e.message : String(e), "error");
    }
  }, [notify, queueSub]);

  // Stable handlers keep the memoized panels out of the tick re-render.
  const closeSurface = useCallback(() => setSurface(null), []);
  const refreshSources = useCallback(() => void loadSources(true), [loadSources]);
  const retrySource = useCallback(() => {
    setSurface("sources");
    // The list that failed may be stale links, so this pass refetches.
    void loadSources(true);
  }, [loadSources]);
  const reloadSubs = useCallback(() => void loadSubtitles(true), [loadSubtitles]);
  const resetSubStyle = useCallback(() => setSubStyle(DEFAULT_SUB_STYLE), []);
  const pickEpisode = useCallback(
    (video: Video) => {
      setSurface(null);
      void playVideo(video);
    },
    [playVideo],
  );

  // Panel rows, rebuilt only when their inputs move.
  const shortcutRows = useMemo<Array<[string, string]>>(
    () => [
      ["Space / K", "Play and pause"],
      ["← / →", `Seek ${step}s`],
      ["Shift + ← / →", "Seek 60s"],
      ["J / L", "Seek 10s back and ahead"],
      ["↑ / ↓", "Volume up and down"],
      ["M", "Mute"],
      ["S", "Cycle subtitles"],
      ["A", "Cycle audio"],
      ["+ / −", "Speed up and down"],
      ["N", "Next episode"],
      ["I", "Stream info"],
      ["F", "Fullscreen"],
      ["?", "This sheet"],
      ["Esc", "Close panel or exit fullscreen"],
    ],
    [step],
  );

  // The stream, not the player: shape, rate, codec. Playback state belongs to
  // the HUD, so this panel never repeats it.
  const media = local?.media ?? null;
  const shape = media?.aspect ? aspectLabel(media.aspect) : null;
  const videoRows: Array<[string, string | null]> = media
    ? [
        ["Resolution", media.width > 0 ? `${media.width} × ${media.height}` : null],
        [
          "Aspect",
          media.aspect ? `${media.aspect.toFixed(2)}:1${shape ? ` · ${shape}` : ""}` : null,
        ],
        ["Frame rate", media.fps ? `${Number(media.fps.toFixed(3))} fps` : null],
        ["Bitrate", media.bitrate ? bitrateLabel(media.bitrate) : null],
        ["Codec", media.videoCodec ?? null],
        ["HDR", media.hdr ?? null],
      ]
    : [];

  const sourceRows = useMemo<Array<[string, string | null]>>(
    () => [
      ["Size", playingSource?.size ?? null],
      [
        "Cached",
        playingSource
          ? [
              playingSource.cached ? "Yes" : "No",
              playingSource.seeders ? `${playingSource.seeders} seeders` : null,
            ]
              .filter(Boolean)
              .join(" · ")
          : null,
      ],
      ["Languages", playingSource?.languages.length ? playingSource.languages.join(", ") : null],
    ],
    [playingSource],
  );

  // A built-in track came from the container, so name the addon that served it.
  const streamAddon = playingSource?.addon ?? "Built in";

  const audioRows = useMemo<Array<[string, string | null]>>(
    () => [
      [
        "Track",
        activeAudio
          ? [activeAudio.lang ? langLabel(activeAudio.lang) : activeAudio.label, activeAudio.details]
              .filter(Boolean)
              .join(" · ")
          : "Default",
      ],
      ["Source", activeAudio ? (activeAudio.external ? "Loaded file" : streamAddon) : null],
    ],
    [activeAudio, streamAddon],
  );

  const subtitleRows = useMemo<Array<[string, string | null]>>(
    () => [
      [
        "Track",
        loadedSub
          ? (loadedSub.label ?? langLabel(loadedSub.lang))
          : activeSub
            ? [activeSub.lang ? langLabel(activeSub.lang) : activeSub.label, activeSub.details]
                .filter(Boolean)
                .join(" · ")
            : "Off",
      ],
      [
        "Source",
        loadedSub
          ? (loadedSub.addon ?? "Addon")
          : activeSub
            ? activeSub.external
              ? "Loaded file"
              : streamAddon
            : null,
      ],
    ],
    [activeSub, loadedSub, streamAddon],
  );

  // Must run before the loading return: skipping a hook reorders every hook after it.
  // Frozen with the pause, so the card cannot drift while it is read.
  const endsAt = useMemo(() => {
    const left = duration - shownPosition;
    if (!(left > 0)) return null;
    const speed = local?.speed && local.speed > 0 ? local.speed : 1;
    return ENDS_AT.format(new Date(Date.now() + (left / speed) * 1000));
  }, [duration, shownPosition, local?.speed]);

  if (!local) {
    // Clicked play: the screen opens at once and the source resolves behind it.
    if (starting) {
      return (
        <div className="pv pv--awake">
          <div className="pv-wait">
            {starting.background ? (
              <img className="pv-wait-bg" src={starting.background} alt="" draggable={false} />
            ) : null}
            {starting.logo ? (
              <img className="pv-pulse" src={starting.logo} alt="" draggable={false} />
            ) : (
              <h1 className="pv-wait-title">{starting.name}</h1>
            )}
            {starting.sub ? <p className="pv-wait-label">{starting.sub}</p> : null}
            <p className="pv-hint">Finding a source…</p>
            <button type="button" className="btn btn-ghost" onClick={cancelStart}>
              Back
            </button>
          </div>
        </div>
      );
    }
    return (
      <div className="pv pv--awake">
        <div className="pv-empty">
          <Icon name="play" size={26} />
          <h1>Nothing is playing</h1>
          <p>Pick a title and choose a source to start.</p>
          <button type="button" className="btn btn-primary" onClick={() => navigate({ name: "home" })}>
            Back home
          </button>
        </div>
      </div>
    );
  }

  const percent = progressPercent(shownPosition, duration);
  // mpv reports the cache relative to the playhead; the bar wants where it ends.
  const bufferedPercent = bufferPercent(position, local.buffered ?? 0, duration);
  const title = session?.name ?? local.title;
  const artLogo = details?.logo ?? rememberedLogo(session?.metaId) ?? null;
  const artBackground =
    details?.background ?? session?.background ?? session?.poster ?? null;
  // The next-card art wants a wide frame: the episode still first, then the
  // show's backdrop. A portrait poster would be cropped to a band, so the card
  // falls back to its plain panel instead.
  const nextArt =
    [nextEpisode?.thumbnail, details?.background, session?.background].find(
      (url): url is string => Boolean(url) && !badArt.includes(url as string),
    ) ?? null;
  const activeLang = activeSub
    ? langLabel(activeSub.lang, activeSub.label)
    : loadedSub
      ? langLabel(loadedSub.lang)
      : null;
  const currentLang = selectedLang === OFF ? null : selectedLang ?? activeLang ?? null;
  const currentVariants = subGroups.find((group) => group.lang === currentLang)?.variants ?? NO_VARIANTS;
  const offSelected =
    selectedLang === OFF || (selectedLang === null && !activeSub && !loadedSub);
  // Styling is a player-wide preference: it must not wait for a track to be
  // matched to a variant, or the panel vanishes on the first tick after a load.
  const styleOn = Boolean(activeSub || loadedSub);
  const volumeFill = silent ? 0 : Math.min(100, Math.max(0, (volLevel / MAX_VOLUME) * 100));

  const chapterIndex = chapters.reduce(
    (found, chapter, at) => (chapter.start <= shownPosition + 0.25 ? at : found),
    -1,
  );

  const sourceTitle = playingSource
    ? playingSource.name ?? playingSource.addon ?? "Source"
    : null;

  // The paused card: the still on screen, named.
  const poster = details?.poster ?? session?.poster ?? null;
  const episodeLine =
    session && session.season != null
      ? [episodeCode(session), session.episodeTitle].filter(Boolean).join(" · ")
      : null;

  const nowMeta = [
    playingSource?.addon,
    playingSource?.quality,
    duration > 0 ? formatTime(duration) : runtimeLabel(details?.runtime),
    endsAt ? `Ends ${endsAt}` : null,
  ]
    .filter(Boolean)
    .join(" · ");
  const overview = (index >= 0 ? queue[index]?.overview : null) ?? details?.description ?? null;

  const cycleLock = () => {
    setLocked((current) => !current);
    setChrome(true);
  };

  const torrent = magnetFor(playingSource);
  const copy = (text: string, what: string) => {
    navigator.clipboard
      .writeText(text)
      .then(() => notify(`${what} copied`))
      .catch(() => notify("Could not copy that", "error"));
  };

  return (
    <div
      ref={rootRef}
      className={`pv${chrome ? " pv--awake" : ""}${locked ? " pv--locked" : ""}${surface ? " pv--panel" : ""}`}
      onPointerMove={bump}
      onContextMenu={(event) => {
        // The locked screen ignores input, and mpv's own menu is not a thing here.
        if (locked) {
          event.preventDefault();
          return;
        }
        event.preventDefault();
        setCtxMenu({ x: event.clientX, y: event.clientY });
      }}
      onKeyDown={(event) => {
        // Any key wakes the chrome: hidden controls leave the tab order, so
        // a keyboard-only viewer needs a side-effect-free way to reach them.
        if (!locked) bump();
        // Keyboard path to the same menu: ContextMenu key or Shift+F10.
        if (locked) return;
        if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
        event.preventDefault();
        const box = (event.target as HTMLElement).getBoundingClientRect();
        setCtxMenu({ x: box.left + 16, y: box.top + 16 });
      }}
      onFocusCapture={() => {
        if (locked) return;
        actAt.current = Date.now();
        setChrome(true);
      }}
      onPointerDown={(event) => {
        // Holding the picture down past 400ms boosts to 2x until release.
        if (locked || surface || paused) return;
        const target = event.target as Element;
        if (target.closest("button, input, [role='slider'], a, .pv-upnext")) return;
        if (holdTimer.current !== null) return;
        holdTimer.current = window.setTimeout(() => {
          holdTimer.current = null;
          if (holdBoosted.current) return;
          holdBoosted.current = true;
          send("speed", 2);
          showHud("Speed", "2×");
        }, 400);
      }}
      onPointerUp={() => {
        if (holdTimer.current !== null) {
          window.clearTimeout(holdTimer.current);
          holdTimer.current = null;
        }
        if (holdBoosted.current) {
          holdBoosted.current = false;
          send("speed", speedRef.current);
        }
      }}
      onClick={(event) => {
        if (locked) return;
        const target = event.target as Element;
        // A control owns its own click; the rest of the frame is the video.
        if (target.closest("button, input, [role='slider'], a")) return;
        // The card is a surface of its own, not a hole onto the picture.
        if (target.closest(".pv-upnext")) return;
        if (surface) return;
        if (holdBoosted.current) return;
        // The click wakes the chrome directly: bump()'s throttle could swallow
        // it and leave a paused frame with nothing to resume from.
        actAt.current = Date.now();
        setChrome(true);
        // Defer the toggle 220ms so a double-click reads as fullscreen, not
        // pause->resume flicker. Single click always pauses/plays, whatever
        // the chrome state (Stremio/Nuvio pattern).
        if (clickTimer.current !== null) window.clearTimeout(clickTimer.current);
        clickTimer.current = window.setTimeout(() => {
          clickTimer.current = null;
          togglePause();
        }, 220);
      }}
      onDoubleClick={(event) => {
        if (locked) return;
        const target = event.target as Element;
        if (target.closest("button, input, [role='slider'], a, .pv-upnext")) return;
        if (clickTimer.current !== null) {
          window.clearTimeout(clickTimer.current);
          clickTimer.current = null;
        }
        void toggleFullscreen();
      }}
    >
      <div className="pv-shade" aria-hidden="true" />

      {/* The player owns the window's top edge while windowed. */}
      {!fullscreen ? <div className="pv-drag" data-tauri-drag-region aria-hidden="true" /> : null}

      {!locked ? (
        <header className="pv-top">
          <button
            type="button"
            className="win-btn pv-top-btn pv-top-back"
            onClick={() => void stop()}
            aria-label="Close player"
            title="Close player"
          >
            <Icon name="back" size={26} />
          </button>
          <div className="pv-top-text">
            <h2 className="pv-top-title" title={title}>
              {title}
            </h2>
            {session?.season != null ? (
              <p className="pv-top-sub">
                {episodeCode({ season: session.season, episode: session.episode })}
                {session.episodeTitle ? ` · ${session.episodeTitle}` : ""}
              </p>
            ) : null}
          </div>
          <div className="pv-top-right">
            <button
              type="button"
              className="win-btn pv-top-btn"
              onClick={() => void toggleFullscreen()}
              aria-label={fullscreen ? "Exit fullscreen" : "Fullscreen"}
              title={fullscreen ? "Exit fullscreen" : "Fullscreen"}
            >
              <Icon name={fullscreen ? "compress" : "expand"} size={24} />
            </button>
            <button
              type="button"
              className="win-btn pv-top-btn"
              onClick={cycleLock}
              aria-label="Lock controls"
              title="Lock controls"
            >
              <Icon name="lock" size={24} />
            </button>
            <WindowControls variant="player" />
          </div>
        </header>
      ) : null}

      {/* A panel or the lock owns the frame; the card waits for neither. */}
      {guideOn && !locked && !surface ? (
        <ParentalGuide
          warnings={guide}
          leaving={guideLeaving}
          onGone={() => setGuideSeen(true)}
        />
      ) : null}

      {failed && surface === null ? (
        <section className="pv-failed" role="alert" aria-live="assertive">
          <h2>This source didn’t play.</h2>
          <p className="pv-failed-body">{failed}</p>
          <div className="pv-failed-actions">
            {session && !cloudSession ? (
              <button type="button" className="pv-failed-primary" onClick={retrySource}>
                Choose another source
              </button>
            ) : (
              <button type="button" className="pv-failed-primary" onClick={() => void stop()}>
                {cloudSession ? "Back to Cloud" : "Back to home"}
              </button>
            )}
            <button
              type="button"
              className="pv-text-action pv-text-action--underline"
              onClick={() => void stop()}
            >
              Close player
            </button>
          </div>
        </section>
      ) : null}

      {loading ? (
        <div className="pv-wait">
          {artBackground ? (
            <img className="pv-wait-bg" src={artBackground} alt="" draggable={false} />
          ) : null}
          {artLogo ? (
            <img className="pv-pulse" src={artLogo} alt="" draggable={false} />
          ) : (
            <h1 className="pv-wait-title">{title}</h1>
          )}
        </div>
      ) : null}

      {buffering && !loading ? (
        <div className="pv-buffering" role="status" aria-live="polite">
          {artLogo ? (
            <img className="pv-pulse" src={artLogo} alt="" draggable={false} />
          ) : (
            <span className="pv-buffering-mark" aria-hidden="true">
              <LogoMark size={64} />
            </span>
          )}
          <span className="pv-buffering-label">Buffering</span>
          {stuck ? (
            <button
              type="button"
              className="pv-buffering-action"
              onClick={cloudSession ? () => void stop() : retrySource}
            >
              {cloudSession ? "Close player" : "Change source"}
            </button>
          ) : null}
        </div>
      ) : null}

      {locked && !failed ? (
        <div
          className="pv-locked-layer"
          onClick={() => {
            setLocked(false);
            setChrome(true);
          }}
        >
          <button
            type="button"
            className="pv-locked-btn"
            onClick={() => {
              setLocked(false);
              setChrome(true);
            }}
            aria-label="Unlock controls"
          >
            <Icon name="lock" size={30} />
          </button>
          <p className="pv-locked-hint">Tap to unlock</p>
          <div className="pv-locked-progress" aria-hidden="true">
            <span style={{ width: `${percent}%` }} />
          </div>
          <div className="pv-locked-times">
            <span>{formatTime(shownPosition)}</span>
            <span>{formatTime(duration)}</span>
          </div>
        </div>
      ) : null}

      {surface !== null && (!locked || failed) ? (
        <>
          {surface === "audio" ? (
            <Overlay label="Audio tracks" onClose={closeSurface}>
              {audioTracks.length === 0 ? (
                <p className="pv-overlay-empty">No audio tracks available.</p>
              ) : (
                <div className="pv-rail-list" role="group" aria-label="Audio tracks">
                  {audioTracks.map((track) => {
                    const on = local.activeAudio === track.id;
                    return (
                      <button
                        key={track.id}
                        type="button"
                        aria-pressed={on}
                        className={`pv-rail-row${on ? " is-on" : ""}`}
                        onClick={() => send("audio", track.id)}
                      >
                        <span className="pv-rail-row-text">
                          <span className="pv-rail-row-title">{track.label}</span>
                          <span className="pv-rail-row-meta">
                            {track.details ?? (track.external ? "Loaded file" : "Built in")}
                          </span>
                        </span>
                        {on ? <Icon name="check" size={20} /> : null}
                      </button>
                    );
                  })}
                </div>
              )}
            </Overlay>
          ) : null}

          {surface === "subs" ? (
            <SubtitlesPanel
              subs={subs}
              groups={subGroups}
              canFetch={!cloudSession}
              offSelected={offSelected}
              currentLang={currentLang}
              currentVariants={currentVariants}
              styleOn={styleOn}
              activeSub={local.activeSub ?? null}
              loadedSub={loadedSub}
              subStyle={subStyle}
              onLang={setSelectedLang}
              onChoose={chooseSub}
              onOff={turnSubsOff}
              onReload={reloadSubs}
              onLoadFile={loadSubtitleFile}
              onPatch={patchSubStyle}
              onNudge={nudgeDelay}
              onReset={resetSubStyle}
              onClose={closeSurface}
            />
          ) : null}

          {surface === "info" ? (
            <Overlay label="Stream info" onClose={closeSurface}>
              <div className="pv-info">
                <header className="pv-info-head">
                  <p className="pv-info-lead">
                    {playingSource?.addon ?? "Source"}
                    {sourceTitle ? <span>{sourceTitle}</span> : null}
                  </p>
                  {playingSource?.description ? (
                    <p className="pv-info-note">
                      {playingSource.description.replace(/\n/g, " · ")}
                    </p>
                  ) : null}
                </header>
                <InfoGroup title="Video" rows={videoRows} />
                <InfoGroup title="Audio" rows={audioRows} />
                <InfoGroup title="Subtitles" rows={subtitleRows} />
                <InfoGroup title="Release" rows={sourceRows} />
              </div>
            </Overlay>
          ) : null}

          {surface === "chapters" ? (
            <SidePanel
              label="Chapters"
              title={`Chapters (${chapters.length})`}
              onClose={closeSurface}
            >
              <div className="pv-side-list">
                {chapters.map((chapter, at) => {
                  const on = at === chapterIndex;
                  return (
                    <button
                      key={`${chapter.start}-${at}`}
                      type="button"
                      className={`pv-chapter-row${on ? " is-on" : ""}`}
                      onClick={() => seekTo(chapter.start)}
                    >
                      <span className="pv-chapter-mark">
                        {on ? <Icon name="play" size={16} /> : at + 1}
                      </span>
                      <span className="pv-chapter-text">
                        <span className="pv-chapter-name">
                          {chapter.title?.trim() || `Chapter ${at + 1}`}
                        </span>
                        {on ? (
                          <span className="pv-chapter-progress" aria-hidden="true">
                            <span
                              style={{
                                width: `${
                                  duration > chapter.start
                                    ? Math.min(
                                        100,
                                        ((shownPosition - chapter.start) /
                                          (duration - chapter.start)) *
                                          100,
                                      )
                                    : 0
                                }%`,
                              }}
                            />
                          </span>
                        ) : null}
                      </span>
                      <span className="pv-chapter-time">{formatTime(chapter.start)}</span>
                    </button>
                  );
                })}
              </div>
            </SidePanel>
          ) : null}

          {surface === "sources" ? (
            <SourcesPanel
              heading={
                session?.season != null
                  ? `${episodeCode({ season: session.season, episode: session.episode })}${
                      session.episodeTitle ? ` · ${session.episodeTitle}` : ""
                    }`
                  : title
              }
              sources={sources}
              visibleSources={visibleSources}
              addonNames={addonNames}
              addonLogos={addonLogos}
              sourceBusy={sourceBusy}
              sourceFilter={sourceFilter}
              playingSource={playingSource}
              onFilter={setSourceFilter}
              onRefresh={refreshSources}
              onPick={switchSource}
              onClose={closeSurface}
            />
          ) : null}

          {surface === "episodes" ? (
            <EpisodesPanel
              queue={queue}
              season={season}
              currentSeason={session?.season ?? null}
              currentEpisode={session?.episode ?? null}
              metaId={session?.metaId ?? ""}
              progress={progressByKey}
              watchedKeys={watchedKeys}
              busy={busy}
              onSeason={setSeason}
              onPick={pickEpisode}
              onClose={closeSurface}
            />
          ) : null}

          {surface === "keys" ? (
            <Overlay label="Keyboard shortcuts" onClose={closeSurface}>
              <div className="pv-keys">
                {shortcutRows.map(([keys, what]) => (
                  <p key={keys}>
                    <kbd>{keys}</kbd>
                    <span>{what}</span>
                  </p>
                ))}
              </div>
            </Overlay>
          ) : null}

          {surface === "more" ? (
            <Overlay label="Playback options" onClose={closeSurface}>
              <div className="pv-rail-list pv-rail-list--menu">
                {details?.type === "series" ? (
                  <button type="button" className="pv-rail-row" onClick={openEpisodes}>
                    <span className="pv-rail-row-text">
                      <span className="pv-rail-row-title">Episodes</span>
                    </span>
                  </button>
                ) : null}
                {chapters.length > 0 ? (
                  <button
                    type="button"
                    className="pv-rail-row"
                    onClick={() => setSurface("chapters")}
                  >
                    <span className="pv-rail-row-text">
                      <span className="pv-rail-row-title">Chapters</span>
                    </span>
                  </button>
                ) : null}
                {!cloudSession ? (
                  <button
                    type="button"
                    className="pv-rail-row"
                    onClick={() => {
                      setSurface("sources");
                      void loadSources();
                    }}
                  >
                    <span className="pv-rail-row-text">
                      <span className="pv-rail-row-title">Sources</span>
                    </span>
                  </button>
                ) : null}
                <button type="button" className="pv-rail-row" onClick={cycleSpeed}>
                  <span className="pv-rail-row-text">
                    <span className="pv-rail-row-title">Speed</span>
                  </span>
                  <span className="pv-rail-row-meta">{local.speed}×</span>
                </button>
                <button type="button" className="pv-rail-row" onClick={cycleVideoMode}>
                  <span className="pv-rail-row-text">
                    <span className="pv-rail-row-title">Picture</span>
                  </span>
                  <span className="pv-rail-row-meta">{mode.label}</span>
                </button>
                <button
                  type="button"
                  className="pv-rail-row"
                  onClick={() => setSurface("keys")}
                >
                  <span className="pv-rail-row-text">
                    <span className="pv-rail-row-title">Keyboard shortcuts</span>
                  </span>
                </button>
                <button
                  type="button"
                  className="pv-rail-row"
                  onClick={() => void loadSubtitleFile()}
                >
                  <span className="pv-rail-row-text">
                    <span className="pv-rail-row-title">Load subtitle file</span>
                  </span>
                </button>
              </div>
            </Overlay>
          ) : null}
        </>
      ) : null}

      {showNext && nextEpisode ? (
        <section
          className={`pv-upnext${nextArt ? "" : " pv-upnext--plain"}`}
          aria-label="Next episode"
        >
          {nextArt ? (
            <img
              className="pv-upnext-art"
              src={nextArt}
              alt=""
              loading="lazy"
              decoding="async"
              onError={() => setBadArt((bad) => [...bad, nextArt])}
            />
          ) : null}
          <span className="pv-upnext-scrim" aria-hidden="true" />
          <button
            type="button"
            className="pv-upnext-close"
            aria-label="Dismiss"
            onClick={dismissNext}
          >
            <Icon name="x" size={15} />
          </button>
          <div className="pv-upnext-copy">
            <p className="pv-upnext-label">Up next</p>
            <p className="pv-upnext-name">{nextEpisode.title || "Next episode"}</p>
            <p className="pv-upnext-meta">{episodeCode(nextEpisode)}</p>
          </div>
          <button
            type="button"
            className="pv-upnext-go"
            disabled={busy}
            onClick={() => void playVideo(nextEpisode)}
          >
            {busy ? "Loading" : "Watch now"}
            <Icon name="arrowUpRight" size={14} />
          </button>
        </section>
      ) : null}

      <div className="pv-corner">
        {/* A paused frame is a still, so it says what the still is, and resumes
            on the click that would have unpaused it anyway. It outlives the
            chrome: when the controls leave, the frame still names itself. */}
        {paused && !failed && !locked && !surface && !showNext && !local.ended ? (
          <button
            type="button"
            className="pv-now"
            onClick={() => togglePause()}
            aria-label={`Resume ${title}`}
          >
            {poster ? (
              <img className="pv-now-art" src={poster} alt="" loading="lazy" decoding="async" />
            ) : null}
            <span className="pv-now-body">
              {episodeLine ? <span className="pv-now-ep">{episodeLine}</span> : null}
              <span className="pv-now-title">{title}</span>
              {nowMeta ? <span className="pv-now-meta">{nowMeta}</span> : null}
              {overview ? <span className="pv-now-note">{overview}</span> : null}
            </span>
          </button>
        ) : null}

        {skipSegment && !failed && !locked && !outroCovered ? (
          <button
            type="button"
            className="pv-skip"
            onClick={() => seekTo(skipSegment.at)}
          >
            {skipSegment.label}
          </button>
        ) : null}
      </div>

      {local.ended && !nextEpisode && !failed && !dropped ? (
        <section className="pv-upnext pv-upnext--end">
          <div className="pv-upnext-info">
            <div className="pv-upnext-copy">
              <p className="pv-upnext-label">End</p>
              <p className="pv-upnext-name">Nothing queued after this one.</p>
            </div>
            <div className="pv-upnext-actions">
              <button type="button" className="pv-upnext-btn" onClick={() => void stop()}>
                Close
              </button>
            </div>
          </div>
        </section>
      ) : null}

      {!locked && !failed ? (
        <footer
          className="pv-timeline"
          onPointerEnter={() => {
            overTrack.current = true;
          }}
          onPointerLeave={() => {
            overTrack.current = false;
          }}
        >
          <div className="pv-seek">
            <span className="pv-seek-time">{formatTime(shownPosition)}</span>

            <SeekTrack
              duration={duration}
              shownPosition={shownPosition}
              percent={percent}
              bufferedPercent={bufferedPercent}
              step={step}
              resetKey={`${session?.key}:${sourceGen}`}
              dragging={dragging}
              frameCache={frameCache}
              frameBucket={frameBucket}
              onSeek={seekTo}
              onSeekRel={seekRel}
              onScrub={holdScrub}
              onBump={bump}
            />

            <span className="pv-seek-time pv-seek-time--end">
              −{formatTime(remaining)} / {formatTime(duration)}
            </span>
          </div>

          <div className="pv-controls">
            <div className="pv-pill">
              <button
                type="button"
                className="pv-cbtn"
                aria-label={paused ? "Play" : "Pause"}
                title={paused ? "Play" : "Pause"}
                onClick={togglePause}
              >
                <Icon name={paused ? "play" : "pause"} size={26} />
              </button>
              <button
                type="button"
                className="pv-cbtn"
                aria-label={silent ? "Unmute" : "Mute"}
                title={silent ? "Muted" : `Volume ${volLevel}%`}
                onClick={toggleMute}
              >
                <Icon name={silent ? "mute" : "volume"} size={24} />
              </button>
              <input
                type="range"
                className="pv-vslider"
                min={0}
                max={MAX_VOLUME}
                value={silent ? 0 : volLevel}
                aria-label="Volume"
                style={{ "--fill": `${volumeFill}%` } as CSSProperties}
                onChange={(event) => dragVolume(Number(event.target.value))}
              />
              {nextEpisode ? (
                <button
                  type="button"
                  className="pv-cbtn"
                  aria-label="Next episode"
                  title={`Next episode${nextEpisode.title ? ` · ${nextEpisode.title}` : ""}`}
                  disabled={busy}
                  onClick={() => void playVideo(nextEpisode)}
                >
                  <Icon name="next" size={24} />
                </button>
              ) : null}
            </div>

            <div className="pv-spacer" />

            <div className="pv-pill">
              <button
                type="button"
                className={`pv-cbtn${surface === "subs" ? " is-on" : ""}`}
                aria-label="Subtitles"
                title="Subtitles"
                aria-expanded={surface === "subs" ? true : undefined}
                onClick={openSubs}
              >
                <Icon name="subtitle" size={24} />
              </button>
              <button
                type="button"
                className={`pv-cbtn${surface === "audio" ? " is-on" : ""}`}
                aria-label="Audio track"
                title="Audio track"
                aria-expanded={surface === "audio" ? true : undefined}
                onClick={() => toggleSurface("audio")}
              >
                <Icon name="languages" size={24} />
              </button>
              <button
                type="button"
                className="pv-cbtn"
                aria-label={`Speed ${local.speed}×`}
                title={`Speed ${local.speed}×`}
                onClick={cycleSpeed}
              >
                <Icon name="speed" size={24} />
              </button>
              <button
                type="button"
                className={`pv-cbtn${surface === "info" ? " is-on" : ""}`}
                aria-label="Stream info"
                title="Stream info"
                aria-expanded={surface === "info" ? true : undefined}
                onClick={() => toggleSurface("info")}
              >
                <Icon name="info" size={24} />
              </button>
              <button
                type="button"
                className={`pv-cbtn${surface === "more" ? " is-on" : ""}`}
                aria-label="More actions"
                title="More actions"
                aria-expanded={surface === "more" ? true : undefined}
                onClick={() => toggleSurface("more")}
              >
                <Icon name="more" size={24} />
              </button>
            </div>
          </div>
        </footer>
      ) : null}

      {hud ? (
        <div className={`pv-indicator${hud.out ? " is-out" : ""}`} role="status" aria-live="polite">
          {hud.label} {hud.value}
        </div>
      ) : null}

      {volOsd && !locked ? (
        <div className="pv-volosd" aria-hidden="true">
          <Icon name={silent ? "mute" : "volume"} size={72} />
          <span className="pv-volosd-bar">
            <span style={{ width: `${volumeFill}%` }} />
          </span>
        </div>
      ) : null}

      {ctxMenu ? (
        <ContextMenu
          x={ctxMenu.x}
          y={ctxMenu.y}
          title={title}
          onClose={() => setCtxMenu(null)}
          actions={[
            { label: "Copy content name", onSelect: () => copy(title, "Name") },
            ...(playingUrl && !cloudSession
              ? [
                  {
                    label: "Copy direct link",
                    onSelect: () => copy(playingUrl, "Direct link"),
                  },
                ]
              : []),
            ...(torrent
              ? [
                  {
                    label: "Copy torrent address",
                    onSelect: () => copy(torrent, "Torrent address"),
                  },
                ]
              : []),
            ...(duration
              ? [
                  {
                    label: `Copy timestamp (${formatTime(shownPosition)})`,
                    onSelect: () => copy(formatTime(shownPosition), "Timestamp"),
                  },
                ]
              : []),
          ]}
        />
      ) : null}
    </div>
  );
}
