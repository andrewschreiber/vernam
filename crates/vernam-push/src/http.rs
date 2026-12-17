// SPDX-License-Identifier: AGPL-3.0-only
//! A request for the app to send. The app must not follow redirects (the iOS client refuses
//! them, so a URL the user typed is the only host Vernam talks to), and must send no cookies.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
    Delete,
}

impl HttpMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
            HttpMethod::Delete => "DELETE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushRequest {
    pub method: HttpMethod,
    pub url: String,
    /// `(name, value)` pairs, in order.
    pub headers: Vec<(String, String)>,
    /// A JSON text, or none.
    pub body: Option<String>,
}

impl PushRequest {
    pub(crate) fn new(method: HttpMethod, url: String) -> Self {
        Self {
            method,
            url,
            headers: Vec::new(),
            body: None,
        }
    }

    pub(crate) fn json(mut self, body: &impl serde::Serialize) -> Self {
        self.headers
            .push(("Content-Type".into(), "application/json".into()));
        // Serializing plain structs of strings, numbers and booleans cannot fail.
        self.body = Some(serde_json::to_string(body).unwrap_or_default());
        self
    }

    pub(crate) fn header(mut self, name: &str, value: String) -> Self {
        self.headers.push((name.into(), value));
        self
    }
}

/// `base` with every trailing `/` removed, then `path` (iOS `VernamPushURL.appending`).
pub(crate) fn join(base: &str, path: &str) -> String {
    format!("{}{path}", base.trim_end_matches('/'))
}
