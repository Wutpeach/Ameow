use crate::capture_annotation::{Style, Tool};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Write, path::PathBuf};
const MAX_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Defaults {
    pub styles: [Style; 8],
    pub region: Tool,
    pub pen: Tool,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}
impl Default for Defaults {
    fn default() -> Self {
        Self {
            styles: std::array::from_fn(|index| {
                let mut style = Style::default();
                if index == Tool::Highlight as usize {
                    style.width = 16.;
                    style.color = [255, 218, 56, 255];
                }
                style
            }),
            region: Tool::RegionOutline,
            pen: Tool::Pen,
            extra: BTreeMap::new(),
        }
    }
}
pub(super) struct DefaultsStore {
    pub value: Defaults,
    path: PathBuf,
}
impl DefaultsStore {
    pub fn open(root: &std::path::Path) -> Result<Self, String> {
        let path = root.join("capture-properties.json");
        let (value, _) = Self::read(&path)?;
        Ok(Self { value, path })
    }
    fn read(path: &std::path::Path) -> Result<(Defaults, serde_json::Value), String> {
        let raw: serde_json::Value = match std::fs::read(path) {
            Ok(bytes) if bytes.len() <= MAX_BYTES => serde_json::from_slice(&bytes)
                .map_err(|e| format!("E_CAPTURE_PROPERTIES_READ: {e}"))?,
            Ok(_) => return Err("E_CAPTURE_PROPERTIES_READ: properties exceed 64 KiB".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
            Err(e) => return Err(format!("E_CAPTURE_PROPERTIES_READ: {e}")),
        };
        if !raw.is_object() {
            return Err("E_CAPTURE_PROPERTIES_READ: expected an object".into());
        }
        let value: Defaults = serde_json::from_value(raw.clone())
            .map_err(|e| format!("E_CAPTURE_PROPERTIES_READ: {e}"))?;
        Self::validate(&value)?;
        Ok((value, raw))
    }
    fn validate(value: &Defaults) -> Result<(), String> {
        if !matches!(
            value.region,
            Tool::RegionOutline | Tool::RegionFill | Tool::Mosaic
        ) || !matches!(value.pen, Tool::Pen | Tool::Highlight)
            || value.styles.iter().any(|s| {
                !s.valid_parameters()
                    || !s.width.is_finite()
                    || !(1. ..=256.).contains(&s.width)
                    || !s.font_size.is_finite()
                    || !(4. ..=512.).contains(&s.font_size)
                    || !(2..=256).contains(&s.mosaic_size)
                    || s.font_family.len() > 1024
            })
        {
            return Err("E_CAPTURE_PROPERTIES_READ: invalid properties".into());
        }
        Ok(())
    }
    pub fn save(&mut self, value: Defaults) -> Result<(), String> {
        Self::validate(&value).map_err(|error| format!("E_CAPTURE_PROPERTIES_SAVE: {error}"))?;
        let (_, mut raw) = Self::read(&self.path).map_err(|error| {
            format!("E_CAPTURE_PROPERTIES_SAVE: refusing invalid existing document: {error}")
        })?;
        let new = serde_json::to_value(&value).map_err(|e| e.to_string())?;
        let mut styles = Vec::with_capacity(8);
        for index in 0..8 {
            let mut merged = raw["styles"][index]
                .as_object()
                .cloned()
                .unwrap_or_default();
            for (key, value) in new["styles"][index].as_object().unwrap() {
                merged.insert(key.clone(), value.clone());
            }
            styles.push(serde_json::Value::Object(merged));
        }
        for (key, value) in new.as_object().unwrap() {
            if !matches!(key.as_str(), "styles" | "region" | "pen") {
                raw.as_object_mut()
                    .unwrap()
                    .entry(key.clone())
                    .or_insert_with(|| value.clone());
            }
        }
        raw["styles"] = serde_json::Value::Array(styles);
        raw["region"] = new["region"].clone();
        raw["pen"] = new["pen"].clone();
        let bytes = serde_json::to_vec_pretty(&raw).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_BYTES {
            return Err("E_CAPTURE_PROPERTIES_SAVE: encoded properties exceed 64 KiB".into());
        }
        let confirmed =
            serde_json::from_value(raw).map_err(|e| format!("E_CAPTURE_PROPERTIES_SAVE: {e}"))?;
        let parent = self.path.parent().ok_or("Missing properties directory")?;
        let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        file.write_all(&bytes)
            .and_then(|()| file.as_file().sync_all())
            .map_err(|e| format!("E_CAPTURE_PROPERTIES_SAVE: {e}"))?;
        file.persist(&self.path)
            .map_err(|e| format!("E_CAPTURE_PROPERTIES_SAVE: {e}"))?;
        self.value = confirmed;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn properties_survive_reopen_without_changing_existing_annotations() {
        let root = tempfile::tempdir().unwrap();
        let mut store = DefaultsStore::open(root.path()).unwrap();
        let old = crate::capture_annotation::Annotation::new(
            Tool::Arrow,
            Default::default(),
            store.value.styles[0].clone(),
        );
        let mut next = store.value.clone();
        next.styles[0].width = 9.;
        next.region = Tool::Mosaic;
        store.save(next).unwrap();
        let restored = DefaultsStore::open(root.path()).unwrap();
        assert_eq!(restored.value.styles[0].width, 9.);
        assert_eq!(restored.value.region, Tool::Mosaic);
        assert_eq!(old.style.width, 3.);
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }
    #[test]
    fn old_eight_slots_keep_custom_colors_and_original_highlight_alpha() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("capture-properties.json");
        let mut old = serde_json::to_value(Defaults::default()).unwrap();
        old["region"] = serde_json::json!("Mosaic");
        for (i, slot) in old["styles"].as_array_mut().unwrap().iter_mut().enumerate() {
            *slot = serde_json::json!({"color":[i,17,31,255],"mosaic_size":23,"font_size":25.,"width":7.,"unknown":i});
        }
        let bytes = serde_json::to_vec(&old).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let mut store = DefaultsStore::open(root.path()).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let mut value = store.value.clone();
        assert_eq!(value.region, Tool::Mosaic);
        assert_eq!(value.styles[3].mosaic_size, 23);
        assert_eq!(value.styles[5].ink(Tool::Highlight), [5, 17, 31, 80]);
        value.styles[5].opacity = Some(170);
        value.styles[6].underline = true;
        value.styles[7].letters = true;
        store.save(value.clone()).unwrap();
        let restored = DefaultsStore::open(root.path()).unwrap().value;
        assert_eq!(restored.styles, value.styles);
        assert_eq!(restored.styles[5].ink(Tool::Highlight)[3], 170);
        let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for (i, slot) in raw["styles"].as_array().unwrap().iter().enumerate() {
            assert_eq!(slot["unknown"], i);
            assert_eq!(slot["color"][0], i);
        }
    }
    #[test]
    fn corrupt_defaults_are_preserved() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("capture-properties.json");
        std::fs::write(&path, b"broken").unwrap();
        assert!(DefaultsStore::open(root.path()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"broken");
    }
    #[test]
    fn failed_save_does_not_publish_defaults_and_unknown_fields_survive() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("capture-properties.json");
        std::fs::write(&path, br#"{"future":{"value":7}}"#).unwrap();
        let mut store = DefaultsStore::open(root.path()).unwrap();
        let mut next = store.value.clone();
        next.styles[0].width = 11.;
        store.save(next.clone()).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["future"]["value"], 7);
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        next.styles[0].width = 21.;
        assert!(store.save(next).is_err());
        assert_eq!(store.value.styles[0].width, 11.);
    }
    #[test]
    fn nested_style_unknown_fields_survive_at_the_same_index() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("capture-properties.json");
        let mut raw = serde_json::to_value(Defaults::default()).unwrap();
        for index in 0..8 {
            raw["styles"][index]["future"] =
                serde_json::json!({"index":index,"data":[1,{"kept":true}]});
        }
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        let mut store = DefaultsStore::open(root.path()).unwrap();
        raw["styles"][3]["future"]["updated_after_open"] = serde_json::json!(true);
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        let mut next = store.value.clone();
        next.styles[3].width = 9.;
        store.save(next).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for index in 0..8 {
            assert_eq!(
                saved["styles"][index]["future"],
                raw["styles"][index]["future"]
            );
        }
        assert_eq!(saved["styles"][3]["width"], 9.);
        assert_eq!(
            DefaultsStore::open(root.path()).unwrap().value.styles[3].width,
            9.
        );
    }
    #[test]
    fn pretty_expansion_and_invalid_existing_input_preserve_original_bytes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("capture-properties.json");
        let mut raw = serde_json::to_value(Defaults::default()).unwrap();
        raw["future"] = serde_json::json!(vec![0; 10000]);
        let original = serde_json::to_vec(&raw).unwrap();
        assert!(original.len() < MAX_BYTES);
        assert!(serde_json::to_vec_pretty(&raw).unwrap().len() > MAX_BYTES);
        std::fs::write(&path, &original).unwrap();
        let mut store = DefaultsStore::open(root.path()).unwrap();
        let mut next = store.value.clone();
        next.styles[0].width = 17.;
        assert!(store.save(next.clone()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(store.value.styles[0].width, 3.);
        assert_eq!(
            DefaultsStore::open(root.path()).unwrap().value.styles[0].width,
            3.
        );
        std::fs::write(&path, b"{broken").unwrap();
        assert!(store.save(next).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{broken");
    }
}
