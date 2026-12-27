//! Saved defaults. Persist first; callers publish/acknowledge only after this succeeds.
use super::request::Quality;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    System,
    #[default]
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LanguagePreference {
    #[default]
    System,
    Chinese,
    English,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TrayIconPreference {
    #[default]
    FollowAppearance,
    AmeowBlue,
    Apricot,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DownloadPreferences {
    pub concurrent_downloads: u8,
    pub connections_per_task: u8,
    pub bandwidth_limit_bytes_per_second: Option<u64>,
}
impl Default for DownloadPreferences {
    fn default() -> Self {
        Self { concurrent_downloads: 3, connections_per_task: 4, bandwidth_limit_bytes_per_second: None }
    }
}
impl DownloadPreferences {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=6).contains(&self.concurrent_downloads) {
            return Err("E_SETTINGS_SAVE: Concurrent downloads must be between 1 and 6".into());
        }
        if ![1, 2, 4, 8, 16].contains(&self.connections_per_task) {
            return Err("E_SETTINGS_SAVE: Connections per task must be 1, 2, 4, 8 or 16".into());
        }
        if self.bandwidth_limit_bytes_per_second.is_some_and(|rate| !(100_000..=10_000_000_000).contains(&rate)) {
            return Err("E_SETTINGS_SAVE: Combined download rate must be 0.1 to 10000 MB/s or unlimited".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Settings {
    #[serde(default)]
    pub download: DownloadPreferences,
    #[serde(default)]
    pub encoding: super::encoding::EncodingPreference,
    pub quality: Quality,
    pub output_dir: PathBuf,
    #[serde(default)]
    pub theme: ThemePreference,
    #[serde(default)]
    pub language: LanguagePreference,
    #[serde(default)]
    pub tray_icon: TrayIconPreference,
    #[serde(default)]
    pub cat_appearance: Option<crate::cat_appearance::CatAppearance>,
    #[serde(default)]
    pub shortcut: crate::shortcut::ShortcutPreference,
    #[serde(default = "crate::shortcut::ShortcutPreference::notes_default")]
    pub notes_shortcut: crate::shortcut::ShortcutPreference,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn download_preferences_default_and_preserve_unknown_fields_on_save() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        let defaults = Settings { download: Default::default(), encoding: Default::default(), quality: Quality::Balanced,
            output_dir: root.path().into(), theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(),
            shortcut: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default() };
        let mut original = serde_json::to_value(&defaults).unwrap();
        original.as_object_mut().unwrap().remove("download");
        original["future"] = serde_json::json!({"nested":[1,2,"keep"]});
        fs::write(&path, original.to_string()).unwrap();
        let mut loaded = Settings::load(&path, defaults.clone()).unwrap();
        assert_eq!(loaded.download, DownloadPreferences::default());
        original["download"] = serde_json::json!({"future_transport": {"keep":true}});
        fs::write(&path, original.to_string()).unwrap();
        loaded.download = DownloadPreferences { concurrent_downloads: 5, connections_per_task: 16,
            bandwidth_limit_bytes_per_second: Some(1_300_000) };
        loaded.persist(&path).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(value["future"], original["future"]);
        assert_eq!(value["download"]["future_transport"], original["download"]["future_transport"]);
        assert_eq!(Settings::load(&path, defaults).unwrap().download, loaded.download);
    }
    #[test]
    fn encoding_preferences_survive_reload_and_old_defaults_are_automatic() {
        use crate::download::encoding::EncodingPreference;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        let defaults = Settings { download: Default::default(), encoding: EncodingPreference::Cpu, quality: Quality::Balanced, output_dir: root.path().into(),
            theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default() };
        fs::write(&path, serde_json::json!({"quality":"Balanced","output_dir":root.path()}).to_string()).unwrap();
        assert_eq!(Settings::load(&path, defaults.clone()).unwrap().encoding, EncodingPreference::Auto);
        for encoding in [EncodingPreference::Hardware, EncodingPreference::Cpu, EncodingPreference::Auto] {
            let saved = Settings { encoding, ..defaults.clone() }.persist(&path).unwrap();
            assert_eq!(Settings::load(&path, defaults.clone()).unwrap(), saved);
        }
    }
    #[test]
    fn old_settings_default_preferences_and_new_preferences_round_trip() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        let defaults = Settings { download: Default::default(), encoding: Default::default(), quality: Quality::Saver, output_dir: root.path().into(), theme: ThemePreference::Dark, language: LanguagePreference::English, tray_icon: TrayIconPreference::Apricot, cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default() };
        fs::write(&path, serde_json::json!({"quality": "Balanced", "output_dir": root.path()}).to_string()).unwrap();
        let old = Settings::load(&path, defaults).unwrap();
        assert_eq!(old.theme, ThemePreference::Light);
        assert_eq!(old.language, LanguagePreference::System);
        assert_eq!(old.tray_icon, TrayIconPreference::FollowAppearance);
        assert_eq!(old.shortcut, crate::shortcut::ShortcutPreference::default());
        let changed = Settings { theme: ThemePreference::Dark, language: LanguagePreference::Chinese, ..old };
        let saved = changed.persist(&path).unwrap();
        assert_eq!(Settings::load(&path, changed).unwrap(), saved);
        let json: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(json["theme"], "dark");
        assert_eq!(json["language"], "chinese");
    }
    #[test]
    fn tray_icon_preferences_round_trip() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        for (tray_icon, encoded) in [
            (TrayIconPreference::FollowAppearance, "follow_appearance"),
            (TrayIconPreference::AmeowBlue, "ameow_blue"),
            (TrayIconPreference::Apricot, "apricot"),
        ] {
            let settings = Settings { download: Default::default(), encoding: Default::default(), quality: Quality::Balanced, output_dir: root.path().into(), theme: Default::default(), language: Default::default(), tray_icon, cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default() };
            let saved = settings.persist(&path).unwrap();
            assert_eq!(Settings::load(&path, settings).unwrap(), saved);
            let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(json["tray_icon"], encoded);
        }
    }
    #[test]
    fn acknowledged_canonical_directory_can_be_saved_again_for_quality_change() {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("output");
        fs::create_dir(&output).unwrap();
        let path = root.path().join("settings.json");
        let first = Settings { download: Default::default(), encoding: Default::default(), quality: Quality::Balanced, output_dir: output , theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default()}.persist(&path).unwrap();
        let next = Settings { quality: Quality::Saver, ..first };
        let saved = next.persist(&path).unwrap();
        assert_eq!(saved.quality, Quality::Saver);
        assert_eq!(Settings::load(&path, next).unwrap(), saved);
        assert_eq!(fs::read_dir(&saved.output_dir).unwrap().count(), 0);
    }
    #[test]
    fn directory_validation_keeps_acknowledged_defaults_and_removes_probe() {
        let root=tempfile::tempdir().unwrap();let output=root.path().join("output");fs::create_dir(&output).unwrap();
        let path=root.path().join("settings.json");
        let saved=Settings{ download: Default::default(), encoding: Default::default(),quality:Quality::Balanced,output_dir:output.clone(), theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default()}.persist(&path).unwrap();
        assert_eq!(fs::read_dir(&output).unwrap().count(),0);
        let before=fs::read(&path).unwrap();let file=root.path().join("file.txt");fs::write(&file,b"ordinary").unwrap();
        for candidate in [file,root.path().join("missing")] {
            assert!(Settings{ download: Default::default(), encoding: Default::default(),quality:Quality::Saver,output_dir:candidate, theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default()}.persist(&path).is_err());
            assert_eq!(fs::read(&path).unwrap(),before);
            assert_eq!(Settings::load(&path,saved.clone()).unwrap(),saved);
        }
        assert_eq!(fs::read_dir(&output).unwrap().count(),0);
    }
}

impl Settings {
    pub fn appearance(&self) -> crate::cat_appearance::CatAppearance {
        self.cat_appearance.unwrap_or_else(|| crate::cat_appearance::CatAppearance::from_tray(self.tray_icon))
    }

    pub fn select_appearance(&mut self, appearance: crate::cat_appearance::CatAppearance) {
        self.cat_appearance = Some(appearance);
        self.tray_icon = appearance.tray_icon();
    }

    pub fn load(path: &Path, defaults: Self) -> Result<Self, String> {
        let mut settings = Self::read_saved(path)?.unwrap_or(defaults);
        let appearance = settings.cat_appearance.unwrap_or_else(|| {
            if settings.tray_icon != TrayIconPreference::FollowAppearance {
                return crate::cat_appearance::CatAppearance::from_tray(settings.tray_icon);
            }
            path.parent().and_then(|root| crate::desktop_preferences::Preferences::load(root).ok())
                .and_then(|desktop| match desktop.cat {
                    crate::desktop_preferences::Cat::Milk => Some(crate::cat_appearance::CatAppearance::Milk),
                    crate::desktop_preferences::Cat::Ginger => Some(crate::cat_appearance::CatAppearance::Ginger),
                    // Old saves wrote Soot even when no cat had been chosen.
                    crate::desktop_preferences::Cat::Soot => None,
                }).unwrap_or_default()
        });
        settings.select_appearance(appearance);
        settings.download.validate().map_err(|_| "E_SETTINGS_READ: Invalid download preferences".to_owned())?;
        Ok(settings)
    }

    fn read_saved(path: &Path) -> Result<Option<Self>, String> {
        super::runtime::check_data_location(path)?;
        match fs::read(path) {
            Ok(bytes) if bytes.len() <= 16_384 => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|_| "E_SETTINGS_READ: Saved defaults are invalid".into()),
            Ok(_) => Err("E_SETTINGS_READ: Saved defaults exceed size limit".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err("E_SETTINGS_READ: Cannot read saved defaults".into()),
        }
    }
    pub fn persist(&self, path: &Path) -> Result<Self, String> {
        super::runtime::check_data_location(path)?;
        let output_dir = self
            .output_dir
            .canonicalize()
            .map_err(|_| "E_SETTINGS_SAVE: Choose an existing output directory")?;
        super::runtime::check_data_location(&output_dir)?;
        if !output_dir.is_dir() {
            return Err("E_SETTINGS_SAVE: Output must be a directory".into());
        }
        // Runs on the existing settings command owner, before publication/acknowledgement.
        let mut probe = tempfile::Builder::new().prefix(".ameow-write-probe-")
            .tempfile_in(&output_dir)
            .map_err(|_| "E_SETTINGS_SAVE: Output directory is not writable")?;
        probe.write_all(b"").and_then(|_| probe.as_file().sync_all())
            .map_err(|_| "E_SETTINGS_SAVE: Cannot write to output directory")?;
        probe.close().map_err(|_| "E_SETTINGS_SAVE: Cannot finish output directory check")?;
        let saved = Self {
            download: self.download,
            encoding: self.encoding,
            quality: self.quality,
            output_dir,
            theme: self.theme,
            language: self.language,
            tray_icon: self.tray_icon, cat_appearance: self.cat_appearance,
            shortcut: self.shortcut.clone(),
            notes_shortcut: self.notes_shortcut.clone(),
        };
        saved.persist_preferences(path)
    }

    pub(super) fn persist_preferences(&self, path: &Path) -> Result<Self, String> {
        let mut normalized = self.clone();
        if normalized.cat_appearance.is_none() {
            let previous = Self::read_saved(path)?;
            let appearance = previous.filter(|saved| saved.tray_icon == self.tray_icon)
                .and_then(|saved| saved.cat_appearance).unwrap_or_else(|| self.appearance());
            normalized.select_appearance(appearance);
        } else {
            normalized.select_appearance(normalized.appearance());
        }
        normalized.write_preferences(path)
    }

    fn write_preferences(&self, path: &Path) -> Result<Self, String> {
        self.download.validate()?;
        self.shortcut.validate().map_err(|_| "E_SETTINGS_SAVE: Invalid summon shortcut".to_owned())?;
        self.notes_shortcut.validate().map_err(|_| "E_SETTINGS_SAVE: Invalid Notes shortcut".to_owned())?;
        if self.shortcut.conflicts_with(&self.notes_shortcut) {
            let unchanged = Self::read_saved(path).ok().flatten().is_some_and(|saved| {
                self.shortcut.conflicts_with(&saved.shortcut)
                    && self.notes_shortcut.conflicts_with(&saved.notes_shortcut)
            });
            if !unchanged {
                return Err("E_SETTINGS_SAVE: Summon and Notes shortcuts must be different".into());
            }
        }
        super::runtime::check_data_location(path)?;
        let parent = path
            .parent()
            .ok_or("E_SETTINGS_SAVE: Missing settings directory")?;
        fs::create_dir_all(parent)
            .map_err(|_| "E_SETTINGS_SAVE: Cannot create settings directory")?;
        let mut file = tempfile::NamedTempFile::new_in(parent)
            .map_err(|_| "E_SETTINGS_SAVE: Cannot stage saved defaults")?;
        let mut value = match fs::read(path) {
            Ok(bytes) if bytes.len() <= 16_384 => serde_json::from_slice::<serde_json::Value>(&bytes)
                .map_err(|_| "E_SETTINGS_SAVE: Cannot preserve saved defaults")?,
            Ok(_) => return Err("E_SETTINGS_SAVE: Saved defaults exceed size limit".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
            Err(_) => return Err("E_SETTINGS_SAVE: Cannot preserve saved defaults".into()),
        };
        if !value.is_object() { return Err("E_SETTINGS_SAVE: Cannot preserve saved defaults".into()); }
        merge_preferences(&mut value, serde_json::to_value(self)
            .map_err(|_| "E_SETTINGS_SAVE: Cannot encode defaults")?);
        let bytes = serde_json::to_vec_pretty(&value)
            .map_err(|_| "E_SETTINGS_SAVE: Cannot encode defaults")?;
        if bytes.len() > 16_384 { return Err("E_SETTINGS_SAVE: Saved defaults exceed size limit".into()); }
        file.write_all(&bytes)
            .and_then(|_| file.as_file().sync_all())
            .map_err(|_| "E_SETTINGS_SAVE: Cannot write saved defaults")?;
        // tempfile uses atomic same-directory replacement on Windows. Never remove old settings first.
        file.persist(path)
            .map_err(|_| "E_SETTINGS_SAVE: Cannot replace saved defaults")?;
        Ok(self.clone())
    }
}

fn merge_preferences(saved: &mut serde_json::Value, current: serde_json::Value) {
    match (saved, current) {
        (serde_json::Value::Object(saved), serde_json::Value::Object(current)) => {
            for (key, value) in current {
                merge_preferences(saved.entry(key).or_insert(serde_json::Value::Null), value);
            }
        }
        (saved, current) => *saved = current,
    }
}

#[cfg(test)]
mod appearance_tests {
    use super::*;
    use crate::cat_appearance::CatAppearance as Appearance;

    fn defaults(root: &Path) -> Settings {
        Settings { download: Default::default(), encoding: Default::default(), quality: Quality::Balanced,
            output_dir: root.into(), theme: Default::default(), language: Default::default(),
            tray_icon: Default::default(), cat_appearance: None, shortcut: Default::default(),
            notes_shortcut: crate::shortcut::ShortcutPreference::notes_default() }
    }

    #[test]
    fn appearance_migration_has_deterministic_cross_file_precedence() {
        for saved_settings in [false, true] {
            for tray in [TrayIconPreference::FollowAppearance, TrayIconPreference::AmeowBlue, TrayIconPreference::Apricot] {
                if !saved_settings && tray != TrayIconPreference::FollowAppearance { continue; }
                for desktop in [None, Some(0), Some(1), Some(2)] {
                    for canonical in std::iter::once(None).chain(Appearance::ALL.map(Some)) {
                        if !saved_settings && canonical.is_some() { continue; }
                        let root = tempfile::tempdir().unwrap();
                        let path = root.path().join("settings.json");
                        let legacy_path = root.path().join("desktop-preferences.json");
                        let legacy = desktop.map(|cat| serde_json::json!({"cat":cat,"future":{"preserve":true}}).to_string());
                        if let Some(value) = &legacy { fs::write(&legacy_path, value).unwrap(); }
                        if saved_settings {
                            let mut old = serde_json::to_value(defaults(root.path())).unwrap();
                            old["tray_icon"] = serde_json::to_value(tray).unwrap();
                            old["cat_appearance"] = serde_json::to_value(canonical).unwrap();
                            fs::write(&path, old.to_string()).unwrap();
                        }
                        let expected = canonical.unwrap_or_else(|| match tray {
                            TrayIconPreference::AmeowBlue => Appearance::AmeowBlue,
                            TrayIconPreference::Apricot => Appearance::Apricot,
                            TrayIconPreference::FollowAppearance => match desktop { Some(0) => Appearance::Milk, Some(1) => Appearance::Ginger, _ => Appearance::Classic },
                        });
                        let loaded = Settings::load(&path, defaults(root.path())).unwrap();
                        assert_eq!(loaded.appearance(), expected, "settings={saved_settings}, tray={tray:?}, desktop={desktop:?}, canonical={canonical:?}");
                        assert_eq!(loaded.tray_icon, expected.tray_icon());
                        assert_eq!(fs::read_to_string(&legacy_path).ok(), legacy);
                        let saved = loaded.persist(&path).unwrap();
                        assert_eq!(Settings::load(&path, defaults(root.path())).unwrap(), saved);
                        assert_eq!(fs::read_to_string(&legacy_path).ok(), legacy);
                    }
                }
            }
        }
    }

    #[test]
    fn six_appearances_save_reload_and_keep_legacy_clients_readable() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        for appearance in Appearance::ALL {
            let mut settings = defaults(root.path());
            settings.select_appearance(appearance);
            let saved = settings.persist(&path).unwrap();
            assert_eq!(Settings::load(&path, defaults(root.path())).unwrap(), saved);
            let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(value["cat_appearance"], serde_json::to_value(appearance).unwrap());
            assert_eq!(serde_json::from_value::<TrayIconPreference>(value["tray_icon"].clone()).unwrap(), appearance.tray_icon());
            // A legacy payload has no canonical field and changes an unrelated preference.
            let mut old_payload = value;
            old_payload.as_object_mut().unwrap().remove("cat_appearance");
            old_payload["quality"] = serde_json::json!("Saver");
            let old: Settings = serde_json::from_value(old_payload).unwrap();
            assert_eq!(old.persist(&path).unwrap().appearance(), appearance);
        }
    }
    #[test]
    fn missing_and_default_legacy_files_do_not_imply_an_explicit_soot_choice() {
        let root = tempfile::tempdir().unwrap();
        let settings = root.path().join("settings.json");
        let desktop = root.path().join("desktop-preferences.json");
        assert_eq!(Settings::load(&settings, defaults(root.path())).unwrap().appearance(), Appearance::Classic);
        for value in [serde_json::json!({}), serde_json::json!({"cat":2})] {
            fs::write(&desktop, value.to_string()).unwrap();
            assert_eq!(Settings::load(&settings, defaults(root.path())).unwrap().appearance(), Appearance::Classic);
            let mut legacy = serde_json::to_value(defaults(root.path())).unwrap();
            legacy.as_object_mut().unwrap().remove("cat_appearance");
            fs::write(&settings, legacy.to_string()).unwrap();
            assert_eq!(Settings::load(&settings, defaults(root.path())).unwrap().appearance(), Appearance::Classic);
        }
    }

    #[test]
    fn explicit_legacy_tray_change_and_new_choice_preserve_unknown_fields() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        let mut value = serde_json::to_value(defaults(root.path())).unwrap();
        value["cat_appearance"] = serde_json::json!("soot");
        value["future"] = serde_json::json!({"nested":["keep",1]});
        value["download"]["future_download"] = serde_json::json!({"keep":true});
        fs::write(&path, value.to_string()).unwrap();
        let mut old: Settings = serde_json::from_value(value.clone()).unwrap();
        old.cat_appearance = None;
        old.tray_icon = TrayIconPreference::AmeowBlue;
        assert_eq!(old.persist(&path).unwrap().appearance(), Appearance::AmeowBlue);
        let mut settings = Settings::load(&path, defaults(root.path())).unwrap();
        settings.select_appearance(Appearance::Classic);
        assert_eq!(settings.persist(&path).unwrap().appearance(), Appearance::Classic);
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["future"], value["future"]);
        assert_eq!(saved["download"]["future_download"], value["download"]["future_download"]);
    }
}

#[cfg(test)]
mod shortcut_tests {
    use super::*;
    #[test]
    fn missing_shortcut_uses_control_shift_f_but_saved_empty_survives_restart() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        let defaults = Settings { download: Default::default(), encoding: Default::default(), quality: Quality::Balanced, output_dir: root.path().into(),
            theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default() };
        fs::write(&path, serde_json::json!({"quality":"Balanced","output_dir":root.path()}).to_string()).unwrap();
        let loaded = Settings::load(&path, defaults.clone()).unwrap();
        assert_eq!(loaded.shortcut.chord.as_ref().unwrap().accessible_label(), "Control+Shift+F");
        assert_eq!(loaded.notes_shortcut, crate::shortcut::ShortcutPreference::notes_default());
        let mut previous = crate::shortcut::ShortcutPreference::default();
        previous.chord.as_mut().unwrap().alt = true;
        fs::write(&path, serde_json::json!({"quality":"Balanced","output_dir":root.path(),"shortcut":previous}).to_string()).unwrap();
        let legacy = Settings::load(&path, defaults.clone()).unwrap();
        assert_eq!(legacy.shortcut, previous);
        assert_eq!(legacy.notes_shortcut, crate::shortcut::ShortcutPreference::notes_default());
        let cleared = Settings { shortcut: crate::shortcut::ShortcutPreference { chord: None }, ..defaults.clone() };
        let saved = cleared.persist(&path).unwrap();
        assert!(saved.shortcut.chord.is_none());
        assert!(Settings::load(&path, defaults).unwrap().shortcut.chord.is_none());
        let json: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert!(json["shortcut"]["chord"].is_null());
        assert!(json["shortcut"].get("enabled").is_none());
    }

    #[test]
    fn notes_disabled_and_custom_choices_survive_restart_and_unrelated_saves() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        let defaults = Settings { download: Default::default(), encoding: Default::default(), quality: Quality::Balanced, output_dir: root.path().into(),
            theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(),
            shortcut: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default() };
        let mut custom = crate::shortcut::ShortcutPreference::notes_default();
        let chord = custom.chord.as_mut().unwrap();
        chord.alt = !chord.alt;
        for notes_shortcut in [crate::shortcut::ShortcutPreference { chord: None }, custom] {
            let saved = Settings { notes_shortcut: notes_shortcut.clone(), ..defaults.clone() }.persist(&path).unwrap();
            let loaded = Settings::load(&path, defaults.clone()).unwrap();
            assert_eq!(loaded, saved);
            let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(json["notes_shortcut"], serde_json::to_value(&notes_shortcut).unwrap());
            let changed = Settings { quality: Quality::Saver, ..loaded }.persist(&path).unwrap();
            let changed = Settings { theme: ThemePreference::Dark, language: LanguagePreference::Chinese, ..changed }
                .persist_preferences(&path).unwrap();
            let restarted = Settings::load(&path, defaults.clone()).unwrap();
            assert_eq!(restarted, changed);
            assert_eq!(restarted.notes_shortcut, notes_shortcut);
            assert_eq!(restarted.shortcut, defaults.shortcut);
        }
    }

    #[test]
    fn duplicate_or_invalid_notes_shortcuts_leave_saved_settings_unchanged() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        let saved = Settings { download: Default::default(), encoding: Default::default(), quality: Quality::Balanced, output_dir: root.path().into(),
            theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(),
            shortcut: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default() }
            .persist(&path).unwrap();
        let before = fs::read(&path).unwrap();
        let mut invalid = saved.notes_shortcut.clone();
        invalid.chord.as_mut().unwrap().key = "escape".into();
        for (candidate, reason) in [
            (Settings { notes_shortcut: saved.shortcut.clone(), ..saved.clone() }, "must be different"),
            (Settings { shortcut: saved.notes_shortcut.clone(), ..saved.clone() }, "must be different"),
            (Settings { notes_shortcut: invalid, ..saved.clone() }, "Invalid Notes shortcut"),
        ] {
            assert!(candidate.persist_preferences(&path).unwrap_err().contains(reason));
            assert!(candidate.persist(&path).unwrap_err().contains(reason));
            assert_eq!(fs::read(&path).unwrap(), before);
            assert_eq!(Settings::load(&path, saved.clone()).unwrap(), saved);
        }
    }

    #[test]
    fn legacy_conflicting_shortcuts_do_not_block_unrelated_settings() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        let defaults = Settings { download: Default::default(), encoding: Default::default(), quality: Quality::Balanced, output_dir: root.path().into(),
            theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(),
            shortcut: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default() };
        let original = crate::shortcut::ShortcutPreference::notes_default();
        let legacy = serde_json::json!({"quality":"Balanced","output_dir":root.path(),"shortcut":original});
        assert!(legacy.get("notes_shortcut").is_none());
        fs::write(&path, legacy.to_string()).unwrap();
        let loaded = Settings::load(&path, defaults).unwrap();
        assert_eq!(loaded.shortcut, original);
        assert!(loaded.shortcut.conflicts_with(&loaded.notes_shortcut));
        let missing = root.path().join("missing.json");
        assert!(loaded.persist_preferences(&missing).is_err());
        assert!(!missing.exists());
        let changed = Settings { quality: Quality::Saver, ..loaded }.persist(&path).unwrap();
        let changed = Settings { theme: ThemePreference::Dark, ..changed }.persist_preferences(&path).unwrap();
        let restarted = Settings::load(&path, changed.clone()).unwrap();
        assert_eq!(restarted, changed);
        assert_eq!(restarted.shortcut, original);
        assert_eq!(restarted.notes_shortcut, original);
        let before = fs::read(&path).unwrap();
        let new_conflict = Settings { shortcut: Default::default(), notes_shortcut: Default::default(), ..changed.clone() };
        assert!(new_conflict.persist_preferences(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        let resolved = Settings { notes_shortcut: crate::shortcut::ShortcutPreference { chord: None }, ..changed.clone() }
            .persist_preferences(&path).unwrap();
        let before = fs::read(&path).unwrap();
        assert!(changed.persist_preferences(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(Settings::load(&path, resolved.clone()).unwrap(), resolved);
    }
}
