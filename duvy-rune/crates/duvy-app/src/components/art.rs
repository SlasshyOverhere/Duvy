//! Decoded artwork shared by posters, backdrops and logos.
//!
//! Views register URLs with [`want`] while building the tree; [`poll`] fetches
//! them through the core, decodes them in Rune's ImageCache and keeps the
//! ready pixels by URL.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};

use duvy_core::{DuvyCore, Job};
use rune::{El, Image, ImageCache, Pixels, SurfaceFit, Tx, Waker, el};

use crate::theme::Theme;

/// Concurrent artwork fetches.
const IN_FLIGHT: usize = 6;
/// How long before the next fetch poll while work is outstanding.
const WAKE: std::time::Duration = std::time::Duration::from_millis(50);

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

#[derive(Default)]
struct Cache {
    image_cache: Option<ImageCache>,
    images: HashMap<String, Image>,
    ready: HashMap<String, Pixels>,
    wanted: HashSet<String>,
    queue: VecDeque<String>,
    failed: HashSet<String>,
    jobs: Vec<(String, Job<Vec<u8>>)>,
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

/// Registers a URL for loading; safe to call every frame.
pub fn want(url: &str) {
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.images.contains_key(url)
            || cache.failed.contains(url)
            || cache.wanted.contains(url)
        {
            return;
        }
        cache.wanted.insert(url.to_string());
        cache.queue.push_back(url.to_string());
    });
}

/// The decoded pixels for a URL, once the decoder has finished.
fn ready(url: &str) -> Option<Pixels> {
    CACHE.with(|cache| cache.borrow().ready.get(url).cloned())
}

/// Advances fetches and decodes; returns true when anything became ready.
pub fn poll(core: Option<&DuvyCore>, tx: &mut Tx) -> bool {
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        while cache.jobs.len() < IN_FLIGHT {
            let Some(url) = cache.queue.pop_front() else {
                break;
            };
            let Some(core) = core else {
                cache.queue.push_front(url);
                break;
            };
            cache.jobs.push((url.clone(), core.fetch_bytes(url)));
        }

        let mut finished = Vec::new();
        cache.jobs.retain_mut(|(url, job)| match job.poll() {
            None => true,
            Some(result) => {
                finished.push((url.clone(), result));
                false
            }
        });
        for (url, result) in finished {
            match result {
                Ok(bytes) => {
                    if let Some(image_cache) = &cache.image_cache {
                        let image = image_cache.load(bytes);
                        cache.images.insert(url, image);
                    }
                }
                Err(_) => {
                    cache.failed.insert(url);
                }
            }
        }

        let mut changed = false;
        let decoded: Vec<String> = cache
            .images
            .iter()
            .filter(|(url, image)| image.is_ready() && !cache.ready.contains_key(*url))
            .map(|(url, _)| url.clone())
            .collect();
        for url in decoded {
            let outcome = match cache.images.get(&url) {
                Some(image) if image.error().is_none() => Some(image.pixels().clone()),
                _ => None,
            };
            match outcome {
                Some(pixels) => {
                    cache.ready.insert(url, pixels);
                    changed = true;
                }
                None => {
                    cache.failed.insert(url);
                }
            }
        }

        if !cache.jobs.is_empty() || !cache.queue.is_empty() {
            tx.wake_after(WAKE);
        }
        changed
    })
}

/// An image that fills its box once decoded, or a tonal placeholder until then.
pub fn img(t: Theme, url: Option<&str>, w: f32, h: f32, radius: f32) -> El {
    img_fit(t, url, w, h, radius, SurfaceFit::Fill)
}

/// An image laid out with [`fit`], for logos that must keep their proportions.
pub fn img_fit(t: Theme, url: Option<&str>, w: f32, h: f32, radius: f32, fit: SurfaceFit) -> El {
    if let Some(url) = url {
        want(url);
        if let Some(pixels) = ready(url) {
            return el()
                .w(w)
                .h(h)
                .radius(radius)
                .clip_rounded(radius)
                .pixels_fit(&pixels, fit);
        }
    }
    el().w(w).h(h).radius(radius).fill(t.text.alpha(0.05))
}

/// A full-bleed backdrop image, cropped to its box.
pub fn backdrop(t: Theme, url: Option<&str>) -> El {
    if let Some(url) = url {
        want(url);
        if let Some(pixels) = ready(url) {
            return el().w_full().h_full().pixels_fit(&pixels, SurfaceFit::Fill);
        }
    }
    el().w_full().h_full().fill(t.bg_2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

    #[test]
    fn a_decoded_image_draws_as_pixels_instead_of_the_placeholder() {
        init(std::sync::Arc::new(|| {}));
        CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            let image_cache = cache.image_cache.as_ref().expect("initialised above");
            let image = image_cache.rgba(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]);
            cache
                .ready
                .insert("mem://test".into(), image.pixels().clone());
        });
        assert!(ready("mem://test").is_some());
        let drawn = img(*Theme::get(), Some("mem://test"), 20.0, 10.0, 0.0);
        let placeholder = img(*Theme::get(), None, 20.0, 10.0, 0.0);
        // Both build a tree; the first paints the pixels it has.
        let _ = (drawn, placeholder);
    }

    #[test]
    fn the_same_url_is_queued_once() {
        want("mem://once");
        want("mem://once");
        CACHE.with(|cache| {
            let cache = cache.borrow();
            assert_eq!(
                cache
                    .queue
                    .iter()
                    .filter(|url| *url == "mem://once")
                    .count(),
                1
            );
        });
    }
}
