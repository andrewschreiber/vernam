// SPDX-License-Identifier: AGPL-3.0-only
//! `mollysocket://link?vapid=<key>&type=webserver&url=<https url>` (or `type=airgapped`): the
//! text of MollySocket's QR code (Molly `MollySocket.parseLink`, Vernam Android
//! `VernamPush.webServerLink`).

use crate::error::InputError;
use crate::urls::parse_server_url;
use url::Url;

/// A parsed MollySocket link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MollySocketLink {
    /// A MollySocket with a web server: the app registers with it over https.
    WebServer { vapid: String, url: String },
    /// No web server: the user types the connection into the MollySocket CLI.
    AirGapped { vapid: String },
}

/// An uncompressed P-256 public key in base64url without padding is 87 characters.
pub fn valid_vapid(v: &str) -> bool {
    v.len() == 87
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// `application/x-www-form-urlencoded`, byte for byte what Java's `URLEncoder.encode(s,
/// "UTF-8")` gives: letters, digits and `.-*_` stay, a space is `+`, the rest is `%XX`.
fn form_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Builds the link for a typed MollySocket URL and VAPID public key. Both are trimmed; the URL
/// must pass [`parse_server_url`] (https, release rules) and is encoded as typed.
pub fn mollysocket_link(url: &str, vapid: &str) -> Result<String, InputError> {
    let u = url.trim();
    let v = vapid.trim();
    parse_server_url(u, false)?;
    if !valid_vapid(v) {
        return Err(InputError::BadVapid);
    }
    Ok(format!(
        "mollysocket://link?vapid={}&type=webserver&url={}",
        form_encode(v),
        form_encode(u)
    ))
}

/// Parses a scanned link. `None` for anything that is not a well-formed MollySocket link
/// with a valid VAPID key (and, for `webserver`, an https URL).
pub fn parse_mollysocket_link(text: &str) -> Option<MollySocketLink> {
    let uri = Url::parse(text.trim()).ok()?;
    if uri.scheme() != "mollysocket" || uri.host_str() != Some("link") {
        return None;
    }
    // The first value of each key, form-decoded (Android `Uri.getQueryParameter`).
    let param = |key: &str| {
        uri.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    let vapid = param("vapid").filter(|v| valid_vapid(v))?;
    match param("type")?.as_str() {
        "airgapped" => Some(MollySocketLink::AirGapped { vapid }),
        "webserver" => {
            let url = param("url")?;
            parse_server_url(&url, false).ok()?;
            Some(MollySocketLink::WebServer { vapid, url })
        }
        _ => None,
    }
}
