import { useEffect, useRef, useState } from "react";
import { Icon, type IconName } from "../../components/ui";
import { useCloud } from "../../lib/cloud/store";
import type { CloudSection } from "../../lib/cloud/types";
import { CloudDirectLinks } from "./CloudDirectLinks";
import { CloudDetails } from "./CloudDetails";
import { CloudDownloads } from "./CloudDownloads";
import { CloudHome } from "./CloudHome";
import { CloudLibrary } from "./CloudLibrary";
import { CloudSettings } from "./CloudSettings";
import { CloudShow } from "./CloudShow";
import "./cloud.css";

const SECTIONS: ReadonlyArray<{
  id: CloudSection;
  label: string;
  icon: IconName;
  blurb: string;
}> = [
  { id: "home", label: "Home", icon: "home", blurb: "Your Drive library at a glance." },
  {
    id: "library",
    label: "Library",
    icon: "library",
    blurb: "Movies, shows and collections indexed from Drive.",
  },
  {
    id: "direct-links",
    label: "Direct links",
    icon: "tag",
    blurb: "Stream an archive straight from a URL.",
  },
  {
    id: "downloads",
    label: "Downloads",
    icon: "download",
    blurb: "Keep Cloud media on this machine.",
  },
  {
    id: "settings",
    label: "Settings",
    icon: "settings",
    blurb: "Drive, scanning, cache, playback and metadata.",
  },
];

function known(value?: string): CloudSection | null {
  return SECTIONS.find((item) => item.id === value)?.id ?? null;
}

/**
 * The Cloud frame. `section` is route-owned: it seeds the view and is applied
 * whenever it changes, while clicks still navigate locally and report through
 * `onSection`. Both props are optional, so the shell also works standalone.
 */
export function CloudShell({
  section,
  onSection,
}: {
  section?: string;
  onSection?: (section: CloudSection) => void;
}) {
  const [active, setActive] = useState<CloudSection>(() => known(section) ?? "home");
  const routeSection = useRef(section);
  const { drive, showId, mediaId, closeShow, closeMedia } = useCloud();

  useEffect(() => {
    if (section === routeSection.current) return;
    routeSection.current = section;
    const next = known(section);
    if (next) setActive(next);
  }, [section]);

  const select = (next: CloudSection) => {
    // A section click leaves any open show or details panel.
    closeShow();
    closeMedia();
    setActive(next);
    onSection?.(next);
  };

  const current = SECTIONS.find((item) => item.id === active) ?? SECTIONS[0];

  return (
    <div className="cloud">
      <div className="cloud-frame">
        <aside className="cloud-rail">
          <div className="cloud-rail-head">
            <p className="cloud-rail-kicker">
              <Icon name="cloud" size={15} />
              Cloud
            </p>
            <p className="cloud-rail-sub">Your Google Drive library</p>
          </div>

          <nav className="cloud-nav" aria-label="Cloud sections">
            {SECTIONS.map((item) => (
              <button
                key={item.id}
                type="button"
                aria-current={active === item.id ? "page" : undefined}
                onClick={() => select(item.id)}
              >
                <Icon name={item.icon} size={16} />
                <span>{item.label}</span>
              </button>
            ))}
          </nav>

          <p className={`cloud-rail-foot${drive.connected ? " is-on" : ""}`}>
            <Icon name={drive.connected ? "check" : "cloud"} size={13} />
            <span>
              {drive.connected ? (drive.email ?? "Drive connected") : "Drive not connected"}
            </span>
          </p>
        </aside>

        <section
          className="cloud-main"
          aria-label={showId !== null || mediaId !== null ? "Cloud" : undefined}
          aria-labelledby={
            showId === null && mediaId === null ? "cloud-section-title" : undefined
          }
        >
          {showId === null && mediaId === null ? (
            <header className="cloud-head">
              <div>
                <h1 id="cloud-section-title">{current.label}</h1>
                <p>{current.blurb}</p>
              </div>
            </header>
          ) : null}

          {mediaId !== null ? (
            <CloudDetails key={mediaId} />
          ) : showId !== null ? (
            <CloudShow key={showId} />
          ) : (
            <>
              {active === "home" ? <CloudHome onOpenSettings={() => select("settings")} /> : null}
              {active === "library" ? (
                <CloudLibrary onOpenSettings={() => select("settings")} />
              ) : null}
              {active === "direct-links" ? <CloudDirectLinks /> : null}
              {active === "downloads" ? <CloudDownloads /> : null}
              {active === "settings" ? <CloudSettings /> : null}
            </>
          )}
        </section>
      </div>
    </div>
  );
}
