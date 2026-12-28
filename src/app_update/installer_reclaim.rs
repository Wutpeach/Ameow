//! Opportunistic Windows cleanup. Never run on the Ready acknowledgement thread.
use super::*;
use crate::app_update::{Install, hash};
use crate::download::runtime;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(not(test))]
pub(in crate::app_update) fn after_ready(install: Install, version: String) {
    let _ = std::thread::Builder::new()
        .name("ameow-reclaim".into())
        .spawn(move || {
            if let Err(reason) = collect(&install, &version, |event| {
                super::super::launcher::audit(&install.root, &event, &version, None);
            }) {
                super::super::launcher::audit(
                    &install.root,
                    &format!("reclaim deferred: {reason}"),
                    &version,
                    None,
                );
            }
        });
}

type Inventory = BTreeMap<String, String>;

// Never delete a directory tree by name. Require a closed inventory, including directories.
fn inventory_matches(dir: &Path, files: &Inventory) -> Result<(), String> {
    let mut expected = BTreeSet::new();
    for name in files.keys() {
        let path = dir.join(name);
        for child in path.ancestors().take_while(|p| *p != dir) {
            expected.insert(child.to_owned());
        }
    }
    let mut pending = vec![dir.to_owned()];
    while let Some(path) = pending.pop() {
        store::plain(&path)?;
        for item in fs::read_dir(&path).map_err(|e| e.to_string())? {
            let child = item.map_err(|e| e.to_string())?.path();
            if !expected.remove(&child) {
                return Err("unexpected member".into());
            }
            store::plain(&child)?;
            if child.is_dir() {
                pending.push(child);
            }
        }
    }
    if !expected.is_empty() {
        return Err("incomplete inventory".into());
    }
    Ok(())
}

fn identity(file: &File) -> Result<(u32, u32, u32), String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    if info.nNumberOfLinks != 1 {
        return Err("shared member".into());
    }
    Ok((
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ))
}

// Hash with shared readers. ReOpenFile requests DELETE against the exact same object
// under the short gate, failing if any normal lease is active.
fn retire<G>(
    dir: &Path,
    files: &Inventory,
    marker: &str,
    gate: impl FnOnce() -> Result<G, String>,
) -> Result<(), String> {
    use std::os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    };
    use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, Storage::FileSystem::ReOpenFile};
    inventory_matches(dir, files)?;
    let mut directories = BTreeMap::new();
    let mut handles = Vec::new();
    for (name, sha) in files {
        let path = dir.join(name);
        let parent = path.parent().ok_or("missing parent")?;
        if !directories.contains_key(parent) {
            directories.insert(parent.to_owned(), guard_ancestors(&path)?);
        }
        let mut file = OpenOptions::new()
            .read(true)
            .share_mode(1 | 4)
            .custom_flags(0x00200000)
            .open(&path)
            .map_err(|e| e.to_string())?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if !crate::download::is_plain_file(&meta)
            || meta.permissions().readonly()
            || hash_reader(&mut file)?.1 != *sha
        {
            return Err("changed or read-only member".into());
        }
        handles.push((name, path, file));
    }
    let _lock = gate()?;
    inventory_matches(dir, files)?;
    handles.sort_by_key(|(name, _, _)| (name.as_str() == marker, !name.ends_with(".exe")));
    let mut pending = Vec::new();
    for (_, path, reader) in &handles {
        let handle = unsafe { ReOpenFile(reader.as_raw_handle(), 0x10000, 1, 0) };
        if handle == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let deletion = unsafe { File::from_raw_handle(handle) };
        let now = OpenOptions::new()
            .read(true)
            .share_mode(1 | 4)
            .custom_flags(0x00200000)
            .open(path)
            .map_err(|e| e.to_string())?;
        if identity(reader)? != identity(&now)? {
            return Err("member replaced".into());
        }
        pending.push((path, deletion));
    }
    for (index, (path, file)) in pending.iter().enumerate() {
        if let Err(error) = dispose(path, file, true) {
            for (path, file) in &pending[..index] {
                dispose(path, file, false)?;
            }
            return Err(error);
        }
    }
    drop(pending);
    drop(handles);
    drop(directories);
    let parents: BTreeSet<_> = files
        .keys()
        .flat_map(|name| {
            let p = dir.join(name);
            p.ancestors()
                .skip(1)
                .take_while(|p| p.starts_with(dir))
                .map(Path::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    for parent in parents.iter().rev() {
        store::plain(parent)?;
        fs::remove_dir(parent).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn eligible(state: &State, running: &str, candidate: &str) -> bool {
    state.current.as_ref().is_some_and(|c| c.version == running)
        && ![
            &state.current,
            &state.previous,
            &state.pending,
            &state.trial,
        ]
        .into_iter()
        .flatten()
        .any(|r| r.version.eq_ignore_ascii_case(candidate))
}
fn slot(install: &Install, running: &str, version: &str) -> Result<(), String> {
    let dir = install.release_dir(version)?;
    let bytes = local_bytes(&dir.join("bundle.json"))?;
    let (signed, bundle) = install.trust().verify_bundle(&bytes, None)?;
    let id = hash(signed.payload.as_bytes());
    let state = install.state()?;
    let current = state.current.as_ref().ok_or("no current")?;
    if bundle.version != version
        || !eligible(&state, running, version)
        || !(bundle.sequence < current.sequence || state.failed.contains(&id))
    {
        return Err("not superseded".into());
    }
    let mut files: Inventory = bundle
        .files
        .into_iter()
        .map(|f| (f.path, f.sha256))
        .collect();
    files.insert("bundle.json".into(), hash(&bytes));
    let manifest = dir.join("manifest.json");
    if manifest.try_exists().map_err(|e| e.to_string())? {
        let bytes = local_bytes(&manifest)?;
        let (_, m) = install.trust().verify(&bytes, None)?;
        if m.version != version
            || m.sequence != bundle.sequence
            || m.bundle_sha256.as_ref() != Some(&id)
        {
            return Err("different manifest".into());
        }
        files.insert("manifest.json".into(), hash(&bytes));
    }
    retire(&dir, &files, "bundle.json", || {
        let lock = install.lock()?;
        if !eligible(&install.load()?, running, version)
            || install
                .root
                .join(UNINSTALL)
                .try_exists()
                .map_err(|e| e.to_string())?
        {
            return Err("state changed".into());
        }
        Ok(lock)
    })
}

pub(in crate::app_update) fn collect(
    install: &Install,
    running: &str,
    mut log: impl FnMut(String),
) -> Result<(), String> {
    let state = install.state()?;
    let current = state
        .current
        .as_ref()
        .filter(|r| r.version == running)
        .ok_or("no accepted version")?;
    install.windows_bundle(current)?;
    if install
        .root
        .join(UNINSTALL)
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        return Err("uninstall pending".into());
    }
    let versions = install.root.join("versions");
    store::plain(&versions)?;
    for item in fs::read_dir(versions).map_err(|e| e.to_string())? {
        let name = item.map_err(|e| e.to_string())?.file_name();
        let Some(version) = name.to_str() else {
            continue;
        };
        if Version::parse(version).is_err() || !eligible(&state, running, version) {
            continue;
        }
        match slot(install, running, version) {
            Ok(()) => log(format!("reclaimed version {version}")),
            Err(reason) => log(format!("retained version {version}: {reason}")),
        }
    }
    let data = data_root(&install.root)?;
    if data.is_dir() {
        caches(&install.root, &data, log)?;
    }
    Ok(())
}

struct Cache {
    dir: PathBuf,
    // Include versions and component membership, not just executable names.
    tools: BTreeSet<(String, String, String, String)>,
    files: Inventory,
}

#[cfg(test)]
pub(super) fn test_directory_retirement(directory: &Path) {
    use std::os::windows::fs::OpenOptionsExt;
    let catalog = runtime::manifest().unwrap();
    let cache = Cache::inspect(directory.into(), &catalog).unwrap();
    let unknown = directory.join("_internal/personal.txt");
    fs::write(&unknown, b"keep").unwrap();
    assert!(Cache::inspect(directory.into(), &catalog).is_err());
    assert!(retire(directory, &cache.files, "complete.json", || Ok(())).is_err());
    assert_eq!(fs::read(&unknown).unwrap(), b"keep");
    fs::remove_file(unknown).unwrap();
    let lock = OpenOptions::new().read(true).share_mode(1)
        .open(directory.join("_internal/python314.dll")).unwrap();
    assert!(retire(directory, &cache.files, "complete.json", || Ok(())).is_err());
    assert!(directory.join("complete.json").is_file());
    drop(lock);
    retire(directory, &cache.files, "complete.json", || Ok(())).unwrap();
}
impl Cache {
    fn inspect(dir: PathBuf, catalog: &runtime::Manifest) -> Result<Self, String> {
        let bytes = local_bytes(&dir.join("complete.json"))?;
        if bytes.len() > 1024 * 1024 {
            return Err("oversized marker".into());
        }
        let id = runtime::hash(bytes.as_slice())?;
        let manifest: runtime::Manifest =
            serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if !dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(&format!("runtime-{id}")))
            || manifest.platform != catalog.platform
            || manifest.schema != catalog.schema
            || manifest.components.is_empty()
        {
            return Err("unknown runtime".into());
        }
        let mut files = Inventory::new();
        let mut tools = BTreeSet::new();
        for c in &manifest.components {
            if !known_runtime_component(c, catalog) {
                return Err("unknown component inventory".into());
            }
            for f in &c.files {
                tools.insert((
                    c.name.clone(),
                    c.version.clone(),
                    f.name.clone(),
                    f.sha256.clone(),
                ));
                files.insert(f.name.clone(), f.sha256.to_ascii_lowercase());
            }
            let artifact = format!("{}.artifact", c.name);
            if dir
                .join(&artifact)
                .try_exists()
                .map_err(|e| e.to_string())?
            {
                files.insert(artifact, c.sha256.to_ascii_lowercase());
            }
        }
        let names: Vec<_> = tools.iter().map(|t| t.2.as_str()).collect();
        for item in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let path = item.map_err(|e| e.to_string())?.path();
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or("unknown file")?;
            let Some(key) = name
                .strip_prefix("installed-")
                .and_then(|n| n.strip_suffix(".json"))
            else {
                continue;
            };
            let record = local_bytes(&path)?;
            if key.len() != 64
                || !key.bytes().all(|b| b.is_ascii_hexdigit())
                || !runtime::matches_receipt(&record, key, &names)
            {
                return Err("unrecognized receipt".into());
            }
            files.insert(name.into(), hash(&record));
        }
        files.insert("complete.json".into(), id.to_ascii_lowercase());
        inventory_matches(&dir, &files)?;
        if !runtime::recorded_cache(&dir, &manifest, &id) {
            return Err("stale receipt".into());
        }
        Ok(Self { dir, tools, files })
    }
    fn covers(&self, other: &Self) -> bool {
        self.tools.is_superset(&other.tools)
            && other.files.iter().all(|(name, sha)| {
                !name.ends_with(".artifact") || self.files.get(name) == Some(sha)
            })
    }
    fn guard(&self) -> Result<Vec<File>, String> {
        let mut guards = guard_ancestors(&self.dir.join("complete.json"))?;
        for (name, sha) in &self.files {
            let path = self.dir.join(name);
            store::plain(&path)?;
            let mut file = runtime::open_identity_file(&path).map_err(|e| e.to_string())?;
            if hash_reader(&mut file)?.1 != *sha {
                return Err("changed replacement".into());
            }
            guards.push(file);
        }
        Ok(guards)
    }
}

// A verified superset can service every request for a redundant subset, including
// older selections. Never infer retirement of a unique version from age or ordering.
fn caches(root: &Path, data: &Path, mut log: impl FnMut(String)) -> Result<(), String> {
    store::plain(data)?;
    registry::ensure_exclusive_data(root, data)?;
    let discovery = runtime::discover_candidates(
        data,
        &crate::download::process_supervisor::Control::default(),
    )
    .map_err(|_| "incomplete runtime inventory")?;
    if discovery.exhausted() {
        return Err("incomplete runtime inventory".into());
    }
    if discovery.paths.len() < 2 {
        return Ok(());
    }
    let catalog = runtime::manifest()?;
    let mut candidates: Vec<_> = discovery
        .paths
        .into_iter()
        .filter_map(|dir| Cache::inspect(dir, &catalog).ok())
        .collect();
    candidates.sort_by_key(|c| {
        (
            std::cmp::Reverse(c.tools.len()),
            std::cmp::Reverse(c.files.len()),
            c.dir.clone(),
        )
    });
    let mut kept: Vec<Cache> = Vec::new();
    for candidate in candidates {
        let Some(replacement) = kept.iter().find(|k| k.covers(&candidate)) else {
            kept.push(candidate);
            continue;
        };
        let _replacement = replacement.guard()?;
        let result = retire(&candidate.dir, &candidate.files, "complete.json", || {
            let gate = runtime::PREPARATION_GATE
                .try_lock()
                .map_err(|_| "preparation busy")?;
            let lock = store::exclusive(&data.join("prepare.lock"))?;
            if root
                .join(UNINSTALL)
                .try_exists()
                .map_err(|e| e.to_string())?
            {
                return Err("uninstall pending".into());
            }
            registry::ensure_exclusive_data(root, data)?;
            Ok((lock, gate))
        });
        match result {
            Ok(()) => log("reclaimed redundant runtime".into()),
            Err(_) => log("retained busy or changed runtime".into()),
        }
    }
    Ok(())
}
