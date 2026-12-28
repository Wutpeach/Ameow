use crate::shortcut::{ShortcutChord, ShortcutPlatform, ShortcutPreference};
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SelectionOptions {
    pub pointer: bool,
    pub assist: bool,
    pub help: bool,
}
impl Default for SelectionOptions {
    fn default() -> Self {
        Self {
            pointer: false,
            assist: true,
            help: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Preferences {
    pub screenshot_enabled: bool,
    pub recording_enabled: bool,
    pub recording: crate::screen_recording::RecordingPreferences,
    pub recording_output: Option<PathBuf>,
    pub selection_pointer: bool,
    pub selection_assist: bool,
    pub selection_help: bool,
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, serde_json::Value>,
    pub screenshot_shortcut: ShortcutPreference,
    pub stop_shortcut: ShortcutPreference,
}

fn chord(key: &str, mac_code: u16) -> ShortcutPreference {
    ShortcutPreference {
        chord: Some(ShortcutChord {
            platform: ShortcutPlatform::current(),
            key: key.into(),
            key_code: if cfg!(target_os = "macos") {
                mac_code
            } else {
                ShortcutChord::windows_key(key).unwrap()
            },
            control: true,
            alt: true,
            shift: true,
            command: false,
        }),
    }
}
impl Default for Preferences {
    fn default() -> Self {
        let selection = SelectionOptions::default();
        Self {
            screenshot_enabled: true,
            recording_enabled: true,
            recording: crate::screen_recording::RecordingPreferences::default(),
            recording_output: None,
            selection_pointer: selection.pointer,
            selection_assist: selection.assist,
            selection_help: selection.help,
            extra: Default::default(),
            screenshot_shortcut: chord("s", 1),
            stop_shortcut: chord("r", 15),
        }
    }
}
impl Preferences {
    pub fn selection_options(&self) -> SelectionOptions {
        SelectionOptions {
            pointer: self.selection_pointer,
            assist: self.selection_assist,
            help: self.selection_help,
        }
    }
    pub fn set_selection_options(&mut self, options: SelectionOptions) {
        self.selection_pointer = options.pointer;
        self.selection_assist = options.assist;
        self.selection_help = options.help;
    }
    pub fn capture_enabled(&self) -> bool {
        self.screenshot_enabled || self.recording_enabled
    }
    pub fn set_capture_enabled(&mut self, enabled: bool) {
        self.screenshot_enabled = enabled;
        self.recording_enabled = enabled;
    }
    pub fn load(root: &Path) -> Result<Self, String> {
        let path = root.join("screen-tools.json");
        match std::fs::read(&path) {
            Ok(bytes) if bytes.len() <= 16384 => {
                let mut document = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("E_SCREEN_SETTINGS_READ: {e}"))?;
                remove_retired_preferences(&mut document);
                let value: Self = serde_json::from_value(document)
                    .map_err(|e| format!("E_SCREEN_SETTINGS_READ: {e}"))?;
                value.validate(&[])?;
                Ok(value)
            }
            Ok(_) => Err("E_SCREEN_SETTINGS_READ: preferences exceed 16 KiB".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("E_SCREEN_SETTINGS_READ: {e}")),
        }
    }
    pub fn validate(&self, other_shortcuts: &[ShortcutPreference]) -> Result<(), String> {
        self.recording.validate()?;
        self.screenshot_shortcut.validate().map_err(str::to_owned)?;
        self.stop_shortcut.validate().map_err(str::to_owned)?;
        if self.screenshot_shortcut.conflicts_with(&self.stop_shortcut)
            || other_shortcuts.iter().any(|s| {
                self.screenshot_shortcut.conflicts_with(s) || self.stop_shortcut.conflicts_with(s)
            })
        {
            return Err("duplicate".into());
        }
        Ok(())
    }
    pub fn persist(&self, root: &Path) -> Result<(), String> {
        self.validate(&[])?;
        let path = root.join("screen-tools.json");
        let mut document = match std::fs::read(&path) {
            Ok(bytes) if bytes.len() <= 16384 => {
                let previous: Self = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("E_SCREEN_SETTINGS_READ: {e}"))?;
                previous.validate(&[])?;
                let value: serde_json::Value = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("E_SCREEN_SETTINGS_READ: {e}"))?;
                if !value.is_object() {
                    return Err("E_SCREEN_SETTINGS_READ: expected an object".into());
                }
                value
            }
            Ok(_) => return Err("E_SCREEN_SETTINGS_READ: preferences exceed 16 KiB".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
            Err(e) => return Err(format!("E_SCREEN_SETTINGS_READ: {e}")),
        };
        let mut persisted = self.clone();
        persisted.set_capture_enabled(self.capture_enabled());
        merge_preferences(
            &mut document,
            serde_json::to_value(&persisted).map_err(|e| e.to_string())?,
        );
        remove_retired_preferences(&mut document);
        let bytes = serde_json::to_vec_pretty(&document).map_err(|e| e.to_string())?;
        if bytes.len() > 16384 {
            return Err("E_SCREEN_SETTINGS_SAVE: preferences exceed 16 KiB".into());
        }
        std::fs::create_dir_all(root).map_err(|e| format!("E_SCREEN_SETTINGS_SAVE: {e}"))?;
        let mut file = tempfile::NamedTempFile::new_in(root)
            .map_err(|e| format!("E_SCREEN_SETTINGS_SAVE: {e}"))?;
        file.write_all(&bytes)
            .and_then(|()| file.as_file().sync_all())
            .map_err(|e| format!("E_SCREEN_SETTINGS_SAVE: {e}"))?;
        file.persist(path)
            .map_err(|e| format!("E_SCREEN_SETTINGS_SAVE: {e}"))?;
        Ok(())
    }
}

fn remove_retired_preferences(document: &mut serde_json::Value) {
    if let Some(fields) = document.as_object_mut() {
        fields.remove("radial_menu");
        fields.remove("radial_layout");
    }
}

fn merge_preferences(existing: &mut serde_json::Value, current: serde_json::Value) {
    if let (Some(existing), Some(current)) = (existing.as_object_mut(), current.as_object()) {
        for (key, value) in current {
            if let Some(previous) = existing.get_mut(key) {
                merge_preferences(previous, value.clone());
            } else {
                existing.insert(key.clone(), value.clone());
            }
        }
    } else {
        *existing = current;
    }
}

pub fn data_root(args: &[String]) -> Result<PathBuf, String> {
    crate::control::isolated_root(args)
        .map_err(|e| e.to_string())?
        .map_or_else(crate::download::runtime::RuntimeManager::default_root, Ok)
}

pub fn saved_output_directory(root: &Path, args: &[String]) -> Result<Option<PathBuf>, String> {
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
    };
    let path = if value("--instance-root").is_some() {
        root.join("settings.json")
    } else {
        value("--settings-path").unwrap_or_else(|| root.join("ui-settings.json"))
    };
    match std::fs::read(path) {
        Ok(bytes) if bytes.len() <= 1024 * 1024 => {
            #[derive(Deserialize)]
            struct Output {
                output_dir: PathBuf,
            }
            serde_json::from_slice::<Output>(&bytes)
                .map(|v| Some(v.output_dir))
                .map_err(|e| format!("E_SCREEN_OUTPUT_READ: {e}"))
        }
        Ok(_) => Err("E_SCREEN_OUTPUT_READ: settings exceed 1 MiB".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Ok(value("--output").or_else(|| value("--instance-root").map(|r| r.join("output"))))
        }
        Err(e) => Err(format!("E_SCREEN_OUTPUT_READ: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retired_editor_preferences_fall_back_without_changing_other_settings() {
        let root = tempfile::tempdir().unwrap();
        for (mode, layout) in [
            (
                serde_json::json!(true),
                serde_json::json!(["close", "save_as"]),
            ),
            (serde_json::json!(false), serde_json::json!(null)),
            (
                serde_json::json!("unknown"),
                serde_json::json!({"future": 9}),
            ),
        ] {
            let mut expected = Preferences::default();
            expected.selection_pointer = true;
            expected.selection_assist = false;
            expected.selection_help = true;
            expected.recording.fps = 60;
            expected.screenshot_shortcut.chord = None;
            expected
                .extra
                .insert("future".into(), serde_json::json!({"keep": true}));
            let mut raw = serde_json::to_value(&expected).unwrap();
            raw["radial_menu"] = mode;
            raw["radial_layout"] = layout;
            let path = root.path().join("screen-tools.json");
            let original = serde_json::to_vec(&raw).unwrap();
            std::fs::write(&path, &original).unwrap();
            let mut loaded = Preferences::load(root.path()).unwrap();
            assert_eq!(loaded, expected);
            assert_eq!(std::fs::read(&path).unwrap(), original);
            loaded.recording.countdown = 5;
            loaded.persist(root.path()).unwrap();
            let saved: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert!(saved.get("radial_menu").is_none());
            assert!(saved.get("radial_layout").is_none());
            assert_eq!(Preferences::load(root.path()).unwrap(), loaded);
        }
    }

    #[test]
    fn legacy_enablement_and_unknown_fields_survive_recording_preferences() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("screen-tools.json"), r#"{"screenshot_enabled":false,"recording_enabled":true,"future_capture":{"future":"kept"},"unknown":[1,2]}"#).unwrap();
        let mut preferences = Preferences::load(root.path()).unwrap();
        assert!(preferences.capture_enabled());
        preferences.recording.fps = 60;
        preferences.recording.countdown = 5;
        preferences.set_capture_enabled(false);
        preferences.persist(root.path()).unwrap();
        let restored = Preferences::load(root.path()).unwrap();
        assert!(!restored.capture_enabled());
        assert_eq!(restored.recording.fps, 60);
        assert_eq!(restored.extra["future_capture"]["future"], "kept");
        assert_eq!(restored.extra["unknown"], serde_json::json!([1, 2]));
    }
    #[test]
    fn unrelated_selection_save_keeps_mixed_legacy_capture_enabled() {
        for (screenshot_enabled, recording_enabled) in [(false, true), (true, false)] {
            let root = tempfile::tempdir().unwrap();
            std::fs::write(root.path().join("screen-tools.json"), serde_json::json!({ "screenshot_enabled": screenshot_enabled, "recording_enabled": recording_enabled }).to_string()).unwrap();
            let mut preferences = Preferences::load(root.path()).unwrap();
            let shortcut = preferences.screenshot_shortcut.clone();
            assert!(preferences.capture_enabled());
            let selection = SelectionOptions {
                pointer: false,
                assist: true,
                help: true,
            };
            preferences.set_selection_options(selection);
            preferences.persist(root.path()).unwrap();
            let restored = Preferences::load(root.path()).unwrap();
            assert!(
                restored.capture_enabled(),
                "an unrelated save must keep the shared capture entry available"
            );
            assert!(
                restored.screenshot_enabled && restored.recording_enabled,
                "new writes canonicalize both compatibility keys"
            );
            assert_eq!(restored.screenshot_shortcut, shortcut);
            assert_eq!(restored.selection_options(), selection);
        }
    }
    #[test]
    fn unrelated_save_preserves_nested_future_fields_and_clear_replaces_chord() {
        let root = tempfile::tempdir().unwrap();
        let mut raw = serde_json::to_value(Preferences::default()).unwrap();
        raw["recording"]["future_encoder"] = serde_json::json!({"tune":"kept"});
        raw["screenshot_shortcut"]["future_gesture"] = serde_json::json!("kept");
        raw["screenshot_shortcut"]["chord"]["future_keymap"] = serde_json::json!(9);
        std::fs::write(
            root.path().join("screen-tools.json"),
            serde_json::to_vec(&raw).unwrap(),
        )
        .unwrap();
        let mut preferences = Preferences::load(root.path()).unwrap();
        preferences.selection_help = true;
        preferences.persist(root.path()).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.path().join("screen-tools.json")).unwrap())
                .unwrap();
        assert_eq!(saved["recording"]["future_encoder"]["tune"], "kept");
        assert_eq!(saved["screenshot_shortcut"]["future_gesture"], "kept");
        assert_eq!(saved["screenshot_shortcut"]["chord"]["future_keymap"], 9);
        preferences.screenshot_shortcut.chord = None;
        preferences.persist(root.path()).unwrap();
        let cleared: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.path().join("screen-tools.json")).unwrap())
                .unwrap();
        assert!(cleared["screenshot_shortcut"]["chord"].is_null());
        assert_eq!(cleared["screenshot_shortcut"]["future_gesture"], "kept");
    }
    #[test]
    fn expanded_preferences_reject_without_replacing_readable_original() {
        let root = tempfile::tempdir().unwrap();
        let bytes = serde_json::to_vec(
            &serde_json::json!({"selection_assist":false,"future": "x".repeat(16000)}),
        )
        .unwrap();
        assert!(bytes.len() <= 16384);
        let path = root.path().join("screen-tools.json");
        std::fs::write(&path, &bytes).unwrap();
        let mut preferences = Preferences::load(root.path()).unwrap();
        preferences.selection_assist = true;
        assert!(
            preferences
                .persist(root.path())
                .unwrap_err()
                .contains("exceed 16 KiB")
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(!Preferences::load(root.path()).unwrap().selection_assist);
    }
    #[test]
    fn screenshot_pointer_defaults_off_and_saved_values_survive() {
        let root = tempfile::tempdir().unwrap();
        assert!(!SelectionOptions::default().pointer);
        assert!(!Preferences::load(root.path()).unwrap().selection_pointer);
        std::fs::write(root.path().join("screen-tools.json"), b"{}").unwrap();
        let mut preferences = Preferences::load(root.path()).unwrap();
        assert!(!preferences.selection_pointer);
        for pointer in [true, false] {
            preferences.set_selection_options(SelectionOptions {
                pointer,
                ..Default::default()
            });
            preferences.persist(root.path()).unwrap();
            assert_eq!(
                Preferences::load(root.path()).unwrap().selection_pointer,
                pointer
            );
        }
    }
    #[test]
    fn magnifier_defaults_on_and_saved_disable_survives_restart() {
        let root = tempfile::tempdir().unwrap();
        assert!(SelectionOptions::default().assist);
        assert!(Preferences::load(root.path()).unwrap().selection_assist);
        std::fs::write(root.path().join("screen-tools.json"), b"{}").unwrap();
        let mut preferences = Preferences::load(root.path()).unwrap();
        assert!(preferences.selection_assist);
        preferences.selection_assist = false;
        preferences.persist(root.path()).unwrap();
        assert!(!Preferences::load(root.path()).unwrap().selection_assist);
    }
    #[test]
    fn disabled_shortcut_survives_restart() {
        let root = tempfile::tempdir().unwrap();
        let p = Preferences {
            screenshot_shortcut: ShortcutPreference { chord: None },
            ..Default::default()
        };
        p.persist(root.path()).unwrap();
        assert_eq!(Preferences::load(root.path()).unwrap(), p);
        assert!(
            !p.screenshot_shortcut
                .conflicts_with(&ShortcutPreference::default())
        );
    }
    #[test]
    fn rejects_internal_and_existing_shortcut_collisions() {
        let mut p = Preferences::default();
        assert!(
            p.validate(&[
                ShortcutPreference::default(),
                ShortcutPreference::notes_default()
            ])
            .is_ok()
        );
        p.stop_shortcut = p.screenshot_shortcut.clone();
        assert!(p.validate(&[]).is_err());
        p.stop_shortcut = ShortcutPreference::default();
        assert!(p.validate(&[ShortcutPreference::default()]).is_err());
    }
    #[test]
    fn output_preferences_are_available_without_initializing_an_engine() {
        let root = tempfile::tempdir().unwrap();
        let chosen = root.path().join("chosen-output");
        std::fs::write(
            root.path().join("ui-settings.json"),
            serde_json::json!({"output_dir":chosen}).to_string(),
        )
        .unwrap();
        assert_eq!(
            saved_output_directory(root.path(), &[]).unwrap(),
            Some(chosen)
        );
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }
}
