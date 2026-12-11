//! Android placeholder: seek-bar previews need a second libmpv core.

pub fn clear() {}

pub async fn preview(_source: &str, _seconds: f64) -> Result<String, String> {
    Err("Seek previews aren't available on Android yet".into())
}
