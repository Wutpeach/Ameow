use super::*;
use crate::shortcut::ShortcutPreference;

fn changed_shortcut() -> ShortcutPreference {
    let mut shortcut = ShortcutPreference::default();
    shortcut.chord.as_mut().unwrap().alt = true;
    shortcut
}

#[test]
fn notes_shortcut_change_and_clear_do_not_revalidate_the_old_output_directory() -> Result<(), String> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let output = root.path().join("output");
    fs::create_dir(&output).map_err(|e| e.to_string())?;
    let backend = super::tests::fake_backend(root.path());
    let saved = backend.save_settings(Settings {
        output_dir: output.clone(),
        ..backend.snapshot().settings
    })?;
    fs::rename(&output, root.path().join("moved-output")).map_err(|e| e.to_string())?;
    let mut custom = ShortcutPreference::notes_default();
    let chord = custom.chord.as_mut().unwrap();
    chord.alt = !chord.alt;
    for notes_shortcut in [custom, ShortcutPreference { chord: None }] {
        let changed = Settings { notes_shortcut, ..saved.clone() };
        assert_eq!(backend.save_settings(changed.clone())?, changed);
        assert_eq!(backend.snapshot().settings, changed);
        assert_eq!(Settings::load(&backend.shared.settings_path, saved.clone())?, changed);
        assert_eq!(changed.shortcut, saved.shortcut);
    }
    Ok(())
}

#[test]
fn shortcut_change_and_clear_persist_after_the_old_output_directory_is_moved() -> Result<(), String>
{
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let output = root.path().join("output");
    fs::create_dir(&output).map_err(|e| e.to_string())?;
    let backend = super::tests::fake_backend(root.path());
    let saved = backend.save_settings(Settings {
        output_dir: output.clone(),
        ..backend.snapshot().settings
    })?;
    let job = backend.submit("https://youtu.be/jNQXAC9IVRw".into())?;
    fs::rename(&output, root.path().join("moved-output")).map_err(|e| e.to_string())?;
    for shortcut in [changed_shortcut(), ShortcutPreference { chord: None }] {
        let changed = Settings {
            shortcut,
            ..saved.clone()
        };
        assert_eq!(backend.save_settings(changed.clone())?, changed);
        assert_eq!(backend.snapshot().settings, changed);
        assert_eq!(
            Settings::load(&backend.shared.settings_path, saved.clone())?,
            changed
        );
        assert_eq!(changed.output_dir, saved.output_dir);
        assert_eq!(backend.snapshot().jobs[0].job_id, job);
        assert_eq!(
            backend.snapshot().jobs[0].accepted.intent.output_dir,
            saved.output_dir
        );
        assert_eq!(
            fs::read_dir(root.path().join("moved-output"))
                .map_err(|e| e.to_string())?
                .count(),
            0
        );
    }
    Ok(())
}

#[test]
fn shortcut_preference_validation_and_new_destination_validation_keep_the_last_saved_settings()
-> Result<(), String> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let backend = super::tests::fake_backend(root.path());
    let saved = backend.save_settings(backend.snapshot().settings)?;
    let before = fs::read(&backend.shared.settings_path).map_err(|e| e.to_string())?;
    let mut invalid = changed_shortcut();
    invalid.chord.as_mut().unwrap().key = "escape".into();
    let file = root.path().join("ordinary-file");
    fs::write(&file, b"synthetic file").map_err(|e| e.to_string())?;
    for settings in [
        Settings {
            shortcut: invalid,
            ..saved.clone()
        },
        Settings {
            shortcut: changed_shortcut(),
            output_dir: root.path().join("missing-output"),
            ..saved.clone()
        },
        Settings {
            shortcut: changed_shortcut(),
            output_dir: file,
            ..saved.clone()
        },
    ] {
        assert!(
            backend
                .save_settings(settings)
                .unwrap_err()
                .starts_with("E_SETTINGS_SAVE:")
        );
        assert_eq!(backend.snapshot().settings, saved);
        assert_eq!(
            fs::read(&backend.shared.settings_path).map_err(|e| e.to_string())?,
            before
        );
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn failed_shortcut_atomic_replace_preserves_the_confirmed_settings_and_file() -> Result<(), String>
{
    use std::os::windows::fs::OpenOptionsExt;
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let backend = super::tests::fake_backend(root.path());
    let saved = backend.save_settings(backend.snapshot().settings)?;
    let before = fs::read(&backend.shared.settings_path).map_err(|e| e.to_string())?;
    let _deny_replace = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&backend.shared.settings_path)
        .map_err(|e| e.to_string())?;
    let changed = Settings {
        shortcut: changed_shortcut(),
        ..saved.clone()
    };
    assert!(
        backend
            .save_settings(changed)
            .unwrap_err()
            .starts_with("E_SETTINGS_SAVE:")
    );
    assert_eq!(backend.snapshot().settings, saved);
    assert_eq!(
        fs::read(&backend.shared.settings_path).map_err(|e| e.to_string())?,
        before
    );
    assert_eq!(
        Settings::load(&backend.shared.settings_path, saved.clone())?,
        saved
    );
    Ok(())
}
