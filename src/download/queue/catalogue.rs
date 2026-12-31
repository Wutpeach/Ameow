//! The bridge owns only a short-lived resolver. Never construct a queue, register
//! the extension, update components, or acquire desktop ownership here.
use super::{
    Accepted, Arc, Control, DownloadIntent, DownloadServices, Model, PathBuf, ProcessObservation,
    Quality, Settings, Shared, available_lease, lock,
};
use crate::download::{
    current_page::CaptureWire, quality::QualityOptions, quality_cache::QualityCache,
};
use std::{path::Path, sync::MutexGuard};

pub(crate) struct BrowserCatalogue {
    services: DownloadServices,
    settings_path: PathBuf,
    #[cfg(all(windows, debug_assertions, feature = "dev-tools"))]
    isolated: bool,
    cache: QualityCache,
}

#[cfg(all(windows, debug_assertions, feature = "dev-tools"))]
pub(crate) fn development_component() -> Option<(PathBuf, String)> {
    // Explicit launch inputs only. Never accept executable paths from a web message.
    Some((
        std::env::var_os("AMEOW_BROWSER_EXTRACTOR")?.into(),
        std::env::var("AMEOW_BROWSER_EXTRACTOR_SHA256").ok()?,
    ))
}
impl BrowserCatalogue {
    pub(crate) fn new(root: &Path, instance: Option<&Path>) -> Self {
        Self {
            services: crate::download::composition::services(root.to_owned()),
            settings_path: instance.map_or_else(
                || root.join("ui-settings.json"),
                |dir| dir.join("settings.json"),
            ),
            cache: Default::default(),
            #[cfg(all(windows, debug_assertions, feature = "dev-tools"))]
            isolated: instance.is_some(),
        }
    }
    pub(crate) fn ready(&self) -> bool {
        let manager = &self.services.runtime;
        #[cfg(all(windows, debug_assertions, feature = "dev-tools"))]
        if manager.extractor().is_err()
            && self.isolated
            && let Some((path, hash)) = development_component()
        {
            if manager
                .provision_local_extractor(&path, &hash, &Control::default())
                .is_err()
            {
                return false;
            }
        }
        manager.extractor().is_ok_and(|lease| lease.file().is_ok())
    }
    pub(in crate::download) fn services(&self) -> &DownloadServices {
        &self.services
    }
    pub(in crate::download) fn settings(&self, output_dir: PathBuf) -> Result<Settings, String> {
        let fallback = Settings {
            quality: Quality::Balanced,
            output_dir,
            download: Default::default(),
            encoding: Default::default(),
            theme: Default::default(),
            language: Default::default(),
            tray_icon: Default::default(),
            cat_appearance: None,
            shortcut: Default::default(),
            notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(),
        };
        Settings::load(&self.settings_path, fallback)
    }
    pub(crate) fn query(
        &self,
        url: String,
        capture: Option<CaptureWire>,
        context: Option<String>,
    ) -> Result<QualityOptions, String> {
        self.with_source(|source,control| resolve(source, url, capture, context, control))
    }
    pub(crate) fn pinterest_candidates(&self, url: &str) -> Result<serde_json::Value, String> {
        if !self.ready() { return Err("E_CURRENT_PAGE_UNAVAILABLE".into()); }
        self.with_source(|source,control| pinterest(source, url, control))
    }
    fn with_source<T>(&self, query: impl FnOnce(Source<'_>, &Control) -> Result<T,String>) -> Result<T,String> {
        let mut settings = self.settings(self.services.runtime.root.join("output"))?;
        // Accepted validates an existing directory even for inspection. The user may
        // have unplugged their output drive. Never create it or require it for a read.
        crate::download::runtime::safe_dir(&self.services.runtime.root)?;
        settings.output_dir = self.services.runtime.root.clone();
        let source = Source {
            catalogue: Some(self),
            owner: None,
            local: Some(&settings),
            manager: &self.services.runtime,
            services: &self.services,
            quality_cache: &self.cache,
        };
        let control = Control::default();
        let cancel = control.clone();
        let (done, rx) = std::sync::mpsc::channel::<()>();
        std::thread::Builder::new()
            .name("catalogue-deadline".into())
            .spawn(move || {
                if matches!(
                    rx.recv_timeout(std::time::Duration::from_secs(45)),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                ) {
                    cancel.cancel();
                }
            })
            .map_err(|_| "E_BUSY")?;
        let result = query(source, &control);
        drop(done);
        result
    }
}
struct Source<'a> {
    catalogue: Option<&'a BrowserCatalogue>,
    owner: Option<&'a Shared>,
    local: Option<&'a Settings>,
    manager: &'a crate::download::runtime::RuntimeManager,
    services: &'a DownloadServices,
    quality_cache: &'a QualityCache,
}
impl Source<'_> {
    fn settings(&self) -> Result<Settings, String> {
        if let Some(settings) = self.local {
            return Ok(settings.clone());
        }
        let model = lock(&self.owner.ok_or("E_STOPPING")?.model);
        if model.stopping || model.app_update_draining {
            return Err("E_STOPPING".into());
        }
        Ok(model.settings.clone())
    }
    fn check_owner(&self, control: &Control) -> Result<Option<MutexGuard<'_, Model>>, String> {
        let model = self.owner.map(|o| lock(&o.model));
        if control.is_cancelled()
            || model
                .as_ref()
                .is_some_and(|m| m.stopping || m.app_update_draining)
        {
            return Err("E_CANCELLED".into());
        }
        Ok(model)
    }
}
pub(super) fn pinterest_shared(shared: &Shared, url: &str, control: &Control) -> Result<serde_json::Value, String> {
    pinterest(Source {
        catalogue: None, owner: Some(shared), local: None, manager: &shared.manager,
        services: &shared.services, quality_cache: &shared.quality_cache,
    }, url, control)
}

fn pinterest(shared: Source<'_>, url: &str, control: &Control) -> Result<serde_json::Value, String> {
    crate::download::request::pinterest_pin(url).ok_or("E_INVALID_REQUEST")?;
    let _query = shared.quality_cache.query_guard(control)?;
    let default = shared.settings()?.quality;
    let component = shared.manager.pinterest_extractor()?;
    let observer: Arc<dyn Fn(ProcessObservation) + Send + Sync> = Arc::new(|_| {});
    let requirements = shared.services.adapter.requirements().subset(&["yt-dlp.exe"]);
    let lease = shared.owner.and_then(|owner| available_lease(owner, &requirements))
        .or_else(|| shared.manager.prepare_cached_observed(&requirements, control, observer.clone(), |_| {}).ok().flatten())
        .ok_or("E_RUNTIME")?;
    let working = tempfile::Builder::new().prefix("pin-query-").tempdir_in(&shared.manager.root).map_err(|_| "E_STORAGE")?;
    let observations = crate::download::media_observation::Observations::default();
    let context = crate::download::adapter::ExecutionContext {
        extractor: Some(shared.manager), current_page: None, bandwidth: None, connections_per_task: 1,
        media_observations: &observations, authentication: None, workspace: working.path(), lease: &lease,
        requirements: &requirements, control, observer, admission: Arc::new(|_| Ok(())), events: Arc::new(|_| {}),
    };
    let value = crate::download::adapters::pinterest::candidates(url, default, &context)?;
    if shared.manager.pinterest_extractor()?.sha256() != component.sha256() { return Err("E_CURRENT_PAGE_UNAVAILABLE".into()); }
    let _guard = shared.check_owner(control)?;
    Ok(value)
}

pub(super) fn quality_options_shared(
    shared: &Shared,
    url: String,
    capture: Option<CaptureWire>,
    context: Option<String>,
    control: &Control,
) -> Result<QualityOptions, String> {
    resolve(
        Source {
            catalogue: None,
            owner: Some(shared),
            local: None,
            manager: &shared.manager,
            services: &shared.services,
            quality_cache: &shared.quality_cache,
        },
        url,
        capture,
        context,
        control,
    )
}
fn resolve(
    shared: Source,
    url: String,
    capture: Option<crate::download::current_page::CaptureWire>,
    cache_context: Option<String>,
    control: &Control,
) -> Result<crate::download::quality::QualityOptions, String> {
    crate::download::quality_cache::validate_context(cache_context.as_deref())?;
    let _query = shared.quality_cache.query_guard(control)?;
    let settings = shared.settings()?;
    let default = settings.quality;
    let run = || -> Result<_, String> {
        let (url,page) = if let Some(wire) = capture {
            if crate::download::work_identity::WorkKey::parse(&url)
                != crate::download::work_identity::WorkKey::parse(&wire.url)
            {
                return Err("E_PAGE_TARGET".into());
            }
            let (canonical,page) = crate::download::current_page::CurrentPageContext::validate_with_runtime(
                wire, Some(shared.manager),
            )?;
            (canonical,Some(page))
        } else {
            (url,None)
        };
        let mut accepted = Accepted::new(DownloadIntent {
            url,
            quality: default,
            output_dir: settings.output_dir,
            encoding: settings.encoding,
            clip: None,
        })?;
        if matches!(
            accepted.object,
            crate::download::request::Object::Gallery { .. }
        ) {
            return Ok(crate::download::quality::QualityOptions::empty(
                default, "policy",
            ));
        }
        crate::download::runtime::safe_dir(&shared.manager.root)?;
        let working = tempfile::Builder::new()
            .prefix("quality-query-")
            .tempdir_in(&shared.manager.root)
            .map_err(|_| "E_STORAGE")?;
        let observer: Arc<dyn Fn(ProcessObservation) + Send + Sync> = Arc::new(|_| {});
        let component = || {
            // Only the desktop can join its startup acquisition. Standalone Native stays read-only.
            if shared.owner.is_some() && shared.manager.root_source != crate::download::preparation::RuntimeRootSource::Unknown {
                shared.manager.require_extractor(control)
            } else {
                shared.manager.extractor()
            }
        };
        let page_options = |page: &crate::download::current_page::CurrentPageContext| -> Result<_, String> {
            if shared.catalogue.is_some_and(|catalogue| !catalogue.ready()) {
                return Err("E_CURRENT_PAGE_UNAVAILABLE".into());
            }
            if page.component().is_err() {
                page.attach_component(component()?);
            }
            let component = page.component()?;
            let (_path, _guard) = component.file()?;
            let key = crate::download::quality_cache::key(
                cache_context.as_deref(),
                &[
                    page.work.alias().as_bytes(),
                    page.fingerprint(),
                    component.sha256().as_bytes(),
                ],
            );
            if let Some(summary) = shared.quality_cache.summary(key) {
                return Ok(summary);
            }
            let env = shared
                .services
                .adapter
                .requirements()
                .environment(working.path())?;
            #[cfg(test)]
            shared
                .quality_cache
                .parses
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let discovery = crate::download::adapters::current_page::discover(
                page,
                working.path(),
                env,
                control,
                observer.clone(),
            )?;
            let lifetime = discovery.lifetime();
            let summary = discovery.quality_options(default);
            let _guard = shared.check_owner(control)?;
            shared.quality_cache.store(
                key,
                summary.clone(),
                shared.owner.map(|_| {
                    crate::download::adapters::current_page::PreparedDiscovery::new(discovery)
                }),
                lifetime,
            );
            Ok(summary)
        };
        if let Some(page) = page.as_deref().filter(|p| !p.uses_official()) { return page_options(page); }
        let requirements = shared
            .services
            .adapter
            .requirements()
            .subset(&["yt-dlp.exe"]);
        let lease = shared
            .owner
            .and_then(|owner| available_lease(owner, &requirements))
            .or_else(|| {
                shared
                    .manager
                    .prepare_cached_observed(&requirements, control, observer.clone(), |_| {})
                    .ok()
                    .flatten()
            })
            .ok_or("E_RUNTIME");
        if lease.is_err() && page.is_none() && url::Url::parse(&accepted.intent.url).is_ok_and(|url|
            url.host_str() == Some("www.xiaohongshu.com") && url.query().is_some()) {
            return Ok(QualityOptions::empty(default, "policy"));
        }
        let lease = lease?;
        let observations = crate::download::media_observation::Observations::default();
        let mut context = crate::download::adapter::ExecutionContext {
            extractor: Some(shared.manager),
            current_page: page.as_deref(),
            bandwidth: None,
            connections_per_task: 1,
            media_observations: &observations,
            authentication: None,
            workspace: working.path(),
            lease: &lease,
            requirements: &requirements,
            control,
            observer: observer.clone(),
            admission: Arc::new(|_| Ok(())),
            events: Arc::new(|_| {}),
        };
        let share = crate::download::quality_cache::share_key(&accepted);
        crate::download::adapters::anonymous::resolve_share(&mut accepted, &context, None)?;
        let authentication =
            if page.is_some() {
                None
            } else {
                crate::browser_sessions::Store::new(&shared.manager.root)
                    .snapshot(accepted.session_url(), working.path())?
            };
        context.authentication = authentication.as_ref();
        let _watch = authentication
            .as_ref()
            .map(|auth| auth.watch(control.clone()))
            .transpose()?;
        let auth_digest = match &authentication {
            Some(auth) => crate::download::runtime::hash(
                std::fs::File::open(&auth.path).map_err(|_| "E_SESSION_STORAGE")?,
            )?,
            None => "anonymous".into(),
        };
        let host = url::Url::parse(accepted.session_url())
            .map_err(|_| "E_INPUT")?
            .host_str()
            .ok_or("E_INPUT")?
            .to_owned();
        let grants = crate::browser_sessions::Store::new(&shared.manager.root)
            .list()?
            .into_iter()
            .filter(|view| host == view.site || host.ends_with(&format!(".{}", view.site)))
            .map(|view| (view.site, view.source_id, view.grant_id, view.synced_at))
            .collect::<Vec<_>>();
        let grant_digest = serde_json::to_vec(&grants).map_err(|_| "E_SESSION_STORAGE")?;
        let route = crate::download::network::engine_route(&accepted.intent.url)
            .map_err(|_| "E_NETWORK_ENGINE_ROUTE_UNSUPPORTED")?;
        // Short links can change destinations and grants between queries.
        let key = crate::download::quality_cache::key(
            cache_context.as_deref().filter(|_| share.is_none()),
            &[
                page.as_ref().map_or(accepted.intent.url.as_bytes(), |p| p.fingerprint().as_slice()),
                lease.digest.as_bytes(),
                auth_digest.as_bytes(),
                &grant_digest,
                format!("{route:?}").as_bytes(),
            ],
        );
        if authentication.as_ref().is_some_and(|auth| !auth.valid()) {
            return Err("E_CANCELLED".into());
        }
        if let Some(summary) = shared.quality_cache.summary(key) {
            return Ok(summary);
        }
        #[cfg(test)]
        shared
            .quality_cache
            .parses
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (mut summary, lifetime) = match crate::download::adapters::yt_dlp::quality_options(&accepted, &context) {
            Err(error) if error == "E_PAGE_RESOLVE_GAP" && !control.is_cancelled() => {
                if let Some(page) = page.as_deref() { return page_options(page); }
                let target = crate::download::adapters::anonymous::Target::parse(&accepted.intent.url).ok_or(error)?;
                let component = component()?;
                let (_, discovery, _) = crate::download::adapters::anonymous::discover(
                    target, &accepted.intent.url, &context, &component,
                )?;
                (discovery.quality_options(default), discovery.lifetime())
            }
            result => result?,
        };
        if control.is_cancelled() || authentication.as_ref().is_some_and(|auth| !auth.valid()) {
            return Err("E_CANCELLED".into());
        }
        let _guard = shared.check_owner(control)?;
        if share.is_none() {
            summary.work_binding = None;
        } else if summary.work_binding.is_none() {
            summary.work_binding = crate::download::work_identity::alias(&accepted.intent.url);
        }
        shared.quality_cache.store(share.or(key), summary.clone(), None, lifetime);
        Ok(summary)
    };
    match run() {
        Ok(mut options) => {
            options.default_quality = Some(shared.settings()?.quality);
            Ok(options)
        }
        Err(code)
            if matches!(
                code.as_str(),
                "E_PAGE_TARGET" | "E_CANCELLED" | "E_STOPPING"
            ) =>
        {
            Err(code)
        }
        Err(code) => Ok(QualityOptions::empty(shared.settings()?.quality, match code.as_str() {
            "E_LOGIN_REQUIRED" => "login_required",
            "E_ACCESS_DENIED" | "E_HTTP_FORBIDDEN" | "E_RATE_LIMIT" => "access_denied",
            "E_DOUYIN_DETAIL" => "detail_missing",
            "E_CURRENT_PAGE_UNAVAILABLE" => "component_unavailable",
            value if value.starts_with("E_PAGE_TARGET:") => "work_required",
            value if value.starts_with("E_EXTRACTOR_") => "component_unavailable",
            _ => "failed",
        })),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_offline_catalogue_missing_runtime_does_not_launch_or_create_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let reader = BrowserCatalogue::new(&root.join("runtime"), Some(root));
        let query = || {
            reader
                .query(
                    "https://youtu.be/jNQXAC9IVRw".into(),
                    None,
                    Some("a".repeat(64)),
                )
                .unwrap()
        };
        let first = query();
        assert!(first.levels.is_empty());
        assert_eq!(first.reason.as_deref(), Some("failed"));
        assert_eq!(first.default_quality, Some(Quality::Balanced));
        let id = "7000000000000000001";
        let url = format!("https://www.douyin.com/video/{id}");
        let capture = CaptureWire {
            site: crate::download::current_page::WorkSite::Douyin,
            work_id: id.into(), tab_id: 1, document_id: "doc-1".into(), page_epoch: 1,
            url: url.clone(), document_url: format!("https://www.douyin.com/jingxuan?modal_id={id}"),
            body: serde_json::json!({"aweme_detail":{"aweme_id":id,"video":{}}}).to_string(),
        };
        let missing = reader.query(url, Some(capture), None).unwrap();
        assert_eq!(missing.reason.as_deref(), Some("component_unavailable"));
        assert!(missing.levels.is_empty());
        assert!(!root.join("settings.json").exists());
        std::fs::write(
            root.join("settings.json"),
            serde_json::to_vec(
                &serde_json::json!({"quality":"Saver","output_dir":root.join("output")}),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(query().default_quality, Some(Quality::Saver));
        assert!(!root.join("output").exists());
        assert!(!root.join("runtime/browser-bridge").exists());
        assert_eq!(
            reader
                .cache
                .parses
                .load(std::sync::atomic::Ordering::SeqCst),
            0
        );
    }

    #[cfg(all(feature = "dev-tools", debug_assertions))]
    #[test]
    #[ignore = "requires trusted offline Extractor and independently supplied SHA-256"]
    fn quality_offline_catalogue_shares_only_verified_summaries() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let reader = BrowserCatalogue::new(&root.join("runtime"), Some(root));
        let path = PathBuf::from(std::env::var_os("AMEOW_TEST_EXTRACTOR").unwrap());
        reader
            .services
            .runtime
            .provision_local_extractor(
                &path,
                &std::env::var("AMEOW_TEST_EXTRACTOR_SHA256").unwrap(),
                &Control::default(),
            )
            .unwrap();
        let id = "7000000000000000001";
        let url = format!("https://www.douyin.com/video/{id}");
        let wire = CaptureWire {
            site: crate::download::current_page::WorkSite::Douyin,
            work_id: id.into(), tab_id: 1, document_id: "doc-1".into(), page_epoch: 1,
            url: url.clone(), document_url: format!("https://www.douyin.com/jingxuan?modal_id={id}"),
            body: serde_json::json!({"aweme_detail":{"aweme_id":id,"video":{"bitRateList":[{
                "width":1280,"height":720,"format":"mp4","playAddr":[{"src":"https://example.com/video.mp4"}]
            }]}}}).to_string(),
        };
        let read = |context: &str| {
            reader
                .query(url.clone(), Some(wire.clone()), Some(context.repeat(64)))
                .unwrap()
        };
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..3).map(|_| scope.spawn(|| read("a"))).collect();
            for h in handles {
                assert_eq!(h.join().unwrap().levels[0].short_edge, 720);
            }
        });
        let count = || {
            reader
                .cache
                .parses
                .load(std::sync::atomic::Ordering::SeqCst)
        };
        assert_eq!(count(), 1);
        std::fs::write(
            root.join("settings.json"),
            serde_json::to_vec(
                &serde_json::json!({"quality":"Saver","output_dir":root.join("output")}),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(read("a").default_quality, Some(Quality::Saver));
        assert_eq!(count(), 1);
        read("b");
        assert_eq!(count(), 2);
        reader.cache.expire_for_test();
        read("b");
        assert_eq!(count(), 3);
        assert!(!root.join("output").exists());
    }
}
