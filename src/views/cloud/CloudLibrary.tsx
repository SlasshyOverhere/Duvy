import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Button, EmptyState, Icon, IconButton } from "../../components/ui";
import {
  MAX_COLLECTIONS,
  MAX_PINS,
  matchCollectionRules,
  readCollections,
  readPins,
  sortPinnedFirst,
  togglePin,
  writeCollections,
  writePins,
  type CloudCollection,
} from "../../lib/cloud/collections";
import { menuFromKey } from "../../components/media";
import { useCloud } from "../../lib/cloud/store";
import {
  cloudMediaKey,
  cloudMediaProgress,
  cloudMediaSubtitle,
  isCloudMediaWatched,
  type CloudMedia,
} from "../../lib/cloud/types";
import { CloudCollections } from "./CloudCollections";
import { CloudDeleteShowModal } from "./CloudDeleteShowModal";
import { CloudMediaMenu } from "./CloudMediaMenu";

type Kind = "all" | "movie" | "tvshow" | "collections";

const KINDS: ReadonlyArray<[Kind, string]> = [
  ["all", "All"],
  ["movie", "Movies"],
  ["tvshow", "TV"],
  ["collections", "Collections"],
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
  pinned,
  onTogglePin,
}: {
  media: CloudMedia;
  onOpen: (media: CloudMedia) => void;
  pinned: boolean;
  onTogglePin: (media: CloudMedia) => void;
}) {
  const [failed, setFailed] = useState(false);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [deleteShow, setDeleteShow] = useState<CloudMedia | null>(null);
  const percent = cloudMediaProgress(media);
  const watched = isCloudMediaWatched(media);
  const showArt = Boolean(media.posterPath) && !failed;

  return (
    <div
      className="cloud-poster-wrap"
      onContextMenu={(event) => {
        event.preventDefault();
        setMenu({ x: event.clientX, y: event.clientY });
      }}
    >
      <button
        type="button"
        className="cloud-poster"
        aria-label={`Open ${media.title}`}
        onClick={() => onOpen(media)}
        onKeyDown={(event) => {
          const at = menuFromKey(event);
          if (at) setMenu(at);
        }}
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

      <button
        type="button"
        style={{ position: "absolute", top: 8, right: 8, zIndex: 2 }}
        className={`cloud-pin${pinned ? " is-pinned" : ""}`}
        aria-pressed={pinned}
        aria-label={pinned ? `Unpin ${media.title}` : `Pin ${media.title}`}
        title={pinned ? "Unpin" : "Pin to the top"}
        onClick={() => onTogglePin(media)}
      >
        <Icon name="star" size={16} />
      </button>

      {menu ? (
        <CloudMediaMenu
          media={media}
          x={menu.x}
          y={menu.y}
          onClose={() => setMenu(null)}
          onOpen={onOpen}
          pinned={pinned}
          onTogglePin={onTogglePin}
          onDeleteShow={setDeleteShow}
        />
      ) : null}
      {deleteShow ? (
        <CloudDeleteShowModal show={deleteShow} onClose={() => setDeleteShow(null)} />
      ) : null}
    </div>
  );
}

const MemoLibraryCard = memo(LibraryCard);

export function CloudLibrary({ onOpenSettings }: { onOpenSettings: () => void }) {
  const cloud = useCloud();
  const {
    available,
    drive,
    stats,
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
  const [collections, setCollections] = useState<CloudCollection[]>(() => readCollections());
  const [pins, setPins] = useState<string[]>(() => readPins());
  const [activeCollection, setActiveCollection] = useState<string | null>(null);
  const [pinnedOnly, setPinnedOnly] = useState(false);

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
  const pinSet = useMemo(() => new Set(pins), [pins]);
  const active = useMemo(
    () => collections.find((collection) => collection.id === activeCollection) ?? null,
    [collections, activeCollection],
  );

  const items = useMemo(() => {
    let list = source;
    if (kind === "movie") list = list.filter((media) => media.mediaType === "movie");
    else if (kind === "tvshow") list = list.filter((media) => media.mediaType !== "movie");
    else if (kind === "collections" && active) {
      list = list.filter((media) => matchCollectionRules(media, active.rules));
    }
    if (pinnedOnly) list = list.filter((media) => pinSet.has(cloudMediaKey(media)));
    return sortPinnedFirst(list, pinSet);
  }, [source, kind, active, pinnedOnly, pinSet]);

  const saveCollections = (next: CloudCollection[]) => {
    const capped = next.slice(0, MAX_COLLECTIONS);
    writeCollections(capped);
    setCollections(capped);
  };

  const savePins = useCallback((next: string[]) => {
    const capped = next.slice(0, MAX_PINS);
    writePins(capped);
    setPins(capped);
  }, []);

  const pinsRef = useRef(pins);
  useEffect(() => {
    pinsRef.current = pins;
  }, [pins]);
  const togglePinFor = useCallback(
    (media: CloudMedia) => {
      savePins(togglePin(pinsRef.current, cloudMediaKey(media)));
    },
    [savePins],
  );

  const open = useCallback(
    (media: CloudMedia) => {
      if (media.mediaType === "tvshow") void loadShow(media.id, media);
      else {
        closeShow();
        void loadMedia(media.id, media);
      }
    },
    [closeShow, loadMedia, loadShow],
  );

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
  const managingCollections = kind === "collections" && !active;

  const emptyCopy = (() => {
    if (kind === "collections" && active) {
      return {
        title: `Nothing matches “${active.name}”`,
        body: "No indexed title fits every rule in this collection right now. Edit its rules or clear the search to widen it.",
        action: (
          <Button variant="primary" icon="back" onClick={() => setActiveCollection(null)}>
            Back to collections
          </Button>
        ),
      };
    }
    if (pinnedOnly) {
      return {
        title: "No pinned titles here",
        body: "Pin a title with the star on its poster to keep it at the top of the library.",
        action: (
          <Button variant="primary" icon="star" onClick={() => setPinnedOnly(false)}>
            Show all titles
          </Button>
        ),
      };
    }
    if (debounced) {
      return {
        title: `No matches for “${debounced}”`,
        body: "Search looks at indexed titles only. Try a shorter name, or clear the search to browse everything.",
        action: (
          <Button variant="primary" icon="x" onClick={() => setQuery("")}>
            Clear search
          </Button>
        ),
      };
    }
    return {
      title: "Your Cloud library is empty",
      body: "Track a Drive folder and scan it, and its movies and shows are indexed here with art and metadata.",
      action: (
        <Button variant="primary" icon="settings" onClick={onOpenSettings}>
          Add a Drive folder
        </Button>
      ),
    };
  })();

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
          <span className="cloud-seg-divider" aria-hidden="true" />
          <button
            type="button"
            className={`cloud-pin-segment${pinnedOnly ? " is-active" : ""}`}
            aria-pressed={pinnedOnly}
            onClick={() => setPinnedOnly((value) => !value)}
          >
            <Icon name="star" size={13} />
            <span>Pinned</span>
            {pins.length > 0 ? (
              <span className="cloud-pin-filter-count">{pins.length}</span>
            ) : null}
          </button>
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

        {stats && kind === "all" && !debounced && stats.movies + stats.shows > library.length ? (
          <p className="cloud-hint">
            Showing the first {library.length.toLocaleString()} of{" "}
            {(stats.movies + stats.shows).toLocaleString()} titles. Use search to find the rest.
          </p>
        ) : null}

        <IconButton
          icon="refresh"
          label="Refresh Cloud library"
          onClick={() => {
            void refreshLibrary();
            if (debounced) void searchLibrary(debounced);
          }}
        />
      </div>

      {kind === "collections" && active ? (
        <div className="cloud-collection-filter">
          <Button variant="text" icon="back" onClick={() => setActiveCollection(null)}>
            All collections
          </Button>
          <span className="cloud-collection-filter-name">{active.name}</span>
          <span className="cloud-collection-filter-count">
            {items.length.toLocaleString()} matched
          </span>
        </div>
      ) : null}

      {managingCollections ? (
        <CloudCollections
          library={source}
          collections={collections}
          activeId={activeCollection}
          onChange={saveCollections}
          onActivate={(id) => {
            setActiveCollection(id);
            if (id) setKind("collections");
          }}
          onOpenMedia={open}
        />
      ) : loading ? (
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
          action={emptyCopy.action}
        />
      ) : (
        <div className="cloud-poster-grid" role="list" aria-label="Cloud library">
          {items.map((media) => (
            <div className="cloud-poster-cell" role="listitem" key={media.id}>
              <MemoLibraryCard
                media={media}
                onOpen={open}
                pinned={pinSet.has(cloudMediaKey(media))}
                onTogglePin={togglePinFor}
              />
            </div>
          ))}
        </div>
      )}

      {items.length > 0 && !managingCollections ? (
        <p className="cloud-library-foot">
          {items.length.toLocaleString()} title{items.length === 1 ? "" : "s"}
          {searchResults ? " matching your search" : ""}
          {active ? ` in ${active.name}` : ""}
          {pinnedOnly ? " pinned" : ""}
        </p>
      ) : null}
    </div>
  );
}
