# Duvy UI inventory

Source of truth for rebuilding the Duvy desktop media app UI in Rune.
Compiled from `src/styles.css`, `src/components/player/player.css`, the shell
components (`App.tsx`, `Shell.tsx`, `ui.tsx`, `media.tsx`, `StreamDrawer.tsx`,
`TitleBar.tsx`, `Confirm.tsx`, `Consent.tsx`, `AppMenu.tsx`, `UpdatePrompt.tsx`),
the player HUD (`player/hud.ts`, `views/Player.tsx`) and every view under
`src/views/` including `src/views/settings/`.

Conventions:
- The app is a frameless Tauri 2 desktop window, React 19 + Vite, rendered inside
  WebView2. The shell owns the viewport; the document never scrolls.
- All sizes below are the literal CSS values. `rem` assumes the browser default
  `16px` root (the player uses `rem` heavily, the shell mostly `px`).
- `var(--x)` means the value comes from the `:root` token block in section 1.
- The UI is dark-only. There is no light theme.

---

## 1. Design tokens

### 1.1 Core palette (`:root` in `src/styles.css`)

| Token | Value | Use |
|---|---|---|
| `--bg` | `#050505` | Page base, html/body background |
| `--bg-2` | `#0a0a0a` | Secondary base (log panel, player backdrop) |
| `--surface` | `#101010` | Settings groups, addon cards, consent card |
| `--surface-2` | `#171717` | Poster fallbacks, select options, preview bar |
| `--line` | `rgba(255, 255, 255, 0.08)` | Default hairline |
| `--line-strong` | `rgba(255, 255, 255, 0.16)` | Stronger border (badges, update card, Trakt code) |
| `--text` | `#ffffff` | Primary ink |
| `--muted` | `#b3b3b3` | Secondary copy |
| `--faint` | `#8a8a8a` | Tertiary copy, metadata, disabled tone |
| `--accent` | `#f2f2f2` | Accent, default (near-white "ink") |
| `--accent-ink` | `#050505` | Text on accent fill |
| `--good` | `#74c69d` | Success, connected, cached, seed dot |
| `--warn` | `#f0a53a` | Warning |
| `--danger` | `#e5484d` | Error, destructive |

### 1.2 Accent themes (`:root[data-accent="..."]`)

Set on `<html>` from `settings.accent` (`document.documentElement.dataset.accent`).
The Settings UI offers four accents (`ACCENTS` in `Settings.tsx`), each with a
matching swatch class `.accent-<id>` (`--swatch`).

| Theme | `--accent` | `--accent-ink` | Swatch |
|---|---|---|---|
| (default, no attribute) | `#f2f2f2` | `#050505` | - |
| `ember` | `#f0a53a` | `#1f1205` | `#f0a53a` |
| `violet` | `#b3a4f0` | `#150f24` | `#b3a4f0` |
| `mint` | `#7fd6ac` | `#06170f` | `#7fd6ac` |
| `rose` | `#f1879a` | `#22090e` | `#f1879a` |

The browser preview mock defaults to `ember`. Accent is used for focus rings,
active icons, progress rails, chips, toggles, selection, the locked/episode
play badges, and player highlights - never as a large saturated slab.

Other accent-adjacent values:
- `::selection` background `color-mix(in srgb, var(--accent) 34%, transparent)`.
- Focus ring: `outline: 2px solid var(--accent); outline-offset: 2px`.
- `accent-color: var(--accent)` on `html` (native inputs).

### 1.3 Typography

One family only: Inter, self-hosted WOFF2 (`src/assets/inter-latin*.woff2`),
variable weight `100 900`.

```
--sans: "Inter", sans-serif;
--display: var(--sans);
```

Base: `body` 16px / line-height 1.5, `text-rendering: optimizeLegibility`,
`font-variant-numeric: tabular-nums`, user-select none (text inputs re-enable it).
Headings: `font-weight: 700`, `letter-spacing: -0.028em`, `line-height: 1.1`,
`text-wrap: balance`, `overflow-wrap: anywhere`.

| Element / class | Size | Weight | Letter-spacing | Line-height |
|---|---|---|---|---|
| `h1` | 3rem | 700 | -0.028em | 1.05 |
| `h2` | 1.25rem | 600 | -0.012em | 1.1 |
| `h3` | 1rem | 600 | -0.006em | 1.1 |
| `.hero-title` | `clamp(2.25rem, 4vw, 3.75rem)` | 700 | -0.03em | 1.02 |
| `.detail-title` | `clamp(2.25rem, 4vw, 3.75rem)` | 700 | -0.028em | 1.04 |
| `.search-title` | 2.25rem | 700 | inherited | inherited |
| `.person-sidebar h1` | `clamp(1.9rem, 2.6vw, 2.4rem)` | 700 | -0.03em | 1.15 |
| `.settings-head h1` | `clamp(1.75rem, 2.4vw, 2.1rem)` | 650 | -0.02em | - |
| `.settings-body-titles h2` | 1.35rem | 650 | -0.02em | 1.15 |
| `.detail-section h2`, `.detail-page .row-head h2` | `clamp(1.3rem, 1.5vw, 1.5rem)` | 700 | -0.02em | - |
| `.row-head h2` | 1.25rem | 600 | -0.012em | - |
| `.empty-state h3` | 1.5rem | 600 | - | - |
| `.wordmark` | 1.35rem | 700 | -0.03em | - |
| `.dock-item` | 16px | 500 (600 active) | -0.01em | - |
| `.page-tabs button` | 15px | 600 | 0.01em | - |
| `.segmented button` | 12.5px | 600 | - | - |
| `.chip` | 12.5px | 600 | - | - |
| `.badge` | 10.5px | 600 | - | 1.5 |
| `.pill` | 11.5px | 400 | - | - |
| `.now-playing` | 12px | 600 | - | - |
| `.page-sub` | 13px | 400 | - | - |
| `.poster-name` | 15px | 600 | - | 1.35 |
| `.poster-sub` | 13px | 400 | - | - |
| `.continue-name` | 0.875rem | 600 | - | 1.3 |
| `.continue-sub` | 0.75rem | 400 | - | - |
| `.hero-meta` | 16px | 500 | - | - |
| `.hero-overview` | 18px | 500 | - | 1.55 |
| `.detail-meta` | 13.5px | 400 | - | - |
| `.detail-overview` | 14.5px | 400 | - | 1.65 |
| `.episode-title` | 16px | 700 | - | 1.3 |
| `.episode-num` | 11px | 600 | - | - |
| `.episode-overview` | 12.5px | 400 | - | 1.5 |
| `.cast-name` | 14px | 500 | - | 1.35 |
| `.cast-role` | 12.5px | 400 | - | 1.35 |
| `.settings-nav-label` | 11px | 600 | 0.05em | - |
| `.settings-nav button` | 13.5px | 500 | - | - |
| `.settings-row h3` | 13.5px | 600 | - | 1.35 |
| `.settings-row p` | 12.5px | 400 | - | 1.55 |
| `.settings-hint` | 12.5px | 400 | - | 1.6 |
| `.field > span` | 11.5px | 600 | - | - |
| `.field input/select` | 13.5px | 400 | - | - |
| `.addon-title h3` | 14.5px | 650 | -0.005em | - |
| `.stream-group-title` | 10.5px | 700 | 0.09em, uppercase | 1.4 |
| `.toast` | 12.5px | 400 | - | - |
| `.ctx-item` | 13.5px | 400 | - | 1.3 |
| `.footer-mark` | 1.15rem | 700 | -0.02em | - |
| `.footer-note` | 12px | 400 | - | 1.6 |

### 1.4 Radii

```
--radius-lg: 16px;
--radius: 12px;
--radius-sm: 8px;
--pill: 999px;
```

Common overrides: drawer 18px; player overlay 12px; player side sheet 18px
(top-left/bottom-left only); context menu 10px; settings group 16px; addon card
14px; install card 16px; poster frame 12px; poster-hover cards inherit 12px.

### 1.5 Spacing / layout

```
--pad: clamp(24px, 4vw, 64px);   // page gutter (32px <=1280, 18px <=780)
--page-max: 1440px;             // detail shell, person page
--nav-h: 88px;                 // 68px <=780
```

- `.page` padding: `calc(var(--nav-h) + 40px) var(--pad) 96px`.
- `.home-body` padding: `calc(var(--nav-h) + 24px) var(--pad) 0`; with a hero
  above it `padding-top: 32px`.
- `.row` margin-bottom 48px; `.row-head` margin-bottom 14px.
- `.row-scroller` gap 16px, padding `8px 4px 16px`, `margin-inline: -4px`.
- `.grid` gap `28px 16px`; `grid-template-columns: repeat(auto-fill, minmax(158px, 1fr))`
  (142px / `24px 14px` <=1024).
- `.settings-page` max-width 1180px; `.settings-layout` `240px minmax(0,1fr)` with
  `gap: clamp(28px, 3.5vw, 48px)`; `.settings-body` max-width 760px.
- `.settings-group` padding `22px 24px` (18px 16px <=720), margin-bottom 16px.
- `.settings-row` `grid-template-columns: minmax(0,1fr) 280px`, gap `20px 28px`,
  padding `16px 0`; collapses to one column <=720.
- `.detail-page` `--detail-gap: clamp(20px, 2.2vw, 36px)`, padding bottom
  `clamp(64px, 9vh, 108px)`; `.detail-shell` max-width `--page-max`, centered,
  `padding-inline: var(--pad)`.
- `.person-layout` `minmax(0,300px) minmax(0,1fr)`, gap `clamp(28px,3vw,52px)`.
- `.hero-body` max-width 42rem, padding `96px var(--pad) 72px`.
- `.drawer-root` padding `clamp(12px, 2vh, 22px) clamp(12px, 2vw, 22px)`.
- `.toasts` right/bottom 22px, max-width 380px.
- `.site-footer` padding `32px var(--pad) 40px`.

### 1.6 Glass material

One dark glass material across the app (dock pill, tabs, buttons, drawer, toast,
update card, player panels):

```
--glass-filter: blur(20px) saturate(1.1);
--glass-filter-lg: blur(28px) saturate(1.05);
--glass-fill: rgba(20, 22, 26, 0.58);
--glass-fill-strong: rgba(18, 20, 24, 0.7);
--glass-fill-soft: rgba(255, 255, 255, 0.04);
--glass-fill-hover: rgba(255, 255, 255, 0.08);
--glass-fill-active: rgba(255, 255, 255, 0.12);
--glass-well: rgba(255, 255, 255, 0.05);
--glass-inset: inset 0 1px 2px rgba(0, 0, 0, 0.18);
--glass-edge: rgba(255, 255, 255, 0.14);
--glass-edge-soft: rgba(255, 255, 255, 0.08);
--glass-spec: rgba(255, 255, 255, 0.14);
--glass-dispersion: rgba(255, 255, 255, 0.08);
--glass-rim-lr:
  inset 1px 0 0 rgba(255, 255, 255, 0.04),
  inset -1px 0 0 rgba(255, 255, 255, 0.04);
--glass-glow: inset 0 0 12px rgba(255, 255, 255, 0.03);
--glass-shadow:
  var(--glass-rim-lr), var(--glass-glow), 0 1px 2px rgba(0, 0, 0, 0.12);
--glass-wash:
  linear-gradient(to bottom,
    rgba(255,255,255,0.05) 0%,
    rgba(255,255,255,0.012) 46%,
    rgba(255,255,255,0.02) 100%);
```

Ambient substrate behind pages (so the blur has something to sample):

```
--glass-substrate:
  radial-gradient(120% 90% at 10% -10%,
    color-mix(in srgb, var(--accent) 6%, transparent) 0%, transparent 58%),
  radial-gradient(90% 70% at 96% 2%, rgba(150,160,180,0.05) 0%, transparent 62%);
--glass-substrate-grain: var(--glass-grain), var(--glass-substrate);
```

`--glass-grain` is an inline SVG fractal-noise tile (180x180, opacity 0.05).

Fallback: when `backdrop-filter` is unsupported, drawer/toast/detail action
buttons/onboarding preview drop the blur and use `rgba(16,16,19,0.9)`.

### 1.7 Shadows

- Dock pill: `inset 0 1px 0 rgba(255,255,255,0.18), inset 0 -1px 0 rgba(0,0,0,0.06)`.
- Context menu: `0 3px 10px rgba(0,0,0,0.45)`.
- Addon picker menu: `0 18px 40px rgba(0,0,0,0.55)`.
- Stream drawer: `inset 0 1px 0 rgba(255,255,255,0.08), 0 24px 60px rgba(0,0,0,0.5)`.
- Update card: `inset 0 1px 0 var(--glass-spec), var(--glass-shadow)`.
- Hero play circle: `0 8px 24px rgba(0,0,0,0.32)` (hover `0 10px 30px rgba(0,0,0,0.42)`).
- Poster hover logo/title text-shadow: `0 1px 6px rgba(0,0,0,0.55)`.
- Player panels: `--pv-glass-shadow: inset 0 1px 0 rgba(255,255,255,0.12), 0 1px 2px rgba(0,0,0,0.12)`.
- Player next-up art: `0 20px 48px -20px rgba(0,0,0,0.9), 0 0 0 1px rgba(255,255,255,0.09)`.
- Accent dot (settings): `inset 0 0 0 1px rgba(0,0,0,0.18), 0 0 0 1px rgba(255,255,255,0.08)`;
  active adds `0 0 0 2px var(--surface), 0 0 0 4px var(--swatch)`.

### 1.8 Motion

```
--ease: cubic-bezier(0.22, 0.68, 0.32, 1);
```

Documented transitions:
- Buttons/icon buttons/chips/segmented: `0.15s var(--ease)` on color, background,
  border.
- Dock pill: `left 0.34s cubic-bezier(0.22, 1, 0.36, 1)`, same for width, opacity
  `0.2s`.
- Settings nav marker: `top 0.28s cubic-bezier(0.22, 1, 0.36, 1)`, height same,
  opacity `0.2s`.
- Poster card lift: `transform 0.5s ease-out` (scale 1.05 on hover/focus).
- Poster image dim: `filter 0.3s var(--ease)`.
- Continue card lift: `transform 0.5s ease-out`; veil `opacity 0.5s ease-out`.
- Row arrows: `opacity 0.18s var(--ease), visibility 0.18s`.
- Drawer: backdrop `fade-in 0.18s`; panel `drawer-in 0.22s` from
  `translateX(22px)` + opacity 0.
- Picker menu: `picker-in 0.14s` from opacity 0 / `translateY(-4px)`.
- Context menu: `ctx-in 0.12s` from `translateY(3px) scale(0.985)` (transform only).
- Toasts/panels: as listed in component sections.
- Hero crossfade `hero-fade 0.6s ease-out`; hero copy `hero-enter 0.32s`.
- Player overlay `pv-rise 0.16s` (translateY(8px) + opacity .7 to 1), side sheet
  `pv-sheet 0.18s` (translateX(16px)).
- Player chrome: `opacity 0.2s ease, transform 0.2s var(--ease)`; hidden chrome
  also sets `visibility: hidden` after the fade.
- Parental guide rows: staggered by `--row` index, 90ms + 70ms per row.

Reduced motion:
- `:root[data-motion="reduced"] *` and `@media (prefers-reduced-motion: reduce)`
  force `animation-duration: 0.001ms`, one iteration, transition 0.001ms, scroll
  auto.
- The player additionally removes all animations/transitions under reduced
  motion.
- Hero dot fill falls back to a full bar with no animation.

### 1.9 Breakpoints

Shell/page:
- `1600px`: now-playing chip max-width 150px.
- `1400px`: now-playing max-width 96px.
- `1280px`: `--pad: 32px`; poster 158px; wide poster 286px; continue 262px.
- `1180px`: topbar pills hidden.
- `1024px`: grid min 142px; settings layout becomes one column, nav horizontal
  scrolling row, search fixed 168px, nav labels hidden; field grid one column.
- `900px`: person layout one column.
- `780px`: `--nav-h: 68px`, `--pad: 18px`; main gets bottom padding 60px; hero
  becomes 460px column; poster 132px; continue 236px; toasts span bottom.
- `720px`: settings rows single column; settings group padding 18/16.
- `640px`: dock drops to its own row (`top: calc(var(--nav-h) - 14px)`), page top
  padding `+54px`, topbar scrim 132px.
- `560px`: detail hero padding/type reductions.
- `520px`: stream drawer full-screen.

Player: `1000px` (timeline spacing, up-next/corner), `860px` (rails stack),
`640px` (overlay padding, keys one column), `520px` (side sheet square edges).

---

## 2. Component inventory

### 2.1 Shell

**`.app` / `.shell` / `.main` / `.view`**
- `.app`: flex column, `height: 100vh`, overflow hidden.
- `.shell`: flex row, `flex: 1`, `min-height: 0`, overflow hidden.
- `.main`: relative, flex 1, `min-width: 0`, height 100%.
- `.view`: the only vertical scroller (`height: 100%`, `overflow-y: auto`,
  `overflow-x: clip`, `scroll-behavior: smooth`, scrollbar hidden via
  `scrollbar-width: none` + zero-width webkit bar). Background `--bg`.

**`.topbar`** (`TopBar` in `Shell.tsx`)
- Absolute `inset: 0 0 auto`, z-index 25, flex, `align-items: flex-start`,
  `justify-content: space-between`, gap 16px, padding `24px 16px 0 48px`.
- `::before` scrim: 116px tall gradient from `rgba(5,5,5,0.92)` to transparent
  (stops 0%, 46% `.86`, 72% `.42`, 100% 0), `z-index: -1`, pointer-events none.
- `.topbar-detail`: `padding-inline: 48px 16px` on the Details route.
- Left: optional back `IconButton` (`.icon-btn`, forced 40x40 in the topbar) and
  the `.wordmark` text button "Duvy".
- Center: `.dock` nav.
- Right: optional "No addons" pill, `NowPlaying`, `WindowControls`.

**`.dock`**
- Absolute, `left/right: 0`, `top: 16px`, `margin-inline: auto`,
  `width: max-content`, flex, gap 4px. Bare bar: no background of its own.
- `.dock-item`: inline-flex, height 42px, padding `0 18px`, pill radius, no
  border/background, `rgba(255,255,255,0.85)` text, 16px/500, -0.01em,
  `text-shadow: 0 1px 8px rgba(0,0,0,0.28)`. Hover/active text `#fff`; active
  weight 600. Pressed background `rgba(255,255,255,0.12)`.
- `.dock-pill`: absolutely positioned sliding highlight, `left/width` driven by
  JS measurement of the active item, pill radius, `rgba(255,255,255,0.1)` fill,
  1px `rgba(255,255,255,0.24)` border, `backdrop-filter: blur(12px) saturate(1.2)`,
  inset top/bottom highlights, `will-change: left, width`, transitions described
  above. `.is-hidden` when no section is active.
- Items: Home, Search, Library, Settings (labels only, no icons in the dock).
  Active mapping: Home stays lit for details/person; Library for watched.

**`.topbar-right`**
- Flex, gap 12px, `flex: 0 0 auto`.
- `.pill`: inline-flex, gap 6px, 11.5px, `--faint`, nowrap. `.pill-warn` uses
  `--accent`. `button.pill` has no chrome; hover text.
- `.now-playing`: chip with a 6px accent dot and an ellipsised title, max-width
  210px (150/96 at breakpoints), 12px/600. Hover accent.

**Window chrome** (`TitleBar.tsx`)
- `.win-bar`: flex, gap 10px, `align-items: center`.
- `.win-btn`: 40x40 grid center, radius 8px, no border/background,
  `rgba(255,255,255,0.6)` glyph; hover `rgba(255,255,255,0.1)` background and
  0.96 text; close hover `--danger`. SVG 17x17, `stroke-width: 1.25`, round caps.
- `.win-btn-frame` variants draw minimise/maximise/close glyphs in a 10x10
  viewBox.
- `.resize-edge`: fixed invisible 4px strips on each edge (10px corners) with
  matching cursors; hidden in fullscreen.

### 2.2 Typography / page scaffolding

- `.page`: base screen wrapper with the standard padding.
- `.page-head`: flex, `align-items: flex-end`, space-between, gap 24, wrap,
  margin-bottom 30.
- `.page-sub`: 13px `--faint`, max 70ch.
- `.page-note`: footer note with `info` icon, top hairline, 12px faint, max 80ch.
- `.page-tabs`: pill container (`--glass-wash` + `--glass-fill-soft`, inset
  edges) with 4px padding, buttons `9px 22px`, 15px/600; active gets
  `--glass-fill-hover` + inset edges. Used for Library/Watched.
- `.notice`: inline info strip, radius 12px, padding 11x14, glass-wash over
  accent 9%, inset edges, 12.5px muted; icon accent.

### 2.3 Buttons and icon buttons

**`.btn`** (`Button` in `ui.tsx`)
- inline-flex center, gap 9px, padding `12px 24px`, pill radius, transparent
  1px border, 14px/600, line-height 1.2, nowrap; transitions 0.15s.
- Disabled opacity .45 (primary has its own rule below).
- `.btn-primary`: white background, `#0a0a0a` text. Hover `rgba(255,255,255,0.82)`.
  Disabled: opacity 1, glass-soft surface, faint text, inset soft edge.
- `.btn-soft`: glass wash + soft fill, text, inset top/edge shadows. Hover fill
  hover.
- `.btn-ghost`: `--glass-edge` border, soft fill, top inner highlight; hover
  accent border and accent text.
- `.btn-danger`: danger-toned border (45%), danger text; hover danger 14% fill.
- `.btn-text`: only 6px inline padding, no border/background, muted; hover text.
- `.btn-full`: width 100%.
- Pressed: `filter: brightness(0.94)`.

**`.icon-btn`** (`IconButton`)
- 34x34 inline-grid center, transparent border, radius 8px, muted; hover text +
  glass hover fill with inset edges; disabled opacity .4; `.is-active` accent;
  `.danger` faint with danger hover. Invisible hit area `::after { inset: -7px }`.

**`.hero-icon-btn`**: 50x50 glass circle, 1px `rgba(255,255,255,0.16)` border,
`rgba(255,255,255,0.1)` fill, blur(20px) saturate(1.5), white icon; hover fill
.18 / border .28; active scale .96.

### 2.4 Form controls

- `.toggle` + `.toggle-knob` (`Toggle`): 42x24 pill, 3px padding, soft edge,
  well fill, inset shadow; knob 16px circle muted; `.is-on` accent fill and knob
  translated 18px in `--accent-ink`; disabled .45.
- `.segmented`: pill, 3px padding, `rgba(255,255,255,0.04)` fill, 1px .06 border;
  buttons `7px 15px`, 12.5px/600, `rgba(255,255,255,0.62)`; active white text on
  `rgba(255,255,255,0.09)` with top inset. Settings variant: `7px 13px`, 12px.
- `.chip`: pill, `7px 14px`, soft glass edge/fill, top highlight, 12.5px/600
  muted; inner `span` 10.5px faint. Hover text; `.is-active` accent text with
  62% accent border.
- `.field`: column, gap 6; label 11.5px/600 faint.
- `.field input/select`, `.field-row input`, `.install-form input`:
  `rgba(255,255,255,0.04)` fill, 1px `rgba(255,255,255,0.08)` border, radius 10,
  padding `9px 12px`, 13.5px; focus accent border 60%, fill .06.
- `.field select`: appearance none, custom chevron SVG (`#919191`, 1.4 stroke),
  right 10px center.
- `.buffer-field`: 132px pill-ish box (radius 10) holding a number input, a `/`
  separator and a unit select; focus-within accent border.
- `input[type="range"]`: 150x20, custom webkit track 4px with accent fill to
  `--fill` then white .14; thumb 14px white circle with `0 1px 3px` shadow.
  `.range-wrap` flex gap 14, output 44px min-width, 13px/600 tabular.
- `.search-page-form`: 48px pill, padding 0 20, `rgba(255,255,255,0.05)` fill,
  1px .1 border, blur(24px); input 16px; focus-within fill .08 and text color.
- `.search-clear`: 26px circle, soft glass fill, inset edge; hover fill hover.
- `.search-key`: 22px min-width kbd, 5px radius, soft fill, inset edge, 11px/600.
- `.settings-search`: 40px tall, radius 12, surface fill, 1px .07 border, faint;
  focus-within accent border 55% + 2px accent 30% ring; input 12.5px.
- `.link-button`: bare button, accent text, underlined with 40% accent
  decoration, offset 2px.

### 2.5 Feedback

- `.badge`: pill, `2px 8px`, 10.5px/600, `--line-strong` border, muted.
  Variants: `badge-accent` (accent), `badge-good` (good), `badge-warn` (warn),
  `badge-neutral` (no padding/border). Badge containing `.imdb-mark` loses its
  capsule: gap 5, no padding/border, white text.
- `.spinner`: 22px, 2px `--line-strong` ring, accent top, 0.8s linear spin.
  `.spinner-wrap`: centered flex, gap 12, padding 30 0, 14px/600.
- `.empty-state`: centered column, gap 12, padding `88px 24px`, text-center.
  `.empty-state-fill` min-height 100%. `.empty-icon` 26px faint. h3 1.5rem, p
  13px faint max 54ch, `.empty-actions` row gap 10 wrap margin-top 12.
- `.toast` (see 2.11).

### 2.6 Media cards

**`.row`** (`Row`)
- Section margin-bottom 48px.
- `.row-head`: flex between, gap 16, margin-bottom 14; h2 as above.
- `.row-head-right`: flex gap 12; `.row-detail` 12px faint.
- `.row-track`: relative.
- `.row-scroller`: horizontal flex, gap 16, overflow-x auto, hidden y, padding
  `8px 4px 16px`, `margin-inline: -4px`, `scroll-padding-inline: 4px`,
  `scroll-snap-type: x proximity`, hidden scrollbar, `cursor: grab`.
  `.is-dragging`: grabbing, no snap, no user-select.
- `.row-arrows`: absolute right 10px, vertically centered, hidden until
  `.row:hover` or `:focus-within`; each arrow a 44px circular icon button with
  `rgba(12,12,12,0.72)` fill, white icon, blur(10px); `.is-hidden` fades one out
  at the edge.

**`.poster-card`** (`PosterCard`)
- 200px wide (`flex: 0 0 200px`), `content-visibility: auto`,
  `contain-intrinsic-size: 200px 300px`, `transform-origin: center`,
  `transition: transform 0.5s ease-out`.
- Hover/focus-within: `scale(1.05)`, z-index 2.
- `.is-wide`: 320px. In `.grid`: width 100%.
- `.poster-frame`: `aspect-ratio: 2/3`, radius 12, `rgba(255,255,255,0.05)`
  background, overflow hidden, `isolation: isolate`, pointer cursor.
  Variants `is-poster` (2/3), `is-square` (1/1), `is-landscape` (16/9);
  `.is-wide` frame 16/9.
- Image: absolute inset 0, cover; hover/focus brightness 0.5, active 0.42.
- `.poster-fallback`: full-size grid center, 2rem/600 white .9 with 0.02em.
- `.poster-hover`: absolute overlay, centered column, gap 4, padding 16, text
  center, gradient `to bottom right rgba(255,255,255,0.1) -> transparent`,
  initially opacity 0 / translateY(16px), 0.3s; revealed on hover/focus.
- `.poster-hover-title`: 0.875rem/700 white, 2-line clamp, text shadow.
- `.poster-hover-logo`: max-width 100%, max-height 42%, drop shadow.
- `.poster-hover-meta`: 0.75rem/500 white .8, single-line ellipsis.
- `.poster-progress`: 3px bar bottom, black .55 track, white fill.
- `.poster-caption`: column gap 1, padding-top 9. Name 15/600, sub 13 faint,
  both ellipsised single line.

**`.continue-item`** (`ContinueCard`)
- 290px wide column, gap 10.
- `.continue-frame` relative; `.continue-card` 16/9 full-width button, radius 12,
  surface-2 background, overflow hidden, outline 2px transparent offset 4;
  hover/focus scale 1.05, focus-visible accent outline; image cover dimming to
  brightness .5 on hover.
- `.continue-veil`: gradient wash to bottom-right, opacity 0 -> 1.
- `.continue-air`: top-left pill-ish tag (radius 6), 4x8 padding, 0.6875rem/600
  white on black .72.
- `.continue-hover`: centered column, gap 2, padding 0 16, opacity 0 /
  translateY(16px) -> visible.
- `.continue-hover-name` 0.875/700 2-line clamp; `.continue-hover-logo`
  max-width 64%, max-height 34%; `.continue-hover-sub` 0.75rem white .8.
- `.continue-progress`: 3px bottom rail white .25, white fill.
- `.continue-more`: 30px circle top-right, black .55, white icon, hidden until
  card hover/focus-within.
- `.continue-caption`: name 0.875/600, sub 0.75 faint tabular.

**Hero** (`.hero`, `Hero`)
- min-height 85vh, bottom-left copy, `isolation: isolate`; `--hero-bleed: 180px`.
- `.hero-cross` absolute artwork layer extending `--hero-bleed` below, masked
  with a long multi-stop to transparent bottom; `.is-current` fades in 0.6s.
- `.hero-backdrop`: cover, `object-position: 50% 20%`, brightness .92.
- `.hero-scrim`: bottom 40% black fade + left-to-right 55% -> 0 + top 50% -> 0.
- `.hero-body`: max 42rem, left aligned.
- `.hero-enter`: column gap 24, entrance animation 0.32s translateY(12px).
- `.hero-title`: clamp size, 20ch max, text shadow `0 2px 30px rgba(0,0,0,.5)`.
- `.hero-logo`: max `min(560px, 82%)`, max-height `clamp(88px, 13vw, 192px)`,
  drop shadow `0 16px 24px rgba(0,0,0,.55)`.
- `.hero-copy`: column gap 24.
- `.hero-meta`: 16px/500 white, wrap, gap 12, drop shadow; items icon+text gap
  6; `.hero-sep` is a small bullet at 0.7em, 60% white.
- `.hero-overview`: 18px/500, 1.55, 36rem max, 3-line clamp, white, shadow.
- `.hero-actions`: flex gap 12 wrap; the primary play button is overridden to a
  50x50 white circle with 22px icon; hero icon buttons as above.
- `.hero-dots`: absolute right `clamp(24px,4.5vw,64px)`, bottom
  `clamp(32px,14vh,128px)`, gap 8. `.hero-dot` 28x20; track/hairline is a 20px
  tall line (inset 9px 0), white .28; active track .32 with a white fill that
  scales X 0 -> 1 over `--hero-slide` (9000ms) linearly. Paused state stops the
  animation. Reduced motion shows a full bar.

### 2.7 Overlays, menus, popovers

**Context menu** (`.ctx`, `ContextMenu`)
- Fixed, z 90, min-width 248, max-width 320, padding 8, radius 10, background
  `#0e0e0e`, 1px `rgba(255,255,255,0.12)` border, shadow, `transform-origin: top
  left`, `ctx-in 0.12s`.
- Positioned at pointer and clamped 8px inside the viewport.
- `.ctx-head`: padding `2px 8px 8px`, bottom hairline `rgba(255,255,255,0.09)`,
  margin-bottom 6.
- `.ctx-title`: 13px/650 white, single-line ellipsis.
- `.ctx-item`: full-width flex, gap 10, min-height 36, padding 8, radius 6,
  13.5px, `#ededed`, no background. Hover/focus `rgba(255,255,255,0.09)` white.
  `.is-primary` bold white with accent icon. Disabled `#8c8c8c`. `.ctx-gap`
  16px spacer when an action has no icon.

**Confirm dialog** (`.consent`, `.consent-card`, `ConfirmHost`)
- Fullscreen fixed backdrop `rgba(0,0,0,0.74)`, grid center, padding 24, z 120.
- Card `min(470px, 100%)`, padding `26px 26px 22px`, radius 16, `--line-strong`
  border, surface background. h2 19px, p 13.5px muted 1.55. Actions right-aligned
  gap 10, margin-top 20. Primary/danger + ghost buttons, focus-trapped.

**Toasts** (`.toasts`, `.toast`)
- Fixed right/bottom 22, z 90, column, gap 8, max-width 380.
- Toast: flex start, gap 9, padding `11px 13px`, radius 12, glass-strong fill +
  wash, blur, inset edge/dispersion and glass shadow, 12.5px.
- `.toast-copy` column gap 2; `.toast-detail` muted 0.94em; leading icon 16px
  muted; dismiss button faint.
- Tone variants: success border good 38% and good icon; error border danger 40%
  and danger icon.
- On the player route (`[data-video="true"]`) toasts move to `top: 76px` and lose
  blur (solid `rgba(14,14,17,0.92)`).

**Update card / prompt** (`.update-card`)
- Fixed left/bottom 22, z 95, width `min(360px, calc(100vw - 44px))`, padding
  `15px 16px 14px`, radius 16, line-strong border, glass-strong + wash, blur.
- Head: flex gap 8, accent download icon, h2 13.5/600 white.
- Copy 12.5px muted; meter 5px; bytes 12px faint; actions right gap 6.
- Close 26x26 top-right.

### 2.8 Library / Watched components

- `.library-cell`: relative, `content-visibility: auto`,
  `contain-intrinsic-size: 158px 237px`.
- `.library-remove`: 28px circle, absolute top/right 8, glass-strong, inset
  highlights, 15px, muted; hidden until cell hover/focus-visible; danger hover.
- `.watched-cell`: grid gap 8, `content-visibility: auto`,
  `contain-intrinsic-size: 158px 262px`.
- `.watched-meta`: 12px muted, 0.01em.
- Calendar: see section 3.

### 2.9 Details components

- `.season-tabs`: wrap flex gap 8 (chips).
- `.season-rail`: horizontal scroll, gap 12, margin `0 -6px 18px`, padding
  `2px 6px 6px`, hidden scrollbar.
- `.season-card`: 118px column gap 7, bare button.
- `.season-poster`: 2/3, radius 8, surface-2, 1px soft outline inset; active
  2px accent outline inset.
- `.season-name`: 12px faint 1.35; active white 600.
- `.episode-list`: horizontal snap rail, gap 16, `margin-inline: -4px`, padding
  `4px 4px 8px`, grab cursor, hidden bar.
- `.episode`: width `clamp(268px, 30vw, 420px)`, aspect `420/256`, radius 8,
  surface-2, snap start.
- `.episode-open`: full-card button, column end, padding 16, with bottom scrim
  (0% at 34%, .44 at 58%, .88 at 100%).
- `.episode-watch`: 30px circle top-right 10, border white .26, black .46 fill,
  opacity .55 -> 1 on hover; pressed state accent fill + accent-ink.
- `.episode-play`: 30px accent circle bottom-right, opacity 0 -> 1 on hover.
- `.episode-plate`: fallback still, centered 2.6rem light number in 16% white.
- `.episode-top`, `.episode-num`, `.episode-title`, `.episode-seen`,
  `.episode-overview`, `.episode-progress` (3px, accent fill) as in the type table.
- `.cast-grid`: horizontal rail, gap `clamp(14px,1.6vw,20px)`, grab cursor.
- `.cast-card`: 112px column centered gap 8; link variant is a bare button.
- `.cast-photo`: 100px circle, surface-2, 1px soft inset outline, centered.
- `.network-row`: wrap gap `18px 32px`; `.network` column gap 8 max 180px;
  logo height 38px contain; name 12.5px faint.
- `.trailer-card`: 260px column gap 6; thumb 16/9 radius 8 surface-2 inset
  outline; play overlay black .28 (hover .12); name 12.5/600 2-line clamp; year
  11.5 faint.
- `.detail-table`: max 760px; each row grid `minmax(140px,200px) minmax(0,1fr)`,
  gap 16, padding 11 0, bottom soft hairline, 13px; dt faint, dd muted.
- `.detail-source`: 11.5px faint.

### 2.10 Stream drawer (`.drawer-*`, `.stream-*`)

- `.drawer-root`: fixed inset 0, z 80, flex end/center, padding as above.
- `.drawer-backdrop`: absolute full, `rgba(3,3,4,0.56)`, fade-in.
- `.drawer`: relative, `min(440px, 100vw - 28px)` wide, `min(480px, 100vh - 32px)`
  tall, column, radius 18, 1px white .1 border, glass-wash + `rgba(15,15,18,.94)`,
  blur-lg, inset top highlight + `0 24px 60px rgba(0,0,0,.5)`, drawer-in.
  `--faint` is remapped to `--muted` inside.
- `.drawer-bar`: flex gap 8, padding `14px 14px 10px`.
- `.drawer-picker` (flex 1) + `.drawer-picker-btn` 44px tall, radius 10, white .07
  fill, .08 border, 14px/600; chevron rotated 90deg, flips to -90 when open.
- `.drawer-picker-menu`: absolute below, max-height `min(340px, 52vh)`, scroll,
  padding 5, radius 12, `#17171a`, 1px .12 border, shadow, picker-in.
- `.drawer-picker-option`: 40px min-height, flex between, radius 8, 13.5px white
  .82; hover/focus white .08 fill; active white 600. State area 11px white .46
  with count, spinner, or error icon; green dot 7px for selected.
- `.drawer-refresh`, `.drawer-close`: 34px circles, white .07 fill; hover .12.
  Refresh icon spins while loading.
- `.drawer-body`: scroll, padding `0 16px 16px`, thin scrollbar.
- `.stream-group + .stream-group`: margin-top 18.
- `.stream-group-title`: uppercase tracked 10.5px/700 white .46, margin
  `16px 2px 2px`.
- `.stream-group-error` (danger) / `.stream-group-note` (white .5): 11.5px.
- `.stream-row`: flex, margin `0 -8px`, padding `0 6px 0 8px`, radius 12; hover
  white .045 fill.
- `.stream-play`: flex-1 flex gap 12, padding 10 0, bare button; disabled .45.
- `.stream-quality-mark`: 46px min-width / 46px tall radius 12, gradient
  `150deg rgba(255,255,255,0.105) -> 0.04`, inset 1px .075 ring, 9px/750
  uppercase-ish tabular; `.is-short` 11px; `.is-cached` green-tinted ring/text.
- `.stream-copy`: column gap 3; title 13.5/650; detail 12px white .58 2-line
  clamp; meta row 10.5px white .55 gap `4px 8px`.
- `.stream-size`, `.stream-seeds` white .82 600; seed dot 5px good with 2px
  green ring; `.is-dead` faint, no ring.
- `.stream-badge`: 9px/700 uppercase tracked white .66 on white .08, radius 4.
- `.stream-langs`: 10.5px white .46 with 11px language icon.
- `.stream-action`: 32px circle, 1px .08 border, white .055 fill, icon white
  .72; row hover brightens.
- `.drawer-foot`: padding `12px 18px`, top soft hairline, soft fill, 11px faint.
- `.skeleton-card` + `.skeleton-line`: shimmering placeholder rows (8px lines,
  label 11px), 1.5s shimmer sweep.

### 2.11 Settings components

- `.settings-page`, `.settings-head`, `.settings-layout`, `.settings-nav`,
  `.settings-nav-marker`, `.settings-search`, `.settings-nav-group`,
  `.settings-nav-label`, `.settings-nav button`, `.settings-nav-icon`,
  `.settings-nav-empty`, `.settings-body`, `.settings-body-head`,
  `.settings-body-icon`, `.settings-body-titles` - values in section 1/3.
- `.settings-group`: tonal panel, radius 16, 1px white .06 border, surface fill,
  inset top highlight; h2 15px/650 -0.01em.
- `.settings-hint`: 12.5px white .58, 68ch max.
- `.settings-row`, `.settings-row-copy`, `.settings-control` - two-column row;
  the second child is justified to the end; single-column at <=720.
- `.settings-block`, `.settings-block-copy`.
- `.settings-note`: info note, 11.5px, radius 10, soft border/fill, icon faint.
- `.settings-callout`: 2-col grid, radius 12, soft border/fill; warn/danger tint
  variants; copy column gap 6.
- `.accent-row` + `.accent-option` + `.accent-dot`: 36px swatch circle with a
  check icon when active; active ring is surface then swatch.
- `.range-wrap` + range input.
- `.buffer-field`.
- `.field-grid`: auto-fit minmax(190px, 1fr), gap 16.
- `.field-row`: flex end wrap gap 12.
- `.log-view`: 280px max-height scroll, `#0a0a0a`, 11.5px, line-height 1.75,
  pre-wrap.
- `.update-meter`: 6px rail white .08, accent fill scaled X.
- `.settings-embed`: flattens embedded Trakt/Debrid pages (their `.page` padding,
  head and note are removed, group shells flattened).
- `.settings-log`: 320px scroll log panel, bg-2, line border.
- `.about-actions` row gap 9 wrap.

### 2.12 Addons

- `.install-card`: column gap 16, padding `22px 24px`, radius 16, surface,
  1px white .06 border, inset top highlight.
- `.install-copy h2` 15/650; p 12.5 white .58.
- `.install-form`: flex stretch wrap gap 10, max 640; input flex 1 1 260px,
  min-height 42; button min-height 42.
- `.install-quick`: row gap 12 wrap; span 11.5px white .55 max 46ch.
- `.form-error`: 12px danger, 70ch max.
- `.addon-list`: column gap 12.
- `.addon-card`: grid `48px minmax(0,1fr) auto`, gap 18, padding `18px 20px`,
  radius 14, surface, 1px white .06 border, inset top highlight.
  `is-off`: main/logo dim to 0.55 (controls stay full).
- `.addon-logo`: 48x48 grid center, 1.3rem/650 faint; img max 48px contain.
- `.addon-main`, `.addon-title` (baseline wrap gap `6px 9px`), h3 14.5/650,
  version 11px faint tabular, url 11px white .48 ellipsis, desc 12.5 muted 1.55
  72ch, tags row gap 6, count 11px white .48.
- `.addon-switch`: row gap 9 wrap margin-top 12; state 12.5px text, hint 11.5px
  white .46.
- `.addon-actions`: flex end gap 4 padding-top 2.

### 2.13 Onboarding

- `.onboarding`: full-height column scroller, padding
  `clamp(32px, 6vh, 72px) var(--pad)`, bg + substrate, `isolation: isolate`.
- `::after`: full grain overlay at 0.035 opacity (substrate grain, behind stage).
- `.ob-lamp`: absolute full, pointer-following radial gradient
  `40rem 32rem at x% y%, rgba(240,165,58,0.13), transparent 70%` (spring-smoothed).
- `.ob-stage`: `min(620px, 100%)`, centered, column, gap `clamp(26px,3.6vh,40px)`,
  no outline.
- `.ob-mark`: the Duvy mark SVG, `overflow: visible`, offset left by
  `-size * 0.2365` so the art aligns with the copy edge.
- `.ob-head`: column gap 18.
- `.ob-word`: `clamp(44px, 6vw, 66px)` -0.03em 1.02 (per-letter spans).
- `.ob-masthead`: row gap 10, 13.5/600 muted.
- `.ob-title`: `clamp(28px, 3.4vw, 38px)` -0.03em 1.08.
- `.ob-lede`: 15.5px 1.6 muted, 48ch max.
- `.ob-providers`: column gap 10.
- `.ob-provider`: full-width row between, padding `17px 20px`, radius 12,
  soft-edge border, glass wash + soft fill, inset top highlight; hover
  line-strong; pressed (`aria-pressed=true`) line-strong + hover fill; disabled
  .55 (signed-in stays lit: opacity 1, strong border, hover fill).
- `.ob-provider-name` 15/600; note 12.5 faint.
- `.ob-check`: accent check icon.
- `.ob-fields`: column gap 16, padding `0 20px 8px`.
- `.ob-actions`: row gap 20 wrap.
- `.ob-skip`: bare 13.5px faint text button.
- `.ob-error`: 13px danger, pre-line.
- `.ob-sync` spinner row.
- `.ob-preview`: fixed fullscreen overlay z 100, glass-strong + blur-lg, used by
  the dev onboarding preview over the live app.

### 2.14 Player components (`.pv-*`)

Player-local tokens on `.pv`:

```
--pv-panel: rgba(18, 20, 24, 0.62);
--pv-panel-2: rgba(18, 20, 24, 0.72);
--pv-glass-shadow: inset 0 1px 0 rgba(255,255,255,0.12), 0 1px 2px rgba(0,0,0,0.12);
--pv-glass-press: rgba(255,255,255,0.12);
--pv-well: rgba(255,255,255,0.045);
--pv-control: rgba(255,255,255,0.055);
--pv-control-2: rgba(255,255,255,0.07);
--pv-control-hover: rgba(255,255,255,0.12);
--pv-wash: linear-gradient(to bottom, .05 -> .012 at 46% -> .02);
--pv-edge: rgba(255,255,255,0.14);
--pv-edge-soft: rgba(255,255,255,0.08);
--pv-shadow: 0 1px 2px rgba(0,0,0,0.12);
--pv-muted: rgba(255,255,255,0.62);
--pv-faint: rgba(255,255,255,0.5);
```

- `.pv`: fixed inset 0, z 50, column, warm white `#f6f1e8`; cursor hidden when
  the chrome is asleep.
- `.pv-shade`: two gradients (top 0.72 -> transparent at 160px; bottom 0.86 ->
  transparent at 280px), opacity 0 -> 1 when awake (0.2s).
- `.pv-drag`: 20px top drag strip.
- `.pv-top`: 92px tall row, padding `20px 16px 0 4px`, back button, title block,
  right controls (fullscreen, lock, window buttons). Top gradient scrim 148px.
  Hidden with the chrome (opacity 0, translateY(-8px), visibility hidden).
- `.pv-top-title`: 1.2rem/500 0.01em white .92, ellipsis.
- `.pv-top-sub`: 0.85rem white .6.
- `.pv-timeline`: bottom column, padding `0 32px calc(14px + safe-area)`;
  hidden with the chrome (translateY(10px)).
- `.pv-seek`: row; time 6rem wide 1.05rem tabular; end time 10.5rem wide showing
  `-remaining / duration`; track 2.5rem tall, margin `0 1.2rem`.
- `.pv-trackrail` 0.4rem, white .22; `.pv-buffer` white .72; `.pv-played`
  accent; all pill radius. `.pv-knob` 1.2rem accent circle, turns white on
  hover/drag. Focus rings the rail, not the hit box.
- `.pv-tip`: hover tooltip above the track, glass panel, 8px radius, padding 6,
  containing an optional 168px 16/9 still and a tabular time label.
- `.pv-controls`: row gap 4.
- `.pv-cbtn`: 3.5rem square, radius .75rem, transparent, icon white .92; hover
  control-hover; `.is-on` accent icon on control-2.
- `.pv-pill`: bare row gap 2; its `.pv-cbtn` are 3rem and pill-radius.
- `.pv-vslider`: 7rem range, white .72 fill / .16 rest, 0.35rem track, .8rem
  white thumb.
- `.pv-spacer`: flex 1.
- `.pv-indicator`: bottom-center pill, 136px above bottom, height 2.6rem,
  padding 0 1.4rem, glass panel, 0.95rem/600; fades when `is-out`.
- `.pv-volosd`: centered volume card, glass panel, 1.6rem 2rem padding, radius
  10, huge volume icon and 6.5rem bar.
- `.pv-wait`: full layer centered column gap 16 (loading art/title), pointer
  events none except its Stop/action buttons. `.pv-wait-bg` full cover art at
  .55 opacity behind; `.pv-pulse` logo breathing 2s; `.pv-wait-title` display
  `clamp(1.9rem,5vw,3.2rem)` weight 400.
- `.pv-buffering`: centered pulsing mark, sr-only label, optional action.
- `.pv-locked-layer`: full scrim radial gradient, centered 64px lock glass
  button, hint 12.5px, progress 3px at bottom 56px, times at bottom 32px.
- `.pv-failed`: bottom-left text block (no panel), h2 `clamp(24px,3.4vw,30px)`,
  body 14px white .66, actions row gap 18. Primary white 8px-radius button and
  an underlined text action.
- `.pv-corner`: bottom-left column gap .9rem at `left: 2rem; bottom: 132px`;
  translates down 96px when the chrome is away.
- `.pv-now`: paused card, flex end gap 1.35rem, transparent, art 7.8rem 2/3
  radius 9, radial scrim behind, title up to 2.1rem/650, meta .82rem, note .88rem
  3-line clamp.
- `.pv-skip`: 2.6rem tall glass button, 0.9rem/600.
- `.pv-upnext`: bottom-right `min(26rem, 100% - 4rem)`, aspect 8/3, radius 10,
  panel-2, art cover, scrim, close 1.9rem top-right, copy absolute left 1rem
  bottom .9rem right 9.5rem, label .75rem accent, name 1rem/600 2-line clamp,
  meta .75rem white .62, `Watch now` accent button with up-right arrow.
  `--plain` variant is an auto-height bar with wash; `--end` variant is
  `min(22rem, ...)` auto-height with actions row.
- `.pv-overlay`: fixed fullscreen flex end/end, padding 24, black .46 backdrop,
  z 7. `.pv-overlay-body`: fit-content, `min(320px, 100%)` min width,
  `calc(100vw - 48px)` max width, max-height `calc(100vh - 48px)`, padding
  `16px 18px 18px`, radius 12, glass panel + wash, shadow, pv-rise.
- `.pv-overlay-head`: flex between gap 12, padding-bottom 10.
- `.pv-overlay-title` 1.05rem/600; `.pv-overlay-close` 30px radius 8.
- `.pv-side-scrim`: fixed full, z 7, flex end, black .34.
- `.pv-side`: `min(640px, 100vw)` wide, full height, padding `20px 18px 14px`,
  radius `18px 0 0 18px`, `rgba(20,20,22,0.92)`, inset top highlight, pv-sheet.
- `.pv-side-head`: row between; h2 21px/650 -0.015em.
- `.pv-side-action`: 34px tall pill, 12.5/600, white .06 fill, .12 border.
- `.pv-side-body`: scroll column gap 12.
- `.pv-filters`: wrap row gap 8. `.pv-filter`: 36px pill, 13px/600, white .06
  fill, .08 border; hover .11; `.is-on` white fill, `#111` text.
- `.pv-source-row`: full-width card, padding `13px 14px`, radius 14, white .055
  fill, 1px .06 border; hover .085; disabled .45; `.is-on` accent 55% border and
  9% accent fill.
- `.pv-source-main` row gap 14; text column gap 2; title 13.5/700 white;
  addon 10.5/600 white .52; quality line 13/700; "Playing" 10/800 tracked accent;
  note 12px white .6; meta row 11.5 white .62 with seeds/size white .88 and
  cached good; brand column 72px with 32px logo or 38px circular initial mark,
  brand name 10px.
- `.pv-rail-list`: column gap 4 (menu variant: gap 2, padding 6, radius 12,
  well fill + inset edges).
- `.pv-rail-row`: full-width row gap 10, padding `9px 10px`, radius 8, 13px/500
  white .9; hover control-2; `.is-on` accent 18% fill, white, accent icon.
  Row meta 11.5px muted; source tag 11px muted.
- `.pv-count`: 11.5px tabular white .6.
- `.pv-stepper`: inline-flex gap 2, padding 2, radius 8, control-2 fill, inset
  edges; buttons 34x30 radius 6, value centered 12px/600 tabular min 46px.
- `.pv-toggle`: 34px tall, min 72px, radius 8, 12.5/600; `.is-on` accent fill
  and accent-ink.
- `.pv-swatch`: 32px circle; active ring 2px press + 3px white .92.
- `.pv-style`: scroll column gap 14, padding 2 4 4; section h4 11.5/600 faint.
- `.pv-rails`: row stretch gap 14, max-height `min(60vh, 620px)`; rail widths
  200/300/280; h3 12.5/600 white .74.
- `.pv-info`: column gap 15 max 26rem; groups with h3 11px white .7; dl rows
  `5.5rem minmax(0,1fr)`; dt 11.5 white .7; dd 12.5 white .88 ellipsis.
- `.pv-keys`: 2-column grid, max 680, gap `2px 36px`; each row 116px + 1fr,
  kbd 11.5/600 white .86, description 12px white .66.
- `.pv-episode-row`: grid `78px 1fr`, gap 12, padding 10, radius 10; hover
  control-2; on control-hover; thumb 78x44 radius 6; code 12/600 with accent
  state word; name 12.5 white .7; note 11.5 2-line clamp; progress 3px accent.
- `.pv-chapter-row`: grid `24px 1fr auto`, gap 12, padding 10 12, radius 10;
  mark 24px centered 11.5/600; name 13px; progress 3px accent; time 11.5
  tabular faint.
- `.pv-guide`: top-left 104/28, width 15rem, rows with 3 tick meters; severity
  tint: none `#4cc38a`, mild `#e3c46a`, moderate `#f0a53a`, severe `#e5484d`;
  entrance staggering and exit animations.
- `.pv-buffering-action`, `.pv-failed-primary`, `.pv-text-action` - accent-free
  text/action buttons as described.
- `.pv :is(button, input, [role="slider"]):focus-visible`: 2px accent outline,
  2px offset, plus `0 0 0 4px rgba(0,0,0,0.62)` dark ring for bright frames.
- Pressed: opacity .72 for buttons/sliders; disabled .45.

---

## 3. Per-screen map

### 3.1 App shell and routing (`App.tsx`, `Shell.tsx`)

Top-to-bottom:
1. Optional `.preview-bar` (browser preview only): 12px centered muted text on
   surface-2, 7px vertical padding, bottom hairline.
2. `.shell > .main`.
3. `.main > .topbar` (absolute; overlays the view).
4. `.main > main.view` (the routed screen + `SiteFooter`), remounted per route
   key (`details-<id>-<type>`, `person-<id>`).
5. Global layers outside the shell: `Toasts`, `ConfirmHost`, `UpdatePrompt`,
   `AppMenu`, `CrashReporting` (renders nothing), `ResizeEdges`.

Route set: `home`, `search` (optional query), `library`, `watched`,
`settings` (optional section), `details` (id, type, optional preview), `person`
(id), `player`.

States:
- Booting: `.boot` centered column with `LogoMark` and `.boot-title` 1.9rem.
- Boot error: `.boot` with "Duvy could not start", the message in `.boot-sub`,
  and a primary Reload button.
- First run (`!settings.onboarded`): full-screen `Onboarding` instead of shell.
- Player route: renders only `PlayerView` (no topbar/shell); document root gets
  `data-video="true"` so the page background is transparent over the video.
- Per-view error boundary: `.empty-state.empty-state-fill` with "This screen hit
  a snag", explanation, "Try again" primary and "Reload app" text button.
- Lazy chunk loading fallback: `.view-loading`, a 2px accent gradient shimmer bar
  under the header area (margin-top `nav-h + 34px`), animating opacity.
- Window chrome for boot/onboarding lives in `.chrome-fixed` top-right 24px.
- Fullscreen root attribute `data-fullscreen="on"` hides resize edges and frame
  buttons.

### 3.2 Top bar / dock (global)

- Absolute header over content, 116px scrim.
- Left: back chevron (except Home) + "Duvy" wordmark.
- Center: floating bare dock with Home / Search / Library / Settings labels and a
  sliding glass pill behind the active one (measured after fonts load and on
  resize).
- Right: "No addons" warning pill when `addons.length === 0` (opens Settings ->
  Addons), Now Playing chip when something plays (returns to the player), window
  controls (fullscreen, minimise, maximise/restore, close).
- At <=640px the dock drops below the brand row; at <=1180px the pills hide.

### 3.3 Home (`views/Home.tsx`)

Layout top-to-bottom:
1. `.home` wrapper with `.ambient` fixed blurred backdrop of the current hero art
   (blur 80px, saturate 1.1, opacity .5, scale 1.2).
2. `.hero` (featured rotation, 85vh) when the first feed row has items. It shows
   one of up to six randomly drawn titles from the top 20 of the first row.
   Rotates every 9s; hover/focus pauses; dots at bottom-right; next backdrop is
   preloaded.
3. `.home-body` (padding top 32px after hero):
   - sr-only `h1` when there is no hero.
   - Continue watching row (only if there are resumable titles) with
     `ContinueCard`s, next-up resolution and "airs" labels.
   - Error/empty states (see below).
   - One `Row` per feed row, each a horizontal rail of `PosterCard`s with
     progress bars for titles in progress.
   - Inline refreshing spinner at the bottom.

States:
- Initial load, no feed: `HomeSkeleton` - 85vh hero skeleton (badge, two title
  lines, two text lines, round + pill action placeholders) and one row of six
  200px poster skeletons; shimmer 1.5s.
- Feed loaded: hero + rows.
- Empty catalog: `EmptyState` icon `puzzle`, "No catalog answered", with primary
  "Add an addon" and text "Connect TMDB".
- Error with no feed: `EmptyState` "Could not refresh your home feed" + retry.
- Error with a stale feed: `.notice` strip above rows.
- Addon errors: another `.notice` with the joined messages.
- Refresh with feed present: `.page-loading-inline` spinner "Refreshing
  catalogs".
- Cached feed under 60s paints instantly and skips the network.

### 3.4 Search (`views/Search.tsx`)

Top-to-bottom:
1. `.page.search-page`.
2. `h1.search-title` "Search" (2.25rem).
3. `.search-page-form` pill: search icon 20px, input (16px, autofocus),
   clear button when text exists, else `/` shortcut kbd.
4. sr-only live status line.
5. Recent search chips (only when no query and no typed value): each chip has
   the query button + 12px remove x, plus a "Clear" ghost button.
6. Results or discovery:
   - With an active query: `.search-results` containing rows "Popular - Movie",
     "Popular - Series", "More results" (counts in `.row-detail`), each a
     `Row` of captioned `PosterCard`s.
   - Without a query: recommendations as rows in `.search-discover` (gap 48,
     margin-top 42).

States: recent list; 250ms debounced search-as-you-type (IME composition
guarded); grid `Loading` skeleton while searching; "Searching addons" loading
while addon chunks still stream; error `EmptyState` with retry; "Nothing
matched"; recommendations loading (rows skeleton), error, or empty state
("Nothing to recommend yet" with a soft Home button). Max 300 merged results.

### 3.5 Details (`views/Details.tsx`)

Top-to-bottom:
1. `.page.detail-page`.
2. `.detail-hero` (88vh, art backdrop + multi-stop scrim into page black):
   - `.detail-shell > .detail-info`: logo or title, meta line (kind, year,
     runtime, rating + IMDb mark, status, up to 3 genres separated by centered
     dots), overview, action row.
   - Action row: white pill Play/Resume (label includes episode code for shows),
     a collapsible `.detail-actions-extra` with Mark watched check and Library
     icon buttons (44px glass circles), and a `more` toggle that rotates 90deg
     when open. Right-click on the toggle opens a context menu (Sources,
     Trailer).
3. Episodes section (series with videos): header "Episodes" + season chips, or
   the season art rail when posters exist; horizontal episode rail.
4. Network/Production section: studio/network logos + names.
5. Cast section: horizontal rail of circular faces, person pages linked when
   `personId`.
6. Crew section: definition table (Creator/Director, Writer, Music).
7. Trailers `Row` of trailer cards.
8. Details table: Status, Release info, Runtime, Certification, Origin
   country, Original language.
9. Collection `Row` when the title belongs to a collection.
10. "More like this" `Row` + optional "Powered by TMDB" source line.
11. `StreamDrawer` (sources) and context menus (episode actions, actions menu).

States: seeded preview paints instantly from the card; otherwise a detail
`Loading` skeleton (hero poster + lines, chips, cast circles, grids); load error
`EmptyState` with Back home. Season switching preserves selection per title.
Episode cards carry progress, watched/in-progress labels, mark-watched toggle.
Drawer only opens for a real title/episode.

### 3.6 Person (`views/Person.tsx`)

- `.page.person-page`, max 1440 centered.
- `.person-layout`: left `.person-sidebar` (circular portrait up to 190px,
  name, department role, facts: Born, Place of birth, Credits; biography block)
  and right `.person-content` with `Row`s for Popular, Latest, Upcoming.
- States: `Loading` detail skeleton, error `EmptyState` with Back home, empty
  credits `EmptyState` (no icon).

### 3.7 Library (`views/Library.tsx`)

- `.page` with `.page-head`:
  - `.page-tabs` (Library active / Watched), `h1` "Saved for later", `.page-sub`
    count summary.
  - Right side: two segmented groups - filter All/Movies/Series with counts,
    sort Recently added / Title A-Z.
- Body: `.grid` of `.library-cell`s (poster card + remove button). Remove asks
  inline: the remove circle is replaced by a full-width danger "Remove" and
  ghost "Keep" button stack; Escape keeps; focus is managed.
- States: boot loading grid skeleton; empty per filter with icon and action
  ("Back to home" or "Show all titles").

### 3.8 Watched (`views/Watched.tsx`)

- `.page` with `.page-head`: same tabs (Watched active), `h1` "Finished, not
  forgotten", live count sub, segmented Calendar/Posters (when items exist).
- Calendar mode: `.calendar-head` (month 1.32rem, year .86rem faint, count
  right, prev/next icon buttons), then `.calendar` table (7 columns, weekday
  header, day cells 98px min height, blank cells well-tinted, today accent 7%
  tint, up to 4 items per day with 24x36 thumbs, "+N more"/"Show less").
- Posters mode: `.grid` of `.watched-cell`s (captioned poster + meta line
  episode code · date).
- States: loading grid skeleton, error EmptyState with retry, empty EmptyState
  with Home action.

### 3.9 Addons (`views/Addons.tsx` as `AddonsPanel` inside Settings)

- Install card: heading + hint, URL form (input + primary Install with download
  icon), quick "Add Cinemeta (metadata only)" button and note, inline form error.
- Loading list skeleton.
- Empty state: `puzzle`, "No addons installed", explanation.
- Addon list: one `.addon-card` per addon: logo/initial, title + version + warn
  badge "Setup required", URL, description, resource tags + catalog count,
  enable toggle + state + hint (built-in Cinemeta has no toggle), optional
  refresh error, actions (move up/down chevrons, refresh, Configure external
  link, danger remove with inline Remove/Cancel confirm).
- Footer note about stream addons / debrid / media servers.

### 3.10 Debrid (`views/Debrid.tsx`)

- `.page` with `.page-head` "Debrid accounts" + long explanation.
- Loading list skeleton; load error alert.
- Empty state when no providers.
- One `.settings-group` per provider (Real-Debrid, AllDebrid, Premiumize,
  TorBox): row with name + key hint, connection badge, Disconnect button (with
  app confirm dialog); password-style key field, Show/Hide, Connect or Replace
  primary/soft button; per-provider error alert.
- Footer note about cached torrents and 30s queue wait.

### 3.11 Trakt (`views/Trakt.tsx`)

- `.page` "Watch history, mirrored" + sub.
- Loading settings rows; error alert; retry.
- Device-code state: "Approve this device" group with a hint, giant letter-spaced
  code (clamp 1.9-2.6rem, 0.22em, bordered pill), "Open trakt.tv/activate"
  external button, spinner "Waiting for approval…", Cancel, five-minute note.
- Disconnected: "Connect" group with client id/secret field grid and "Connect
  with a device code" primary key button; note about local storage.
- Connected: "Connected" group with username + good badge, Last sync row +
  "Sync now", Scrobble toggle row, sync result line, danger Disconnect, note.
- Footer: Trakt disclaimer.

### 3.12 Settings (`views/Settings.tsx` + `views/settings/*`)

- `.page.settings-page` max 1180.
- `.settings-head`: h1 "Settings" + "Changes apply as you make them..." line.
- `.settings-layout`:
  - Left `.settings-nav` (sticky): search field; groups App / Playback /
    Connections / System with labels; one button per section (icon + label) and
    a sliding `.settings-nav-marker` behind the active one. At <=1024 it becomes
    a horizontal scrolling strip with no labels and no marker.
  - Right `.settings-body` (max 760): body head (22px section icon, h2 label,
    blurb) then the active panel.
- General: Appearance card (accent swatches Ember/Violet/Mint/Rose with check on
  active, Reduce motion toggle, Home rows range 2-16); Language card (Audio /
  Subtitle language selects).
- Playback: Behaviour card (Hardware decoding, Resume playback, Track progress
  toggles; Preferred quality segmented Auto/4K/1080p/720p; Source order
  segmented Biggest first/Addon order; Skip step range 5-60s); Memory buffer
  card (Forward/Backward buffer fields + note); Try the player card (Open a
  video file).
- Addons: `AddonsPanel`.
- Media servers: `MediaServers` (see below).
- Integrations: TMDB card (optional key field + Save + note), Trakt card
  (embedded `TraktView`), Debrid card (embedded `DebridView`).
- Sync: `NuvioSync` + `StremioSync` panels.
- Update: `Updates` panel.
- Privacy: telemetry toggle and local log card (Show/Refresh + pre log).
- Developer (dev builds only): Preview onboarding button.

Media servers panel:
- Error alert.
- "Media servers" group: loading list, empty hint, one row per server (name,
  URL · username, kind badge, Browse/Hide, Remove) and an expandable browser
  under it (Back button + breadcrumb, grid of media cards with play/open
  overlay buttons, loading grid, error + retry, empty hint).
- "Add a server" group: kind chips Jellyfin/Emby, field grid (address, username,
  password), error alert, primary "Add server", privacy note.

Nuvio Cloud panel: loading list; error + retry group; signed-out sign-in card
(email/password grid, primary Sign in, link "Create an account", note with
backend URL); signed-in group (email + last sync + good badge, profile chips
when >1, auto-sync toggle, sync note, Sync now + danger Sign out, note).

Stremio panel: same shape without profiles (email/password sign-in, connected
badge, auto-sync toggle, Sync now / Sign out, notes).

Updates panel: "Updates" group: automatic checks toggle; version/check row with
status paragraph and Check now button; when an update exists, release notes
`pre.log-view`, install progress meter + downloaded size, primary "Install and
restart", text "Skip this version", text "Release notes" external.

### 3.13 Onboarding (`views/Onboarding.tsx`)

- Full-window `.onboarding` under `.app`, grain + pointer-following amber lamp.
- Step "welcome": animated Duvy mark (outline traces, then fill), giant "Duvy"
  wordmark with per-letter rise, lede, primary "Get started".
- Step "account": masthead (small mark + Duvy), title "Bring your history with
  you", lede, provider cards Nuvio Cloud and Stremio (multi-select, check mark
  spring), inline credentials per selected provider (email/password fields),
  error block, actions: primary "Sign in"/"Sign in to both" + "Skip for now"
  while pending, else "Continue"/"Continue without an account".
- Busy state replaces actions with a spinner "Syncing your library…"; signed-in
  providers remain lit and disabled.
- The Settings dev preview overlays the same screen in `.ob-preview` as a
  modal with focus trap; preview sign-in never reaches a backend.

### 3.14 Player (`views/Player.tsx` + `player.css` + `hud.ts`)

The video itself is a native surface painted behind the transparent document by
mpv; the React layer is only the HUD and panels.

Layer stack (bottom to top):
1. Video surface (native, behind the webview).
2. `.pv-shade` top/bottom gradients.
3. `.pv-wait` while opening a stream: background art 55%, pulsing title logo or
   giant display title, optional label, "Finding a source." hint.
4. `.pv-buffering` while stalled: pulsing mark/logo, sr-only "Buffering",
   "Change source" button when stuck.
5. `.pv-guide` parental guide (top-left) on playback start, auto-leaves.
6. `.pv-failed` bottom-left error block with recovery actions.
7. `.pv-locked-layer` when controls are locked: big lock button, "Tap to
   unlock", progress and times.
8. `.pv-top` header (hidden with chrome, hidden when locked): back, title +
   episode sub, fullscreen, lock, window controls.
9. `.pv-corner` (bottom-left): paused "now playing" card and Skip intro/outro.
10. `.pv-upnext` next-episode card and end card.
11. `.pv-timeline` footer (hidden with chrome, hidden when locked): seek row
    (elapsed, seek track, -remaining/duration), transport row (play/pause,
    mute, volume slider, next episode; right: subtitles, audio, speed, info,
    more).
12. `.pv-indicator` transient HUD pill and `.pv-volosd` center volume readout.
13. Surfaces: Overlays (audio, subtitles with 3 rails + style, stream info,
    keyboard shortcuts, playback options) and Side panels (sources, episodes,
    chapters). Only one surface at a time; `pv--panel` hides the chrome.
14. Context menu (right click or ContextMenu key / Shift+F10) with copy actions.

States: waiting/opening, buffering, playing (chrome auto-hides after inactivity,
cursor hidden), paused (paused card), locked, failed source, ended (end card or
next-up), panel open, fullscreen. Video modes Fit / Fill / Stretch; speeds
0.5/0.75/1/1.25/1.5/2; subtitle style (delay ±60s, size 10-90, color 8 options,
opacity, background, outline 4 colors, bold, position 25-100).

### 3.15 Stream drawer (`StreamDrawer`)

- Modal right drawer over the page, 440px wide (full screen <=520).
- Header bar: addon/filter picker (All + every stream addon with counts,
  spinner or error icon, green selected dot), refresh (spins while loading),
  close.
- Body: skeleton rows while nothing has answered; grouped stream sections in
  install order (one per addon), each with an uppercase addon title, error or
  "No sources from X" line, and stream rows.
- Stream row: quality tile, cleaned label, deduped detail lines, meta row
  (seeders with dot, size, badges, audio languages), play target; right-click
  opens Copy link / Open in browser menu.
- Footer: loading status ("Loading sources · n of m addons") or the disclaimer.
- Empty state (`puzzle`, "No sources yet") with a Close button, with context
  depending on whether addons are missing or disabled.

---

## 4. Icon set

All icons live in `ui.tsx` as `IconName` + `STROKE` paths, drawn on a 24x24
viewBox with `fill="none"`, `stroke="currentColor"`, round caps and joins.
Stroke width scales with size: **1.2 at >=32px, 2 at <=16px, 1.6 in between**.
Some glyphs are filled instead of stroked (`fill="currentColor" stroke="none"`):
play, pause, star, stop, the `more` dots, the `tag` dot, the `chapters` dots, and
the `speed` hub circle.

| Icon | Notes |
|---|---|
| `home` | roof + house body + door |
| `search` | magnifier circle + handle |
| `library` | three book spines leaning right |
| `puzzle` | puzzle piece outline |
| `settings` | gear with center circle |
| `play` | filled triangle, optically shifted right |
| `pause` | two filled rounded bars |
| `plus` | cross |
| `check` | checkmark |
| `x` | cross |
| `back` | left chevron |
| `forward` | right chevron |
| `volume` | speaker wedge + two arcs |
| `mute` | speaker wedge + cross |
| `subtitle` | rounded rectangle + 4 caption lines |
| `external` | box with arrow leaving top-right |
| `arrowUpRight` | diagonal arrow up-right |
| `trash` | lid + tapered bin + two lines |
| `refresh` | circular arrow |
| `sliders` | three horizontal rails with knobs |
| `film` | film strip rectangle with sprocket lines |
| `tv` | monitor with antenna |
| `chevron` | right chevron (rotated by callers) |
| `monitor` | desktop display with stand |
| `stop` | filled rounded square |
| `key` | key ring + shaft with teeth |
| `info` | circle + i |
| `alert` | warning triangle + exclamation |
| `download` | down arrow + tray line |
| `expand` | four outward corner brackets |
| `compress` | four inward corner brackets |
| `replay10` | circular arrow + "10" text (7.2px, 600, filled) |
| `speed` | gauge arc + needle + filled hub |
| `languages` | letter A strokes + globe-ish strokes |
| `aspect` | screen rectangle + two horizontal lines |
| `more` | three filled dots |
| `next` | skip-next triangle + bar |
| `chapters` | three lines + three filled dots |
| `sources` | three stacked layers |
| `episodes` | screen rectangle + two lines above |
| `lock` | padlock body + shackle |
| `cloud` | cloud outline |
| `star` | filled 5-point star |
| `calendar` | calendar rectangle + top pegs + header line |
| `clock` | circle + hands |
| `tag` | tag outline + filled hole |
| `minus` | single line |

Sizing in the app: 14-18px in buttons and rows, 20-26px in player controls,
26px in empty states, 72px in the boot mark area (LogoMark), 64px player
buffering.

**LogoMark**: `viewBox 0 0 100 100`, one evenodd path in `var(--accent)`: a
rounded "D" shape with a play triangle knocked out
(`M23.65 14H44.35A36 36 0 0 1 44.35 86H23.65Z M39.5 28L67 50L39.5 72Z`).

**ImdbMark**: inline SVG 46x22, radius 3, `#F5C518` field, black "IMDb" text
13px weight 900 centered.

---

## 5. Rune mapping notes

Rune is a Rust UI framework; these are the primitive categories each screen
needs, not an API. No code is implied.

Global shell:
- Window root with a flex column/row layout and a clipped, non-scrolling
  viewport.
- One vertical scroll container for the routed view (scrollbar visually
  hidden, smooth scroll, horizontal clipping).
- Absolute-positioned header layer over the scroller with a gradient scrim.
- Sliding indicator (measured geometry + animated left/width) for the dock and
  the settings rail - needs layout measurement and an animation/easing system.
- Text input, buttons, and window-drag regions; native window controls
  (minimise/maximise/close/fullscreen) and 8 resize hit edges.
- Overlay host for toasts, context menus, confirm dialogs and the update card;
  focus trap plus focus return.
- Route/view state container that remounts a screen per detail/person id.
- Image element with lazy loading, cover/contain fit, and an error fallback
  callback (posters, backdrops, logos, cast faces, episode stills).
- Reduced-motion flag and an accent/theme token set applied at the root.

Home:
- Full-bleed hero compositor: layered image with crossfade, long edge mask into
  the page color, gradient scrims, text column, circular action buttons, timed
  carousel with pause-on-hover and progress line animation.
- Fixed ambient blurred image layer behind the scroller.
- Horizontal scroll rows with drag-to-scroll, scroll-snap proximity, hover
  arrows that appear, and per-item hover-scale cards.
- Skeleton placeholders with a shimmer animation.
- Load/empty/error/stale-feed state switching.

Search:
- Autofocused text input with debounce and IME composition handling.
- Recents chip list with per-chip remove.
- Result row rails (movie/series/other) and the same poster card.
- Streaming/incremental result merging with a live-region status.
- Grid and row skeletons; recommendation rows.

Details:
- Long vertical scroller with a masked full-bleed backdrop hero and a bounded
  content column.
- Collapsible action row (width/margin animation, hidden actions not focusable).
- Horizontal snap rails (seasons, episodes, cast) with drag; season chips.
- Overlay source drawer (modal sheet) plus context menus anchored at pointer or
  keyboard position.
- Definition-list tables; poster rows; network logos.

Person:
- Two-column responsive grid that collapses to one column.
- Circular image with fallback initial; fact list; horizontal credit rows.

Library / Watched:
- Virtualizable poster grid (cells use content-visibility today) with a
  responsive auto-fill track.
- Inline confirm state replacing a small action button, with focus management.
- Tabs/segmented filters and sort controls.
- Watched calendar: a 7-column grid table with week rows, day cells, thumbnail
  items, expand/collapse per day, month navigation; plus the poster grid mode.

Settings:
- Sticky section rail (horizontal at narrow widths) with a sliding marker and a
  filterable search field.
- Two-column form layout that collapses; grouped tonal panels; rows with copy
  on the left and a control slot on the right.
- Controls: toggle/switch, segmented control, slider, select, number+unit field,
  text/password inputs, badges, callouts, log viewer.
- Nested embedded pages (Trakt/Debrid) and lazy panels.

Addons:
- Install form (text input + submit), collapsible/inline confirm, per-row
  busy state, ordered list with move up/down, toggle, external link.
- Card grid with logo image or initial fallback.

Debrid / Trakt / Sync:
- Credential forms (password field with reveal), badges, toggles, buttons with
  busy labels, status polling timer (Trakt device code every 5s, 5 min expiry),
  large one-off code display, error/retry states, and embedded panel flattening.

Onboarding:
- Full-window centered stage with pointer-following radial lamp (spring
  smoothing), SVG path-draw animation, staggered entrances, provider cards with
  pressed state and expanding credential fields, focus trap for the preview.

Player:
- The core need is a **native video surface** (mpv-style) with a transparent
  web UI layered over it, plus a way to read playback state (position, duration,
  buffer, tracks, paused, volume, speed, ended) and send controls.
- Auto-hiding chrome driven by pointer/keyboard activity, cursor hiding, and
  visibility that also removes controls from the tab order.
- Interactive seek slider with pointer capture, drag scrubbing, keyboard steps,
  buffered/played rails, a knob, and a hover time tooltip with a thumbnail.
- Volume slider + mute, speed cycling, play/pause, next episode.
- Overlay and side-sheet containers with backdrop click-to-close, Escape, focus
  trap and focus return; mutually exclusive surface state.
- Scrollable panel content (rails, source list, episode list, chapter list,
  subtitle style form with steppers, swatches, toggles).
- Context menu, transient OSD pills, progress indicators, and a next-up card.
- Fullscreen mode and window-drag strip; locked-controls overlay; parent guide
  overlay with staggered row animation; buffering/loading/failed states.
- Subtitle rendering is handled by the video engine; the UI only edits style
  and picks tracks.

Stream drawer:
- Right-side modal sheet with backdrop, focus trap, Escape handling and
  open/close animations.
- Scrollable grouped list; per-group loading skeleton, error and empty notes;
  stream rows with an optional filter picker popover (listbox keyboard nav),
  refresh spinner, and a footer status.
- Context menu on rows; empty state with action.

Window chrome:
- Native window integration (drag region, resize edges, fullscreen, minimise,
  maximise/restore, close) with hover states on the glyph buttons.
