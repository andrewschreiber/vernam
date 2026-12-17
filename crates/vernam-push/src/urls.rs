// SPDX-License-Identifier: AGPL-3.0-only
//! Server URLs: the check a typed MollySocket or gateway URL must pass, and the host compare
//! that keeps every spelling of the hosted MollySocket behind the consent screen.

use crate::error::InputError;
use url::Url;

/// Characters RFC 3986 allows in a URI. Anything else (a space, a quote, non-ASCII) is refused
/// rather than escaped, as `URLComponents(string:)` refuses it on iOS.
fn uri_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=%".contains(&b)
}

/// Checks a server URL the user typed or scanned and returns it without surrounding spaces and
/// without one trailing `/` (iOS `VernamPushURL.parse`).
///
/// Rules: an absolute URL with a host; no user, password, query or fragment; scheme `https`.
/// `allow_insecure_localhost` also admits `http://localhost` and `http://127.0.0.1` (the iOS
/// DEBUG build); release builds pass false. A scheme other than `https` is
/// [`InputError::NotHttps`]; anything else wrong is [`InputError::BadUrl`].
pub fn parse_server_url(text: &str, allow_insecure_localhost: bool) -> Result<String, InputError> {
    let trimmed = text.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(uri_char) {
        return Err(InputError::BadUrl);
    }
    let url = Url::parse(trimmed).map_err(|_| InputError::BadUrl)?;
    let host = url.host_str().unwrap_or_default();
    if host.is_empty()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || trimmed.contains('?')
        || trimmed.contains('#')
    {
        return Err(InputError::BadUrl);
    }
    let local = host == "localhost" || host == "127.0.0.1";
    match url.scheme() {
        "https" => {}
        "http" if allow_insecure_localhost && local => {}
        _ => return Err(InputError::NotHttps),
    }
    Ok(trimmed.strip_suffix('/').unwrap_or(trimmed).to_string())
}

/// The host of `url` (a scheme is optional), lowercased, without a trailing dot.
fn host_of(url: &str) -> Option<String> {
    let u = url.trim();
    let with_scheme = if u.contains("://") {
        u.to_string()
    } else {
        format!("https://{u}")
    };
    let host = Url::parse(&with_scheme)
        .ok()?
        .host_str()?
        .to_ascii_lowercase();
    let host = host.trim_end_matches('.');
    (!host.is_empty()).then(|| host.to_string())
}

/// True when `mollysocket_url` points at the hosted MollySocket's host. Compared by host only
/// (case, a trailing dot, the port, the path and the query ignored), so no spelling of the
/// hosted URL avoids the consent screen (Android `VernamPush.isHosted`).
pub fn is_hosted(mollysocket_url: &str, hosted_url: &str) -> bool {
    match (host_of(mollysocket_url), host_of(hosted_url)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// True for an unparsable URL or a reserved `.example` host: a hosted URL that is still a
/// placeholder must keep the hosted option hidden.
pub fn is_placeholder(url: &str) -> bool {
    match Url::parse(url.trim())
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
    {
        Some(h) => h == "example" || h.ends_with(".example"),
        None => true,
    }
}
