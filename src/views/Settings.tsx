import { Suspense, lazy, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, isTauri, openExternal } from "../lib/bridge";
import { useApp } from "../lib/store";
import { Button, Icon, Loading, Toggle, type IconName } from "../components/ui";

// Panels are split per tab: opening Settings must not fetch the addon, Trakt and
// debrid code before any of them is on screen.
const NuvioSync = lazy(() =>
  import("./settings/NuvioSync").then((m) => ({ default: m.NuvioSync })),
);
const StremioSync = lazy(() =>
  import("./settings/StremioSync").then((m) => ({ default: m.StremioSync })),
);
const AddonsPanel = lazy(() => import("./Addons").then((m) => ({ default: m.AddonsPanel })));
const TraktView = lazy(() => import("./Trakt"));
const DebridView = lazy(() => import("./Debrid"));
const MediaServers = lazy(() =>
  import("./settings/MediaServers").then((m) => ({ default: m.MediaServers })),
);
const Updates = lazy(() => import("./settings/Updates").then((m) => ({ default: m.Updates })));

type Section = {
  id: string;
  label: string;
  icon: IconName;
  group: string;
  blurb: string;
  keywords: string;
};

const SECTIONS: Section[] = [
  {
    id: "general",
    label: "Interface",
    icon: "sliders",
    group: "Preferences",
    blurb: "Accent, motion, zoom and how Home is laid out.",
    keywords: "interface accent colour color theme appearance motion animation zoom rows home reduce",
  },
  {
    id: "content",
    label: "Content",
    icon: "sources",
    group: "Preferences",
    blurb: "Reorder stream addons and pick how sources are ordered.",
    keywords: "content organize streams order drag reorder presets board search filter source sort biggest addon",
  },
  {
    id: "player",
    label: "Player",
    icon: "subtitle",
    group: "Preferences",
    blurb: "Subtitle and audio language for playback.",
    keywords: "player subtitles audio language tracks subtitle",
  },
  {
    id: "integrations",
    label: "Integrations",
    icon: "key",
    group: "Preferences",
    blurb: "TMDB artwork, Trakt history and debrid accounts.",
    keywords: "tmdb key trakt debrid real-debrid real debrid alldebrid premiumize torbox api key api client secret client id account scrobble",
  },
  {
    id: "addons",
    label: "Addons",
    icon: "puzzle",
    group: "Preferences",
    blurb: "Catalogs, metadata and streams come from the addons you install.",
    keywords: "addon install url stremio protocol catalog stream manifest enable disable remove configure refresh move reorder",
  },
  {
    id: "playback",
    label: "Playback and app",
    icon: "play",
    group: "This device",
    blurb: "How playback remembers your place and moves between episodes.",
    keywords:
      "playback app player quality 4k 1080p source order sort size biggest addon hardware decoding resume next episode skip seek buffer memory ram forward backward cache auto-skip",
  },
  {
    id: "servers",
    label: "Streaming",
    icon: "tv",
    group: "This device",
    blurb: "Jellyfin and Emby libraries on your own network.",
    keywords: "streaming jellyfin emby server library login address username password sign in",
  },
  {
    id: "sync",
    label: "Sync",
    icon: "cloud",
    group: "Account",
    blurb: "Keep progress and library in step across your devices.",
    keywords: "nuvio cloud stremio account sync profile backup email password sign in login sign out",
  },
  {
    id: "update",
    label: "Update",
    icon: "download",
    group: "System",
    blurb: "Check for a new release and install it without leaving the app.",
    keywords: "update release version download install changelog skip auto check",
  },
  {
    id: "privacy",
    label: "Privacy",
    icon: "lock",
    group: "System",
    blurb: "Local log only. Nothing leaves this machine.",
    keywords: "privacy local log diagnostics data",
  },
];

const NAV_GROUPS = ["Preferences", "This device", "Account", "System"];

const knownSection = (id?: string) => SECTIONS.some((item) => item.id === id);

const ACCENTS = [
  { id: "ember", label: "Ember" },
  { id: "violet", label: "Violet" },
  { id: "mint", label: "Mint" },
  { id: "rose", label: "Rose" },
];

const QUALITY: ["auto" | "4k" | "1080p" | "720p", string][] = [
  ["auto", "Auto"],
  ["4k", "4K"],
  ["1080p", "1080p"],
  ["720p", "720p"],
];

const SOURCE_SORT: ["size" | "addon", string][] = [
  ["size", "Biggest first"],
  ["addon", "Addon order"],
];

function Card({
  title,
  description,
  children,
}: {
  title: string;
  description?: string;
  children?: ReactNode;
}) {
  return (
    <div className="settings-section">
      <h2 className="settings-section-title">{title}</h2>
      {description ? <p className="settings-section-hint">{description}</p> : null}
      <section className="settings-group">{children}</section>
    </div>
  );
}

function Row({
  title,
  description,
  control,
}: {
  title: string;
  description?: string;
  control?: ReactNode;
}) {
  return (
    <div className="settings-row">
      <div className="settings-row-copy">
        <h3>{title}</h3>
        {description ? <p>{description}</p> : null}
      </div>
      {control ? <div className="settings-control">{control}</div> : null}
    </div>
  );
}

function Callout({
  tone = "info",
  title,
  children,
}: {
  tone?: "info" | "warn" | "danger";
  title?: string;
  children: ReactNode;
}) {
  return (
    <div className={`settings-callout is-${tone}`}>
      <Icon name={tone === "info" ? "info" : "alert"} size={15} />
      <div className="settings-callout-copy">
        {title ? <strong>{title}</strong> : null}
        {children}
      </div>
    </div>
  );
}

/** The local log. */
function PrivacyPanel() {
  const [lines, setLines] = useState<string[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [logError, setLogError] = useState<string | null>(null);
  const read = async () => {
    setBusy(true);
    setLogError(null);
    try {
      setLines(await api.playbackLog(60));
    } catch (e) {
      setLogError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <Card title="Local log">
        <Row
          title="Recent entries"
          control={
            <Button variant="soft" onClick={() => void read()} disabled={busy}>
              {busy ? "Reading…" : lines ? "Refresh" : "Show"}
            </Button>
          }
        />
        {logError ? <Callout tone="danger">{logError}</Callout> : null}
        {lines ? (
          <pre className="settings-log">{lines.join("\n") || "Nothing logged yet."}</pre>
        ) : null}
      </Card>
    </>
  );
}

const LANGUAGES: Array<[code: string, name: string]> = [
  ["tam", "Tamil"],
  ["tel", "Telugu"],
  ["mal", "Malayalam"],
  ["kan", "Kannada"],
  ["ben", "Bengali"],
  ["mar", "Marathi"],
  ["urd", "Urdu"],
  ["guj", "Gujarati"],
  ["pan", "Punjabi"],
  ["bul", "Bulgarian"],
  ["hrv", "Croatian"],
  ["srp", "Serbian"],
  ["slk", "Slovak"],
  ["slv", "Slovenian"],
  ["est", "Estonian"],
  ["lav", "Latvian"],
  ["lit", "Lithuanian"],
  ["cat", "Catalan"],
  ["eus", "Basque"],
  ["glg", "Galician"],
  ["eng", "English"],
  ["spa", "Spanish"],
  ["fra", "French"],
  ["deu", "German"],
  ["ita", "Italian"],
  ["por", "Portuguese"],
  ["nld", "Dutch"],
  ["swe", "Swedish"],
  ["nor", "Norwegian"],
  ["dan", "Danish"],
  ["fin", "Finnish"],
  ["pol", "Polish"],
  ["ces", "Czech"],
  ["hun", "Hungarian"],
  ["ron", "Romanian"],
  ["ell", "Greek"],
  ["tur", "Turkish"],
  ["rus", "Russian"],
  ["ukr", "Ukrainian"],
  ["heb", "Hebrew"],
  ["ara", "Arabic"],
  ["hin", "Hindi"],
  ["zho", "Chinese"],
  ["jpn", "Japanese"],
  ["kor", "Korean"],
  ["tha", "Thai"],
  ["vie", "Vietnamese"],
  ["ind", "Indonesian"],
  ["msa", "Malay"],
  ["tgl", "Tagalog"],
];

function LanguageSelect({
  label,
  value,
  onChange,
  allowNone = false,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  allowNone?: boolean;
}) {
  const known = LANGUAGES.some(([code]) => code === value);
  return (
    <label className="field">
      <span>{label}</span>
      <select value={value} onChange={(event) => onChange(event.target.value)} aria-label={label}>
        {allowNone ? <option value="">None (off by default)</option> : null}
        {known || !value ? null : <option value={value}>{value} (custom)</option>}
        {LANGUAGES.map(([code, name]) => (
          <option key={code} value={code}>
            {name}
          </option>
        ))}
      </select>
    </label>
  );
}

function Range({
  label,
  min,
  max,
  step,
  value,
  suffix = "",
  onChange,
}: {
  label: string;
  min: number;
  max: number;
  step: number;
  value: number;
  suffix?: string;
  onChange: (value: number) => void;
}) {
  const fill = max === min ? 0 : ((value - min) / (max - min)) * 100;
  return (
    <div className="range-wrap">
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        aria-label={label}
        onChange={(event) => onChange(Number(event.target.value))}
        style={{ "--fill": `${fill}%` } as CSSProperties}
      />
      <output>
        {value}
        {suffix}
      </output>
    </div>
  );
}

const BUFFER_UNITS: [string, string][] = [
  ["sec", "s"],
  ["min", "min"],
  ["mb", "MB"],
  ["gb", "GB"],
];

function BufferField({
  label,
  value,
  unit,
  onChange,
}: {
  label: string;
  value: number;
  unit: string;
  onChange: (value: number, unit: string) => void;
}) {
  // The draft is free text so a value can be cleared and retyped; it only
  // becomes a number on blur or Enter, never mid-keystroke.
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);

  const parsed = Number(draft.trim());
  const valid =
    draft.trim() !== "" && Number.isInteger(parsed) && parsed >= 1 && parsed <= 65536;
  const commit = () => {
    if (!valid) {
      // Cleared or garbled text reverts instead of silently becoming 1.
      setDraft(String(value));
      return;
    }
    setDraft(String(parsed));
    if (parsed !== value) onChange(parsed, unit);
  };

  return (
    <div className="buffer-field">
      <input
        type="number"
        inputMode="numeric"
        min={1}
        max={65536}
        value={draft}
        aria-label={label}
        onChange={(event) => setDraft(event.target.value)}
        onFocus={(event) => event.currentTarget.select()}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") commit();
          if (event.key === "Escape") setDraft(String(value));
        }}
      />
      <span className="buffer-sep" aria-hidden="true">
        /
      </span>
      <select
        value={unit}
        aria-label={`${label} unit`}
        onChange={(event) => {
          if (valid) onChange(parsed, event.target.value);
          else setDraft(String(value));
        }}
      >
        {BUFFER_UNITS.map(([id, text]) => (
          <option key={id} value={id}>
            {text}
          </option>
        ))}
      </select>
    </div>
  );
}

function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: string;
  options: [T, string][];
  onChange: (value: T) => void;
}) {
  return (
    <div className="segmented" role="group" aria-label={label}>
      {options.map(([id, text]) => (
        <button
          key={id}
          type="button"
          className={value === id ? "is-active" : ""}
          aria-pressed={value === id}
          onClick={() => onChange(id)}
        >
          {text}
        </button>
      ))}
    </div>
  );
}

function ContentSection() {
  const { addons, refreshAddons, settings, saveSettings, notify } = useApp();
  const [tab, setTab] = useState<"board" | "search" | "streams">("streams");
  const [dragUrl, setDragUrl] = useState<string | null>(null);
  const [overUrl, setOverUrl] = useState<string | null>(null);
  if (!settings) return null;
  const rows = addons.filter((addon) =>
    tab === "streams"
      ? addon.resources.includes("stream")
      : tab === "board"
        ? addon.resources.includes("catalog")
        : addon.catalogs.some((catalog) =>
            catalog.extra.some((extra) => extra.name === "search"),
          ),
  );
  const fail = (e: unknown) =>
    notify(e instanceof Error ? e.message : "Could not save that change", "error");
  const reorder = async (targetUrl: string) => {
    if (!dragUrl || dragUrl === targetUrl) return;
    const from = addons.findIndex((addon) => addon.url === dragUrl);
    const to = addons.findIndex((addon) => addon.url === targetUrl);
    if (from < 0 || to < 0) return;
    try {
      await api.addons.move(dragUrl, to - from);
      await refreshAddons();
    } catch (e) {
      fail(e);
    }
    setDragUrl(null);
    setOverUrl(null);
  };
  const toggleAddon = async (url: string, enabled: boolean) => {
    try {
      await api.addons.setEnabled(url, enabled);
      await refreshAddons();
    } catch (e) {
      fail(e);
    }
  };
  return (
    <>
      <Card
        title="Organize content"
        description="Stream addons can be reordered by dragging them; the order is used everywhere sources are listed."
      >
        <div className="content-tabs" role="tablist" aria-label="Organize content">
          {(["board", "search", "streams"] as const).map((value) => (
            <button
              key={value}
              type="button"
              role="tab"
              aria-selected={tab === value}
              className={tab === value ? "is-active" : ""}
              onClick={() => setTab(value)}
            >
              {value.charAt(0).toUpperCase() + value.slice(1)}
            </button>
          ))}
        </div>
        <div className="content-list">
          {rows.length === 0 ? (
            <p className="addon-count">No addons match this tab.</p>
          ) : (
            rows.map((addon) => (
              <div
                key={addon.url}
                className={`content-row${overUrl === addon.url ? " is-over" : ""}`}
                draggable
                onDragStart={() => setDragUrl(addon.url)}
                onDragOver={(event) => {
                  event.preventDefault();
                  setOverUrl(addon.url);
                }}
                onDragLeave={() => setOverUrl((value) => (value === addon.url ? null : value))}
                onDrop={(event) => {
                  event.preventDefault();
                  void reorder(addon.url);
                }}
                onDragEnd={() => {
                  setDragUrl(null);
                  setOverUrl(null);
                }}
              >
                <span className="drag-handle" title="Drag to reorder" aria-hidden="true" />
                {addon.logo ? (
                  <img className="content-logo" src={addon.logo} alt="" />
                ) : (
                  <Icon name="puzzle" size={26} />
                )}
                <span className="content-name">{addon.name}</span>
                <Toggle
                  checked={addon.enabled}
                  label={`${addon.enabled ? "Disable" : "Enable"} ${addon.name}`}
                  onChange={(value) => void toggleAddon(addon.url, value)}
                />
              </div>
            ))
          )}
        </div>
      </Card>

      <Card title="Filter streams" description="How sources are ordered when you pick a stream.">
        <h3 className="settings-subhead">Your Presets</h3>
        <Row
          title="Biggest first"
          description="Largest file from every addon at the top."
          control={
            <Toggle
              checked={settings.sourceSort !== "addon"}
              label="Biggest first"
              onChange={(value) => {
                if (value) void saveSettings({ sourceSort: "size" });
              }}
            />
          }
        />
        <Row
          title="Addon order"
          description="Keep each addon's own order."
          control={
            <Toggle
              checked={settings.sourceSort === "addon"}
              label="Addon order"
              onChange={(value) => {
                if (value) void saveSettings({ sourceSort: "addon" });
              }}
            />
          }
        />
      </Card>
    </>
  );
}

export function SettingsView({ section }: { section?: string }) {
  const { settings, saveSettings, notify, playRequest } = useApp();
  // A deep link can name a section this build does not have, so fall back
  // instead of rendering a header with no panel under it.
  const [tab, setTab] = useState(knownSection(section) ? (section as string) : "general");
  const [query, setQuery] = useState("");
  const [tmdbKey, setTmdbKey] = useState(settings?.tmdbApiKey ?? "");
  const navRef = useRef<HTMLElement | null>(null);
  const [indicator, setIndicator] = useState<{ top: number; height: number } | null>(null);

  useEffect(() => {
    if (knownSection(section)) setTab(section as string);
  }, [section]);

  useEffect(() => {
    setTmdbKey(settings?.tmdbApiKey ?? "");
  }, [settings?.tmdbApiKey]);

  const openLink = (url: string) => {
    void openExternal(url).catch(() => notify("Could not open that link", "error"));
  };

  const update = async (patch: Parameters<typeof saveSettings>[0]) => {
    try {
      await saveSettings(patch);
      return true;
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e), "error");
      return false;
    }
  };

  const playLocalFile = async () => {
    if (!isTauri()) {
      notify("Local file playback needs the desktop app");
      return;
    }
    try {
      const selected = await open({
        multiple: false,
        filters: [{ name: "Video", extensions: ["mkv", "mp4", "webm", "avi", "mov", "m4v", "ts"] }],
      });
      if (typeof selected !== "string") return;
      const name = selected.split(/[\\/]/).pop() ?? "Local file";
      await playRequest({ url: selected, title: name });
    } catch (e) {
      notify(e instanceof Error ? e.message : String(e), "error");
    }
  };

  const needle = query.trim().toLowerCase();
  const visible = SECTIONS.filter(
    (item) => !needle || `${item.label} ${item.keywords}`.toLowerCase().includes(needle),
  );
  const active = SECTIONS.find((item) => item.id === tab) ?? SECTIONS[0];

  // One shared rail marker behind the active section, the same language as
  // the top dock pill: it glides instead of snapping. If measurement fails
  // the buttons still carry their own active surface, so nothing is hidden.
  useLayoutEffect(() => {
    const measure = () => {
      const nav = navRef.current;
      if (!nav) return;
      const btn = nav.querySelector<HTMLElement>(`button[data-section="${tab}"]`);
      if (!btn) {
        setIndicator(null);
        return;
      }
      const navRect = nav.getBoundingClientRect();
      const btnRect = btn.getBoundingClientRect();
      setIndicator({ top: btnRect.top - navRect.top, height: btnRect.height });
    };
    measure();
    window.addEventListener("resize", measure);
    void document.fonts?.ready.then(measure).catch(() => {});
    return () => window.removeEventListener("resize", measure);
  }, [tab, query, visible.length]);

  if (!settings) {
    return (
      <div className="page">
        <Loading variant="list" label="Loading settings" count={6} />
      </div>
    );
  }

  return (
    <div className="page settings-page">
      <header className="settings-head">
        <div>
          <h1>Settings</h1>
          <p>Changes apply as you make them. Everything is stored locally on this machine.</p>
        </div>
      </header>

      <div className="settings-layout">
        <nav ref={navRef} className="settings-nav" aria-label="Settings sections">
          <span
            className={`settings-nav-marker${indicator ? "" : " is-hidden"}`}
            aria-hidden="true"
            style={indicator ? { top: indicator.top, height: indicator.height } : { top: 0, height: 0 }}
          />
          <label className="settings-search">
            <Icon name="search" size={15} />
            <input
              value={query}
              onChange={(event) => {
                // Typing only filters the nav list; jumping panels per
                // keystroke would unmount drafts in the panel being edited.
                setQuery(event.target.value);
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter" && visible.length > 0) {
                  setTab(visible[0].id);
                  requestAnimationFrame(() => {
                    const heading = document.querySelector<HTMLElement>(".settings-body-head h2");
                    if (heading) {
                      heading.tabIndex = -1;
                      heading.focus({ preventScroll: true });
                    }
                  });
                }
                if (event.key === "Escape") setQuery("");
              }}
              placeholder="Search settings"
              aria-label="Search settings"
              spellCheck={false}
            />
          </label>

          {NAV_GROUPS.map((group) => {
            const items = visible.filter((item) => item.group === group);
            if (items.length === 0) return null;
            return (
              <div className="settings-nav-group" key={group}>
                {needle ? null : <p className="settings-nav-label">{group}</p>}
                {items.map((item) => (
                  <button
                    key={item.id}
                    type="button"
                    data-section={item.id}
                    className={tab === item.id ? "is-active" : ""}
                    aria-current={tab === item.id ? "page" : undefined}
                    onClick={() => setTab(item.id)}
                  >
                    <Icon name={item.icon} size={16} className="settings-nav-icon" />
                    {item.label}
                  </button>
                ))}
              </div>
            );
          })}

          {visible.length === 0 ? (
            <p className="settings-nav-empty">Nothing matches “{query.trim()}”.</p>
          ) : null}
        </nav>

        <div className="settings-body">
          <header className="settings-body-head">
            <Icon name={active.icon} size={22} className="settings-body-icon" />
            <div className="settings-body-titles">
              <h2>{active.label}</h2>
              <p>{active.blurb}</p>
            </div>
          </header>

          <Suspense fallback={<Loading label="Loading panel" variant="rows" />}>
          {tab === "general" ? (
            <>
              <Card title="Appearance">
                <div className="settings-block">
                  <div className="settings-block-copy">
                    <h3>Accent colour</h3>
                    <p>Carries through buttons, focus rings and progress bars.</p>
                  </div>
                  <div className="accent-row">
                    {ACCENTS.map((accent) => (
                      <button
                        key={accent.id}
                        type="button"
                        className={`accent-option accent-${accent.id}${
                          settings.accent === accent.id ? " is-active" : ""
                        }`}
                        onClick={() => update({ accent: accent.id })}
                        aria-pressed={settings.accent === accent.id}
                      >
                        <span className="accent-dot">
                          {settings.accent === accent.id ? <Icon name="check" size={14} /> : null}
                        </span>
                        {accent.label}
                      </button>
                    ))}
                  </div>
                </div>

                <Row
                  title="Reduce motion"
                  description="Skip hover scaling and row animation."
                  control={
                    <Toggle
                      checked={settings.reduceMotion}
                      onChange={(value) => update({ reduceMotion: value })}
                      label="Reduce motion"
                    />
                  }
                />
                <Row
                  title="Home rows"
                  description="How many catalog rows appear on Home."
                  control={
                    <Range
                      label="Home rows"
                      min={2}
                      max={16}
                      step={1}
                      value={settings.homeRowsLimit}
                      onChange={(value) => update({ homeRowsLimit: value })}
                    />
                  }
                />
                <Row
                  title="Interface zoom"
                  description="Scales the whole interface. 100% is the default size."
                  control={
                    <Range
                      label="Interface zoom"
                      min={75}
                      max={175}
                      step={25}
                      value={settings.interfaceZoom}
                      suffix="%"
                      onChange={(value) => update({ interfaceZoom: value })}
                    />
                  }
                />
              </Card>
            </>
          ) : null}

          {tab === "player" ? (
            <>
              <Card
                title="Subtitles"
                description="Preferred languages, in order. Set subtitles to None to start with them off."
              >
                <div className="field-grid settings-fields">
                  <LanguageSelect
                    label="Audio language"
                    value={settings.audioLanguage}
                    onChange={(value) => update({ audioLanguage: value })}
                  />
                  <LanguageSelect
                    label="Subtitle language"
                    value={settings.subtitleLanguage}
                    allowNone
                    onChange={(value) => update({ subtitleLanguage: value })}
                  />
                  <LanguageSelect
                    label="Second subtitle language"
                    value={settings.subtitleLanguage2}
                    allowNone
                    onChange={(value) => update({ subtitleLanguage2: value })}
                  />
                </div>
              </Card>
            </>
          ) : null}

          {tab === "content" ? <ContentSection /> : null}

          {tab === "playback" ? (
            <>
              <Card title="Behaviour">
                <Row
                  title="Hardware decoding"
                  description="Let mpv pick the fastest safe decoder."
                  control={
                    <Toggle
                      checked={settings.hardwareDecoding}
                      onChange={(value) => update({ hardwareDecoding: value })}
                      label="Hardware decoding"
                    />
                  }
                />
                <Row
                  title="Resume playback"
                  description="Continue from where you stopped, per episode."
                  control={
                    <Toggle
                      checked={settings.autoResume}
                      onChange={(value) => update({ autoResume: value })}
                      label="Resume playback"
                    />
                  }
                />
                <Row
                  title="Track progress"
                  description="Keep a Continue Watching row and mark finished titles."
                  control={
                    <Toggle
                      checked={settings.trackProgress}
                      onChange={(value) => update({ trackProgress: value })}
                      label="Track progress"
                    />
                  }
                />
                <Row
                  title="Preferred quality"
                  description="Try this quality first. Auto takes the best-ranked source."
                  control={
                    <Segmented
                      label="Preferred quality"
                      value={settings.preferredQuality}
                      options={QUALITY}
                      onChange={(value) => update({ preferredQuality: value })}
                    />
                  }
                />
                <Row
                  title="Source order"
                  description="Biggest first puts the largest file from every addon at the top of the source list."
                  control={
                    <Segmented
                      label="Source order"
                      value={settings.sourceSort === "addon" ? "addon" : "size"}
                      options={SOURCE_SORT}
                      onChange={(value) => update({ sourceSort: value })}
                    />
                  }
                />
                <Row
                  title="Skip step"
                  description="Seconds moved by the skip buttons and arrow keys."
                  control={
                    <Range
                      label="Skip step"
                      min={5}
                      max={60}
                      step={5}
                      value={settings.seekStep}
                      suffix="s"
                      onChange={(value) => update({ seekStep: value })}
                    />
                  }
                />
              </Card>

              <Card
                title="Memory buffer"
                description="How much of the stream stays in RAM ahead of and behind the playhead. Nothing is written to disk."
              >
                <Row
                  title="Forward buffer"
                  description="Read ahead so a slow source does not stall playback."
                  control={
                    <BufferField
                      label="Forward buffer"
                      value={settings.bufferForwardValue}
                      unit={settings.bufferForwardUnit}
                      onChange={(value, unit) =>
                        update({ bufferForwardValue: value, bufferForwardUnit: unit })
                      }
                    />
                  }
                />
                <Row
                  title="Backward buffer"
                  description="Keep recent data in memory so stepping back is instant."
                  control={
                    <BufferField
                      label="Backward buffer"
                      value={settings.bufferBackwardValue}
                      unit={settings.bufferBackwardUnit}
                      onChange={(value, unit) =>
                        update({ bufferBackwardValue: value, bufferBackwardUnit: unit })
                      }
                    />
                  }
                />
                <p className="settings-note">
                  <Icon name="info" size={14} />
                  <span>
                    mpv only caps the back buffer in bytes, so a time value there is read as 1 MB
                    per second.
                  </span>
                </p>
              </Card>

              <Card
                title="Try the player"
                description="Play a local video to confirm mpv, hardware decoding and progress tracking work."
              >
                <Button icon="film" onClick={() => void playLocalFile()}>
                  Open a video file
                </Button>
              </Card>
            </>
          ) : null}

          {tab === "integrations" ? (
            <>
              <Card
                title="TMDB"
                description="Discovery rows, richer artwork, cast and trailers. Built in; your own key overrides it and stays local."
              >
                <form
                  className="field-row settings-path"
                  onSubmit={async (event) => {
                    event.preventDefault();
                    const key = tmdbKey.trim();
                    const unchanged = key === (settings?.tmdbApiKey ?? "");
                    if (unchanged) return;
                    if (
                      key &&
                      !(/^[a-f0-9]{32}$/i.test(key) ||
                        /^eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$/.test(key))
                    ) {
                      notify(
                        "That does not look like a TMDB key (32 hex chars, or a v4 read token).",
                        "error",
                      );
                      return;
                    }
                    if (!(await update({ tmdbApiKey: key }))) return;
                    notify(key ? "TMDB key saved" : "TMDB key removed", "success");
                  }}
                >
                  <label className="field">
                    <span>API key (optional)</span>
                    <input
                      type="password"
                      value={tmdbKey}
                      onChange={(event) => setTmdbKey(event.target.value)}
                      placeholder="Leave blank to use the built-in catalog"
                      aria-label="TMDB API key, optional"
                      autoComplete="off"
                      spellCheck={false}
                    />
                  </label>
                  <Button
                    variant="primary"
                    type="submit"
                    disabled={tmdbKey.trim() === (settings?.tmdbApiKey ?? "")}
                  >
                    Save
                  </Button>
                </form>
                <p className="settings-note">
                  <Icon name="info" size={14} />
                  <span>
                    Get a free key at{" "}
                    <button
                      type="button"
                      className="link-button"
                      onClick={() => openLink("https://www.themoviedb.org/settings/api")}
                    >
                      themoviedb.org
                    </button>
                    . This product uses the TMDB API but is not endorsed or certified by TMDB.
                  </span>
                </p>
              </Card>

              <Card
                title="Trakt"
                description="Watched flags, episode history and resume points move both ways through your own Trakt API app."
              >
                <div className="settings-embed">
                  <TraktView />
                </div>
              </Card>

              <Card
                title="Debrid"
                description="A debrid account turns a cached torrent into a direct HTTPS link, so playback starts without waiting on peers."
              >
                <div className="settings-embed">
                  <DebridView />
                </div>
              </Card>
            </>
          ) : null}

          {tab === "sync" ? (
            <>
              <NuvioSync />
              <StremioSync />
            </>
          ) : null}

          {tab === "servers" ? <MediaServers /> : null}

          {tab === "addons" ? <AddonsPanel /> : null}

          {tab === "update" ? <Updates /> : null}

          {tab === "privacy" ? <PrivacyPanel /> : null}

          {tab === "developer" ? (
            <Card
              title="First run"
              description="Replays the onboarding screens over the app. Nothing is saved, no account is contacted and no player download starts."
            >
              <Button
                variant="primary"
                onClick={() =>
                  window.dispatchEvent(new Event("duvy:preview-onboarding"))
                }
              >
                Preview onboarding
              </Button>
            </Card>
          ) : null}
          </Suspense>
        </div>
      </div>
    </div>
  );
}
