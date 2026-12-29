use super::*;
use crate::download::request::RequestedArtifact;

#[test]
fn audio_is_one_shot_and_retry_keeps_the_artifact() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let before = queue.snapshot().settings;
    let url = "https://youtu.be/00000000001".to_owned();
    let audio = queue.submit_audio(url.clone()).unwrap();
    assert!(queue.submit_audio(url.clone()).unwrap_err().starts_with("E_DUPLICATE:"));
    let video = queue.submit(url.clone()).unwrap();
    let cover = queue.submit_cover(url).unwrap();
    lock(&queue.shared.model).records.get_mut(&audio).unwrap().view.phase = JobPhase::Failure;
    let retry = queue.retry(audio).unwrap();
    let snapshot = queue.snapshot();
    assert_eq!(snapshot.settings, before);
    for (job, kind) in [(audio, RequestedArtifact::Audio), (retry, RequestedArtifact::Audio),
                        (video, RequestedArtifact::Media), (cover, RequestedArtifact::Cover)] {
        assert_eq!(snapshot.jobs.iter().find(|row| row.job_id == job).unwrap().accepted.artifact, kind);
    }
}

#[test]
fn cover_and_video_have_independent_admission_and_cover_never_changes_quality_default() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let before = queue.snapshot().settings;
    let url = "https://youtu.be/00000000001".to_owned();
    let video = queue.submit(url.clone()).unwrap();
    let cover = queue.submit_cover(url.clone()).unwrap();
    assert_ne!(cover, video);
    assert!(queue.submit_cover(url).unwrap_err().starts_with("E_DUPLICATE:"));
    let snapshot = queue.snapshot();
    assert_eq!(snapshot.settings, before);
    let selected = snapshot.jobs.iter().find(|job| job.job_id == cover).unwrap();
    assert_eq!(selected.accepted.artifact, RequestedArtifact::Cover);
    assert_eq!(selected.accepted.preferred_engine, super::super::contract::Downloader::YtDlp);
    assert!(selected.accepted.intent.clip.is_none());
    assert!(selected.delivered.is_none());
    assert!(!selected.phase.terminal());
}

#[test]
fn cover_rejects_private_urls_without_guessing_former_gallery_content() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    for url in ["http://localhost/image.jpg", "file:///image.jpg"] {
        assert!(queue.submit_cover(url.into()).is_err(), "unexpected admission: {url}");
    }
    assert!(queue.snapshot().jobs.is_empty());
    assert!(queue.submit_cover("https://imgur.com/a/abc1234".into()).is_ok());
}

#[test]
fn legacy_accepted_payload_stays_media_and_cover_retry_keeps_artifact() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let id = queue.submit_cover("https://youtu.be/00000000001".into()).unwrap();
    {
        let mut model = lock(&queue.shared.model);
        model.records.get_mut(&id).unwrap().view.phase = JobPhase::Failure;
    }
    let retried = queue.retry(id).unwrap();
    let snapshot = queue.snapshot();
    assert_eq!(snapshot.jobs.iter().find(|job| job.job_id == retried).unwrap().accepted.artifact, RequestedArtifact::Cover);
    let mut old = serde_json::to_value(&snapshot.jobs[0].accepted).unwrap();
    old.as_object_mut().unwrap().remove("artifact");
    let decoded: Accepted = serde_json::from_value(old).unwrap();
    assert_eq!(decoded.artifact, RequestedArtifact::Media);
}
