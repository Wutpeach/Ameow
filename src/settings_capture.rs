use super::*;
use ameow_next::screen_recording::{RecordingPreferences, RecordingQuality};

#[derive(Clone, Copy)]
pub(super) enum RecordingChange {
    SystemAudio,
    Cursor,
    Clicks,
    Fps(u32),
    Quality(RecordingQuality),
    Countdown(u32),
}

impl RecordingChange {
    fn apply(self, preferences: &mut RecordingPreferences) {
        match self {
            Self::SystemAudio => preferences.system_audio = !preferences.system_audio,
            Self::Cursor => preferences.cursor = !preferences.cursor,
            Self::Clicks => preferences.clicks = !preferences.clicks,
            Self::Fps(value) => preferences.fps = value,
            Self::Quality(value) => preferences.quality = value,
            Self::Countdown(value) => preferences.countdown = value,
        }
    }
}

pub(super) fn recording_choice(kind: PreferenceKind, index: usize) -> Option<RecordingChange> {
    match kind {
        PreferenceKind::RecordingFps => [24, 30, 60].get(index).copied().map(RecordingChange::Fps),
        PreferenceKind::RecordingQuality => [
            RecordingQuality::Compact,
            RecordingQuality::Standard,
            RecordingQuality::High,
        ]
        .get(index)
        .copied()
        .map(RecordingChange::Quality),
        PreferenceKind::RecordingCountdown => [0, 3, 5]
            .get(index)
            .copied()
            .map(RecordingChange::Countdown),
        _ => None,
    }
}

#[cfg(test)]
mod recording_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn recording_defaults_save_and_reload_without_changing_capture_settings() {
        let root = tempfile::tempdir().unwrap();
        let mut preferences = ameow_next::screen_tools::Preferences::default();
        preferences.selection_help = true;
        let shortcut = preferences.screenshot_shortcut.clone();
        for change in [
            RecordingChange::SystemAudio,
            RecordingChange::Cursor,
            RecordingChange::Clicks,
            recording_choice(PreferenceKind::RecordingFps, 2).unwrap(),
            recording_choice(PreferenceKind::RecordingQuality, 2).unwrap(),
            recording_choice(PreferenceKind::RecordingCountdown, 2).unwrap(),
        ] {
            change.apply(&mut preferences.recording);
        }
        preferences.persist(root.path()).unwrap();
        let saved = ameow_next::screen_tools::Preferences::load(root.path()).unwrap();
        assert_eq!(
            saved.recording,
            RecordingPreferences {
                system_audio: false,
                cursor: false,
                clicks: true,
                fps: 60,
                quality: RecordingQuality::High,
                countdown: 5,
            }
        );
        assert!(saved.selection_help);
        assert_eq!(saved.screenshot_shortcut, shortcut);
    }

    #[test]
    fn existing_nonpreset_values_survive_unrelated_changes() {
        let root = tempfile::tempdir().unwrap();
        let mut preferences = ameow_next::screen_tools::Preferences::default();
        preferences.recording.fps = 48;
        preferences.recording.countdown = 7;
        RecordingChange::Clicks.apply(&mut preferences.recording);
        preferences.persist(root.path()).unwrap();
        let saved = ameow_next::screen_tools::Preferences::load(root.path()).unwrap();
        assert_eq!((saved.recording.fps, saved.recording.countdown), (48, 7));
        assert!(saved.recording.clicks);
        assert!(recording_choice(PreferenceKind::RecordingFps, 3).is_none());
        assert!(recording_choice(PreferenceKind::RecordingCountdown, 3).is_none());
    }
}

impl SettingsWindow {
    pub(super) fn save_recording_change(
        &mut self,
        change: RecordingChange,
        cx: &mut Context<Self>,
    ) {
        if self.projection.preview {
            return;
        }
        let result = self
            .main
            .update(cx, |main, cx| {
                let mut next = main
                    .screens
                    .as_ref()
                    .and_then(|screens| screens.preferences.clone())
                    .ok_or("Screen settings unavailable")?;
                change.apply(&mut next.recording);
                main.save_screen_preferences(next, cx)
            })
            .unwrap_or_else(|error| Err(error.to_string()));
        self.notice = result.err().map(|error| {
            let language = self.projection.language;
            let message = if error.starts_with("E_SCREEN_SETTINGS_CHANGED") {
                language
                    .text(
                        "采集设置已更改，请重新读取后重试。",
                        "Capture settings changed. Reload settings and try again.",
                    )
                    .to_owned()
            } else if error == "busy" {
                language
                    .text(
                        "采集设置正忙，请稍后重试。",
                        "Capture settings are busy. Try again shortly.",
                    )
                    .to_owned()
            } else {
                error
            };
            (message, true)
        });
        cx.notify();
    }

    pub(super) fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.wheel.clear();
        self.page = page;
        self.notices_open = false;
        self.overlay = None;
        self.help_open = None;
        self.component_menu_open = false;
        self.browser_ui.clear_menu();
        self.notice = None;
        for select in &mut self.selects {
            select.open = false;
        }
        self.scroll.set_offset(point(px(0.), px(0.)));
        if page == Page::Notes {
            self.reload_notes_preferences();
        }
        #[cfg(target_os = "macos")]
        if page == Page::Capture {
            self.refresh_capture_permissions();
        }
        cx.notify();
    }
    pub(super) fn reload_capture_settings(&mut self, cx: &mut Context<Self>) {
        self.cancel_shortcut(cx);
        let result = self
            .main
            .update(cx, |main, cx| main.reload_screen_preferences(cx))
            .unwrap_or_else(|error| Err(error.to_string()));
        self.notice = result.err().map(|error| (error, true));
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }
    fn capture_recovery(&self, error: String, cx: &mut Context<Self>) -> Div {
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        let binding_error = matches!(
            error.as_str(),
            "duplicate"
                | "unsupported"
                | "reserved"
                | "platform"
                | "taken"
                | "save"
                | "save-restore"
                | "taken-restore"
                | "register-restore"
        );
        let message = if binding_error {
            crate::global_shortcut::error_text(&error, l)
        } else {
            error
        };
        div()
            .mt(px(8.))
            .child(inline_notice(p, message, true))
            .child(
                div()
                    .mt(px(8.))
                    .flex()
                    .justify_end()
                    .gap(px(6.))
                    .when(binding_error, |s| {
                        s.child(self.button(
                            "capture-shortcut-settings",
                            l.text("修改快捷键…", "Change shortcuts…"),
                            true,
                            ButtonStyle::Standard,
                            cx,
                            |this, _, cx| {
                                this.finish_shortcut(cx);
                                this.show_page(Page::Shortcuts, cx);
                            },
                        ))
                    })
                    .child(self.button(
                        "capture-reload",
                        l.text("重新读取设置", "Reload settings"),
                        !self.projection.preview,
                        ButtonStyle::Standard,
                        cx,
                        |this, _, cx| this.reload_capture_settings(cx),
                    )),
            )
    }
    pub(super) fn capture_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.projection.language;
        let Some(preferences) = &self.projection.screen else {
            let page = div()
                .child(self.group_heading(l.text("截图与录屏", "Screen tools")))
                .child(
                    self.capture_recovery(
                        self.notice
                            .as_ref()
                            .map(|(message, _)| message.clone())
                            .or_else(|| self.projection.screen_notice.clone())
                            .unwrap_or_else(|| {
                                l.text(
                                    "采集设置暂不可用，请重新读取。",
                                    "Screen settings are unavailable. Reload settings.",
                                )
                                .into()
                            }),
                        cx,
                    ),
                );
            #[cfg(target_os = "macos")]
            {
                return page
                    .child(self.capture_permission_controls(cx))
                    .into_any_element();
            }
            #[cfg(not(target_os = "macos"))]
            return page.into_any_element();
        };
        let recording = preferences.recording;
        let enabled = !self.projection.preview;
        let mut page = div()
            .flex()
            .flex_col()
            .child(self.group_heading(l.text("录屏默认设置", "Recording defaults")))
            .child(self.settings_row(
                l.text("帧率", "Frame rate"),
                self.preference_select(
                    PreferenceKind::RecordingFps as usize,
                    l.text("帧率", "Frame rate"),
                    enabled,
                    cx,
                ),
            ))
            .child(self.settings_row(
                l.text("画质", "Quality"),
                self.preference_select(
                    PreferenceKind::RecordingQuality as usize,
                    l.text("画质", "Quality"),
                    enabled,
                    cx,
                ),
            ))
            .child(self.settings_row(
                l.text("倒计时", "Countdown"),
                self.preference_select(
                    PreferenceKind::RecordingCountdown as usize,
                    l.text("倒计时", "Countdown"),
                    enabled,
                    cx,
                ),
            ))
            .child(self.settings_row(
                l.text("系统声音", "System audio"),
                self.settings_switch(
                    "recording-system-audio",
                    l.text("系统声音", "System audio"),
                    recording.system_audio,
                    enabled,
                    cx,
                    |this, cx| this.save_recording_change(RecordingChange::SystemAudio, cx),
                ),
            ))
            .child(self.settings_row(
                l.text("显示鼠标指针", "Show pointer"),
                self.settings_switch(
                    "recording-cursor",
                    l.text("显示鼠标指针", "Show pointer"),
                    recording.cursor,
                    enabled,
                    cx,
                    |this, cx| this.save_recording_change(RecordingChange::Cursor, cx),
                ),
            ))
            .child(self.settings_row(
                l.text("显示点击效果", "Show clicks"),
                self.settings_switch(
                    "recording-clicks",
                    l.text("显示点击效果", "Show clicks"),
                    recording.clicks,
                    enabled,
                    cx,
                    |this, cx| this.save_recording_change(RecordingChange::Clicks, cx),
                ),
            ));
        if let Some(error) = self
            .notice
            .as_ref()
            .filter(|(_, danger)| *danger)
            .map(|(message, _)| message.clone())
            .or_else(|| self.projection.screen_notice.clone())
        {
            page = page.child(self.capture_recovery(error, cx));
        }
        #[cfg(target_os = "macos")]
        {
            page = page.child(self.capture_permission_controls(cx));
        }
        page.into_any_element()
    }
}
#[cfg(target_os = "macos")]
impl SettingsWindow {
    pub(super) fn refresh_capture_permissions(&mut self) {
        self.capture_permissions = ameow_next::screen_capture::permissions();
        if self.capture_permissions.0 {
            self.capture_permission_notice = None;
        }
    }
    fn capture_permission_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        let (screen, accessibility) = self.capture_permissions;
        let mut page = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.group_separator())
            .child(self.group_heading(l.text("采集权限", "Capture permissions")))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.neutral)
                    .child(if screen {
                        l.text("屏幕录制：已允许", "Screen recording: allowed")
                    } else {
                        l.text("屏幕录制：未允许", "Screen recording: not allowed")
                    }),
            );
        if !screen {
            page=page.child(div().flex().flex_wrap().gap(px(6.))
                .child(self.button("capture-request-permission",l.text("请求屏幕录制权限","Request screen recording access"),true,ButtonStyle::Standard,cx,
                    |this,_,cx|{
                        this.finish_shortcut(cx);
                        let granted=ameow_next::screen_capture::request_screen_permission();
                        this.refresh_capture_permissions();
                        if !granted&&!this.capture_permissions.0{
                            this.capture_permission_notice=Some(this.projection.language.text("尚未获得屏幕录制权限，请在系统设置中允许后重试。","Screen recording access is not granted. Allow it in System Settings and retry.").into());
                        }
                        cx.notify();
                    }))
                .child(self.button("capture-open-screen-permission",l.text("打开屏幕录制设置","Open screen recording settings"),true,ButtonStyle::Standard,cx,
                    |_,_,cx|cx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"))));
        }
        if let Some(notice) = &self.capture_permission_notice {
            page = page.child(inline_notice(p, notice.clone(), true));
        }
        page = page.child(
            div()
                .text_size(px(12.))
                .text_color(p.neutral)
                .child(if accessibility {
                    l.text("辅助功能：已允许", "Accessibility: allowed")
                } else {
                    l.text(
                        "辅助功能：未允许，仍可手动框选",
                        "Accessibility: not allowed; manual selection is available",
                    )
                }),
        );
        if !accessibility {
            page=page.child(div().flex().justify_end().child(self.button("capture-open-accessibility",l.text("打开辅助功能设置","Open Accessibility settings"),true,ButtonStyle::Standard,cx,
                |_,_,cx|cx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"))));
        }
        page.into_any_element()
    }
}
