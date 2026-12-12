//! Keep credentials out of logs and error text: a URL reduces to scheme and host.

use url::Url;

/// `https://user:pass@host/path?token=x` becomes `https://host`.
pub fn origin(raw: &str) -> Option<String> {
    let parsed = Url::parse(raw).ok()?;
    // host() displays IPv6 addresses bracketed, unlike host_str().
    Some(format!("{}://{}", parsed.scheme(), parsed.host()?))
}

/// Same, for a value that is expected to be a URL.
pub fn url(raw: &str) -> String {
    origin(raw).unwrap_or_else(|| "an unparsed URL".to_string())
}

/// Rewrites every URL in free text: server bodies and client errors echo them.
pub fn text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(index) = find_url(rest) {
        let (before, tail) = rest.split_at(index);
        out.push_str(before);
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ')' | ']' | '>' | ','))
            .unwrap_or(tail.len());
        out.push_str(&url(&tail[..end]));
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

fn find_url(text: &str) -> Option<usize> {
    // Any scheme, any case: walk back from the first "://" to the scheme.
    let mut search = 0;
    while let Some(rel) = text[search..].find("://") {
        let marker = search + rel;
        let bytes = text.as_bytes();
        let mut start = marker;
        while start > 0 {
            let ch = bytes[start - 1] as char;
            if ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.') {
                start -= 1;
            } else {
                break;
            }
        }
        if start < marker && (bytes[start] as char).is_ascii_alphabetic() {
            return Some(start);
        }
        search = marker + 3;
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn userinfo_and_tokens_reduce_to_scheme_and_host() {
        assert_eq!(
            super::url("https://user:pass@example.com/token/abc?key=1"),
            "https://example.com"
        );
        assert_eq!(
            super::url("http://example.com:8080/abc"),
            "http://example.com"
        );
        assert_eq!(super::url("not a url"), "an unparsed URL");
    }

    #[test]
    fn text_rewrites_any_scheme_and_brackets_ipv6() {
        assert_eq!(
            super::text("failed HTTPS://user:pass@Example.COM/token"),
            "failed https://example.com"
        );
        assert_eq!(
            super::text("dial ftp://user@files.example/x refused"),
            "dial ftp://files.example refused"
        );
        assert_eq!(super::url("http://[::1]:8080/x"), "http://[::1]");
    }

    #[test]
    fn text_rewrites_every_url_it_finds() {
        let raw = "cannot install https://h/p?token=1 or https://user:pass@i/j";
        assert_eq!(
            super::text(raw),
            "cannot install https://h or https://i"
        );
    }
}
