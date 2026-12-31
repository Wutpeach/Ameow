//! Host-fetched work documents. Only a validated work page can use a site grant.
use crate::download::{
    adapter::ExecutionContext,
    contract::{AdapterResult, ExecutionRequest},
    diagnostics::{self, Failure},
    network::{self, Route},
    public_transfer as http,
    request::{Object, recognize},
    sensitive::SensitiveBytes,
    work_identity::{WorkKey, WorkSite},
};
use std::{
    net::SocketAddr,
    time::{Duration, Instant},
};
use url::Url;

const DOCUMENT_LIMIT: usize = 2 * 1024 * 1024; // v1 document parser bound.
pub(super) const DOCUMENT_BUDGET: Duration = Duration::from_secs(30);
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
        None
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
pub(super) fn remaining(deadline: Instant) -> Result<Duration, String> {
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
        || request.accepted.intent.clip.is_some()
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
pub(super) fn offline_spec(context: &ExecutionContext<'_>, executable: std::path::PathBuf)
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
        let (work, discovery, source) = discover(target, &request.accepted.intent.url, context, component)?;
        let mut media = context.with_workspace(context.workspace());
        media.authentication = None;
        super::current_page::execute_discovery(
            request, &work, discovery, component.sha256(), source, &media,
        )
    };
    run().map_err(|code| diagnostics::known(&code, if code == "E_STORAGE" { "verify" } else { "resolve" }))
}

pub(crate) fn discover(
    target: Target,
    input: &str,
    context: &ExecutionContext<'_>,
    component: &crate::download::runtime::OptionalToolLease,
) -> Result<(WorkKey, super::current_page::Discovery, &'static str), String> {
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
        document.request(input)?,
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
            Some("identity_conflict") => "E_IDENTITY",
            Some("target_not_found" | "invalid_document") if document.target.site == WorkSite::Douyin => "E_DOUYIN_DETAIL",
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
    Ok((work, discovery, source))
}
// Resolve only the public redirect chain. The ordinary attempt owns the final
// work's authorization until publication and never passes it to the short host.
pub(crate) fn resolve_share(
    accepted: &mut crate::download::request::Accepted,
    context: &ExecutionContext<'_>,
    binding: Option<&std::sync::OnceLock<String>>,
) -> Result<(), String> {
    if !is_short_link(&accepted.intent.url) && !matches!(accepted.object, Object::BilibiliShort { .. }) { return Ok(()); }
    let target = http::public_url(&accepted.intent.url)?;
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()
        .map_err(|_| "E_DOCUMENT_NETWORK")?;
    let (work, _) = runtime.block_on(follow_with(
        target, context, true,
        |url| network::resolve(url.as_str()).map_err(|_| "E_MEDIA_PROXY_UNSUPPORTED".into()),
        |url| http::resolve(url, context), http::client_builder,
    ))?;
    if work.scheme() != "https" { return Err("E_URL_UNSAFE".into()); }
    let mut intent = accepted.intent.clone();
    intent.url = work.to_string();
    let resolved = crate::download::request::Accepted::new(intent)?;
    if let Some(binding) = binding { bind_share(binding, &resolved.object)?; }
    accepted.intent.url = resolved.intent.url;
    accepted.object = resolved.object;
    Ok(())
}

// A work can require login before the engine has media metadata to admit.
pub(crate) fn bind_share(binding: &std::sync::OnceLock<String>, object: &Object) -> Result<(), String> {
    let key = object.provisional_key();
    if binding.get_or_init(|| key.clone()) != &key { return Err("E_IDENTITY".into()); }
    Ok(())
}

async fn fetch_with(
    target: Target,
    context: &ExecutionContext<'_>,
    route_for: impl FnMut(&Url) -> Result<Route, String>,
    addresses_for: impl FnMut(&Url) -> Result<Vec<SocketAddr>, String>,
    builder: impl FnMut(&Url, &Route, &[SocketAddr]) -> Result<reqwest::ClientBuilder, String>,
) -> Result<Document, String> {
    follow_with(target.url, context, false, route_for, addresses_for, builder).await?.1.ok_or_else(|| "E_IDENTITY".into())
}

async fn follow_with(
    mut url: Url,
    context: &ExecutionContext<'_>,
    stop_at_work: bool,
    mut route_for: impl FnMut(&Url) -> Result<Route, String>,
    mut addresses_for: impl FnMut(&Url) -> Result<Vec<SocketAddr>, String>,
    mut builder: impl FnMut(&Url, &Route, &[SocketAddr]) -> Result<reqwest::ClientBuilder, String>,
) -> Result<(Url, Option<Document>), String> {
    let bili = match recognize(&url) {
        Ok(Object::BilibiliShort { part, .. }) if stop_at_work => Some(part),
        _ => None,
    };
    let page_session = if stop_at_work || is_short_link(url.as_str()) { None } else { context.authentication };
    let deadline = Instant::now() + DOCUMENT_BUDGET;
    let mut visited = std::collections::HashSet::new();
    let mut any_proxy = false;
    let mut used_session = false;
    for hop in 0..=5 {
        if context.cancelled() {
            return Err("E_CANCELLED".into());
        }
        let target = Target::parse(url.as_str());
        if let Some(requested) = bili {
            match recognize(&url).map_err(|_| "E_IDENTITY")? {
                Object::BilibiliShort { part, .. } if part.is_none() || part == requested => {}
                Object::Bilibili { part, .. } if requested.is_none() || part == requested => return Ok((url, None)),
                _ => return Err("E_IDENTITY".into()),
            }
        } else {
            let work = &target.as_ref().ok_or("E_IDENTITY")?.work;
            if stop_at_work && work.is_some() { return Ok((url, None)); }
        }
        if !visited.insert(url.as_str().to_owned()) {
            return Err("E_DOCUMENT_INVALID".into());
        }
        let route = route_for(&url)?;
        let addresses = if route == Route::Direct {
            let addresses = addresses_for(&url)?;
            http::validate_addresses(&addresses.iter().map(SocketAddr::ip).collect::<Vec<_>>())?;
            addresses
        } else {
            any_proxy = true;
            Vec::new()
        };
        // Target parsing admits only exact platform work/share hosts for both routes.
        let client = builder(&url, &route, &addresses)?
            .build()
            .map_err(|_| "E_DOCUMENT_NETWORK")?;
        let mut request = client.get(url.clone())
            .header("Accept", "text/html,application/json")
            .header("Accept-Encoding", "identity")
            .header("User-Agent", "Ameow/0.5 work-document");
        if let Some(auth) = page_session
            && target.as_ref().is_some_and(|t| t.work.is_some())
            && url.path().trim_end_matches('/') != "/newlogin"
            && let Some(cookie) = auth.work_page_cookie(&url)?
        {
            request = request.header(reqwest::header::COOKIE, cookie);
            used_session = true;
        }
        if context.cancelled() { return Err("E_CANCELLED".into()); }
        let response = http::waiting(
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
                .and_then(|value| url.join(value).ok())
                .ok_or("E_URL_UNSAFE")?;
            if used_session && page_session.is_some_and(|auth| auth.contains_page_cookie(next.as_str())) {
                return Err("E_URL_UNSAFE".into());
            }
            url = if let Some(target) = target {
                target.follow(next)?.url
            } else {
                let next = http::public_url(next.as_str())?;
                if url.scheme() == "https" && next.scheme() != "https" { return Err("E_URL_UNSAFE".into()); }
                next
            };
            continue;
        }
        if response.status().as_u16() == 200 && !target.as_ref().is_some_and(|t| t.work.is_some()) {
            return Err("E_IDENTITY".into());
        }
        let (content_type, body) = read_document(response, context, deadline,
            target.as_ref().is_some_and(|t| t.work.is_some())).await?;
        let target = target.ok_or("E_IDENTITY")?;
        if used_session && page_session.is_some_and(|auth| auth.contains_page_cookie(&body)) {
            return Err("E_DOCUMENT_INVALID".into());
        }
        return Ok((url, Some(Document {
            target,
            body,
            content_type,
            requests: hop + 1,
            any_proxy,
            used_session,
        })));
    }
    Err("E_DOCUMENT_INVALID".into())
}

pub(super) async fn read_document(
    mut response: reqwest::Response,
    context: &ExecutionContext<'_>,
    deadline: Instant,
    work_page: bool,
) -> Result<(String, String), String> {
    match response.status().as_u16() {
        200 => {}
        401 if work_page => return Err("E_LOGIN_REQUIRED".into()),
        401 | 403 => return Err("E_ACCESS_DENIED".into()),
        407 => return Err("E_MEDIA_PROXY_UNSUPPORTED".into()),
        429 => return Err("E_RATE_LIMIT".into()),
        _ => return Err("E_DOCUMENT_HTTP".into()),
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
    Ok((content_type, body))
}

#[cfg(test)]
mod tests;
