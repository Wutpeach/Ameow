use crate::{
    Prototype,
    capture_host::ToolShortcut,
    tokens::{self, NeutralMaterial, Palette},
    ui_text::Language,
};
use ameow_next::{
    screen_tools::Preferences,
    shortcut::{ShortcutChord, ShortcutPreference},
};
use gpui::{prelude::*, *};
use gpui_component::{Disableable, Root, switch::Switch};

struct ShortcutDraft {
    kind: ToolShortcut,
    chord: Option<ShortcutChord>,
}

pub struct CapturePreferencesWindow {
    main: WeakEntity<Prototype>,
    language: Language,
    night: bool,
    focus: FocusHandle,
    shortcut_focus: [FocusHandle; 2],
    draft: Option<ShortcutDraft>,
    error: Option<String>,
    #[cfg(target_os = "macos")]
    capture_permissions: (bool, bool),
    #[cfg(target_os = "macos")]
    capture_permission_notice: Option<String>,
    _subscriptions: Vec<Subscription>,
}

pub fn open(
    main: WeakEntity<Prototype>,
    language: Language,
    night: bool,
    cx: &mut App,
) -> Result<WindowHandle<Root>, String> {
    tokens::sync_kit_theme(night, cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(480.), px(430.)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some(
                    language
                        .text("Ameow · 截图与录屏", "Ameow · Screen tools")
                        .into(),
                ),
                ..Default::default()
            }),
            window_min_size: Some(size(px(360.), px(360.))),
            is_resizable: true,
            is_minimizable: true,
            ..Default::default()
        },
        |window, cx| {
            let view =
                cx.new(|cx| CapturePreferencesWindow::new(main, language, night, window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        },
    )
    .map_err(|e| e.to_string())
}

impl CapturePreferencesWindow {
    fn new(
        main: WeakEntity<Prototype>,
        language: Language,
        night: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let shortcut_focus = [
            cx.focus_handle().tab_index(0).tab_stop(true),
            cx.focus_handle().tab_index(0).tab_stop(true),
        ];
        let mut subscriptions = Vec::new();
        for focus in &shortcut_focus {
            subscriptions.push(cx.on_focus_out(focus, window, |v, _, _, cx| v.finish_shortcut(cx)));
        }
        subscriptions.push(cx.observe_window_activation(window, |v, window, cx| {
            if !window.is_window_active() {
                v.finish_shortcut(cx);
            }
            #[cfg(target_os = "macos")]
            if window.is_window_active() {
                v.capture_permissions = ameow_next::screen_capture::permissions();
                if v.capture_permissions.0 {
                    v.capture_permission_notice = None;
                }
                cx.notify();
            }
        }));
        if let Some(owner) = main.upgrade() {
            subscriptions.push(cx.observe(&owner, |_, _, cx| cx.notify()));
        }
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = weak.update(cx, |v, cx| v.finish_shortcut(cx));
            true
        });
        subscriptions.push(cx.on_release(|v, cx| {
            if v.draft.is_some() {
                let _ = v.main.update(cx, |m, cx| m.screen_end_shortcut(cx));
            }
        }));
        window.focus(&focus, cx);
        Self {
            main,
            language,
            night,
            focus,
            shortcut_focus,
            draft: None,
            error: None,
            #[cfg(target_os = "macos")]
            capture_permissions: ameow_next::screen_capture::permissions(),
            #[cfg(target_os = "macos")]
            capture_permission_notice: None,
            _subscriptions: subscriptions,
        }
    }

    fn preferences(&self, cx: &App) -> Option<Preferences> {
        self.main
            .upgrade()?
            .read(cx)
            .screens
            .as_ref()?
            .preferences
            .clone()
    }

    fn save(&mut self, next: Preferences, cx: &mut Context<Self>) {
        self.error = match self
            .main
            .update(cx, |m, cx| m.save_screen_preferences(next, cx))
        {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(error),
            Err(error) => Some(error.to_string()),
        };
        cx.notify();
    }

    fn begin_shortcut(&mut self, kind: ToolShortcut, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_shortcut(cx);
        if !self
            .main
            .update(cx, |m, cx| m.screen_begin_shortcut(cx))
            .unwrap_or(false)
        {
            return;
        }
        self.draft = Some(ShortcutDraft { kind, chord: None });
        self.error = None;
        window.focus(
            &self.shortcut_focus[usize::from(kind == ToolShortcut::Stop)],
            cx,
        );
        cx.notify();
    }

    fn finish_shortcut(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.draft.take() else {
            return;
        };
        if let (Some(mut p), Some(chord)) = (self.preferences(cx), draft.chord) {
            match draft.kind {
                ToolShortcut::Screenshot => {
                    p.screenshot_shortcut = ShortcutPreference { chord: Some(chord) }
                }
                ToolShortcut::Stop => p.stop_shortcut = ShortcutPreference { chord: Some(chord) },
            }
            self.save(p, cx);
        }
        let _ = self.main.update(cx, |m, cx| m.screen_end_shortcut(cx));
        cx.notify();
    }

    fn cancel_shortcut(&mut self, cx: &mut Context<Self>) {
        if self.draft.take().is_none() {
            return;
        }
        self.error = None;
        let _ = self.main.update(cx, |m, cx| m.screen_end_shortcut(cx));
        cx.notify();
    }

    fn clear_shortcut(&mut self, kind: ToolShortcut, cx: &mut Context<Self>) {
        self.cancel_shortcut(cx);
        if let Some(mut p) = self.preferences(cx) {
            match kind {
                ToolShortcut::Screenshot => {
                    p.screenshot_shortcut = ShortcutPreference { chord: None }
                }
                ToolShortcut::Stop => p.stop_shortcut = ShortcutPreference { chord: None },
            }
            self.save(p, cx);
        }
    }

    fn shortcut_row(
        &self,
        kind: ToolShortcut,
        preferences: Option<&Preferences>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let l = self.language;
        let p = Palette::new(self.night);
        let material = NeutralMaterial::new(self.night);
        let is_stop = kind == ToolShortcut::Stop;
        let title = if is_stop {
            l.text("停止录制", "Stop recording")
        } else {
            l.text("截图快捷键", "Screenshot shortcut")
        };
        let id = if is_stop {
            "capture-stop-shortcut"
        } else {
            "capture-screenshot-shortcut"
        };
        let editing = self.draft.as_ref().is_some_and(|d| d.kind == kind);
        let chord = self
            .draft
            .as_ref()
            .filter(|d| d.kind == kind)
            .and_then(|d| d.chord.as_ref())
            .or_else(|| {
                preferences.and_then(|v| {
                    if is_stop {
                        v.stop_shortcut.chord.as_ref()
                    } else {
                        v.screenshot_shortcut.chord.as_ref()
                    }
                })
            });
        let label = if editing && self.draft.as_ref().is_some_and(|d| d.chord.is_none()) {
            l.text("请按组合键", "Press shortcut").into()
        } else {
            chord
                .map(|c| c.label())
                .unwrap_or_else(|| l.text("未设置", "Not set").into())
        };
        div()
            .w_full()
            .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(div().flex_1().child(title))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        gpui_base::Button::new(id)
                            .track_focus(&self.shortcut_focus[usize::from(is_stop)])
                            .accessibility_label(format!("{title}: {label}"))
                            .disabled(preferences.is_none())
                            .h(px(tokens::CONTROL_HEIGHT))
                            .min_w(px(160.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(tokens::CONTROL_RADIUS))
                            .border_1()
                            .border_color(if editing {
                                p.blue
                            } else {
                                material.control_edge()
                            })
                            .bg(material.control_fill())
                            .focus(move |s| s.border_color(p.blue))
                            .hover(move |s| s.bg(material.control_hover()))
                            .child(label)
                            .on_click(
                                cx.listener(move |v, _, w, cx| v.begin_shortcut(kind, w, cx)),
                            ),
                    )
                    .child(
                        gpui_base::Button::new(if is_stop {
                            "capture-stop-clear"
                        } else {
                            "capture-screenshot-clear"
                        })
                        .disabled(preferences.is_none())
                        .accessibility_label(l.text("清空快捷键", "Clear shortcut"))
                        .size(px(tokens::CONTROL_HEIGHT))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(tokens::CONTROL_RADIUS))
                        .border_1()
                        .border_color(transparent_black())
                        .focus(move |s| s.border_color(p.blue))
                        .hover(move |s| s.bg(material.control_hover()))
                        .child(
                            svg()
                                .path("icons/x.svg")
                                .size(px(14.))
                                .text_color(p.neutral),
                        )
                        .on_click(cx.listener(move |v, _, _, cx| v.clear_shortcut(kind, cx))),
                    ),
            )
            .into_any_element()
    }

    fn toggle_row(
        &self,
        id: &'static str,
        title: &'static str,
        value: bool,
        enabled: bool,
        change: fn(&mut Preferences, bool),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .w_full()
            .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(title)
            .child(
                Switch::new(id)
                    .accessibility_label(title)
                    .checked(value)
                    .disabled(!enabled)
                    .on_change(cx.listener(move |v, value, _, cx| {
                        v.finish_shortcut(cx);
                        if let Some(mut p) = v.preferences(cx) {
                            change(&mut p, *value);
                            v.save(p, cx);
                        }
                    })),
            )
            .into_any_element()
    }

    #[cfg(target_os = "macos")]
    fn permission_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.language;
        let p = Palette::new(self.night);
        let material = NeutralMaterial::new(self.night);
        let button = |id: &'static str, label: &'static str| {
            gpui_base::Button::new(id)
                .accessibility_label(label)
                .min_h(px(tokens::CONTROL_HEIGHT))
                .px(px(10.))
                .py(px(4.))
                .rounded(px(tokens::CONTROL_RADIUS))
                .border_1()
                .border_color(material.control_edge())
                .bg(material.control_fill())
                .focus(move |s| s.border_color(p.blue))
                .hover(move |s| s.bg(material.control_hover()))
                .child(label)
        };
        let (screen, accessibility) = self.capture_permissions;
        let mut content = div().flex().flex_col().gap(px(8.)).pt(px(12.)).child(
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
            content = content.child(button("capture-request-permission", l.text("请求屏幕录制权限", "Request screen recording access"))
                .on_click(cx.listener(|v, _, _, cx| {
                    v.finish_shortcut(cx);
                    let granted = ameow_next::screen_capture::request_screen_permission();
                    v.capture_permissions = ameow_next::screen_capture::permissions();
                    if !granted && !v.capture_permissions.0 {
                        v.capture_permission_notice = Some(v.language.text("尚未获得屏幕录制权限，请在系统设置中允许后重试", "Screen recording access is not granted. Allow it in System Settings and retry.").into());
                    } else {
                        v.capture_permission_notice = None;
                    }
                    cx.notify();
                })))
                .child(button("capture-open-screen-permission", l.text("打开屏幕录制设置", "Open screen recording settings"))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.finish_shortcut(cx);
                        cx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture");
                    })));
        }
        if !screen && let Some(notice) = &self.capture_permission_notice {
            content = content.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.neutral)
                    .child(notice.clone()),
            );
        }
        content = content.child(div().text_size(px(12.)).text_color(p.neutral).child(
            if accessibility {
                l.text("辅助功能：已允许", "Accessibility: allowed")
            } else {
                l.text(
                    "辅助功能：未允许，仍可手动框选",
                    "Accessibility: not allowed; manual selection is available",
                )
            },
        ));
        if !accessibility {
            content = content.child(button("capture-open-accessibility", l.text("打开辅助功能设置", "Open Accessibility settings"))
                .on_click(cx.listener(|v, _, _, cx| {
                    v.finish_shortcut(cx);
                    cx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility");
                })));
        }
        content.into_any_element()
    }
}

impl Render for CapturePreferencesWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.language;
        let p = Palette::new(self.night);
        let prefs = self.preferences(cx);
        let enabled = prefs.is_some();
        let host_error = self
            .main
            .upgrade()
            .and_then(|m| m.read(cx).screen_shortcut_error().map(str::to_owned));
        let error = self.error.clone().or(host_error);
        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .w_full()
            .child(self.toggle_row(
                "capture-enabled",
                l.text("截图", "Screenshots"),
                prefs.as_ref().is_some_and(|v| v.screenshot_enabled),
                enabled,
                |p, v| p.screenshot_enabled = v,
                cx,
            ))
            .child(self.shortcut_row(ToolShortcut::Screenshot, prefs.as_ref(), cx))
            .child(self.toggle_row(
                "capture-radial",
                l.text("圆盘菜单", "Radial menu"),
                prefs.as_ref().is_some_and(|v| v.radial_menu),
                enabled,
                |p, v| p.radial_menu = v,
                cx,
            ))
            .child(div().h(px(1.)).my(px(8.)).bg(p.border))
            .child(self.toggle_row(
                "recording-enabled",
                l.text("录屏", "Screen recording"),
                prefs.as_ref().is_some_and(|v| v.recording_enabled),
                enabled,
                |p, v| p.recording_enabled = v,
                cx,
            ))
            .child(self.shortcut_row(ToolShortcut::Stop, prefs.as_ref(), cx))
            .child(div().text_size(px(12.)).text_color(p.neutral).child(l.text(
                "停止快捷键仅在录制期间生效",
                "The stop shortcut is active during recording",
            )));
        #[cfg(target_os = "macos")]
        {
            content = content.child(self.permission_controls(cx));
        }
        if self.draft.is_some() {
            content = content.child(div().text_size(px(12.)).text_color(p.neutral).child(l.text(
                "Tab 或失焦保存 · Esc 取消",
                "Tab or leave to save · Esc to cancel",
            )));
        }
        if let Some(error) = error {
            let message = if error == "duplicate" {
                l.text(
                    "与已有工具快捷键重复，请换一个组合",
                    "This shortcut is used by another tool. Choose a different combination.",
                )
                .into()
            } else if matches!(
                error.as_str(),
                "unsupported"
                    | "reserved"
                    | "platform"
                    | "taken"
                    | "save"
                    | "save-restore"
                    | "taken-restore"
                    | "register-restore"
                    | "busy"
                    | "closing"
            ) {
                crate::global_shortcut::error_text(&error, l)
            } else {
                error
            };
            content = content
                .child(div().text_size(px(12.)).text_color(p.red).child(message))
                .child(
                    gpui_base::Button::new("capture-reload")
                        .accessibility_label(l.text("重新读取设置", "Reload settings"))
                        .h(px(tokens::CONTROL_HEIGHT))
                        .px(px(10.))
                        .rounded(px(tokens::CONTROL_RADIUS))
                        .border_1()
                        .border_color(NeutralMaterial::new(self.night).control_edge())
                        .focus(move |s| s.border_color(p.blue))
                        .child(l.text("重新读取设置", "Reload settings"))
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.cancel_shortcut(cx);
                            v.error = v
                                .main
                                .update(cx, |m, cx| m.reload_screen_preferences(cx))
                                .ok()
                                .and_then(Result::err);
                            cx.notify();
                        })),
                );
        }
        div()
            .id("capture-preferences")
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .p(px(24.))
            .font(tokens::desktop_ui_font())
            .text_size(px(tokens::CONTROL_FONT_SIZE))
            .line_height(px(20.))
            .text_color(p.primary_text())
            .bg(NeutralMaterial::new(self.night).settings_film())
            .capture_key_down(cx.listener(|v, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    if v.draft.is_some() {
                        v.cancel_shortcut(cx);
                    } else {
                        window.remove_window();
                    }
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "tab" {
                    v.finish_shortcut(cx);
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                if v.draft.is_none() {
                    return;
                }
                cx.stop_propagation();
                if event.is_held
                    || matches!(
                        event.keystroke.key.as_str(),
                        "control" | "ctrl" | "alt" | "shift" | "cmd" | "super" | "win" | "fn"
                    )
                {
                    return;
                }
                match crate::global_shortcut::record(event) {
                    Ok(chord) => {
                        v.draft.as_mut().unwrap().chord = Some(chord);
                        v.error = None;
                    }
                    Err(error) => {
                        v.draft.as_mut().unwrap().chord = None;
                        v.error = Some(error);
                    }
                }
                cx.notify();
            }))
            .child(content)
    }
}
