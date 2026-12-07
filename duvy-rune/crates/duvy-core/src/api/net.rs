//! Network assets for the UI: artwork, logos and other byte fetches.

use crate::core::DuvyCore;
use crate::job::Job;

/// Largest asset accepted, in bytes.
const MAX_ASSET: usize = 16 * 1024 * 1024;

impl DuvyCore {
    /// Fetches an artwork URL on the core runtime through the guarded client.
    pub fn fetch_bytes(&self, url: String) -> Job<Vec<u8>> {
        let core = self.clone();
        self.spawn(async move {
            let parsed =
                url::Url::parse(&url).map_err(|_| "that image link is not valid".to_string())?;
            if !matches!(parsed.scheme(), "http" | "https") {
                return Err("only http and https images can be loaded".into());
            }
            let response = core
                .addon_http()
                .get(parsed)
                .send()
                .await
                .map_err(|e| format!("could not load the image: {e}"))?;
            if !response.status().is_success() {
                return Err(format!(
                    "the image server answered {}",
                    response.status().as_u16()
                ));
            }
            if response.content_length().unwrap_or(0) as usize > MAX_ASSET {
                return Err("that image is too large".into());
            }
            let bytes = response
                .bytes()
                .await
                .map_err(|e| format!("could not read the image: {e}"))?;
            if bytes.len() > MAX_ASSET {
                return Err("that image is too large".into());
            }
            Ok(bytes.to_vec())
        })
    }
}
