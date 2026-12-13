import { useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, isTauri } from "../lib/bridge";
import { cachedRecos, saveRecos } from "../lib/feed";
import { useApp } from "../lib/store";
import type { HomeRow, MetaPreview } from "../lib/types";
import { PosterCard, Row } from "../components/media";
import { Button, EmptyState, Icon, Loading } from "../components/ui";

const RECENT_KEY = "search.recent";
const RECENT_MAX = 8;
// A wide search can answer with thousands of rows; the grid only needs a slice.
const RESULT_MAX = 300;
const chipText: CSSProperties = { border: 0, background: "none", padding: 0, color: "inherit" };
const chipRemove: CSSProperties = {
  ...chipText,
  display: "grid",
  placeItems: "center",
  width: 24,
  height: 24,
  margin: "-3px -7px -3px 0",
  color: "var(--faint)",
};

function readRecent(): string[] {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
    if (!Array.isArray(parsed)) return [];
    // A stored list can carry repeats from an older build; a chip is one entry.
    const unique = new Map<string, string>();
    for (const item of parsed) {
      if (typeof item !== "string") continue;
      const entry = item.trim();
      if (entry && !unique.has(entry.toLowerCase())) unique.set(entry.toLowerCase(), entry);
    }
    return [...unique.values()].slice(0, RECENT_MAX);
  } catch {
    return [];
  }
}

function storeRecent(items: string[]) {
  try {
    localStorage.setItem(RECENT_KEY, JSON.stringify(items));
  } catch {
    // Storage can be blocked; recents then last for the session only.
  }
}

function withRecent(list: string[], raw: string): string[] {
  const entry = raw.trim();
  if (!entry) return list;
  const rest = list.filter((item) => item.toLowerCase() !== entry.toLowerCase());
  return [entry, ...rest].slice(0, RECENT_MAX);
}

/// Addon rows arrive after the first paint; keep the first copy of each title.
function mergeResults(base: MetaPreview[], extra: MetaPreview[]): MetaPreview[] {
  const seen = new Set(base.map((item) => `${item.id}-${item.type}`));
  const merged = [...base];
  for (const item of extra) {
    if (!item.name?.trim()) continue;
    const key = `${item.id}-${item.type}`;
    if (seen.has(key)) continue;
    seen.add(key);
    merged.push(item);
  }
  return merged.slice(0, RESULT_MAX);
}

// Screen-reader only: announces results without adding a visual row.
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

export function SearchView({ query }: { query?: string }) {
  const { navigate, playItem } = useApp();
  const [results, setResults] = useState<MetaPreview[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [value, setValue] = useState(query ?? "");
  // Typing searches on its own; the route only changes on submit.
  const [activeQuery, setActiveQuery] = useState(query ?? "");
  const [waiting, setWaiting] = useState(false);
  // An IME composition is mid-word; searching it would fire on partial input.
  const [ime, setIme] = useState(false);
  const activeRef = useRef(activeQuery);
  activeRef.current = activeQuery;
  const [recos, setRecos] = useState<HomeRow[]>(cachedRecos);
  const [recoState, setRecoState] = useState<"loading" | "ready" | "error">("loading");
  const [recoAttempt, setRecoAttempt] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  // Each search run gets an id, so a chunk from an older run cannot answer it.
  const runId = useRef(0);
  const [recent, setRecent] = useState<string[]>(readRecent);

  const remember = (raw: string) => {
    const next = raw.trim();
    if (!next) return;
    const list = withRecent(recent, next);
    setRecent(list);
    storeRecent(list);
    setValue(next);
    // Submitting the query already on screen reruns it instead of doing nothing.
    if (next === activeQuery) setAttempt((count) => count + 1);
    else setActiveQuery(next);
    navigate({ name: "search", query: next });
  };

  const forget = (entry: string) => {
    const list = recent.filter((item) => item !== entry);
    setRecent(list);
    storeRecent(list);
  };

  useEffect(() => {
    setValue(query ?? "");
    setActiveQuery(query ?? "");
  }, [query]);

  // Stremio searches as you type; the debounce keeps it to one request.
  useEffect(() => {
    if (ime) return;
    const next = value.trim();
    if (next === activeQuery) return;
    const timer = window.setTimeout(() => setActiveQuery(next), 250);
    return () => window.clearTimeout(timer);
  }, [value, activeQuery, ime]);

  // No mount autofocus: arriving from the top search box keeps focus there,
  // so typing continues in the box the user clicked.
  useEffect(() => {
    if (!activeQuery) {
      setResults([]);
      setError(null);
      setLoading(false);
      setWaiting(false);
      return;
    }
    let alive = true;
    runId.current += 1;
    const thisRun = runId.current;
    // Results always belong to the query being asked; never merge across.
    setResults([]);
    setLoading(true);
    setError(null);
    setWaiting(true);
    // The addon stream normally ends the wait with its done event; if that
    // event is ever missed, this closes the wait instead of spinning forever.
    const waitTimer = window.setTimeout(() => {
      if (alive) setWaiting(false);
    }, 8000);
    api
      .search(activeQuery, thisRun)
      .then((items) => {
        // Addon chunks can land first; append instead of replacing them.
        if (alive) setResults((prev) => mergeResults(items, prev));
      })
      .catch((e: unknown) => {
        if (!alive) return;
        setError(e instanceof Error ? e.message : String(e));
        setWaiting(false);
      })
      .finally(() => {
        if (!alive) return;
        setLoading(false);
        // The addon fan-out only streams in the desktop shell; in the browser
        // nothing else is coming, so close the wait here.
        if (!isTauri()) setWaiting(false);
      });
    return () => {
      alive = false;
      window.clearTimeout(waitTimer);
    };
  }, [activeQuery, attempt]);

  // Addon catalogs finish later and land here.
  useEffect(() => {
    if (!isTauri()) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<{ query: string; id?: number; items?: MetaPreview[]; done?: boolean }>(
      "search:addons",
      (event) => {
        const payload = event.payload;
        // A run id, when the emitter sends one, beats matching the query text.
        if (typeof payload.id === "number" && payload.id !== runId.current) return;
        if (payload.query !== activeRef.current) return;
        const items = Array.isArray(payload.items) ? payload.items : [];
        setResults((prev) => mergeResults(prev, items));
        if (payload.done ?? true) setWaiting(false);
      },
    )
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {
        // No event bridge: the metadata results still land.
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // Recommendations follow the watch history, so they are refetched every visit.
  // Held back while a search is running: the burst is a dozen metadata calls.
  useEffect(() => {
    if (activeQuery) return;
    let alive = true;
    setRecoState("loading");
    const timer = window.setTimeout(() => {
      api
        .recommendations()
        .then((rows) => {
          if (!alive) return;
          setRecos(rows);
          saveRecos(rows);
          setRecoState("ready");
        })
        .catch(() => {
          if (alive) setRecoState("error");
        });
    }, 700);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [recoAttempt, activeQuery]);

  // Search returns both kinds at once; split them the way Stremio does. Memoized
  // because new arrays every render would defeat the card memo below.
  const { movies, series, other } = useMemo(() => {
    const movies: MetaPreview[] = [];
    const series: MetaPreview[] = [];
    const other: MetaPreview[] = [];
    for (const item of results) {
      if (item.type === "movie") movies.push(item);
      else if (item.type === "series") series.push(item);
      else other.push(item);
    }
    return { movies, series, other };
  }, [results]);

  // Typing re-renders this view, so the result grids hold stable elements:
  // React then skips the card subtree on every keystroke.
  const resultRows = useMemo(() => {
    const card = (item: MetaPreview) => (
      <PosterCard
        key={`${item.id}-${item.type}`}
        item={item}
        caption
        onOpen={() =>
          navigate({ name: "details", id: item.id, type: item.type, preview: item })
        }
        onPlay={() => void playItem(item)}
      />
    );
    return (
      <>
        {movies.length ? (
          <Row title="Popular - Movie" detail={<span className="row-detail">{movies.length}</span>}>
            {movies.map(card)}
          </Row>
        ) : null}
        {series.length ? (
          <Row title="Popular - Series" detail={<span className="row-detail">{series.length}</span>}>
            {series.map(card)}
          </Row>
        ) : null}
        {other.length ? (
          <Row title="More results" detail={<span className="row-detail">{other.length}</span>}>
            {other.map(card)}
          </Row>
        ) : null}
      </>
    );
  }, [movies, series, other, navigate, playItem]);

  const recoRows = useMemo(
    () =>
      recos.map((row) => (
        <Row key={row.id} title={row.title}>
          {row.items.map((item) => (
            <PosterCard
              key={`${item.id}-${item.type}`}
              item={item}
              caption
              onOpen={() =>
          navigate({ name: "details", id: item.id, type: item.type, preview: item })
        }
              onPlay={() => void playItem(item)}
            />
          ))}
        </Row>
      )),
    [recos, navigate, playItem],
  );

  return (
    <div className="page search-page">
      <h1 className="search-title">Search</h1>

      <form
        className="search-page-form"
        role="search"
        onSubmit={(event) => {
          event.preventDefault();
          if (ime) return;
          remember(value);
        }}
      >
        <Icon name="search" size={20} />
        <input
          ref={input}
          value={value}
          onChange={(event) => setValue(event.target.value)}
          onCompositionStart={() => setIme(true)}
          onCompositionEnd={() => setIme(false)}
          onBlur={() => setIme(false)}
          placeholder="Search titles"
          aria-label="Search movies and shows"
          spellCheck={false}
        />
        {value ? (
          <button
            type="button"
            className="search-clear"
            aria-label="Clear search"
            onClick={() => {
              setValue("");
              navigate({ name: "search" });
              input.current?.focus();
            }}
          >
            <Icon name="x" size={15} />
          </button>
        ) : (
          <kbd className="search-key" aria-hidden="true">
            /
          </kbd>
        )}
      </form>

      <p style={srOnly} role="status" aria-live="polite">
        {!activeQuery
          ? ""
          : error && results.length === 0
            ? `Search failed for ${activeQuery}`
            : loading || waiting
              ? results.length > 0
                ? `Searching for ${activeQuery} : ${results.length} found so far`
                : `Searching for ${activeQuery}`
              : `${results.length} ${results.length === 1 ? "result" : "results"} for ${activeQuery}`}
      </p>

      {!activeQuery && !value && recent.length > 0 ? (
        <div
          className="season-tabs"
          style={{ marginTop: 16 }}
          role="group"
          aria-label="Recent searches"
        >
          {recent.map((entry) => (
            <span className="chip" key={entry}>
              <button style={chipText} onClick={() => remember(entry)}>
                {entry}
              </button>
              <button
                style={chipRemove}
                aria-label={`Remove ${entry} from recent searches`}
                onClick={() => forget(entry)}
              >
                <Icon name="x" size={12} />
              </button>
            </span>
          ))}
          <Button
            variant="ghost"
            onClick={() => {
              setRecent([]);
              storeRecent([]);
            }}
          >
            Clear
          </Button>
        </div>
      ) : null}

      {activeQuery ? (
        <div className="search-results">
          {error && results.length === 0 ? (
            <EmptyState
              icon="info"
              title="Search failed"
              body={error}
              action={
                <Button variant="primary" icon="refresh" onClick={() => setAttempt((count) => count + 1)}>
                  Try again
                </Button>
              }
            />
          ) : loading && results.length === 0 ? (
            <Loading variant="grid" label="Searching" />
          ) : results.length === 0 ? (
            waiting ? (
              <Loading variant="grid" label="Searching addons" count={4} />
            ) : (
              <EmptyState
                icon="search"
                title="Nothing matched"
                body="Try a shorter title, or check that a catalog addon with search support is enabled."
              />
            )
          ) : (
            resultRows
          )}
        </div>
      ) : recos.length > 0 ? (
        <div className="search-discover">{recoRows}</div>
      ) : recoState === "loading" ? (
        <Loading variant="rows" label="Cooking up your recommendations" />
      ) : recoState === "error" ? (
        <EmptyState
          icon={null}
          title="Recommendations could not load"
          body="They are built on this machine from your history. If the app has only just started, give it a moment and try again."
          action={
            <Button
              variant="primary"
              icon="refresh"
              onClick={() => setRecoAttempt((count) => count + 1)}
            >
              Try again
            </Button>
          }
        />
      ) : (
        <EmptyState
          icon={null}
          title="Nothing to recommend yet"
          body="Recommendations come from what you finish. Watch one movie or show and this page fills with titles picked from your taste."
          action={
            <Button variant="soft" onClick={() => navigate({ name: "home" })}>
              Find something to watch
            </Button>
          }
        />
      )}
    </div>
  );
}
