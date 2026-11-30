use super::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "recipient", rename_all = "snake_case", deny_unknown_fields)]
pub enum CleanupToken {
    Attempt { job_id: u64, attempt: u64, epoch: u64 },
    Preparation { generation: u64, epoch: u64 },
}

pub struct CleanupRecovery {
    pub applied: bool,
    pub status: &'static str,
}

impl DownloadCoordinator {
    pub fn inspection_cleanup_token(&self, job: u64) -> Option<CleanupToken> {
        let model = lock(&self.shared.model);
        let record = model.records.get(&job)?;
        if !record.view.inspect_only || record.view.phase != JobPhase::Held { return None; }
        if let Some(attempt) = &record.running {
            return (!attempt.owner.is_finished()).then(|| attempt.runner.cleanup_token(job)).flatten();
        }
        if record.view.slot_owned { return None; }
        let live = lock(&self.shared.preparation_owner_live);
        if !model.preparation_held || model.preparation_owner_lost || !*live { return None; }
        Some(CleanupToken::Preparation {
            generation: *lock(&self.shared.preparation_generation),
            epoch: lock(&self.shared.preparation_control).cleanup_revision(),
        })
    }

    pub fn retry_inspection_cleanup(&self, job: u64, expected: &CleanupToken) -> Result<CleanupRecovery, String> {
        let model = lock(&self.shared.model);
        let record = model.records.get(&job).ok_or("E_CLEANUP: Unknown task")?;
        if !record.view.inspect_only { return Err("E_CLEANUP: Task is not an inspection".into()); }
        match expected {
            CleanupToken::Attempt { job_id, attempt, .. } if *job_id != job || *attempt != u64::from(record.view.attempt) => {
                return Err("E_CLEANUP_STALE: Download attempt changed".into());
            }
            CleanupToken::Preparation { generation, .. } if *generation != *lock(&self.shared.preparation_generation) => {
                return Err("E_CLEANUP_STALE: Preparation owner changed".into());
            }
            _ => {}
        }
        if record.view.phase.terminal() {
            return Ok(CleanupRecovery { applied: false, status: "already_terminal" });
        }
        if let Some(attempt) = &record.running {
            if attempt.owner.is_finished() { return Err("E_CLEANUP: Task owner unavailable".into()); }
            return attempt.runner.retry_cleanup_expected(job, expected);
        }
        if record.view.slot_owned || model.preparation_owner_lost {
            return Err("E_CLEANUP: Task owner unavailable".into());
        }
        let CleanupToken::Preparation { epoch, .. } = expected else {
            return Err("E_CLEANUP_STALE: Cleanup recipient changed".into());
        };
        if !model.preparation_held || record.view.phase != JobPhase::Held {
            return Ok(CleanupRecovery { applied: false, status: "not_held" });
        }
        let live = lock(&self.shared.preparation_owner_live);
        if !*live { return Err("E_CLEANUP: Preparation owner unavailable".into()); }
        let control = lock(&self.shared.preparation_control);
        let current = control.cleanup_revision();
        if *epoch > current { return Err("E_CLEANUP_STALE: Unknown cleanup epoch".into()); }
        if *epoch < current { return Ok(CleanupRecovery { applied: false, status: "already_requested" }); }
        if current == u64::MAX { return Err("E_CLEANUP_STALE: Cleanup epoch exhausted".into()); }
        control.retry_cleanup();
        Ok(CleanupRecovery { applied: true, status: "requested" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_cleanup_recovery_is_bounded_by_recipient_epoch_and_generation() {
        let root = tempfile::tempdir().unwrap();
        let queue = super::super::tests::fake_backend(root.path());
        let first = queue.inspect("https://youtu.be/jNQXAC9IVRw".into(), Quality::Highest).unwrap();
        let second = queue.inspect("https://youtu.be/dQw4w9WgXcQ".into(), Quality::Highest).unwrap();
        {
            let mut model = lock(&queue.shared.model);
            model.preparation_requested = false;
            model.preparing = true;
            model.preparation_held = true;
            for record in model.records.values_mut() {
                record.view.phase = JobPhase::Held;
                record.view.resources_released = false;
            }
            *lock(&queue.shared.preparation_owner_live) = true;
            *lock(&queue.shared.preparation_generation) = 1;
            queue.shared.publish(&model);
        }
        let token = queue.inspection_cleanup_token(first).unwrap();
        assert_eq!(queue.inspection_cleanup_token(second), Some(token.clone()));
        crate::control::assert_cleanup_recovery_capacity_for_test(&queue, first);
        assert!(!queue.retry_inspection_cleanup(second, &token).unwrap().applied);
        let control = lock(&queue.shared.preparation_control).clone();
        assert_eq!(control.cleanup_revision(), 1);
        let next = queue.inspection_cleanup_token(second).unwrap();
        assert!(queue.retry_inspection_cleanup(second, &next).unwrap().applied);
        assert_eq!(control.cleanup_revision(), 2);
        crate::control::cli::assert_cli_cleanup_recovery_for_test(&queue, first);
        assert_eq!(control.cleanup_revision(), 3);
        assert!(queue.snapshot().jobs.iter().all(|job| !job.resources_released && job.phase == JobPhase::Held));
        *lock(&queue.shared.preparation_generation) = 2;
        assert!(queue.retry_inspection_cleanup(first, &next).is_err());
        assert_eq!(control.cleanup_revision(), 3);
        let current = queue.inspection_cleanup_token(first).unwrap();
        *lock(&queue.shared.preparation_owner_live) = false;
        assert!(queue.retry_inspection_cleanup(first, &current).is_err());
        assert!(queue.inspection_cleanup_token(first).is_none());
        assert_eq!(control.cleanup_revision(), 3);
        {
            let mut model = lock(&queue.shared.model);
            model.terminal(first, JobPhase::Cancelled);
            queue.shared.publish(&model);
        }
        assert_eq!(queue.retry_inspection_cleanup(first, &current).unwrap().status, "already_terminal");
        assert_eq!(control.cleanup_revision(), 3);
    }

    #[test]
    fn attempt_cleanup_rejects_previous_attempt_and_preserves_retained_resources() {
        let root = tempfile::tempdir().unwrap();
        let queue = super::super::tests::fake_backend(root.path());
        let job = queue.inspect("https://youtu.be/jNQXAC9IVRw".into(), Quality::Highest).unwrap();
        let runner = Arc::new(Coordinator::with_services(crate::download::composition::services(root.path().into())));
        {
            let mut state = lock(&runner.state);
            state.snapshot.job_id = job;
            state.snapshot.attempt = 1;
            state.snapshot.phase = Phase::Held;
        }
        let control = lock(&runner.state).control.clone();
        let (release, wait) = std::sync::mpsc::channel();
        let owner = thread::spawn(move || { let _ = wait.recv_timeout(Duration::from_secs(10)); });
        {
            let mut model = lock(&queue.shared.model);
            assert_eq!(model.launch(), Some(job));
            let record = model.records.get_mut(&job).unwrap();
            record.view.phase = JobPhase::Held;
            record.running = Some(RunningAttempt { runner: runner.clone(), owner, seen_revision: 0, seen_settlements: 0 });
            queue.shared.publish(&model);
        }
        let token = queue.inspection_cleanup_token(job).unwrap();
        crate::control::assert_cleanup_recovery_capacity_for_test(&queue, job);
        assert_eq!(control.cleanup_revision(), 1);
        let next = queue.inspection_cleanup_token(job).unwrap();
        assert!(queue.retry_inspection_cleanup(job, &next).unwrap().applied);
        assert_eq!(control.cleanup_revision(), 2);
        {
            let mut state = lock(&runner.state);
            state.snapshot.attempt = 2;
        }
        assert!(queue.retry_inspection_cleanup(job, &token).is_err());
        assert_eq!(control.cleanup_revision(), 2);
        lock(&runner.state).snapshot.attempt = 1;
        release.send(()).unwrap();
        let owner = lock(&queue.shared.model).records.get_mut(&job).unwrap().running.take().unwrap().owner;
        owner.join().unwrap();
        assert!(queue.retry_inspection_cleanup(job, &next).is_err());
        assert!(queue.snapshot().jobs[0].slot_owned);
        assert!(!queue.snapshot().jobs[0].resources_released);
    }
}
