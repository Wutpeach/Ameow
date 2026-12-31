use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Write, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Screenshot,
    Notes,
    Recording,
}
impl Tool {
    pub const ALL: [Self; 3] = [Self::Screenshot, Self::Notes, Self::Recording];
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
#[repr(u8)]
pub enum Cat {
    Milk = 0,
    Ginger = 1,
    #[default]
    Soot = 2,
}
impl Cat {
    pub const ALL: [Self; 3] = [Self::Milk, Self::Ginger, Self::Soot];
}
impl From<Cat> for u8 {
    fn from(cat: Cat) -> Self {
        cat as u8
    }
}
impl TryFrom<u8> for Cat {
    type Error = &'static str;
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Milk),
            1 => Ok(Self::Ginger),
            2 => Ok(Self::Soot),
            _ => Err("cat must be 0 (Milk), 1 (Ginger), or 2 (Soot)"),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Preferences {
    pub reduced_motion: bool,
    pub classic_when_collapsed: bool,
    pub corner_tools: Vec<Tool>,
    pub cat: Cat,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            reduced_motion: false,
            classic_when_collapsed: false,
            corner_tools: vec![Tool::Screenshot, Tool::Notes],
            cat: Cat::default(),
            extra: BTreeMap::new(),
        }
    }
}
impl<'de> Deserialize<'de> for Preferences {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Stored {
            reduced_motion: bool,
            classic_when_collapsed: bool,
            corner_tools: Option<Vec<Tool>>,
            cat: Cat,
            toolbar: Option<serde_json::Value>,
            #[serde(flatten)]
            extra: BTreeMap<String, serde_json::Value>,
        }
        let stored = Stored::deserialize(deserializer)?;
        let result = Self {
            reduced_motion: stored.reduced_motion,
            classic_when_collapsed: stored.classic_when_collapsed,
            corner_tools: stored
                .corner_tools
                .unwrap_or_else(|| legacy_corner_tools(stored.toolbar)),
            cat: stored.cat,
            extra: stored.extra,
        };
        result.validate().map_err(serde::de::Error::custom)?;
        Ok(result)
    }
}

fn legacy_corner_tools(toolbar: Option<serde_json::Value>) -> Vec<Tool> {
    let defaults = || Preferences::default().corner_tools;
    let Some(serde_json::Value::Array(entries)) = toolbar else {
        return defaults();
    };
    let legacy_default = ["folder", "screenshot", "recording", "notes", "settings"];
    if entries.len() == legacy_default.len()
        && entries.iter().zip(legacy_default).all(|(entry, tool)| {
            entry.get("tool").and_then(serde_json::Value::as_str) == Some(tool)
                && entry.get("visible").and_then(serde_json::Value::as_bool) == Some(true)
        })
    {
        return defaults();
    }
    let mut tools = Vec::new();
    for entry in entries {
        let (Some(tool), Some(visible)) = (
            entry.get("tool").and_then(serde_json::Value::as_str),
            entry.get("visible").and_then(serde_json::Value::as_bool),
        ) else {
            return defaults();
        };
        let tool = match tool {
            "screenshot" => Tool::Screenshot,
            "notes" => Tool::Notes,
            "recording" => Tool::Recording,
            _ => continue,
        };
        if visible && !tools.contains(&tool) {
            tools.push(tool);
        }
    }
    if let Some(index) = tools.iter().position(|tool| *tool == Tool::Recording) {
        tools.remove(index);
        tools.push(Tool::Recording);
    }
    tools
}
impl Preferences {
    pub fn compact_appearance(
        &self,
        selected: crate::cat_appearance::CatAppearance,
    ) -> crate::cat_appearance::CatAppearance {
        if self.classic_when_collapsed {
            crate::cat_appearance::CatAppearance::Classic
        } else {
            selected
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.corner_tools.len() > Tool::ALL.len()
            || self.corner_tools.iter().enumerate().any(|(index, tool)| {
                self.corner_tools[..index].contains(tool)
                    || (*tool == Tool::Recording && index + 1 != self.corner_tools.len())
            })
        {
            return Err(
                "E_DESKTOP_SETTINGS: corner tools must be unique, with recording last".into(),
            );
        }
        Ok(())
    }
    pub fn visible_tools(&self) -> Vec<Tool> {
        self.corner_tools.clone()
    }
    pub fn set_tool_visible(&mut self, tool: Tool, visible: bool) {
        if self.corner_tools.contains(&tool) == visible {
            return;
        }
        self.corner_tools.retain(|entry| *entry != tool);
        if visible {
            let index = if tool == Tool::Recording {
                self.corner_tools.len()
            } else {
                self.corner_tools
                    .iter()
                    .position(|entry| *entry == Tool::Recording)
                    .unwrap_or(self.corner_tools.len())
            };
            self.corner_tools.insert(index, tool);
        }
    }
    pub fn load(root: &Path) -> Result<Self, String> {
        match std::fs::read(root.join("desktop-preferences.json")) {
            Ok(bytes) if bytes.len() <= 64 * 1024 => {
                let result: Self = serde_json::from_slice(&bytes)
                    .map_err(|error| format!("E_DESKTOP_SETTINGS_READ: {error}"))?;
                result.validate()?;
                Ok(result)
            }
            Ok(_) => Err("E_DESKTOP_SETTINGS_READ: preferences exceed 64 KiB".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("E_DESKTOP_SETTINGS_READ: {error}")),
        }
    }
    pub fn persist(&self, root: &Path) -> Result<(), String> {
        self.validate()?;
        std::fs::create_dir_all(root)
            .map_err(|error| format!("E_DESKTOP_SETTINGS_SAVE: {error}"))?;
        let mut file = tempfile::NamedTempFile::new_in(root)
            .map_err(|error| format!("E_DESKTOP_SETTINGS_SAVE: {error}"))?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        if bytes.len() > 64 * 1024 {
            return Err("E_DESKTOP_SETTINGS_SAVE: preferences exceed 64 KiB".into());
        }
        file.write_all(&bytes)
            .and_then(|()| file.as_file().sync_all())
            .map_err(|error| format!("E_DESKTOP_SETTINGS_SAVE: {error}"))?;
        file.persist(root.join("desktop-preferences.json"))
            .map_err(|error| format!("E_DESKTOP_SETTINGS_SAVE: {error}"))?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pretty_print_expansion_cannot_make_saved_preferences_unreadable() {
        let root = tempfile::tempdir().unwrap();
        let mut prefs = Preferences::default();
        prefs
            .extra
            .insert("future".into(), serde_json::json!(vec![0; 10_000]));
        let compact = serde_json::to_vec(&prefs).unwrap();
        assert!(compact.len() < 64 * 1024);
        let path = root.path().join("desktop-preferences.json");
        std::fs::write(&path, &compact).unwrap();
        let mut next = Preferences::load(root.path()).unwrap();
        next.reduced_motion = true;
        next.classic_when_collapsed = true;
        assert!(next.persist(root.path()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), compact);
        assert_eq!(Preferences::load(root.path()).unwrap(), prefs);
    }
    #[test]
    fn classic_when_collapsed_preserves_the_latest_partner_across_reopen() {
        use crate::cat_appearance::CatAppearance;
        let root = tempfile::tempdir().unwrap();
        let mut prefs: Preferences = serde_json::from_str(r#"{"reduced_motion":true}"#).unwrap();
        assert!(!prefs.classic_when_collapsed);
        assert_eq!(prefs.compact_appearance(CatAppearance::Milk), CatAppearance::Milk);
        prefs.classic_when_collapsed = true;
        prefs.persist(root.path()).unwrap();
        let mut prefs = Preferences::load(root.path()).unwrap();
        assert!(prefs.reduced_motion);
        for selected in CatAppearance::ALL {
            assert_eq!(prefs.compact_appearance(selected), CatAppearance::Classic);
        }
        prefs.classic_when_collapsed = false;
        assert_eq!(prefs.compact_appearance(CatAppearance::Soot), CatAppearance::Soot);
        prefs.persist(root.path()).unwrap();
        assert_eq!(Preferences::load(root.path()).unwrap(), prefs);
    }
    #[test]
    fn fresh_and_pre_corner_preferences_default_to_duo_and_soot() {
        let root = tempfile::tempdir().unwrap();
        for prefs in [
            Preferences::default(),
            Preferences::load(root.path()).unwrap(),
            serde_json::from_str::<Preferences>("{}").unwrap(),
        ] {
            assert_eq!(prefs.visible_tools(), [Tool::Screenshot, Tool::Notes]);
            assert_eq!(prefs.cat, Cat::Soot);
        }
    }
    #[test]
    fn old_default_five_becomes_duo_without_changing_other_preferences() {
        let root = tempfile::tempdir().unwrap();
        let original = serde_json::json!({
            "reduced_motion": false,
            "toolbar": [
                {"tool": "folder", "visible": true},
                {"tool": "screenshot", "visible": true},
                {"tool": "recording", "visible": true},
                {"tool": "notes", "visible": true},
                {"tool": "settings", "visible": true}
            ],
            "future": {"keep": [1, 2, 3]}
        });
        let path = root.path().join("desktop-preferences.json");
        let bytes = serde_json::to_vec(&original).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let prefs = Preferences::load(root.path()).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(prefs.visible_tools(), [Tool::Screenshot, Tool::Notes]);
        assert_eq!(prefs.cat, Cat::Soot);
        assert!(!prefs.reduced_motion);
        prefs.persist(root.path()).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(saved.get("toolbar").is_none());
        assert_eq!(
            saved["corner_tools"],
            serde_json::json!(["screenshot", "notes"])
        );
        assert_eq!(saved["cat"], 2);
        assert_eq!(saved["future"], original["future"]);
        assert_eq!(Preferences::load(root.path()).unwrap(), prefs);
    }
    #[test]
    fn explicit_legacy_choices_keep_primary_order_and_put_recording_last() {
        let prefs: Preferences = serde_json::from_value(serde_json::json!({
            "toolbar": [
                {"tool": "recording", "visible": true},
                {"tool": "notes", "visible": true},
                {"tool": "folder", "visible": true},
                {"tool": "settings", "visible": true},
                {"tool": "screenshot", "visible": true}
            ]
        }))
        .unwrap();
        assert_eq!(
            prefs.visible_tools(),
            [Tool::Notes, Tool::Screenshot, Tool::Recording]
        );
        let hidden: Preferences = serde_json::from_value(serde_json::json!({
            "toolbar": [
                {"tool": "screenshot", "visible": false},
                {"tool": "recording", "visible": true},
                {"tool": "notes", "visible": false}
            ]
        }))
        .unwrap();
        assert_eq!(hidden.visible_tools(), [Tool::Recording]);
        let empty: Preferences = serde_json::from_value(serde_json::json!({
            "toolbar": [{"tool": "screenshot", "visible": false}]
        }))
        .unwrap();
        assert!(empty.visible_tools().is_empty());
    }
    #[test]
    fn malformed_legacy_tools_preserve_non_tool_configuration() {
        for toolbar in [
            serde_json::json!("broken"),
            serde_json::json!({"tool": "screenshot"}),
            serde_json::json!([{"tool": "notes", "visible": "yes"}]),
            serde_json::json!([null]),
        ] {
            let prefs: Preferences = serde_json::from_value(serde_json::json!({
                "reduced_motion": true, "future": {"keep": true}, "toolbar": toolbar
            }))
            .unwrap();
            assert!(prefs.reduced_motion);
            assert_eq!(prefs.visible_tools(), [Tool::Screenshot, Tool::Notes]);
            let saved = serde_json::to_value(prefs).unwrap();
            assert_eq!(saved["future"], serde_json::json!({"keep": true}));
            assert!(saved.get("toolbar").is_none());
        }
    }
    #[test]
    fn new_choices_take_precedence_over_legacy_toolbar() {
        let prefs: Preferences = serde_json::from_value(serde_json::json!({
            "corner_tools": [], "cat": 1, "toolbar": "broken"
        }))
        .unwrap();
        assert!(prefs.visible_tools().is_empty());
        assert_eq!(prefs.cat, Cat::Ginger);
        assert!(
            serde_json::to_value(prefs)
                .unwrap()
                .get("toolbar")
                .is_none()
        );
    }
    #[test]
    fn cat_choices_are_numeric_and_reject_unknown_values() {
        for (cat, value) in [(Cat::Milk, 0), (Cat::Ginger, 1), (Cat::Soot, 2)] {
            assert_eq!(serde_json::to_value(cat).unwrap(), value);
            assert_eq!(
                serde_json::from_value::<Cat>(serde_json::json!(value)).unwrap(),
                cat
            );
        }
        for value in [
            serde_json::json!(3),
            serde_json::json!(-1),
            serde_json::json!("soot"),
        ] {
            assert!(serde_json::from_value::<Cat>(value).is_err());
        }
    }
    #[test]
    fn cat_tools_and_unrelated_fields_survive_restart() {
        let root = tempfile::tempdir().unwrap();
        let mut prefs = Preferences::default();
        prefs.reduced_motion = true;
        prefs.corner_tools = vec![Tool::Notes, Tool::Screenshot, Tool::Recording];
        prefs
            .extra
            .insert("future".into(), serde_json::json!({"keep": true}));
        for cat in Cat::ALL {
            prefs.cat = cat;
            prefs.persist(root.path()).unwrap();
            assert_eq!(Preferences::load(root.path()).unwrap(), prefs);
        }
        prefs.corner_tools.clear();
        prefs.persist(root.path()).unwrap();
        assert!(
            Preferences::load(root.path())
                .unwrap()
                .visible_tools()
                .is_empty()
        );
    }
    #[test]
    fn recording_toggle_is_independent_and_stays_last() {
        let mut prefs = Preferences::default();
        prefs.set_tool_visible(Tool::Recording, true);
        prefs.set_tool_visible(Tool::Screenshot, true);
        assert_eq!(prefs.visible_tools(), Tool::ALL);
        prefs.set_tool_visible(Tool::Notes, false);
        assert_eq!(prefs.visible_tools(), [Tool::Screenshot, Tool::Recording]);
        prefs.set_tool_visible(Tool::Notes, true);
        assert_eq!(prefs.visible_tools(), Tool::ALL);
        prefs.set_tool_visible(Tool::Recording, false);
        assert_eq!(prefs.visible_tools(), [Tool::Screenshot, Tool::Notes]);
        assert_eq!(prefs.cat, Cat::Soot);
    }
    #[test]
    fn invalid_layout_does_not_replace_saved_preferences() {
        let root = tempfile::tempdir().unwrap();
        let mut prefs = Preferences::default();
        prefs.persist(root.path()).unwrap();
        for invalid in [
            vec![Tool::Screenshot, Tool::Screenshot],
            vec![Tool::Recording, Tool::Notes],
        ] {
            prefs.corner_tools = invalid;
            assert!(prefs.persist(root.path()).is_err());
            assert_eq!(
                Preferences::load(root.path()).unwrap(),
                Preferences::default()
            );
            assert!(
                serde_json::from_value::<Preferences>(serde_json::to_value(&prefs).unwrap())
                    .is_err()
            );
        }
    }
}
