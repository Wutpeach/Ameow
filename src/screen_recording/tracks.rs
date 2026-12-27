use super::*;
use std::{
    fs::File,
    io::{BufRead, BufReader, Write},
    path::Path,
};

#[derive(Serialize, Deserialize)]
struct TrackManifest {
    clean_base: bool,
    cursor: bool,
    clicks: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct PointerSample {
    pub at: Duration,
    pub x: i32,
    pub y: i32,
    pub visible: bool,
    pub buttons: u8,
    #[serde(default)]
    pub pressed: u8,
}

pub(super) struct PointerWriter {
    file: File,
    buttons: u8,
    previous: Option<PointerSample>,
    capture_cursor: bool,
    capture_clicks: bool,
}
impl PointerWriter {
    pub fn new(directory: &Path, controls: RecordingControls) -> Result<Self, String> {
        write_json(
            &directory.join("tracks.json"),
            &TrackManifest {
                clean_base: true,
                cursor: controls.cursor,
                clicks: controls.clicks,
            },
        )?;
        let file = File::create(directory.join("pointer.jsonl")).map_err(|e| e.to_string())?;
        Ok(Self {
            file,
            buttons: 0,
            previous: None,
            capture_cursor: controls.cursor,
            capture_clicks: controls.clicks,
        })
    }
    pub fn submit(&mut self, mut sample: PointerSample, recording: bool) -> Result<(), String> {
        sample.pressed = sample.buttons & !self.buttons;
        self.buttons = sample.buttons;
        if !recording {
            return Ok(());
        }
        if !sample.visible {
            if !self.capture_cursor || !self.previous.as_ref().is_some_and(|p| p.visible) {
                return Ok(());
            }
            // End the last visible interval without persisting input outside the target.
            sample.x = 0;
            sample.y = 0;
            sample.buttons = 0;
            sample.pressed = 0;
        } else if self.capture_clicks {
            let held = self.previous.as_ref().map_or(0, |p| p.buttons);
            sample.buttons &= held | sample.pressed;
        } else {
            sample.buttons = 0;
            sample.pressed = 0;
        }
        if !self.capture_cursor && sample.pressed == 0 {
            return Ok(());
        }
        if sample.pressed == 0
            && self.previous.as_ref().is_some_and(|p| {
                p.x == sample.x
                    && p.y == sample.y
                    && p.visible == sample.visible
                    && p.buttons == sample.buttons
            })
        {
            return Ok(());
        }
        serde_json::to_writer(&mut self.file, &sample).map_err(|e| e.to_string())?;
        self.file.write_all(b"\n").map_err(|e| e.to_string())?;
        self.previous = Some(sample);
        Ok(())
    }
    #[cfg(target_os = "macos")]
    pub fn buttons(&self) -> u8 {
        self.buttons
    }
    pub fn finish(&self) -> Result<(), String> {
        self.file.sync_all().map_err(|e| e.to_string())
    }
}

pub struct PreparedPreview {
    pub(super) source: RecordedSource,
    pub(super) overlay: Option<tempfile::NamedTempFile>,
    pub(super) edits: VideoEdits,
}
impl PreparedPreview {
    pub fn frame(
        &self,
        runtime: &MediaRuntime,
        at: Duration,
        max_width: u32,
    ) -> Result<PreviewFrame, String> {
        media::preview_frame_prepared(
            &self.source,
            runtime,
            at,
            max_width,
            self.overlay.as_ref(),
            self.edits,
        )
    }
}

impl RecordedSource {
    pub fn prepare_preview(&self, tracks: ExportTracks) -> Result<PreparedPreview, String> {
        self.prepare_preview_edited(tracks, VideoEdits::default())
    }
    pub fn prepare_preview_edited(
        &self,
        tracks: ExportTracks,
        edits: VideoEdits,
    ) -> Result<PreparedPreview, String> {
        edits.validate(self)?;
        Ok(PreparedPreview {
            source: self.clone(),
            overlay: overlay(self, tracks, self.full_range())?,
            edits,
        })
    }
    pub fn captured_tracks(&self) -> ExportTracks {
        let manifest = read_manifest(&self.recovery_directory);
        ExportTracks {
            system_audio: self.has_system_audio,
            cursor: manifest.as_ref().is_some_and(|m| m.clean_base && m.cursor),
            clicks: manifest.as_ref().is_some_and(|m| m.clean_base && m.clicks),
        }
    }
    pub fn preview_frame_with_tracks(
        &self,
        runtime: &MediaRuntime,
        at: Duration,
        max_width: u32,
        tracks: ExportTracks,
    ) -> Result<PreviewFrame, String> {
        media::preview_frame_with_tracks(self, runtime, at, max_width, tracks)
    }
}

fn read_manifest(directory: &Path) -> Option<TrackManifest> {
    fs::read(directory.join("tracks.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

pub(super) fn validate(source: &RecordedSource, tracks: ExportTracks) -> Result<(), String> {
    let available = source.captured_tracks();
    if (tracks.system_audio && !available.system_audio)
        || (tracks.cursor && !available.cursor)
        || (tracks.clicks && !available.clicks)
    {
        return Err("This track was not captured and cannot be added after recording".into());
    }
    Ok(())
}

fn ass_time(at: Duration) -> String {
    let cs = at.as_millis() / 10;
    format!(
        "{}:{:02}:{:02}.{:02}",
        cs / 360000,
        cs / 6000 % 60,
        cs / 100 % 60,
        cs % 100
    )
}

fn dialogue(
    file: &mut File,
    start: Duration,
    end: Duration,
    layer: u8,
    text: &str,
) -> Result<(), String> {
    if end <= start {
        return Ok(());
    }
    writeln!(
        file,
        "Dialogue: {layer},{},{},Default,,0,0,0,,{text}",
        ass_time(start),
        ass_time(end)
    )
    .map_err(|e| e.to_string())
}

pub(super) fn overlay(
    source: &RecordedSource,
    tracks: ExportTracks,
    range: TimeRange,
) -> Result<Option<tempfile::NamedTempFile>, String> {
    validate(source, tracks)?;
    if !tracks.cursor && !tracks.clicks {
        return Ok(None);
    }
    let mut file = tempfile::Builder::new()
        .prefix(".ameow-pointer-")
        .suffix(".ass")
        .tempfile_in(&source.recovery_directory)
        .map_err(|e| e.to_string())?;
    writeln!(file, "[Script Info]\nScriptType: v4.00+\nPlayResX: {}\nPlayResY: {}\nScaledBorderAndShadow: yes\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,Arial,16,&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,1,0,7,0,0,0,1\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text", source.width, source.height).map_err(|e| e.to_string())?;
    let input =
        File::open(source.recovery_directory.join("pointer.jsonl")).map_err(|e| e.to_string())?;
    let mut previous: Option<PointerSample> = None;
    let mut emit = |sample: &PointerSample, end: Duration| -> Result<(), String> {
        let start = sample.at.max(range.start);
        let end = end.min(range.end);
        if tracks.cursor && sample.visible && end > start {
            let text = format!(
                r"{{\an7\pos({},{})\p1\bord1\shad0}}m 0 0 l 0 22 6 17 10 26 14 24 10 15 18 15 0 0",
                sample.x, sample.y
            );
            dialogue(
                file.as_file_mut(),
                start - range.start,
                end - range.start,
                1,
                &text,
            )?;
        }
        Ok(())
    };
    let reader = BufReader::new(input);
    for line in reader.lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.len() > 4096 {
            return Err("Invalid pointer recovery record".into());
        }
        let sample: PointerSample =
            serde_json::from_str(&line).map_err(|e| format!("Read pointer track: {e}"))?;
        if let Some(prior) = &previous {
            emit(prior, sample.at)?;
        }
        previous = Some(sample);
    }
    if let Some(prior) = &previous {
        emit(prior, source.duration)?;
    }
    drop(emit);
    if tracks.clicks {
        for line in BufReader::new(
            File::open(source.recovery_directory.join("pointer.jsonl"))
                .map_err(|e| e.to_string())?,
        )
        .lines()
        {
            let sample: PointerSample = serde_json::from_str(&line.map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            let start = sample.at.max(range.start);
            let end = (sample.at + Duration::from_millis(350)).min(range.end);
            if sample.pressed != 0 && sample.visible && end > start {
                let text = format!(
                    r"{{\an7\pos({},{})\p1\bord2\1a&HFF&\3c&HFF8502&\fad(0,150)}}m -12 0 b -12 -16 12 -16 12 0 b 12 16 -12 16 -12 0",
                    sample.x, sample.y
                );
                dialogue(
                    file.as_file_mut(),
                    start - range.start,
                    end - range.start,
                    0,
                    &text,
                )?;
            }
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    Ok(Some(file))
}

pub(super) fn filter(file: &tempfile::NamedTempFile) -> String {
    format!("ass={}", file.path().file_name().unwrap().to_string_lossy())
}
