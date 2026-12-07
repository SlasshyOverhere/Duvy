//! Sources facade: debrid accounts, skip markers and media servers.

use crate::core::DuvyCore;
use crate::debrid;
use crate::job::Job;
use crate::servers::{self, Server, ServerItem};
use crate::skip::{self, SkipEntry};

impl DuvyCore {
    pub fn debrid_providers(&self) -> Result<Vec<debrid::Provider>, String> {
        debrid::providers(self.db())
    }

    pub fn debrid_set_key(&self, provider: String, key: String) -> Job<()> {
        let core = self.clone();
        self.spawn(async move { debrid::set_key(core.http(), core.db(), provider, key).await })
    }

    pub fn debrid_resolve(&self, url: String) -> Job<String> {
        let core = self.clone();
        self.spawn(async move { debrid::resolve(core.http(), core.db(), url).await })
    }

    pub fn debrid_check_cache(&self, source: String) -> Job<bool> {
        let core = self.clone();
        self.spawn(async move { debrid::check_cache(core.http(), core.db(), source).await })
    }

    pub fn skip_get(&self, meta_id: String) -> Result<Option<SkipEntry>, String> {
        skip::get(self.db(), meta_id)
    }

    pub fn skip_set(&self, meta_id: String, entry: SkipEntry) -> Result<Option<SkipEntry>, String> {
        skip::set(self.db(), meta_id, entry)
    }

    pub fn skip_lookup(
        &self,
        imdb_id: String,
        season: Option<u32>,
        episode: Option<u32>,
    ) -> Job<Option<SkipEntry>> {
        let core = self.clone();
        self.spawn(async move { skip::lookup(core.http(), imdb_id, season, episode).await })
    }

    pub fn srv_list(&self) -> Result<Vec<Server>, String> {
        servers::list(self.db())
    }

    pub fn srv_add(
        &self,
        kind: String,
        url: String,
        username: String,
        password: String,
    ) -> Job<Vec<Server>> {
        let core = self.clone();
        self.spawn(async move {
            servers::add(core.http(), core.db(), kind, url, username, password).await
        })
    }

    pub fn srv_remove(&self, id: String, confirmed: bool) -> Job<Vec<Server>> {
        let core = self.clone();
        self.spawn_blocking(move || servers::remove(core.db(), id, confirmed))
    }

    pub fn srv_items(
        &self,
        id: String,
        kind: Option<String>,
        parent_id: Option<String>,
    ) -> Job<Vec<ServerItem>> {
        let core = self.clone();
        self.spawn(async move { servers::items(core.db(), id, kind, parent_id).await })
    }

    pub fn srv_stream(&self, id: String, item_id: String) -> Job<String> {
        let core = self.clone();
        self.spawn_blocking(move || servers::stream(core.db(), id, item_id))
    }

    pub fn resolve_stream_handle(&self, handle: String) -> Job<String> {
        let core = self.clone();
        self.spawn(async move { servers::resolve_stream(core.db(), &handle).await })
    }
}
