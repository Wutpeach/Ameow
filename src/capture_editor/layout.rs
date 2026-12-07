use serde::{Deserialize, Deserializer, Serialize};

/// Clockwise from north. Slots never compress when an item is removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct RadialLayout(pub [Option<RadialItem>; 8]);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RadialItem {
    Arrow,
    Region,
    Pen,
    Text,
    Number,
    Copy,
    Pin,
    PinCopy,
    Save,
    SaveAs,
    Close,
}

impl RadialItem {
    pub const ALL: [Self; 11] = [
        Self::Arrow,
        Self::Region,
        Self::Pen,
        Self::Text,
        Self::Number,
        Self::Copy,
        Self::Pin,
        Self::PinCopy,
        Self::Save,
        Self::SaveAs,
        Self::Close,
    ];
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|item| *item == self).unwrap()
    }
    pub fn annotation(self) -> bool {
        self.index() < 5
    }
    pub fn label(self, chinese: bool) -> &'static str {
        let names = if chinese {
            [
                "箭头",
                "区域",
                "画笔",
                "文字",
                "序号",
                "复制",
                "贴图",
                "贴图+复制",
                "保存",
                "另存为",
                "关闭",
            ]
        } else {
            [
                "Arrow",
                "Region",
                "Pen",
                "Text",
                "Number",
                "Copy",
                "PIN",
                "PIN + copy",
                "Save",
                "Save as",
                "Close",
            ]
        };
        names[self.index()]
    }
}
impl Default for RadialLayout {
    fn default() -> Self {
        Self::from_legacy(&RadialItem::ALL[..5])
    }
}
impl<'de> Deserialize<'de> for RadialLayout {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(d)?;
        let values = value
            .as_array()
            .or_else(|| value.get("slots").and_then(|v| v.as_array()));
        let Some(values) = values else {
            return Ok(Self::default());
        };
        let mut layout = Self([None; 8]);
        for (slot, value) in values.iter().take(8).enumerate() {
            if let Ok(item) = serde_json::from_value::<RadialItem>(value.clone()) {
                if !layout.0.contains(&Some(item)) {
                    layout.0[slot] = Some(item);
                }
            }
        }
        Ok(layout)
    }
}
impl RadialLayout {
    pub fn angle(slot: usize) -> f32 {
        (-90. + 45. * slot as f32).to_radians()
    }
    pub fn direction(dx: f32, dy: f32) -> usize {
        ((dy.atan2(dx).to_degrees() + 112.5).rem_euclid(360.) / 45.) as usize
    }
    pub fn hit(self, dx: f32, dy: f32, minimum: f32, maximum: f32) -> Option<RadialItem> {
        let distance = dx.hypot(dy);
        if !distance.is_finite() || distance < minimum || distance > maximum {
            return None;
        }
        self.0[Self::direction(dx, dy)]
    }
    pub fn slot(self, item: RadialItem) -> Option<usize> {
        self.0.iter().position(|v| *v == Some(item))
    }
    pub fn placed(mut self, item: RadialItem, to: usize) -> Self {
        if to >= 8 {
            return self;
        }
        let from = self.slot(item);
        let displaced = self.0[to];
        self.0[to] = Some(item);
        if let Some(from) = from.filter(|from| *from != to) {
            self.0[from] = displaced;
        }
        self
    }
    pub fn removed(mut self, item: RadialItem) -> Self {
        if let Some(slot) = self.slot(item) {
            self.0[slot] = None;
        }
        self
    }
    pub fn from_legacy(items: &[RadialItem]) -> Self {
        let mut unique = Vec::new();
        for item in items {
            if !unique.contains(item) {
                unique.push(*item);
            }
        }
        let mut layout = Self([None; 8]);
        for (i, item) in unique.iter().take(8).enumerate() {
            let desired = i as f32 * 8. / unique.len() as f32;
            let slot = (0..8)
                .filter(|s| layout.0[*s].is_none())
                .min_by(|a, b| {
                    let distance = |slot: usize| {
                        let d = (slot as f32 - desired).abs();
                        d.min(8. - d)
                    };
                    distance(*a).total_cmp(&distance(*b)).then(a.cmp(b))
                })
                .unwrap();
            layout.0[slot] = Some(*item);
        }
        layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_directions_do_not_steal_actions() {
        let layout = RadialLayout::default();
        for slot in 0..8 {
            for radius in [75., 106., 185., 1000.] {
                let a = RadialLayout::angle(slot);
                assert_eq!(
                    layout.hit(a.cos() * radius, a.sin() * radius, 24., f32::INFINITY),
                    layout.0[slot]
                );
            }
        }
        assert_eq!(layout.hit(0., 0., 24., f32::INFINITY), None);
    }
    #[test]
    fn add_replace_move_swap_and_remove_keep_slots() {
        let blank = RadialLayout([None; 8]);
        let layout = blank.placed(RadialItem::Copy, 0).placed(RadialItem::Pin, 2);
        assert_eq!(
            layout.placed(RadialItem::Copy, 2).0[0],
            Some(RadialItem::Pin)
        );
        assert_eq!(layout.placed(RadialItem::Copy, 1).0[0], None);
        assert_eq!(
            layout.placed(RadialItem::Save, 2).slot(RadialItem::Pin),
            None
        );
        assert_eq!(layout.removed(RadialItem::Copy).0[2], Some(RadialItem::Pin));
        assert_eq!(blank.placed(RadialItem::Save, 8), blank);
    }
    #[test]
    fn old_projection_and_unknown_slots_are_safe() {
        assert_eq!(
            RadialLayout::default().0,
            [
                Some(RadialItem::Arrow),
                None,
                Some(RadialItem::Region),
                Some(RadialItem::Pen),
                None,
                Some(RadialItem::Text),
                Some(RadialItem::Number),
                None
            ]
        );
        let layout: RadialLayout =
            serde_json::from_str(r#"["copy","future","copy",null,"save-as"]"#).unwrap();
        assert_eq!(layout.0[0], Some(RadialItem::Copy));
        assert_eq!(layout.0[1], None);
        assert_eq!(layout.0[2], None);
        assert_eq!(
            serde_json::from_str::<RadialLayout>(&serde_json::to_string(&layout).unwrap()).unwrap(),
            layout
        );
    }
}
