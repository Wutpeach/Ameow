use serde::Serialize;
use serde_json::Value;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SourceAudio {
    Required,
    Absent,
    Unknown,
}
impl SourceAudio {
    pub fn codec(value: &Value) -> Self {
        match value.as_str().map(str::trim) {
            Some("none") => Self::Absent,
            None | Some("" | "unknown" | "N/A" | "n/a" | "?") => Self::Unknown,
            Some(codec)
                if codec.len() <= 64
                    && codec
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')) =>
            {
                Self::Required
            }
            _ => Self::Unknown,
        }
    }
    pub fn rank(self) -> u8 {
        match self {
            Self::Required => 0,
            Self::Unknown => 1,
            Self::Absent => 2,
        }
    }
    pub fn from_capture(value: &Value) -> Self {
        fn address(value: &Value) -> bool {
            match value {
                Value::String(text) => {
                    url::Url::parse(text).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
                }
                Value::Array(values) => values.iter().any(address),
                Value::Object(fields) => fields.values().any(address),
                _ => false,
            }
        }
        fn visit(value: &Value, facts: &mut (bool, bool, bool)) {
            match value {
                Value::Array(values) => {
                    for value in values {
                        visit(value, facts);
                    }
                }
                Value::Object(fields) => {
                    for (key, value) in fields {
                        if matches!(key.as_str(),"audioFileId"|"audio_file_id") && value.as_str().is_some_and(|value|!value.is_empty()) {facts.0=true;}
                        if matches!(key.as_str(),"bitRateAudioList"|"bit_rate_audio_list") && value.as_array().is_some_and(|rows|!rows.is_empty()){facts.0=true;}
                        if matches!(key.as_str(), "audio_codec" | "audioCodec" | "audio_codecs") {
                            match SourceAudio::codec(value) {
                                SourceAudio::Required => facts.0 = true,
                                SourceAudio::Absent => facts.1 = true,
                                SourceAudio::Unknown => facts.2 = true,
                            }
                        }
                        if matches!(key.as_str(), "hasAudio" | "has_audio") {
                            if value == &Value::Bool(true) || value.as_u64().is_some_and(|n| n > 0)
                            {
                                facts.0 = true;
                            } else if value == &Value::Bool(false) || value.as_u64() == Some(0) {
                                facts.1 = true;
                            } else {
                                facts.2 = true;
                            }
                        }
                        if matches!(key.as_str(), "audioChannels" | "audio_channels")
                            && value.as_u64().is_some_and(|n| n > 0)
                        {
                            facts.0 = true;
                        }
                        if matches!(
                            key.as_str(),
                            "audio"
                                | "audio_tracks"
                                | "audioTracks"
                                | "audio_list"
                                | "audioList"
                                | "audioStream"
                                | "audio_stream"
                                | "music"
                        ) && address(value)
                        {
                            facts.0 = true;
                        }
                        visit(value, facts);
                    }
                }
                _ => {}
            }
        }
        let mut facts = (false, false, false);
        visit(value, &mut facts);
        if facts.0 {
            Self::Required
        } else if facts.1 && !facts.2 {
            Self::Absent
        } else {
            Self::Unknown
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct AudioContract {
    pub source: SourceAudio,
    pub selected: SourceAudio,
}
impl AudioContract {
    pub fn required(self) -> bool {
        self.source == SourceAudio::Required || self.selected == SourceAudio::Required
    }
    pub fn transferable(self) -> Result<(), String> {
        if self.required() && self.selected == SourceAudio::Absent {
            Err("E_PAGE_AUDIO_UNSUPPORTED".into())
        } else {
            Ok(())
        }
    }
    pub fn after_probe(self, actual_audio: bool) -> Result<bool, String> {
        if self.required() && !actual_audio {
            Err("E_PAGE_AUDIO_UNVERIFIED".into())
        } else {
            Ok(self.required() || actual_audio)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_page_known_audio_cannot_be_redefined_by_silent_download() {
        let contract = AudioContract {
            source: SourceAudio::Required,
            selected: SourceAudio::Unknown,
        };
        assert_eq!(
            contract.after_probe(false).unwrap_err(),
            "E_PAGE_AUDIO_UNVERIFIED"
        );
        assert_eq!(contract.after_probe(true).unwrap(), true);
    }
    #[test]
    fn current_page_genuine_absence_is_valid_and_null_stays_unknown() {
        assert_eq!(SourceAudio::codec(&Value::Null), SourceAudio::Unknown);
        let contract = AudioContract {
            source: SourceAudio::Absent,
            selected: SourceAudio::Absent,
        };
        assert_eq!(contract.after_probe(false).unwrap(), false);
        let unknown = AudioContract {
            source: SourceAudio::Unknown,
            selected: SourceAudio::Unknown,
        };
        assert_eq!(unknown.source, SourceAudio::Unknown);
        assert_eq!(unknown.after_probe(true).unwrap(), true);
    }
    #[test]
    fn current_page_capture_keeps_associated_audio_obligation_without_using_download_facts() {
        assert_eq!(
            SourceAudio::from_capture(
                &serde_json::json!({"video":{"media":{"audioStream":{"unknown":[{"masterUrl":"https://media.example.com/audio.m4a"}]}}}})
            ),
            SourceAudio::Required
        );
        assert_eq!(
            SourceAudio::from_capture(&serde_json::json!({"video":{"audioCodec":null}})),
            SourceAudio::Unknown
        );
        assert_eq!(
            SourceAudio::from_capture(
                &serde_json::json!({"video":{"audioCodec":"none"},"music":{"id":0}})
            ),
            SourceAudio::Absent
        );
    }
}
