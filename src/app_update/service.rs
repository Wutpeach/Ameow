//! One background owner for policy/persistence; GPUI only reads projections and sends actions.
use super::{
    BUILD_VERSION, Coordinator, Install, Phase, Snapshot, Version,
    session::Session,
    store::{atomic_json, now, read_json},
};
use crate::download::queue::{DownloadCoordinator, QueueWait};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const STARTUP_MS: u64 = 30_000;
const PERIOD_MS: u64 = 6 * 60 * 60 * 1000;
const MANUAL_LIMIT_MS: u64 = 10_000;
const INSTALL_QUIET_PERIOD: Duration = Duration::from_secs(30);
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Preferences {
    pub auto_update: bool,
    pub notify_updates: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            auto_update: true,
            notify_updates: true,
        }
    }
}
impl<'de> Deserialize<'de> for Preferences {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Stored {
            auto_update: Option<bool>,
            notify_updates: Option<bool>,
            auto_check: Option<bool>,
            auto_download: Option<bool>,
            idle_restart: Option<bool>,
        }
        let stored = Stored::deserialize(deserializer)?;
        Ok(Self {
            auto_update: stored.auto_update.unwrap_or_else(|| {
                stored.auto_check.unwrap_or(true)
                    && stored.auto_download.unwrap_or(true)
                    && stored.idle_restart.unwrap_or(true)
            }),
            notify_updates: stored.notify_updates.unwrap_or(true),
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartWait {
    Queue(QueueWait),
    Notes,
    QuietPeriod,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct View {
    #[serde(skip)]
    pub restart_wait: Option<RestartWait>,
    pub update: Snapshot,
    pub preferences: Preferences,
    pub saving: bool,
    pub save_error: Option<String>,
    pub saved: bool,
    pub launcher: bool,
    #[serde(default)]
    pub check_retry_secs:u64,
    #[serde(default)]
    pub check_error: Option<String>,
}
impl View {
    pub fn full_attention(&self) -> bool {
        self.preferences.notify_updates && matches!(self.update.phase,
            Phase::Available | Phase::Downloading | Phase::Verifying | Phase::Ready
                | Phase::WaitingForTasks | Phase::Switching | Phase::Failed | Phase::RolledBack)
    }
    pub fn attention(&self) -> bool {
        matches!(
            self.update.phase,
            Phase::Ready | Phase::WaitingForTasks | Phase::Switching | Phase::RolledBack
        )
    }
}
#[derive(Clone, Debug)]
pub enum Action {
    Check,
    Download,
    Restart,
    Later,
    Save(Preferences),
}
#[derive(Clone, Debug, Serialize)]
pub struct TrackedOperation {
    pub id: String,
    pub action: String,
    pub phase: String,
    pub done: bool,
    pub success: Option<bool>,
    pub error: Option<String>,
    pub target_version: Option<String>,
}
struct Shared {
    preferences_known: AtomicBool,
    tracked: Mutex<Option<TrackedOperation>>,
    next_operation: AtomicU64,
    view: Mutex<View>,
    coordinator: Mutex<Option<Arc<Coordinator>>>,
    cancel: AtomicBool,
    check_pending: AtomicBool,
    manual_restart: AtomicBool,
    waiting: AtomicBool,
    publish_gate: Mutex<()>,
    closing: AtomicBool,
    idle: Mutex<IdleWindow>,
}
struct IdleWindow {
    since: Option<Instant>,
    interaction: Instant,
    revision: Option<u64>,
}
impl Default for IdleWindow {
    fn default() -> Self {
        Self { since: None, interaction: Instant::now(), revision: None }
    }
}
impl IdleWindow {
    fn ready(&mut self, now: Instant, eligible: bool, revision: u64) -> bool {
        if !eligible || self.revision != Some(revision) {
            self.since = eligible.then_some(now);
            self.revision = Some(revision);
            return false;
        }
        let since = *self.since.get_or_insert(now);
        now.duration_since(since) >= INSTALL_QUIET_PERIOD
            && now.duration_since(self.interaction) >= INSTALL_QUIET_PERIOD
    }
}
#[derive(Clone)]
pub struct Handle {
    shared: Arc<Shared>,
    sender: mpsc::SyncSender<(Action, Option<String>)>,
}
impl Default for Handle {
    fn default() -> Self {
        Self::inert(View::default())
    }
}
impl Handle {
    pub fn inert(view: View) -> Self {
        let (sender, _) = mpsc::sync_channel(1);
        Self {
            sender,
            shared: Arc::new(Shared {
                preferences_known: AtomicBool::new(false),
                view: Mutex::new(view),
                tracked: Mutex::new(None),
                next_operation: AtomicU64::new(1),
                coordinator: Mutex::new(None),
                cancel: AtomicBool::new(false),
                check_pending: AtomicBool::new(false),
                manual_restart: AtomicBool::new(false),
                waiting: AtomicBool::new(false),
                publish_gate: Mutex::new(()),
                closing: AtomicBool::new(false),
                idle: Mutex::new(IdleWindow::default()),
            }),
        }
    }
    pub fn snapshot(&self) -> View {
        let mut view = self.shared.view.lock().unwrap().clone();
        if let Some(coordinator) = self.shared.coordinator.lock().unwrap().as_ref() {
            view.update = coordinator.snapshot();
        }
        if self.shared.check_pending.load(Ordering::Acquire)
            && !matches!(view.update.phase, Phase::Downloading | Phase::Verifying | Phase::WaitingForTasks | Phase::Switching)
        {
            view.update.phase = Phase::Checking;
        }
        view
    }
    pub fn user_interaction(&self) {
        *self.shared.idle.lock().unwrap() = IdleWindow::default();
    }
    /// The latest CLI action; installation remains pending across owner shutdown.
    pub fn tracked(&self) -> Option<TrackedOperation> {
        let mut operation = self.shared.tracked.lock().unwrap().clone()?;
        if operation.action == "install" && !operation.done {
            let view = self.snapshot();
            operation.phase = match view.restart_wait {
                Some(RestartWait::Queue(reason)) => reason.phase(),
                Some(RestartWait::Notes) => "waiting_for_notes",
                _ if view.update.phase == Phase::WaitingForTasks => "waiting_for_tasks",
                _ => "pending",
            }.into();
        }
        Some(operation)
    }
    #[cfg(test)]
    pub(crate) fn set_tracked_for_receipt_test(&self, operation: TrackedOperation) {
        *self.shared.tracked.lock().unwrap() = Some(operation);
    }
    pub fn preferences_known(&self) -> bool { self.shared.preferences_known.load(Ordering::Acquire) }
    pub fn accepted_install_version(&self) -> Option<String> {
        if !self.snapshot().launcher { return None; }
        self.shared.coordinator.lock().unwrap().as_ref()?.install().state().ok()?.current.map(|release| release.version)
    }
    pub fn send_tracked(&self, action: Action) -> Result<String, String> {
        let view = self.snapshot();
        if self.shared.coordinator.lock().unwrap().is_none() {
            return Err("E_APP_UPDATE_OWNER_UNAVAILABLE".into());
        }
        if matches!(&action, Action::Save(_)) && !self.preferences_known() { return Err("E_APP_UPDATE_SETTINGS_UNAVAILABLE".into()); }
        let name = match &action {
            Action::Check => "check",
            Action::Download if view.update.phase == Phase::Available => "download",
            Action::Restart if view.launcher && view.update.phase == Phase::Ready => "install",
            Action::Save(_) => "save",
            _ => return Err("E_APP_UPDATE_NOT_READY".into()),
        };
        let id = self.shared.next_operation.fetch_add(1, Ordering::Relaxed).to_string();
        {
            let mut tracked = self.shared.tracked.lock().unwrap();
            if tracked.as_ref().is_some_and(|op| !op.done) {
                return Err("E_APP_UPDATE_BUSY".into());
            }
            *tracked = Some(TrackedOperation { id: id.clone(), action: name.into(), phase: "pending".into(),
                done: false, success: None, error: None, target_version: view.update.version });
        }
        if !self.send_inner(action, Some(id.clone())) {
            finish_tracked(&self.shared, Some(&id), Err("E_APP_UPDATE_REQUEST_REJECTED".into()));
            return Err("E_APP_UPDATE_REQUEST_REJECTED".into());
        }
        Ok(id)
    }
    pub fn send(&self, action: Action) -> bool { self.send_inner(action, None) }
    fn send_inner(&self, action: Action, id: Option<String>) -> bool {
        // Cancellation is observed during an in-flight acquisition before preference persistence.
        match action {
            Action::Check => {
                let view = self.snapshot();
                if self.shared.closing.load(Ordering::Acquire) || view.check_retry_secs > 0
                    || matches!(view.update.phase, Phase::Checking | Phase::Downloading | Phase::Verifying | Phase::WaitingForTasks | Phase::Switching)
                    || self.shared.check_pending.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).is_err()
                { return false; }
                let sent = self.sender.try_send((Action::Check, id)).is_ok();
                if !sent { self.shared.check_pending.store(false,Ordering::Release); }
                sent
            }
            Action::Restart => {
                if self.shared.closing.load(Ordering::Acquire) { return false; }
                if !matches!(self.snapshot().update.phase, Phase::Ready | Phase::WaitingForTasks) {
                    return false;
                }
                self.shared.manual_restart.store(true, Ordering::Release);
                true
            }
            Action::Later => {
                if self.shared.closing.load(Ordering::Acquire) { return false; }
                self.shared.manual_restart.store(false, Ordering::Release);
                self.shared.waiting.store(false, Ordering::Release);
                self.set_restart_wait(None);
                let id = self.shared.tracked.lock().unwrap().as_ref()
                    .filter(|op| !op.done && op.action == "install").map(|op| op.id.clone());
                finish_tracked(&self.shared, id.as_deref(), Err("E_APP_UPDATE_CANCELLED".into()));
                true
            }
            Action::Save(p) => {
                let mut view = self.shared.view.lock().unwrap();
                if view.saving || self.shared.closing.load(Ordering::Acquire) {
                    return false;
                }
                if view.preferences.auto_update && !p.auto_update {
                    let _publish = self.shared.publish_gate.lock().unwrap();
                    self.shared.cancel.store(true, Ordering::Release);
                }
                view.saving = true;
                view.saved = false;
                view.save_error = None;
                let sent = self.sender.try_send((Action::Save(p), id)).is_ok();
                if !sent {
                    view.saving = false;
                    view.save_error = Some("E_APP_UPDATE_OWNER_UNAVAILABLE".into());
                }
                sent
            }
            action => self.sender.try_send((action, id)).is_ok(),
        }
    }
    pub fn start(
        settings: PathBuf,
        session: Option<Arc<Session>>,
        fixture: Option<PathBuf>,
    ) -> Self {
        Self::start_with(settings,session,fixture,None)
    }
    fn start_with(settings:PathBuf,session:Option<Arc<Session>>,fixture:Option<PathBuf>,install:Option<Install>)->Self {
        let mut handle = Self::default();
        let (sender, receiver) = mpsc::sync_channel(8);
        handle.sender = sender;
        handle.shared.view.lock().unwrap().launcher = session.is_some();
        let shared = handle.shared.clone();
        std::thread::Builder::new()
            .name("application-update-owner".into())
            .spawn(move || {
                let result = (|| -> Result<(), String> {
                    let coordinator = if let Some(install)=install {Arc::new(Coordinator::new(install))} else if let Some(session) = &session {
                        session.coordinator.clone()
                    } else {
                        Arc::new(Coordinator::new(Install::production(
                            super::default_install_root()?,
                        )?))
                    };
                    *shared.coordinator.lock().unwrap() = Some(coordinator.clone());
                    let prefs_path = settings.with_file_name("app-update-settings.json");
                    let preferences = if prefs_path.exists() {
                        read_json(&prefs_path)
                    } else {
                        Ok(Preferences::default())
                    };
                    match preferences {
                        Ok(p) => { shared.view.lock().unwrap().preferences = p; shared.preferences_known.store(true,Ordering::Release); },
                        Err(e) => shared.view.lock().unwrap().save_error = Some(e),
                    }
                    let started = Instant::now();
                    let mut schedule = Schedule::default();
                    let mut available = None::<(Vec<u8>, Option<String>)>;
                    loop {
                        let (action, operation_id) = match receiver.recv_timeout(Duration::from_millis(200)) {
                            Ok((a, id)) => (Some(a), id),
                            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                            Err(_) => (None, None),
                        };
                        let elapsed = started.elapsed().as_millis() as u64;
                        shared.view.lock().unwrap().check_retry_secs=schedule.last.map_or(0,|last|last.saturating_add(MANUAL_LIMIT_MS).saturating_sub(elapsed).div_ceil(1000));
                        let mut enabled_automatic = false;
                        if let Some(Action::Save(p)) = &action {
                            {
                                let mut v = shared.view.lock().unwrap();
                                v.saving = true;
                                v.saved = false;
                                v.save_error = None;
                            }
                            let result = (|| {
                                std::fs::create_dir_all(
                                    prefs_path.parent().ok_or("E_APP_UPDATE_SETTINGS")?,
                                )
                                .map_err(|e| e.to_string())?;
                                atomic_json(&prefs_path, p)
                            })();
                            let mut v = shared.view.lock().unwrap();
                            v.saving = false;
                            let receipt = result.clone();
                            match result {
                                Ok(()) => {
                                    enabled_automatic = !v.preferences.auto_update && p.auto_update;
                                    v.preferences = p.clone();
                                    v.saved = true;
                                    shared.preferences_known.store(true, Ordering::Release);
                                }
                                Err(e) => v.save_error = Some(e),
                            }
                            drop(v);
                            finish_tracked(&shared, operation_id.as_deref(), receipt);
                            shared.cancel.store(false, Ordering::Release);
                        }
                        let control = shared.view.lock().unwrap().clone();
                        let prefs = control.preferences;
                        let manual = matches!(action, Some(Action::Check));
                        let auto = action.is_none()
                            && control.save_error.is_none()
                            && !control.saving
                            && schedule.due(elapsed);
                        let download = matches!(action, Some(Action::Download))
                            || enabled_automatic
                                && available.is_some();
                        if !manual && !auto && !download {
                            continue;
                        }
                        let previous = coordinator.snapshot();
                        let checking_ready = manual && previous.phase == Phase::Ready;
                        let install_error = if previous.phase == Phase::Ready {
                            previous.error.clone()
                        } else {
                            available.as_ref().and_then(|(_, error)| error.clone())
                        };
                        if !checking_ready && matches!(
                            previous.phase,
                            Phase::Ready | Phase::WaitingForTasks | Phase::Switching
                        ) {
                            if manual { shared.check_pending.store(false,Ordering::Release); }
                            finish_tracked(&shared, operation_id.as_deref(), Err("E_APP_UPDATE_BUSY".into()));
                            continue;
                        }
                        if shared.closing.load(Ordering::Acquire) || control.saving {
                            if manual { shared.check_pending.store(false,Ordering::Release); }
                            finish_tracked(&shared, operation_id.as_deref(), Err("E_APP_UPDATE_BUSY".into()));
                            continue;
                        }
                        if manual && !schedule.manual_allowed(elapsed) {
                            shared.check_pending.store(false,Ordering::Release);
                            finish_tracked(&shared, operation_id.as_deref(), Err("E_APP_UPDATE_COOLDOWN".into()));
                            continue;
                        }
                        shared.cancel.store(false, Ordering::Release);
                        let result = (|| -> Result<(), String> {
                            if !download {
                                schedule.checked(elapsed);
                                {
                                    let mut view = shared.view.lock().unwrap();
                                    view.check_retry_secs=MANUAL_LIMIT_MS/1000;
                                    if manual { view.check_error=None; }
                                }
                                coordinator.set_state(Phase::Checking, None, None);
                                shared.check_pending.store(false,Ordering::Release);
                                let envelope = read_source(
                                    coordinator.install(),
                                    fixture.as_deref(),
                                    &shared.cancel,
                                )?;
                                if shared.cancel.load(Ordering::Acquire) {
                                    return Err("E_APP_UPDATE_CANCELLED".into());
                                }
                                let (signed, m) = coordinator
                                    .install()
                                    .trust()
                                    .verify_identity(&envelope, Some(now()))?;
                                let state=coordinator.install().state()?;
                                if Version::parse(&m.version)? <= Version::parse(BUILD_VERSION)? {
                                    if checking_ready && let Some(pending) = state.pending.as_ref()
                                        .filter(|pending| Some(pending.version.as_str()) == previous.version.as_deref()) {
                                        coordinator.install().verify_release(pending)?;
                                        coordinator.set_state(Phase::Ready, previous.version.clone(), previous.error.clone());
                                    } else {
                                        coordinator.no_update();
                                        available = None;
                                    }
                                    return Ok(());
                                }
                                m.validate_for_target(Some(now()), coordinator.install().trust().target())?;
                                let digest=m.bundle_sha256.clone().unwrap_or_else(|| super::hash(signed.payload.as_bytes()));
                                if state.failed.contains(&digest) {
                                    coordinator.set_state(Phase::RolledBack,state.current.map(|r|r.version),state.last_error);available=None;return Ok(());
                                }
                                if m.sequence<state.highest_sequence || m.sequence==state.highest_sequence && digest!=state.highest_manifest {return Err("E_APP_UPDATE_REPLAY".into());}
                                if let Some(pending) = state.pending.as_ref().filter(|pending| pending.version == m.version) {
                                    coordinator.install().verify_release(pending)?;
                                    available = Some((envelope, install_error.clone()));
                                    coordinator.set_state(Phase::Ready, Some(m.version), install_error.clone());
                                    return Ok(());
                                }
                                available = Some((envelope, install_error.clone()));
                                coordinator.set_state(Phase::Available, Some(m.version), install_error.clone());
                            }
                            if download || prefs.auto_update && control.save_error.is_none() {
                                let (envelope, _) =
                                    available.as_ref().ok_or("E_APP_UPDATE_CHECK_FIRST")?;
                                let result = coordinator.install().prepare_observed(
                                    envelope,
                                    &shared.cancel,
                                    |phase, version, n, total| {
                                        // Ready becomes visible only after the install transaction releases its lock.
                                        if phase==Phase::Ready{return;}
                                        let mut view = coordinator.view.lock().unwrap();
                                        *view = Snapshot {
                                            phase,
                                            version: Some(version),
                                            error: None,
                                            downloaded: n,
                                            total,
                                        };
                                    },
                                    fixture.as_deref(),
                                    &shared.publish_gate,
                                );
                                result?;
                                coordinator.set_state(Phase::Ready,coordinator.snapshot().version,install_error.clone());
                            }
                            Ok(())
                        })();
                        let receipt = result.clone();
                        let retained = checking_ready && result.is_err() && coordinator.install().state().ok()
                            .and_then(|state| state.pending)
                            .is_some_and(|pending| Some(pending.version.as_str()) == previous.version.as_deref()
                                && coordinator.install().verify_release(&pending).is_ok());
                        match result {
                            Ok(()) => {
                                schedule.finished(elapsed, false);
                            }
                            Err(_) if shared.cancel.load(Ordering::Acquire) => {
                                if retained {
                                    shared.view.lock().unwrap().check_error=Some("E_APP_UPDATE_CANCELLED".into());
                                    coordinator.set_state(Phase::Ready, previous.version, previous.error);
                                    schedule.finished(elapsed, false);
                                    finish_tracked(&shared, operation_id.as_deref(), receipt);
                                    continue;
                                }
                                let version = coordinator.snapshot().version;
                                coordinator.set_state(
                                    if available.is_some() {
                                        Phase::Available
                                    } else {
                                        Phase::Unchecked
                                    },
                                    version,
                                    install_error,
                                );
                                schedule.finished(elapsed, false);
                            }
                            Err(error) => {
                                schedule.finished(elapsed, true);
                                if manual && (retained || coordinator.snapshot().phase == Phase::Checking) {
                                    shared.view.lock().unwrap().check_error=Some("E_APP_UPDATE_CHECK_FAILED".into());
                                }
                                if retained {
                                    coordinator.set_state(Phase::Ready, previous.version, previous.error);
                                    finish_tracked(&shared, operation_id.as_deref(), receipt);
                                    continue;
                                }
                                coordinator.set_state(
                                    if error == "E_APP_UPDATE_TRUST_NOT_CONFIGURED" {
                                        Phase::Unavailable
                                    } else {
                                        Phase::Failed
                                    },
                                    coordinator.snapshot().version,
                                    Some(error),
                                );
                            }
                        }
                        finish_tracked(&shared, operation_id.as_deref(), receipt);
                    }
                })();
                if let Err(error) = result {
                    finish_current_tracked(&shared, Err(error.clone()));
                    if let Some(c) = shared.coordinator.lock().unwrap().as_ref() {
                        c.set_state(Phase::Failed, None, Some(error));
                    } else {
                        shared.view.lock().unwrap().update = Snapshot {
                            phase: Phase::Failed,
                            error: Some(error),
                            ..Default::default()
                        };
                    }
                }
            })
            .expect("application update owner");
        handle
    }
    fn set_restart_wait(&self, reason: Option<RestartWait>) {
        self.shared.view.lock().unwrap().restart_wait = reason;
    }
    /// Called on the existing queue command thread; it never performs network I/O.
    pub fn poll(
        &self,
        queue: &DownloadCoordinator,
        session: Option<&Session>,
    ) {
        let Some(session) = session else {
            return;
        };
        if !session.accepted.load(Ordering::Acquire) {
            return;
        }
        // Once final exit starts, queue shutdown must not revoke its saved revision.
        if self.shared.closing.load(Ordering::Acquire) {
            return;
        }
        let view = self.snapshot();
        if view.saving {
            self.shared.idle.lock().unwrap().ready(Instant::now(), false, 0);
            return;
        }
        if self.shared.manual_restart.swap(false, Ordering::AcqRel)
            && matches!(view.update.phase, Phase::Ready | Phase::WaitingForTasks)
        {
            self.shared.waiting.store(true, Ordering::Release);
        }
        if self.shared.waiting.load(Ordering::Acquire) {
            let control = self.shared.view.lock().unwrap();
            if control.saving {
                return;
            }
            drop(control);
            if let Some(reason) = queue.app_update_wait() {
                queue.reserve_app_update();
                session.cancel_host_exit();
                self.set_restart_wait(Some(RestartWait::Queue(reason)));
                if view.update.phase != Phase::WaitingForTasks {
                    session.coordinator.set_state(Phase::WaitingForTasks, view.update.version, None);
                }
                return;
            }
            match session.prepare_host_exit(true) {
                Ok(true) => self.set_restart_wait(None),
                Ok(false) => return self.set_restart_wait(Some(RestartWait::Notes)),
                Err(error) => return self.restart_failed(queue, session, error),
            }
            self.shared.closing.store(true, Ordering::Release);
            session.request_restart();
            return;
        } else if view.update.phase == Phase::WaitingForTasks {
            if session.cancel_restart(queue) {
                self.shared.closing.store(false, Ordering::Release);
                session
                    .coordinator
                    .set_state(Phase::Ready, view.update.version, None);
            }
        }
        let automatic = view.update.phase == Phase::Ready
            && view.update.error.is_none()
            && view.save_error.is_none()
            && view.preferences.auto_update;
        let blocker = automatic.then(|| queue.app_update_wait()).flatten();
        let eligible = automatic && blocker.is_none();
        let revision = if eligible { queue.shared_snapshot().revision } else { 0 };
        if !self.shared.idle.lock().unwrap().ready(Instant::now(), eligible, revision) {
            session.cancel_host_exit();
            self.set_restart_wait(automatic.then(|| blocker.map_or(RestartWait::QuietPeriod, RestartWait::Queue)));
            return;
        }
        if session.coordinator.prepare_restart().is_err() { return self.set_restart_wait(None); }
        match session.prepare_host_exit(false) {
            Ok(true) => self.set_restart_wait(None),
            Ok(false) => return self.set_restart_wait(Some(RestartWait::Notes)),
            Err(error) => return self.restart_failed(queue, session, error),
        }
        // Recheck settings and atomically arbitrate newly accepted work after candidate hashing.
        let control = self.shared.view.lock().unwrap();
        let mut idle = self.shared.idle.lock().unwrap();
        if !idle.ready(Instant::now(), true, queue.shared_snapshot().revision)
            || self.shared.check_pending.load(Ordering::Acquire) { session.cancel_host_exit();return; }
        #[cfg(target_os = "macos")]
        if session.is_macos_bundle() {
            if !control.saving && control.save_error.is_none()
                && control.preferences.auto_update && queue.app_update_idle() {
                self.shared.closing.store(true, Ordering::Release);
                session.request_restart();
            }else{session.cancel_host_exit();}
            return;
        }
        if !control.saving
            && control.save_error.is_none()
            && control.preferences.auto_update
            && queue.begin_idle_app_update()
        {
            self.shared.closing.store(true, Ordering::Release);
            session.request_restart();
        }else{session.cancel_host_exit();}
    }
    pub fn restart_failed(&self, queue: &DownloadCoordinator, session: &Session, error: String) {
        self.set_restart_wait(None);
        session.cancel_host_exit();
        let id = self.shared.tracked.lock().unwrap().as_ref()
            .filter(|op| !op.done && op.action == "install").map(|op| op.id.clone());
        finish_tracked(&self.shared, id.as_deref(), Err(error.clone()));
        self.shared.waiting.store(false, Ordering::Release);
        if session.cancel_restart(queue) {
            self.shared.closing.store(false, Ordering::Release);
        }
        if error == "E_NOTES_SAVE" {
            let version = session.coordinator.snapshot().version;
            session.coordinator.set_state(Phase::Ready, version, Some(error));
            return;
        }
        #[cfg(target_os = "macos")]
        let error = if error == "E_APP_UPDATE_AUTHORIZATION_CANCELLED" {
            error
        } else {
            super::macos_helper::record_result(session.coordinator.install(), Err(error))
                .expect_err("recording a failure cannot succeed")
        };
        #[cfg(target_os = "macos")]
        if session.requires_authorized_recovery() || error.starts_with("E_APP_UPDATE_AUTHORIZATION_") {
            let version = session.coordinator.snapshot().version;
            session.coordinator.set_state(Phase::Ready, version, Some(error));
            return;
        }
        session.coordinator.set_state(Phase::Failed, None, Some(error));
    }
}
fn finish_tracked(shared: &Shared, id: Option<&str>, result: Result<(), String>) {
    let Some(id) = id else { return; };
    let mut tracked = shared.tracked.lock().unwrap();
    let Some(op) = tracked.as_mut().filter(|op| op.id == id && !op.done) else { return; };
    op.done = true;
    op.success = Some(result.is_ok());
    op.phase = if result.is_ok() { "completed" } else { "failed" }.into();
    op.error = result.err();
}
fn finish_current_tracked(shared: &Shared, result: Result<(), String>) {
    let id = shared.tracked.lock().unwrap().as_ref().filter(|op| !op.done).map(|op| op.id.clone());
    finish_tracked(shared, id.as_deref(), result);
}
#[derive(Debug)]
struct Schedule {
    next: u64,
    last: Option<u64>,
    failures: u32,
}
impl Default for Schedule {
    fn default() -> Self {
        Self {
            next: STARTUP_MS,
            last: None,
            failures: 0,
        }
    }
}
impl Schedule {
    fn due(&self, now: u64) -> bool {
        now >= self.next
    }
    fn manual_allowed(&self, now: u64) -> bool {
        self.last
            .is_none_or(|last| now >= last.saturating_add(MANUAL_LIMIT_MS))
    }
    fn checked(&mut self, now: u64) {
        self.last = Some(now);
    }
    fn finished(&mut self, now: u64, failed: bool) {
        self.failures = if failed {
            self.failures.saturating_add(1)
        } else {
            0
        };
        self.next = now.saturating_add(if failed {
            backoff(self.failures)
        } else {
            PERIOD_MS
        });
    }
}
fn backoff(failures: u32) -> u64 {
    (60_000u64.saturating_mul(1u64 << failures.min(9))).min(PERIOD_MS)
}
#[cfg(test)]
mod tests;
fn read_source(
    install: &Install,
    fixture: Option<&Path>,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    if !install.trust().configured() {
        return Err("E_APP_UPDATE_TRUST_NOT_CONFIGURED".into());
    }
    #[cfg(any(test,all(feature = "app-update-fixture", debug_assertions)))]
    if let Some(root) = fixture {
        use std::io::Read;
        let mut bytes=Vec::new();std::fs::File::open(root.join("manifest.json")).and_then(|f|f.take(16385).read_to_end(&mut bytes)).map_err(|e| format!("E_APP_UPDATE_SOURCE: {e}"))?;
        if bytes.len()>16384{return Err("E_APP_UPDATE_MANIFEST_SIZE".into());}return Ok(bytes);
    }
    let _ = fixture;
    let source = match install.trust().target() {
        super::package::WINDOWS_TARGET => "ameow-update-windows-x64.json",
        super::package::MACOS_ARM_TARGET => "ameow-update-macos-arm64.json",
        _ => return Err("E_APP_UPDATE_IDENTITY".into()),
    };
    let mut url = url::Url::parse(&format!(
        "https://github.com/Wutpeach/Ameow/releases/latest/download/{source}"
    ))
    .unwrap();
    use std::io::Read;
    for _ in 0..8 {
        if cancel.load(Ordering::Acquire) {
            return Err("E_APP_UPDATE_CANCELLED".into());
        }
        if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
            return Err("E_APP_UPDATE_ORIGIN".into());
        }
        let route = crate::download::network::resolve(url.as_str())?;
        let mut builder = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(30));
        if let crate::download::network::Route::Proxy(proxy) = route {
            builder = builder.proxy(reqwest::Proxy::all(proxy).map_err(|e| e.to_string())?);
        }
        let response = builder
            .build()
            .and_then(|c| c.get(url.clone()).header("User-Agent", "Ameow").send())
            .map_err(|e| format!("E_APP_UPDATE_NETWORK: {e}"))?;
        if response.status().is_redirection() {
            url = url
                .join(
                    response
                        .headers()
                        .get("location")
                        .and_then(|h| h.to_str().ok())
                        .ok_or("E_APP_UPDATE_REDIRECT")?,
                )
                .map_err(|e| e.to_string())?;
            continue;
        }
        if !response.status().is_success() {
            return Err(format!("E_APP_UPDATE_HTTP: {}", response.status()));
        }
        let mut bytes = Vec::new();
        response
            .take(16385)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() > 16384 {
            return Err("E_APP_UPDATE_MANIFEST_SIZE".into());
        }
        return Ok(bytes);
    }
    Err("E_APP_UPDATE_REDIRECT".into())
}
