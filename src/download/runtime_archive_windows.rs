//! Windows yt-dlp is one signed archive. Its launcher and private tree are inseparable.
use super::*;
use crate::download::preparation::{ErrorCategory as E, PreparationFailure as F, PreparationStage as S, RuntimeComponent as C};
use std::{collections::BTreeSet, os::windows::{ffi::OsStrExt, io::AsRawHandle}};
use windows_sys::Win32::{Foundation::{INVALID_HANDLE_VALUE, WAIT_TIMEOUT}, Storage::FileSystem::*, System::Threading::WaitForSingleObject};

pub(super) const ENTRY: &str = "yt-dlp.exe";
pub(crate) const ASSET: &str = "yt-dlp_win.zip";
const LIMIT: u64 = 512 * 1024 * 1024;

pub(super) fn bundled(component: &Component) -> bool {
    component.name == "yt-dlp" && component.url.ends_with("/yt-dlp_win.zip")
}

fn malformed() -> F { F::new(C::YtDlp, S::Extract, E::Extract) }
fn invalid() -> F { F::new(C::YtDlp, S::Verify, E::Hash) }
fn io(error: std::io::Error) -> F { F::io(C::YtDlp, S::Extract, error) }

fn safe_name(name: &str) -> bool {
    if name == ENTRY { return true; }
    name.starts_with("_internal/") && name.len() <= 512 && name.split('/').all(|part| {
        let stem = part.split('.').next().unwrap_or_default().to_ascii_uppercase();
        !part.is_empty() && part.len() <= 255 && !part.ends_with('.')
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
            && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !(stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit())
    })
}

fn digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase())
}

/// Structural validation only. Callers still authenticate the archive or check each declared file.
/// The returned relative paths contain only parents of regular members, never the runtime root.
pub(crate) fn validate_inventory(component: &Component) -> Result<BTreeSet<String>, F> {
    let version = component.version.as_str();
    if !bundled(component)
        || crate::download::upstream::normalize_stable_version(version).as_deref() != Some(version)
        || component.url != format!("https://github.com/yt-dlp/yt-dlp/releases/download/{version}/{ASSET}")
        || !(1..=128 * 1024 * 1024).contains(&component.bytes)
        || !digest(&component.sha256)
        || component.files.first().is_none_or(|entry| entry.version_contains != version || entry.sha256 == component.sha256) {
        return Err(malformed());
    }
    inventory(&component.files)
}

fn inventory(files: &[RuntimeFile]) -> Result<BTreeSet<String>, F> {
    if files.first().is_none_or(|entry| entry.name != ENTRY || entry.probe != "--version")
        || files.len() > 4096 || !files.iter().any(|file| file.name == "_internal/THIRD_PARTY_LICENSES.txt")
        || !files.iter().any(|file| file.name.strip_prefix("_internal/python")
            .and_then(|s| s.strip_suffix(".dll"))
            .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())))
        || !files[1..].windows(2).all(|pair| pair[0].name < pair[1].name) {
        return Err(malformed());
    }
    let mut names = BTreeSet::new();
    let mut dirs = BTreeSet::new();
    for file in files {
        if !digest(&file.sha256) || !safe_name(&file.name) || file.archive_path.as_deref() != Some(file.name.as_str())
            || !names.insert(file.name.to_ascii_lowercase())
            || (file.name != ENTRY && (!file.probe.is_empty() || !file.version_contains.is_empty())) {
            return Err(malformed());
        }
        for (index, _) in file.name.match_indices('/') { dirs.insert(file.name[..index].to_owned()); }
    }
    if dirs.iter().any(|dir| !names.insert(dir.to_ascii_lowercase())) { return Err(malformed()); }
    Ok(dirs)
}

// zip 2 indexes by filename, so also check the raw directory count and DOS attributes.
fn check_directory(archive: &mut File, zip: &mut zip::ZipArchive<File>) -> Result<(), F> {
    let mut end = [0u8; 22];
    archive.seek(SeekFrom::End(-22)).map_err(io)?;
    archive.read_exact(&mut end).map_err(io)?;
    let count = u16::from_le_bytes([end[10], end[11]]) as usize;
    if end[..8] != *b"PK\x05\x06\0\0\0\0" || end[8..10] != end[10..12] || end[20..] != [0, 0]
        || count == 0 || count > 4096 || count != zip.len() { return Err(malformed()); }
    let mut offset = zip.central_directory_start();
    if zip.offset() != 0 { return Err(malformed()); }
    for index in 0..count {
        let item = zip.by_index_raw(index).map_err(|_| malformed())?;
        if item.central_header_start() != offset { return Err(malformed()); }
        archive.seek(SeekFrom::Start(offset)).map_err(io)?;
        let mut header = [0u8; 46];
        archive.read_exact(&mut header).map_err(io)?;
        let field = |i: usize| u16::from_le_bytes([header[i], header[i + 1]]);
        if header[..4] != *b"PK\x01\x02" || field(38) & 0x400 != 0 || field(8) & 1 != 0
            || item.is_symlink() || item.name_raw() != item.name().map_err(|_| malformed())?.as_bytes()
            || item.unix_mode().is_some_and(|m| !matches!(m & 0o170000, 0 | 0o100000 | 0o040000))
            || (field(38) & 0x10 != 0 && !item.is_dir()) { return Err(malformed()); }
        if item.name_raw().len() > 513 { return Err(malformed()); }
        archive.seek(SeekFrom::Start(item.header_start())).map_err(io)?;
        let mut local = [0u8; 30];
        archive.read_exact(&mut local).map_err(io)?;
        if local[..4] != *b"PK\x03\x04" || local[6..10] != header[8..12]
            || usize::from(u16::from_le_bytes([local[26], local[27]])) != item.name_raw().len() {
            return Err(malformed());
        }
        let mut name = vec![0; item.name_raw().len()];
        archive.read_exact(&mut name).map_err(io)?;
        if name != item.name_raw() { return Err(malformed()); }
        offset += 46 + u64::from(field(28)) + u64::from(field(30)) + u64::from(field(32));
    }
    if offset + 22 != archive.metadata().map_err(io)?.len() { return Err(malformed()); }
    Ok(())
}

struct Inventory {
    zip: zip::ZipArchive<File>,
    names: Vec<String>,
    explicit: BTreeSet<String>,
}

fn inspect(path: &Path, control: &Control) -> Result<Inventory, F> {
    let mut zip = zip::ZipArchive::new(open_identity_file(path).map_err(io)?).map_err(|_| malformed())?;
    check_directory(&mut open_identity_file(path).map_err(io)?, &mut zip)?;
    let mut names = Vec::new();
    let mut explicit = BTreeSet::new();
    let mut total = 0u64;
    for index in 0..zip.len() {
        if control.is_cancelled() { return Err(F::new(C::YtDlp, S::Extract, E::Cancelled)); }
        let item = zip.by_index_raw(index).map_err(|_| malformed())?;
        let name = item.name().map_err(|_| malformed())?.into_owned();
        if let Some(mode) = item.unix_mode() {
            let kind = mode & 0o170000;
            if (kind == 0o040000 && !item.is_dir()) || (kind == 0o100000 && item.is_dir()) { return Err(malformed()); }
        }
        if item.is_dir() {
            let dir = name.strip_suffix('/').ok_or_else(malformed)?;
            if item.size() != 0 || !explicit.insert(dir.to_owned()) { return Err(malformed()); }
            continue;
        }
        if !safe_name(&name) || item.size() > LIMIT - total { return Err(malformed()); }
        total += item.size();
        names.push(name);
    }
    names.sort_by(|a,b| (a != ENTRY, a).cmp(&(b != ENTRY, b)));
    Ok(Inventory { zip, names, explicit })
}

pub(crate) fn members(path: &Path, version: &str, control: &Control) -> Result<Vec<RuntimeFile>, F> {
    let Inventory { mut zip, names, explicit } = inspect(path, control)?;
    let mut files = Vec::new();
    for name in names {
        if control.is_cancelled() { return Err(F::new(C::YtDlp, S::Extract, E::Cancelled)); }
        let mut item = zip.by_name(&name).map_err(|_| malformed())?;
        let size = item.size();
        let mut limited = (&mut item).take(size + 1);
        let sha256 = hash(&mut limited).map_err(|_| malformed())?;
        if limited.limit() != 1 { return Err(malformed()); }
        files.push(RuntimeFile {
            bytes: None,
            archive_path: Some(name.clone()), sha256,
            probe: if name == ENTRY { "--version".into() } else { String::new() },
            version_contains: if name == ENTRY { version.into() } else { String::new() }, name,
        });
    }
    if !explicit.is_subset(&inventory(&files)?) { return Err(malformed()); }
    Ok(files)
}

pub(super) fn extract(path: &Path, stage: &Path, component: &Component, control: &Control) -> Result<(), F> {
    let dirs = validate_inventory(component)?;
    // The archive is already authenticated. Check structure before creating files,
    // then hash the actual output under the tree lease before any probe or publish.
    let Inventory { mut zip, names, explicit } = inspect(path, control)?;
    if !explicit.is_subset(&dirs) || names.iter().ne(component.files.iter().map(|f| &f.name)) {
        return Err(invalid());
    }
    let mut guards = vec![directory_guard(stage)?];
    for dir in dirs {
        let path = stage.join(dir);
        fs::create_dir(&path).map_err(io)?;
        guards.push(directory_guard(&path)?);
    }
    for name in names {
        if control.is_cancelled() { return Err(F::new(C::YtDlp, S::Extract, E::Cancelled)); }
        let item = zip.by_name(&name).map_err(|_| malformed())?;
        let size = item.size();
        let mut item = item.take(size + 1);
        let mut output = OpenOptions::new().write(true).create_new(true).open(stage.join(name)).map_err(io)?;
        copy_cancelled(&mut item, &mut output, control, C::YtDlp)?;
        if item.limit() != 1 { return Err(malformed()); }
        // Regenerable files close here. Publication syncs the completion marker
        // last and reopening rehashes every member, even with an intact receipt.
    }
    Ok(())
}

fn directory_guard(path: &Path) -> Result<File, F> {
    let handle = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(path).map_err(io)?;
    let metadata = handle.metadata().map_err(io)?;
    if !metadata.is_dir() || is_link(&metadata) { return Err(invalid()); }
    Ok(handle)
}

pub(super) fn single_link(file: &File) -> bool {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) != 0 && info.nNumberOfLinks == 1 }
}

pub(super) struct Watch(isize);
impl Watch {
    fn start(path: &Path) -> Result<Self, F> {
        let wide: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let handle = unsafe { FindFirstChangeNotificationW(wide.as_ptr(), 1,
            FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_ATTRIBUTES) };
        if handle == INVALID_HANDLE_VALUE { return Err(io(std::io::Error::last_os_error())); }
        Ok(Self(handle as isize))
    }
    pub(super) fn unchanged(&self) -> bool {
        unsafe { WaitForSingleObject(self.0 as _, 0) == WAIT_TIMEOUT }
    }
}
impl Drop for Watch {
    fn drop(&mut self) { unsafe { FindCloseChangeNotification(self.0 as _); } }
}

fn metadata_name(name: &str) -> bool {
    matches!(name, "complete.json" | "yt-dlp.artifact" | "deno.artifact" | "ffmpeg.artifact" | "aria2.artifact"
        )
        || name.strip_prefix("installed-").and_then(|s| s.strip_suffix(".json"))
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(super) struct Tree {
    root: PathBuf,
    dirs: BTreeSet<String>,
    files: BTreeSet<String>,
    watch: Mutex<Watch>,
}
impl Tree {
    fn scan(&self) -> Result<(), F> {
        let mut missing = self.files.clone();
        let mut dirs = self.dirs.clone();
        let mut count = 0;
        for dir in std::iter::once("").chain(self.dirs.iter().map(String::as_str)) {
            for entry in fs::read_dir(self.root.join(dir)).map_err(io)? {
                count += 1;
                if count > 8192 { return Err(invalid()); }
                let entry = entry.map_err(io)?;
                let leaf = entry.file_name().into_string().map_err(|_| invalid())?;
                let relative = if dir.is_empty() { leaf } else { format!("{dir}/{leaf}") };
                let metadata = fs::symlink_metadata(entry.path()).map_err(io)?;
                if is_link(&metadata) { return Err(invalid()); }
                if metadata.is_dir() {
                    if !dirs.remove(&relative) { return Err(invalid()); }
                } else if !metadata.is_file() || (!missing.remove(&relative) && !metadata_name(&relative)) {
                    return Err(invalid());
                }
            }
        }
        if !missing.is_empty() || !dirs.is_empty() { return Err(invalid()); }
        Ok(())
    }
    pub(super) fn validate(&self) -> Result<(), String> {
        let mut watch = self.watch.lock().map_err(|_| "Runtime directory watch unavailable")?;
        if !watch.unchanged() {
            let next = Watch::start(&self.root).map_err(|_| "Runtime directory watch unavailable")?;
            self.scan().map_err(|_| "Runtime directory identity changed")?;
            if !next.unchanged() { return Err("Runtime directory changed during validation".into()); }
            *watch = next;
        }
        Ok(())
    }
}

pub(super) fn hold(directory: &Path, manifest: &Manifest, verified: &mut VerifiedRuntime) -> Result<(), F> {
    let Some(component) = manifest.components.iter().find(|component| component.name == "yt-dlp") else { return Ok(()); };
    let dirs = if bundled(component) { validate_inventory(component)? } else {
        if component.files.len() != 1 || component.files[0].name != ENTRY || component.files[0].archive_path.is_some() {
            return Err(invalid());
        }
        BTreeSet::new()
    };
    verified.guards.push(directory_guard(directory)?);
    let watch = Watch::start(directory)?;
    for dir in &dirs { verified.guards.push(directory_guard(&directory.join(dir))?); }
    let mut files = manifest.components.iter().flat_map(|c| &c.files).map(|file| file.name.clone()).collect::<BTreeSet<_>>();
    // An installed full catalog may also satisfy a subset. Hold only genuine companion tools.
    let compiled = super::manifest().map_err(|_| invalid())?;
    for entry in compiled.components.iter().filter(|c| c.name != "yt-dlp").flat_map(|c| &c.files) {
        let path = directory.join(&entry.name);
        if !files.contains(&entry.name) && path.try_exists().map_err(io)? {
            let guard = check_file(&path, &entry.sha256).map_err(|_| invalid())?;
            if !single_link(&guard) { return Err(invalid()); }
            verified.guards.push(guard);
            files.insert(entry.name.clone());
        }
    }
    let tree = Tree { root: directory.into(), dirs, watch: Mutex::new(watch), files };
    tree.scan()?;
    tree.validate().map_err(|_| invalid())?;
    verified.tree = Some(tree);
    Ok(())
}

// These are the last two official signed standalone pins shipped or recommended before migration.
// They are cache-only and never used to construct a download URL for acquisition.
pub(crate) fn previous_pin(version: &str) -> Option<&'static str> {
    match version {
        "2026.11.23" => Some("622ED48023CAC1DAA52A3BF3A6AC38F03514DE214B5F0FA069389FD0F6D17E5C"),
        "2026.12.12" => Some("4ECF269CF8D492DF9A1E5C8B52658A2B531BB18CB7739045229707FA3D8C76B6"),
        _ => None,
    }
}

pub(crate) fn legacy_cached(root: &Path, catalog: &Manifest, version: &str, expected: &str,
    requirements: &TrustedRuntimeRequirements, control: &Control,
    observer: Arc<dyn Fn(ProcessObservation) + Send + Sync>) -> Option<Arc<RuntimeLease>> {
    if control.is_cancelled() || !requirements.contains(ENTRY) { return None; }
    let discovery = discover_candidates(root, control).ok()?;
    for directory in discovery.paths {
        if control.is_cancelled() { break; }
        if typed_safe_existing_dir(&directory).is_err() { continue; }
        let Ok(guard) = check_file(&directory.join(ENTRY), expected) else { continue; };
        let mut catalog = catalog.clone();
        let component = catalog.components.iter_mut().find(|c| c.name == "yt-dlp")?;
        component.version = version.into();
        component.url = format!("https://github.com/yt-dlp/yt-dlp/releases/download/{version}/{ENTRY}");
        component.sha256 = expected.into();
        component.bytes = guard.metadata().ok()?.len();
        component.files = vec![RuntimeFile { bytes: None, archive_path: None, name: ENTRY.into(), sha256: expected.into(),
            probe: "--version".into(), version_contains: version.into() }];
        let manager = RuntimeManager::candidates(root.into(), catalog, Vec::new(), false);
        return manager.prepare_cached_observed(requirements, control, observer, |_| {}).ok().flatten();
    }
    None
}
