use super::*;
use ameow_next::desktop_preferences::{Preferences, Tool};

fn tool_info(tool: Tool, l: Language) -> (&'static str, &'static str) {
    match tool {
        Tool::Folder => ("icons/folder.svg", l.text("目录", "Folder")),
        Tool::Screenshot => ("icons/tool-screenshot.svg", l.text("截图", "Screenshot")),
        Tool::Recording => ("icons/video.svg", l.text("录屏", "Recording")),
        Tool::Notes => ("icons/tool-notes.svg", l.text("便签", "Notes")),
        Tool::Settings => ("icons/settings.svg", l.text("设置", "Settings")),
    }
}

pub(super) fn move_tool(prefs: &mut Preferences, tool: Tool, target: usize) -> bool {
    let Some(from) = prefs.toolbar.iter().position(|entry| entry.tool == tool) else {
        return false;
    };
    if target >= prefs.toolbar.len() || target == from {
        return false;
    }
    let entry = prefs.toolbar.remove(from);
    prefs.toolbar.insert(target, entry);
    true
}

impl SettingsWindow {
    pub(super) fn group_heading(&self, title: &'static str) -> Div {
        div()
            .mb(px(7.))
            .text_size(px(14.))
            .line_height(px(21.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title)
    }
    pub(super) fn group_separator(&self) -> Div {
        div()
            .h(px(1.))
            .mt(px(16.))
            .mb(px(16.))
            .bg(Palette::new(self.projection.night).border)
            .flex_none()
    }
    pub(super) fn settings_row(&self, label: &'static str, control: AnyElement) -> Div {
        div()
            .min_h(px(38.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(div().flex_1().min_w(px(0.)).child(label))
            .child(
                div()
                    .w(px(192.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(6.))
                    .child(control),
            )
    }
    pub(super) fn settings_switch(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        enabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = Palette::new(self.projection.night);
        let enabled = enabled && !self.passive.get();
        let action = Rc::new(action);
        let key_action = action.clone();
        let thumb = self
            .motion
            .value(format!("switch:{id}"), if on { 1. } else { 0. });
        self.focusable_control(id, enabled, cx)
            .role(Role::Switch)
            .aria_label(label)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .w(px(40.))
            .h(px(32.))
            .rounded(px(6.))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .items_center()
            .justify_end()
            .opacity(if enabled { 1. } else { 0.45 })
            .child(
                div()
                    .relative()
                    .w(px(32.))
                    .h(px(18.))
                    .rounded_full()
                    .bg(p.control_border())
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded_full()
                            .bg(p.blue.opacity(thumb)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(3.))
                            .left(px(3. + 14. * thumb))
                            .size(px(12.))
                            .rounded_full()
                            .bg(rgb(if p.night { 0xe7ebf1 } else { 0xffffff })),
                    ),
            )
            .when(enabled, |s| {
                s.cursor_pointer()
                    .when(self.keyboard_focus, |s| {
                        s.focus(move |s| s.border_color(p.blue))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| action(this, cx)))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            key_action(this, cx);
                            cx.stop_propagation();
                        }
                    }))
            })
            .into_any_element()
    }
    pub(super) fn save_desktop(&mut self, next: Preferences, cx: &mut Context<Self>) {
        if self.projection.preview || !self.projection.desktop_writable {
            return;
        }
        let result = self
            .main
            .update(cx, |main, cx| main.save_desktop_preferences(next, cx))
            .unwrap_or_else(|error| Err(error.to_string()));
        self.notice = result.err().map(|error| (error, true));
        cx.notify();
    }
    pub(super) fn reduced_motion_row(&self, cx: &mut Context<Self>) -> Div {
        let l = self.projection.language;
        let on = self.projection.desktop.reduced_motion;
        let control = self.settings_switch(
            "reduced-motion",
            l.text("减少动态", "Reduced motion"),
            on,
            self.projection.desktop_writable,
            cx,
            move |this, cx| {
                let mut next = this.projection.desktop.clone();
                next.reduced_motion = !on;
                this.save_desktop(next, cx);
            },
        );
        div()
            .min_h(px(38.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .child(l.text("减少动态", "Reduced motion"))
                    .child(
                        self.help_button(
                            "reduced-motion-help",
                            l.text("减少动态说明", "Reduced motion help"),
                            l.text(
                                "关闭时仍会遵循系统的减少动态偏好。",
                                "When off, the system reduced motion preference still applies.",
                            )
                            .into(),
                            cx,
                        ),
                    ),
            )
            .child(control)
    }
    fn reorder_tool(&mut self, tool: Tool, target: usize, cx: &mut Context<Self>) {
        let mut next = self.projection.desktop.clone();
        if move_tool(&mut next, tool, target) {
            self.save_desktop(next, cx);
        }
    }
    pub(super) fn features_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let screen_on = self
            .projection
            .screen
            .as_ref()
            .is_some_and(ameow_next::screen_tools::Preferences::capture_enabled);
        let screen_switch = self.settings_switch(
            "screen-tool-enable",
            l.text("启用截图与录屏", "Enable screen capture"),
            screen_on,
            self.projection.screen.is_some(),
            cx,
            move |this, cx| {
                this.finish_shortcut(cx);
                if let Some(mut next) = this.projection.screen.clone() {
                    next.set_capture_enabled(!screen_on);
                    let result = this
                        .main
                        .update(cx, |main, cx| main.save_screen_preferences(next, cx))
                        .unwrap_or_else(|e| Err(e.to_string()));
                    this.notice = result.err().map(|e| (e, true));
                    cx.notify();
                }
            },
        );
        let notes_on = self.projection.notes_enabled;
        let notes_switch = self.settings_switch(
            "notes-tool-enable",
            l.text("启用便签", "Enable notes"),
            notes_on,
            true,
            cx,
            move |this, cx| this.change_notes_enabled(!notes_on, cx),
        );
        let feature = |icon: &'static str, label: &'static str, control: AnyElement| {
            div()
                .flex_1()
                .min_w(px(0.))
                .min_h(px(38.))
                .flex()
                .items_center()
                .gap(px(7.))
                .child(svg().path(icon).size(px(15.)).text_color(p.neutral))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .line_height(px(18.))
                        .child(label),
                )
                .child(control)
        };
        let enabled = self.projection.desktop_writable && !self.passive.get();
        let mut rows = div().flex_1().min_w(px(0.)).flex().flex_col();
        let ids = [
            [
                "toolbar-folder-up",
                "toolbar-folder-down",
                "toolbar-folder-visible",
            ],
            [
                "toolbar-screenshot-up",
                "toolbar-screenshot-down",
                "toolbar-screenshot-visible",
            ],
            [
                "toolbar-recording-up",
                "toolbar-recording-down",
                "toolbar-recording-visible",
            ],
            [
                "toolbar-notes-up",
                "toolbar-notes-down",
                "toolbar-notes-visible",
            ],
            [
                "toolbar-settings-up",
                "toolbar-settings-down",
                "toolbar-settings-visible",
            ],
        ];
        for (index, entry) in self.projection.desktop.toolbar.iter().enumerate() {
            let tool = entry.tool;
            let (icon, label) = tool_info(tool, l);
            let tool_index = Tool::ALL
                .iter()
                .position(|candidate| *candidate == tool)
                .unwrap();
            let [up_id, down_id, visible_id] = ids[tool_index];
            let visible = entry.visible;
            let row = div()
                .id(("toolbar-entry", index))
                .min_h(px(36.))
                .rounded(px(8.))
                .border_1()
                .border_color(transparent_black())
                .flex()
                .items_center()
                .gap(px(2.))
                .child(
                    div()
                        .id(("toolbar-grip", index))
                        .w(px(18.))
                        .h(px(30.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(p.neutral)
                        .child(svg().path("icons/grip-vertical.svg").size(px(12.)))
                        .when(enabled, |s| {
                            s.cursor_grab().on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    this.toolbar_drag = Some((tool, event.position));
                                    cx.notify();
                                    cx.stop_propagation();
                                }),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(12.))
                        .child(svg().path(icon).size(px(14.)).text_color(p.neutral))
                        .child(label),
                )
                .child(self.icon_button(
                    up_id,
                    "icons/chevron-up.svg",
                    format!("{} {label}", l.text("上移", "Move up")),
                    enabled && index > 0,
                    cx,
                    move |this, _, cx| this.reorder_tool(tool, index - 1, cx),
                ))
                .child(self.icon_button(
                    down_id,
                    "icons/chevron-down.svg",
                    format!("{} {label}", l.text("下移", "Move down")),
                    enabled && index + 1 < Tool::ALL.len(),
                    cx,
                    move |this, _, cx| this.reorder_tool(tool, index + 1, cx),
                ))
                .child(self.settings_switch(
                    visible_id,
                    label,
                    visible,
                    enabled,
                    cx,
                    move |this, cx| {
                        let mut next = this.projection.desktop.clone();
                        if let Some(entry) =
                            next.toolbar.iter_mut().find(|entry| entry.tool == tool)
                        {
                            entry.visible = !visible;
                        }
                        this.save_desktop(next, cx);
                    },
                ))
                .when(enabled, |s| {
                    s.on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                            if let Some((source, origin)) = this.toolbar_drag.take() {
                                let delta = event.position - origin;
                                if f32::from(delta.x).hypot(f32::from(delta.y)) >= 6. {
                                    this.reorder_tool(source, index, cx);
                                }
                                cx.notify();
                            }
                        }),
                    )
                })
                .when(
                    self.toolbar_drag.is_some_and(|(source, _)| source == tool),
                    |s| s.opacity(0.45),
                )
                .when(enabled, |s| {
                    s.hover(move |s| s.bg(material.control_hover()))
                });
            rows = rows.child(row);
        }
        let preview = div()
            .p(px(6.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(5.))
            .rounded(px(12.))
            .border_1()
            .border_color(material.control_edge())
            .bg(material.well())
            .children(
                self.projection
                    .desktop
                    .toolbar
                    .iter()
                    .filter(|entry| entry.visible)
                    .map(|entry| {
                        let (icon, _) = tool_info(entry.tool, l);
                        div()
                            .size(px(28.))
                            .rounded_full()
                            .border_1()
                            .border_color(material.control_edge())
                            .bg(material.control_fill())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(svg().path(icon).size(px(14.)).text_color(p.neutral))
                    }),
            );
        div()
            .flex()
            .flex_col()
            .child(self.group_heading(l.text("功能", "Features")))
            .child(
                div()
                    .flex()
                    .gap(px(18.))
                    .child(feature(
                        "icons/tool-screenshot.svg",
                        l.text("截图与录屏", "Screen capture"),
                        screen_switch,
                    ))
                    .child(feature(
                        "icons/tool-notes.svg",
                        l.text("便签", "Notes"),
                        notes_switch,
                    )),
            )
            .child(self.notice_bar(
                "screen-enable-error",
                self.projection.screen_notice.clone().map(|e| (e, true)),
            ))
            .child(self.notice_bar(
                "notes-enable-error",
                self.projection.notes_notice.clone().map(|e| (e, true)),
            ))
            .child(self.group_separator())
            .child(self.group_heading(l.text("工具栏", "Toolbar")))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(14.))
                    .child(rows)
                    .child(preview),
            )
            .child(div().mt(px(8.)).flex().justify_end().child(self.button(
                "toolbar-defaults",
                l.text("恢复默认", "Restore defaults"),
                enabled,
                ButtonStyle::Quiet,
                cx,
                |this, _, cx| {
                    let mut next = this.projection.desktop.clone();
                    next.reset_toolbar();
                    this.save_desktop(next, cx);
                },
            )))
            .child(
                self.notice_bar(
                    "desktop-error",
                    self.projection
                        .desktop_error
                        .clone()
                        .or_else(|| {
                            self.notice
                                .as_ref()
                                .filter(|(_, danger)| *danger)
                                .map(|(message, _)| message.clone())
                        })
                        .map(|error| (error, true)),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use super::*;
    #[test]
    fn toolbar_moves_preserve_visibility_and_reject_invalid_targets() {
        let mut p = Preferences::default();
        p.toolbar[1].visible = false;
        assert!(move_tool(&mut p, Tool::Screenshot, 4));
        assert_eq!(p.toolbar[4].tool, Tool::Screenshot);
        assert!(!p.toolbar[4].visible);
        assert!(!move_tool(&mut p, Tool::Screenshot, 5));
        assert_eq!(p.toolbar.len(), 5);
        assert!(p.validate().is_ok());
        p.reset_toolbar();
        assert_eq!(p.toolbar, Preferences::default().toolbar);
    }
}
