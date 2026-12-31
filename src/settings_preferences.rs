use super::*;
use ameow_next::{
    download::settings::DownloadPreferences,
    notes::preferences::{LineSpacing, Preferences as NotesPreferences, ReadingFont, Retention},
};
use gpui_component::input::Input;

#[cfg(test)]
mod quality_tests {
use super::{PreferenceKind, Language};
#[test]
fn quality_descriptions_explain_all_three_default_policies() {
    for (option, chinese, english) in [(0, "最佳可用", "Best available"), (1, "最高 1080p", "Up to 1080p"), (2, "最高 480p", "Up to 480p")] {
        assert_eq!(PreferenceKind::Quality.option_detail(option, Language::Chinese), Some(chinese));
        assert_eq!(PreferenceKind::Quality.option_detail(option, Language::English), Some(english));
    }
    assert_eq!(PreferenceKind::Theme.option_detail(0, Language::Chinese), None);
}
}

#[derive(Clone, Copy)]
pub(super) enum PreferenceKind {
    Theme,
    Language,
    TrayIcon,
    Encoding,
    Quality,
    Concurrent,
    Connections,
    RateLimit,
    NoteSize,
    NoteFont,
    NoteLine,
    NoteRetention,
    RecordingFps,
    RecordingQuality,
    RecordingCountdown,
}
impl PreferenceKind {
    pub fn option_detail(self, option: usize, l: Language) -> Option<&'static str> {
        if !matches!(self, Self::Quality) { return None; }
        match option {
            0 => Some(l.text("最佳可用", "Best available")),
            1 => Some(l.text("最高 1080p", "Up to 1080p")),
            2 => Some(l.text("最高 480p", "Up to 480p")),
            _ => None,
        }
    }
    pub const ALL: [Self; 15] = [
        Self::Theme,
        Self::Language,
        Self::TrayIcon,
        Self::Encoding,
        Self::Quality,
        Self::Concurrent,
        Self::Connections,
        Self::RateLimit,
        Self::NoteSize,
        Self::NoteFont,
        Self::NoteLine,
        Self::NoteRetention,
        Self::RecordingFps,
        Self::RecordingQuality,
        Self::RecordingCountdown,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Self::Theme => "theme-menu",
            Self::Language => "language-menu",
            Self::TrayIcon => "tray-icon-menu",
            Self::Encoding => "encoding-menu",
            Self::Quality => "quality-menu",
            Self::Concurrent => "concurrent-downloads-menu",
            Self::Connections => "connections-per-task-menu",
            Self::RateLimit => "download-rate-limit-menu",
            Self::NoteSize => "notes-size-menu",
            Self::NoteFont => "notes-font-menu",
            Self::NoteLine => "notes-line-menu",
            Self::NoteRetention => "notes-retention-menu",
            Self::RecordingFps => "recording-fps-menu",
            Self::RecordingQuality => "recording-quality-menu",
            Self::RecordingCountdown => "recording-countdown-menu",
        }
    }
    pub fn labels(self, l: Language) -> Vec<&'static str> {
        match self {
            Self::RecordingFps => vec![
                "24 fps",
                "30 fps",
                "60 fps",
                l.text("当前其他值", "Current other value"),
            ],
            Self::RecordingQuality => vec![
                l.text("较小文件", "Smaller file"),
                l.text("标准", "Standard"),
                l.text("高画质", "High quality"),
            ],
            Self::RecordingCountdown => vec![
                l.text("无延迟", "No delay"),
                l.text("3 秒", "3 seconds"),
                l.text("5 秒", "5 seconds"),
                l.text("当前其他值", "Current other value"),
            ],
            Self::Theme => vec![
                l.text("跟随系统", "System"),
                l.text("浅色", "Light"),
                l.text("深色", "Dark"),
            ],
            Self::Language => vec![l.text("跟随系统", "System"), "简体中文", "English"],
            Self::TrayIcon => vec![l.text("阿喵", "Classic"), "Ameow Blue", "Apricot",
                l.text("奶团", "Milk"), l.text("小橘", "Ginger"), l.text("煤球", "Soot"),
                l.text("花卷", "Huajuan"), l.text("歪皮", "Waipi"),
                "JOJO", l.text("火锅", "Huoguo")],
            Self::Encoding => vec![l.text("自动", "Automatic"), "GPU", "CPU"],
            Self::Quality => vec![
                l.text("最高", "Highest"),
                l.text("均衡", "Balanced"),
                l.text("省流", "Saver"),
            ],
            Self::Concurrent => vec!["1", "2", "3", "4", "5", "6"],
            Self::Connections => vec!["1", "2", "4", "8", "16"],
            Self::RateLimit => vec![
                l.text("不限速", "Unlimited"),
                "1 MB/s",
                "2 MB/s",
                "5 MB/s",
                "10 MB/s",
                l.text("自定…", "Custom…"),
            ],
            Self::NoteSize => {
                static LABELS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
                    NotesPreferences::FONT_SIZES
                        .iter()
                        .map(|size| format!("{size} px"))
                        .collect()
                });
                LABELS.iter().map(String::as_str).collect()
            }
            Self::NoteFont => vec![
                l.text("系统字体", "System"),
                l.text("等宽字体", "Monospace"),
                l.text("衬线字体", "Serif"),
            ],
            Self::NoteLine => vec![
                l.text("紧凑", "Compact"),
                l.text("标准", "Standard"),
                l.text("宽松", "Relaxed"),
            ],
            Self::NoteRetention => vec![
                l.text("手动清理", "Until cleared"),
                l.text("7 天", "7 days"),
                l.text("30 天", "30 days"),
                l.text("90 天", "90 days"),
            ],
        }
    }
    pub(super) fn blocked_by_save(self, pending: bool) -> bool {
        match self {
            Self::NoteSize
            | Self::NoteFont
            | Self::NoteLine
            | Self::NoteRetention
            | Self::RecordingFps
            | Self::RecordingQuality
            | Self::RecordingCountdown => false,
            Self::Theme
            | Self::Language
            | Self::TrayIcon
            | Self::Encoding
            | Self::Quality
            | Self::Concurrent
            | Self::Connections
            | Self::RateLimit => pending,
        }
    }
    pub fn selected(self, p: &Projection) -> Option<usize> {
        Some(match self {
            Self::RecordingFps => {
                let value = p.screen.as_ref()?.recording.fps;
                [24, 30, 60].iter().position(|v| *v == value).unwrap_or(3)
            }
            Self::RecordingCountdown => {
                let value = p.screen.as_ref()?.recording.countdown;
                [0, 3, 5].iter().position(|v| *v == value).unwrap_or(3)
            }
            Self::RecordingQuality => match p.screen.as_ref()?.recording.quality {
                ameow_next::screen_recording::RecordingQuality::Compact => 0,
                ameow_next::screen_recording::RecordingQuality::Standard => 1,
                ameow_next::screen_recording::RecordingQuality::High => 2,
            },
            Self::Encoding => match p.encoding? {
                EncodingPreference::Auto => 0,
                EncodingPreference::Hardware => 1,
                EncodingPreference::Cpu => 2,
            },
            Self::Quality => match p.quality? {
                Quality::Highest => 0,
                Quality::Balanced => 1,
                Quality::Saver => 2,
            },
            Self::Concurrent => usize::from(p.download?.concurrent_downloads - 1),
            Self::Connections => {
                let value = p.download?.connections_per_task;
                [1, 2, 4, 8, 16].iter().position(|v| *v == value)?
            }
            Self::RateLimit => {
                let value = p.download?.bandwidth_limit_bytes_per_second;
                [
                    None,
                    Some(1_000_000),
                    Some(2_000_000),
                    Some(5_000_000),
                    Some(10_000_000),
                ]
                .iter()
                .position(|v| *v == value)
                .unwrap_or(5)
            }
            Self::NoteSize => {
                let value = p.notes.as_ref()?.font_size;
                NotesPreferences::FONT_SIZES
                    .iter()
                    .position(|v| *v == value)?
            }
            Self::NoteFont => match p.notes.as_ref()?.reading_font {
                ReadingFont::System => 0,
                ReadingFont::Monospace => 1,
                ReadingFont::Serif => 2,
            },
            Self::NoteLine => match p.notes.as_ref()?.line_spacing {
                LineSpacing::Compact => 0,
                LineSpacing::Standard => 1,
                LineSpacing::Relaxed => 2,
            },
            Self::NoteRetention => match p.notes.as_ref()?.retention {
                Retention::Manual => 0,
                Retention::Days7 => 1,
                Retention::Days30 => 2,
                Retention::Days90 => 3,
            },
            Self::Theme => match p.preferences?.0 {
                ThemePreference::System => 0,
                ThemePreference::Light => 1,
                ThemePreference::Dark => 2,
            },
            Self::Language => match p.preferences?.1 {
                LanguagePreference::System => 0,
                LanguagePreference::Chinese => 1,
                LanguagePreference::English => 2,
            },
            Self::TrayIcon => p.cat_appearance?.index(),
        })
    }
    pub fn value_label(self, p: &Projection) -> String {
        if let Some(screen) = &p.screen {
            match self {
                Self::RecordingFps => return format!("{} fps", screen.recording.fps),
                Self::RecordingCountdown if self.selected(p) == Some(3) => {
                    return recording_countdown_label(screen.recording.countdown, p.language);
                }
                _ => {}
            }
        }
        if matches!(self, Self::RateLimit) && self.selected(p) == Some(5) {
            if let Some(rate) = p.download.and_then(|d| d.bandwidth_limit_bytes_per_second) {
                return format_rate(rate);
            }
        }
        self.selected(p)
            .and_then(|index| self.labels(p.language).get(index).copied())
            .unwrap_or(p.language.text("不可用", "Unavailable"))
            .to_owned()
    }
}
fn recording_countdown_label(seconds: u32, language: Language) -> String {
    format!(
        "{} {}",
        seconds,
        language.text("秒", if seconds == 1 { "second" } else { "seconds" })
    )
}
fn format_rate(bytes: u64) -> String {
    if bytes % 1_000_000 == 0 {
        format!("{} MB/s", bytes / 1_000_000)
    } else {
        format!(
            "{}.{:01} MB/s",
            bytes / 1_000_000,
            (bytes % 1_000_000) / 100_000
        )
    }
}
fn parse_rate(text: &str) -> Result<u64, &'static str> {
    let value = text.trim();
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if whole.is_empty()
        || !whole.bytes().all(|c| c.is_ascii_digit())
        || fraction.len() > 1
        || !fraction.bytes().all(|c| c.is_ascii_digit())
    {
        return Err("Use 0.1–10000 MB/s, with at most one decimal place.");
    }
    let whole = whole.parse::<u64>().map_err(|_| "Rate is out of range.")?;
    let tenth = if fraction.is_empty() {
        0
    } else {
        u64::from(fraction.as_bytes()[0] - b'0')
    };
    let bytes = whole
        .checked_mul(1_000_000)
        .and_then(|value| value.checked_add(tenth * 100_000))
        .ok_or("Rate is out of range.")?;
    if !(100_000..=10_000_000_000).contains(&bytes) {
        return Err("Rate is out of range.");
    }
    Ok(bytes)
}

impl SettingsWindow {
    pub(super) fn reload_notes_preferences(&mut self) {
        if self.projection.preview {
            self.projection.notes = Some(NotesPreferences::default());
            return;
        }
        let result = self
            .projection
            .notes_root
            .as_ref()
            .ok_or_else(|| "无法读取便签数据位置 / Notes data location unavailable".to_owned())
            .and_then(|root| ameow_next::notes::store::Store::new(root).preferences());
        match result {
            Ok(p) => {
                self.projection.notes = Some(p);
                self.projection.notes_error = None;
            }
            Err(error) => {
                self.projection.notes = None;
                self.projection.notes_error = Some(error);
            }
        }
    }
    pub(super) fn save_note_change(
        &mut self,
        change: impl FnOnce(&mut NotesPreferences),
        cx: &mut Context<Self>,
    ) {
        if self.projection.preview {
            return;
        }
        let result = self
            .projection
            .notes_root
            .as_ref()
            .ok_or_else(|| "Notes data location unavailable".to_owned())
            .and_then(|root| ameow_next::notes::store::Store::new(root).update_preferences(change));
        match result {
            Ok(next) => {
                self.projection.notes_error = self.main
                    .update(cx, |main, cx| main.refresh_notes_preferences(&next, cx))
                    .unwrap_or_else(|error| Err(error.to_string())).err();
                self.projection.notes = Some(next);
            }
            Err(error) => self.projection.notes_error = Some(error),
        }
        cx.notify();
    }
    pub(super) fn save_download_preferences(
        &mut self,
        next: DownloadPreferences,
        cx: &mut Context<Self>,
    ) {
        if self.projection.preview {
            return;
        }
        let accepted = self
            .main
            .update(cx, |main, cx| {
                let now = main.now();
                let accepted = main
                    .downloads
                    .as_mut()
                    .is_some_and(|ui| ui.request_download_preferences(next, now));
                cx.notify();
                accepted
            })
            .unwrap_or(false);
        if !accepted {
            self.notice = Some((
                self.projection
                    .language
                    .text(
                        "当前无法保存，请稍后重试。",
                        "Cannot save now. Try again shortly.",
                    )
                    .into(),
                true,
            ));
        }
        cx.notify();
    }
    pub(super) fn select_additional_option(
        &mut self,
        kind: PreferenceKind,
        index: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        match kind {
            PreferenceKind::RecordingFps
            | PreferenceKind::RecordingQuality
            | PreferenceKind::RecordingCountdown => {
                if let Some(change) = super::capture_page_ui::recording_choice(kind, index) {
                    self.save_recording_change(change, cx);
                }
            }
            PreferenceKind::Concurrent
            | PreferenceKind::Connections
            | PreferenceKind::RateLimit => {
                if let Some(mut next) = self.projection.download {
                    match kind {
                        PreferenceKind::Concurrent => next.concurrent_downloads = index as u8 + 1,
                        PreferenceKind::Connections => {
                            next.connections_per_task = [1, 2, 4, 8, 16][index]
                        }
                        PreferenceKind::RateLimit => {
                            if index == 5 {
                                return true;
                            }
                            next.bandwidth_limit_bytes_per_second = [
                                None,
                                Some(1_000_000),
                                Some(2_000_000),
                                Some(5_000_000),
                                Some(10_000_000),
                            ][index];
                        }
                        _ => unreachable!(),
                    }
                    self.save_download_preferences(next, cx);
                }
            }
            PreferenceKind::NoteSize => {
                if let Some(&size) = NotesPreferences::FONT_SIZES.get(index) {
                    self.save_note_change(|p| p.font_size = size, cx);
                }
            }
            PreferenceKind::NoteFont => self.save_note_change(
                |p| {
                    p.reading_font = [
                        ReadingFont::System,
                        ReadingFont::Monospace,
                        ReadingFont::Serif,
                    ][index]
                },
                cx,
            ),
            PreferenceKind::NoteLine => self.save_note_change(
                |p| {
                    p.line_spacing = [
                        LineSpacing::Compact,
                        LineSpacing::Standard,
                        LineSpacing::Relaxed,
                    ][index]
                },
                cx,
            ),
            PreferenceKind::NoteRetention => self.save_note_change(
                |p| {
                    p.retention = [
                        Retention::Manual,
                        Retention::Days7,
                        Retention::Days30,
                        Retention::Days90,
                    ][index]
                },
                cx,
            ),
            _ => return false,
        }
        true
    }
    pub(super) fn download_network_section(&self, cx: &mut Context<Self>) -> Div {
        let l = self.projection.language;
        let enabled =
            self.projection.download.is_some() && !self.projection.pending && !self.picker_pending;
        let row = |label: &'static str,
                   help_id: &'static str,
                   help: &'static str,
                   index: usize,
                   cx: &mut Context<Self>| {
            div()
                .min_h(px(38.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .items_center()
                        .gap(px(3.))
                        .child(label)
                        .child(self.help_button(help_id, label, help.into(), cx)),
                )
                .child(self.preference_select(index, label, enabled, cx))
        };
        div().child(self.group_separator()).child(self.group_heading(l.text("网络与并发","Network & concurrency")))
            .child(row(l.text("同时下载数","Concurrent downloads"),"concurrent-downloads-help",l.text("同时运行的任务上限。超出上限的任务会排队；降低上限不会中止运行中的任务。","Maximum active tasks; remaining tasks wait. Lowering the limit lets active tasks finish."),5,cx))
            .child(row(l.text("单任务连接数","Connections per task"),"connections-per-task-help",l.text("单个任务的连接或分片并发上限，新传输时生效。站点可能限制实际数量。","Maximum connections or parallel fragments per task, applied to new transfers. Sites may impose a lower limit."),6,cx))
            .child(row(l.text("下载限速","Download speed limit"),"download-rate-help",l.text("所有下载任务共用此速度上限，适用于 HTTP/HTTPS 下载；其他传输协议不受此限制。","All tasks share this speed limit for HTTP/HTTPS downloads. Other transfer protocols are not limited."),7,cx))
    }
    pub(super) fn open_rate_limit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rate_error = None;
        let rate = self
            .projection
            .download
            .and_then(|d| d.bandwidth_limit_bytes_per_second)
            .unwrap_or(1_000_000);
        let text = format_rate(rate).trim_end_matches(" MB/s").to_owned();
        self.rate_input
            .update(cx, |input, cx| input.set_value(text, window, cx));
        self.overlay = Some(maintenance::Overlay::RateLimit);
        let focus = self.rate_input.focus_handle(cx);
        self.control_focus
            .borrow_mut()
            .insert("rate-limit-input".into(), focus.clone());
        window.focus(&focus, cx);
        cx.notify();
    }
    pub(super) fn rate_limit_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().child(Input::new(&self.rate_input)))
                    .child("MB/s"),
            )
            .child(div().text_size(px(12.)).text_color(p.neutral).child(l.text(
                "0.1–10000 MB/s，最多一位小数。",
                "0.1–10000 MB/s, at most one decimal place.",
            )))
            .when_some(self.rate_error.as_ref(), |s, error| {
                s.child(inline_notice(p, error.clone(), true))
            })
            .child(div().flex().justify_end().child(self.button(
                "save-rate-limit",
                l.text("保存", "Save"),
                !self.projection.pending,
                ButtonStyle::Standard,
                cx,
                |this, window, cx| match parse_rate(this.rate_input.read(cx).value().as_str()) {
                    Ok(bytes) => {
                        if let Some(mut next) = this.projection.download {
                            next.bandwidth_limit_bytes_per_second = Some(bytes);
                            this.save_download_preferences(next, cx);
                            this.close_settings_overlay(window, cx);
                        }
                    }
                    Err(_) => {
                        this.rate_error = Some(
                            this.projection
                                .language
                                .text(
                                    "请输入 0.1–10000 MB/s，最多一位小数。",
                                    "Enter 0.1–10000 MB/s, with at most one decimal place.",
                                )
                                .into(),
                        );
                        cx.notify();
                    }
                },
            )))
            .into_any_element()
    }
    pub(super) fn notes_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.projection.language;
        let enabled = self.projection.notes.is_some();
        let p = self.projection.notes.clone().unwrap_or_default();
        let toggle = |id: &'static str,
                      label: &'static str,
                      on: bool,
                      field: fn(&mut NotesPreferences) -> &mut bool,
                      cx: &mut Context<Self>| {
            self.settings_switch(id, label, on, enabled, cx, move |this, cx| {
                this.save_note_change(|p| *field(p) = !on, cx)
            })
        };
        div().flex().flex_col().child(self.group_heading(l.text("阅读显示","Reading")))
            .child(self.settings_row(l.text("显示字号","Text size"),self.preference_select(8,l.text("显示字号","Text size"),enabled,cx)))
            .child(self.settings_row(l.text("阅读字体","Reading font"),self.preference_select(9,l.text("阅读字体","Reading font"),enabled,cx)))
            .child(self.settings_row(l.text("阅读行距","Line spacing"),self.preference_select(10,l.text("阅读行距","Line spacing"),enabled,cx)))
            .child(self.group_separator()).child(self.group_heading(l.text("窗口与隐私","Window & privacy")))
            .child(self.settings_row(l.text("随内容调整高度","Size height to content"),toggle("notes-auto-height",l.text("随内容调整高度","Size height to content"),p.auto_height,|p|&mut p.auto_height,cx)))
            .child(div().min_h(px(38.)).flex().items_center().justify_between().gap(px(10.))
                .child(div().flex_1().flex().items_center().gap(px(3.)).child(l.text("采集时隐藏便签","Hide notes from capture"))
                    .child(self.help_button("notes-capture-help",l.text("采集隐藏说明","Capture hiding help"),l.text("Ameow 采集时暂时隐藏便签，结束后恢复。其他应用的屏幕共享不会因此隐藏便签。","Temporarily hides notes during Ameow capture and restores them afterward. Screen sharing by other apps is unaffected.").into(),cx)))
                .child(toggle("notes-capture-hidden",l.text("采集时隐藏便签","Hide notes from capture"),p.hide_during_capture,|p|&mut p.hide_during_capture,cx)))
            .child(self.group_separator()).child(self.group_heading(l.text("数据","Data")))
            .child(self.settings_row(l.text("最近删除保留","Keep deleted notes"),self.preference_select(11,l.text("最近删除保留","Keep deleted notes"),enabled,cx)))
            .child(self.notes_data_actions(cx))
            .child(self.notice_bar("notes-preferences-error",self.projection.notes_error.clone().map(|e|(e,true))))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use ameow_next::cat_appearance::CatAppearance;
    #[test]
    fn cat_menu_labels_follow_preview_order() {
        for (language, huajuan, waipi) in [(Language::Chinese, "花卷", "歪皮"), (Language::English, "Huajuan", "Waipi")] {
            let labels = PreferenceKind::TrayIcon.labels(language);
            assert_eq!(labels.len(), CatAppearance::ALL.len());
            assert_eq!(labels[CatAppearance::Huajuan.index()], huajuan);
            assert_eq!(labels[CatAppearance::Waipi.index()], waipi);
            assert_eq!(labels[CatAppearance::Jojo.index()], "JOJO");
            assert_eq!(labels[CatAppearance::Huoguo.index()], language.text("火锅", "Huoguo"));
        }
    }
    #[test]
    fn nonpreset_countdown_is_readable_in_both_languages() {
        assert_eq!(recording_countdown_label(1, Language::English), "1 second");
        assert_eq!(recording_countdown_label(7, Language::English), "7 seconds");
        assert_eq!(recording_countdown_label(1, Language::Chinese), "1 秒");
    }
    #[test]
    fn pending_download_save_does_not_block_independent_preferences() {
        for kind in PreferenceKind::ALL {
            assert!(!kind.blocked_by_save(false));
            let independent = matches!(
                kind,
                PreferenceKind::NoteSize
                    | PreferenceKind::NoteFont
                    | PreferenceKind::NoteLine
                    | PreferenceKind::NoteRetention
                    | PreferenceKind::RecordingFps
                    | PreferenceKind::RecordingQuality
                    | PreferenceKind::RecordingCountdown
            );
            assert_eq!(kind.blocked_by_save(true), !independent, "{}", kind.id());
        }
    }
    #[test]
    fn note_size_menu_keeps_the_persisted_order() {
        for language in [Language::Chinese, Language::English] {
            assert_eq!(
                PreferenceKind::NoteSize.labels(language),
                ["13 px", "15 px", "17 px", "19 px"]
            );
        }
    }
    #[test]
    fn custom_limit_preserves_tenths_and_rejects_out_of_range_or_extra_precision() {
        assert_eq!(parse_rate("0.1"), Ok(100_000));
        assert_eq!(parse_rate("3.5"), Ok(3_500_000));
        assert_eq!(parse_rate("10000"), Ok(10_000_000_000));
        for value in [
            "0",
            "0.01",
            "10000.1",
            "-1",
            "1e3",
            "NaN",
            "",
            "18446744073709551615",
        ] {
            assert!(parse_rate(value).is_err(), "{value}");
        }
    }
}
impl SettingsWindow {
    pub(super) fn notes_data_actions(&self, cx: &mut Context<Self>) -> Div {
        let l = self.projection.language;
        let enabled = self.projection.notes_root.is_some()
            && !self.notes_data_pending
            && !self.projection.preview;
        div()
            .child(
                self.settings_row(
                    l.text("全部便签", "All notes"),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(self.button(
                            "backup-notes",
                            l.text("备份…", "Back up…"),
                            enabled,
                            ButtonStyle::Standard,
                            cx,
                            |this, _, cx| this.choose_notes_archive(false, cx),
                        ))
                        .child(self.button(
                            "restore-notes",
                            l.text("恢复…", "Restore…"),
                            enabled,
                            ButtonStyle::Standard,
                            cx,
                            |this, _, cx| this.choose_notes_archive(true, cx),
                        ))
                        .into_any_element(),
                ),
            )
            .child(self.notice_bar("notes-data-result", self.notes_data_notice.clone()))
    }
    fn choose_notes_archive(&mut self, restore: bool, cx: &mut Context<Self>) {
        if self.notes_data_pending || self.projection.preview {
            return;
        }
        self.notes_data_pending = true;
        self.notes_data_notice = None;
        let l = self.projection.language;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: restore,
            directories: !restore,
            multiple: false,
            prompt: Some(
                if restore {
                    l.text("选择便签备份 ZIP", "Choose Notes backup ZIP")
                } else {
                    l.text("选择备份保存文件夹", "Choose backup folder")
                }
                .into(),
            ),
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                let path = match result {
                    Ok(Ok(None)) => {
                        this.notes_data_pending = false;
                        cx.notify();
                        return;
                    }
                    Ok(Ok(Some(mut paths))) if paths.len() == 1 => paths.remove(0),
                    _ => {
                        this.notes_data_pending = false;
                        this.notes_data_notice = Some((
                            this.projection
                                .language
                                .text(
                                    "无法读取所选位置，请重试。",
                                    "Cannot read the selection. Try again.",
                                )
                                .into(),
                            true,
                        ));
                        cx.notify();
                        return;
                    }
                };
                this.start_notes_archive(path, restore, cx);
            });
        })
        .detach();
    }
    pub(super) fn start_notes_archive(
        &mut self,
        path: PathBuf,
        restore: bool,
        cx: &mut Context<Self>,
    ) {
        self.notes_data_pending = true;
        self.notes_data_notice = None;
        let owner = cx.weak_entity();
        let result = self
            .main
            .update(cx, |main, cx| {
                if restore {
                    main.restore_notes_from(path, cx, move |result, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.notes_data_pending = false;
                            this.notes_data_notice = Some(match result {
                                Ok(ids) => (
                                    format!(
                                        "{} {}",
                                        this.projection
                                            .language
                                            .text("已恢复为新便签：", "Restored as new notes:"),
                                        ids.len()
                                    ),
                                    false,
                                ),
                                Err(error) => (error, true),
                            });
                            this.reload_notes_preferences();
                            cx.notify();
                        });
                    })
                } else {
                    main.backup_notes_to(path, cx, move |result, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.notes_data_pending = false;
                            this.notes_data_notice = Some(match result {
                                Ok(path) => (
                                    format!(
                                        "{} {}",
                                        this.projection
                                            .language
                                            .text("备份已保存：", "Backup saved:"),
                                        path.display()
                                    ),
                                    false,
                                ),
                                Err(error) => (error, true),
                            });
                            cx.notify();
                        });
                    })
                }
            })
            .unwrap_or_else(|error| Err(error.to_string()));
        if let Err(error) = result {
            self.notes_data_pending = false;
            self.notes_data_notice = Some((error, true));
        }
        cx.notify();
    }
}
