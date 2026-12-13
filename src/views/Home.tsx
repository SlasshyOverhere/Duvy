import { useCallback, useEffect, useMemo, useState, type CSSProperties } from "react";
import { api } from "../lib/bridge";
import { cachedFeed, feedAge, loadFeed } from "../lib/feed";
import { useApp } from "../lib/store";
import type { HomeFeed, MetaPreview, ProgressItem } from "../lib/types";
import { Hero, ContinueCard, PosterCard, Row } from "../components/media";
import { Button, EmptyState, Icon, Spinner } from "../components/ui";
import { progressPercent, seasonLabel, cssImage, errorMessage } from "../lib/format";

const FEED_TTL = 60_000;
// The signature of the addon set the cached feed was built from.
let feedSig = "";

type SeriesInfo = { entry: ProgressItem | null; airAt: number | null };

/** Next episode after the current one, and its air time when it is still to
 *  come. The sig is the title's newest mark, so a fresh mark re-resolves it. */
const seriesCache = new Map<
  string,
  { sig: string; gen: number; metaId: string } & SeriesInfo
>();
const NEXT_UP_CACHE_MAX = 120;
const NEXT_UP_BATCH = 6;
// One generation per effect run, so a slower older run cannot overwrite the
// answer a fresher one already cached.
let nextUpGen = 0;
const nextUpInFlight = new Map<string, Promise<void>>();

/** The cache is a session memo, not a history: the oldest titles drop first. */
function pruneNextUp(): void {
  for (const key of seriesCache.keys()) {
    if (seriesCache.size <= NEXT_UP_CACHE_MAX) break;
    seriesCache.delete(key);
  }
}

/** A null entry means the lookup finished and the show has no next episode. */
function cachedSeriesInfo(
  sigOf: (metaId: string) => string,
): Map<string, SeriesInfo> {
  const map = new Map<string, SeriesInfo>();
  for (const [key, { sig, metaId, entry, airAt }] of seriesCache) {
    if (sig === sigOf(metaId)) map.set(key, { entry, airAt });
  }
  return map;
}

/** An episode's release time, or null when it has none or a junk one. */
function releaseAt(video: { released?: string | null }): number | null {
  const at = video.released ? Date.parse(video.released) : NaN;
  return Number.isFinite(at) ? at : null;
}

// Six of the row's top twenty, drawn per feed, so a launch does not open on the
// same poster three days running. The row itself still starts at number one.
function pickFeatured(items: MetaPreview[]): MetaPreview[] {
  const pool = items.slice(0, 20);
  for (let i = pool.length - 1; i > 0; i -= 1) {
    const j = Math.floor(Math.random() * (i + 1));
    [pool[i], pool[j]] = [pool[j], pool[i]];
  }
  return pool.slice(0, 6);
}

// Screen-reader only: the page keeps a level-one heading even without a hero.
const srOnly: CSSProperties = {
  position: "absolute",
  width: 1,
  height: 1,
  margin: -1,
  padding: 0,
  border: 0,
  overflow: "hidden",
  clip: "rect(0 0 0 0)",
  whiteSpace: "nowrap",
};

// First paint: the shape of the screen, so the wait reads as loading, not empty.
function HomeSkeleton() {
  return (
    <div className="home-skeleton" aria-hidden="true">
      <div className="sk-hero">
        <span className="sk-line sk-badge" />
        <span className="sk-line sk-title" />
        <span className="sk-line sk-title is-short" />
        <span className="sk-line sk-text" />
        <span className="sk-line sk-text is-short" />
        <span className="sk-actions">
          <span className="sk-line sk-button" />
          <span className="sk-line sk-square" />
        </span>
      </div>
      <div className="sk-row">
        <span className="sk-line sk-head" />
        <div className="sk-posters">
          {Array.from({ length: 6 }).map((_, index) => (
            <span key={index} className="sk-poster" />
          ))}
        </div>
      </div>
    </div>
  );
}

// Stremio-style: the last feed paints immediately, the network only refreshes it.
export function HomeView() {
  const {
    addons,
    navigate,
    playItem,
    resumeEntry,
    toggleLibrary,
    inLibrary,
    progress,
    watched,
    watchedKeys,
  } = useApp();
  const addonSignature = addons.map((addon) => `${addon.url}:${addon.enabled}`).join("|");
  // A feed this session already fetched is reused instead of refetched.
  const age = feedAge();
  const fresh = feedSig === addonSignature && age !== null && age <= FEED_TTL;
  const [feed, setFeed] = useState<HomeFeed | null>(cachedFeed);
  const [loading, setLoading] = useState(!fresh);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [slide, setSlide] = useState(0);

  // Newest mark per title: marking an episode has to re-resolve its next up.
  const markSig = useMemo(() => {
    const map = new Map<string, string>();
    for (const mark of watched) map.set(mark.metaId, `${mark.key}:${mark.watchedAt}`);
    return map;
  }, [watched]);
  const sigOf = useCallback((metaId: string) => markSig.get(metaId) ?? "", [markSig]);
  const [seriesInfo, setSeriesInfo] = useState<Map<string, SeriesInfo>>(() =>
    cachedSeriesInfo(sigOf),
  );

  useEffect(() => {
    if (attempt === 0 && fresh) {
      setLoading(false);
      return;
    }
    let alive = true;
    setLoading(true);
    setError(null);
    loadFeed(() => api.home())
      .then((result) => {
        if (!alive) return;
        feedSig = addonSignature;
        setFeed(result);
      })
      .catch((e: unknown) => {
        if (alive) setError(errorMessage(e));
      })
      .finally(() => {
        if (alive) setLoading(false);
      });
    return () => {
      alive = false;
    };
  }, [addonSignature, attempt]);

  const featured = useMemo(() => {
    const top = feed?.rows?.[0]?.items;
    return pickFeatured(Array.isArray(top) ? top : []);
  }, [feed]);
  const hero = featured[slide] ?? featured[0] ?? null;
  const nextBackdrop = featured[(slide + 1) % featured.length]?.background;

  // A cached feed can predate this build; rows are the only field the screen needs.
  const feedRows = useMemo(
    () => (feed?.rows ?? []).filter((row) => (row.items?.length ?? 0) > 0),
    [feed],
  );

  // Warm the next backdrop so the rotation never flashes the placeholder.
  useEffect(() => {
    if (!nextBackdrop) return;
    const img = new Image();
    img.src = nextBackdrop;
  }, [nextBackdrop]);

  useEffect(() => {
    if (slide >= featured.length) setSlide(0);
  }, [featured.length, slide]);

  // The newest row per title decides what the card shows. A finished episode
  // is kept until its next one is resolved, so the show never drops off the row.
  const latestRows = useMemo(() => {
    const seen = new Set<string>();
    const rows: ProgressItem[] = [];
    for (const row of progress) {
      if (seen.has(row.metaId)) continue;
      seen.add(row.metaId);
      if (row.duration <= 0 || row.position <= 5) continue;
      rows.push(row);
    }
    return rows;
  }, [progress]);

  // Continue watching off live store state, so a mark or a clear lands without
  // reloading the whole feed.
  const metaById = useMemo(() => {
    const map = new Map<string, MetaPreview>();
    for (const row of feedRows) {
      for (const item of row.items) map.set(item.id, item);
    }
    return map;
  }, [feedRows]);

  const continuing = useMemo(() => {
    const rows: { entry: ProgressItem; next: boolean; airAt: number | null }[] = [];
    for (const row of latestRows) {
      const info = seriesInfo.get(row.key);
      const finished =
        watchedKeys.has(row.key) || progressPercent(row.position, row.duration) >= 90;
      if (!finished) {
        rows.push({ entry: row, next: false, airAt: info?.airAt ?? null });
        continue;
      }
      // A finished movie belongs in Watched, not here.
      if (row.type !== "series") continue;
      // Unresolved keeps the finished episode so the show never flickers off
      // the row; resolved to nothing means the show is over, so it goes.
      if (info === undefined) {
        rows.push({ entry: row, next: false, airAt: null });
      } else if (info.entry) {
        rows.push({ entry: info.entry, next: true, airAt: info.airAt });
      }
    }
    return rows.slice(0, 30);
  }, [latestRows, watchedKeys, seriesInfo]);

  // A finished episode needs the next one from the catalog; it is not in the
  // progress row. Cache per episode so a refresh never refetches a known title,
  // keyed by the title's marks so a new mark re-resolves the card.
  useEffect(() => {
    pruneNextUp();
    const pending: ProgressItem[] = [];
    const waits: Promise<void>[] = [];
    for (const row of latestRows) {
      if (row.type !== "series") continue;
      const sig = sigOf(row.metaId);
      if (seriesCache.get(row.key)?.sig === sig) continue;
      // A lookup already running for this exact mark must not be duplicated
      // on every progress tick; this mount waits on it instead of losing it.
      const existing = nextUpInFlight.get(`${row.key}|${sig}`);
      if (existing) waits.push(existing);
      else pending.push(row);
    }
    const gen = pending.length > 0 ? ++nextUpGen : nextUpGen;
    const resolve = (row: ProgressItem): Promise<void> => {
      const sig = sigOf(row.metaId);
      const flight = `${row.key}|${sig}`;
      const existing = nextUpInFlight.get(flight);
      if (existing) return existing;
      const promise = (async () => {
        try {
        const details = await api.details(row.metaId, row.type);
        const queue = [...details.videos].sort(
          (a, b) =>
            (a.season ?? 0) - (b.season ?? 0) ||
            (a.episode ?? a.number ?? 0) - (b.episode ?? b.number ?? 0),
        );
        const at = queue.findIndex(
          (video) =>
            video.season === row.season &&
            (video.episode ?? video.number) === row.episode,
        );
        // An episode already marked watched is behind the viewer, not next up.
        const after = at < 0 ? [] : queue.slice(at + 1);
        const video = after.find((candidate) => {
          const season = candidate.season;
          const episode = candidate.episode ?? candidate.number;
          return (
            season != null &&
            episode != null &&
            !watchedKeys.has(`${row.metaId}:${season}:${episode}`)
          );
        });
        const season = video?.season ?? null;
        const episode = video ? (video.episode ?? video.number ?? null) : null;
        // Only a show the viewer has caught up on can be waiting on an air date.
        const now = Date.now();
        const behind = after.some((candidate) => {
          const at = releaseAt(candidate);
          return at !== null && at <= now;
        });
        const upcoming = behind
          ? null
          : (after.find((candidate) => {
              const at = releaseAt(candidate);
              return at !== null && at > now;
            }) ?? null);
        // A run that started before a newer one has the older answer.
        if (gen < (seriesCache.get(row.key)?.gen ?? -1)) return;
        seriesCache.set(row.key, {
          sig,
          gen,
          metaId: row.metaId,
          airAt: upcoming ? releaseAt(upcoming) : null,
          entry:
            video && season != null && episode != null
              ? {
                  key: `${row.metaId}:${season}:${episode}`,
                  metaId: row.metaId,
                  type: row.type,
                  name: row.name,
                  poster: row.poster,
                  background: video.thumbnail ?? row.background ?? row.poster,
                  season,
                  episode,
                  episodeTitle: video.title ?? null,
                  position: 0,
                  duration: 0,
                  updatedAt: row.updatedAt,
                }
              : null,
        });
        } catch {
          // Leave it uncached so a later run retries; the finished episode
          // stays on the row in the meantime.
        } finally {
          nextUpInFlight.delete(flight);
        }
      })();
      nextUpInFlight.set(flight, promise);
      return promise;
    };
    let alive = true;
    void (async () => {
      // Bounded: a long history must not fire one details call per title.
      for (let i = 0; i < pending.length; i += NEXT_UP_BATCH) {
        await Promise.allSettled(pending.slice(i, i + NEXT_UP_BATCH).map(resolve));
        if (!alive || gen !== nextUpGen) return;
        setSeriesInfo(cachedSeriesInfo(sigOf));
      }
      await Promise.allSettled(waits);
      if (!alive || gen !== nextUpGen) return;
      setSeriesInfo(cachedSeriesInfo(sigOf));
    })();
    return () => {
      alive = false;
    };
  }, [latestRows, watchedKeys, sigOf]);

  // One map for the card progress bars, so a row of cards costs no scans.
  const resumeProgress = useMemo(() => {
    const seen = new Set<string>();
    const map = new Map<string, ProgressItem>();
    for (const entry of progress) {
      // Same rule as the row above: the newest row decides the title.
      if (seen.has(entry.metaId)) continue;
      seen.add(entry.metaId);
      if (!watchedKeys.has(entry.key)) map.set(entry.metaId, entry);
    }
    return map;
  }, [progress, watchedKeys]);

  const nextSlide = useCallback(
    () => setSlide((current) => (current + 1) % featured.length),
    [featured.length],
  );

  // The hero rotates on its own, so the card grid must not rebuild with it:
  // stable elements let React skip the whole poster subtree.
  const catalogRows = useMemo(
    () =>
      feedRows.map((row) => (
        <Row key={row.id} title={row.title}>
          {row.items.map((item) => (
            <PosterCard
              key={`${row.id}-${item.id}-${item.type}`}
              item={item}
              caption
              entry={resumeProgress.get(item.id)}
              onOpen={() =>
                navigate({ name: "details", id: item.id, type: item.type, preview: item })
              }
              onPlay={() => void playItem(item)}
            />
          ))}
        </Row>
      )),
    [feedRows, resumeProgress, navigate, playItem],
  );

  // Same reason as the catalog rows: hero rotation must not rebuild the cards.
  const continueRow = useMemo(
    () =>
      continuing.length === 0 ? null : (
        <Row title="Continue watching">
          {continuing.map(({ entry, next, airAt }) => (
            <ContinueCard
              key={entry.key}
              entry={entry}
              next={next}
              airAt={airAt}
              name={entry.name}
              poster={entry.poster}
              background={entry.background}
              meta={metaById.get(entry.metaId)}
              subtitle={
                entry.type === "series"
                  ? `${seasonLabel(entry.season, entry.episode)}${
                      entry.episodeTitle ? ` · ${entry.episodeTitle}` : ""
                    }`
                  : "Movie"
              }
              position={entry.position}
              duration={entry.duration}
              onDetails={() => navigate({ name: "details", id: entry.metaId, type: entry.type })}
              onPlay={() => void resumeEntry(entry)}
            />
          ))}
        </Row>
      ),
    [continuing, resumeEntry, metaById, navigate],
  );

  const ambient = cssImage(hero?.background);
  return (
    <div className="home">
      {ambient ? (
        <div className="ambient" aria-hidden="true" style={{ backgroundImage: ambient }} />
      ) : null}

      {loading && !feed ? <HomeSkeleton /> : null}

      {hero ? (
        <Hero
          item={hero}
          onOpen={() => navigate({ name: "details", id: hero.id, type: hero.type, preview: hero })}
          onPlay={() => void playItem(hero)}
          onLibrary={() => void toggleLibrary(hero)}
          inLibrary={inLibrary(hero.id)}
          index={slide}
          count={featured.length}
          onSelect={featured.length > 1 ? setSlide : undefined}
          onNext={featured.length > 1 ? nextSlide : undefined}
        />
      ) : null}

      <div className="home-body">

        {hero ? null : <h1 style={srOnly}>Home</h1>}

        {!loading && feed && feedRows.length === 0 ? (
          <EmptyState
            icon="puzzle"
            title="No catalog answered"
            body="Cinemeta is built in, so this is usually a connection problem. Try again, add a catalog addon, or connect TMDB for curated rows."
            action={
              <div className="empty-actions">
                <Button
                  variant="primary"
                  icon="puzzle"
                  onClick={() => navigate({ name: "settings", section: "addons" })}
                >
                  Add an addon
                </Button>
                <Button icon="key" variant="text" onClick={() => navigate({ name: "settings", section: "integrations" })}>
                  Connect TMDB
                </Button>
              </div>
            }
          />
        ) : null}

        {continueRow}

        {error && !feed ? (
          <EmptyState
            icon="info"
            title="Could not refresh your home feed"
            body={error}
            action={
              <Button onClick={() => setAttempt((count) => count + 1)}>Try again</Button>
            }
          />
        ) : null}

        {error && feed ? (
          <div className="notice">
            <Icon name="info" size={16} />
            <span>Could not refresh your home feed: {error}</span>
          </div>
        ) : null}

        {feed?.addonErrors?.length ? (
          <div className="notice">
            <Icon name="info" size={16} />
            <span>{(feed.addonErrors ?? []).join(" · ")}</span>
          </div>
        ) : null}

        {catalogRows}

        {loading && feed ? (
          <div className="page-loading page-loading-inline">
            <Spinner label="Refreshing catalogs" />
          </div>
        ) : null}
      </div>
    </div>
  );
}
