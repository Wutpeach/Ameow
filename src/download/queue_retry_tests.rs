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
