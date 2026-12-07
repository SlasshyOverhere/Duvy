import { useEffect, useMemo, useState } from "react";
import { Button, EmptyState, Icon, IconButton } from "../../components/ui";
import { useCloud } from "../../lib/cloud/store";
import {
  cloudMediaProgress,
  cloudMediaSubtitle,
  isCloudMediaWatched,
  type CloudMedia,
} from "../../lib/cloud/types";

type Kind = "all" | "movie" | "tvshow";

const KINDS: ReadonlyArray<[Kind, string]> = [
  ["all", "All"],
  ["movie", "Movies"],
  ["tvshow", "TV"],
];

function initials(name: string): string {
  return name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((word) => word[0]?.toUpperCase() ?? "")
    .join("");
}

function LibraryCard({
  media,
  onOpen,
}: {
  media: CloudMedia;
  onOpen: (media: CloudMedia) => void;
}) {
  const [failed, setFailed] = useState(false);
  const percent = cloudMediaProgress(media);
  const watched = isCloudMediaWatched(media);
  const showArt = Boolean(media.posterPath) && !failed;

  return (
    <button
      type="button"
      className="cloud-poster"
      aria-label={`Open ${media.title}`}
      onClick={() => onOpen(media)}
    >
      <span className="cloud-poster-art">
        {showArt ? (
          <img
            src={media.posterPath as string}
            alt=""
            loading="lazy"
            decoding="async"
            onError={() => setFailed(true)}
          />
        ) : (
          <span className="cloud-art-fallback" aria-hidden="true">
            {initials(media.title)}
          </span>
        )}
        {percent > 0 && !watched ? (
          <span className="cloud-poster-bar" aria-hidden="true">
            <span style={{ width: `${percent}%` }} />
          </span>
        ) : null}
        {watched ? <span className="cloud-poster-done" aria-hidden="true" /> : null}
      </span>
      <span className="cloud-poster-name">{media.title}</span>
      <span className="cloud-poster-meta">{cloudMediaSubtitle(media)}</span>
    </button>
  );
}

export function CloudLibrary({ onOpenSettings }: { onOpenSettings: () => void }) {
  const cloud = useCloud();
  const {
    available,
    drive,
    library,
    searchResults,
    searching,
    libraryLoading,
    searchLibrary,
    refreshLibrary,
    loadShow,
    loadMedia,
    closeShow,
  } = cloud;

  const [kind, setKind] = useState<Kind>("all");
  const [query, setQuery] = useState("");
  const [debounced, setDebounced] = useState("");

  // One debounce for both the command and the empty-state copy.
  useEffect(() => {
    const timer = window.setTimeout(() => setDebounced(query.trim()), 300);
    return () => window.clearTimeout(timer);
  }, [query]);

  useEffect(() => {
    if (!drive.connected) return;
    void searchLibrary(debounced);
  }, [debounced, drive.connected, searchLibrary]);

  const source = searchResults ?? library;

  const items = useMemo(
    () =>
      source.filter((media) => {
        if (kind === "movie") return media.mediaType === "movie";
        if (kind === "tvshow") return media.mediaType !== "movie";
        return true;
      }),
    [source, kind],
  );

  const open = (media: CloudMedia) => {
    if (media.mediaType === "tvshow") void loadShow(media.id, media);
    else {
      closeShow();
      void loadMedia(media.id, media);
    }
  };

  if (!available) {
    return (
      <EmptyState
        icon="cloud"
        title="Cloud needs the desktop app"
        body="The browser preview has no Drive connection or library behind it."
      />
    );
  }

  if (!drive.connected) {
    return (
      <EmptyState
        icon="cloud"
        title="Connect Google Drive first"
        body="Cloud reads the folders you already keep in Drive. Once Drive is connected, your indexed movies and shows appear here."
        action={
          <Button variant="primary" icon="settings" onClick={onOpenSettings}>
            Open Cloud settings
          </Button>
        }
      />
    );
  }

  const isSearching = searching && Boolean(debounced);
  const loading = libraryLoading && source.length === 0;
  const emptyCopy = debounced
    ? {
        title: `No matches for “${debounced}”`,
        body: "Search looks at indexed titles only. Try a shorter name, or clear the search to browse everything.",
      }
    : {
        title: "Your Cloud library is empty",
        body: "Track a Drive folder and scan it, and its movies and shows are indexed here with art and metadata.",
      };

  return (
    <div className="cloud-library">
      <div className="cloud-toolbar">
        <div className="segmented" role="group" aria-label="Filter Cloud library by type">
          {KINDS.map(([value, label]) => (
            <button
              key={value}
              type="button"
              aria-pressed={kind === value}
              className={kind === value ? "is-active" : ""}
              onClick={() => setKind(value)}
            >
              {label}
            </button>
          ))}
        </div>

        <div className="cloud-search">
          <Icon name="search" size={15} />
          <input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Search titles"
            aria-label="Search the Cloud library"
            spellCheck={false}
            autoComplete="off"
          />
          {query ? (
            <button
              type="button"
              className="cloud-search-clear"
              aria-label="Clear search"
              onClick={() => setQuery("")}
            >
              <Icon name="x" size={13} />
            </button>
          ) : null}
        </div>

        <p className="cloud-toolbar-status" role="status" aria-live="polite">
          {isSearching ? "Searching…" : ""}
        </p>

        <IconButton
          icon="refresh"
          label="Refresh Cloud library"
          onClick={() => {
            void refreshLibrary();
            if (debounced) void searchLibrary(debounced);
          }}
        />
      </div>

      {loading ? (
        <div className="cloud-skel-grid" aria-hidden="true">
          {Array.from({ length: 10 }, (_, index) => (
            <div className="cloud-skel-card" key={index}>
              <span className="cloud-skel is-poster" />
              <span className="cloud-skel is-line" />
              <span className="cloud-skel is-line is-short" />
            </div>
          ))}
        </div>
      ) : items.length === 0 ? (
        <EmptyState
          icon="library"
          title={emptyCopy.title}
          body={emptyCopy.body}
          action={
            debounced ? (
              <Button variant="primary" icon="x" onClick={() => setQuery("")}>
                Clear search
              </Button>
            ) : (
              <Button variant="primary" icon="settings" onClick={onOpenSettings}>
                Add a Drive folder
              </Button>
            )
          }
        />
      ) : (
        <div className="cloud-poster-grid" role="list" aria-label="Cloud library">
          {items.map((media) => (
            <div className="cloud-poster-cell" role="listitem" key={media.id}>
              <LibraryCard media={media} onOpen={open} />
            </div>
          ))}
        </div>
      )}

      {items.length > 0 ? (
        <p className="cloud-library-foot">
          {items.length.toLocaleString()} title{items.length === 1 ? "" : "s"}
          {searchResults ? " matching your search" : ""}
        </p>
      ) : null}
    </div>
  );
}
