//! Select from the authorized browser snapshot, never from the engine-mutated jar.
use super::{Attempt, Cookie, Result, now, within};
use reqwest::header::HeaderValue;
use url::Url;

impl Cookie {
    fn matches_document(&self, url: &Url, at: u64) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };
        let domain = self.domain.trim_start_matches('.');
        let Some(rest) = url.path().strip_prefix(&self.path) else {
            return false;
        };
        (host == domain || (!self.host_only && within(host, domain)))
            && (rest.is_empty() || self.path.ends_with('/') || rest.starts_with('/'))
            && (!self.secure || url.scheme() == "https")
            && self.expires.is_none_or(|end| end > at)
            && !self.value.contains(';')
    }
}

fn selected<'a>(cookies: &'a [Cookie], url: &Url, at: u64) -> Vec<&'a Cookie> {
    let mut result: Vec<_> = cookies
        .iter()
        .filter(|c| c.matches_document(url, at))
        .collect();
    result.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
    result
}

fn credentials<'a>(cookies: &'a [Cookie], url: &Url, at: u64) -> Vec<(&'a str, &'a str)> {
    let mut pairs: Vec<_> = cookies
        .iter()
        .filter(|c| c.matches_document(url, at))
        .map(|c| (c.name.as_str(), c.value.as_str()))
        .collect();
    pairs.sort_unstable();
    pairs
}

impl Attempt {
    // Only work-page requests opt into this check. Sync sequence numbers also change
    // on heartbeats and failure reports, so compare the actual request scope.
    pub(super) fn pages_still_match(&self, current: &[Cookie]) -> bool {
        let at = now();
        self.pages.lock().is_ok_and(|pages| {
            pages.iter().all(|(url, sent)| {
                credentials(&self.cookies, url, *sent) == credentials(current, url, at)
            })
        })
    }

    // A server may echo the request Cookie header in a diagnostic page or Location.
    // Reject literal cookie pairs before forwarding document bytes or following a URL.
    pub(crate) fn contains_page_cookie(&self, text: &str) -> bool {
        let Ok(pages) = self.pages.lock() else {
            return true;
        };
        self.cookies.iter().any(|cookie| {
            !cookie.value.is_empty()
                && !cookie.name.is_empty()
                && pages
                    .iter()
                    .any(|(url, at)| cookie.matches_document(url, *at))
                && text.contains(&format!("{}={}", cookie.name, cookie.value))
        })
    }

    /// Bind before the caller's final cancellation check. No engine jar updates here.
    pub(crate) fn work_page_cookie(&self, url: &Url) -> Result<Option<HeaderValue>> {
        if !url.host_str().is_some_and(|host| within(host, &self.site)) {
            return Ok(None);
        }
        let at = now();
        let mut scope = url.clone();
        scope.set_query(None);
        self.pages
            .lock()
            .map_err(|_| "E_SESSION_STORAGE")?
            .push((scope, at));
        let cookies = selected(&self.cookies, url, at);
        if cookies.is_empty() {
            return Ok(None);
        }
        let pairs = cookies
            .iter()
            .map(|c| format!("{}={}", c.name, c.value))
            .collect::<Vec<_>>();
        let mut header = HeaderValue::from_bytes(pairs.join("; ").as_bytes())
            .map_err(|_| "E_SESSION_INVALID")?;
        header.set_sensitive(true);
        Ok(Some(header))
    }
}
