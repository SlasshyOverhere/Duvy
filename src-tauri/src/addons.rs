//! Stremio-compatible addon protocol client.
//!
//! An addon is any HTTP service that serves the open Stremio addon
//! protocol (`/manifest.json`, `/catalog/...`, `/meta/...`, `/stream/...`,
//! `/subtitles/...`). Nothing here ships content: the user brings their own
//! addon URLs.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::net::IpAddr;
use url::Url;

// ---------------------------------------------------------------------------
// Protocol models
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct CatalogDef {
    #[serde(rename = "type", default)]
    pub media_type: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub extra: Vec<ExtraProp>,
    #[serde(default)]
    pub genres: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExtraProp {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub is_required: bool,
    #[serde(default)]
    pub options: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(untagged)]
pub enum ResourceRef {
    Name(String),
    Detailed {
        #[serde(default)]
        name: String,
        #[serde(default)]
        types: Vec<String>,
        // The protocol spells this `idPrefixes`; without the rename the field is
        // silently dropped and every addon looks like it supports every id.
        #[serde(default, rename = "idPrefixes")]
        id_prefixes: Option<Vec<String>>,
    },
}

impl ResourceRef {
    pub fn name(&self) -> &str {
        match self {
            ResourceRef::Name(name) => name,
            ResourceRef::Detailed { name, .. } => name,
        }
    }

    fn supports_type(&self, media_type: &str) -> bool {
        match self {
            ResourceRef::Name(_) => true,
            ResourceRef::Detailed { types, .. } => {
                types.is_empty() || types.iter().any(|t| t == media_type)
            }
        }
    }

    fn supports_id(&self, id: &str) -> bool {
        match self {
            ResourceRef::Name(_) => true,
            ResourceRef::Detailed { id_prefixes, .. } => match id_prefixes {
                None => true,
                Some(prefixes) => prefixes.iter().any(|p| id.starts_with(p)),
            },
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub logo: Option<String>,
    #[serde(default)]
    pub background: Option<String>,
    #[serde(default)]
    pub resources: Vec<ResourceRef>,
    #[serde(default)]
    pub types: Vec<String>,
    #[serde(default)]
    pub catalogs: Vec<CatalogDef>,
    #[serde(default)]
    pub behavior_hints: Option<Value>,
}

impl Manifest {
    pub fn resource_for(&self, name: &str, media_type: &str, id: &str) -> bool {
        self.resources
            .iter()
            .any(|r| r.name() == name && r.supports_type(media_type) && r.supports_id(id))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct MetaPreview {
    #[serde(default)]
    pub id: String,
    #[serde(rename = "type", default)]
    pub media_type: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub poster: Option<String>,
    #[serde(default)]
    pub poster_shape: Option<String>,
    #[serde(default)]
    pub background: Option<String>,
    #[serde(default)]
    pub logo: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub release_info: Option<String>,
    #[serde(default)]
    pub imdb_rating: Option<String>,
    #[serde(default)]
    pub genres: Option<Vec<String>>,
    #[serde(default)]
    pub runtime: Option<String>,
    #[serde(default)]
    pub certification: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub original_language: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    #[serde(flatten)]
    pub preview: MetaPreview,
    #[serde(default)]
    pub year: Option<Value>,
    #[serde(default)]
    pub cast: Option<Vec<String>>,
    #[serde(default)]
    pub director: Option<Vec<String>>,
    #[serde(default)]
    pub writer: Option<Vec<String>>,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default)]
    pub videos: Vec<Video>,
    #[serde(default)]
    pub trailers: Vec<Trailer>,
    #[serde(default)]
    pub links: Vec<Link>,
    #[serde(default)]
    pub behavior_hints: Option<Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Video {
    #[serde(default)]
    pub id: String,
    #[serde(default, alias = "name")]
    pub title: Option<String>,
    #[serde(default)]
    pub season: Option<i64>,
    #[serde(default)]
    pub episode: Option<i64>,
    #[serde(default)]
    pub number: Option<i64>,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub released: Option<String>,
    #[serde(default)]
    pub rating: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Trailer {
    #[serde(default)]
    pub source: String,
    #[serde(default, rename = "type")]
    pub kind: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Stream {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub info_hash: Option<String>,
    #[serde(default)]
    pub file_idx: Option<i64>,
    #[serde(default)]
    pub external_url: Option<String>,
    #[serde(default)]
    pub behavior_hints: Option<Value>,
    /// Playback headers (local scrapers attach Referer and friends).
    #[serde(default)]
    pub headers: Option<Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct CatalogResponse {
    #[serde(default)]
    pub metas: Vec<MetaPreview>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct StreamResponse {
    #[serde(default)]
    pub streams: Vec<Stream>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Subtitle {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub lang: String,
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SubtitleResponse {
    #[serde(default)]
    pub subtitles: Vec<Subtitle>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MetaResponse {
    #[serde(default)]
    pub meta: Option<Meta>,
}

// ---------------------------------------------------------------------------
// URL helpers
// ---------------------------------------------------------------------------

/// Trailing dots and brackets are the same host: `169.254.169.254.` resolves too.
fn host_key(host: &str) -> String {
    host.trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

/// IPv4-mapped IPv6 reaches the same place, so classify the mapped form.
fn unmap(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        IpAddr::V4(_) => ip,
    }
}

/// Link-local, unspecified, multicast, broadcast: no addon has business there.
fn hazardous_ip(ip: IpAddr) -> bool {
    match unmap(ip) {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                // CGNAT (100.64.0.0/10, incl. cloud metadata at 100.100.100.200),
                // IETF special registry, benchmarking and TEST-NET ranges, and
                // the reserved 240.0.0.0/4 block are never addon destinations.
                || o[0] == 0
                || (o[0] == 100 && (64..=127).contains(&o[1]))
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 192 && o[1] == 0 && o[2] == 2)
                || (o[0] == 192 && o[1] == 88 && o[2] == 99)
                || (o[0] == 198 && matches!(o[1], 18 | 19))
                || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                || (o[0] == 203 && o[1] == 0 && o[2] == 113)
                || o[0] >= 240
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            let embedded = |hi: u16, lo: u16| {
                hazardous_ip(IpAddr::V4(std::net::Ipv4Addr::new(
                    (hi >> 8) as u8,
                    (hi & 0xff) as u8,
                    (lo >> 8) as u8,
                    (lo & 0xff) as u8,
                )))
            };
            v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xffc0) == 0xfe80
                || (s[0] == 0x2001 && s[1] == 0x0db8)
                // 6to4 and NAT64 wrappers around a hazardous IPv4 stay hazardous.
                || (s[0] == 0x2002 && embedded(s[1], s[2]))
                || (s[0] == 0x0064 && s[1] == 0xff9b && embedded(s[6], s[7]))
        }
    }
}

/// Loopback, RFC1918 and IPv6 unique-local: reachable only from a URL the user
/// typed, never from a name or a redirect.
fn local_ip(ip: IpAddr) -> bool {
    match unmap(ip) {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

pub(crate) fn is_hazardous_ip(ip: IpAddr) -> bool {
    hazardous_ip(ip)
}

pub(crate) fn is_local_ip(ip: IpAddr) -> bool {
    local_ip(ip)
}

/// The cloud metadata endpoints plus addresses that are never legitimate.
/// Loopback and LAN literals stay allowed: addons are user-configured and often
/// run on the same machine or network.
pub(crate) fn is_blocked_host(host: &str) -> bool {
    let host = host_key(host);
    host == "metadata.google.internal"
        || host == "metadata.google.com"
        || host.parse::<IpAddr>().is_ok_and(hazardous_ip)
}

/// True when a URL's literal host is a blocked internal address. Names are
/// not resolved here; this guards values handed to mpv or the webview, which
/// resolve on their own.
pub(crate) fn outbound_url_blocked(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|parsed| {
        parsed
            .host_str()
            .is_some_and(is_blocked_host)
    })
}

/// Loopback and LAN, by literal address or by the names that always mean them.
pub(crate) fn is_local_host(host: &str) -> bool {
    let host = host_key(host);
    host == "localhost"
        || host.ends_with(".localhost")
        || host.parse::<IpAddr>().is_ok_and(local_ip)
}

/// Loopback only: the one place plain http is still a private conversation.
pub(crate) fn is_loopback_host(host: &str) -> bool {
    let host = host_key(host);
    host == "localhost"
        || host.ends_with(".localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| unmap(ip).is_loopback())
}

/// Every redirect hop gets what the first URL got. A hop may not introduce a
/// new machine-local host, and may never reach a metadata address.
pub(crate) fn redirect_allowed(previous: &[Url], next: &Url) -> Result<(), &'static str> {
    if !matches!(next.scheme(), "http" | "https") {
        return Err("refusing to redirect to a non-HTTP scheme");
    }
    if next.scheme() == "http" && previous.last().is_some_and(|url| url.scheme() == "https") {
        return Err("refusing to redirect from https to http");
    }
    let Some(host) = next.host_str() else {
        return Err("that redirect has no host");
    };
    if is_blocked_host(host) {
        return Err("refusing to redirect to an internal address");
    }
    // Same-origin hops stay (scheme, host and port): a local addon
    // redirecting itself is not a pivot, but another local port is.
    let same_origin = previous.last().is_some_and(|url| url.origin() == next.origin());
    if is_local_host(host) && !same_origin {
        return Err("refusing to redirect onto a local address");
    }
    Ok(())
}

/// Normalise anything a user may paste into an addon base URL.
pub fn normalize_addon_url(input: &str) -> String {
    let raw = input.trim();
    if raw.is_empty() {
        return String::new();
    }
    // `stremio://host/...` is the protocol's own spelling of an https addon.
    let raw = match raw.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("stremio") => format!("https://{rest}"),
        Some(_) => raw.to_string(),
        None => format!("https://{raw}"),
    };
    let Ok(mut url) = Url::parse(&raw) else {
        return String::new();
    };
    if !matches!(url.scheme(), "http" | "https") {
        return String::new();
    }
    // The manifest is appended later, so it never belongs in the base.
    let mut path = url.path().trim_end_matches('/').to_string();
    if let Some(stripped) = path.strip_suffix("/manifest.json") {
        path.truncate(stripped.len());
    }
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);
    // Credentials in a pasted URL would ride along into storage and errors.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.as_str().trim_end_matches('/').to_string()
}

/// Identity of an addon for duplicate detection. The same addon arrives as
/// http or https, www or apex, with a default port spelled out, or with
/// doubled path slashes; all of those are one entry, not several. Local
/// hosts keep their scheme: an http LAN addon is not its https twin.
pub fn addon_dedupe_key(normalized_url: &str) -> String {
    let Ok(url) = Url::parse(normalized_url) else {
        return normalized_url.to_string();
    };
    let Some(host) = url.host_str() else {
        return normalized_url.to_string();
    };
    let local = is_local_host(host);
    let scheme = if local { url.scheme() } else { "https" };
    let host = if local {
        host.to_string()
    } else {
        host.strip_prefix("www.").unwrap_or(host).to_string()
    }
    .to_lowercase();
    let port = match url.port() {
        Some(p)
            if (url.scheme() == "https" && p == 443) || (url.scheme() == "http" && p == 80) =>
        {
            None
        }
        other => other,
    };
    let mut segments: Vec<&str> = url
        .path()
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    // Rows stored before URL normalisation may still carry the suffix.
    if segments.last().is_some_and(|s| s.eq_ignore_ascii_case("manifest.json")) {
        segments.pop();
    }
    let mut path = String::new();
    for segment in segments {
        path.push('/');
        path.push_str(segment);
    }
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host
    };
    match port {
        Some(p) => format!("{scheme}://{host}:{p}{path}"),
        None => format!("{scheme}://{host}{path}"),
    }
}

/// Percent-encode a query value the way the addon protocol expects.
pub fn encode(value: &str) -> String {
    encode_with(value, false)
}

/// A path segment may keep `:`, or episode ids (`tt123:1:2`) lose their shape.
fn encode_segment(value: &str) -> String {
    encode_with(value, true)
}

fn encode_with(value: &str, keep_colon: bool) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            b':' if keep_colon => out.push(':'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn extra_segment(extra: &BTreeMap<String, String>) -> String {
    extra
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

pub fn catalog_url(
    base: &str,
    media_type: &str,
    catalog_id: &str,
    extra: &BTreeMap<String, String>,
) -> String {
    // Catalog ids come from the addon's own manifest, so they are encoded like
    // any other untrusted segment instead of being pasted into the path.
    let media_type = encode_segment(media_type);
    let catalog_id = encode_segment(catalog_id);
    let segment = extra_segment(extra);
    if segment.is_empty() {
        format!("{base}/catalog/{media_type}/{catalog_id}.json")
    } else {
        format!("{base}/catalog/{media_type}/{catalog_id}/{segment}.json")
    }
}

pub fn meta_url(base: &str, media_type: &str, id: &str) -> String {
    format!(
        "{base}/meta/{}/{}.json",
        encode_segment(media_type),
        encode_segment(id)
    )
}

pub fn stream_url(base: &str, media_type: &str, id: &str) -> String {
    format!(
        "{base}/stream/{}/{}.json",
        encode_segment(media_type),
        encode_segment(id)
    )
}

pub fn subtitle_url(
    base: &str,
    media_type: &str,
    id: &str,
    extra: &BTreeMap<String, String>,
) -> String {
    let media_type = encode_segment(media_type);
    let id = encode_segment(id);
    let segment = extra_segment(extra);
    if segment.is_empty() {
        format!("{base}/subtitles/{media_type}/{id}.json")
    } else {
        format!("{base}/subtitles/{media_type}/{id}/{segment}.json")
    }
}

/// Build the protocol id for an episode: `tt1234567:2:5`.
pub fn episode_id(base_id: &str, season: Option<i64>, episode: Option<i64>) -> String {
    match (season, episode) {
        (Some(season), Some(episode)) => format!("{base_id}:{season}:{episode}"),
        _ => base_id.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_addon_urls() {
        assert_eq!(
            normalize_addon_url("https://v3-cinemeta.strem.io/manifest.json"),
            "https://v3-cinemeta.strem.io"
        );
        assert_eq!(
            normalize_addon_url("v3-cinemeta.strem.io/"),
            "https://v3-cinemeta.strem.io"
        );
        assert_eq!(
            normalize_addon_url("stremio://example.org/manifest.json"),
            "https://example.org"
        );
        assert_eq!(
            normalize_addon_url("http://example.org/manifest.json"),
            "http://example.org"
        );
        assert_eq!(
            normalize_addon_url("http://192.168.1.10:8096"),
            "http://192.168.1.10:8096"
        );
    }

    #[test]
    fn addon_variants_share_one_dedupe_key() {
        let key = |u: &str| addon_dedupe_key(&normalize_addon_url(u));
        assert_eq!(key("http://example.org"), key("https://example.org"));
        assert_eq!(key("https://www.example.org"), key("https://example.org"));
        assert_eq!(
            key("https://example.org:443/a//b"),
            key("https://example.org/a/b")
        );
        assert_eq!(
            addon_dedupe_key("https://example.org/manifest.json"),
            addon_dedupe_key("https://example.org")
        );
        // A config token in the path is a different install, not a duplicate.
        assert_ne!(
            key("https://example.org/torbox=aaa"),
            key("https://example.org/torbox=bbb")
        );
        // Local hosts keep their scheme and port.
        assert_ne!(key("http://192.168.1.10:8096"), key("https://192.168.1.10:8096"));
        assert_ne!(key("http://localhost:11434"), key("http://localhost:9999"));
    }

    #[test]
    fn encodes_meta_and_stream_segments() {
        assert_eq!(
            meta_url("https://x", "movie", "tt 123"),
            "https://x/meta/movie/tt%20123.json"
        );
        assert_eq!(
            stream_url("https://x", "series", "tt123:1:2"),
            "https://x/stream/series/tt123:1:2.json"
        );
    }

    #[test]
    fn builds_catalog_urls() {
        let mut extra = BTreeMap::new();
        extra.insert("search".to_string(), "the last of us".to_string());
        assert_eq!(
            catalog_url("https://x", "series", "top", &extra),
            "https://x/catalog/series/top/search=the%20last%20of%20us.json"
        );
        assert_eq!(
            catalog_url("https://x", "movie", "top", &BTreeMap::new()),
            "https://x/catalog/movie/top.json"
        );
    }

    #[test]
    fn builds_episode_ids() {
        assert_eq!(episode_id("tt123", Some(2), Some(5)), "tt123:2:5");
        assert_eq!(episode_id("tt123", None, None), "tt123");
    }

    #[test]
    fn manifest_reads_resource_id_prefixes() {
        let manifest: Manifest = serde_json::from_value(serde_json::json!({
            "id": "org.example",
            "resources": [{ "name": "stream", "types": ["movie"], "idPrefixes": ["tt"] }]
        }))
        .expect("manifest");
        assert!(manifest.resource_for("stream", "movie", "tt123"));
        assert!(!manifest.resource_for("stream", "movie", "kitsu:5"));
        assert!(!manifest.resource_for("stream", "series", "tt123"));
    }

    #[test]
    fn catalog_ids_from_a_manifest_are_escaped() {
        assert_eq!(
            catalog_url("https://x", "series", "top/extra?x=1", &BTreeMap::new()),
            "https://x/catalog/series/top%2Fextra%3Fx%3D1.json"
        );
    }

    #[test]
    fn metadata_and_link_local_addresses_are_blocked() {
        for host in [
            "169.254.169.254",
            "169.254.169.254.",
            "[::ffff:169.254.169.254]",
            "metadata.google.internal",
            "fe80::1",
            "0.0.0.0",
            "100.100.100.200",
            "100.64.0.1",
            "192.0.0.192",
            "198.18.0.1",
            "198.51.100.7",
            "203.0.113.9",
            "240.0.0.1",
            "255.255.255.255",
            "2001:db8::1",
            "metadata.google.com",
            "METADATA.GOOGLE.INTERNAL",
        ] {
            assert!(is_blocked_host(host), "{host} should be blocked");
        }
        assert!(!is_blocked_host("v3-cinemeta.strem.io"));
        assert!(!is_blocked_host("192.168.1.10"));
    }

    #[test]
    fn resolved_private_addresses_are_blocked() {
        for ip in [
            "127.0.0.1",
            "10.0.0.5",
            "192.168.1.10",
            "169.254.169.254",
            "::1",
            "fd00::1",
            "fe80::1",
        ] {
            let ip = ip.parse().expect("ip");
            assert!(
                is_hazardous_ip(ip) || is_local_ip(ip),
                "{ip} should be blocked"
            );
        }
        let public_ip = "93.184.216.34".parse().expect("ip");
        assert!(!is_hazardous_ip(public_ip) && !is_local_ip(public_ip));
    }

    #[test]
    fn redirects_may_not_pivot_onto_the_local_network() {
        let origin = Url::parse("https://addon.example/stream").expect("url");
        let ok = Url::parse("https://cdn.example/stream").expect("url");
        assert!(redirect_allowed(std::slice::from_ref(&origin), &ok).is_ok());

        let metadata = Url::parse("http://169.254.169.254/latest/meta-data").expect("url");
        assert!(redirect_allowed(std::slice::from_ref(&origin), &metadata).is_err());

        let local = Url::parse("http://127.0.0.1:8080/").expect("url");
        assert!(redirect_allowed(std::slice::from_ref(&origin), &local).is_err());

        let downgrade = Url::parse("http://addon.example/stream").expect("url");
        assert!(redirect_allowed(&[origin], &downgrade).is_err());

        // A different local port is a different service, not the same addon.
        let local_origin = Url::parse("http://127.0.0.1:8096/stream").expect("url");
        let other_port = Url::parse("http://127.0.0.1:2375/").expect("url");
        assert!(redirect_allowed(std::slice::from_ref(&local_origin), &other_port).is_err());
        let same_port = Url::parse("http://127.0.0.1:8096/elsewhere").expect("url");
        assert!(redirect_allowed(std::slice::from_ref(&local_origin), &same_port).is_ok());
    }

    #[test]
    fn addon_urls_keep_their_scheme_and_drop_the_manifest() {
        assert_eq!(
            normalize_addon_url("HTTPS://Example.COM/Addon/manifest.json"),
            "https://example.com/Addon"
        );
        assert_eq!(normalize_addon_url("https://example.com/a?b=1#c"), "https://example.com/a");
        assert_eq!(normalize_addon_url("javascript:alert(1)"), "");
        assert_eq!(normalize_addon_url("file:///etc/passwd"), "");
    }
}
