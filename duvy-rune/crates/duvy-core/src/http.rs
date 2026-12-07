//! Outbound HTTP: one shared client, one guarded client for addons.

use std::time::Duration;

/// Outbound requests per host since the last read, so the app can report the
/// traffic it causes without logging a URL anywhere.
pub static NET_STATS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, u32>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

/// Count one request against its host. Unparseable URLs are skipped.
pub fn note_request(url: &str) {
    let Some(host) = url::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_string))
    else {
        return;
    };
    if let Ok(mut stats) = NET_STATS.lock() {
        *stats.entry(host).or_insert(0) += 1;
    }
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
        .user_agent("Duvy/0.1 (+https://github.com/SlasshyOverhere/Duvy)")
        .timeout(Duration::from_secs(18))
        .connect_timeout(Duration::from_secs(8))
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(16)
}

/// Addon traffic: the shared tuning plus a resolver that refuses names pointing
/// at this machine, its network, or a metadata endpoint. Literal addresses skip
/// the resolver, so `addons::is_blocked_host` and `redirect_allowed` cover them.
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
            if addrs.is_empty() {
                return Err(BoxError::from("that host resolved to nothing"));
            }
            // One internal answer is enough to distrust the whole name.
            if !local_name
                && addrs
                    .iter()
                    .any(|addr| crate::addons::is_blocked_ip(addr.ip()))
            {
                return Err(BoxError::from("refusing to connect to an internal address"));
            }
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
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
