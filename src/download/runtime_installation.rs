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

pub(super) fn has_record(directory: &Path, digest: &str) -> bool { path(directory, digest).exists() }

pub(super) fn save(directory: &Path, manifest: &Manifest, digest: &str, verified: &VerifiedRuntime) -> Result<(), F> {
    let mut paths: Vec<_> = manifest.components.iter().flat_map(|c| &c.files).map(|f| directory.join(&f.name)).collect();
    paths.push(directory.join("complete.json"));
    #[cfg(target_os = "macos")]
    paths.extend(verified.identities.iter().map(|identity| identity.path.clone()));
    let _ = verified;
    paths.sort(); paths.dedup();
    let files = paths.iter().map(|file| Stamp::capture(directory, file)).collect::<Result<Vec<_>, _>>()
        .map_err(|error| F::io(C::Runtime, S::Cache, error))?;
    let bytes = serde_json::to_vec(&Record { digest: digest.into(), files })
        .map_err(|_| F::new(C::Runtime, S::Cache, super::super::preparation::ErrorCategory::Unknown))?;
    // This is an installation receipt, never a retry budget or an activation marker.
    fs::write(path(directory, digest), bytes).map_err(|error| F::io(C::Runtime, S::Cache, error))
}
pub(super) fn load(directory: &Path, manifest: &Manifest, digest: &str) -> Result<Option<VerifiedRuntime>, F> {
    let receipt = path(directory, digest);
    let bytes = match File::open(receipt).and_then(|file| {
        if file.metadata()?.len() > 2 * 1024 * 1024 { return Err(std::io::Error::other("installation record too large")); }
        let mut bytes = Vec::new(); file.take(2 * 1024 * 1024 + 1).read_to_end(&mut bytes)?; Ok(bytes)
    }) {
        Ok(bytes) if bytes.len() <= 2 * 1024 * 1024 => bytes,
        _ => return Ok(None),
    };
    let record: Record = match serde_json::from_slice(&bytes) { Ok(record) => record, Err(_) => return Ok(None) };
    if record.digest != digest || record.files.len() > 8192 { return Ok(None); }
    let required = manifest.components.iter().flat_map(|c| &c.files).map(|f| Path::new(&f.name));
    if !required.chain(std::iter::once(Path::new("complete.json"))).all(|name| record.files.iter().any(|s| s.path == name)) {
        return Ok(None);
    }
    let mut verified = VerifiedRuntime::default();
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
            if !fs::symlink_metadata(&file).is_ok_and(|m| super::super::is_plain_file(&m)) { continue; }
            verified.guards.push(open_identity_file(&file).map_err(|error| F::io(C::Runtime, S::Cache, error))?);
        }
    }
    Ok(Some(verified))
}
