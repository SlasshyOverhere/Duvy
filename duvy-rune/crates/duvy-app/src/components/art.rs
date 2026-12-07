//! Decoded artwork cache shared by posters and backdrops.
//!
//! Bytes arrive from the backend on a background thread; decoding happens in
//! Rune's ImageCache and the ready Pixels are kept by URL.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use rune::{Image, ImageCache, Pixels, Waker};

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

#[derive(Default)]
struct Cache {
    image_cache: Option<ImageCache>,
    images: HashMap<String, Image>,
    ready: HashMap<String, Pixels>,
}

/// Called once from the app setup with Rune's waker.
pub fn init(waker: Waker) {
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.image_cache.is_none() {
            cache.image_cache = Some(ImageCache::new(waker));
        }
    });
}

/// Hands encoded image bytes to the decoder under a stable URL.
pub fn put(url: String, bytes: impl Into<Arc<[u8]>>) {
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let Some(image_cache) = &cache.image_cache else {
            return;
        };
        if cache.images.contains_key(&url) {
            return;
        }
        let image = image_cache.load(bytes);
        cache.images.insert(url, image);
    });
}

/// The decoded pixels for a URL, once the decoder has finished.
pub fn get(url: &str) -> Option<Pixels> {
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(pixels) = cache.ready.get(url) {
            return Some(pixels.clone());
        }
        let image = cache.images.get(url)?;
        if !image.is_ready() {
            return None;
        }
        let pixels = image.pixels().clone();
        cache.ready.insert(url.to_string(), pixels.clone());
        Some(pixels)
    })
}

/// Whether a URL is known but still decoding.
pub fn pending(url: &str) -> bool {
    CACHE.with(|cache| {
        let cache = cache.borrow();
        cache.images.contains_key(url) && !cache.ready.contains_key(url)
    })
}
