use super::*;
use crate::download::{adapters::yt_dlp::identity as native_identity, request::ClipRange};
use serde_json::json;

fn fail_resolution(backend: &DownloadCoordinator, job: u64) {
    let mut model = lock(&backend.shared.model);
    assert_eq!(model.launch(), Some(job));
    model.settled(
        job,
        Snapshot {
            phase: Phase::Failure,
            resources_released: true,
            failure: Some(crate::download::adapters::yt_dlp::diagnostics::classify(
                &Phase::Resolving,
                "ERROR: unable to resolve host: Temporary failure in name resolution",
            )),
            ..Default::default()
        },
    );
    backend.shared.publish(&model);
}

fn proof(backend: &DownloadCoordinator, job: u64, id: &str) -> Result<IdentityAttestation, String> {
    let accepted = lock(&backend.shared.model).records[&job]
        .view
        .accepted
        .clone();
    native_identity::proof(
        &accepted,
        &json!({"id": id, "extractor_key": "BiliBili", "title": "synthetic identity"}),
    )
}

#[test]
fn retry_of_failed_page_starts_a_fresh_url_attempt_at_the_selected_quality() -> Result<(), String> {
    use crate::download::{
        current_page::{CaptureWire, PageSubmission, WorkSite},
        quality::QualitySource,
    };
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let backend = super::tests::fake_backend(root.path());
    let id = "7000000000000000001";
    let url = format!("https://www.douyin.com/video/{id}");
    let original = backend.submit_current_page(PageSubmission {
        quality: None,
        exact_short_edge: Some(720),
        cache_context: None,
        capture: CaptureWire {
            site: WorkSite::Douyin,
            work_id: id.into(),
            tab_id: 1,
            document_id: "test-page".into(),
            page_epoch: 1,
            url: url.clone(),
            document_url: format!(
                "https://www.douyin.com/jingxuan?modal_id={id}&private=OLD_CAPTURE"
            ),
            body: json!({"aweme_detail":{"aweme_id":id,"video":{}}}).to_string(),
        },
    })?;
    assert!(
        backend
            .submit(url.clone())
            .unwrap_err()
            .starts_with("E_DUPLICATE:")
    );
    fail_resolution(&backend, original);
    lock(&backend.shared.model).settings.quality = Quality::Saver;
    let retry = backend.retry(original)?;
    let model = lock(&backend.shared.model);
    let old = &model.records[&original];
    assert!(old.input.page().unwrap().request().is_err());
    let fresh = &model.records[&retry];
    assert!(fresh.input.page().is_none());
    assert_eq!(fresh.view.accepted.intent.url, url);
    assert_eq!(
        fresh.view.accepted.intent.quality,
        old.view.accepted.intent.quality
    );
    assert_eq!(fresh.view.accepted.exact_short_edge, Some(720));
    assert_eq!(
        fresh.view.accepted.quality_source,
        Some(QualitySource::Exact)
    );
    assert_eq!(fresh.view.attempt, 0);
    Ok(())
}

#[test]
fn resolved_share_blocks_a_duplicate_and_retry_rejects_a_redirect_to_another_work()
-> Result<(), String> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let backend = super::tests::fake_backend(root.path());
    let short = "https://v.douyin.com/AbC/";
    let original = backend.submit(short.into())?;
    let accepted = backend.snapshot().jobs[0].accepted.clone();
    let resolve = |id: &str| {
        native_identity::proof(
            &accepted,
            &json!({
                "id": id, "extractor_key": "Douyin", "webpage_url": format!("https://www.douyin.com/video/{id}")
            }),
        )
    };
    let first = resolve("7000000000000000001")?;
    admit_identity(&backend.shared, original, &first)?;
    assert!(
        backend
            .submit("https://www.douyin.com/jingxuan?modal_id=7000000000000000001".into())
            .unwrap_err()
            .starts_with("E_DUPLICATE:")
    );
    fail_resolution(&backend, original);
    let retry = backend.retry(original)?;
    let changed = resolve("7000000000000000002")?;
    assert!(
        admit_identity(&backend.shared, retry, &changed)
            .unwrap_err()
            .starts_with("E_IDENTITY:")
    );
    admit_identity(&backend.shared, retry, &first)
}

#[test]
fn failed_share_keeps_its_destination_before_media_admission() -> Result<(), String> {
    use crate::download::{adapters::anonymous::bind_share, request::Object};
    let root = tempfile::tempdir().unwrap();
    let queue = super::tests::fake_backend(root.path());
    let job = queue.submit("https://v.douyin.com/abc/".into())?;
    let target = |id: &str| Object::Generic { url: format!("https://www.douyin.com/video/{id}") };
    let first = target("7722326767524023579");
    bind_share(&lock(&queue.shared.model).records[&job].share_target, &first)?;
    fail_resolution(&queue, job);
    let retry = queue.retry(job)?;
    let model = lock(&queue.shared.model);
    let record = &model.records[&retry];
    assert!(record.view.identity.is_none());
    assert!(bind_share(&record.share_target, &target("7721376887217360137")).is_err());
    bind_share(&record.share_target, &first)
}

#[test]
fn quality_choice_freezes_the_previously_resolved_short_link() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let backend = super::tests::fake_backend(root.path());
    let url = "https://b23.tv/AbCd12";
    let accepted = Accepted::new(DownloadIntent {
        url: url.into(), output_dir: root.path().into(), quality: Quality::Balanced,
        encoding: Default::default(), clip: None,
    })?;
    let mut options = crate::download::quality::QualityOptions::from_rows(
        Quality::Balanced, [(Some(1280), Some(720), json!("aac"))],
    );
    options.work_binding = Some("bilibili:BV17x411w7KC:1".into());
    backend.shared.quality_cache.store(crate::download::quality_cache::share_key(&accepted),
        options, None, Duration::from_secs(60));
    let job = backend.submit_exact(url.into(), None, None, None, Some(720))?;
    let changed = proof(&backend, job, "BV1xx411c7mD")?;
    assert!(admit_identity(&backend.shared, job, &changed).is_err());
    admit_identity(&backend.shared, job, &proof(&backend, job, "BV17x411w7KC")?)
}

#[test]
fn bridge_binding_survives_a_fresh_queue_without_sharing_authorization() -> Result<(), String> {
    use crate::download::quality::QualityOptions;
    let mut options = QualityOptions::from_rows(Quality::Balanced, [(Some(1280), Some(720), json!("aac"))]);
    let first = "https://www.douyin.com/video/7722326767524023579";
    options.work_binding = crate::download::work_identity::alias(first);
    let wire = serde_json::to_value(&options).unwrap();
    let root = tempfile::tempdir().unwrap();
    let queue = super::tests::fake_backend(root.path());
    let submit = |url: &str, binding: &str| queue.submit_bound(url.into(), None, None, None, Some(720), Some(binding.into()));
    let short = "https://v.douyin.com/abc/";
    let pin = wire["work_binding"].as_str().unwrap();
    assert!(submit("https://xhslink.com/a/abc", pin).is_err());
    assert!(submit(short, "current-work:douyin:bad").is_err());
    let job = submit(short, pin)?;
    let actual = |id: &str| {
        let accepted = Accepted::new(DownloadIntent { url: format!("https://www.douyin.com/video/{id}"),
            quality: Quality::Balanced, output_dir: root.path().into(), clip: None, encoding: Default::default() })?;
        native_identity::proof(&accepted, &json!({"id":id,"extractor_key":"Douyin"}))
    };
    assert!(admit_identity(&queue.shared, job, &actual("7721376887217360137")?).is_err());
    admit_identity(&queue.shared, job, &actual("7722326767524023579")?)
}

#[test]
fn unknown_short_link_retry_preserves_intent_accepts_first_identity_and_deduplicates()
-> Result<(), String> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let output = root.path().join("original-output");
    fs::create_dir(&output).map_err(|e| e.to_string())?;
    let backend = super::tests::fake_backend(root.path());
    let clip = Some(ClipRange {
        start_ms: 1500,
        end_ms: 7500,
        precise: false,
    });
    let original = backend.submit_clip(
        "https://b23.tv/AbCd12".into(),
        Some(Quality::Saver),
        Some(output),
        clip,
    )?;
    fail_resolution(&backend, original);
    let before = backend.snapshot().jobs[0].clone();
    assert!(before.identity.is_none());
    assert_eq!(before.phase, JobPhase::Failure);
    backend.save_settings(Settings {
        quality: Quality::Highest,
        ..backend.snapshot().settings
    })?;

    let retried = backend.retry(original)?;
    assert_ne!(retried, original);
    assert!(
        backend
            .retry(original)
            .unwrap_err()
            .starts_with("E_DUPLICATE:")
    );
    let snapshot = backend.snapshot();
    let new = snapshot
        .jobs
        .iter()
        .find(|job| job.job_id == retried)
        .unwrap();
    assert_eq!(new.accepted.intent.url, before.accepted.intent.url);
    assert_eq!(new.accepted.intent.quality, Quality::Saver);
    assert_eq!(
        new.accepted.intent.output_dir,
        before.accepted.intent.output_dir
    );
    assert_eq!(new.accepted.intent.clip, clip);
    assert_eq!(new.accepted.object, before.accepted.object);
    assert_eq!(new.attempt, 0);
    assert!(new.identity.is_none());
    let first = proof(&backend, retried, "BV17x411w7KC")?;
    admit_identity(&backend.shared, retried, &first)?;
    assert_eq!(
        backend.snapshot().jobs[1].identity.as_ref(),
        Some(&first.identity)
    );
    assert!(
        backend
            .retry(original)
            .unwrap_err()
            .starts_with("E_DUPLICATE:")
    );

    fail_resolution(&backend, retried);
    let after = backend.snapshot();
    assert_eq!(after.jobs.len(), 2);
    for job in &after.jobs {
        assert_eq!(job.phase, JobPhase::Failure);
        assert_eq!(job.terminal_count, 1);
        assert!(job.resources_released);
        assert!(!job.slot_owned);
    }
    assert_eq!(
        after.jobs[0].failure.as_ref().map(|f| &f.code),
        before.failure.as_ref().map(|f| &f.code)
    );
    assert!(after.jobs[0].identity.is_none());
    Ok(())
}

#[test]
fn known_short_link_retry_rejects_changed_identity_from_either_saved_identity() -> Result<(), String>
{
    for keep_frozen in [true, false] {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = super::tests::fake_backend(root.path());
        let original = backend.submit("https://b23.tv/AbCd12".into())?;
        let first = proof(&backend, original, "BV17x411w7KC")?;
        admit_identity(&backend.shared, original, &first)?;
        fail_resolution(&backend, original);
        {
            let mut model = lock(&backend.shared.model);
            let record = model.records.get_mut(&original).unwrap();
            if keep_frozen {
                record.view.identity = None;
            } else {
                record.frozen_identity = None;
            }
        }
        let retried = backend.retry(original)?;
        let changed = proof(&backend, retried, "BV1xx411c7mD")?;
        assert!(
            admit_identity(&backend.shared, retried, &changed)
                .unwrap_err()
                .starts_with("E_IDENTITY:")
        );
        assert!(backend.snapshot().jobs[1].identity.is_none());
        admit_identity(&backend.shared, retried, &first)?;
        assert_eq!(
            backend.snapshot().jobs[1].identity.as_ref(),
            Some(&first.identity)
        );
        assert_eq!(backend.snapshot().jobs[0].phase, JobPhase::Failure);
    }
    Ok(())
}

#[test]
fn unknown_short_link_retry_cancellation_and_stopping_keep_the_original_failure()
-> Result<(), String> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let backend = super::tests::fake_backend(root.path());
    let original = backend.submit("https://b23.tv/AbCd12".into())?;
    fail_resolution(&backend, original);
    let retried = backend.retry(original)?;
    assert_eq!(backend.cancel_outcome(retried), CancelOutcome::Accepted);
    assert!(
        admit_identity(
            &backend.shared,
            retried,
            &proof(&backend, retried, "BV17x411w7KC")?
        )
        .is_err()
    );
    assert!(backend.retry(retried).unwrap_err().starts_with("E_RETRY:"));
    let snapshot = backend.snapshot();
    assert_eq!(snapshot.jobs[0].phase, JobPhase::Failure);
    assert_eq!(snapshot.jobs[1].phase, JobPhase::Cancelled);
    assert_eq!(snapshot.jobs[1].terminal_count, 1);
    lock(&backend.shared.model).stopping = true;
    assert!(
        backend
            .retry(original)
            .unwrap_err()
            .starts_with("E_STOPPING:")
    );
    assert_eq!(backend.snapshot().jobs.len(), 2);
    Ok(())
}
