//! Platform-specific file and directory helpers.

use std::path::Path;

/// Create the per-user data directory if it is missing.
pub(crate) fn ensure_data_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)
}

/// Owner-only permissions for files holding history or credentials.
#[cfg(unix)]
pub(crate) fn owner_only(path: &Path) {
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
pub(crate) fn owner_only(_path: &Path) {}
