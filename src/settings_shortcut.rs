use super::*;
use ameow_next::shortcut::{ShortcutChord, ShortcutPlatform, ShortcutPreference};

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
    pub(super) fn clear_shortcut(&mut self, notes: bool, cx: &mut Context<Self>) {
        self.cancel_shortcut(cx);
        self.shortcut_notes = notes;
        self.save_shortcut(ShortcutPreference { chord: None }, cx);
    }
    pub(crate) fn shortcut_blocked(&self) -> bool {
        self.picker_pending || self.shortcut_recording
    }

    pub(super) fn cancel_shortcut(&mut self, cx: &mut Context<Self>) {
        if !self.shortcut_recording && self.shortcut_draft.is_none() {
            return;
        }
        self.shortcut_recording = false;
        self.shortcut_draft = None;
        self.shortcut_notice = None;
        if !self.projection.preview {
            let _ = self.main.update(cx, |main, cx| {
                main.resume_shortcuts();
                cx.notify();
            });
        }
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
            let _ = self.main.update(cx, |main, cx| {
                main.resume_shortcuts();
                cx.notify();
            });
            cx.notify();
        }
    }
    fn shortcut_label(&self, notes: bool) -> String {
        let l = self.projection.language;
        let value = (if self.shortcut_notes == notes {
            self.shortcut_draft.as_ref()
        } else {
            None
        })
        .or_else(|| {
            (if notes {
                &self.projection.notes_shortcut
            } else {
                &self.projection.shortcut
            })
            .as_ref()
            .and_then(|p| p.chord.as_ref())
        })
        .map(|chord| chord.accessible_label())
        .unwrap_or_else(|| l.text("未设置", "Not set").into());
        format!(
            "{}: {value}",
            if notes {
                l.text("修改 Notes 快捷键", "Change Notes shortcut")
            } else {
                l.text("修改呼出快捷键", "Change summon shortcut")
            }
        )
    }
    pub(super) fn begin_shortcut(&mut self, notes: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.projection.pending || self.picker_pending {
            return;
        }
        if !self.projection.preview
            && self
                .main
                .update(cx, |main, _| {
                    main.notes_quit != crate::notes_window::QuitState::Open || main.shortcut.is_pending() || main.notes_shortcut.is_pending()
                        || main.screens.as_ref().is_some_and(|s| s.shortcut_editing())
                })
                .unwrap_or(true)
        {
            return;
        }
        self.copy_feedback.remove(if self.shortcut_notes {
            "notes-shortcut"
        } else {
            "shortcut"
        });
        self.finish_shortcut(cx);
        self.shortcut_notes = notes;
        self.shortcut_recording = true;
        self.shortcut_draft = None;
        self.shortcut_notice = None;
        if !self.projection.preview {
            let _ = self.main.update(cx, |main, cx| {
                main.suspend_shortcuts();
                cx.notify();
            });
        }
        for select in &mut self.selects {
            select.open = false;
        }
        if let Some(focus) = self.control_focus.borrow().get(if self.shortcut_notes {
            "notes-shortcut-record"
        } else {
            "shortcut-record"
        }) {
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
                self.shortcut_draft = Some(chord);
                self.shortcut_notice = None;
            }
            Err(error) => {
                self.shortcut_draft = None;
                self.shortcut_notice = Some(error);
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
        self.copy_feedback.remove(if self.shortcut_notes {
            "notes-shortcut"
        } else {
            "shortcut"
        });
        if self.projection.pending || self.picker_pending {
            let unavailable = self
                .main
                .update(cx, |main, cx| {
                    main.resume_shortcuts();
                    cx.notify();
                    main.shortcut_controller(self.shortcut_notes)
                        .error
                        .is_some()
                })
                .unwrap_or(false);
            self.shortcut_notice = Some(if unavailable { "save-restore" } else { "busy" }.into());
            cx.notify();
            return;
        }
        let result = self
            .main
            .update(cx, |main, cx| {
                if main.notes_quit != crate::notes_window::QuitState::Open {
                    return Err("closing".to_owned());
                }
                if !main.shortcut_allowed {
                    return Err("busy".to_owned());
                }
                if main.screens.as_ref().is_some_and(|s| s.shortcut_editing()) { return Err("busy".into()); }
                if main.screens.as_ref().is_some_and(|s| s.conflicts_with(&preference)) {
                    main.resume_shortcuts();
                    return Err("duplicate".into());
                }
                if main
                    .downloads
                    .as_ref()
                    .and_then(|ui| ui.settings())
                    .is_some_and(|settings| {
                        preference.conflicts_with(if self.shortcut_notes {
                            &settings.shortcut
                        } else {
                            &settings.notes_shortcut
                        }) && preference
                            != if self.shortcut_notes {
                                settings.notes_shortcut
                            } else {
                                settings.shortcut
                            }
                    })
                {
                    main.resume_shortcuts();
                    return Err("duplicate".into());
                }
                main.resume_shortcuts();
                let enabled = !self.shortcut_notes || main.notes_enabled;
                let result = main
                    .shortcut_controller(self.shortcut_notes)
                    .prepare_for(preference.clone(), enabled)
                    .and_then(|()| {
                        let now = main.now();
                        if main.downloads.as_mut().is_some_and(|ui| {
                            if self.shortcut_notes {
                                ui.request_notes_shortcut(preference, now)
                            } else {
                                ui.request_shortcut(preference, now)
                            }
                        }) {
                            Ok(())
                        } else {
                            main.shortcut_controller(self.shortcut_notes)
                                .complete(false);
                            Err(main
                                .shortcut_controller(self.shortcut_notes)
                                .error
                                .clone()
                                .unwrap_or_else(|| "save".into()))
                        }
                    });
                cx.notify();
                result
            })
            .unwrap_or_else(|_| Err("save".into()));
        match result {
            Ok(()) => {
                self.shortcut_draft = None;
                self.shortcut_notice = None;
            }
            Err(error) => self.shortcut_notice = Some(error),
        }
        cx.notify();
    }
    pub(super) fn shortcut_section(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .child(self.shortcut_row(false, cx))
            .child(self.shortcut_row(true, cx))
            .child(self.menu_notes_enable(cx))
            .child(gpui_base::Button::new("screen-tools-settings")
                .accessibility_label(self.projection.language.text("截图与录屏设置", "Screen tool settings"))
                .w_full().h(px(36.)).text_size(px(13.)).rounded(px(tokens::CONTROL_RADIUS))
                .child(self.projection.language.text("截图与录屏设置", "Screen tool settings"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.finish_shortcut(cx);
                    let _ = this.main.update(cx, |main, cx| main.open_screen_preferences(cx));
                })))
            .into_any_element()
    }
    fn menu_notes_enable(&self, cx: &mut Context<Self>) -> AnyElement {
        let enabled = self.projection.notes_enabled;
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        div()
            .when_some(self.projection.notes_notice.clone(), |s, message| {
                s.child(inline_notice(p, message, true))
            })
            .child(
                gpui_base::Button::new("notes-tool-enable")
                    .w_full()
                    .h(px(36.))
                    .text_size(px(13.))
                    .text_color(p.primary_text())
                    .child(l.text(
                        if enabled {
                            "停用 Notes…"
                        } else {
                            "启用 Notes"
                        },
                        if enabled {
                            "Disable Notes…"
                        } else {
                            "Enable Notes"
                        },
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_notes_enabled(!enabled, cx);
                    })),
            )
            .into_any_element()
    }
    pub(super) fn change_notes_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.finish_shortcut(cx);
        let _ = self.main.update(cx, |main, cx| main.set_notes_enabled(enabled, cx));
    }
    fn shortcut_row(&self, notes: bool, cx: &mut Context<Self>) -> AnyElement {
        let record_id = if notes {
            "notes-shortcut-record"
        } else {
            "shortcut-record"
        };
        let clear_id = if notes {
            "notes-shortcut-clear"
        } else {
            "shortcut-clear"
        };
        let repair_id = if notes {
            "notes-shortcut-repair"
        } else {
            "shortcut-repair"
        };
        let recording = self.shortcut_recording && self.shortcut_notes == notes;
        let preference_source = if notes {
            &self.projection.notes_shortcut
        } else {
            &self.projection.shortcut
        };
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let preference = preference_source.clone().unwrap_or_default();
        let enabled = preference_source.is_some()
            && !self.projection.pending
            && !self.picker_pending
            && !self.passive.get();
        let combo = (if self.shortcut_notes == notes {
            self.shortcut_draft.as_ref()
        } else {
            None
        })
        .or(preference.chord.as_ref());
        let saving = if notes {
            self.projection.notes_shortcut_pending
        } else {
            self.projection.shortcut_pending
        };
        let saved =
            self.copy_feedback
                .contains_key(if notes { "notes-shortcut" } else { "shortcut" })
                && !saving
                && !recording;
        let error = (if self.shortcut_notes == notes {
            self.shortcut_notice.as_ref()
        } else {
            None
        })
        .or_else(|| {
            if recording {
                None
            } else {
                if notes {
                    self.projection.notes_shortcut_error.as_ref()
                } else {
                    self.projection.shortcut_error.as_ref()
                }
            }
        });
        let label = if saving {
            l.text("保存中…", "Saving…").into()
        } else if recording && self.shortcut_draft.is_none() {
            l.text("按下组合键…", "Press shortcut…").to_owned()
        } else {
            combo
                .map(|chord| chord.label())
                .unwrap_or_else(|| l.text("设置快捷键", "Set shortcut").into())
        };
        let (container, focus) = self.control_container(record_id, enabled, cx);
        let hint = format!(
            "{}{}",
            combo
                .map(|chord| format!("{} · ", chord.label()))
                .unwrap_or_default(),
            l.text("点击后按下新的组合键", "Click, then press a new shortcut")
        );
        let recorder = container.flex_1().min_w(px(0.)).h_full().child(
            gpui_base::Button::new(record_id)
                .track_focus(&focus)
                .disabled(!enabled)
                .accessibility_label(if saving {
                    l.text("正在保存呼出快捷键", "Saving summon shortcut")
                        .into()
                } else {
                    self.shortcut_label(notes)
                })
                .w_full()
                .h_full()
                .px(px(10.))
                .flex()
                .items_center()
                .justify_start()
                .gap(px(6.))
                .rounded(px(tokens::FIELD_RADIUS))
                .border_1()
                .border_color(transparent_black())
                .text_size(px(tokens::CONTROL_FONT_SIZE))
                .line_height(px(tokens::CONTROL_LINE_HEIGHT))
                .text_color(if enabled { p.primary_text() } else { p.neutral })
                .child(
                    if !saving && (!recording || self.shortcut_draft.is_some()) && combo.is_some() {
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(4.))
                            .children(keycaps(combo.unwrap()).into_iter().map(|key| {
                                div()
                                    .min_w(px(20.))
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
                            }))
                            .into_any_element()
                    } else {
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(12.))
                            .child(label)
                            .into_any_element()
                    },
                )
                .when(!saved && !recording && !saving, |s| {
                    s.child(
                        svg()
                            .path("icons/pencil.svg")
                            .size(px(13.))
                            .flex_none()
                            .text_color(p.neutral),
                    )
                })
                .when(saved, |s| {
                    s.child(
                        svg()
                            .path("icons/check.svg")
                            .size(px(14.))
                            .flex_none()
                            .text_color(p.green),
                    )
                })
                .when(enabled, |s| {
                    s.cursor_pointer()
                        .hover(move |s| s.bg(material.control_hover()))
                        .active(move |s| s.bg(material.well()))
                        .when(self.keyboard_focus, |s| {
                            s.focus(move |s| s.border_color(p.blue))
                        })
                        .when(!recording, |s| {
                            s.tooltip_above(&self.tooltips, move |_, cx| {
                                cx.new(|_| HelpTooltip {
                                    text: hint.clone(),
                                    night: p.night,
                                })
                                .into()
                            })
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.begin_shortcut(notes, window, cx)
                        }))
                }),
        );
        let clear = self.icon_button(
            clear_id,
            "icons/x.svg",
            l.text("清空呼出快捷键", "Clear summon shortcut"),
            enabled,
            cx,
            move |this, window, cx| {
                this.clear_shortcut(notes, cx);
                if let Some(focus) = this.control_focus.borrow().get(if this.shortcut_notes {
                    "notes-shortcut-record"
                } else {
                    "shortcut-record"
                }) {
                    window.focus(focus, cx);
                }
            },
        );
        let controls = div()
            .w(px(tokens::SETTINGS_CONTROL_WIDTH))
            .h(px(tokens::CONTROL_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .rounded(px(tokens::FIELD_RADIUS))
            .border_1()
            .border_color(if error.is_some() {
                error_text(p)
            } else if recording {
                p.blue
            } else {
                material.control_edge()
            })
            .bg(if recording {
                material.well()
            } else {
                material.control_fill()
            })
            .child(recorder)
            .when(combo.is_some(), |s| {
                s.child(
                    div()
                        // Keep recorder focus until clear handles the click, so blur cannot save its draft first.
                        .capture_any_mouse_down(|_, window, _| window.prevent_default())
                        .child(clear),
                )
            });
        div()
            .mt(px(12.))
            .border_t_1()
            .border_color(material.control_edge())
            .pt(px(8.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(l.text("快捷键", "Shortcut")),
            )
            .child(
                div()
                    .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(div().child(if notes {
                        l.text("呼出／隐藏 Notes", "Show / hide Notes")
                    } else {
                        l.text("呼出／隐藏 Ameow", "Show / hide Ameow")
                    }))
                    .child(controls),
            )
            .when_some(error, |s, error| {
                let reason = crate::global_shortcut::error_text(error, l);
                let (container, focus) = self.control_container(repair_id, enabled, cx);
                let accessible = format!("{reason}. {}", l.text("修改快捷键", "Change shortcut"));
                s.child(
                    container.child(
                        gpui_base::Button::new(repair_id)
                            .track_focus(&focus)
                            .disabled(!enabled)
                            .accessibility_label(accessible)
                            .w_full()
                            .min_h(px(36.))
                            .h_auto()
                            .px(px(10.))
                            .py(px(8.))
                            .gap(px(8.))
                            .rounded(px(tokens::FIELD_RADIUS))
                            .border_1()
                            .border_color(transparent_black())
                            .bg(p.red.opacity(if p.night { 0.12 } else { 0.07 }))
                            .text_color(error_text(p))
                            .text_size(px(tokens::CONTROL_FONT_SIZE))
                            .line_height(px(tokens::CONTROL_LINE_HEIGHT))
                            .child(
                                svg()
                                    .path("icons/circle-alert.svg")
                                    .size(px(14.))
                                    .flex_none()
                                    .text_color(error_text(p)),
                            )
                            .child(div().flex_1().min_w(px(0.)).child(reason))
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(p.primary_text())
                                    .child(l.text("修改", "Change")),
                            )
                            .when(enabled, |s| {
                                s.cursor_pointer()
                                    .hover(move |s| {
                                        s.bg(p.red.opacity(if p.night { 0.18 } else { 0.10 }))
                                    })
                                    .active(move |s| {
                                        s.bg(p.red.opacity(if p.night { 0.22 } else { 0.14 }))
                                    })
                                    .when(self.keyboard_focus, |s| {
                                        s.focus(move |s| s.border_color(p.blue))
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.begin_shortcut(notes, window, cx)
                                    }))
                            }),
                    ),
                )
            })
            .into_any_element()
    }
}
