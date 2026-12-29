use super::{
    Result,
    model::Envelope,
    store::{Store, atomic_write},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReadingFont {
    #[default]
    System,
    Monospace,
    Serif,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LineSpacing {
    Compact,
    #[default]
    Standard,
    Relaxed,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Retention {
    #[default]
    Manual,
    Days7,
    Days30,
    Days90,
}
impl Retention {
    pub fn days(self) -> Option<u64> {
        match self {
            Self::Manual => None,
            Self::Days7 => Some(7),
            Self::Days30 => Some(30),
            Self::Days90 => Some(90),
        }
    }
    pub fn expired(self, note: &Envelope, at: u64) -> bool {
        self.days()
            .zip(note.deleted_at)
            .is_some_and(|(days, deleted)| at.saturating_sub(deleted) >= days * 86_400_000)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortOrder {
    #[default]
    Modified,
    Created,
    Title,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub font_size: u8,
    pub reading_font: ReadingFont,
    pub line_spacing: LineSpacing,
    pub auto_height: bool,
    pub hide_during_capture: bool,
    pub retention: Retention,
    pub sort_order: SortOrder,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            font_size: 15,
            reading_font: ReadingFont::System,
            line_spacing: LineSpacing::Standard,
            auto_height: false,
            hide_during_capture: true,
            retention: Retention::Manual,
            sort_order: SortOrder::Modified,
            extra: BTreeMap::new(),
        }
    }
}
impl Preferences {
    pub const FONT_SIZES: [u8; 4] = [13, 15, 17, 19];

    pub fn validate(&self) -> Result<()> {
        if !Self::FONT_SIZES.contains(&self.font_size) {
            return Err("Invalid Notes font size".into());
        }
        Ok(())
    }
    pub fn line_height(&self) -> f32 {
        f32::from(self.font_size)
            * match self.line_spacing {
                LineSpacing::Compact => 1.3,
                LineSpacing::Standard => 1.5,
                LineSpacing::Relaxed => 1.8,
            }
    }
}
#[cfg(test)]
thread_local! {
    static PREFERENCE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
impl Store {
    pub fn preferences(&self) -> Result<Preferences> {
        #[cfg(test)]
        PREFERENCE_READS.set(PREFERENCE_READS.get() + 1);
        let path = self.root.join("preferences.json");
        match fs::read(&path) {
            Ok(bytes) if bytes.len() <= 65_536 => {
                let value: Preferences = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("读取便签偏好失败 / Read Notes preferences: {e}"))?;
                value.validate()?;
                Ok(value)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Preferences::default()),
            _ => Err(
                "无法读取便签偏好，原文件已保留 / Cannot read Notes preferences; original retained"
                    .into(),
            ),
        }
    }
    pub fn update_preferences(&self, change: impl FnOnce(&mut Preferences)) -> Result<Preferences> {
        let mut current = self.preferences()?;
        let previous_extra = current.extra.clone();
        change(&mut current);
        current.validate()?;
        for (key, extra) in previous_extra {
            current.extra.entry(key).or_insert(extra);
        }
        let bytes = serde_json::to_vec_pretty(&current).map_err(|e| e.to_string())?;
        if bytes.len() > 65_536 {
            return Err("Notes preferences exceed storage capacity".into());
        }
        atomic_write(&self.root.join("preferences.json"), &bytes)?;
        Ok(current)
    }
    pub fn cycle_sort_order(&self) -> Result<Preferences> {
        self.update_preferences(|current| {
            current.sort_order = match current.sort_order {
                SortOrder::Modified => SortOrder::Created,
                SortOrder::Created => SortOrder::Title,
                SortOrder::Title => SortOrder::Modified,
            };
        })
    }
    pub fn save_preferences(&self, value: &Preferences) -> Result<()> {
        self.update_preferences(|current| current.clone_from(value)).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sorting_preserves_settings_saved_since_the_window_was_loaded() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let stale = store.preferences().unwrap();
        let mut current = stale.clone();
        current.font_size = 19;
        current.auto_height = true;
        store.save_preferences(&current).unwrap();
        PREFERENCE_READS.set(0);
        let saved = store.cycle_sort_order().unwrap();
        assert_eq!(PREFERENCE_READS.get(), 1);
        current.sort_order = SortOrder::Created;
        assert_eq!(saved, current);
        assert_eq!(store.preferences().unwrap(), current);
        assert_eq!(
            store.cycle_sort_order().unwrap().sort_order,
            SortOrder::Title
        );
        assert_eq!(
            store.cycle_sort_order().unwrap().sort_order,
            SortOrder::Modified
        );
        let path = store.root.join("preferences.json");
        fs::write(&path, b"truncated").unwrap();
        assert!(store.cycle_sort_order().is_err());
        assert_eq!(fs::read(path).unwrap(), b"truncated");
    }

    #[test]
    fn old_workspace_and_documents_keep_their_defaults_and_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let note = Envelope::blank();
        store.save(&note).unwrap();
        let path = store.note_dir(&note.note_id).unwrap().join("note.json");
        let before = fs::read(&path).unwrap();
        let value = store.preferences().unwrap();
        assert_eq!(value, Preferences::default());
        assert!(!value.auto_height);
        assert!(value.hide_during_capture);
        assert_eq!(value.retention, Retention::Manual);
        store
            .save_preferences(&Preferences {
                font_size: 19,
                reading_font: ReadingFont::Serif,
                line_spacing: LineSpacing::Relaxed,
                ..value
            })
            .unwrap();
        assert_eq!(store.preferences().unwrap().font_size, 19);
        assert_eq!(fs::read(path).unwrap(), before);
    }
    #[test]
    fn unknown_fields_survive_and_invalid_preferences_are_never_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        fs::create_dir_all(&store.root).unwrap();
        let path = store.root.join("preferences.json");
        for legacy in [true, false] {
            let original = serde_json::json!({
                "translucent": legacy, "fontSize": 17, "future": { "value": 42 }
            });
            let bytes = serde_json::to_vec(&original).unwrap();
            fs::write(&path, &bytes).unwrap();
            let mut reading = store.preferences().unwrap();
            assert_eq!(reading.font_size, 17);
            assert_eq!(fs::read(&path).unwrap(), bytes);
            reading.auto_height = true;
            store.save_preferences(&reading).unwrap();
            let saved = store.preferences().unwrap();
            assert!(saved.auto_height);
            assert_eq!(saved.extra["translucent"], legacy);
            assert_eq!(saved.extra["future"]["value"], 42);
            PREFERENCE_READS.set(0);
            let changed = store.update_preferences(|prefs| *prefs = Preferences::default()).unwrap();
            assert_eq!(PREFERENCE_READS.get(), 1);
            assert_eq!(changed.extra, saved.extra);
            assert_eq!(store.preferences().unwrap(), changed);
        }
        let invalid = br#"{"fontSize":200}"#;
        fs::write(&path, invalid).unwrap();
        assert!(store.save_preferences(&Preferences::default()).is_err());
        assert_eq!(fs::read(path).unwrap(), invalid);
    }
    #[test]
    fn font_sizes_round_trip_without_losing_legacy_fields_or_overwriting_on_error() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        fs::create_dir_all(&store.root).unwrap();
        let path = store.root.join("preferences.json");
        fs::write(&path, br#"{"future":42}"#).unwrap();
        let mut prefs = store.preferences().unwrap();
        assert_eq!(prefs.font_size, 15);
        for size in [13, 15, 17, 19] {
            prefs.font_size = size;
            store.save_preferences(&prefs).unwrap();
            let reopened = Store::new(tmp.path()).preferences().unwrap();
            assert_eq!(reopened.font_size, size);
            assert_eq!(reopened.extra["future"], 42);
        }
        let before = fs::read(&path).unwrap();
        for size in [0, 12, 14, 16, 18, 20, u8::MAX] {
            prefs.font_size = size;
            assert!(store.save_preferences(&prefs).is_err());
            assert_eq!(fs::read(&path).unwrap(), before);
        }
    }
    #[test]
    fn retention_uses_delete_age_and_manual_never_expires() {
        let mut note = Envelope::blank();
        note.deleted_at = Some(1000);
        let week = 7 * 86_400_000;
        assert!(!Retention::Days7.expired(&note, 1000 + week - 1));
        assert!(Retention::Days7.expired(&note, 1000 + week));
        assert!(!Retention::Manual.expired(&note, u64::MAX));
        note.deleted_at = None;
        assert!(!Retention::Days7.expired(&note, u64::MAX));
    }
}
