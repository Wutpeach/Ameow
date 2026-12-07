use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordingQuality {
    Compact,
    #[default]
    Standard,
    High,
}
impl RecordingQuality {
    pub(super) fn crf(self) -> &'static str {
        match self {
            Self::Compact => "28",
            Self::Standard => "20",
            Self::High => "16",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingPreferences {
    pub system_audio: bool,
    pub cursor: bool,
    pub clicks: bool,
    pub countdown: u32,
    pub fps: u32,
    pub quality: RecordingQuality,
}
impl Default for RecordingPreferences {
    fn default() -> Self {
        Self {
            system_audio: true,
            cursor: true,
            clicks: false,
            countdown: 3,
            fps: 30,
            quality: RecordingQuality::Standard,
        }
    }
}
impl RecordingPreferences {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=60).contains(&self.fps) || self.countdown > 10 {
            return Err("Invalid recording frame rate or countdown".into());
        }
        Ok(())
    }
    pub fn controls(self) -> RecordingControls {
        RecordingControls {
            cursor: self.cursor,
            clicks: self.clicks,
            quality: self.quality,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RecordingControls {
    pub cursor: bool,
    pub clicks: bool,
    pub quality: RecordingQuality,
}
impl Default for RecordingControls {
    fn default() -> Self {
        RecordingPreferences::default().controls()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportTracks {
    pub system_audio: bool,
    pub cursor: bool,
    pub clicks: bool,
}
