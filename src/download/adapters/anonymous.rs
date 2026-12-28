//! Host-fetched work documents. Only a validated work page can use a site grant.
use crate::download::{
    adapter::ExecutionContext,
    contract::{AdapterResult, ExecutionRequest},
    diagnostics::{self, Failure},
    network::{self, Route},
    public_transfer as http,
    sensitive::SensitiveBytes,
    work_identity::{WorkKey, WorkSite},
};
use std::{
    net::SocketAddr,
    time::{Duration, Instant},
};
use url::Url;

const DOCUMENT_LIMIT: usize = 2 * 1024 * 1024; // v1 document parser bound.
const DOCUMENT_BUDGET: Duration = Duration::from_secs(30);
#[derive(Clone)]
pub(crate) struct Target {
    pub(crate) site: WorkSite,
    pub(crate) work: Option<WorkKey>,
    url: Url,
}
impl Target {
    pub(crate) fn parse(input: &str) -> Option<Self> {
        let url = http::public_url(input).ok()?;
        if let Some(work) = WorkKey::link_identity(&url) {
            return Some(Self {
                site: work.site,
                work: Some(work),
                url,
            });
        }
        let host = url.host_str()?;
        let path = url.path().trim_matches('/');
        if let Some(site) = short_site(host) {
            if path.is_empty()
                || path.len() > 128
                || !path
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'/' || b == b'_' || b == b'-')
            {
                return None;
            }
            return Some(Self {
                site,
                work: None,
                url,
            });
        }
        let canonical = match host {
            "www.iesdouyin.com" | "iesdouyin.com" => {
                let id = path
                    .strip_prefix("share/video/")
                    .or_else(|| path.strip_prefix("video/"))?;
                format!("https://www.douyin.com/video/{id}")
            }
            "weibo.cn" | "www.weibo.cn" => {
                let id = path
                    .strip_prefix("status/")
                    .or_else(|| path.strip_prefix("detail/"))?;
                let id = crate::download::work_identity::weibo_id(id)?;
                format!("https://m.weibo.cn/status/{id}")
            }
            _ => return None,
        };
        let mut canonical = Url::parse(&canonical).ok()?;
        canonical.set_query(url.query());
        let work = WorkKey::from_url(&canonical)?;
        Some(Self {
            site: work.site,
            work: Some(work),
            url,
        })
    }
    fn follow(&self, url: Url) -> Result<Self, String> {
        if self.url.scheme() == "https" && url.scheme() != "https" {
            return Err("E_URL_UNSAFE".into());
        }
        let next = Self::parse(url.as_str()).ok_or("E_URL_UNSAFE")?;
        if next.site != self.site
            || self
                .work
                .as_ref()
                .is_some_and(|work| next.work.as_ref() != Some(work))
        {
            return Err("E_IDENTITY".into());
        }
        Ok(next)
    }
}
pub(crate) struct Document {
    target: Target,
    body: String,
    content_type: String,
    requests: usize,
    any_proxy: bool,
    used_session: bool,
}
impl Document {
    fn request(&self, input: &str) -> Result<SensitiveBytes, String> {
        Ok(SensitiveBytes(serde_json::to_vec(&serde_json::json!({"version":1,"input":input,"current_page":{"document_url":self.target.url.as_str(),"content_type":self.content_type,"body":self.body},"select_item":null})).map_err(|_|"E_DOCUMENT_INVALID")?))
    }
}
fn remaining(deadline: Instant) -> Result<Duration, String> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
        .ok_or_else(|| "E_DOCUMENT_NETWORK".into())
}
fn short_site(host: &str) -> Option<WorkSite> {
    match host {
        "v.douyin.com" => Some(WorkSite::Douyin),
        "xhslink.com" | "www.xhslink.com" => Some(WorkSite::Xiaohongshu),
        "t.cn" => Some(WorkSite::Weibo),
        _ => None,
    }
}
// Never use path validity to decide whether a short host can receive credentials.
pub(crate) fn is_short_link(input: &str) -> bool {
    Url::parse(input).is_ok_and(|url| url.host_str().and_then(|host| short_site(host.trim_end_matches('.'))).is_some())
}
pub(crate) fn target_for(request: &ExecutionRequest) -> Option<Target> {
    if request.resume.is_some() || !request.accepted.artifact.is_media()
        || request.accepted.intent.clip.is_some() || (request.accepted.exact_short_edge.is_some()
            && WorkKey::parse(&request.accepted.intent.url).is_none())
    {
        return None;
    }
    Target::parse(&request.accepted.intent.url)
}
pub(crate) fn eligible(
    failure: &Failure,
    admitted: bool,
    settled: bool,
    cancelled: bool,
) -> bool {
    !admitted && settled && !cancelled && super::yt_dlp::official::gap(failure)
}
// A fresh child profile, not a filesystem sandbox. Keep the directory until settlement.
fn offline_spec(context: &ExecutionContext<'_>, executable: std::path::PathBuf)
    -> Result<(tempfile::TempDir, crate::download::process_supervisor::ProcessSpec), String> {
    let offline = tempfile::tempdir().map_err(|_| "E_STORAGE")?;
    let spec = crate::download::process_supervisor::ProcessSpec {
        executable,
        args: vec!["--offline".into(), "--request".into(), "-".into()],
        cwd: offline.path().into(),
        env: context.requirements.environment(offline.path())?,
        stdout_limit: 1024 * 1024 + 1,
        stderr_limit: 16384,
        timeout: Some(Duration::from_secs(10)),
    };
    Ok((offline, spec))
}
pub(super) fn execute(target: Target, request: &ExecutionRequest, context: &ExecutionContext<'_>, component: &crate::download::runtime::OptionalToolLease) -> AdapterResult {
    let run = || -> Result<_, String> {
        if context.current_page.is_some() {
            return Err("E_IDENTITY".into());
        }
        let (executable, _guard) = component.file()?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "E_DOCUMENT_NETWORK")?;
        let document = runtime.block_on(fetch_with(
            target,
            context,
            |url| network::resolve(url.as_str()).map_err(|_| "E_MEDIA_PROXY_UNSUPPORTED".into()),
            |url| http::resolve(url, context),
            http::client_builder,
        ))?;
        let source = if document.used_session { "authorized_document" } else { "anonymous_document" };
        let receipt = serde_json::json!({"schema":1,"source":source,"browser_authorization":document.used_session,"request_count":document.requests,"routing":if document.any_proxy{"system_proxy_trusted_routing"}else{"direct_pinned"},"extractor_protocol":1});
        // Only host-generated facts are retained, even when the upstream attempt had authentication.
        std::fs::write(
            context.workspace.join("anonymous-document.json"),
            serde_json::to_vec(&receipt).map_err(|_| "E_STORAGE")?,
        )
        .map_err(|_| "E_STORAGE")?;
        let (_offline, spec) = offline_spec(context, executable)?;
        if context.cancelled() { return Err("E_CANCELLED".into()); }
        let outcome = crate::download::process_supervisor::run_sensitive(
            spec,
            document.request(&request.accepted.intent.url)?,
            context.control,
            context.observer.clone(),
        )
        .map_err(|_| "E_ANONYMOUS_DOCUMENT")?;
        if context.cancelled() {
            return Err("E_CANCELLED".into());
        }
        if !outcome.facts.resources_releasable()
            || outcome.facts.stdout_truncated
            || outcome.facts.stderr_truncated
            || !outcome.stderr.is_empty()
        {
            return Err("E_PAGE_RESPONSE".into());
        }
        if outcome.exit_code != 0 {
            let value: serde_json::Value =
                serde_json::from_slice(&outcome.stdout).map_err(|_| "E_PAGE_RESPONSE")?;
            if value["version"] != 1 || value["ok"] != false || !value["result"].is_null() {
                return Err("E_PAGE_RESPONSE".into());
            }
            return Err(match value["error"]["code"].as_str() {
                Some("login_required") => "E_LOGIN_REQUIRED",
                Some("verification_required" | "access_denied") => {
                    "E_ACCESS_DENIED"
                }
                Some("media_unavailable") => "E_UNAVAILABLE",
                _ => "E_ANONYMOUS_DOCUMENT",
            }
            .into());
        }
        let work = document.target.work.as_ref().ok_or("E_IDENTITY")?.clone();
        let json = serde_json::from_str::<serde_json::Value>(&document.body).ok();
        let discovery =
            super::current_page::parse_anonymous(&outcome.stdout, &work, json.as_ref())?;
        drop(json);
        drop(outcome);
        drop(document);
        if context.cancelled() { return Err("E_CANCELLED".into()); }
        let mut media = context.with_workspace(context.workspace());
        media.authentication = None;
        super::current_page::execute_discovery(
            request,
            &work,
            discovery,
            component.sha256(),
            source,
            &media,
        )
    };
    run().map_err(|code| {
        diagnostics::known(
            &code,
            if code == "E_STORAGE" {
                "verify"
            } else {
                "resolve"
            },
        )
    })
}
async fn fetch_with(
    mut target: Target,
    context: &ExecutionContext<'_>,
    mut route_for: impl FnMut(&Url) -> Result<Route, String>,
    mut addresses_for: impl FnMut(&Url) -> Result<Vec<SocketAddr>, String>,
    mut builder: impl FnMut(&Url, &Route, &[SocketAddr]) -> Result<reqwest::ClientBuilder, String>,
) -> Result<Document, String> {
    let page_session = target.work.as_ref().and(context.authentication);
    let deadline = Instant::now() + DOCUMENT_BUDGET;
    let mut visited = std::collections::HashSet::new();
    let mut any_proxy = false;
    let mut used_session = false;
    for hop in 0..=5 {
        if context.cancelled() {
            return Err("E_CANCELLED".into());
        }
        if !visited.insert(target.url.as_str().to_owned()) {
            return Err("E_DOCUMENT_INVALID".into());
        }
        let route = route_for(&target.url)?;
        let addresses = if route == Route::Direct {
            let addresses = addresses_for(&target.url)?;
            http::validate_addresses(&addresses.iter().map(SocketAddr::ip).collect::<Vec<_>>())?;
            addresses
        } else {
            any_proxy = true;
            Vec::new()
        };
        // Target parsing admits only exact platform work/share hosts for both routes.
        let client = builder(&target.url, &route, &addresses)?
            .build()
            .map_err(|_| "E_DOCUMENT_NETWORK")?;
        let mut request = client.get(target.url.clone())
            .header("Accept", "text/html,application/json")
            .header("Accept-Encoding", "identity")
            .header("User-Agent", "Ameow/0.5 work-document");
        // Do not upgrade a short-link job to an authenticated one on redirect.
        if let Some(auth) = page_session
            && target.work.is_some()
            && target.url.path().trim_end_matches('/') != "/newlogin"
            && let Some(cookie) = auth.work_page_cookie(&target.url)?
        {
            request = request.header(reqwest::header::COOKIE, cookie);
            used_session = true;
        }
        if context.cancelled() { return Err("E_CANCELLED".into()); }
        let mut response = http::waiting(
            request.send(),
            context.control,
            remaining(deadline)?,
        )
        .await
        .map_err(|code| {
            if code == "E_CANCELLED" {
                code
            } else {
                "E_DOCUMENT_NETWORK".into()
            }
        })?;
        if context.cancelled() { return Err("E_CANCELLED".into()); }
        if response.status().is_redirection() {
            if hop == 5 {
                return Err("E_DOCUMENT_INVALID".into());
            }
            let next = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| target.url.join(value).ok())
                .ok_or("E_URL_UNSAFE")?;
            if used_session && page_session.is_some_and(|auth| auth.contains_page_cookie(next.as_str())) {
                return Err("E_URL_UNSAFE".into());
            }
            target = target.follow(next)?;
            continue;
        }
        match response.status().as_u16() {
            200 => {}
            401 if target.work.is_some() => return Err("E_LOGIN_REQUIRED".into()),
            401 | 403 => return Err("E_ACCESS_DENIED".into()),
            407 => return Err("E_MEDIA_PROXY_UNSUPPORTED".into()),
            429 => return Err("E_RATE_LIMIT".into()),
            _ => return Err("E_DOCUMENT_HTTP".into()),
        }
        if target.work.is_none() {
            return Err("E_IDENTITY".into());
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("text/plain")
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !matches!(
            content_type.as_str(),
            "text/html" | "application/xhtml+xml" | "application/json" | "text/plain"
        ) || response
            .headers()
            .get(reqwest::header::CONTENT_ENCODING)
            .is_some_and(|value| value.as_bytes() != b"identity")
        {
            return Err("E_DOCUMENT_INVALID".into());
        }
        if response
            .content_length()
            .is_some_and(|bytes| bytes > DOCUMENT_LIMIT as u64)
        {
            return Err("E_DOCUMENT_LIMIT".into());
        }
        let mut body = Vec::new();
        while let Some(bytes) =
            http::waiting(response.chunk(), context.control, remaining(deadline)?)
                .await
                .map_err(|code| {
                    if code == "E_CANCELLED" {
                        code
                    } else {
                        "E_DOCUMENT_NETWORK".into()
                    }
                })?
        {
            if body.len().saturating_add(bytes.len()) > DOCUMENT_LIMIT {
                return Err("E_DOCUMENT_LIMIT".into());
            }
            body.extend_from_slice(&bytes);
        }
        if context.cancelled() { return Err("E_CANCELLED".into()); }
        let body = String::from_utf8(body).map_err(|_| "E_DOCUMENT_INVALID")?;
        if used_session && page_session.is_some_and(|auth| auth.contains_page_cookie(&body)) {
            return Err("E_DOCUMENT_INVALID".into());
        }
        return Ok(Document {
            target,
            body,
            content_type,
            requests: hop + 1,
            any_proxy,
            used_session,
        });
    }
    Err("E_DOCUMENT_INVALID".into())
}

#[cfg(test)]
mod tests;
