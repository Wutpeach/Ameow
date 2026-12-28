use super::{
    preparation::{ErrorCategory as E, PreparationFailure as F, PreparationStage as S, RuntimeComponent as C},
    process_supervisor::Control,
    runtime,
};
use sha2::{Digest, Sha256};
use runtime::identity::PathIdentity;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::{ffi::OsStrExt, fs::{PermissionsExt, symlink}},
    path::{Component, Path, PathBuf},
};

const PYTHON_TREE_SHA: &str = "5C3C0CB425AEA3DD47400794F32DF6DF52C4B0272218DCAFBCD479CF4D7A9B14";
const MAX_ENTRIES: usize = 4096;
const MAX_UNPACKED: u64 = 512 * 1024 * 1024;

pub(super) fn extract_tar_file(archive: &Path, member: &str, destination: &Path) -> Result<(), String> {
    let file = File::open(archive).map_err(|error| error.to_string())?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    let mut found = false;
    for item in archive.entries().map_err(|error| error.to_string())? {
        let mut item = item.map_err(|error| error.to_string())?;
        if item.path().map_err(|error| error.to_string())?.as_ref() != Path::new(member) { continue; }
        if found || !item.header().entry_type().is_file() || item.size() > MAX_UNPACKED {
            return Err("Invalid or duplicate archive member".into());
        }
        let mut output = OpenOptions::new().write(true).create_new(true).open(destination)
            .map_err(|error| error.to_string())?;
        std::io::copy(&mut item, &mut output).map_err(|error| error.to_string())?;
        output.sync_all().map_err(|error| error.to_string())?;
        found = true;
    }
    if found { Ok(()) } else { Err("Archive member missing".into()) }
}

pub(super) fn extract_python(archive: &Path, directory: &Path, control: &Control) -> Result<(), F> {
    let fail = |stage, category| F::new(C::Runtime, stage, category);
    let file = File::open(archive).map_err(|error| F::io(C::Runtime, S::Extract, error))?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    let mut count = 0usize;
    let mut total = 0u64;
    for entry in archive.entries().map_err(|_| fail(S::Extract, E::Extract))? {
        if control.is_cancelled() { return Err(fail(S::Extract, E::Cancelled)); }
        let mut entry = entry.map_err(|_| fail(S::Extract, E::Extract))?;
        count += 1;
        total = total.checked_add(entry.size()).ok_or_else(|| fail(S::Extract, E::Size))?;
        if count > MAX_ENTRIES || total > MAX_UNPACKED { return Err(fail(S::Extract, E::Size)); }
        let path = entry.path().map_err(|_| fail(S::Extract, E::Extract))?;
        if !matches!(path.components().next(), Some(Component::Normal(name)) if name == "python")
            || !path.components().all(|part| matches!(part, Component::Normal(_))) {
            return Err(fail(S::Extract, E::Extract));
        }
        let kind = entry.header().entry_type();
        if kind.is_symlink() {
            let link = entry.link_name().map_err(|_| fail(S::Extract, E::Extract))?
                .ok_or_else(|| fail(S::Extract, E::Extract))?;
            if !link.components().all(|part| matches!(part, Component::Normal(_))) {
                return Err(fail(S::Extract, E::Extract));
            }
        } else if !kind.is_file() && !kind.is_dir() {
            return Err(fail(S::Extract, E::Extract));
        }
        if !entry.unpack_in(directory).map_err(|_| fail(S::Extract, E::Extract))? {
            return Err(fail(S::Extract, E::Extract));
        }
    }
    make_readonly(&directory.join("python"))
        .map_err(|error| F::io(C::Runtime, S::Extract, error))?;
    verify_python(directory).map_err(|_| fail(S::Verify, E::Hash))
}

fn make_readonly(path: &Path) -> std::io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() { return Ok(()); }
    if metadata.is_dir() {
        for entry in fs::read_dir(path)? { make_readonly(&entry?.path())?; }
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
    } else if metadata.is_file() {
        let mode = if metadata.permissions().mode() & 0o111 != 0 { 0o555 } else { 0o444 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    } else {
        Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "unsupported Python bundle entry"))
    }
}

pub(super) fn verify_python(directory: &Path) -> Result<(), String> {
    verified_python(directory).map(|_| ())
}

pub(super) fn verified_python(directory: &Path) -> Result<Vec<PathIdentity>, String> {
    let (fingerprint, identities) = fingerprint_verified(&directory.join("python"))?;
    if fingerprint != PYTHON_TREE_SHA {
        return Err("Managed Python tree hash mismatch".into());
    }
    Ok(identities)
}

#[cfg(test)]
fn fingerprint(root: &Path) -> Result<String, String> {
    fingerprint_verified(root).map(|(digest, _)| digest)
}

fn fingerprint_verified(root: &Path) -> Result<(String, Vec<PathIdentity>), String> {
    let root_identity = PathIdentity::capture(root)?;
    let metadata = fs::symlink_metadata(root).map_err(|error| error.to_string())?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() { return Err("Invalid Python root".into()); }
    let mut paths = Vec::new();
    let mut total = 0u64;
    collect(root, root, &mut paths, &mut total)?;
    paths.sort_by(|left, right| left.0.cmp(&right.0));
    let mut digest = Sha256::new();
    let mut identities = vec![root_identity];
    for (relative, path, identity) in paths {
        let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        let (kind, value) = if metadata.file_type().is_symlink() {
            (b'L', fs::read_link(&path).map_err(|error| error.to_string())?.as_os_str().as_bytes().to_vec())
        } else if metadata.is_dir() {
            (b'D', Vec::new())
        } else if metadata.is_file() {
            let mut file = runtime::open_identity_file(&path).map_err(|error| error.to_string())?;
            let mut contents = Sha256::new();
            let mut buffer = [0u8; 65536];
            loop {
                let count = file.read(&mut buffer).map_err(|error| error.to_string())?;
                if count == 0 { break; }
                contents.update(&buffer[..count]);
            }
            identity.validate_handle(&file)?;
            (b'F', contents.finalize().to_vec())
        } else { return Err("Unsupported Python tree entry".into()); };
        digest.update([kind]);
        digest.update((relative.len() as u32).to_be_bytes());
        digest.update(&relative);
        digest.update((value.len() as u32).to_be_bytes());
        digest.update(&value);
        identities.push(identity);
    }
    for identity in &identities { identity.validate()?; }
    Ok((format!("{:X}", digest.finalize()), identities))
}

fn collect(root: &Path, directory: &Path, paths: &mut Vec<(Vec<u8>, PathBuf, PathIdentity)>, total: &mut u64) -> Result<(), String> {
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let path = entry.map_err(|error| error.to_string())?.path();
        let relative = path.strip_prefix(root).map_err(|error| error.to_string())?.as_os_str().as_bytes().to_vec();
        paths.push((relative, path.clone(), PathIdentity::capture(&path)?));
        if paths.len() > MAX_ENTRIES { return Err("Python tree entry limit exceeded".into()); }
        let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        if metadata.is_file() {
            *total = total.checked_add(metadata.len()).ok_or("Python tree size overflow")?;
            if *total > MAX_UNPACKED { return Err("Python tree size limit exceeded".into()); }
        }
        if metadata.is_dir() && !metadata.file_type().is_symlink() { collect(root, &path, paths, total)?; }
    }
    Ok(())
}

pub(super) fn copy_python(source: &Path, target: &Path) -> Result<(), String> {
    verify_python(source)?;
    copy_tree(&source.join("python"), &target.join("python"))?;
    verify_python(target)
}

fn copy_tree(source: &Path, target: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(source).map_err(|error| error.to_string())?;
    if metadata.file_type().is_symlink() {
        symlink(fs::read_link(source).map_err(|error| error.to_string())?, target).map_err(|error| error.to_string())
    } else if metadata.is_dir() {
        fs::create_dir(target).map_err(|error| error.to_string())?;
        for entry in fs::read_dir(source).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            copy_tree(&entry.path(), &target.join(entry.file_name()))?;
        }
        fs::set_permissions(target, metadata.permissions()).map_err(|error| error.to_string())
    } else if metadata.is_file() {
        fs::copy(source, target).map(|_| ()).map_err(|error| error.to_string())
    } else { Err("Unsupported Python bundle entry".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires pinned current and 20261110 Python archives in an isolated fixture directory"]
    fn managed_python_archive_and_previous_cache() {
        let inputs = PathBuf::from(std::env::var_os("AMEOW_TEST_PYTHON_ARCHIVES").unwrap());
        let component = runtime::manifest().unwrap().components.into_iter().find(|c| c.name == "python").unwrap();
        let archive = inputs.join("current.tar.gz");
        let previous = inputs.join("previous.tar.gz");
        let hash = |path: &Path| runtime::hash(File::open(path).unwrap()).unwrap().to_ascii_uppercase();
        assert_eq!(hash(&archive), component.sha256);
        assert_eq!(hash(&previous), "1AFD3983237C2A10277345F235BE730E9CB49A123E0574ED252DBF3A841A24E4");
        let old = tempfile::tempdir().unwrap();
        let fresh = tempfile::tempdir().unwrap();
        let reuse = tempfile::tempdir().unwrap();
        assert!(extract_python(&previous, old.path(), &Control::default()).is_err());
        let old_tree = old.path().join("python");
        let before = fingerprint(&old_tree).unwrap();
        assert_eq!(before, "44CE2149BB026BDE6CBDA051E8C60B4DEDE84C5F16D8EAB7DE1B032C654F5E73");
        assert!(copy_python(old.path(), reuse.path()).is_err());
        assert!(!reuse.path().join("python").exists());
        extract_python(&archive, fresh.path(), &Control::default()).unwrap();
        copy_python(fresh.path(), reuse.path()).unwrap();
        assert_eq!(hash(&reuse.path().join(&component.files[0].name)), component.files[0].sha256);
        assert_eq!(fingerprint(&old_tree).unwrap(), before);
    }

    #[test]
    fn verified_tree_rejects_nested_edits_additions_removals_and_link_replacement() {
        for change in ["edit", "add", "remove", "link"] {
            let root = tempfile::tempdir().unwrap();
            fs::create_dir(root.path().join("lib")).unwrap();
            let path = root.path().join("lib/module.py");
            fs::write(&path, b"trusted").unwrap();
            symlink("lib/module.py", root.path().join("entry")).unwrap();
            let (_, identities) = fingerprint_verified(root.path()).unwrap();
            assert!(identities.iter().all(|identity| identity.validate().is_ok()));
            match change {
                "edit" => {
                    let modified = fs::metadata(&path).unwrap().modified().unwrap();
                    fs::write(&path, b"changed").unwrap();
                    File::options().write(true).open(&path).unwrap()
                        .set_times(std::fs::FileTimes::new().set_modified(modified)).unwrap();
                }
                "add" => fs::write(root.path().join("lib/extra.py"), b"injected").unwrap(),
                "remove" => fs::remove_file(&path).unwrap(),
                "link" => {
                    fs::remove_file(root.path().join("entry")).unwrap();
                    symlink("lib/other.py", root.path().join("entry")).unwrap();
                }
                _ => unreachable!(),
            }
            assert!(identities.iter().any(|identity| identity.validate().is_err()), "{change}");
        }
    }

    #[test]
    fn python_fingerprint_detects_file_and_link_changes() {
        let root = tempfile::tempdir().unwrap();
        let python = root.path().join("python");
        fs::create_dir(&python).unwrap();
        fs::write(python.join("runtime"), b"original").unwrap();
        symlink("runtime", python.join("python3")).unwrap();
        let expected = fingerprint(&python).unwrap();
        fs::write(python.join("runtime"), b"modified").unwrap();
        assert_ne!(fingerprint(&python).unwrap(), expected);
        fs::write(python.join("runtime"), b"original").unwrap();
        fs::remove_file(python.join("python3")).unwrap();
        symlink("elsewhere", python.join("python3")).unwrap();
        assert_ne!(fingerprint(&python).unwrap(), expected);
    }
}
