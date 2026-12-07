//! Addons facade: list, install, refresh, reorder, remove, and the first-run
//! seed of the bundled metadata addon.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::addons::{self, Manifest};
use crate::core::DuvyCore;
use crate::db::{self, StoredAddon};
use crate::events::CoreEvent;
use crate::job::Job;
use crate::models::AddonInfo;
use crate::settings::Settings;

/// Installed once on first launch, the way both upstream apps do it.
/// OpenSubtitles is already queried directly by `subtitles`, so it is not here.
const DEFAULT_ADDONS: &[&str] = &["https://v3-cinemeta.strem.io"];

fn addon_info(addon: &StoredAddon) -> AddonInfo {
    let manifest = Manifest::deserialize(&addon.manifest).unwrap_or_default();
    let configuration_required = behavior_hint(&manifest, "configurationRequired");
    let configurable = behavior_hint(&manifest, "configurable").unwrap_or(false);
    AddonInfo {
        url: addon.url.clone(),
        addon_id: addon.addon_id.clone(),
        name: if manifest.name.is_empty() {
            addon.name.clone()
        } else {
            manifest.name.clone()
        },
        version: manifest.version.clone(),
        description: manifest.description.clone(),
        logo: manifest.logo.clone(),
        enabled: addon.enabled,
        types: manifest.types.clone(),
        // Sorted, so the tag row keeps its order between refreshes.
        resources: manifest
            .resources
            .iter()
            .map(|r| r.name().to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        catalogs: manifest.catalogs.clone(),
        configure_url: (configurable || configuration_required.unwrap_or(false))
            .then(|| format!("{}/configure", addon_base(&addon.url))),
        configuration_required,
    }
}

fn behavior_hint(manifest: &Manifest, key: &str) -> Option<bool> {
    manifest
        .behavior_hints
        .as_ref()
        .and_then(|hints| hints.get(key))
        .and_then(Value::as_bool)
}

fn addon_base(url: &str) -> &str {
    url.strip_suffix("/manifest.json").unwrap_or(url)
}

/// Write a freshly fetched manifest and hand back the row as the UI sees it.
fn store_addon(
    core: &DuvyCore,
    base: &str,
    manifest: &Manifest,
    value: &Value,
) -> Result<AddonInfo, String> {
    let conn = core.db().conn();
    db::upsert_addon(&conn, base, &manifest.id, &manifest.name, value)
        .map_err(|e| e.to_string())?;
    let addons = db::list_addons(&conn).map_err(|e| e.to_string())?;
    let stored = addons
        .iter()
        .find(|a| a.url == base)
        .ok_or("Addon was not stored")?;
    Ok(addon_info(stored))
}

async fn install(core: &DuvyCore, url: String) -> Result<AddonInfo, String> {
    let base = addons::normalize_addon_url(&url);
    if base.is_empty() {
        return Err("Enter an addon URL".into());
    }
    let (value, manifest) = addons::fetch_manifest(core.addon_http(), &base).await?;
    store_addon(core, &base, &manifest, &value)
}

/// Re-read the manifest of an installed addon. The row is only touched once the
/// new manifest has been fetched and parsed.
async fn refresh(core: &DuvyCore, url: String) -> Result<AddonInfo, String> {
    let base = addons::normalize_addon_url(&url);
    if base.is_empty() {
        return Err("Enter an addon URL".into());
    }
    let (value, manifest) = addons::fetch_manifest(core.addon_http(), &base)
        .await
        .map_err(|e| format!("Refresh failed: {e}"))?;
    store_addon(core, &base, &manifest, &value)
}

/// The body the remove command wraps, reachable from a test without a core.
pub(crate) fn addons_remove_in(store: &db::Db, url: &str) -> Result<(), String> {
    let conn = store.conn();
    db::remove_addon(&conn, url).map_err(|e| e.to_string())
}

/// Install the bundled metadata addon once, so a fresh profile has catalogs and
/// keyless search without the user installing anything.
async fn seed(core: &DuvyCore) -> Result<(), String> {
    if core.settings_cached().defaults_seeded {
        return Ok(());
    }

    let mut installed = 0usize;
    for base in DEFAULT_ADDONS {
        match addons::fetch_manifest(core.addon_http(), base).await {
            Ok((value, manifest)) => match store_addon(core, base, &manifest, &value) {
                Ok(_) => installed += 1,
                Err(e) => eprintln!(
                    "[startup] cannot store {}: {}",
                    crate::redact::url(base),
                    crate::redact::text(&e)
                ),
            },
            Err(e) => eprintln!(
                "[startup] cannot install {}: {}",
                crate::redact::url(base),
                crate::redact::text(&e)
            ),
        }
    }
    if installed == 0 {
        // Offline on first launch: try again next time instead of staying empty.
        return Ok(());
    }
    {
        let conn = core.db().conn();
        let mut settings = Settings::load(&conn);
        settings.defaults_seeded = true;
        if let Err(e) = settings.save(&conn) {
            eprintln!(
                "[startup] cannot record default addons: {}",
                crate::redact::text(&e)
            );
        }
    }
    core.settings_cache().invalidate();
    // The UI loaded its addon list before this finished.
    core.events().emit(CoreEvent::AddonsChanged);
    Ok(())
}

impl DuvyCore {
    pub fn addons_list(&self) -> Result<Vec<AddonInfo>, String> {
        let conn = self.db().conn();
        let addons = db::list_addons(&conn).map_err(|e| e.to_string())?;
        Ok(addons.iter().map(addon_info).collect())
    }

    pub fn addons_install(&self, url: String) -> Job<AddonInfo> {
        let core = self.clone();
        self.spawn(async move { install(&core, url).await })
    }

    pub fn addons_refresh(&self, url: String) -> Job<AddonInfo> {
        let core = self.clone();
        self.spawn(async move { refresh(&core, url).await })
    }

    pub fn addons_move(&self, url: String, delta: i32) -> Job<Vec<AddonInfo>> {
        let core = self.clone();
        self.spawn_blocking(move || {
            let conn = core.db().conn();
            db::move_addon(&conn, &url, delta).map_err(|e| e.to_string())?;
            let addons = db::list_addons(&conn).map_err(|e| e.to_string())?;
            Ok(addons.iter().map(addon_info).collect())
        })
    }

    pub fn addons_remove(&self, url: String) -> Job<()> {
        let core = self.clone();
        self.spawn_blocking(move || addons_remove_in(core.db(), &url))
    }

    pub fn addons_set_enabled(&self, url: String, enabled: bool) -> Job<()> {
        let core = self.clone();
        self.spawn_blocking(move || {
            let conn = core.db().conn();
            db::set_addon_enabled(&conn, &url, enabled).map_err(|e| e.to_string())
        })
    }

    /// First-run seed, started by `open`; a no-op once the flag is set.
    pub(crate) fn seed_default_addons(&self) {
        let core = self.clone();
        self.spawn(async move { seed(&core).await });
    }
}

#[cfg(test)]
mod tests {
    use crate::core::{CoreOptions, DuvyCore};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A temp data directory that removes itself.
    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            Self {
                path: std::env::temp_dir()
                    .join(format!("duvy-addons-facade-{}-{id}", std::process::id())),
            }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn core() -> (TempDir, DuvyCore) {
        let dir = TempDir::new();
        let core = DuvyCore::open(CoreOptions {
            seed_default_addons: false,
            ..CoreOptions::new(dir.path(), "test")
        })
        .expect("core opens");
        (dir, core)
    }

    #[test]
    fn a_fresh_core_lists_no_addons_and_moves_nothing() {
        let (_dir, core) = core();
        assert!(core.addons_list().expect("list").is_empty());
        let moved = core
            .addons_move("https://example.invalid".into(), 1)
            .wait()
            .expect("move");
        assert!(moved.is_empty());
        core.addons_remove("https://example.invalid".into())
            .wait()
            .expect("removing a missing addon is a no-op");
    }
}
