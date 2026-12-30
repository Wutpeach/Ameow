use super::*;
use crate::download::preparation::{PreparationFailure as F, RuntimeComponent as C, PreparationStage as S};

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Stamp {
    path: PathBuf,
    length: u64,
    modified: u128,
    readonly: bool,
    directory: bool,
    #[cfg(target_os = "macos")]
    unix: (u64, u64, u32, u64, u32, u32, i64, i64),
}
impl Stamp {
    fn capture(directory: &Path, path: &Path) -> std::io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        Ok(Self {
            path: path.strip_prefix(directory).map_err(std::io::Error::other)?.into(),
            length: metadata.len(), modified: metadata.modified()?.duration_since(std::time::UNIX_EPOCH)
                .map_err(std::io::Error::other)?.as_nanos(),
            readonly: metadata.permissions().readonly(), directory: metadata.is_dir(),
            #[cfg(target_os = "macos")]
            unix: (metadata.dev(), metadata.ino(), metadata.mode(), metadata.nlink(), metadata.uid(), metadata.gid(), metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}
#[derive(Serialize, Deserialize)]
struct Record { digest: String, files: Vec<Stamp> }
fn path(directory: &Path, digest: &str) -> PathBuf { directory.join(format!("installed-{digest}.json")) }

#[cfg(windows)]
fn receipt_paths<'a>(names: impl IntoIterator<Item = &'a str>) -> BTreeMap<PathBuf, bool> {
    let mut paths = BTreeMap::from([(PathBuf::from("complete.json"), false)]);
    for name in names {
        let path = Path::new(name);
        for parent in path.ancestors().skip(1).filter(|p| !p.as_os_str().is_empty()) {
            paths.insert(parent.into(), true);
        }
        paths.insert(path.into(), false);
    }
    paths
}

#[cfg(windows)]
fn valid_paths(record: &Record, names: &[&str], exact: bool) -> bool {
    let mut expected = receipt_paths(names.iter().copied());
    let mut onedir = false;
    for stamp in &record.files {
        if stamp.path.to_str().is_none_or(|name| name.split(['/', '\\']).any(|part| part.is_empty() || part == "." || part == ".."))
            || expected.remove(&stamp.path) != Some(stamp.directory) { return false; }
        onedir |= stamp.path.starts_with("_internal");
    }
    if record.files.len() < 2 || expected.contains_key(Path::new("complete.json")) { return false; }
    if exact { return expected.is_empty(); }
    if onedir || !expected.contains_key(Path::new("yt-dlp.exe")) {
        return !expected.keys().any(|p| p.starts_with("_internal") || p == Path::new("yt-dlp.exe"));
    }
    true
}

#[cfg(windows)]
pub(crate) fn matches_receipt(bytes: &[u8], digest: &str, names: &[&str]) -> bool {
    let Ok(record) = serde_json::from_slice::<Record>(bytes) else { return false; };
    record.digest == digest && valid_paths(&record, names, false)
}

pub(super) fn has_record(directory: &Path, digest: &str) -> bool { path(directory, digest).exists() }

pub(super) fn save(directory: &Path, manifest: &Manifest, digest: &str, verified: &VerifiedRuntime) -> Result<(), F> {
    let mut paths: Vec<_> = manifest.components.iter().flat_map(|c| &c.files).map(|f| directory.join(&f.name)).collect();
    paths.push(directory.join("complete.json"));
    #[cfg(windows)]
    for component in manifest.components.iter().filter(|c| onedir::bundled(c)) {
        for file in &component.files {
            paths.extend(Path::new(&file.name).ancestors().skip(1)
                .filter(|p| !p.as_os_str().is_empty()).map(|p| directory.join(p)));
        }
    }
    #[cfg(target_os = "macos")]
    paths.extend(verified.identities.iter().map(|identity| identity.path.clone()));
    let _ = verified;
    paths.sort(); paths.dedup();
    let files = paths.iter().map(|file| Stamp::capture(directory, file)).collect::<Result<Vec<_>, _>>()
        .map_err(|error| F::io(C::Runtime, S::Cache, error))?;
    let bytes = serde_json::to_vec(&Record { digest: digest.into(), files })
        .map_err(|_| F::new(C::Runtime, S::Cache, super::super::preparation::ErrorCategory::Unknown))?;
    // This is an installation receipt, never a retry budget or an activation marker.
    #[cfg(windows)]
    if verified.tree.is_some() {
        let io = |error| F::io(C::Runtime, S::Cache, error);
        let receipt = path(directory, digest);
        match fs::symlink_metadata(&receipt) {
            Ok(meta) if !super::super::is_plain_file(&meta) || meta.len() > 2 * 1024 * 1024 => {
                return Err(F::new(C::Runtime, S::Cache, super::super::preparation::ErrorCategory::Hash));
            }
            Ok(_) => {
                let prior = open_identity_file(&receipt).map_err(io)?;
                let record: Record = serde_json::from_reader((&prior).take(2 * 1024 * 1024 + 1))
                    .map_err(|_| F::new(C::Runtime, S::Cache, super::super::preparation::ErrorCategory::Hash))?;
                let names = manifest.components.iter().flat_map(|c| &c.files).map(|f| f.name.as_str()).collect::<Vec<_>>();
                if !onedir::single_link(&prior) || record.digest != digest || !valid_paths(&record, &names, true) {
                    return Err(F::new(C::Runtime, S::Cache, super::super::preparation::ErrorCategory::Hash));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io(e)),
        }
        let mut pending = tempfile::NamedTempFile::new_in(directory).map_err(io)?;
        pending.write_all(&bytes).and_then(|_| pending.as_file().sync_all()).map_err(io)?;
        pending.persist(path(directory, digest)).map_err(|error| io(error.error))?;
        return Ok(());
    }
    fs::write(path(directory, digest), bytes).map_err(|error| F::io(C::Runtime, S::Cache, error))
}
pub(super) fn load(directory: &Path, manifest: &Manifest, digest: &str) -> Result<Option<VerifiedRuntime>, F> {
    let receipt = path(directory, digest);
    #[cfg(windows)]
    if !fs::symlink_metadata(&receipt).is_ok_and(|meta| super::super::is_plain_file(&meta)) { return Ok(None); }
    let bytes = match File::open(receipt).and_then(|file| {
        if file.metadata()?.len() > 2 * 1024 * 1024 { return Err(std::io::Error::other("installation record too large")); }
        let mut bytes = Vec::new(); file.take(2 * 1024 * 1024 + 1).read_to_end(&mut bytes)?; Ok(bytes)
    }) {
        Ok(bytes) if bytes.len() <= 2 * 1024 * 1024 => bytes,
        _ => return Ok(None),
    };
    let record: Record = match serde_json::from_slice(&bytes) { Ok(record) => record, Err(_) => return Ok(None) };
    if record.digest != digest || record.files.len() > 8192 { return Ok(None); }
    #[cfg(windows)]
    {
        let names = manifest.components.iter().flat_map(|c| &c.files).map(|f| f.name.as_str()).collect::<Vec<_>>();
        if !valid_paths(&record, &names, true) { return Ok(None); }
    }
    let required = manifest.components.iter().flat_map(|c| &c.files).map(|f| Path::new(&f.name));
    if !required.chain(std::iter::once(Path::new("complete.json"))).all(|name| record.files.iter().any(|s| s.path == name)) {
        return Ok(None);
    }
    let mut verified = VerifiedRuntime::default();
    #[cfg(windows)]
    onedir::hold(directory, manifest, &mut verified)?;
    for stamp in &record.files {
        if stamp.path.as_os_str().is_empty() || !stamp.path.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
            return Ok(None);
        }
        let file = directory.join(&stamp.path);
        if Stamp::capture(directory, &file).ok().as_ref() != Some(stamp) { return Ok(None); }
        #[cfg(target_os = "macos")]
        verified.identities.push(identity::PathIdentity::capture(&file).map_err(|_| F::new(C::Runtime, S::Cache, super::super::preparation::ErrorCategory::Hash))?);
        if !stamp.directory {
            // Python's fixed internal symlinks are checked by their metadata; opening their
            // targets is covered by the independently recorded regular files.
            if !fs::symlink_metadata(&file).is_ok_and(|m| super::super::is_plain_file(&m)) {
                #[cfg(windows)]
                return Ok(None);
                #[cfg(target_os = "macos")]
                continue;
            }
            #[cfg(windows)]
            if verified.tree.is_some() && stamp.path != Path::new("complete.json") {
                let Some(entry) = manifest.components.iter().flat_map(|c| &c.files)
                    .find(|entry| Path::new(&entry.name) == stamp.path) else { return Ok(None); };
                verified.file(&file, &entry.sha256, C::YtDlp, S::Cache)?;
                continue;
            }
            let guard = open_identity_file(&file).map_err(|error| F::io(C::Runtime, S::Cache, error))?;
            // As on first install, retain the marker and tool handles. macOS tracks the
            // entire Python tree by path identity, not one live descriptor per entry.
            #[cfg(target_os = "macos")]
            if stamp.path.starts_with("python") && !manifest.components.iter().flat_map(|c| &c.files)
                .any(|entry| Path::new(&entry.name) == stamp.path) {
                continue;
            }
            verified.guards.push(guard);
        }
    }
    Ok(Some(verified))
}
