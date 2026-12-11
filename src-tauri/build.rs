use std::path::{Path, PathBuf};

/// Every command the window may invoke. The ACL refuses any other name.
const COMMANDS: &[&str] = &[
    "app_info",
    "net_stats",
    "playback_log",
    "settings_get",
    "settings_set",
    "update_check",
    "update_cached",
    "update_install",
    "addons_list",
    "addons_install",
    "addons_remove",
    "addons_set_enabled",
    "addons_move",
    "addons_refresh",
    "home_feed",
    "catalog",
    "search",
    "meta_details",
    "person_details",
    "cast_photos",
    "recommendations",
    "similar",
    "streams",
    "subtitles",
    "parental_guide",
    "library_list",
    "library_toggle",
    "progress_list",
    "progress_for",
    "progress_clear",
    "watched_set",
    "watched_list",
    "watched_marks",
    "watched_keys",
    "player_open",
    "player_state",
    "player_frame",
    "player_control",
    "player_stop",
    "player_subtitle",
    "window_fullscreen",
    "nuvio_status",
    "nuvio_sign_in",
    "nuvio_sign_out",
    "nuvio_set_profile",
    "nuvio_profiles",
    "nuvio_sync_now",
    "stremio_status",
    "stremio_sign_in",
    "stremio_sign_out",
    "stremio_sync_now",
    "sync_all",
    "scrobble",
    "check_cache",
    "skip_get",
    "skip_lookup",
    "skip_set",
    "srv_list",
    "srv_add",
    "srv_remove",
    "srv_items",
    "srv_stream",
    "status",
    "begin",
    "poll",
    "disconnect",
    "sync",
    "providers",
    "set_key",
    "resolve",
    "cloud_drive_status",
    "cloud_drive_account",
    "cloud_drive_disconnect",
    "cloud_drive_connect_start",
    "cloud_drive_connect_finish",
    "cloud_drive_cancel",
    "cloud_settings_get",
    "cloud_settings_set",
    "cloud_folders",
    "cloud_notifications",
    "cloud_notifications_mark_read",
    "cloud_drive_folders",
    "cloud_add_folder",
    "cloud_remove_folder",
    "cloud_library",
    "cloud_episodes",
    "cloud_media_info",
    "cloud_recently_added",
    "cloud_continue_watching",
    "cloud_stats",
    "cloud_search",
    "cloud_resume_info",
    "cloud_update_progress",
    "cloud_clear_progress",
    "cloud_mark_complete",
    "cloud_fix_match",
    "cloud_refresh_series",
    "cloud_scan_folder",
    "cloud_scan_all",
    "cloud_check_changes",
    "cloud_scan_status",
    "cloud_cancel_scan",
    "cloud_archive_index",
    "cloud_delete_from_drive",
    "cloud_stream_url",
    "cloud_streams_for",
    "cloud_stop_stream",
    "cloud_cache_info",
    "cloud_cache_clear",
    "cloud_cache_cleanup",
    "cloud_ddl_validate",
    "cloud_ddl_index",
    "cloud_ddl_sources",
    "cloud_ddl_media",
    "cloud_ddl_check",
    "cloud_ddl_refresh",
    "cloud_ddl_delete",
    "cloud_downloads_list",
    "cloud_download_start",
    "cloud_download_cancel",
    "cloud_download_delete",
    "cloud_download_clear",
    "cloud_download_open",
    "cloud_duplicates",
    "cloud_merge_duplicates",
    "cloud_sync_validate",
    "cloud_sync_fix",
    "cloud_cleanup_missing_metadata",
    "cloud_repair_paths",
];

fn main() {
    // libmpv2-sys emits `rustc-link-lib=mpv`; the import library and the
    // runtime DLL live here, outside git. See scripts/fetch-libmpv.ps1.
    // Android links its own libmpv.so (scripts/fetch-libmpv-android.ps1);
    // the Windows import library must not enter an NDK link.
    let target = std::env::var("TARGET").unwrap_or_default();
    let desktop = !target.contains("android") && !target.contains("ios");
    if desktop {
        let lib = PathBuf::from("libmpv");
        println!("cargo:rustc-link-search=native={}", lib.display());
        println!("cargo:rerun-if-changed=libmpv/mpv.lib");
        println!("cargo:rerun-if-changed=libmpv/libmpv-2.dll");
        copy_runtime(&lib);
    } else if target.contains("android") {
        // libmpv.so per ABI under libmpv/android/<abi>/ (fetch script).
        let abi = match target.as_str() {
            "aarch64-linux-android" => "arm64-v8a",
            "armv7-linux-androideabi" => "armeabi-v7a",
            "i686-linux-android" => "x86",
            "x86_64-linux-android" => "x86_64",
            _ => "arm64-v8a",
        };
        let lib = PathBuf::from("libmpv/android").join(abi);
        println!("cargo:rustc-link-search=native={}", lib.display());
        println!("cargo:rerun-if-changed={}", lib.join("libmpv.so").display());
    } else {
        println!("cargo:rerun-if-changed=libmpv/android");
    }
    comctl6_for_tests();

    let attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS));
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}

/// Test binaries get no manifest, so ComCtl32 v6 symbols such as
/// `TaskDialogIndirect` fail to bind. The app binary gets its manifest from
/// tauri-build; tests need this link arg. Cargo has no test target here, so
/// `rustc-link-arg-tests` is rejected and the general form is used.
#[cfg(windows)]
fn comctl6_for_tests() {
    // The manifest dependency is a Windows-host concept; an NDK clang on a
    // Windows host must never see the MSVC link arg.
    if !std::env::var("TARGET").unwrap_or_default().contains("windows") {
        return;
    }
    println!(
        "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' \
         name='Microsoft.Windows.Common-Controls' version='6.0.0.0' \
         processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
    );
}

#[cfg(not(windows))]
fn comctl6_for_tests() {}

/// Windows resolves the DLL from the executable's folder, so a dev run needs a
/// copy beside the exe. `bundle.resources` does the same for installers.
fn copy_runtime(lib: &Path) {
    let dll = lib.join("libmpv-2.dll");
    if !dll.exists() {
        println!("cargo:warning=libmpv is missing; run scripts/fetch-libmpv.ps1 before building");
        return;
    }
    // OUT_DIR is <target>/<profile>/build/<crate>/out, so the profile dir is
    // three levels up. Shared by debug and release.
    let Some(profile) = std::env::var_os("OUT_DIR")
        .map(PathBuf::from)
        .and_then(|out| out.ancestors().nth(3).map(Path::to_path_buf))
    else {
        println!("cargo:warning=OUT_DIR is not set; skipping the libmpv runtime copy");
        return;
    };
    // An identical copy is left alone: a dev build that is already running
    // holds this DLL open, and rewriting it fails the whole build. A source
    // newer than the copy means the DLL was fetched again, so it is rewritten.
    let dst = profile.join("libmpv-2.dll");
    let up_to_date = match (dll.metadata(), dst.metadata()) {
        (Ok(src), Ok(copy)) => src.len() == copy.len() && copy.modified().ok() >= src.modified().ok(),
        _ => false,
    };
    if !up_to_date
        && let Err(error) = std::fs::copy(&dll, &dst)
    {
        println!(
            "cargo:warning=could not copy libmpv-2.dll to {}: {error}",
            dst.display()
        );
    }
}
