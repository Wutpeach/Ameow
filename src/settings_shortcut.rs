use super::*;
use ameow_next::shortcut::{ShortcutChord, ShortcutPlatform, ShortcutPreference};

#[derive(serde::Serialize)]
#[serde(untagged)]
pub(super) enum ShortcutNotice {
    Entry(String),
    Save(String),
}
impl ShortcutNotice {
    pub(super) fn code(&self) -> &str {
        match self { Self::Entry(code) | Self::Save(code) => code }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ShortcutTarget {
    Summon,
    Capture,
    StopRecording,
    Notes,
}
impl ShortcutTarget {
    pub const ALL: [Self; 4] = [
        Self::Summon,
        Self::Capture,
        Self::StopRecording,
        Self::Notes,
    ];
    pub fn record_id(self) -> &'static str {
        match self {
            Self::Summon => "shortcut-record",
            Self::Capture => "capture-shortcut-record",
            Self::StopRecording => "stop-shortcut-record",
            Self::Notes => "notes-shortcut-record",
        }
    }
    fn clear_id(self) -> &'static str {
        match self {
            Self::Summon => "shortcut-clear",
            Self::Capture => "capture-shortcut-clear",
            Self::StopRecording => "stop-shortcut-clear",
            Self::Notes => "notes-shortcut-clear",
        }
    }
    fn feedback_id(self) -> &'static str {
        match self {
            Self::Summon => "shortcut",
            Self::Capture => "capture-shortcut",
            Self::StopRecording => "stop-shortcut",
            Self::Notes => "notes-shortcut",
        }
    }
    fn title(self, l: Language) -> &'static str {
        match self {
            Self::Summon => "Ameow",
            Self::Capture => l.text("截图与录屏", "Screen capture"),
            Self::StopRecording => l.text("录屏", "Recording"),
            Self::Notes => l.text("便签", "Notes"),
        }
    }
    fn scope(self, l: Language) -> &'static str {
        match self {
            Self::Summon => l.text("全局", "Global"),
            Self::Capture => l.text("全局 · 采集功能启用时", "Global · while enabled"),
            Self::StopRecording => l.text("仅录制期间", "During recording only"),
            Self::Notes => l.text("全局 · 便签启用时", "Global · while enabled"),
        }
    }
    pub fn default_preference(self) -> ShortcutPreference {
        match self {
            Self::Summon => ShortcutPreference::default(),
            Self::Notes => ShortcutPreference::notes_default(),
            Self::Capture => ameow_next::screen_tools::Preferences::default().screenshot_shortcut,
            Self::StopRecording => ameow_next::screen_tools::Preferences::default().stop_shortcut,
        }
    }
    fn screen(self) -> bool {
        matches!(self, Self::Capture | Self::StopRecording)
    }
}

fn keycaps(chord: &ShortcutChord) -> Vec<String> {
    let mac = chord.platform == ShortcutPlatform::Macos;
    let mut keys = Vec::new();
    for (pressed, windows, macos) in [
        (chord.control, "Ctrl", "⌃"),
        (chord.alt, "Alt", "⌥"),
        (chord.shift, "Shift", "⇧"),
        (chord.command, "Win", "⌘"),
    ] {
        if pressed {
            keys.push(if mac { macos } else { windows }.to_owned());
        }
    }
    keys.push(chord.key.to_ascii_uppercase());
    keys
}

impl SettingsWindow {
    fn shortcut_preference(&self, target: ShortcutTarget) -> Option<ShortcutPreference> {
        match target {
            ShortcutTarget::Summon => self.projection.shortcut.clone(),
            ShortcutTarget::Notes => self.projection.notes_shortcut.clone(),
            ShortcutTarget::Capture => self
                .projection
                .screen
                .as_ref()
                .map(|p| p.screenshot_shortcut.clone()),
            ShortcutTarget::StopRecording => self
                .projection
                .screen
                .as_ref()
                .map(|p| p.stop_shortcut.clone()),
        }
    }
    pub(super) fn clear_shortcut(&mut self, target: ShortcutTarget, cx: &mut Context<Self>) {
        self.cancel_shortcut(cx);
        self.shortcut_target = target;
        self.save_shortcut(ShortcutPreference { chord: None }, cx);
    }
    pub(crate) fn shortcut_blocked(&self) -> bool {
        self.picker_pending || self.shortcut_recording
    }
    fn release_shortcut_capture(&mut self, cx: &mut Context<Self>) {
        if self.projection.preview {
            return;
        }
        let screen = self.shortcut_target.screen();
        let _ = self.main.update(cx, |main, cx| {
            if screen {
                main.screen_end_shortcut(cx);
            } else {
                main.resume_shortcuts();
            }
            cx.notify();
        });
    }
    pub(super) fn cancel_shortcut(&mut self, cx: &mut Context<Self>) {
        if !self.shortcut_recording && self.shortcut_draft.is_none() {
            return;
        }
        self.shortcut_recording = false;
        self.shortcut_draft = None;
        self.shortcut_notice = None;
        self.release_shortcut_capture(cx);
        cx.notify();
    }
    pub(super) fn finish_shortcut(&mut self, cx: &mut Context<Self>) {
        if !self.shortcut_recording && self.shortcut_draft.is_none() {
            return;
        }
        self.shortcut_recording = false;
        if let Some(chord) = self.shortcut_draft.take() {
            self.save_shortcut(ShortcutPreference { chord: Some(chord) }, cx);
        } else {
            self.release_shortcut_capture(cx);
            cx.notify();
        }
    }
    pub(super) fn begin_shortcut(
        &mut self,
        target: ShortcutTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.projection.pending || self.picker_pending || self.shortcut_reset_waiting.is_some() {
            return;
        }
        self.finish_shortcut(cx);
        let accepted = self.projection.preview
            || self
                .main
                .update(cx, |main, cx| {
                    if target.screen() {
                        main.screen_begin_shortcut(cx)
                    } else if main.notes_quit != crate::notes_window::QuitState::Open
                        || main.shortcut.is_pending()
                        || main.notes_shortcut.is_pending()
                        || main.screens.as_ref().is_some_and(|s| s.shortcut_editing())
                    {
                        false
                    } else {
                        main.suspend_shortcuts();
                        cx.notify();
                        true
                    }
                })
                .unwrap_or(false);
        if !accepted {
            self.shortcut_notice = Some(ShortcutNotice::Entry("busy".into()));
            cx.notify();
            return;
        }
        self.shortcut_target = target;
        self.shortcut_recording = true;
        self.shortcut_draft = None;
        self.shortcut_notice = None;
        self.copy_feedback.remove(target.feedback_id());
        for select in &mut self.selects {
            select.open = false;
        }
        if let Some(focus) = self.control_focus.borrow().get(target.record_id()) {
            window.focus(focus, cx);
        }
        cx.notify();
    }
    pub(super) fn shortcut_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.keystroke.key == "escape"
            && (self.shortcut_recording || self.shortcut_draft.is_some())
        {
            self.cancel_shortcut(cx);
            return true;
        }
        if !self.shortcut_recording {
            return false;
        }
        if event.keystroke.key == "tab" {
            self.finish_shortcut(cx);
            self.move_focus(event.keystroke.modifiers.shift, window, cx);
            return true;
        }
        if event.is_held {
            return true;
        }
        if matches!(
            event.keystroke.key.as_str(),
            "control" | "ctrl" | "alt" | "shift" | "cmd" | "super" | "win" | "fn"
        ) {
            return true;
        }
        match crate::global_shortcut::record(event) {
            Ok(chord) => {
                let pref = ShortcutPreference {
                    chord: Some(chord.clone()),
                };
                if ShortcutTarget::ALL.into_iter().any(|target| {
                    target != self.shortcut_target
                        && self
                            .shortcut_preference(target)
                            .is_some_and(|p| p.conflicts_with(&pref))
                }) {
                    self.shortcut_draft = None;
                    self.shortcut_notice = Some(ShortcutNotice::Entry("duplicate".into()));
                } else {
                    self.shortcut_draft = Some(chord);
                    self.shortcut_notice = None;
                }
            }
            Err(error) => {
                self.shortcut_draft = None;
                self.shortcut_notice = Some(ShortcutNotice::Entry(error));
            }
        }
        cx.notify();
        true
    }
    fn save_shortcut(&mut self, preference: ShortcutPreference, cx: &mut Context<Self>) {
        if self.projection.preview {
            self.cancel_shortcut(cx);
            return;
        }
        self.shortcut_recording = false;
        self.shortcut_draft = None;
        let target = self.shortcut_target;
        self.copy_feedback.remove(target.feedback_id());
        if self.projection.pending || self.picker_pending {
            self.release_shortcut_capture(cx);
            self.shortcut_notice = Some(ShortcutNotice::Save("busy".into()));
            cx.notify();
            return;
        }
        let result = self
            .main
            .update(cx, |main, cx| {
                if main.notes_quit != crate::notes_window::QuitState::Open {
                    return Err("closing".to_owned());
                }
                if target.screen() {
                    main.screen_end_shortcut(cx);
                    let mut next = main
                        .screens
                        .as_ref()
                        .and_then(|s| s.preferences.clone())
                        .ok_or("save")?;
                    match target {
                        ShortcutTarget::Capture => next.screenshot_shortcut = preference,
                        ShortcutTarget::StopRecording => next.stop_shortcut = preference,
                        _ => unreachable!(),
                    }
                    return main.save_screen_preferences(next, cx);
                }
                if !main.shortcut_allowed
                    || main.screens.as_ref().is_some_and(|s| s.shortcut_editing())
                {
                    return Err("busy".into());
                }
                let notes = target == ShortcutTarget::Notes;
                main.resume_shortcuts();
                if main
                    .screens
                    .as_ref()
                    .is_some_and(|s| s.conflicts_with(&preference))
                {
                    return Err("duplicate".into());
                }
                if main
                    .downloads
                    .as_ref()
                    .and_then(|ui| ui.settings())
                    .is_some_and(|settings| {
                        preference.conflicts_with(if notes {
                            &settings.shortcut
                        } else {
                            &settings.notes_shortcut
                        })
                    })
                {
                    return Err("duplicate".into());
                }
                let enabled = !notes || main.notes_enabled;
                let result = main
                    .shortcut_controller(notes)
                    .prepare_for(preference.clone(), enabled)
                    .and_then(|()| {
                        let now = main.now();
                        if main.downloads.as_mut().is_some_and(|ui| {
                            if notes {
                                ui.request_notes_shortcut(preference, now)
                            } else {
                                ui.request_shortcut(preference, now)
                            }
                        }) {
                            Ok(())
                        } else {
                            main.shortcut_controller(notes).complete(false);
                            Err(main
                                .shortcut_controller(notes)
                                .error
                                .clone()
                                .unwrap_or_else(|| "save".into()))
                        }
                    });
                cx.notify();
                result
            })
            .unwrap_or_else(|_| Err("save".into()));
        self.shortcut_notice = result.err().map(ShortcutNotice::Save);
        if self.shortcut_notice.is_some() {
            self.release_shortcut_capture(cx);
        } else if target.screen() {
            self.reset_copy_feedback_later(target.feedback_id(), cx);
        }
        cx.notify();
    }
    pub(super) fn change_notes_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.finish_shortcut(cx);
        let _ = self
            .main
            .update(cx, |main, cx| main.set_notes_enabled(enabled, cx));
    }
    fn reset_shortcuts(&mut self, cx: &mut Context<Self>) {
        self.cancel_shortcut(cx);
        self.shortcut_reset_queue = ShortcutTarget::ALL.into_iter().rev().collect();
        self.shortcut_reset_waiting = None;
        self.advance_shortcut_defaults(cx);
    }
    pub(super) fn advance_shortcut_defaults(&mut self, cx: &mut Context<Self>) {
        if let Some((target, preference)) = &self.shortcut_reset_waiting {
            if self.projection.pending
                || self.projection.shortcut_pending
                || self.projection.notes_shortcut_pending
            {
                return;
            }
            if self.shortcut_preference(*target).as_ref() != Some(preference) {
                self.shortcut_notice = Some(ShortcutNotice::Save("save".into()));
                self.shortcut_reset_queue.clear();
                self.shortcut_reset_waiting = None;
                return;
            }
            self.shortcut_reset_waiting = None;
        }
        while let Some(target) = self.shortcut_reset_queue.pop() {
            self.shortcut_target = target;
            let preference = target.default_preference();
            if self.shortcut_preference(target).as_ref() == Some(&preference) {
                continue;
            }
            self.save_shortcut(preference.clone(), cx);
            if self.shortcut_notice.is_some() {
                self.shortcut_reset_queue.clear();
                break;
            }
            self.shortcut_reset_waiting = Some((target, preference));
            break;
        }
    }
    pub(super) fn shortcut_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.projection.language;
        div()
            .flex()
            .flex_col()
            .children(
                ShortcutTarget::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(index, target)| self.shortcut_row(target, index > 0, cx)),
            )
            .child(self.notice_bar(
                "screen-shortcut-error",
                self.projection.screen_notice.as_ref().map(|error| {
                    (
                        format!(
                            "{} · {}",
                            l.text("截图与录屏", "Screen capture"),
                            crate::global_shortcut::error_text(error, l)
                        ),
                        true,
                    )
                }),
            ))
            .child(div().mt(px(8.)).flex().justify_end().child(self.button(
                "shortcut-defaults",
                l.text("恢复默认", "Restore defaults"),
                !self.projection.pending
                    && self.shortcut_reset_waiting.is_none()
                    && !self.projection.preview,
                ButtonStyle::Quiet,
                cx,
                |this, _, cx| this.reset_shortcuts(cx),
            )))
            .into_any_element()
    }
    fn shortcut_row(
        &self,
        target: ShortcutTarget,
        separator: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let source = self.shortcut_preference(target);
        let recording = self.shortcut_recording && self.shortcut_target == target;
        let combo = if recording {
            self.shortcut_draft.as_ref()
        } else {
            source.as_ref().and_then(|p| p.chord.as_ref())
        };
        let saving = match target {
            ShortcutTarget::Summon => self.projection.shortcut_pending,
            ShortcutTarget::Notes => self.projection.notes_shortcut_pending,
            _ => false,
        };
        let enabled = source.is_some()
            && !self.projection.pending
            && !saving
            && !self.picker_pending
            && !self.passive.get()
            && self.shortcut_reset_waiting.is_none();
        let error = if self.shortcut_target == target {
            self.shortcut_notice.as_ref().map(ShortcutNotice::code)
        } else {
            None
        }
        .or_else(|| match target {
            ShortcutTarget::Summon => self.projection.shortcut_error.as_deref(),
            ShortcutTarget::Notes => self.projection.notes_shortcut_error.as_deref(),
            _ => None,
        });
        let (container, focus) = self.control_container(target.record_id(), enabled, cx);
        let mut recorder = gpui_base::Button::new(target.record_id())
            .track_focus(&focus)
            .disabled(!enabled)
            .accessibility_label(format!("{} {}", l.text("修改", "Edit"), target.title(l)))
            .w_full()
            .h(px(32.))
            .px(px(7.))
            .rounded(px(10.))
            .border_1()
            .border_color(if error.is_some() {
                error_text(p)
            } else if recording {
                p.blue
            } else {
                material.control_edge()
            })
            .bg(material.control_fill())
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(px(12.))
            .text_color(p.primary_text())
            .when(enabled, |s| {
                s.cursor_pointer()
                    .hover(move |s| s.bg(material.control_hover()))
                    .when(self.keyboard_focus, |s| {
                        s.focus(move |s| s.border_color(p.blue))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.begin_shortcut(target, window, cx)
                    }))
            });
        if let Some(chord) = combo {
            recorder = recorder.children(keycaps(chord).into_iter().map(|key| {
                div()
                    .min_w(px(18.))
                    .h(px(20.))
                    .px(px(4.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(material.control_edge())
                    .bg(material.control_fill())
                    .text_size(px(11.))
                    .line_height(px(18.))
                    .text_center()
                    .child(key)
            }));
        } else {
            recorder = recorder.child(div().flex_1().min_w(px(0.)).truncate().child(if saving {
                l.text("保存中…", "Saving…")
            } else if recording {
                l.text("按下组合键…", "Press shortcut…")
            } else {
                l.text("未设置", "Not set")
            }));
        }
        recorder = recorder.child(div().flex_1()).child(
            svg()
                .path(if self.copy_feedback.contains_key(target.feedback_id()) {
                    "icons/check.svg"
                } else {
                    "icons/pencil.svg"
                })
                .size(px(12.))
                .text_color(p.neutral),
        );
        let clear = self.icon_button(
            target.clear_id(),
            "icons/x.svg",
            format!(
                "{} {}",
                l.text("清除绑定", "Clear binding"),
                target.title(l)
            ),
            enabled && source.as_ref().is_some_and(|p| p.chord.is_some()),
            cx,
            move |this, window, cx| {
                this.clear_shortcut(target, cx);
                if let Some(focus) = this.control_focus.borrow().get(target.record_id()) {
                    window.focus(focus, cx);
                }
            },
        );
        div()
            .when(separator, |s| {
                s.mt(px(9.)).border_t_1().border_color(p.border).pt(px(9.))
            })
            .pb(px(9.))
            .child(self.group_heading(target.title(l)))
            .child(
                div()
                    .min_h(px(38.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(if target == ShortcutTarget::Capture {
                                l.text("开始采集", "Start capture")
                            } else if target == ShortcutTarget::StopRecording {
                                l.text("停止录制", "Stop recording")
                            } else {
                                l.text("呼出 / 隐藏", "Show / hide")
                            })
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .text_color(p.neutral)
                                    .child(target.scope(l)),
                            ),
                    )
                    .child(
                        div()
                            .w(px(192.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .child(container.flex_1().min_w(px(0.)).child(recorder))
                            .child(
                                div()
                                    .capture_any_mouse_down(|_, window, _| window.prevent_default())
                                    .child(clear),
                            ),
                    ),
            )
            .when_some(error, |s, error| {
                s.child(inline_notice(
                    p,
                    crate::global_shortcut::error_text(error, l),
                    true,
                ))
            })
            .into_any_element()
    }
}
