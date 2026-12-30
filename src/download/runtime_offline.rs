//! Fixed release input only. Neither the directory nor any sidecar is a trust root.
use super::{
    Component, Control, File, Path, PathBuf, Read, checked_artifact, copy_cancelled, fs,
    open_identity_file, typed_safe_existing_dir,
};
use crate::download::preparation::{
    ErrorCategory as E, PreparationFailure as F, PreparationOperation as O, PreparationStage as S,
    RuntimeComponent as C,
};

fn location(exe: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    let parent = bin.parent()?;
    let version = env!("CARGO_PKG_VERSION");
    #[cfg(windows)]
    let root = {
        if bin.file_name()? != version || parent.file_name()? != "versions" {
            return None;
        }
        parent.parent()?.to_path_buf()
    };
    #[cfg(target_os = "macos")]
    let root = {
        if bin.file_name()? != "MacOS" || parent.file_name()? != "Contents" {
            return None;
        }
        parent.join("Resources")
    };
    Some(root.join("AmeowOffline").join(version))
}

pub(crate) fn offline_directory() -> Option<PathBuf> {
    let dir = location(&std::env::current_exe().ok()?)?;
    match fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        _ => Some(dir), // report unreadable inputs instead of quietly starting network retries
    }
}

// Snapshot across volumes before extraction. The existing extractors reopen by path.
// Keep that path inside the managed workspace, even for a mutable external volume.
pub(super) fn verified_input(
    dir: &Path,
    component: &Component,
    stage: &Path,
    control: &Control,
) -> Result<(tempfile::TempPath, File), F> {
    let id = C::from_name(&component.name);
    let invalid = |category| {
        let mut err = F::new(id, S::Verify, category);
        err.operation = Some(O::OfflineInput);
        err.safe()
    };
    let io = |e: std::io::Error| invalid(E::io(&e));
    typed_safe_existing_dir(dir.parent().ok_or_else(|| invalid(E::Storage))?)
        .map_err(|_| invalid(E::Storage))?;
    typed_safe_existing_dir(dir).map_err(|_| invalid(E::Storage))?;
    let path = dir.join(format!("{}.artifact", component.name));
    let meta = fs::symlink_metadata(&path).map_err(io)?;
    if !crate::download::is_plain_file(&meta) || meta.len() != component.bytes {
        return Err(invalid(E::Size));
    }
    let source = open_identity_file(&path).map_err(io)?;
    // A crash leaves only a known managed artifact, eligible for the normal
    // verified retry. A normal return (including cancellation) removes the copy.
    let snapshot = stage.join(format!("{}.artifact", component.name));
    let output = File::create_new(&snapshot).map_err(|e| F::io(id, S::Extract, e))?;
    let snapshot =
        tempfile::TempPath::try_from_path(snapshot).map_err(|e| F::io(id, S::Extract, e))?;
    let mut temp = tempfile::NamedTempFile::from_parts(output, snapshot);
    copy_cancelled(
        &mut source.take(component.bytes + 1),
        temp.as_file_mut(),
        control,
        id,
    )?;
    let temp = temp.into_temp_path();
    let guard = checked_artifact(&temp, component).map_err(|failure| invalid(failure.category))?;
    Ok((temp, guard))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::{
        composition,
        preparation::PreparationPhase,
        runtime::{RuntimeManager, manifest},
    };
    use std::sync::Arc;

    #[test]
    fn bad_offline_input_is_not_a_network_retry() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("input");
        fs::create_dir(&dir).unwrap();
        let mut component = manifest().unwrap().components.remove(0);
        component.bytes = 3;
        component.sha256 = super::super::hash(&b"abc"[..]).unwrap();
        let path = dir.join(format!("{}.artifact", component.name));
        let read = || verified_input(&dir, &component, home.path(), &Control::default());
        assert_eq!(read().unwrap_err().operation, Some(O::OfflineInput));
        fs::write(&path, b"bad").unwrap();
        assert_eq!(read().unwrap_err().category, E::Hash);
        fs::write(&path, b"abc").unwrap();
        let (temp, guard) = read().unwrap();
        let snapshot = temp.to_path_buf();
        drop(guard);
        drop(temp);
        assert!(!snapshot.exists());
        assert!(location(&home.path().join("ameow")).is_none());
    }

    #[test]
    #[ignore = "copy test runner into the staged release layout and provide an isolated cache"]
    fn offline_release_inputs() {
        let root = PathBuf::from(std::env::var_os("AMEOW_RUNTIME_TEST_ROOT").unwrap());
        let requirements = composition::requirements().subset(&[
            "yt-dlp.exe",
            "deno.exe",
            "ffmpeg.exe",
            "ffprobe.exe",
        ]);
        let manager = RuntimeManager::new(root.clone());
        *manager.test_acquirer.lock().unwrap() = Some(Arc::new(|_, _| {
            panic!("unexpected runtime network request")
        }));
        let result = manager.prepare_observed(
            &requirements,
            &Control::default(),
            Arc::new(|_| {}),
            |state| {
                assert_ne!(state.phase, PreparationPhase::Downloading);
            },
        );
        if std::env::var_os("AMEOW_TEST_BAD_INPUT").is_some() {
            let err = result.err().unwrap();
            assert_eq!(err.operation, Some(O::OfflineInput));
            println!("{err} {}", err.safe().suggestion);
            return;
        }
        let lease = result.unwrap();
        for name in requirements.names() {
            println!("{} {}", name, lease.file(name).unwrap().display());
        }
        #[cfg(target_os = "macos")]
        {
            let directory = lease.directory.clone();
            let versions = lease.versions.clone();
            drop(lease);
            drop(manager);
            let reopened = RuntimeManager::new(root);
            *reopened.test_acquirer.lock().unwrap() = Some(Arc::new(|_, _| {
                panic!("unexpected acquisition on reopen")
            }));
            let lease = reopened.prepare_observed(
                &requirements, &Control::default(), Arc::new(|_| {}), |_| {},
            ).unwrap();
            assert_eq!(lease.directory, directory);
            assert_eq!(lease.versions, versions);
            assert!(lease._guards.len() <= requirements.names().len() + 1);
            println!("Reused installation with {} guards", lease._guards.len());
            println!("No network acquisition. {:?}", lease.versions);
        }
        #[cfg(windows)]
        println!("No network acquisition. {:?}", lease.versions);
    }
}
