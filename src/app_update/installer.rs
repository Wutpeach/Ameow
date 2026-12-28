//! Narrow, ownership-checked maintenance entry used by the Windows installer.
//! The installer supplies a signed launcher from its verified payload; it never runs
//! an arbitrary program discovered in the destination directory.
use super::{
    BundleFile, Release, SignedManifest, State, Trust, Version, package::hash_reader, store,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    path::{Component, Path, PathBuf},
};

const BACKUP: &str = ".ameow-legacy-backup";
const UNINSTALL: &str = ".ameow-uninstall.json";
const MAX_RECEIPTS: usize = 32;
const MAX_METADATA: usize = 2 * 1024 * 1024;
const HOST: &str = "org.ameow.browser_sessions";

#[derive(Default, Serialize)]
struct Report {
    action: String,
    layout: String,
    completed: Vec<String>,
    retained: Vec<String>,
    remaining: Vec<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Migration {
    state_hash: String,
    launcher_hash: Option<String>,
    files: Vec<BundleFile>,
}
#[derive(Deserialize)]
struct LegacyBaseline {
    members: Vec<BundleFile>,
}
fn legacy_baseline() -> Vec<BundleFile> {
    serde_json::from_str::<LegacyBaseline>(include_str!(
        "../../distribution/legacy-windows-0.5.1.json"
    ))
    .expect("checked-in immutable legacy material is valid")
    .members
}
fn read_migration(backup: &Path) -> Result<Migration, String> {
    let migration: Migration = local_json(&backup.join("migration.json"))?;
    if migration.state_hash.len() != 64
        || !migration.state_hash.bytes().all(|b| b.is_ascii_hexdigit())
        || migration.files.len() > 600
    {
        return Err("E_INSTALLER_BACKUP_RECORD".into());
    }
    for file in &migration.files {
        if file.path.is_empty()
            || file.path.contains(['\\', ':'])
            || file
                .path
                .split('/')
                .any(|p| p.is_empty() || p == "." || p == "..")
            || !([
                "Ameow.exe",
                "AmeowLauncher.exe",
                "ameow-cli.exe",
                "ameow-browser-host.exe",
                "LICENSE",
            ]
            .contains(&file.path.as_str())
                || file.path.starts_with("browser-extension/")
                || file.path.starts_with("licenses/"))
        {
            return Err("E_INSTALLER_BACKUP_PATH".into());
        }
    }
    Ok(migration)
}
fn local_bytes(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    store::plain(path)?;
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(MAX_METADATA as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_METADATA {
        return Err(format!("E_INSTALLER_METADATA_SIZE: {}", path.display()));
    }
    Ok(bytes)
}
fn local_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    serde_json::from_slice(&local_bytes(path)?)
        .map_err(|e| format!("E_INSTALLER_METADATA: {}: {e}", path.display()))
}

/// Returns None for ordinary launcher arguments. Reports are written even on failure.
pub fn dispatch(args: &[String]) -> Option<Result<(), String>> {
    if args.first().map(String::as_str) != Some("--installer-maintenance") {
        return None;
    }
    Some((|| {
        if !(args.len() == 4 || args.len() == 5 && args[4] == "--delete-user-data") {
            return Err("E_INSTALLER_ARGUMENTS".into());
        }
        let root = PathBuf::from(&args[2]);
        let report_path = PathBuf::from(&args[3]);
        checked_root(&root)?;
        store::plain(&report_path)?;
        if !report_path.is_absolute() || report_path.starts_with(&root) {
            return Err("E_INSTALLER_REPORT_PATH".into());
        }
        #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
        let trust = Trust::fixture();
        #[cfg(not(any(test, all(feature = "app-update-fixture", debug_assertions))))]
        let trust = Trust::production()?;
        let mut report = Report {
            action: args[1].clone(),
            ..Default::default()
        };
        let setup_entry = report_path.with_file_name("ameow-setup-entry.json");
        let result = if matches!(args[1].as_str(), "inspect" | "migrate-legacy")
            && setup_entry.is_file()
            && root
                .join(UNINSTALL)
                .try_exists()
                .map_err(|e| e.to_string())?
            && args.len() == 4
        {
            repair_preflight(&root, &trust, &setup_entry, &mut report).and_then(|_| {
                if args[1] == "inspect" {
                    registry::snapshot_other_registration(
                        &root,
                        &report_path.with_extension("arp.json"),
                        &mut report,
                    )?;
                }
                Ok(())
            })
        } else if args[1] == "restore-registration" {
            registry::restore_registration(
                &root,
                &report_path.with_extension("arp.json"),
                &mut report,
            )
        } else {
            execute(&root, &trust, &args[1], args.len() == 5, &mut report).and_then(|_| {
                if args[1] == "inspect" {
                    registry::snapshot_other_registration(
                        &root,
                        &report_path.with_extension("arp.json"),
                        &mut report,
                    )?;
                }
                Ok(())
            })
        };
        if let Err(error) = &result {
            report.remaining.push(error.clone());
        }
        let mut text = format!(
            "{}: {}\r\n",
            report.action,
            if result.is_ok() { "OK" } else { "INCOMPLETE" }
        );
        text.push_str(&format!("layout: {}\r\n", report.layout));
        for (label, lines) in [
            ("remaining", &report.remaining),
            ("retained", &report.retained),
            ("completed", &report.completed),
        ] {
            for line in lines {
                text.push_str(&format!("{label}: {line}\r\n"));
            }
        }
        fs::write(&report_path, text).map_err(|e| format!("E_INSTALLER_REPORT: {e}"))?;
        store::atomic_json(&report_path.with_extension("json"), &report)?;
        result
    })())
}

fn checked_root(root: &Path) -> Result<(), String> {
    if !root.is_absolute()
        || root.parent().is_none()
        || root
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err("E_INSTALLER_ROOT".into());
    }
    store::plain(root)
}
fn digest(path: &Path) -> Result<String, String> {
    store::plain(path)?;
    hash_reader(&mut File::open(path).map_err(|e| format!("{}: {e}", path.display()))?)
        .map(|(_, h)| h)
}
fn read_state(root: &Path) -> Result<Option<State>, String> {
    if root
        .join("state.json")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        store::read_json(&root.join("state.json")).map(Some)
    } else {
        Ok(None)
    }
}
fn uninstall_receipts(root: &Path, trust: &Trust) -> Result<Vec<SignedManifest>, String> {
    if !root.join(UNINSTALL).exists() {
        return Ok(Vec::new());
    }
    let receipts: Vec<SignedManifest> = local_json(&root.join(UNINSTALL))?;
    if receipts.is_empty() || receipts.len() > MAX_RECEIPTS {
        return Err("E_INSTALLER_UNINSTALL_RECEIPTS".into());
    }
    for receipt in &receipts {
        owned_bundle(
            trust,
            &serde_json::to_vec(receipt).map_err(|e| e.to_string())?,
        )?;
    }
    Ok(receipts)
}
fn legacy_release(
    root: &Path,
    trust: &Trust,
    release: &Release,
) -> Result<Vec<BundleFile>, String> {
    Version::parse(&release.version)?;
    let directory = root.join("versions").join(&release.version);
    let envelope: SignedManifest = store::read_json(&directory.join("manifest.json"))?;
    let bytes = serde_json::to_vec(&envelope).map_err(|e| e.to_string())?;
    let (_, manifest) = legacy_identity(trust, &bytes)?;
    let expected_url = format!(
        "https://github.com/Wutpeach/Ameow/releases/download/v{}/Ameow-{}-windows-x64.zip",
        release.version, release.version
    );
    if manifest.schema != 1
        || manifest.bundle_sha256.is_some()
        || manifest.url != expected_url
        || manifest.version != release.version
        || manifest.sequence != release.sequence
        || manifest.exe_bytes == 0
        || manifest.exe_bytes > super::package::MAX_PACKAGE
        || super::hash(envelope.payload.as_bytes()) != release.manifest_hash
    {
        return Err("E_INSTALLER_LEGACY_IDENTITY".into());
    }
    let record = BundleFile {
        path: "Ameow.exe".into(),
        bytes: manifest.exe_bytes,
        sha256: manifest.exe_sha256,
    };
    if directory.join(&record.path).exists() {
        verify_file(&directory.join(&record.path), &record)?;
    }
    Ok(vec![record])
}
fn legacy_identity(
    trust: &Trust,
    bytes: &[u8],
) -> Result<(SignedManifest, super::Manifest), String> {
    let result = trust.verify_identity(bytes, None);
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    let result = result.or_else(|_| Trust::production()?.verify_identity(bytes, None));
    result
}
fn owned_bundle(
    trust: &Trust,
    bytes: &[u8],
) -> Result<(SignedManifest, super::WindowsBundle), String> {
    let result = trust.verify_bundle(bytes, None);
    // Read-only ownership of real old installs in the fixture's isolated filesystem.
    // New candidate acceptance still uses Install::fixture and cannot use these roots.
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    let result = result.or_else(|_| Trust::production()?.verify_bundle(bytes, None));
    result
}
fn inspect(root: &Path, trust: &Trust, report: &mut Report) -> Result<bool, String> {
    for name in [
        "state.json",
        "entry.json",
        "versions",
        BACKUP,
        "Ameow.exe",
        "AmeowLauncher.exe",
    ] {
        store::plain(&root.join(name))?;
    }
    let Some(state) = read_state(root)? else {
        if !uninstall_receipts(root, trust)?.is_empty() {
            report.layout = "uninstall-in-progress".into();
            return Ok(false);
        }
        if root.join(BACKUP).join("migration.json").is_file() && !root.join("entry.json").exists() {
            let migration = read_migration(&root.join(BACKUP))?;
            if digest(&root.join(BACKUP).join("state.json"))? != migration.state_hash {
                return Err("E_INSTALLER_BACKUP_CHANGED".into());
            }
            report.layout = "legacy-migration-pending".into();
            return Ok(true);
        }
        if [
            "entry.json",
            "Ameow.exe",
            "AmeowLauncher.exe",
            "ameow-cli.exe",
            "ameow-browser-host.exe",
            "browser-extension",
        ]
        .iter()
        .any(|p| root.join(p).exists())
        {
            return Err("E_INSTALLER_UNRECOGNIZED_DESTINATION".into());
        }
        report.layout = "new".into();
        return Ok(false);
    };
    let legacy = !root.join("entry.json").exists();
    if legacy {
        if !root.join("AmeowLauncher.exe").is_file() {
            return Err("E_INSTALLER_UNKNOWN_LEGACY_LAYOUT".into());
        }
        #[cfg(not(any(test, all(feature = "app-update-fixture", debug_assertions))))]
        {
            let launcher = legacy_baseline()
                .into_iter()
                .find(|f| f.path == "AmeowLauncher.exe")
                .ok_or("E_INSTALLER_LEGACY_BASELINE")?;
            verify_file(&root.join(&launcher.path), &launcher)?;
        }
        let releases: Vec<_> = [
            &state.current,
            &state.previous,
            &state.pending,
            &state.trial,
        ]
        .into_iter()
        .flatten()
        .collect();
        if releases.is_empty() {
            return Err("E_INSTALLER_UNKNOWN_LEGACY_STATE".into());
        }
        if ![&state.current, &state.pending, &state.trial]
            .into_iter()
            .flatten()
            .any(|r| {
                root.join("versions")
                    .join(&r.version)
                    .join("Ameow.exe")
                    .is_file()
            })
        {
            return Err("E_INSTALLER_LEGACY_PROGRAM_MISSING".into());
        }
        for release in releases {
            legacy_release(root, trust, release)?;
        }
        report.layout = "legacy-schema1".into();
    } else {
        let (_, bundle) = owned_bundle(
            trust,
            &fs::read(root.join("entry.json")).map_err(|e| e.to_string())?,
        )?;
        if [&state.current, &state.pending, &state.trial]
            .into_iter()
            .flatten()
            .all(|r| r.version != bundle.version)
        {
            // entry.json is the original bootstrap receipt, not an assertion of current.
            report.retained.push(format!(
                "bootstrap {} retained; active state owns version selection",
                bundle.version
            ));
        }
        report.layout = "complete-windows-bundle".into();
    }
    Ok(legacy)
}
fn execute(
    root: &Path,
    trust: &Trust,
    action: &str,
    delete_data: bool,
    report: &mut Report,
) -> Result<(), String> {
    if ![
        "inspect",
        "migrate-legacy",
        "rollback-migration",
        "commit-migration",
        "cleanup",
        "rebind",
    ]
    .contains(&action)
    {
        return Err("E_INSTALLER_ACTION".into());
    }
    if delete_data && action != "cleanup" {
        return Err("E_INSTALLER_ARGUMENTS".into());
    }
    if action == "inspect" {
        inspect(root, trust, report)?;
        return Ok(());
    }
    if !root.is_dir() {
        if action == "migrate-legacy" {
            report.layout = "new".into();
            return Ok(());
        }
        return Err("E_INSTALLER_MISSING_ROOT".into());
    }
    #[cfg(not(any(test, all(feature = "app-update-fixture", debug_assertions))))]
    let _instance = match crate::login_startup::InstanceGuard::acquire_with_restore(false)? {
        crate::login_startup::InstanceAcquire::Duplicate => {
            return Err("E_INSTALLER_RUNNING".into());
        }
        crate::login_startup::InstanceAcquire::Primary(guard) => guard,
    };
    let _running = store::exclusive(&root.join("running.lock"))?;
    let _state_lock = store::exclusive(&root.join("state.lock"))?;
    let result = match action {
        "migrate-legacy" => migrate(root, trust, report),
        "rollback-migration" => rollback(root, report),
        "commit-migration" => commit(root, trust, report),
        "rebind" => registry::rebind(root, report),
        "cleanup" => cleanup(root, trust, delete_data, report),
        _ => unreachable!(),
    };
    drop(_state_lock);
    drop(_running);
    if action == "cleanup" && result.is_ok() {
        for name in ["state.lock", "running.lock"] {
            let path = root.join(name);
            remove_file(&path, None)?;
            report.completed.push(path.display().to_string());
        }
    }
    result
}
// The new full installer supplies its signed entry beside the extracted maintenance
// executable. Do not remove the old journal or fabricate state before Inno succeeds.
fn repair_preflight(
    root: &Path,
    trust: &Trust,
    entry: &Path,
    report: &mut Report,
) -> Result<(), String> {
    #[cfg(not(any(test, all(feature = "app-update-fixture", debug_assertions))))]
    let _instance = match crate::login_startup::InstanceGuard::acquire_with_restore(false)? {
        crate::login_startup::InstanceAcquire::Duplicate => {
            return Err("E_INSTALLER_RUNNING".into());
        }
        crate::login_startup::InstanceAcquire::Primary(guard) => guard,
    };
    let _running = store::exclusive(&root.join("running.lock"))?;
    let _state_lock = store::exclusive(&root.join("state.lock"))?;
    let (incoming, bundle) = trust.verify_bundle(&local_bytes(entry)?, Some(store::now()))?;
    verify_file(
        &entry.with_file_name("ameow-setup-maintenance.exe"),
        &bundle.launcher,
    )?;
    let receipts = uninstall_receipts(root, trust)?;
    if receipts.is_empty() {
        return Err("E_INSTALLER_REPAIR_OWNERSHIP".into());
    }
    let backup = root.join(BACKUP);
    if backup.try_exists().map_err(|e| e.to_string())? {
        let saved = read_migration(&backup)?;
        if digest(&backup.join("state.json"))? != saved.state_hash {
            return Err("E_INSTALLER_BACKUP_CHANGED".into());
        }
        for member in saved.files {
            verify_file(&backup.join("files").join(&member.path), &member)?;
        }
    }
    let mut previous = Vec::new();
    for receipt in &receipts {
        let (_, old) = owned_bundle(
            trust,
            &serde_json::to_vec(receipt).map_err(|e| e.to_string())?,
        )?;
        if old.sequence > bundle.sequence
            || Version::parse(&old.version)? > Version::parse(&bundle.version)?
            || old.sequence == bundle.sequence && receipt.payload != incoming.payload
        {
            return Err("E_INSTALLER_REPAIR_DOWNGRADE".into());
        }
        previous.push(old);
    }
    if let Some(state) = read_state(root)? {
        if state.trial.is_some()
            || state.highest_sequence > bundle.sequence
            || (state.highest_sequence == bundle.sequence
                && state.highest_manifest != super::hash(incoming.payload.as_bytes()))
            || state
                .failed
                .contains(&super::hash(incoming.payload.as_bytes()))
        {
            return Err("E_INSTALLER_REPAIR_STATE".into());
        }
        for release in [&state.current, &state.pending, &state.previous]
            .into_iter()
            .flatten()
        {
            if !receipts
                .iter()
                .zip(&previous)
                .chain([(&incoming, &bundle)])
                .any(|(r, b)| {
                    super::hash(r.payload.as_bytes()) == release.manifest_hash
                        && b.sequence == release.sequence
                        && b.version == release.version
                })
            {
                return Err("E_INSTALLER_REPAIR_STATE".into());
            }
        }
    }
    let existing = root.join("entry.json");
    store::plain(&existing)?;
    if existing.try_exists().map_err(|e| e.to_string())? {
        let (signed, _) = owned_bundle(trust, &local_bytes(&existing)?)?;
        if !receipts
            .iter()
            .chain([&incoming])
            .any(|r| r.payload == signed.payload)
        {
            return Err("E_INSTALLER_REPAIR_ENTRY".into());
        }
    }
    for record in bundle
        .files
        .iter()
        .filter(|f| f.path != "Ameow.exe")
        .chain([&bundle.launcher])
    {
        let path = root.join(&record.path);
        store::plain(&path)?;
        if !path.try_exists().map_err(|e| e.to_string())? {
            continue;
        }
        let file = checked_delete_handle(&path, None, None, 0)?;
        let (size, hash) = hash_reader(&mut &file)?;
        if !std::iter::once(record)
            .chain(previous.iter().filter_map(|b| {
                if record.path == "Ameow.exe" {
                    Some(&b.launcher)
                } else {
                    b.files.iter().find(|f| f.path == record.path)
                }
            }))
            .any(|f| f.bytes == size && f.sha256 == hash)
        {
            return Err(format!("E_INSTALLER_REPAIR_CHANGED: {}", path.display()));
        }
    }
    report.layout = "verified-uninstall-repair".into();
    Ok(())
}
fn migrate(root: &Path, trust: &Trust, report: &mut Report) -> Result<(), String> {
    let legacy = inspect(root, trust, report)?;
    if report.layout == "uninstall-in-progress" {
        return Err("E_INSTALLER_FINISH_UNINSTALL_FIRST".into());
    }
    if !legacy {
        return Ok(());
    }
    let backup = root.join(BACKUP);
    let migration: Migration = if backup.exists() {
        read_migration(&backup)?
    } else {
        let mut files = Vec::new();
        for name in [
            "Ameow.exe",
            "AmeowLauncher.exe",
            "ameow-cli.exe",
            "ameow-browser-host.exe",
            "LICENSE",
            "browser-extension",
            "licenses",
        ] {
            inventory(root, &root.join(name), &mut files)?;
        }
        let migration = Migration {
            state_hash: digest(&root.join("state.json"))?,
            launcher_hash: Some(digest(&root.join("AmeowLauncher.exe"))?),
            files,
        };
        fs::create_dir(&backup).map_err(|e| e.to_string())?;
        store::atomic_json(&backup.join("migration.json"), &migration)?;
        migration
    };
    if root.join("state.json").exists() && digest(&root.join("state.json"))? != migration.state_hash
    {
        return Err("E_INSTALLER_BACKUP_CONFLICT".into());
    }
    for record in &migration.files {
        let saved = backup.join("files").join(&record.path);
        if saved.exists() {
            verify_file(&saved, record)?;
        } else {
            verify_file(&root.join(&record.path), record)?;
            fs::create_dir_all(saved.parent().ok_or("E_INSTALLER_BACKUP_PATH")?)
                .map_err(|e| e.to_string())?;
            fs::copy(root.join(&record.path), &saved).map_err(|e| e.to_string())?;
            verify_file(&saved, record)?;
        }
    }
    let state_backup = backup.join("state.json");
    if !state_backup.exists() {
        fs::copy(root.join("state.json"), &state_backup).map_err(|e| e.to_string())?;
    }
    if digest(&state_backup)? != migration.state_hash {
        return Err("E_INSTALLER_BACKUP_CHANGED".into());
    }
    if root.join("state.json").exists() {
        remove_file(&root.join("state.json"), Some(&migration.state_hash))?;
    }
    report
        .completed
        .push("verified legacy state backed up; new signed contract starts independently".into());
    report.retained.push(backup.display().to_string());
    Ok(())
}
fn rollback(root: &Path, report: &mut Report) -> Result<(), String> {
    // A previous legacy backup belongs to a different transaction.
    if root
        .join(UNINSTALL)
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        return Ok(());
    }
    let backup = root.join(BACKUP);
    if !backup.exists() {
        return Ok(());
    }
    let migration = read_migration(&backup)?;
    if digest(&backup.join("state.json"))? != migration.state_hash {
        return Err("E_INSTALLER_BACKUP_CHANGED".into());
    }
    // Validate every source before replacing any companion. Old files remain byte-for-byte recoverable.
    for record in &migration.files {
        verify_file(&backup.join("files").join(&record.path), record)?;
        store::plain(&root.join(&record.path))?;
    }
    for record in &migration.files {
        let destination = root.join(&record.path);
        fs::create_dir_all(destination.parent().ok_or("E_INSTALLER_BACKUP_PATH")?)
            .map_err(|e| e.to_string())?;
        let mut temporary = tempfile::NamedTempFile::new_in(destination.parent().unwrap())
            .map_err(|e| e.to_string())?;
        std::io::copy(
            &mut File::open(backup.join("files").join(&record.path)).map_err(|e| e.to_string())?,
            temporary.as_file_mut(),
        )
        .map_err(|e| e.to_string())?;
        temporary.as_file().sync_all().map_err(|e| e.to_string())?;
        temporary.persist(&destination).map_err(|e| {
            format!(
                "E_INSTALLER_RESTORE_COMPANION: {}: {e}",
                destination.display()
            )
        })?;
    }
    if root.join("state.json").exists() {
        let new_state = backup.join("rejected-new-state.json");
        if !new_state.exists() {
            fs::copy(root.join("state.json"), new_state).map_err(|e| e.to_string())?;
        }
    }
    if root.join("entry.json").exists() {
        let destination = backup.join("rejected-new-entry.json");
        store::plain(&destination)?;
        if !destination.exists() {
            fs::copy(root.join("entry.json"), &destination).map_err(|e| e.to_string())?;
        }
        remove_file(
            &root.join("entry.json"),
            Some(&digest(&root.join("entry.json"))?),
        )?;
    }
    restore_file(&backup.join("state.json"), &root.join("state.json"))?;
    report.completed.push("legacy state and original launcher/CLI/host/extension restored; legacy version files retained".into());
    Ok(())
}
fn commit(root: &Path, trust: &Trust, report: &mut Report) -> Result<(), String> {
    inspect(root, trust, report)?;
    if report.layout != "complete-windows-bundle" {
        return Err("E_INSTALLER_MIGRATION_NOT_REGISTERED".into());
    }
    if root.join(BACKUP).exists() {
        let migration = read_migration(&root.join(BACKUP))?;
        let _ = migration;
        report.retained.push(format!(
            "{} (migration recovery copy)",
            root.join(BACKUP).display()
        ));
    }
    prune_license_mirrors(root, trust, report)?;
    registry::rebind(root, report)?;
    let journal = root.join(UNINSTALL);
    if journal.try_exists().map_err(|e| e.to_string())? {
        let hash = digest(&journal)?;
        uninstall_receipts(root, trust)?;
        let (signed, bundle) =
            trust.verify_bundle(&local_bytes(&root.join("entry.json"))?, Some(store::now()))?;
        verify_file(&root.join("Ameow.exe"), &bundle.launcher)?;
        let mut state = read_state(root)?.ok_or("E_INSTALLER_REPAIR_STATE")?;
        let incoming = super::hash(signed.payload.as_bytes());
        if ![&state.current, &state.pending]
            .into_iter()
            .flatten()
            .any(|r| {
                r.manifest_hash == incoming
                    && r.version == bundle.version
                    && r.sequence == bundle.sequence
            })
        {
            return Err("E_INSTALLER_REPAIR_STATE".into());
        }
        // Uninstall can remove a slot before reaching state.json. Never roll back to a
        // missing executable. Keep replay/failed history and any intact fallback.
        for slot in [&mut state.current, &mut state.previous] {
            let Some(release) = slot.as_ref() else {
                continue;
            };
            if release.manifest_hash == incoming {
                continue;
            }
            let dir = root.join("versions").join(&release.version);
            Version::parse(&release.version)?;
            store::plain(&dir)?;
            let receipt = dir.join("bundle.json");
            if !receipt.try_exists().map_err(|e| e.to_string())? {
                *slot = None;
                continue;
            }
            let (old, records) = owned_bundle(trust, &local_bytes(&receipt)?)?;
            if super::hash(old.payload.as_bytes()) != release.manifest_hash
                || records.version != release.version
                || records.sequence != release.sequence
            {
                return Err("E_INSTALLER_REPAIR_STATE".into());
            }
            for f in records.files {
                let path = dir.join(&f.path);
                if !path.try_exists().map_err(|e| e.to_string())? {
                    *slot = None;
                    break;
                }
                verify_file(&path, &f)?;
            }
        }
        if state.current.is_none() {
            state.current = state.previous.take();
        }
        store::atomic_json(&root.join("state.json"), &state)?;
        remove_file(&journal, Some(&hash))?;
    }
    Ok(())
}
fn prune_license_mirrors(root: &Path, trust: &Trust, report: &mut Report) -> Result<(), String> {
    let versions = root.join("versions");
    store::plain(&versions)?;
    if !versions.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(&versions).map_err(|e| e.to_string())? {
        let directory = entry.map_err(|e| e.to_string())?.path();
        store::plain(&directory)?;
        let receipt = directory.join("bundle.json");
        if !receipt.is_file() {
            continue;
        }
        let (_, bundle) = owned_bundle(trust, &fs::read(&receipt).map_err(|e| e.to_string())?)?;
        if directory.file_name().and_then(|p| p.to_str()) != Some(bundle.version.as_str()) {
            return Err("E_INSTALLER_SLOT_IDENTITY".into());
        }
        for record in bundle
            .files
            .iter()
            .filter(|f| f.path.starts_with("licenses/"))
        {
            let mirror = root.join(&record.path);
            if mirror.is_file() && verify_file(&mirror, record).is_ok() {
                remove_record(&mirror, record, report);
            }
        }
    }
    // The old schema1 app did not sign its companion files. This exact public-ZIP
    // baseline is additional ownership evidence, never a replacement for signatures.
    if root.join(BACKUP).join("migration.json").is_file() {
        let migration = read_migration(&root.join(BACKUP))?;
        for record in legacy_baseline()
            .iter()
            .filter(|f| f.path.starts_with("licenses/"))
        {
            let mirror = root.join(&record.path);
            let saved = root.join(BACKUP).join("files").join(&record.path);
            if migration
                .files
                .iter()
                .any(|f| f.path == record.path && f.sha256 == record.sha256)
                && verify_file(&saved, record).is_ok()
                && mirror.is_file()
                && verify_file(&mirror, record).is_ok()
            {
                remove_record(&mirror, record, report);
            }
        }
    }
    empty_directories(&root.join("licenses"));
    if !report.remaining.is_empty() {
        return Err("E_INSTALLER_LICENSE_PRUNE_INCOMPLETE".into());
    }
    Ok(())
}
fn verify_file(path: &Path, record: &BundleFile) -> Result<(), String> {
    use std::os::windows::fs::OpenOptionsExt;
    store::plain(path)?;
    let _ancestors = guard_ancestors(path)?;
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(1 | 4)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let (bytes, hash) = hash_reader(&mut file)?;
    if bytes != record.bytes || hash != record.sha256 {
        return Err(format!("E_INSTALLER_CHANGED_FILE: {}", path.display()));
    }
    Ok(())
}
fn restore_file(source: &Path, destination: &Path) -> Result<(), String> {
    store::plain(source)?;
    store::plain(destination)?;
    let _source_ancestors = guard_ancestors(source)?;
    let _destination_ancestors = guard_ancestors(destination)?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(destination.parent().ok_or("E_INSTALLER_RESTORE_PATH")?)
            .map_err(|e| e.to_string())?;
    std::io::copy(
        &mut File::open(source).map_err(|e| e.to_string())?,
        temporary.as_file_mut(),
    )
    .map_err(|e| e.to_string())?;
    temporary.as_file().sync_all().map_err(|e| e.to_string())?;
    temporary
        .persist(destination)
        .map_err(|e| format!("E_INSTALLER_RESTORE: {}: {e}", destination.display()))?;
    Ok(())
}
fn guard_ancestors(path: &Path) -> Result<Vec<File>, String> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let mut guards = Vec::new();
    for directory in path.ancestors().skip(1) {
        if !directory.exists() {
            continue;
        }
        let guard = OpenOptions::new()
            .read(true)
            .access_mode(0x80)
            .share_mode(1 | 2)
            .custom_flags(0x02000000 | 0x00200000)
            .open(directory)
            .map_err(|e| format!("{}: {e}", directory.display()))?;
        if guard
            .metadata()
            .map_err(|e| e.to_string())?
            .file_attributes()
            & 0x400
            != 0
        {
            return Err(format!("E_INSTALLER_REPARSE: {}", directory.display()));
        }
        guards.push(guard);
    }
    Ok(guards)
}
fn inventory(root: &Path, path: &Path, files: &mut Vec<BundleFile>) -> Result<(), String> {
    store::plain(path)?;
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    if path.is_dir() {
        for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
            inventory(root, &entry.map_err(|e| e.to_string())?.path(), files)?;
        }
    } else {
        let relative = path
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        let (bytes, sha256) = hash_reader(&mut File::open(path).map_err(|e| e.to_string())?)?;
        files.push(BundleFile {
            path: relative,
            bytes,
            sha256,
        });
        if files.len() > 600
            || files.iter().map(|f| f.bytes).sum::<u64>() > super::package::MAX_PACKAGE
        {
            return Err("E_INSTALLER_BACKUP_SIZE".into());
        }
    }
    Ok(())
}
fn remove_file(path: &Path, expected: Option<&str>) -> Result<(), String> {
    remove_checked(path, expected, None)
}
fn remove_checked(path: &Path, expected: Option<&str>, size: Option<u64>) -> Result<(), String> {
    store::plain(path)?;
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    let _ancestors = guard_ancestors(path)?;
    let file = checked_delete_handle(path, expected, size, 1 | 4)?;
    dispose(path, &file, true)
}
fn checked_delete_handle(
    path: &Path,
    expected: Option<&str>,
    size: Option<u64>,
    share: u32,
) -> Result<File, String> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let mut file = OpenOptions::new()
        .read(true)
        .access_mode(0x80000000 | 0x00010000)
        .share_mode(share)
        .custom_flags(0x00200000)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 {
        return Err(format!("E_INSTALLER_NOT_FILE: {}", path.display()));
    }
    if let Some(expected) = expected {
        let (bytes, hash) = hash_reader(&mut file)?;
        if hash != expected || size.is_some_and(|n| n != bytes) {
            return Err(format!("E_INSTALLER_CHANGED_FILE: {}", path.display()));
        }
    }
    Ok(file)
}
fn dispose(path: &Path, file: &File, delete: bool) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_DISPOSITION_INFO, FileDispositionInfo, SetFileInformationByHandle,
    };
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: delete };
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle().cast(),
            FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of_val(&disposition) as u32,
        )
    } == 0
    {
        return Err(format!(
            "{}: {}",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}
fn remove_record(path: &Path, record: &BundleFile, report: &mut Report) {
    if !path.exists() {
        return;
    }
    // Verify size and digest on the guarded handle that sets delete disposition.
    match remove_checked(path, Some(&record.sha256), Some(record.bytes)) {
        Ok(()) => report.completed.push(path.display().to_string()),
        Err(error) => report.remaining.push(error),
    }
}
fn empty_directories(path: &Path) {
    if store::plain(path).is_err() {
        return;
    }
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                empty_directories(&entry.path());
            }
        }
    }
    let _ = fs::remove_dir(path);
}
fn cleanup(
    root: &Path,
    trust: &Trust,
    delete_data: bool,
    report: &mut Report,
) -> Result<(), String> {
    inspect(root, trust, report)?;
    let data = data_root(root)?;
    let delete_data = if delete_data {
        match registry::ensure_exclusive_data(root, &data) {
            Ok(()) => true,
            Err(reason) => {
                report.retained.push(format!(
                    "{}: shared data retained: {reason}",
                    data.display()
                ));
                false
            }
        }
    } else {
        false
    };
    let versions = root.join("versions");
    store::plain(&versions)?;
    let mut mirrors = Vec::new();
    let mut slots = Vec::new();
    let mut receipts = uninstall_receipts(root, trust)?;
    if root.join("entry.json").is_file() {
        receipts.push(store::read_json(&root.join("entry.json"))?);
    }
    for receipt in &receipts {
        let (_, bundle) = owned_bundle(
            trust,
            &serde_json::to_vec(receipt).map_err(|e| e.to_string())?,
        )?;
        mirrors.push(bundle.launcher);
        mirrors.extend(bundle.files.into_iter().filter(|f| f.path != "Ameow.exe"));
    }
    if versions.exists() {
        for entry in fs::read_dir(&versions).map_err(|e| e.to_string())? {
            let directory = entry.map_err(|e| e.to_string())?.path();
            let Some(version) = directory.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if Version::parse(version).is_err() || store::plain(&directory).is_err() {
                report.retained.push(directory.display().to_string());
                continue;
            }
            let receipt = directory.join("bundle.json");
            let mut controls = Vec::new();
            let manifest_path = directory.join("manifest.json");
            let files = if receipt.is_file() {
                let receipt_bytes = local_bytes(&receipt)?;
                match owned_bundle(trust, &receipt_bytes) {
                    Ok((signed, bundle)) if bundle.version == version => {
                        if manifest_path.try_exists().map_err(|e| e.to_string())? {
                            let bytes = local_bytes(&manifest_path)?;
                            let id = super::hash(signed.payload.as_bytes());
                            if legacy_identity(trust, &bytes).is_ok_and(|(_, m)| {
                                m.version == version
                                    && m.sequence == bundle.sequence
                                    && m.bundle_sha256.as_ref() == Some(&id)
                            }) {
                                controls.push((manifest_path, super::hash(&bytes)));
                            } else {
                                report.retained.push(manifest_path.display().to_string());
                            }
                        }
                        controls.push((receipt, super::hash(&receipt_bytes)));
                        receipts.push(signed);
                        mirrors.push(bundle.launcher.clone());
                        mirrors.extend(
                            bundle
                                .files
                                .iter()
                                .filter(|f| f.path != "Ameow.exe")
                                .cloned(),
                        );
                        bundle.files
                    }
                    _ => {
                        report.remaining.push(format!(
                            "E_INSTALLER_UNVERIFIED_SLOT: {}",
                            directory.display()
                        ));
                        continue;
                    }
                }
            } else {
                let manifest = local_bytes(&manifest_path).and_then(|bytes| {
                    let signed = legacy_identity(trust, &bytes)?;
                    controls.push((manifest_path, super::hash(&bytes)));
                    Ok(signed)
                });
                match manifest {
                    Ok((envelope, manifest)) => {
                        let release = Release {
                            version: manifest.version,
                            sequence: manifest.sequence,
                            manifest_hash: super::hash(envelope.payload.as_bytes()),
                        };
                        match legacy_release(root, trust, &release) {
                            Ok(f) if release.version == version => f,
                            _ => {
                                report.remaining.push(format!(
                                    "E_INSTALLER_UNVERIFIED_SLOT: {}",
                                    directory.display()
                                ));
                                continue;
                            }
                        }
                    }
                    Err(_) => {
                        report.retained.push(directory.display().to_string());
                        continue;
                    }
                }
            };
            slots.push((directory, files, controls));
        }
    }
    if !report.remaining.is_empty() {
        return Err("E_INSTALLER_UNVERIFIED_OWNERSHIP".into());
    }
    // Validate all known slots before deleting the first member or registration.
    for (directory, files, _) in &slots {
        for file in files {
            let path = directory.join(&file.path);
            if path.exists() {
                verify_file(&path, file)?;
            }
        }
    }
    if !receipts.is_empty() {
        receipts.sort_by(|a, b| {
            a.payload
                .cmp(&b.payload)
                .then(a.signature.cmp(&b.signature))
        });
        receipts.dedup_by(|a, b| a.payload == b.payload && a.signature == b.signature);
        // Slot receipts survive until all non-launcher mirrors have been handled.
        // Beyond the journal limit, retain the signed proof for the last file only.
        if receipts.len() > MAX_RECEIPTS
            || serde_json::to_vec(&receipts)
                .map_err(|e| e.to_string())?
                .len()
                > MAX_METADATA
        {
            let launcher = digest(&root.join("Ameow.exe"))?;
            let mut proof = None;
            for receipt in receipts {
                let bytes = serde_json::to_vec(&receipt).map_err(|e| e.to_string())?;
                if owned_bundle(trust, &bytes)?.1.launcher.sha256 == launcher {
                    proof = Some(receipt);
                    break;
                }
            }
            receipts = vec![proof.ok_or("E_INSTALLER_UNVERIFIED_LAUNCHER")?];
        }
        store::atomic_json(&root.join(UNINSTALL), &receipts)?;
    }
    // A failed optional data purge leaves all program files available for retry.
    if delete_data {
        purge_data(&data, report)?;
    } else {
        report.retained.push(data.display().to_string());
    }
    if !report.remaining.is_empty() {
        return Err("E_INSTALLER_DATA_CLEANUP_INCOMPLETE".into());
    }
    // Only unregister may consume the host manifest proving ownership.
    registry::unregister(root, &data, report)?;
    if delete_data {
        let _ = fs::remove_dir(&data);
    }
    for (directory, files, _) in &slots {
        for file in files {
            remove_record(&directory.join(&file.path), file, report);
        }
    }
    mirrors.extend(
        legacy_baseline()
            .into_iter()
            .filter(|f| !f.path.starts_with("versions/")),
    );
    mirrors.sort_by_key(|f| f.path == "Ameow.exe");
    for record in mirrors.iter().filter(|f| f.path != "Ameow.exe") {
        let path = root.join(&record.path);
        if report.remaining.is_empty() && path.is_file() && verify_file(&path, &record).is_ok() {
            remove_record(&path, &record, report);
        }
    }
    if report.remaining.is_empty() {
        cleanup_backup(root, report)?;
        for (directory, files, controls) in &slots {
            if files.iter().all(|f| !directory.join(&f.path).exists()) {
                for (path, hash) in controls {
                    remove_file(path, Some(hash))?;
                }
            }
            empty_directories(directory);
            if directory.exists() {
                report.retained.push(directory.display().to_string());
            }
        }
        for name in ["state.json", "entry.json"] {
            let path = root.join(name);
            if path.is_file() {
                remove_file(&path, Some(&digest(&path)?))?;
                report.completed.push(path.display().to_string());
            }
        }
        for record in mirrors.iter().filter(|f| f.path == "Ameow.exe") {
            let path = root.join("Ameow.exe");
            if path.is_file() && verify_file(&path, record).is_ok() {
                remove_record(&path, record, report);
            }
        }
        if report.remaining.is_empty() && root.join(UNINSTALL).is_file() {
            remove_file(&root.join(UNINSTALL), Some(&digest(&root.join(UNINSTALL))?))?;
        }
    }
    empty_directories(&versions);
    empty_directories(&root.join("staging"));
    empty_directories(&root.join("browser-extension"));
    empty_directories(&root.join("licenses"));
    if !report.remaining.is_empty() {
        return Err("E_INSTALLER_CLEANUP_INCOMPLETE".into());
    }
    Ok(())
}
fn data_root(root: &Path) -> Result<PathBuf, String> {
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    {
        return Ok(root.join("validation-instance"));
    }
    #[cfg(not(any(test, all(feature = "app-update-fixture", debug_assertions))))]
    {
        let _ = root;
        crate::download::runtime::RuntimeManager::default_root()
    }
}
fn purge_data(data: &Path, report: &mut Report) -> Result<(), String> {
    store::plain(data)?;
    if !data.exists() {
        return Ok(());
    }
    let settings = if data.join("ui-settings.json").is_file() {
        data.join("ui-settings.json")
    } else {
        data.join("settings.json")
    };
    let output = if settings.is_file() {
        let value: serde_json::Value = store::read_json(&settings)?;
        value
            .get("output_dir")
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
    } else {
        None
    };
    let names = [
        "ui-settings.json",
        "settings.json",
        "app-update-settings.json",
        "app-install-receipt.json",
        "lifecycle-receipt.json",
        "lifecycle-receipt.lock",
        "runtime-selection.json",
        "preparation-history.json",
        "browser-sessions",
        "jobs",
        "diagnostics",
        "extension-update",
        "ui-settings.downloaders.json",
        "ui-settings.downloaders.invalid",
        "upstream-checks.json",
        "release-proofs",
    ];
    let prepare =
        store::exclusive(&data.join("prepare.lock")).map_err(|e| format!("prepare.lock: {e}"))?;
    // A busy cache must not cost the user their settings or browser sessions.
    let mut pending = Vec::new();
    for entry in fs::read_dir(data).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if matches!(name, "prepare.lock" | "browser-bridge") {
            continue;
        }
        let runtime = crate::download::runtime::managed_candidate_name(name.as_ref());
        let isolated_runtime = cfg!(any(
            test,
            all(feature = "app-update-fixture", debug_assertions)
        )) && name == "runtime";
        if !names.contains(&name) && !runtime && !isolated_runtime {
            report.retained.push(path.display().to_string());
            continue;
        }
        if output.as_ref().is_some_and(|o| overlaps(o, &path)) {
            report
                .retained
                .push(format!("{} (download output)", path.display()));
            continue;
        }
        if runtime {
            purge_runtime(&path, report).map_err(|e| format!("{}: {e}", path.display()))?;
        } else {
            pending.push((name.to_owned(), path));
        }
    }
    if !report.remaining.is_empty() {
        return Ok(());
    }
    pending.sort_by_key(|(name, _)| name.ends_with("settings.json"));
    for (name, path) in pending {
        if !report.remaining.is_empty() {
            break;
        }
        if name == "jobs" || name == "diagnostics" {
            purge_jobs(&path, report)?;
        } else if name == "browser-sessions" {
            purge_named(
                &path,
                |n| matches!(n, "sessions.bin" | "store.lock"),
                report,
            )?;
        } else if name == "extension-update" {
            purge_named(&path, |n| matches!(n, "state.json" | "state.lock"), report)?;
        } else if name == "release-proofs" {
            purge_proofs(&path, report)?;
        } else if cfg!(any(
            test,
            all(feature = "app-update-fixture", debug_assertions)
        )) && name == "runtime"
        {
            purge_tree(&path, report);
        } else if path.is_file() {
            purge_file(&path, report);
        } else {
            report.retained.push(path.display().to_string());
        }
    }
    drop(prepare);
    remove_file(&data.join("prepare.lock"), None)?;
    let _ = fs::remove_dir(data);
    Ok(())
}
fn purge_named(
    path: &Path,
    owned: impl Fn(&str) -> bool,
    report: &mut Report,
) -> Result<(), String> {
    store::plain(path)?;
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(&owned)
        {
            purge_file(&path, report);
        } else {
            report.retained.push(path.display().to_string());
        }
    }
    let _ = fs::remove_dir(path);
    Ok(())
}
fn purge_proofs(path: &Path, report: &mut Report) -> Result<(), String> {
    store::plain(path)?;
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_file()
            && path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.ends_with(".proof")
                    && n.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
            })
        {
            purge_file(&path, report);
        } else {
            report.retained.push(path.display().to_string());
        }
    }
    let _ = fs::remove_dir(path);
    Ok(())
}
fn overlaps(a: &Path, b: &Path) -> bool {
    fn key(path: &Path) -> String {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        canonical
            .to_string_lossy()
            .replace('/', &char::from(92).to_string())
            .trim_end_matches(char::from(92))
            .to_lowercase()
    }
    let a = key(a);
    let b = key(b);
    let separator = char::from(92);
    a == b || a.starts_with(&format!("{b}{separator}")) || b.starts_with(&format!("{a}{separator}"))
}
fn purge_jobs(path: &Path, report: &mut Report) -> Result<(), String> {
    store::plain(path)?;
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let owned = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("job-"))
            .and_then(|n| n.split_once('-'))
            .is_some_and(|(id, suffix)| {
                !id.is_empty()
                    && id.bytes().all(|b| b.is_ascii_digit())
                    && (6..=12).contains(&suffix.len())
                    && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
            });
        if owned && path.is_dir() {
            // A job-shaped directory can also contain published or user-added files.
            purge_named(
                &path,
                |name| {
                    let name = name.strip_suffix(".omitted.txt").unwrap_or(name);
                    let name = name.strip_prefix("primary-").unwrap_or(name);
                    matches!(
                        name,
                        "partial-media.part"
                            | "runtime-events.log"
                            | "attempt-error.log"
                            | "adapter-error.log"
                            | "resolve-stdout.log"
                            | "resolve-stderr.log"
                            | "transfer-stdout.log"
                            | "transfer-stderr.log"
                            | "resolve-command.json"
                            | "transfer-command.json"
                            | "resolve-settlement.log"
                            | "transfer-settlement.log"
                            | "resolve-settlement.txt"
                            | "transfer-settlement.txt"
                            | "final-object.txt"
                            | "gallery-after.jsonl"
                            | "gallery-skip.jsonl"
                            | "resolve-media.json"
                            | "transfer-media.json"
                    )
                },
                report,
            )?;
        } else {
            report.retained.push(path.display().to_string());
        }
    }
    let _ = fs::remove_dir(path);
    Ok(())
}
fn known_runtime_component(
    component: &crate::download::runtime::Component,
    catalog: &crate::download::runtime::Manifest,
) -> bool {
    if component.name == "yt-dlp"
        && (component.url.ends_with("/yt-dlp_win.zip")
            || component.files.iter().any(|f| f.name.contains('/')))
    {
        return crate::download::runtime::onedir::validate_inventory(component).is_ok();
    }
    !component.files.is_empty() && component.files.iter().all(|file| {
        (component.name == "gallery-dl" && file.name == "gallery-dl.exe")
            || catalog.components.iter().any(|known| {
                known.name == component.name && known.files.iter().any(|f| {
                    !file.name.contains('/') && f.name == file.name
                })
            })
    })
}

fn purge_runtime(path: &Path, report: &mut Report) -> Result<(), String> {
    use crate::download::runtime;
    store::plain(path)?;
    let marker = if path.join("complete.json").is_file() {
        path.join("complete.json")
    } else {
        path.join("complete.pending")
    };
    let expected = path
        .file_name()
        .and_then(|p| p.to_str())
        .and_then(|p| p.strip_prefix("runtime-"))
        .and_then(|p| p.get(..64))
        .ok_or("E_INSTALLER_RUNTIME_IDENTITY")?;
    let catalog = runtime::manifest()?;
    // Keep the retired gallery-dl layout recognizable after catalog changes.
    let known: Vec<_> = catalog
        .components
        .iter()
        .flat_map(|c| {
            c.files
                .iter()
                .map(move |f| (c.name.as_str(), f.name.as_str()))
        })
        .chain([("gallery-dl", "gallery-dl.exe")])
        .collect();
    let mut names: Vec<String> = known.iter().filter(|(_, name)| !name.contains('/'))
        .map(|(_, name)| (*name).into()).collect();
    let mut parents = std::collections::BTreeSet::new();
    let before = report.remaining.len();
    let mut marker_hash = None;
    if marker.is_file() {
        let bytes = local_bytes(&marker)?;
        let hash = super::hash(&bytes);
        let manifest = serde_json::from_slice::<runtime::Manifest>(&bytes)
            .ok()
            .filter(|m| {
                hash.eq_ignore_ascii_case(expected)
                    && m.schema == catalog.schema
                    && m.platform == catalog.platform
                    && !m.components.is_empty()
                    && m.components.iter().all(|c| known_runtime_component(c, &catalog))
            });
        let Some(manifest) = manifest else {
            report
                .retained
                .push(format!("{} (unrecognized component cache)", path.display()));
            return Ok(());
        };
        for component in &manifest.components {
            names.extend(component.files.iter().map(|f| f.name.clone()));
            if component.name == "yt-dlp" && component.url.ends_with("/yt-dlp_win.zip") {
                parents.extend(runtime::onedir::validate_inventory(component)
                    .map_err(|_| "E_INSTALLER_RUNTIME_INVENTORY")?);
            }
        }
        for c in manifest.components {
            let artifact = (format!("{}.artifact", c.name), c.sha256);
            for (name, digest) in c
                .files
                .into_iter()
                .map(|f| (f.name, f.sha256))
                .chain([artifact])
            {
                let file = path.join(name);
                match remove_file(&file, Some(&digest.to_ascii_lowercase())) {
                    Ok(()) => (),
                    Err(e) if e.starts_with("E_INSTALLER_CHANGED_FILE") => report.retained.push(e),
                    Err(e) => report.remaining.push(format!("{}: {e}", file.display())),
                }
            }
        }
        marker_hash = Some(hash);
    }
    // A larger cache may have receipts for several subsets. Never use their paths to delete files.
    if report.remaining.len() == before && path.is_dir() {
        // Prune only declared parents, deepest first. Unknown contents stay untouched.
        let mut parents: Vec<_> = parents.into_iter().collect();
        parents.sort_by_key(|name| std::cmp::Reverse(name.matches('/').count()));
        for name in parents {
            let directory = path.join(name);
            if !directory.try_exists().map_err(|e| e.to_string())? { continue; }
            store::plain(&directory)?;
            let _ancestors = guard_ancestors(&directory)?;
            if let Err(error) = fs::remove_dir(&directory) {
                if error.kind() != std::io::ErrorKind::DirectoryNotEmpty {
                    report.remaining.push(format!("{}: {error}", directory.display()));
                }
            }
        }
        if report.remaining.len() != before { return Ok(()); }
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        let mut removed_receipt = false;
        for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
            let file = entry.map_err(|e| e.to_string())?.path();
            let Some(id) = file
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix("installed-"))
                .and_then(|n| n.strip_suffix(".json"))
            else {
                continue;
            };
            if id.len() != 64
                || !id.bytes().all(|b| b.is_ascii_hexdigit())
                || !file.is_file()
                || (marker_hash.is_none() && id != expected)
            {
                continue;
            }
            let bytes = local_bytes(&file)?;
            if runtime::matches_receipt(&bytes, id, &names) {
                remove_file(&file, Some(&super::hash(&bytes)))?;
                removed_receipt = true;
            }
        }
        if let Some(hash) = &marker_hash {
            remove_file(&marker, Some(hash))?;
        }
        if removed_receipt || marker_hash.is_some() {
            let _ = fs::remove_dir(path);
        }
    }
    if path.exists() {
        report
            .retained
            .push(format!("{} (other files)", path.display()));
    }
    Ok(())
}
fn cleanup_backup(root: &Path, report: &mut Report) -> Result<(), String> {
    let backup = root.join(BACKUP);
    if !backup.exists() {
        return Ok(());
    }
    let migration = read_migration(&backup)?;
    for name in ["state.json"] {
        let path = backup.join(name);
        if path.is_file() {
            remove_file(&path, Some(&migration.state_hash))?;
            report.completed.push(path.display().to_string());
        }
    }
    if let Some(hash) = migration.launcher_hash {
        let path = root.join("AmeowLauncher.exe");
        if path.is_file() {
            remove_file(&path, Some(&hash))?;
            report.completed.push(path.display().to_string());
        }
    }
    for record in migration.files {
        remove_record(&backup.join("files").join(&record.path), &record, report);
    }
    if !report.remaining.is_empty() {
        return Err("E_INSTALLER_CLEANUP_INCOMPLETE".into());
    }
    let marker = backup.join("migration.json");
    remove_file(&marker, Some(&digest(&marker)?))?;
    empty_directories(&backup);
    if backup.exists() {
        report.retained.push(backup.display().to_string());
    }
    Ok(())
}
/// A failed first Ready after an installer migration can still launch the complete
/// old installation. Its state is restored separately; it is never accepted as a bundle.
pub fn recover_legacy_launch(root: &Path, args: &[String]) -> Result<bool, String> {
    if !root.join(BACKUP).join("migration.json").is_file() {
        return Ok(false);
    }
    let state = read_state(root)?.ok_or("E_INSTALLER_RECOVERY_STATE")?;
    if root.join("entry.json").exists()
        && (state.current.is_some() || state.trial.is_some() || state.pending.is_some())
    {
        return Ok(false);
    }
    let backup = root.join(BACKUP);
    let migration = read_migration(&backup)?;
    if digest(&backup.join("state.json"))? != migration.state_hash {
        return Err("E_INSTALLER_BACKUP_CHANGED".into());
    }
    let legacy: State = store::read_json(&backup.join("state.json"))?;
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    let trust = Trust::fixture();
    #[cfg(not(any(test, all(feature = "app-update-fixture", debug_assertions))))]
    let trust = Trust::production()?;
    for release in [
        &legacy.current,
        &legacy.previous,
        &legacy.pending,
        &legacy.trial,
    ]
    .into_iter()
    .flatten()
    {
        legacy_release(root, &trust, release)?;
    }
    {
        let _running = store::exclusive(&root.join("running.lock"))?;
        let _state = store::exclusive(&root.join("state.lock"))?;
        rollback(root, &mut Report::default())?;
    }
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    {
        let _ = args;
        return Err("E_INSTALLER_LEGACY_RECOVERED: original installation restored; fixture never starts the original production launcher".into());
    }
    #[cfg(not(any(test, all(feature = "app-update-fixture", debug_assertions))))]
    {
        // Recovery may execute only the published old companions, not an arbitrary
        // executable that happened to use the legacy launcher filename.
        for record in legacy_baseline().into_iter().filter(|f| {
            [
                "AmeowLauncher.exe",
                "ameow-cli.exe",
                "ameow-browser-host.exe",
            ]
            .contains(&f.path.as_str())
        }) {
            verify_file(&root.join(&record.path), &record)?;
        }
        let status = std::process::Command::new(root.join("AmeowLauncher.exe"))
            .args(args)
            .status()
            .map_err(|e| format!("E_INSTALLER_LEGACY_RECOVERY: {e}"))?;
        if !status.success() {
            return Err(format!(
                "E_INSTALLER_LEGACY_RECOVERY_EXIT: {:?}",
                status.code()
            ));
        }
        Ok(true)
    }
}
fn purge_file(path: &Path, report: &mut Report) {
    match remove_file(path, None) {
        Ok(()) => report.completed.push(path.display().to_string()),
        Err(e) => report.remaining.push(format!("{}: {e}", path.display())),
    }
}
fn purge_tree(path: &Path, report: &mut Report) {
    if let Err(e) = store::plain(path) {
        report.remaining.push(format!("{}: {e}", path.display()));
        return;
    }
    let result = if path.is_dir() {
        match fs::read_dir(path) {
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Ok(e) => purge_tree(&e.path(), report),
                        Err(e) => report.remaining.push(e.to_string()),
                    }
                }
                fs::remove_dir(path).map_err(|e| e.to_string())
            }
            Err(e) => Err(e.to_string()),
        }
    } else {
        remove_file(path, None)
    };
    match result {
        Ok(()) => report.completed.push(path.display().to_string()),
        Err(e) => report.remaining.push(format!("{}: {e}", path.display())),
    }
}

#[path = "installer_reclaim.rs"]
pub(super) mod reclaim;
#[cfg(test)]
#[path = "installer_onedir_tests.rs"]
mod onedir_tests;
#[path = "installer_registry.rs"]
mod registry;
#[cfg(test)]
pub(in crate::app_update) use registry::tests::TestRegistry;
#[cfg(test)]
#[path = "installer_tests.rs"]
mod tests;
