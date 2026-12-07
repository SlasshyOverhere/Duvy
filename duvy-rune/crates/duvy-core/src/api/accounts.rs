//! Accounts facade: Nuvio, Stremio and Trakt sessions plus the combined sync.

use serde_json::Value;

use crate::core::DuvyCore;
use crate::job::Job;
use crate::nuvio_sync::{self, NuvioProfile};
use crate::stremio_sync;
use crate::trakt::{self, TraktStatus};
use crate::{NuvioStatus, NuvioSyncReport, StremioStatus, StremioSyncReport};

impl DuvyCore {
    pub fn nuvio_status(&self) -> Result<NuvioStatus, String> {
        let settings = self.settings_cached();
        let conn = self.db().conn();
        Ok(nuvio_sync::status(&conn, &settings))
    }

    pub fn nuvio_sign_in(
        &self,
        email: String,
        password: String,
        sign_up: Option<bool>,
    ) -> Job<NuvioStatus> {
        let core = self.clone();
        self.spawn(async move {
            nuvio_sync::sign_in(&core, &email, &password, sign_up.unwrap_or(false)).await?;
            // First sync right after sign-in so the other devices land immediately.
            let _ = nuvio_sync::sync_now(&core).await;
            let settings = core.settings_cached();
            let conn = core.db().conn();
            Ok(nuvio_sync::status(&conn, &settings))
        })
    }

    pub fn nuvio_sign_out(&self, confirmed: bool) -> Job<()> {
        let core = self.clone();
        self.spawn_blocking(move || {
            if !confirmed {
                return Err("Sign out cancelled".into());
            }
            nuvio_sync::sign_out(&core)
        })
    }

    pub fn nuvio_set_profile(&self, index: i64) -> Job<()> {
        let core = self.clone();
        self.spawn(async move { nuvio_sync::set_profile(&core, index).await })
    }

    pub fn nuvio_profiles(&self) -> Job<Vec<NuvioProfile>> {
        let core = self.clone();
        self.spawn(async move { nuvio_sync::profiles(&core).await })
    }

    pub fn nuvio_sync_now(&self) -> Job<NuvioSyncReport> {
        let core = self.clone();
        self.spawn(async move { nuvio_sync::sync_now(&core).await })
    }

    pub fn stremio_status(&self) -> Result<StremioStatus, String> {
        let conn = self.db().conn();
        Ok(stremio_sync::status(&conn))
    }

    pub fn stremio_sign_in(&self, email: String, password: String) -> Job<StremioStatus> {
        let core = self.clone();
        self.spawn(async move {
            stremio_sync::sign_in(&core, &email, &password).await?;
            // First sync right after sign-in so the account lands immediately.
            let _ = stremio_sync::sync_now(&core).await;
            let conn = core.db().conn();
            Ok(stremio_sync::status(&conn))
        })
    }

    pub fn stremio_sign_out(&self, confirmed: bool) -> Job<()> {
        let core = self.clone();
        self.spawn_blocking(move || {
            if !confirmed {
                return Err("Sign out cancelled".into());
            }
            stremio_sync::sign_out(&core)
        })
    }

    pub fn stremio_sync_now(&self) -> Job<StremioSyncReport> {
        let core = self.clone();
        self.spawn(async move { stremio_sync::sync_now(&core).await })
    }

    /// One pass that converges all three stores: Stremio's rows land locally,
    /// the Nuvio pass pushes that union, then Stremio receives Nuvio's rows.
    pub fn sync_all(&self) -> Job<()> {
        let core = self.clone();
        self.spawn(async move {
            let settings = core.settings_cached();
            let (stremio, nuvio) = {
                let conn = core.db().conn();
                (
                    stremio_sync::status(&conn).signed_in,
                    nuvio_sync::status(&conn, &settings).signed_in,
                )
            };
            if stremio {
                let _ = stremio_sync::pull_and_merge(&core).await;
            }
            if nuvio {
                let _ = nuvio_sync::sync_now(&core).await;
            }
            if stremio {
                let _ = stremio_sync::push(&core).await;
            }
            Ok(())
        })
    }

    pub fn trakt_status(&self) -> Result<TraktStatus, String> {
        trakt::status(self)
    }

    pub fn trakt_begin(
        &self,
        client_id: Option<String>,
        client_secret: Option<String>,
    ) -> Job<TraktStatus> {
        let core = self.clone();
        self.spawn(async move { trakt::begin(&core, client_id, client_secret).await })
    }

    pub fn trakt_poll(&self) -> Job<TraktStatus> {
        let core = self.clone();
        self.spawn(async move { trakt::poll(&core).await })
    }

    pub fn trakt_disconnect(&self, confirmed: bool) -> Job<()> {
        let core = self.clone();
        self.spawn(async move { trakt::disconnect(&core, confirmed).await })
    }

    pub fn trakt_sync(&self) -> Job<Value> {
        let core = self.clone();
        self.spawn(async move { trakt::sync(&core).await })
    }

    pub fn trakt_scrobble(&self, action: String, key: String, progress: f64) -> Job<Value> {
        let core = self.clone();
        self.spawn(async move { trakt::scrobble(&core, action, key, progress).await })
    }
}
