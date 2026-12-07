# Duvy backend port plan: Tauri -> portable `duvy-core`

Status: planning document for the Rune-native rewrite.
Source of truth read: `src-tauri/src/*.rs`, `src-tauri/Cargo.toml`, `docs/ARCHITECTURE.md`,
`src-tauri/tauri.conf.json`, and the scaffolded `duvy-rune/` workspace.

The goal: move every backend responsibility (SQLite, addons, metadata, streams, debrid,
servers, sync accounts, secrets, settings, playback progress) into `crates/duvy-core` with
**no Tauri, no WebView, no libmpv**, and expose a typed facade the Rune UI calls directly.
`crates/duvy-app` keeps the UI, the window, dialogs, and the video player (Rune's own).

---

## 1. Reading the copied files

All 26 `.rs` files in `duvy-rune/crates/duvy-core/src` are byte-identical to
`src-tauri/src`. Line numbers below refer to those copies.

Coupling was classified by scanning for:

- Tauri: `tauri::`, `tauri_`, `AppHandle`, `Emitter`, `emit(`, `Manager`, `State<'_, AppState>`,
  `#[tauri::command]`, `generate_handler`, `generate_context`, `WebviewWindow`, `get_webview_window`,
  `RunEvent`, `WindowEvent`, `app.dialog`, `DialogExt`.
- libmpv: `libmpv2`, `Mpv`, `mpv::`, `mpv.command`, `mpv.set_property`.
- WebView/window: HWND helpers, `raise_webview`, `refit_webview`, `set_fullscreen`,
  `video_host`, `set_shadow`.

Counts in the copied tree: **69 `#[tauri::command]` functions** (48 in `commands.rs`, 6 in
`trakt.rs`, 5 in `servers.rs`, 4 in `debrid.rs`, 3 in `skip.rs`, 3 in `updates.rs`) and
**51 `State<'_, AppState>` parameters** (33 in `commands.rs`, 6 in `trakt.rs`, 5 in `servers.rs`,
4 in `debrid.rs`, 3 in `skip.rs`).

---

## 2. Per-file coupling inventory

Legend: **pure** = no Tauri/libmpv/webview coupling, keeps working as a library module;
**shim** = the logic is reusable, only the command wrapper/state type changes;
**rewrite** = the file's structure is the Tauri app itself and must be re-laid-out;
**drop** = the capability does not exist in the Rune app or is replaced by Rune.

| File | Coupling (exact) | Class | Port action |
| --- | --- | --- | --- |
| `addons.rs` | none | pure | Keep verbatim. Protocol models, URL/id builders, SSRF guards. |
| `commands.rs` | `use tauri::{AppHandle, Emitter, Manager, State}` (l. 19); 48 `#[tauri::command]`; 33 `State<'_, AppState>`; `AppHandle` params; `emit` at 559, 1065, 1072, 1638, 1730; `tauri::async_runtime::spawn` 1057; window ops 1651-1789 | rewrite | Split into `api/*.rs` typed facade methods; keep the pure helpers. |
| `command_tests.rs` | no Tauri import, but builds `AppState { player: PlayerSlot::new(), .. }` (l. 5, 115-119) and calls `crate::heal` (100, 104) | rewrite | Rename to `facade_tests.rs`; open a real `DuvyCore` on a temp dir. |
| `db.rs` | none (uses `playback_log`, `secret`, `owner_only`) | pure | Keep; only `crate::platform::owner_only` path changes. |
| `db_tests.rs` | none | pure | Keep. 47 tests stay the store's safety net. |
| `debrid.rs` | `use tauri::State` (l. 13); commands at 110, 126, 148, 228; test fixture `player: crate::PlayerSlot::new()` (l. 1664) | shim | Strip attributes; methods take `&self`; test fixture uses the new core. |
| `frame.rs` | `use libmpv2::events::Event` (l. 12); `Mpv::with_initializer` 248; `loadfile` 267; `wait_event` 272; `drop(mpv)` 284 | drop | Delete. Seek-bar thumbnails were decoded by a headless libmpv; Rune's player replaces this. |
| `json.rs` | none | pure | Keep. |
| `lib.rs` | `tauri::Emitter` 32, `Manager` 33, `tauri_plugin_dialog` 34; `confirm` 50; crash hook 63-80 (`emit("app:error")` 77); HWND helpers 90-474; `video_host` 480; `PlayerSlot` 506; `db_blocking` 592; `run()` 705 with plugins 710-719, `generate_handler!` 781-852, `generate_context!` 853, `RunEvent` loop 856-877 | rewrite | Becomes the crate root + `core.rs` + `events.rs` + `http.rs` + `platform.rs`. Window helpers are dropped (Rune owns the window). |
| `main.rs` | Tauri entry point only | drop | Delete; `duvy-core` is a library and `duvy-app` has its own `main`. |
| `meta.rs` | none | pure | Keep; `crate::note_request` becomes `crate::http::note_request`. |
| `models.rs` | none | pure | Keep. Change the doc comment from "Tauri IPC boundary" to "UI boundary". |
| `nuvio_sync.rs` | no Tauri; uses `AppState` (db/http) and `crate::commands::fetch_manifest` | shim | Take `&DuvyCore`; `fetch_manifest` moves to `addons.rs`. |
| `parental.rs` | none | pure | Keep. |
| `playback_log.rs` | none (uses `crate::owner_only`) | pure | Keep; `owner_only` moves to `platform.rs`. |
| `player.rs` | `use libmpv2::{Format, Mpv}` 12-13; `use tauri::{AppHandle, Emitter, Manager}` 20; `app: AppHandle` field 150; `spawn` 699; `spawn_events` 1122; `end_stream` 1394; `close` 1434; `spawn_ticker` 1575; `persist` 1705; emits `player:ended` 1419, `player:closed` 1460, `player:tick` 1664; `raise_webview` in the ticker | rewrite | Keep `validate_media_url` and the progress-persistence rules; replace the libmpv engine with a Rune-driven `PlayerSession`. |
| `redact.rs` | none | pure | Keep. |
| `secret.rs` | none (keyring + Windows DPAPI via `windows-sys`) | pure | Keep. `duvy-core/Cargo.toml` already carries the needed windows-sys features. |
| `servers.rs` | `use tauri::State` (l. 15); commands 404, 409, 462, 482, 629; `app: tauri::AppHandle` 465; `crate::confirm` 468; test fixture 885 | shim | Methods on `&self`; removal takes `confirmed: bool`. |
| `settings.rs` | no Tauri; `use crate::AppState` (l. 3); `load_cached` 169; `invalidate` 191 | shim | Introduce `SettingsCache` owned by the core; `Settings` itself is unchanged. |
| `skip.rs` | `use tauri::State` (l. 13); commands 59, 65, 90 | shim | Strip attributes; methods on `&self`. |
| `streams.rs` | none | pure | Keep. |
| `stremio_sync.rs` | no Tauri; uses `AppState` | shim | Take `&DuvyCore`. |
| `tmdb.rs` | none | pure | Keep; `note_request` path changes. |
| `trakt.rs` | `use tauri::State` (l. 18); commands 114, 347, 400, 474, 973, 1045; `disconnect(app: tauri::AppHandle)` 475; `crate::confirm` 476 | shim | Methods on `&self`; disconnect takes `confirmed: bool`. |
| `updates.rs` | `tauri::{AppHandle, Emitter, Manager}` 9; `tauri_plugin_notification` 10; `tauri_plugin_updater` 11; `UpdaterExt` in `fetch` 94; commands 145, 155, 202; `watch` 227; `announce` 256-272 (`update:available` + desktop notification) | rewrite/drop | Delete the updater integration in v1. Keep `same_version`/`retry_after` only if a check-only module is wanted later. |

Totals: 12 pure, 7 shims, 4 rewrites (`commands`, `lib`, `player`, `updates`), 2 drops
(`frame`, `main`), plus the test file `command_tests.rs` to adapt.

---

## 3. Target layout for `duvy-core`

```
crates/duvy-core/src/
  lib.rs              crate docs, module list, re-exports (DuvyCore, CoreEvent, Job, Settings, ...)
  core.rs             CoreOptions, DuvyCore, Core state, open(), events(), spawn helpers
  events.rs           CoreEvent, EventBus, Waker
  job.rs              Job<T> (one-shot typed background result)
  http.rs             http_client(), addon_client(), GuardedResolver, redirect policy,
                      NET_STATS, note_request()
  platform.rs         owner_only(), data-dir helpers
  db.rs               SQLite store (unchanged)
  db_tests.rs         store tests (unchanged)
  settings.rs         Settings + SettingsCache
  secret.rs           keyring/DPAPI (unchanged)
  addons.rs           addon protocol models, URL builders, SSRF guards, fetch_manifest()
  models.rs           shared serde shapes (unchanged)
  json.rs             untrusted JSON readers (unchanged)
  redact.rs           credential-safe URLs (unchanged)
  playback_log.rs     playback timing journal (unchanged)
  streams.rs          stream ranking (unchanged)
  meta.rs             metadata enrichment (unchanged)
  tmdb.rs             TMDB discovery/details (unchanged)
  parental.rs         IMDb parents guide (unchanged)
  player_session.rs   Rune-driven playback session: snapshot, progress persistence, events
  api/
    mod.rs            declares the facade modules
    addons.rs         DuvyCore: addons_* + seed defaults
    discover.rs       DuvyCore: home_feed, catalog, search, meta_details, person_details,
                      cast_photos, recommendations, similar, streams, subtitles, parental_guide
    library.rs        DuvyCore: settings_get/set, library_*, progress_*, watched_*, app_info,
                      net_stats, playback_log
    sources.rs        DuvyCore: debrid_*, skip_*, srv_*
    accounts.rs       DuvyCore: nuvio_*, stremio_*, trakt_*, sync_all
    player.rs         DuvyCore: player_open/progress/snapshot/close
  facade_tests.rs     adapted command_tests.rs
```

Deleted from the copied tree: `main.rs`, `commands.rs`, `frame.rs`, `player.rs`, `updates.rs`.
(`updates.rs` may return later as check-only; see section 8.)

No new crates are required. `duvy-core/Cargo.toml` already has serde, serde_json, rusqlite,
reqwest, tokio, url, keyring, and windows-sys; the only edit is adding any windows-sys
features `secret.rs` needs (it already lists `Win32_Foundation` and
`Win32_Security_Cryptography`).

---

## 4. Module dependency graph

Arrows mean "depends on / calls into". This is the `crate::` reference graph of the copied
code, with the Tauri-only edges removed.

```
leaf:      json, redact, playback_log(->platform), addons, streams, parental
           models -> {addons, db}
           http -> addons        (guarded resolver + redirect policy)
layer 0:   platform (owner_only)
layer 1:   secret -> platform
           db -> {secret, playback_log, platform}
layer 2:   settings -> {db, secret}
           meta -> {addons, models, tmdb, http}
           tmdb -> {addons, meta::escape, models, http}
layer 3:   nuvio_sync -> {addons, db, json, meta, redact, settings, http}
           stremio_sync -> {addons, db, json, http}
           trakt -> {db, json, settings, http}
           servers -> {addons, db, http}
           debrid -> {db, http}
           skip -> {db, http}
layer 4:   player_session -> {db, models, settings, events}
           events, job   (leaves)
layer 5:   core -> {db, settings, http, events, player_session, platform}
           api/* -> {core, addons, meta, tmdb, streams, debrid, servers, skip,
                     nuvio_sync, stremio_sync, trakt, models, player_session}
```

Cross-module edges that need care during the port:

- `nuvio_sync -> commands::fetch_manifest`: move `fetch_manifest` into `addons.rs` so the
  sync module never depends on the facade.
- `player -> lib::{raise_webview, player_slot}`: dropped with libmpv; the session talks to
  the event bus and the database only.
- `commands -> lib::{addon_client, db_blocking, confirm, video_host, set_fullscreen, ...}`:
  replaced by `DuvyCore` helpers, `Job`, and `confirmed: bool`.

---

## 5. Shared services: `AppState` -> `CoreState`

Original `AppState` (`lib.rs` 38-44): `db: db::Db`, `http: reqwest::Client`,
`player: PlayerSlot`, `settings: RwLock<Option<Settings>>`.

New private state:

```rust
// core.rs
pub struct DuvyCore { inner: Arc<Core> }

struct Core {
    runtime: tokio::runtime::Runtime,
    db: db::Db,
    http: reqwest::Client,        // shared client (http_client())
    addon_http: reqwest::Client,  // guarded client (addon_client())
    settings: settings::SettingsCache,
    events: EventBus,
    player: player_session::PlayerSlot,
    data_dir: PathBuf,
    app_version: String,
}
```

Per-module needs:

| Module | db | http | settings | secrets | events | player |
| --- | --- | --- | --- | --- | --- | --- |
| `api/addons` | read/write | addon | read | via db | `AddonsChanged` | - |
| `api/discover` | read | both | read | via db | `SearchAddons` | - |
| `api/library` | read/write | - | read/write | via db | - | - |
| `api/sources` | read/write | shared | - | via db/settings | - | - |
| `api/accounts` | read/write | shared | read | via db/settings | - | - |
| `api/player` | write | - | read | - | `PlayerTick/Ended/Closed` | owner |
| `player_session` | write | - | read | - | emit | owner |
| `debrid` | read/write | shared | - | keys in settings | - | - |
| `servers` | read/write | shared | - | tokens in settings | - | - |
| `trakt` | read | shared | read | tokens in settings | - | - |
| `nuvio_sync` | read/write | shared | read | session in settings | - | - |
| `stremio_sync` | read/write | shared | - | session in settings | - | - |

`Secrets` are never passed as a service: `db::read_secret_kv` / `write_secret_kv` already
mediate the OS keyring (`secret.rs`), exactly as before.

`SettingsCache` replaces `settings::load_cached(state)` / `invalidate(state)`:

```rust
pub struct SettingsCache { cached: RwLock<Option<Settings>> }
impl SettingsCache {
    pub fn new() -> Self;
    pub fn get(&self, db: &db::Db) -> Settings;   // same DB read + cache fill
    pub fn set(&self, settings: Settings);
    pub fn invalidate(&self);
}
```

---

## 6. Public facade: `DuvyCore`

`DuvyCore` is `Clone` (it wraps an `Arc`). Fast calls return `Result<T, String>` directly;
anything that touches the network or may wait on SQLite returns a `Job<T>` and runs on the
core runtime. Error strings stay the same as the Tauri commands so UI copy does not change.

```rust
// core.rs
pub struct CoreOptions {
    pub data_dir: PathBuf,       // Rune app passes its per-user dir (duvy.db lives here)
    pub app_version: String,    // replaces env!("CARGO_PKG_VERSION") / app.package_info()
    pub seed_default_addons: bool, // default true, as lib.rs did on first launch
    pub event_capacity: usize,   // default 1024
}

pub enum CoreError { DataDir(std::io::Error), Database(rusqlite::Error), Runtime(std::io::Error) }

impl DuvyCore {
    pub fn open(options: CoreOptions) -> Result<Self, CoreError>;
    pub fn data_dir(&self) -> &Path;
    pub fn events(&self) -> EventBus;                 // cloneable handle
    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent>;
    pub fn shutdown(&self);                          // final player save, then drop
}
```

### 6.1 Settings, diagnostics, addons

```rust
impl DuvyCore {
    // fast, synchronous
    pub fn settings_get(&self) -> Settings;
    pub fn app_info(&self) -> AppInfo;                       // version, platform, data_dir
    pub fn net_stats(&self) -> HashMap<String, u32>;         // drains NET_STATS
    pub fn playback_log(&self, lines: Option<usize>) -> Vec<String>;
    pub fn addons_list(&self) -> Result<Vec<AddonInfo>, String>;
    pub fn library_list(&self) -> Result<Vec<LibraryItem>, String>;
    pub fn progress_list(&self) -> Result<Vec<ProgressItem>, String>;
    pub fn progress_for(&self, key: String) -> Result<Option<ProgressItem>, String>;
    pub fn watched_list(&self) -> Result<Vec<db::WatchedItem>, String>;
    pub fn watched_marks(&self, meta_id: String) -> Result<Vec<(String, i64)>, String>;
    pub fn watched_keys(&self) -> Result<Vec<String>, String>;
    pub fn debrid_providers(&self) -> Result<Vec<debrid::Provider>, String>;
    pub fn skip_get(&self, meta_id: String) -> Result<Option<SkipEntry>, String>;
    pub fn srv_list(&self) -> Result<Vec<Server>, String>;
    pub fn nuvio_status(&self) -> Result<NuvioStatus, String>;
    pub fn stremio_status(&self) -> Result<StremioStatus, String>;
    pub fn trakt_status(&self) -> Result<TraktStatus, String>;

    // background
    pub fn settings_set(&self, patch: serde_json::Value) -> Job<Settings>;
    pub fn addons_install(&self, url: String) -> Job<AddonInfo>;
    pub fn addons_refresh(&self, url: String) -> Job<AddonInfo>;
    pub fn addons_move(&self, url: String, delta: i32) -> Job<Vec<AddonInfo>>;
    pub fn addons_remove(&self, url: String) -> Job<()>;
    pub fn addons_set_enabled(&self, url: String, enabled: bool) -> Job<()>;
    pub fn library_toggle(&self, item: LibraryItem) -> Job<bool>;
    pub fn progress_clear(&self, key: String) -> Job<()>;
    pub fn watched_set(&self, key: String, meta_id: String, watched: bool) -> Job<()>;
}
```

`seed_default_addons` is started by `DuvyCore::open` when `seed_default_addons` is true; it
emits `CoreEvent::AddonsChanged` when it installs anything, as `lib.rs` 770 did.

### 6.2 Discovery and metadata

```rust
impl DuvyCore {
    pub fn home_feed(&self) -> Job<HomeFeed>;
    pub fn catalog(&self, addon_url: String, media_type: String, catalog_id: String,
                   query: Option<String>, skip: Option<u32>) -> Job<CatalogResponse>;
    pub fn search(&self, query: String) -> Job<Vec<MetaPreview>>; // progressive results via SearchAddons
    pub fn meta_details(&self, id: String, media_type: String) -> Job<MetaDetails>;
    pub fn person_details(&self, id: i64) -> Job<PersonDetails>;
    pub fn cast_photos(&self, names: Vec<String>, title: String) -> Job<HashMap<String, String>>;
    pub fn recommendations(&self) -> Job<Vec<HomeRow>>;
    pub fn similar(&self, media_type: String, genre: String, exclude: String) -> Job<Vec<MetaPreview>>;
    pub fn streams(&self, id: String, media_type: String, season: Option<i64>,
                   episode: Option<i64>, imdb_id: Option<String>, addon: Option<String>)
        -> Job<Vec<StreamOption>>;
    pub fn subtitles(&self, id: String, media_type: String, season: Option<i64>,
                     episode: Option<i64>) -> Job<Vec<SubtitleTrack>>;
    pub fn parental_guide(&self, imdb_id: String) -> Job<Vec<ParentalWarning>>;
}
```

### 6.3 Sources: debrid, skip, media servers

```rust
impl DuvyCore {
    pub fn debrid_set_key(&self, provider: String, key: String) -> Job<()>;
    pub fn debrid_resolve(&self, url: String) -> Job<String>;
    pub fn debrid_check_cache(&self, source: String) -> Job<bool>;

    pub fn skip_set(&self, meta_id: String, entry: SkipEntry) -> Result<Option<SkipEntry>, String>;
    pub fn skip_lookup(&self, imdb_id: String, season: Option<u32>, episode: Option<u32>)
        -> Job<Option<SkipEntry>>;

    pub fn srv_add(&self, kind: String, url: String, username: String, password: String)
        -> Job<Vec<Server>>;
    pub fn srv_remove(&self, id: String, confirmed: bool) -> Job<Vec<Server>>;
    pub fn srv_items(&self, id: String, kind: Option<String>, parent_id: Option<String>)
        -> Job<Vec<ServerItem>>;
    pub fn srv_stream(&self, id: String, item_id: String) -> Job<String>;
    pub fn resolve_stream_handle(&self, handle: String) -> Job<String>;
}
```

### 6.4 Accounts and sync

```rust
impl DuvyCore {
    pub fn nuvio_sign_in(&self, email: String, password: String, sign_up: Option<bool>)
        -> Job<NuvioStatus>;
    pub fn nuvio_sign_out(&self, confirmed: bool) -> Job<()>;
    pub fn nuvio_set_profile(&self, index: i64) -> Job<()>;
    pub fn nuvio_profiles(&self) -> Job<Vec<NuvioProfile>>;
    pub fn nuvio_sync_now(&self) -> Job<NuvioSyncReport>;

    pub fn stremio_sign_in(&self, email: String, password: String) -> Job<StremioStatus>;
    pub fn stremio_sign_out(&self, confirmed: bool) -> Job<()>;
    pub fn stremio_sync_now(&self) -> Job<StremioSyncReport>;

    pub fn sync_all(&self) -> Job<()>;

    pub fn trakt_begin(&self, client_id: Option<String>, client_secret: Option<String>)
        -> Job<TraktStatus>;
    pub fn trakt_poll(&self) -> Job<TraktStatus>;
    pub fn trakt_disconnect(&self, confirmed: bool) -> Job<()>;
    pub fn trakt_sync(&self) -> Job<serde_json::Value>;
    pub fn trakt_scrobble(&self, action: String, key: String, progress: f64)
        -> Job<serde_json::Value>;
}
```

Both sync modules define a `Status` and a `SyncReport`, so `lib.rs` re-exports them under
distinct names: `NuvioStatus`, `StremioStatus`, `NuvioSyncReport`, `StremioSyncReport`.

### 6.5 Player session (Rune owns playback)

Rune's `rune-media` video player exposes `play/pause/seek`, `time()`, `duration()`,
`state()`, volume, and text tracks. `duvy-core` therefore does not decode anything; it keeps
the session identity and the progress rules that used to live in `player.rs`
(`persist`, `FINISHED_AT`, watched marks).

```rust
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSnapshot {
    pub generation: u64,
    pub session: Option<PlaybackSession>,
    pub title: String,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub ended: bool,
    pub started: bool,
}

pub fn validate_media_url(url: &str) -> Result<(), String>; // kept from player.rs 617

impl DuvyCore {
    /// Starts a session and returns its generation. Emits an immediate PlayerTick.
    pub fn player_open(&self, session: PlaybackSession, title: String) -> u64;
    /// Called from the Rune app's poll loop with the Rune player's clock.
    /// Updates the in-memory snapshot, emits PlayerTick on change, and queues a
    /// progress save at most every 5 s (same cadence as the old ticker).
    pub fn player_progress(&self, position: f64, duration: f64, paused: bool, ended: bool);
    pub fn player_snapshot(&self) -> Option<PlaybackSnapshot>;
    /// Final save, emits PlayerClosed. Idempotent for a generation.
    pub fn player_close(&self) -> Option<u64>;
}
```

Dropped from the old `Snapshot`: mpv-only fields (`buffered`, `buffering`, `audio_tracks`,
`sub_tracks`, `chapters`, `media`, `error` from mpv). The Rune player supplies its own HUD
state; the core only needs what it persists.

---

## 7. Replacing Tauri's command layer and event emitter

### 7.1 Events (replaces `Emitter`)

All eight Tauri event names map to one enum:

```rust
// events.rs
#[derive(Clone, Debug)]
pub enum CoreEvent {
    AddonsChanged,
    SearchAddons { query: String, items: Vec<MetaPreview>, done: bool },
    PlayerTick(Box<PlaybackSnapshot>),
    PlayerEnded { reason: String },
    PlayerClosed { generation: u64 },
    UpdateProgress { downloaded: u64, total: Option<u64> }, // only if updates return
    UpdateAvailable(Box<UpdateInfo>),                       // only if updates return
    Error(String),                                          // was "app:error"
}

pub type Waker = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct EventBus {
    tx: tokio::sync::broadcast::Sender<CoreEvent>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl EventBus {
    pub fn new(capacity: usize) -> Self;
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<CoreEvent>;
    pub fn set_waker(&self, waker: Waker);
    pub fn emit(&self, event: CoreEvent); // send, then wake the UI
}
```

Why `broadcast`: `tokio` is already a dependency, `Sender` is `Send + Sync` (shareable from
player/background threads), receivers are independent (tests can subscribe alongside the
app), and `try_recv` is non-blocking. A slow UI may lag on `PlayerTick`; the receiver gets
`Lagged(n)` and can re-read `player_snapshot()`.

Mapping:

| Tauri event | CoreEvent | Emitted by |
| --- | --- | --- |
| `addons:changed` | `AddonsChanged` | seed defaults / addon writes |
| `search:addons` | `SearchAddons` | `search()` fan-out |
| `player:tick` | `PlayerTick` | `player_progress` |
| `player:ended` | `PlayerEnded` | `player_progress(ended = true)` |
| `player:closed` | `PlayerClosed` | `player_close` |
| `update:progress` | `UpdateProgress` | updates (if kept) |
| `update:available` | `UpdateAvailable` | updates (if kept) |
| `app:error` | `Error` | panic hook installed by the app |

### 7.2 Commands (replaces `#[tauri::command]` + `invoke`)

Two primitives instead of `invoke`:

```rust
// job.rs
pub struct Job<T> { rx: tokio::sync::oneshot::Receiver<Result<T, String>>, handle: JoinHandle<()> }

impl<T> Job<T> {
    pub fn poll(&mut self) -> Option<Result<T, String>>;  // non-blocking
    pub fn wait(self) -> Result<T, String>;               // blocking: tests / headless only
    pub fn abort(&self);
}

impl DuvyCore {
    fn spawn<F, T>(&self, work: F) -> Job<T>
    where F: Future<Output = Result<T, String>> + Send + 'static, T: Send + 'static;
    fn spawn_blocking<F, T>(&self, work: F) -> Job<T>
    where F: FnOnce() -> Result<T, String> + Send + 'static, T: Send + 'static;
}
```

SQLite work inside `Job`s goes through `tokio::task::spawn_blocking`, mirroring the old
`db_blocking` rule (`lib.rs` 592): one contended write must not stall the runtime.

### 7.3 Rune app wiring (concrete)

Rune's `AppSpec` has `setup: Option<fn(&mut S, Waker)>` and
`poll: Option<fn(&mut S, f64, &mut Tx) -> bool>`. Rune's `Waker` is
`Arc<dyn Fn() + Send + Sync>`, exactly the alias above, so it is passed through unchanged.

```rust
// duvy-app/src/main.rs (sketch)
struct State {
    core: DuvyCore,
    events: tokio::sync::broadcast::Receiver<CoreEvent>,
    home: Option<HomeFeed>,
    home_job: Option<Job<HomeFeed>>,
    search: SearchView,
    player: PlayerView,
    // ...
}

fn setup(state: &mut State, waker: rune::Waker) {
    state.core.events().set_waker(waker);
    state.home_job = Some(state.core.home_feed());
}

fn poll(state: &mut State, _now: f64, _tx: &mut Tx) -> bool {
    let mut changed = false;
    loop {
        match state.events.try_recv() {
            Ok(event) => changed |= state.apply(event),        // player tick, search chunk, ...
            Err(broadcast::error::TryRecvError::Empty) => break,
            Err(broadcast::error::TryRecvError::Lagged(_)) => {
                state.player.resync(state.core.player_snapshot());
            }
            Err(broadcast::error::TryRecvError::Closed) => break,
        }
    }
    if let Some(job) = state.home_job.as_mut()
        && let Some(result) = job.poll()
    {
        state.apply_home(result);
        state.home_job = None;
        changed = true;
    }
    // The Rune video player is polled here too; its clock feeds the core:
    if let Some(player) = &state.player.handle {
        state.core.player_progress(player.time(), player.duration().unwrap_or(0.0),
                                   !player.is_playing(), player.state() == PlayerState::Ended);
    }
    changed
}
```

This is the whole replacement: **broadcast events for streams, one-shot `Job<T>` handles for
request/response, and a waker so a background result schedules a Rune poll**. No command
registry, no IPC serialization, no webview.

### 7.4 Dialogs and confirmations

`tauri_plugin_dialog` (`confirm`, `lib.rs` 50) is dropped. Destructive facade calls take
`confirmed: bool` and return `Err("... cancelled".into())` when false:
`nuvio_sign_out`, `stremio_sign_out`, `trakt_disconnect`, `srv_remove`, and (if kept)
`update_install`. The Rune UI owns the dialog.

---

## 8. Dropped or changed surface

| Capability | Where | Decision |
| --- | --- | --- |
| `tauri-plugin-updater` (check, download, signature verify, install) | `updates.rs` 9-11, 94, 171-225; config in `tauri.conf.json` 35-44 | **Drop in v1.** Distribution/update is the Rune app's concern. If wanted later, re-add check-only: GitHub feed via reqwest, keep `same_version`/`retry_after` and their 2 tests, emit `UpdateAvailable`, never install. |
| `tauri-plugin-single-instance` | `lib.rs` 710-715 | **Drop.** No rival process opens a second WebView; if needed, the Rune app can use an OS mutex before `DuvyCore::open`. |
| `tauri-plugin-notification` | `updates.rs` 10, `announce` 268-272 | **Drop** with the updater. |
| `tauri-plugin-dialog` | `lib.rs` 34, `confirm` 50, callers | **Drop**; `confirmed: bool` parameters (section 7.4). |
| `tauri-plugin-opener` | `lib.rs` 716 | **Drop from core.** Rune has an open-url API for the UI. |
| libmpv player (`player.rs`) | whole file | **Drop.** Rune's video player does playback; keep `validate_media_url` and progress persistence in `player_session.rs`. |
| `player_frame` / `frame.rs` thumbnails | `frame.rs`, `commands.rs` 1675 | **Drop.** Seek previews need a decoder; revisit only if Rune exposes frame capture. |
| WebView window helpers: `raise_webview`, `refit_webview`, `set_window_frame`, `set_fullscreen`, `video_host`, window shadow | `lib.rs` 90-474, `commands.rs` 1651-1789 | **Drop.** Rune owns its window; `window_fullscreen` becomes a Rune UI action. |
| `PlayerSlot` poisoning/healing | `lib.rs` 506-590 | **Keep the idea** in `player_session::PlayerSlot` (poison-tolerant lock), with the same one-open-at-a-time guard. |
| mpv-only settings | `settings.rs` (`player_window`, `hardware_decoding`, `buffer_*`, subtitle style fields) | **Keep the fields** for database compatibility; the Rune player maps what it can and ignores the rest. No migration. |
| `mpv.log` | `player.rs` 715-719 | **Drop**; `playback.log` stays. |
| app data dir from Tauri | `lib.rs` 725, `commands.rs` 404 | **Change:** `CoreOptions.data_dir` is passed by the Rune app. |
| `env!("CARGO_PKG_VERSION")` | `commands.rs` 408 | **Change:** `CoreOptions.app_version`. |

---

## 9. Parallel work chunks

Rounds are sequential; chunks inside a round are disjoint and parallel. Each chunk owns
only the files listed. The coordinator merges and runs the gates at the end of each round.

```
Round A:  Chunk 1
Round B:  Chunk 2  ||  Chunk 3
Round C:  Chunk 4  ||  Chunk 5
Round D:  Chunk 6
```

### Chunk 1: Foundation (Round A)

Owns: `duvy-core/Cargo.toml`, `src/lib.rs`, `src/core.rs`, `src/events.rs`, `src/job.rs`,
`src/http.rs`, `src/platform.rs`, `src/json.rs`, `src/redact.rs`, `src/playback_log.rs`,
`src/secret.rs`, `src/api/mod.rs`, and the compiling stubs for every other module.

Must deliver:

- `CoreOptions`, `CoreError`, `DuvyCore::open/data_dir/events/subscribe/shutdown`, `Core`.
- `CoreEvent`, `EventBus`, `Waker`; `Job<T>` with `poll/wait/abort`.
- `http.rs`: move `http_client` (625), `client_builder`, `addon_client` (645), `GuardedResolver`
  (655), `redirect_policy` (691), `NET_STATS`, `note_request` out of `lib.rs`.
- `platform.rs`: `owner_only` moved from `lib.rs`.
- `lib.rs` module skeleton and re-exports so later chunks only edit their own files.
- Delete `src/main.rs` from `duvy-core`.

Interfaces exposed to later chunks:

```rust
impl DuvyCore {
    pub fn db(&self) -> &db::Db;                    // pub(crate)
    pub fn http(&self) -> &reqwest::Client;
    pub fn addon_http(&self) -> &reqwest::Client;
    pub fn settings_cached(&self) -> Settings;
    pub fn events(&self) -> EventBus;
    pub fn data_dir(&self) -> &Path;
}
```

Verification: `cargo check -p duvy-core`; `cargo test -p duvy-core json:: redact:: playback_log:: secret::`.

### Chunk 2: Store, settings, player session (Round B)

Owns: `src/db.rs`, `src/db_tests.rs`, `src/settings.rs`, `src/player_session.rs`, `src/api/player.rs`.

Must deliver:

- `db.rs` unchanged apart from `crate::platform::owner_only`.
- `SettingsCache` per section 5; `Settings` unchanged.
- `PlayerSlot` + `PlayerSession` + `PlaybackSnapshot`; progress save rules copied from
  `player.rs::persist` (1705): skip when no session, `duration <= 0`, `position <= 5`,
  or `track_progress` is off; mark watched at `FINISHED_AT`.
- `player_open/progress/snapshot/close` emitting `PlayerTick`, `PlayerEnded`, `PlayerClosed`.

Interfaces to honor: `SettingsCache::{new,get,set,invalidate}`;
`PlaybackSnapshot` fields from section 6.5; events from section 7.1.

Verification: `cargo test -p duvy-core db:: settings:: player_session::`
(47 store tests must still pass).

### Chunk 3: Discovery and protocol modules (Round B)

Owns: `src/addons.rs`, `src/models.rs`, `src/streams.rs`, `src/meta.rs`, `src/tmdb.rs`,
`src/parental.rs`, `src/api/discover.rs`.

Must deliver:

- Pure modules kept as-is except `crate::note_request` -> `crate::http::note_request`.
- `addons::fetch_manifest(http: &reqwest::Client, base: &str) -> Result<(Value, Manifest), String>`
  moved out of `commands.rs` (501) so `nuvio_sync` and `api/addons` can share it.
- `api/discover.rs` with the methods in section 6.2, preserving the fan-out budgets
  (`META_ADDON_BUDGET`, `META_REQUEST_CAP`, stream caps 45s/8s, subtitle 10s) and the
  progressive `SearchAddons` emission.
- Keep `HomeFeed`, `MetaDetails`, `PersonDetails`, etc. unchanged.
- Mark the two live-network tests in the old `reco_tests` (`cinemeta_search_answers_a_query`,
  `one_row_of_picks_never_repeats_history`) `#[ignore]` or move them to an integration test.

Verification: `cargo test -p duvy-core addons:: streams:: meta:: tmdb:: parental::`
and `cargo check -p duvy-core`.

### Chunk 4: Addons, library, sources (Round C)

Owns: `src/debrid.rs`, `src/servers.rs`, `src/skip.rs`, `src/api/addons.rs`,
`src/api/library.rs`, `src/api/sources.rs`.

Must deliver:

- Strip `#[tauri::command]`, `State<'_, AppState>`, `AppHandle`; each command becomes a
  `DuvyCore` method with the signatures in 6.1, 6.3.
- `fetch_manifest` callers use the `addons.rs` helper.
- `srv_remove`/`debrid`/`skip` tests updated to the new state fixture (no `PlayerSlot`).
- `app_info` uses `CoreOptions`; `net_stats`/`playback_log` stay sync.

Verification: `cargo test -p duvy-core debrid:: servers:: skip::` and `cargo check -p duvy-core`.

### Chunk 5: Accounts (Round C)

Owns: `src/nuvio_sync.rs`, `src/stremio_sync.rs`, `src/trakt.rs`, `src/api/accounts.rs`.

Must deliver:

- `AppState` parameters become `&DuvyCore` (via `&self` methods).
- `confirm` callers take `confirmed: bool`.
- `sync_all` keeps the Stremio-pull -> Nuvio-sync -> Stremio-push order (commands.rs 1901).
- Re-export aliases `NuvioStatus`, `StremioStatus`, `NuvioSyncReport`, `StremioSyncReport`.
- Keep the timestamp/dedup merge helpers and their tests untouched.

Verification: `cargo test -p duvy-core nuvio_sync:: stremio_sync:: trakt::` and
`cargo check -p duvy-core`.

### Chunk 6: Integration and cleanup (Round D)

Owns: `src/facade_tests.rs` (from `command_tests.rs`), deletion of the old files, `updates.rs`
decision, and the final gates. No other chunk may touch these.

Must deliver:

- `facade_tests.rs`: opens `DuvyCore` on a temp dir; keeps the library/addon/heal tests;
  adds one smoke test per facade group (settings round-trip, addon list, player session
  progress save on a temp DB).
- Delete `commands.rs`, `player.rs`, `frame.rs`, `updates.rs`, `main.rs`.
- Ensure no `tauri`, `libmpv`, `AppHandle`, `WebviewWindow`, `#[tauri::command]` remains
  anywhere in `duvy-core`.
- Update `duvy-rune/docs/CONVENTIONS.md` if module names changed (only if asked; the doc
  itself is not part of the port).

Verification (final gates):

```powershell
cargo check -p duvy-core
cargo test -p duvy-core
cargo clippy -p duvy-core -- -D warnings
cargo tree -p duvy-core | Select-String -Pattern 'tauri|libmpv'   # must print nothing
Select-String -Path duvy-rune/crates/duvy-core/src/*.rs -Pattern 'tauri|libmpv|AppHandle|WebviewWindow'  # must print nothing
```

---

## 10. Risks and open questions

- **Async boundary in Rune.** The `Job<T>` + broadcast design assumes the Rune app polls
  per frame (`AppSpec.poll`) and stores typed jobs in state. If Rune gains an awaitable task
  API later, `Job<T>` can implement it without changing the facade.
- **Player parity.** Rune's player does not expose audio-track lists or chapter metadata, so
  those parts of the old HUD cannot be ported 1:1. The plan keeps only what Rune provides.
- **Compatibility of `duvy.db`.** Keeping `Settings` and the store schema unchanged means the
  Rune app can open an existing Duvy database. Do not migrate `player_window`/mpv fields away.
- **Network tests.** `reco_tests` hit live Cinemeta; they must be `#[ignore]`d or moved out of
  the default `cargo test` path.
- **`updates.rs`.** Dropping it loses 2 unit tests. If parity matters, port it check-only.
- **Secret migration.** `secret.rs` keeps the legacy DPAPI/`enc1:` migration, so old rows still
  open on Windows. `duvy-core/Cargo.toml` must keep the matching windows-sys features.

---

## 11. Definition of done

1. `duvy-core` builds with no Tauri, WebView or libmpv dependency (verified by `cargo tree`).
2. Every backend capability the Rune UI needs is reachable through `DuvyCore`; no
   `#[tauri::command]` or `AppHandle` remains in the crate.
3. `cargo test -p duvy-core` passes: the 47 store tests, the parser/merge test suites, and
   the new facade smoke tests.
4. Events reach the Rune UI through `CoreEvent` + `EventBus`, and background results through
   `Job<T>`; the app's `setup` installs the waker and `poll` drains both.
5. `Settings` and the SQLite schema are unchanged, so an existing `duvy.db` opens.