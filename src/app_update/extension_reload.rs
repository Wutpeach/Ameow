//! The stable unpacked mirror is outside versions/. Verify it against the accepted
//! signed inventory, never against the extension's own build.json alone.
use super::*;
use crate::app_update::BundleFile;

impl Install {
    pub(crate) fn extension_guards(directory: &Path) -> Result<Vec<File>, String> {
        plain(directory)?;
        let root = directory.parent().ok_or("E_APP_UPDATE_PATH")?;
        #[cfg(debug_assertions)]
        if directory == Path::new(env!("CARGO_MANIFEST_DIR")).join("browser-extension/dist") {
            // Explicit local build receipt outside the served directory. Never a release fallback.
            let files: Vec<BundleFile> = read_json(&root.join("reload-dev.local"))?;
            return verify_mirror(directory, &files);
        }
        if directory != root.join("browser-extension") || !root.join("state.json").is_file() {
            return Err("E_APP_UPDATE_PATH".into());
        }
        #[cfg(all(feature = "app-update-fixture", debug_assertions))]
        let install = Self::fixture(root.into())?;
        #[cfg(not(all(feature = "app-update-fixture", debug_assertions)))]
        let install = Self::production(root.into())?;
        install.accepted_extension()
    }

    fn accepted_extension(&self) -> Result<Vec<File>, String> {
        let _lock = self.lock()?;
        let state = self.load()?;
        let release = state.current.ok_or("E_APP_UPDATE_NO_CURRENT_VERSION")?;
        if state.trial.is_some() || state.failed.contains(&release.manifest_hash) {
            return Err("E_APP_UPDATE_TRIAL_BUSY".into());
        }
        let bundle = self.windows_bundle(&release)?;
        let files: Vec<_> = bundle
            .files
            .into_iter()
            .filter_map(|mut file| {
                file.path = file.path.strip_prefix("browser-extension/")?.to_owned();
                Some(file)
            })
            .collect();
        verify_mirror(&self.root.join("browser-extension"), &files)
    }
}

fn verify_mirror(directory: &Path, files: &[BundleFile]) -> Result<Vec<File>, String> {
    let expected = files
        .iter()
        .map(|f| f.path.clone())
        .collect::<std::collections::BTreeSet<_>>();
    if expected.len() != files.len()
        || tree_files(directory)? != expected
        || [
            "manifest.json",
            "build.json",
            "background.js",
            "popup.js",
            "popup.html",
            "popup.css",
            "page.js",
            "page.css",
        ]
        .iter()
        .any(|name| !expected.contains(*name))
    {
        return Err("E_APP_UPDATE_BUNDLE_INCOMPLETE".into());
    }
    files
        .iter()
        .map(|f| verified_windows_member(directory, f))
        .collect()
}

#[cfg(test)]
#[test]
fn reload_only_accepts_complete_current_signed_mirror() {
    let root = tempfile::tempdir().unwrap();
    let install = Install::fixture(root.path().join("install")).unwrap();
    let (_, bytes, signed) = super::super::package::fixture_windows_package(
        "0.5.4",
        1,
        now(),
        &[("Ameow.exe", b"fixture")],
    );
    install
        .prepare_fixture(&signed, &mut std::io::Cursor::new(bytes))
        .unwrap();
    let mut state = install.state().unwrap();
    install
        .publish_extension(state.pending.as_ref().unwrap())
        .unwrap();
    assert!(install.accepted_extension().is_err());
    state.current = state.pending.take();
    install.save(&state).unwrap();
    let mirror = install.root.join("browser-extension");
    let guards = install.accepted_extension().unwrap();
    assert!(fs::write(mirror.join("page.js"), b"bad").is_err());
    drop(guards);
    for name in [
        "extra.js",
        "page.js",
        "background.js",
        "icons/16.png",
        "popup.html",
    ] {
        fs::write(mirror.join(name), b"bad").unwrap();
        assert!(install.accepted_extension().is_err());
        fs::remove_file(mirror.join(name)).unwrap();
        if name != "extra.js" {
            assert!(install.accepted_extension().is_err());
        }
        install
            .publish_extension(state.current.as_ref().unwrap())
            .unwrap();
    }
    state.trial = state.current.clone();
    install.save(&state).unwrap();
    assert!(install.accepted_extension().is_err());
    state.trial = None;
    install.save(&state).unwrap();
    fs::write(
        install.release_dir("0.5.4").unwrap().join("bundle.json"),
        b"{}",
    )
    .unwrap();
    assert!(install.accepted_extension().is_err());
}
