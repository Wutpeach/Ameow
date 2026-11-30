use super::*;
use std::io::Cursor;

fn prepared() -> (tempfile::TempDir, Install, Release) {
    let root = tempfile::tempdir().unwrap();
    let install = Install::fixture(root.path().join("install")).unwrap();
    let (_, bytes, signed) = super::super::package::fixture_windows_package(
        "0.5.2", 1, now(), &[("Ameow.exe", b"isolated app")]);
    install.prepare_fixture(&signed, &mut Cursor::new(bytes)).unwrap();
    let release = install.state().unwrap().pending.unwrap();
    (root, install, release)
}

fn accepted() -> (tempfile::TempDir, Install, Release) {
    let (root, install, release) = prepared();
    let mut state = install.state().unwrap();
    state.current = state.pending.take();
    install.save(&state).unwrap();
    (root, install, release)
}

#[test]
fn pending_component_launch_keeps_the_verified_handle_and_all_member_checks() {
    let (_root, install, release) = prepared();
    let target = install.release_dir(&release.version).unwrap().join("ameow-browser-host.exe");
    let (selected, app, component) = install.component_launch("ameow-browser-host.exe").unwrap();
    assert_eq!(selected.manifest_hash, release.manifest_hash);
    assert!(fs::write(&target, b"replacement").is_err());
    assert!(fs::remove_file(&target).is_err());
    drop((app, component));
    let other = install.release_dir(&release.version).unwrap().join("browser-extension/page.js");
    fs::write(&other, b"tampered unrelated member").unwrap();
    assert!(install.component_launch("ameow-browser-host.exe").is_err());
}

#[test]
fn accepted_components_allow_unrelated_ordinary_member_damage_and_absence() {
    for target in ["ameow-cli.exe", "ameow-browser-host.exe"] {
        for member in ["browser-extension/page.js", "LICENSE", "Ameow.exe",
            if target == "ameow-cli.exe" { "ameow-browser-host.exe" } else { "ameow-cli.exe" }] {
            let (_root, install, release) = accepted();
            let path = install.release_dir(&release.version).unwrap().join(member);
            fs::write(&path, b"damaged unrelated member").unwrap();
            let (selected, app, guard) = install.component_launch(target).unwrap();
            assert_eq!(selected.manifest_hash, release.manifest_hash);
            assert!(app.is_none());
            drop(guard);
            assert!(install.verify_release(&release).is_err(), "full verification: {member}");
            fs::remove_file(&path).unwrap();
            assert!(install.component_launch(target).is_ok(), "{target}: {member}");
            assert!(install.verify_release(&release).is_err(), "full verification: {member}");
        }
    }
}

#[test]
fn accepted_components_reject_target_damage_absence_and_non_files() {
    for target in ["ameow-cli.exe", "ameow-browser-host.exe"] {
        let (_root, install, release) = accepted();
        let path = install.release_dir(&release.version).unwrap().join(target);
        let bytes = fs::read(&path).unwrap();
        let mut changed = bytes.clone();
        changed[0] ^= 1;
        fs::write(&path, changed).unwrap();
        assert!(matches!(install.component_launch(target), Err(code) if code == "E_APP_UPDATE_EXECUTABLE_HASH"));
        fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
        assert!(matches!(install.component_launch(target), Err(code) if code == "E_APP_UPDATE_EXECUTABLE_HASH"));
        fs::remove_file(&path).unwrap();
        assert!(install.component_launch(target).is_err());
        fs::create_dir(&path).unwrap();
        assert!(matches!(install.component_launch(target), Err(code) if code == "E_APP_UPDATE_EXECUTABLE"));
    }
}

#[test]
fn accepted_host_dispatch_does_not_forgive_damage_when_reading_extension_identity() {
    use crate::browser_sessions::{extension::available_identity, native::EXTENSION_ID};
    let (_root, install, _release) = accepted();
    let mirror = install.root.join("browser-extension");
    fs::create_dir(&mirror).unwrap();
    let identity = serde_json::to_vec(&serde_json::json!({
        "version":"0.5.2", "extensionId":EXTENSION_ID, "sourceSha256":"a".repeat(64)
    })).unwrap();
    let files: [(&str, &[u8]); 3] = [("build.json", &identity),
        ("manifest.json", br#"{"manifest_version":3,"version":"0.5.2","background":{"service_worker":"background.js"}}"#),
        ("background.js", b"fixture worker")];
    for (name, bytes) in files { fs::write(mirror.join(name), bytes).unwrap(); }
    assert!(available_identity(&mirror).unwrap().is_some());
    for (name, original) in files {
        let path = mirror.join(name);
        fs::write(&path, if name == "background.js" { &b""[..] } else { &b"invalid JSON"[..] }).unwrap();
        assert!(install.component_launch("ameow-browser-host.exe").is_ok());
        assert!(available_identity(&mirror).is_err(), "{name}");
        fs::write(path, original).unwrap();
    }
}

#[test]
fn accepted_components_keep_identity_signature_schema_and_member_rejections() {
    let (_root, install, release) = accepted();
    for name in ["Ameow.exe", "LICENSE", "../ameow-cli.exe"] {
        assert!(matches!(install.component_launch(name), Err(code) if code == "E_APP_UPDATE_COMPONENT"));
    }
    let dir = install.release_dir(&release.version).unwrap();
    fs::write(dir.join("unlisted.dll"), b"unknown library").unwrap();
    assert!(matches!(install.component_launch("ameow-cli.exe"), Err(code) if code == "E_APP_UPDATE_ZIP_MEMBERS"));
    fs::remove_file(dir.join("unlisted.dll")).unwrap();
    let mut state = install.state().unwrap();
    state.current.as_mut().unwrap().sequence += 1;
    install.save(&state).unwrap();
    assert!(matches!(install.component_launch("ameow-cli.exe"), Err(code) if code == "E_APP_UPDATE_RELEASE_IDENTITY"));
    state.current = Some(release.clone());
    state.current.as_mut().unwrap().manifest_hash = hash(b"other identity");
    install.save(&state).unwrap();
    assert!(matches!(install.component_launch("ameow-cli.exe"), Err(code) if code == "E_APP_UPDATE_RELEASE_IDENTITY"));
    state.current = Some(release.clone());
    install.save(&state).unwrap();
    let original = fs::read(dir.join("bundle.json")).unwrap();
    let mut envelope: SignedManifest = serde_json::from_slice(&original).unwrap();
    envelope.signature = "00".repeat(64);
    fs::write(dir.join("bundle.json"), serde_json::to_vec(&envelope).unwrap()).unwrap();
    assert!(matches!(install.component_launch("ameow-cli.exe"), Err(code) if code == "E_APP_UPDATE_SIGNATURE"));
    fs::write(dir.join("bundle.json"), original).unwrap();
    let mut bundle = install.windows_bundle(&release).unwrap();
    bundle.files.retain(|file| file.path != "browser-extension/page.js");
    let signed = super::super::package::fixture_signed(&bundle, super::super::package::BUNDLE_DOMAIN);
    fs::write(dir.join("bundle.json"), signed).unwrap();
    assert!(matches!(install.component_launch("ameow-cli.exe"), Err(code) if code == "E_APP_UPDATE_BUNDLE_INCOMPLETE"));
}

#[test]
fn accepted_current_wins_over_trials_and_never_falls_back_on_failure() {
    let (_root, install, release) = accepted();
    let (_, bytes, signed) = super::super::package::fixture_windows_package(
        "0.5.3", 2, now(), &[("Ameow.exe", b"candidate app")]);
    install.prepare_fixture(&signed, &mut Cursor::new(bytes)).unwrap();
    let mut state = install.state().unwrap();
    state.trial = state.pending.clone();
    install.save(&state).unwrap();
    assert_eq!(install.component_launch("ameow-cli.exe").unwrap().0.version, release.version);
    state.failed.push(release.manifest_hash.clone());
    install.save(&state).unwrap();
    assert!(matches!(install.component_launch("ameow-cli.exe"), Err(code) if code == "E_APP_UPDATE_FAILED_TRIAL"));
    state.failed.clear();
    install.save(&state).unwrap();
    fs::write(install.release_dir(&release.version).unwrap().join("ameow-cli.exe"), b"bad current").unwrap();
    assert!(matches!(install.component_launch("ameow-cli.exe"), Err(code) if code == "E_APP_UPDATE_EXECUTABLE_HASH"));
    state.current = None;
    install.save(&state).unwrap();
    let candidate_dir = install.release_dir("0.5.3").unwrap();
    fs::write(candidate_dir.join("browser-extension/page.js"), b"bad trial companion").unwrap();
    assert!(matches!(install.component_launch("ameow-cli.exe"), Err(code) if code == "E_APP_UPDATE_EXECUTABLE_HASH"));
}

#[test]
fn accepted_component_rejects_a_junction_in_an_unrelated_member_directory() {
    use std::os::windows::process::CommandExt;
    let (root, install, release) = accepted();
    let dir = install.release_dir(&release.version).unwrap();
    let outside = root.path().join("original-extension");
    fs::rename(dir.join("browser-extension"), &outside).unwrap();
    let junction = dir.join("browser-extension");
    let result = std::process::Command::new("cmd.exe").creation_flags(0x08000000)
        .args(["/d", "/c", "mklink", "/J"]).arg(&junction).arg(&outside).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let result = install.component_launch("ameow-cli.exe");
    fs::remove_dir(&junction).unwrap();
    assert!(matches!(result, Err(code) if code == "E_APP_UPDATE_REPARSE"));
}

#[test]
fn accepted_component_guard_blocks_replacement_until_the_child_exits_and_guard_drops() {
    use std::{io::{BufRead, Write}, os::windows::process::CommandExt, process::{Command, Stdio}};
    let root = tempfile::tempdir().unwrap();
    let install = Install::fixture(root.path().join("install")).unwrap();
    let command = fs::read(PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/cmd.exe")).unwrap();
    let (_, bytes, signed) = super::super::package::fixture_windows_package(
        "0.5.2", 1, now(), &[("Ameow.exe", b"app"), ("ameow-cli.exe", &command)]);
    install.prepare_fixture(&signed, &mut Cursor::new(bytes)).unwrap();
    let mut state = install.state().unwrap();
    state.current = state.pending.take();
    install.save(&state).unwrap();
    let (release, app, guard) = install.component_launch("ameow-cli.exe").unwrap();
    let target = install.release_dir(&release.version).unwrap().join("ameow-cli.exe");
    let mut child = Command::new(&target).creation_flags(0x08000000)
        .args(["/d", "/q", "/c", "echo ready&set /p fixture="])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut ready = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap()).read_line(&mut ready).unwrap();
    assert_eq!(ready.trim(), "ready");
    assert!(child.try_wait().unwrap().is_none());
    assert!(fs::write(&target, b"replacement").is_err());
    assert!(fs::remove_file(&target).is_err());
    child.stdin.take().unwrap().write_all(b"done\r\n").unwrap();
    assert!(child.wait().unwrap().success());
    assert!(fs::write(&target, b"replacement").is_err());
    drop((app, guard));
    fs::write(&target, b"replacement").unwrap();
    fs::remove_file(&target).unwrap();
}

#[test]
fn component_launch_rejects_target_tamper_and_failed_bootstrap() {
    let (_root, install, release) = prepared();
    let mut state = install.state().unwrap();
    state.failed.push(release.manifest_hash.clone());
    install.save(&state).unwrap();
    assert!(matches!(install.component_launch("ameow-browser-host.exe"), Err(code) if code == "E_APP_UPDATE_FAILED_TRIAL"));
    state.failed.clear(); install.save(&state).unwrap();
    let target = install.release_dir(&release.version).unwrap().join("ameow-browser-host.exe");
    fs::write(target, b"tampered host").unwrap();
    assert!(matches!(install.component_launch("ameow-browser-host.exe"), Err(code) if code == "E_APP_UPDATE_EXECUTABLE_HASH"));
}

#[test]
#[ignore = "requires an explicitly supplied owned signed fixture directory"]
fn component_phase_probe() {
    let root = std::env::var_os("AMEOW_POPUP_PROBE_INSTALL").expect("owned fixture path required");
    let install = Install::fixture(root.into()).unwrap();
    let start = std::time::Instant::now();
    let (release, app) = install.component_release().unwrap();
    let release_ms = start.elapsed().as_secs_f64() * 1000.;
    let start = std::time::Instant::now();
    let component = install.verify_component(&release, "ameow-browser-host.exe").unwrap();
    let repeated_ms = start.elapsed().as_secs_f64() * 1000.;
    drop((app, component));
    let start = std::time::Instant::now();
    let (_, app, component) = install.component_launch("ameow-browser-host.exe").unwrap();
    println!("COMPONENT_PHASE_PROBE={}", serde_json::json!({"selection_and_full_verify_ms":release_ms,
        "repeated_component_verify_ms":repeated_ms,"single_pass_verify_ms":start.elapsed().as_secs_f64()*1000.}));
    drop((app, component));
}
