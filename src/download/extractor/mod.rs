//! The optional parser has its own writer lock and selection. Readers never take
//! the network path, block the downloader lock, or depend on a running desktop.
use super::{
    Control, OptionalToolLease, ProcessSpec, check_file, child_environment, lock_preparation,
    open_identity_file, process_supervisor, safe_dir, typed_safe_existing_dir,
};
use release::{Anchor, Proof, Source};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
mod offline;
mod release;
#[cfg(test)]
mod tests;

const INVALID: &str = "E_EXTRACTOR_IDENTITY";
const STORAGE: &str = "E_EXTRACTOR_STORAGE";
const ABSENT: &str = "E_EXTRACTOR_UNCONFIGURED";
pub(super) const MISSING: &str = "E_EXTRACTOR_MISSING";
const STATE: &str = "selection.json";
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExtractorAction {
    Status,
    Update,
    Rollback,
    Uninstall,
}
#[derive(Default, Clone, Debug, Serialize)]
pub struct ExtractorStatus {
    pub local: bool,
    pub ready: bool,
    pub configured: bool,
    pub version: Option<String>,
    pub previous: Option<String>,
    pub disabled: bool,
}
struct Release {
    version: String,
    order: [u32; 3],
    sequence: u64,
    digest: String,
    size: u64,
}
impl Release {
    fn path(&self, dir: &Path) -> PathBuf {
        dir.join(format!(
            "parser-{}{}",
            self.digest,
            std::env::consts::EXE_SUFFIX
        ))
    }
    fn open(&self, dir: &Path) -> Result<Arc<OptionalToolLease>, String> {
        let path = self.path(dir);
        let meta = fs::symlink_metadata(&path).map_err(|_| INVALID)?;
        if meta.len() != self.size {
            return Err(INVALID.into());
        }
        let mut tool = lease(&path, &self.digest)?;
        Arc::get_mut(&mut tool).ok_or(INVALID)?.pinterest = self.order >= [0, 1, 1];
        Ok(tool)
    }
}
fn check(control: &Control) -> Result<(), String> {
    if control.is_cancelled() {
        Err("E_CANCELLED".into())
    } else {
        Ok(())
    }
}
pub(super) fn lease(path: &Path, digest: &str) -> Result<Arc<OptionalToolLease>, String> {
    let expected = digest.to_ascii_uppercase();
    let guard = check_file(path, &expected).map_err(|_| INVALID)?;
    #[cfg(target_os = "macos")]
    let identity = super::identity::PathIdentity::capture(path).map_err(|_| INVALID)?;
    #[cfg(target_os = "macos")]
    identity.validate_handle(&guard).map_err(|_| INVALID)?;
    Ok(Arc::new(OptionalToolLease {
        pinterest: false,
        bundled_version: None,
        path: path.into(),
        expected,
        _guard: guard,
        #[cfg(windows)]
        _offline_dirs: Vec::new(),
        #[cfg(target_os = "macos")]
        identity,
    }))
}
pub(super) fn probe(
    tool: &OptionalToolLease,
    version: Option<&str>,
    control: &Control,
) -> Result<bool, String> {
    const ERROR: &str = "E_EXTRACTOR_PROBE";
    check(control)?;
    let work = tempfile::tempdir().map_err(|_| STORAGE)?;
    let (executable, _guard) = tool.file()?;
    let spec = ProcessSpec {
        executable,
        args: vec!["--version".into()],
        cwd: work.path().into(),
        env: child_environment(work.path()).map_err(|_| STORAGE)?,
        stdout_limit: 256,
        stderr_limit: 256,
        timeout: Some(Duration::from_secs(5)),
    };
    let output = process_supervisor::run(spec, control, Arc::new(|_| {})).map_err(|_| ERROR)?;
    check(control)?;
    let reported = std::str::from_utf8(&output.stdout)
        .ok()
        .and_then(|s| s.trim_end().strip_prefix("ameow-extractor "))
        .and_then(|s| s.strip_suffix(" (JSON protocol 1)"))
        .ok_or(ERROR)?;
    if output.exit_code != 0
        || !output.facts.resources_releasable()
        || output.facts.stdout_truncated
        || !output.stderr.is_empty()
        || reported.is_empty()
        || version.is_some_and(|v| v != reported)
    {
        return Err(ERROR.into());
    }
    tool.file()?;
    Ok(release::triplet(reported).is_ok_and(|v| v >= [0, 1, 1]))
}

// Keep the authenticated high-water proof on explicit rollback and uninstall.
// Local metadata never supplies the expected checksum or executable path.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    highest: Option<Proof>,
    previous: Option<Proof>,
    rolled_back: bool,
    disabled: bool,
}
impl Selection {
    fn active(&self) -> Option<&Proof> {
        if self.disabled {
            None
        } else if self.rolled_back {
            self.previous.as_ref()
        } else {
            self.highest.as_ref()
        }
    }
}
struct Store<'a> {
    offline: Option<PathBuf>,
    dir: PathBuf,
    trust: Trust<'a>,
}
enum Trust<'a> {
    Signed(Anchor, &'a dyn Source),
    #[cfg(debug_assertions)]
    Local,
    #[cfg(test)]
    Fixture(&'a tests::Fixture),
}
impl Store<'_> {
    fn configured(root: &Path) -> Option<Self> {
        if !cfg!(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        )) {
            return None;
        }
        if let Some(anchor) = release::PRODUCTION {
            return Some(Self {
                offline: super::offline_directory(),
                dir: root.join("extractor-v1"),
                trust: Trust::Signed(anchor, &release::Github),
            });
        }
        #[cfg(debug_assertions)]
        if root
            .join(LOCAL_DIR)
            .join(STATE)
            .try_exists()
            .unwrap_or(false)
        {
            return Some(Self {
                offline: None,
                dir: root.join(LOCAL_DIR),
                trust: Trust::Local,
            });
        }
        None
    }
    fn verify(&self, p: &Proof) -> Result<Release, String> {
        match &self.trust {
            Trust::Signed(anchor, _) => anchor.verify(p),
            #[cfg(debug_assertions)]
            Trust::Local => local_release(p),
            #[cfg(test)]
            Trust::Fixture(f) => f.verify(p),
        }
    }
    fn source(&self) -> Result<&dyn Source, String> {
        match &self.trust {
            Trust::Signed(_, s) => Ok(*s),
            #[cfg(debug_assertions)]
            Trust::Local => Err(ABSENT.into()),
            #[cfg(test)]
            Trust::Fixture(f) => Ok(*f),
        }
    }
    fn load(&self) -> Result<Selection, String> {
        let path = self.dir.join(STATE);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Selection::default()),
            Ok(m) if m.len() <= 65536 && crate::download::is_plain_file(&m) => (),
            _ => return Err(INVALID.into()),
        }
        typed_safe_existing_dir(&self.dir).map_err(|_| INVALID)?;
        let input = open_identity_file(&path).map_err(|_| INVALID)?;
        let s: Selection = serde_json::from_reader(input.take(65537)).map_err(|_| INVALID)?;
        if s.highest.is_none() && !s.disabled || s.rolled_back && s.previous.is_none() {
            return Err(INVALID.into());
        }
        Ok(s)
    }
    fn cached(&self) -> Result<Arc<OptionalToolLease>, String> {
        let s = self.load()?;
        if s.disabled {
            return Err(ABSENT.into());
        }
        if let Some(active) = s.active() {
            return self.verify(active)?.open(&self.dir);
        }
        // MISSING alone permits automatic network bootstrap. A damaged
        // distribution must never be mistaken for an ordinary empty cache.
        let root = self.offline.as_deref().ok_or(MISSING)?;
        self.bundled(root).map(|(_, _, tool)| tool)
    }
    fn status(&self, s: &Selection) -> Result<ExtractorStatus, String> {
        if !s.disabled
            && s.active().is_none()
            && let Some(root) = &self.offline
        {
            let bundled = self.bundled(root).ok();
            return Ok(ExtractorStatus {
                configured: true,
                ready: bundled.is_some(),
                version: bundled.map(|(_, release, _)| release.version),
                ..Default::default()
            });
        }
        let active = s.active().map(|p| self.verify(p)).transpose()?;
        let ready = active.as_ref().is_some_and(|r| r.open(&self.dir).is_ok());
        let version = active.map(|r| r.version);
        let previous = if s.disabled || s.rolled_back {
            None
        } else {
            s.previous
                .as_ref()
                .and_then(|p| self.verify(p).ok())
                .map(|r| r.version)
        };
        #[cfg(debug_assertions)]
        let local = matches!(self.trust, Trust::Local);
        #[cfg(not(debug_assertions))]
        let local = false;
        Ok(ExtractorStatus {
            local,
            ready,
            configured: true,
            version,
            previous,
            disabled: s.disabled,
        })
    }
    fn lock(&self) -> Result<fs::File, String> {
        safe_dir(self.dir.parent().ok_or(STORAGE)?).map_err(|_| STORAGE)?;
        safe_dir(&self.dir).map_err(|_| STORAGE)?;
        lock_preparation(&self.dir).map_err(|e| {
            if e.kind() == std::io::ErrorKind::WouldBlock
                || cfg!(windows) && e.raw_os_error() == Some(32)
            {
                "E_EXTRACTOR_BUSY".into()
            } else {
                STORAGE.into()
            }
        })
    }
    fn save(&self, s: &Selection, control: &Control) -> Result<ExtractorStatus, String> {
        let status = self.status(s)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.dir).map_err(|_| STORAGE)?;
        serde_json::to_writer(&mut file, s).map_err(|_| STORAGE)?;
        file.as_file().sync_all().map_err(|_| STORAGE)?;
        check(control)?;
        file.persist(self.dir.join(STATE)).map_err(|_| STORAGE)?;
        self.clean(s);
        Ok(status)
    }
    fn clean(&self, s: &Selection) {
        let keep = [s.highest.as_ref(), s.previous.as_ref()]
            .into_iter()
            .flatten()
            .filter(|_| !s.disabled)
            .filter_map(|p| self.verify(p).ok())
            .map(|r| r.path(&self.dir))
            .collect::<Vec<_>>();
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if keep.contains(&path) {
                continue;
            }
            let name = entry.file_name();
            let Some(hex) = name
                .to_str()
                .and_then(|s| s.strip_prefix("parser-"))
                .and_then(|s| s.strip_suffix(std::env::consts::EXE_SUFFIX))
            else {
                continue;
            };
            if hex.len() != 64
                || !hex.bytes().all(|b| b.is_ascii_hexdigit())
                || !entry.file_type().is_ok_and(|t| t.is_file())
            {
                continue;
            }
            // Windows identity handles deny deletion. Mac leases hold a shared flock.
            #[cfg(target_os = "macos")]
            let Some(_guard) = fs::File::open(&path).ok().filter(|f| f.try_lock().is_ok()) else {
                continue;
            };
            let _ = fs::remove_file(path);
        }
    }
}

impl Store<'_> {
    fn install(
        &self,
        mut s: Selection,
        proof: Proof,
        acquire: impl FnOnce(&Release) -> Result<Vec<u8>, String>,
        control: &Control,
    ) -> Result<ExtractorStatus, String> {
        let release = self.verify(&proof)?;
        let same = s.highest.as_ref() == Some(&proof);
        if !same && let Some(old) = &s.highest {
            let highest = self.verify(old)?;
            if release.sequence <= highest.sequence || release.order <= highest.order {
                return Err("E_EXTRACTOR_DOWNGRADE".into());
            }
        }
        check(control)?;
        let path = release.path(&self.dir);
        let mut staged = None;
        let candidate = if let Ok(tool) = release.open(&self.dir) {
            tool
        } else {
            let bytes = acquire(&release)?;
            check(control)?;
            if bytes.len() as u64 != release.size || super::hash(&bytes[..])? != release.digest {
                return Err(INVALID.into());
            }
            let mut file = tempfile::Builder::new()
                .suffix(std::env::consts::EXE_SUFFIX)
                .tempfile_in(&self.dir)
                .map_err(|_| STORAGE)?;
            file.write_all(&bytes).map_err(|_| STORAGE)?;
            #[cfg(target_os = "macos")]
            {
                use std::os::unix::fs::PermissionsExt;
                file.as_file()
                    .set_permissions(fs::Permissions::from_mode(0o700))
                    .map_err(|_| STORAGE)?;
            }
            file.as_file().sync_all().map_err(|_| STORAGE)?;
            let temp = file.into_temp_path();
            let tool = lease(&temp, &release.digest)?;
            staged = Some(temp);
            tool
        };
        probe(&candidate, Some(&release.version), control)?;
        drop(candidate);
        check(control)?;
        if let Some(file) = staged {
            if let Ok(meta) = fs::symlink_metadata(&path)
                && !crate::download::is_plain_file(&meta)
            {
                return Err(INVALID.into());
            }
            file.persist(&path).map_err(|_| STORAGE)?;
        }
        let _verified = release.open(&self.dir)?;
        if !same {
            s.previous = s.active().cloned();
            s.highest = Some(proof);
        }
        s.disabled = false;
        s.rolled_back = false;
        self.save(&s, control)
    }
    fn manage(
        &self,
        action: ExtractorAction,
        control: &Control,
        automatic: bool,
    ) -> Result<ExtractorStatus, String> {
        check(control)?;
        if action == ExtractorAction::Status {
            return self.status(&self.load()?);
        }
        if automatic && self.offline.is_some() {
            return self.status(&self.load()?);
        }
        let _writer = match self.lock() {
            Ok(writer) => writer,
            Err(e) if automatic && e == "E_EXTRACTOR_BUSY" => {
                // Join a concurrent first installation without duplicating its request.
                let deadline = std::time::Instant::now() + Duration::from_secs(45);
                loop {
                    check(control)?;
                    if std::time::Instant::now() >= deadline {
                        return Err(e);
                    }
                    std::thread::sleep(Duration::from_millis(100));
                    if let Ok(_guard) = self.lock() {
                        return self.status(&self.load()?);
                    }
                }
            }
            Err(e) => return Err(e),
        };
        let mut s = self.load()?;
        match action {
            ExtractorAction::Status => unreachable!(),
            ExtractorAction::Update => {
                if automatic && (s.disabled || s.active().is_some()) {
                    return self.status(&s);
                }
                let proof = release::latest(self.source()?, control)?;
                // The first explicit online update may repair missing media,
                // but must not downgrade an authenticated bundled version.
                if s.highest.is_none()
                    && let Some(root) = &self.offline
                    && let Ok((bundled, current, _)) = self.bundled(root)
                    && proof != bundled
                {
                    let next = self.verify(&proof)?;
                    if next.sequence <= current.sequence || next.order <= current.order {
                        return Err("E_EXTRACTOR_DOWNGRADE".into());
                    }
                }
                self.install(
                    s,
                    proof,
                    |release| release::binary(self.source()?, release, control),
                    control,
                )
            }
            ExtractorAction::Rollback => {
                if s.disabled || s.rolled_back {
                    return Err(ABSENT.into());
                }
                let previous = self.verify(s.previous.as_ref().ok_or(ABSENT)?)?;
                let current = self.verify(s.highest.as_ref().ok_or(ABSENT)?)?;
                if previous.sequence >= current.sequence || previous.order >= current.order {
                    return Err(INVALID.into());
                }
                let tool = previous.open(&self.dir)?;
                probe(&tool, Some(&previous.version), control)?;
                s.rolled_back = true;
                self.save(&s, control)
            }
            ExtractorAction::Uninstall => {
                s.previous = None;
                s.rolled_back = false;
                s.disabled = true;
                self.save(&s, control)
            }
        }
    }
}

pub fn manage_extractor(
    root: &Path,
    action: ExtractorAction,
    control: &Control,
) -> Result<ExtractorStatus, String> {
    match Store::configured(root) {
        Some(store) => store.manage(action, control, false),
        None if action == ExtractorAction::Status => Ok(ExtractorStatus::default()),
        None => Err(ABSENT.into()),
    }
}
pub(super) fn cached(root: &Path) -> Result<Arc<OptionalToolLease>, String> {
    Store::configured(root).ok_or(ABSENT)?.cached()
}

type Prepared = Result<Arc<OptionalToolLease>, String>;

// Only concurrent requests share a result. Later requests must see explicit
// uninstall/rollback and may retry after a network failure.
#[derive(Default)]
pub(super) struct Preparation(Mutex<Option<Vec<mpsc::Sender<Prepared>>>>);

impl Preparation {
    pub(super) fn run(&self, control: &Control, acquire: impl FnOnce() -> Prepared) -> Prepared {
        loop {
            check(control)?;
            let mut pending = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let Some(waiters) = pending.as_mut() else {
                *pending = Some(Vec::new());
                drop(pending);
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(acquire));
                let waiters = self
                    .0
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take()
                    .unwrap();
                let result = result.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
                let result = result.or_else(|error| {
                    check(control)?;
                    Err(error)
                });
                for waiter in waiters {
                    let _ = waiter.send(result.clone());
                }
                check(control)?;
                return result;
            };
            let (send, receive) = mpsc::channel();
            waiters.push(send);
            drop(pending);
            loop {
                check(control)?;
                match receive.recv_timeout(Duration::from_millis(50)) {
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Err(STORAGE.into()),
                    // Cancellation belongs to the initiating job. A live waiter can take over.
                    Ok(Err(code)) if code == "E_CANCELLED" => break,
                    Ok(result) => {
                        check(control)?;
                        return result;
                    }
                }
            }
        }
    }
}

pub(super) fn bootstrap(root: &Path, control: &Control) -> Result<Arc<OptionalToolLease>, String> {
    let store = Store::configured(root).ok_or(ABSENT)?;
    store.manage(ExtractorAction::Update, control, true)?;
    store.cached()
}

#[cfg(debug_assertions)]
const LOCAL_DIR: &str = "extractor-development-v1";
#[cfg(debug_assertions)]
fn local_release(p: &Proof) -> Result<Release, String> {
    if p.manifest != "local-0.1.0" || !p.signature.is_empty() {
        return Err(INVALID.into());
    }
    let (size, digest) = if cfg!(all(windows, target_arch = "x86_64")) {
        (
            2103808,
            "2170A364E168BCA445232C684FE869E88856B1F20274F5C8486F0FAC4DB42785",
        )
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        (
            2032592,
            "B8BA4865A6CC7E5CC76C0AF5869A4076A625A0B10A48C0C47D962878C09B1AD0",
        )
    } else {
        return Err(ABSENT.into());
    };
    Ok(Release {
        version: "0.1.0".into(),
        order: [0, 1, 0],
        sequence: 1,
        size,
        digest: digest.into(),
    })
}
/// Explicit one-time provisioning for ordinary debug builds. No executable search,
/// user-specified digest, environment variable or production proof is involved.
#[cfg(debug_assertions)]
pub fn stage_local_extractor(
    root: &Path,
    binary: &Path,
    control: &Control,
) -> Result<ExtractorStatus, String> {
    if !binary.is_absolute() || release::PRODUCTION.is_some() {
        return Err(ABSENT.into());
    }
    let proof = Proof {
        manifest: "local-0.1.0".into(),
        signature: vec![],
    };
    let release = local_release(&proof)?;
    check(control)?;
    if fs::symlink_metadata(binary).map_err(|_| INVALID)?.len() != release.size {
        return Err(INVALID.into());
    }
    let _guard = check_file(binary, &release.digest).map_err(|_| INVALID)?;
    let store = Store {
        offline: None,
        dir: root.join(LOCAL_DIR),
        trust: Trust::Local,
    };
    let _writer = store.lock()?;
    store.install(
        store.load()?,
        proof,
        |release| {
            let mut bytes = Vec::new();
            open_identity_file(binary)
                .map_err(|_| INVALID)?
                .take(release.size + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| STORAGE)?;
            Ok(bytes)
        },
        control,
    )
}
