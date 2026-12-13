//! Duvy: a performance-first desktop media hub.
//!
//! The Rust side owns everything that should never block the UI: the local
//! store, addon HTTP calls, metadata enrichment and playback control.

mod addons;
mod cloud;
mod commands;
mod cs3;
mod db;
mod debrid;
mod frame;
mod json;
mod meta;
mod models;
mod nuvio_sync;
mod parental;
mod playback_log;
mod scrapers;
mod player;
mod redact;
mod secret;
mod servers;
mod settings;
mod skip;
mod streams;
mod stremio_sync;
mod tmdb;
mod trakt;
mod updates;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;
use tauri::Emitter;
use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

pub struct AppState {
    pub db: db::Db,
    pub http: reqwest::Client,
    pub player: PlayerSlot,
    /// Decoded settings behind a generation counter; `None` means "read it again from the database".
    pub settings: RwLock<(u64, Option<settings::Settings>)>,
    /// Bumped per search: a stale stream stops emitting when it changes.
    pub search_gen: std::sync::atomic::AtomicU64,
    pub cloud: cloud::CloudState,
}

#[cfg(test)]
mod command_tests;
#[cfg(test)]
mod cloud_tests;
#[cfg(test)]
mod db_tests;

/// Irreversible actions ask first, in a native dialog no page script can press.
pub fn confirm(app: &tauri::AppHandle, title: &str, message: &str) -> bool {
    app.dialog()
        .message(message)
        .title(title)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Continue".to_string(),
            "Cancel".to_string(),
        ))
        .blocking_show()
}

/// A panic ends the process, so the hook is the last thing that can say why:
/// one line in the local journal, plus a report to the window while it lasts.
fn install_crash_hook(handle: tauri::AppHandle) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let detail = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".to_string());
        let message = match info.location() {
            Some(place) => format!("{detail} ({}:{})", place.file(), place.line()),
            None => detail,
        };
        playback_log::mark(format!("crash: {message}"));
        let _ = handle.emit("app:error", message);
        previous(info);
    }));
}

/// Keep the web layer above mpv's render window.
///
/// mpv's render window is created after the web view, so by default it becomes
/// the topmost child of the app window and would swallow every click meant for
/// the controls. The video surface is sunk to the bottom of the child z-order
/// and the web view is raised above it, so the picture leaves the page alone
/// even if the player reasserts itself later.
#[cfg(windows)]
pub fn raise_webview(host: isize) {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, GetClassNameW, HWND_BOTTOM, HWND_TOP, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };

    unsafe extern "system" fn collect(child: HWND, lparam: LPARAM) -> windows_sys::core::BOOL {
        let children = unsafe { &mut *(lparam as *mut Vec<HWND>) };
        children.push(child);
        1
    }

    fn class_of(child: HWND) -> String {
        let mut name = [0u16; 64];
        let len = unsafe { GetClassNameW(child, name.as_mut_ptr(), name.len() as i32) };
        if len <= 0 {
            return String::new();
        }
        // GetClassNameW can report more than the buffer holds when the class
        // name is long, and slicing past it aborts the app from a window event.
        let len = (len as usize).min(name.len());
        String::from_utf16_lossy(&name[..len])
    }

    let mut children: Vec<HWND> = Vec::new();
    unsafe {
        EnumChildWindows(
            host as HWND,
            Some(collect),
            &mut children as *mut _ as LPARAM,
        );
    }
    let named: Vec<(HWND, String)> = children
        .into_iter()
        .map(|child| (child, class_of(child)))
        .collect();

    // The video goes down first: raising the web view while the surface is
    // still on top can leave it above the controls on a slow frame.
    for (child, class) in &named {
        if class.starts_with("mpv") {
            unsafe {
                SetWindowPos(
                    *child,
                    HWND_BOTTOM,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                );
            }
        }
    }
    for (child, class) in &named {
        if class.starts_with("Chrome_WidgetWin") {
            unsafe {
                SetWindowPos(
                    *child,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                );
            }
        }
    }
}

#[cfg(not(windows))]
pub fn raise_webview(_host: isize) {}

/// Re-fit the web layer to the client rect.
///
/// A frame change that leaves the outer size alone (turning off the window
/// shadow, adding or dropping the caption) moves the client rect without a
/// size message, so the host keeps the old bounds and the band between the two
/// is painted with the window background. A synthetic size message re-runs the
/// host's own fit.
#[cfg(windows)]
pub fn refit_webview(host: isize) {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClientRect, SIZE_RESTORED, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SendMessageW, SetWindowPos, WM_SIZE,
    };
    let hwnd = host as HWND;
    let mut rect: RECT = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        // Recompute the non-client area so the frame flags just changed take
        // effect, then force the host's own fit for the new client rect.
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        if GetClientRect(hwnd, &mut rect) == 0 {
            return;
        }
        let packed = (rect.right as isize & 0xFFFF) | ((rect.bottom as isize & 0xFFFF) << 16);
        SendMessageW(hwnd, WM_SIZE, SIZE_RESTORED as usize, packed);
    }
}

#[cfg(not(windows))]
pub fn refit_webview(_host: isize) {}

/// Remove the accent frame Windows 11 paints around a window. A borderless
/// window stretched over the whole monitor otherwise keeps a light edge along
/// the bottom that reads as a strip in fullscreen.
#[cfg(windows)]
fn set_window_frame(hwnd: isize, borderless: bool) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
    };
    /// COLORREF for the app's own background, so the frame stops standing out.
    const BLACK: u32 = 0x0000_0000;
    const WHITE: u32 = 0x00FF_FFFF;
    const COLOR_DEFAULT: u32 = 0xFFFF_FFFF;
    const CORNER_DEFAULT: u32 = 0;
    let black = borderless;
    let set = |attribute: u32, value: u32, size: u32| unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd as HWND,
            attribute,
            &value as *const u32 as *const _,
            size,
        );
    };
    let word = std::mem::size_of::<u32>() as u32;
    set(
        DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
        black as u32,
        std::mem::size_of::<i32>() as u32,
    );
    set(
        DWMWA_CAPTION_COLOR as u32,
        if black { BLACK } else { COLOR_DEFAULT },
        word,
    );
    set(
        DWMWA_BORDER_COLOR as u32,
        if black { BLACK } else { COLOR_DEFAULT },
        word,
    );
    set(
        DWMWA_TEXT_COLOR as u32,
        if black { WHITE } else { COLOR_DEFAULT },
        word,
    );
    set(
        DWMWA_WINDOW_CORNER_PREFERENCE as u32,
        if black {
            DWMWCP_DONOTROUND as u32
        } else {
            CORNER_DEFAULT
        },
        word,
    );
}

#[cfg(not(windows))]
fn set_window_frame(_hwnd: isize, _borderless: bool) {}

/// Toggle a borderless, monitor-filling window.
///
/// The framework's own fullscreen path rewrites the window flags while the
/// video surface is presenting into the same window, and that round trip can
/// wedge the UI thread. Doing the style swap here keeps the whole change to one
/// placement call, and the exact previous style and position are restored on
/// the way back out.
///
/// Removing the caption changes the client insets without changing the outer
/// rect, so the host keeps the framed client size and leaves the last rows of
/// the window uncovered. Nudging the height by a pixel and back forces that
/// recalculation, and the transition is painted once at the end.
#[cfg(windows)]
pub fn set_fullscreen(host: isize, on: bool) -> bool {
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        BLACK_BRUSH, GetMonitorInfoW, GetStockObject, MONITOR_DEFAULTTONEAREST, MONITORINFO,
        MonitorFromWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW,
        RedrawWindow,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GCLP_HBRBACKGROUND, GWL_EXSTYLE, GWL_STYLE, GetClassLongPtrW, GetWindowLongPtrW,
        GetWindowPlacement,
        IsIconic, IsWindow, IsZoomed, SW_RESTORE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOOWNERZORDER, SWP_NOREDRAW, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetClassLongPtrW,
        SetWindowLongPtrW, SetWindowPlacement, SetWindowPos, ShowWindow, WINDOWPLACEMENT,
        WM_SETREDRAW, WS_CAPTION, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME, WS_EX_STATICEDGE,
        WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
    };

    type SavedPlacement = (isize, isize, isize, usize, WINDOWPLACEMENT);

    static SAVED: Mutex<Option<SavedPlacement>> = Mutex::new(None);

    let hwnd = host as HWND;
    unsafe {
        if IsWindow(hwnd) == 0 {
            return false;
        }

        if on {
            // One guard for the whole check-and-set: two enters must not race
            // into saving the borderless placement over the real one.
            let mut saved = match SAVED.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            if saved.is_some() {
                return true;
            }

            let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
            placement.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
            if GetWindowPlacement(hwnd, &mut placement) == 0 {
                return false;
            }
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            if style == 0 {
                return false;
            }
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let brush = GetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND);

            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return false;
            }

            *saved = Some((hwnd as isize, style, ex_style, brush, placement));
            drop(saved);

            // Anything the webview does not cover is erased with the class
            // brush, which is white by default and stays white on screen.
            SetClassLongPtrW(
                hwnd,
                GCLP_HBRBACKGROUND,
                GetStockObject(BLACK_BRUSH) as isize,
            );

            if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }

            let RECT {
                left,
                top,
                right,
                bottom,
            } = info.rcMonitor;
            let (width, height) = (right - left, bottom - top);

            SendMessageW(hwnd, WM_SETREDRAW, 0, 0);

            let chrome = (WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX)
                as isize;
            let edges =
                (WS_EX_DLGMODALFRAME | WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE)
                    as isize;
            SetWindowLongPtrW(hwnd, GWL_STYLE, style & !chrome);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style & !edges);

            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                left,
                top,
                width,
                height,
                SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_NOREDRAW,
            );
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                width,
                height - 1,
                SWP_NOMOVE
                    | SWP_NOZORDER
                    | SWP_NOOWNERZORDER
                    | SWP_NOACTIVATE
                    | SWP_FRAMECHANGED
                    | SWP_NOREDRAW,
            );
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                width,
                height,
                SWP_NOMOVE
                    | SWP_NOZORDER
                    | SWP_NOOWNERZORDER
                    | SWP_NOACTIVATE
                    | SWP_FRAMECHANGED
                    | SWP_NOREDRAW,
            );

            SendMessageW(hwnd, WM_SETREDRAW, 1, 0);
            RedrawWindow(
                hwnd,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_FRAME | RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW | RDW_ALLCHILDREN,
            );
            set_window_frame(host, true);
            refit_webview(host);
            true
        } else {
            let saved = match SAVED.lock() {
                Ok(mut guard) => guard.take(),
                Err(poisoned) => poisoned.into_inner().take(),
            };
            let Some((saved_hwnd, style, ex_style, brush, placement)) = saved else {
                // Already windowed: a second exit is a no-op, not a failure.
                return true;
            };
            if IsWindow(saved_hwnd as HWND) == 0 {
                return false;
            }
            let hwnd = saved_hwnd as HWND;
            // The class brush belongs to the whole window class: put it back.
            SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, brush as isize);

            SendMessageW(hwnd, WM_SETREDRAW, 0, 0);
            SetWindowLongPtrW(hwnd, GWL_STYLE, style);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style);
            SetWindowPlacement(hwnd, &placement);
            // A style change only takes effect once the frame is recomputed,
            // otherwise the window comes back still looking borderless.
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED
                    | SWP_NOMOVE
                    | SWP_NOSIZE
                    | SWP_NOZORDER
                    | SWP_NOOWNERZORDER
                    | SWP_NOACTIVATE
                    | SWP_NOREDRAW,
            );
            SendMessageW(hwnd, WM_SETREDRAW, 1, 0);
            set_window_frame(saved_hwnd, false);
            RedrawWindow(
                hwnd,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_FRAME | RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW | RDW_ALLCHILDREN,
            );
            refit_webview(saved_hwnd);
            true
        }
    }
}

#[cfg(not(windows))]
pub fn set_fullscreen(_host: isize, _on: bool) -> bool {
    false
}

/// Window handle mpv draws into, or `None` when there is nothing to embed in.
///
/// mpv renders into the app window's own client area, so the web layer above it
/// stays transparent during playback and React supplies the whole player UI.
pub fn video_host(app: &tauri::AppHandle) -> Option<isize> {
    let window = app.get_webview_window("main")?;
    #[cfg(windows)]
    {
        window.hwnd().ok().map(|hwnd| hwnd.0 as isize)
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        None
    }
}

/// Whether an mpv surface is currently attached to the window.
pub(crate) fn player_is_live(app: &tauri::AppHandle) -> bool {
    let Some(state) = app.try_state::<AppState>() else {
        return false;
    };
    player_slot(&state).is_some()
}

/// The one core attached to the window.
///
/// A panic inside a lock holder leaves the mutex poisoned for good, which would
/// answer "player is busy" until a restart. The core from that panic is dropped
/// once, and from then on the slot hands out its guard like any other.
pub struct PlayerSlot {
    core: Mutex<Option<player::Player>>,
    /// The live mpv core, kept after its Player handle stops so the next
    /// open reuses the same instance instead of spawning a second one onto
    /// the same surface (which leaves the first core's last frame painted).
    warm: Mutex<Option<Arc<player::Core>>>,
    healed: AtomicBool,
    /// An open in progress, so two IPC calls cannot spawn two cores.
    opening: AtomicBool,
}

impl PlayerSlot {
    pub fn new() -> Self {
        Self {
            core: Mutex::new(None),
            warm: Mutex::new(None),
            healed: AtomicBool::new(false),
            opening: AtomicBool::new(false),
        }
    }

    /// Keep this core for the next open. Replaces any parked core, whose
    /// instance the caller has already retired or stopped.
    pub fn park_warm(&self, core: Arc<player::Core>) {
        match self.warm.lock() {
            Ok(mut guard) => *guard = Some(core),
            Err(poisoned) => *poisoned.into_inner() = Some(core),
        }
    }

    /// Take the parked core back for reuse.
    pub fn take_warm(&self) -> Option<Arc<player::Core>> {
        match self.warm.lock() {
            Ok(mut guard) => guard.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        }
    }

    /// One open at a time: a second core would fight the first for the window.
    pub fn begin_open(&self) -> Option<Opening<'_>> {
        if self.opening.swap(true, Ordering::SeqCst) {
            return None;
        }
        Some(Opening(&self.opening))
    }
}

/// Clears the open-in-progress flag on every exit, an error included.
pub struct Opening<'a>(&'a AtomicBool);

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Default for PlayerSlot {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn player_slot(state: &AppState) -> MutexGuard<'_, Option<player::Player>> {
    match state.player.core.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            let mut guard = poisoned.into_inner();
            heal(&mut guard, &state.player.healed, "player slot was poisoned; dropped the core");
            guard
        }
    }
}

/// Drop what a panicking holder left behind, once. The poison flag is sticky, so
/// a later value written after the recovery must survive every later lock.
pub(crate) fn heal<T>(value: &mut Option<T>, healed: &AtomicBool, label: &str) {
    if !healed.swap(true, Ordering::Relaxed) {
        drop(value.take());
        playback_log::mark(label);
    }
}

/// Owner-only permissions for files holding history or credentials.
#[cfg(unix)]
pub(crate) fn owner_only(path: &std::path::Path) {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
    {
        Ok(file) => {
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        Err(error) => eprintln!("[fs] cannot restrict {}: {error}", path.display()),
    }
}

/// The files sit in the per-user app data directory, whose inherited ACL is
/// already owner-only.
#[cfg(not(unix))]
pub(crate) fn owner_only(_path: &std::path::Path) {}

/// Run SQLite work off the UI thread. Sync commands run on the main thread, so
/// one contended write there would freeze the window for the whole busy_timeout;
/// the async workers are no place for a blocking call either, hence the pool.
pub(crate) async fn db_blocking<T, F>(app: tauri::AppHandle, work: F) -> Result<T, String>
where
    F: FnOnce(&AppState) -> Result<T, String> + Send + 'static,
    T: Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        work(&state)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// One client for every outbound request: the same user agent Cinemeta expects,
/// and timeouts short enough that a dead host cannot hold a screen hostage.
pub fn http_client() -> reqwest::Client {
    client_builder()
        .redirect(redirect_policy())
        .build()
        .expect("the HTTP client should build")
}

fn client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .dns_resolver(GuardedResolver)
        .user_agent("Duvy/0.1 (+https://github.com/SlasshyOverhere/Duvy)")
        .timeout(Duration::from_secs(18))
        .connect_timeout(Duration::from_secs(8))
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(16)
}

/// Addon traffic: the shared tuning plus a resolver that refuses names pointing
/// at this machine, its network, or a metadata endpoint. Literal addresses skip
/// the resolver, so `commands::validate_target` and `redirect_allowed` cover them.
pub(crate) fn addon_client() -> reqwest::Client {
    static CLIENT: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(|| {
        client_builder()
            .dns_resolver(GuardedResolver)
            .redirect(redirect_policy())
            .build()
            .expect("the addon client should build")
    });
    CLIENT.clone()
}

/// The resolver's verdict: one internal answer distrusts the whole name,
/// unless the name itself already means this machine or its network.
fn resolve_verdict(
    local_name: bool,
    addrs: &[std::net::SocketAddr],
) -> Result<(), &'static str> {
    if addrs.is_empty() {
        return Err("that host resolved to nothing");
    }
    // A local name waives loopback/LAN answers only; hazardous destinations
    // (metadata, CGNAT, link-local) stay refused even for it.
    if addrs.iter().any(|addr| crate::addons::is_hazardous_ip(addr.ip()))
        || (!local_name && addrs.iter().any(|addr| crate::addons::is_local_ip(addr.ip())))
    {
        return Err("refusing to connect to an internal address");
    }
    Ok(())
}

struct GuardedResolver;

impl reqwest::dns::Resolve for GuardedResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        // The names that always mean this machine: local addons live there.
        let local_name = crate::addons::is_local_host(&host);
        Box::pin(async move {
            type BoxError = Box<dyn std::error::Error + Send + Sync>;
            let addrs = tokio::task::spawn_blocking(move || {
                use std::net::ToSocketAddrs;
                (host.as_str(), 0u16)
                    .to_socket_addrs()
                    .map(|found| found.collect::<Vec<_>>())
            })
            .await
            .map_err(|e| Box::new(e) as BoxError)?
            .map_err(|e| Box::new(e) as BoxError)?;
            resolve_verdict(local_name, &addrs).map_err(BoxError::from)?;
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// Bounded body read: the length header can lie and decompression inflates
/// before anything is handed back, so the cap is enforced while streaming.
pub(crate) async fn read_capped(
    mut response: reqwest::Response,
    cap: usize,
) -> Result<Vec<u8>, String> {
    if response
        .content_length()
        .is_some_and(|len| len > cap as u64)
    {
        return Err("the response was too large".into());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("request failed: {}", crate::redact::text(&e.to_string())))?
    {
        if body.len() + chunk.len() > cap {
            return Err("the response was too large".into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub(crate) async fn read_capped_text(
    response: reqwest::Response,
    cap: usize,
) -> Result<String, String> {
    let bytes = read_capped(response, cap).await?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Client for credential-bearing calls: redirects must stay on the origin
/// that received the secret. reqwest strips Authorization cross-host but
/// keeps custom headers and replays bodies on 307/308.
pub(crate) fn credential_client() -> reqwest::Client {
    static SHARED: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(|| {
        client_builder()
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                let stays = attempt.previous().last().is_some_and(|previous| {
                    let next = attempt.url();
                    previous.scheme() == next.scheme()
                        && previous.host_str() == next.host_str()
                        && previous.port_or_known_default() == next.port_or_known_default()
                });
                if stays && attempt.previous().len() < 3 {
                    attempt.follow()
                } else {
                    attempt.error("refusing to send credentials to another host")
                }
            }))
            .build()
            .expect("the credential client should build")
    });
    SHARED.clone()
}

fn redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        // Five hops is plenty for a CDN or a moved addon host.
        if attempt.previous().len() >= 5 {
            return attempt.error("too many redirects");
        }
        match crate::addons::redirect_allowed(attempt.previous(), attempt.url()) {
            Ok(()) => attempt.follow(),
            Err(reason) => attempt.error(reason),
        }
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        // First, before any window exists: a second launch hands its argv to the
        // instance already running and exits, instead of opening a rival player
        // onto the same database and window.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            // First of all: a panic anywhere below must still leave a line behind.
            install_crash_hook(app.handle().clone());
            let data_dir = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("the app data directory is unavailable: {e}"))?;
            std::fs::create_dir_all(&data_dir)?;
            // The journal exists before anything can fail, and a panic is the
            // one failure with nowhere else to go.
            playback_log::init(&data_dir);
            // One line at boot proves the bundled libmpv loads and its client
            // API matches, before any title is opened.
            match player::version() {
                Some(version) => playback_log::mark(format!("libmpv {version}")),
                None => playback_log::mark("libmpv did not answer; playback will fail"),
            }

            let db_path = data_dir.join("duvy.db");
            let connection = match db::open(&db_path) {
                Ok(connection) => connection,
                Err(error) => {
                    eprintln!("[startup] cannot open {}: {error}", db_path.display());
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.hide();
                    }
                    // setup runs on the event loop thread, so the dialog has to
                    // be queued and the exit taken from its callback.
                    app.dialog()
                        .message(format!(
                            "Duvy could not open its local database:\n\n{}\n\n{error}\n\nThe app will now close.",
                            db_path.display()
                        ))
                        .title("Duvy cannot start")
                        .kind(MessageDialogKind::Error)
                        .show(|_| std::process::exit(1));
                    return Ok(());
                }
            };
            let http = http_client();

            app.manage(AppState {
                db: db::Db(Mutex::new(connection)),
                http,
                player: PlayerSlot::new(),
                settings: RwLock::new((0, None)),
                search_gen: std::sync::atomic::AtomicU64::new(0),
                cloud: cloud::CloudState::new(),
            });

            updates::watch(app.handle().clone());
            // SlasshyVault parity: poll Drive for new files in the background.
            tauri::async_runtime::spawn(cloud::scan::background_poll(app.handle().clone()));
            // Orphan `.part` files and week-old finished download jobs.
            // Off the setup path: the sweep reads directories and the database.
            {
                let handle = app.handle().clone();
                let dir = data_dir.clone();
                tauri::async_runtime::spawn(async move {
                    cloud::downloads::startup_cleanup(&handle, &dir);
                });
            }
            // Cinemeta ships by default, the way Stremio and Nuvio do it.
            tauri::async_runtime::spawn(commands::seed_default_addons(app.handle().clone()));

            // The window itself stays opaque (a transparent window cannot host
            // the video surface); only the web layer is see-through, so the
            // picture mpv paints behind it is visible while the player route is
            // open and every other route paints its own background as usual.
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::playback_log,
            commands::settings_get,
            commands::settings_set,
            updates::update_check,
            updates::update_cached,
            updates::update_install,
            commands::addons_list,
            commands::addons_install,
            commands::addons_remove,
            commands::addons_set_enabled,
            commands::addons_move,
            commands::addons_refresh,
            scrapers::scrapers_list,
            scrapers::scrapers_install,
            scrapers::scraper_import_file,
            scrapers::scrapers_refresh,
            scrapers::scrapers_remove,
            scrapers::scrapers_set_enabled,
            scrapers::scrapers_set_group,
            scrapers::scraper_script,
            scrapers::scraper_http_fetch,
            scrapers::scraper_normalize,
            cs3::cloudstream_streams,
            cs3::cloudstream_test,
            commands::home_feed,
            commands::catalog,
            commands::search,
            commands::meta_details,
            commands::person_details,
            commands::cast_photos,
            commands::recommendations,
            commands::similar,
            commands::streams,
            commands::subtitles,
            commands::parental_guide,
            commands::library_list,
            commands::library_toggle,
            commands::progress_list,
            commands::progress_clear,
            commands::watched_set,
            commands::watched_list,
            commands::watched_marks,
            commands::watched_keys,
            commands::player_open,
            commands::player_state,
            commands::player_frame,
            commands::player_control,
            commands::player_stop,
            commands::player_subtitle,
            commands::window_fullscreen,
            commands::nuvio_status,
            commands::nuvio_sign_in,
            commands::nuvio_sign_out,
            commands::nuvio_set_profile,
            commands::nuvio_profiles,
            commands::nuvio_sync_now,
            commands::stremio_status,
            commands::stremio_sign_in,
            commands::stremio_sign_out,
            commands::stremio_sync_now,
            commands::sync_all,
            trakt::scrobble,
            skip::skip_get,
            skip::skip_lookup,
            servers::srv_list,
            servers::srv_add,
            servers::srv_remove,
            servers::srv_items,
            servers::srv_stream,
            trakt::status,
            trakt::begin,
            trakt::poll,
            trakt::disconnect,
            trakt::sync,
            debrid::providers,
            debrid::set_key,
            debrid::resolve,
            cloud::drive::cloud_drive_status,
            cloud::drive::cloud_drive_account,
            cloud::drive::cloud_drive_disconnect,
            cloud::oauth::cloud_drive_connect_start,
            cloud::oauth::cloud_drive_connect_finish,
            cloud::oauth::cloud_drive_cancel,
            cloud::settings::cloud_settings_get,
            cloud::settings::cloud_settings_set,
            cloud::library::cloud_folders,
            cloud::library::cloud_notifications,
            cloud::library::cloud_notifications_mark_read,
            cloud::library::cloud_drive_folders,
            cloud::library::cloud_add_folder,
            cloud::library::cloud_remove_folder,
            cloud::local::cloud_local_folders,
            cloud::local::cloud_add_local_folder,
            cloud::local::cloud_remove_local_folder,
            cloud::local::cloud_scan_local_folder,
            cloud::local::cloud_scan_local_all,
            cloud::library::cloud_library,
            cloud::library::cloud_episodes,
            cloud::library::cloud_media_info,
            cloud::library::cloud_recently_added,
            cloud::library::cloud_continue_watching,
            cloud::library::cloud_stats,
            cloud::library::cloud_search,
            cloud::library::cloud_update_progress,
            cloud::library::cloud_clear_progress,
            cloud::library::cloud_mark_complete,
            cloud::library::cloud_fix_match,
            cloud::library::cloud_refresh_series,
            cloud::scan::cloud_scan_folder,
            cloud::scan::cloud_scan_all,
            cloud::scan::cloud_check_changes,
            cloud::scan::cloud_scan_status,
            cloud::scan::cloud_cancel_scan,
            cloud::scan::cloud_delete_from_drive,
            cloud::playback::cloud_stream_url,
            cloud::playback::cloud_streams_for,
            cloud::playback::cloud_stop_stream,
            cloud::library::cloud_cache_info,
            cloud::library::cloud_cache_clear,
            cloud::library::cloud_cache_cleanup,
            cloud::ddl::cloud_ddl_validate,
            cloud::ddl::cloud_ddl_index,
            cloud::ddl::cloud_ddl_sources,
            cloud::ddl::cloud_ddl_media,
            cloud::ddl::cloud_ddl_check,
            cloud::ddl::cloud_ddl_refresh,
            cloud::ddl::cloud_ddl_delete,
            cloud::downloads::cloud_downloads_list,
            cloud::downloads::cloud_download_start,
            cloud::downloads::cloud_download_cancel,
            cloud::downloads::cloud_download_delete,
            cloud::downloads::cloud_download_clear,
            cloud::downloads::cloud_download_open,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Duvy");

    app.run(|handle, event| {
        match event {
            tauri::RunEvent::Exit => {
                if let Some(state) = handle.try_state::<AppState>() {
                    // Take it out first: the core's teardown runs on drop and
                    // must not happen under the slot guard.
                    let doomed = player_slot(&state).take();
                    drop(doomed);
                }
            }
            // mpv's render window is created after the web layer, so any event
            // that rebuilds the child tree can put it back on top and swallow
            // every click. Re-raise the web layer while something is playing.
            tauri::RunEvent::WindowEvent { event, .. } => {
                let resized = matches!(event, tauri::WindowEvent::Resized(_));
                let focused = matches!(event, tauri::WindowEvent::Focused(true));
                if (resized || focused)
                    && player_is_live(handle)
                    && let Some(host) = video_host(handle)
                {
                    raise_webview(host);
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod resolver_tests {
    use super::resolve_verdict;
    use std::net::SocketAddr;

    fn addr(text: &str) -> SocketAddr {
        text.parse().expect("socket addr")
    }

    #[test]
    fn one_internal_answer_distrusts_the_whole_name() {
        let mixed = [addr("93.184.216.34:443"), addr("10.0.0.5:443")];
        assert!(resolve_verdict(false, &mixed).is_err());
        assert!(resolve_verdict(false, &[]).is_err());
        assert!(resolve_verdict(false, &[addr("93.184.216.34:443")]).is_ok());
        // Local names keep working against their own network.
        assert!(resolve_verdict(true, &mixed).is_ok());
    }
}
