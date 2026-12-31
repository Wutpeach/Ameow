use super::*;
use ameow_next::desktop_preferences::{Preferences, Tool};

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
        let help = self.help_button(
            "reduced-motion-help",
            l.text("减少动态说明", "Reduced motion help"),
            l.text(
                "关闭时仍会遵循系统的减少动态偏好。",
                "When off, the system reduced motion preference still applies.",
            )
            .into(),
            cx,
        );
        self.desktop_switch_row(l.text("减少动态", "Reduced motion"), help, control)
    }
    pub(super) fn classic_when_collapsed_row(&self, cx: &mut Context<Self>) -> Div {
        let l = self.projection.language;
        let label = l.text("收起时用经典阿喵", "Use classic Ameow when collapsed");
        let on = self.projection.desktop.classic_when_collapsed;
        let control = self.settings_switch(
            "classic-when-collapsed",
            label,
            on,
            self.projection.desktop_writable,
            cx,
            move |this, cx| {
                let mut next = this.projection.desktop.clone();
                next.classic_when_collapsed = !on;
                this.save_desktop(next, cx);
            },
        );
        let help = self.help_button(
            "classic-when-collapsed-help",
            l.text("收起时用经典阿喵说明", "Classic Ameow help"),
            l.text(
                "收起窗口后显示经典阿喵及其待机动画，其他位置仍使用所选伙伴。",
                "When the window is collapsed, classic Ameow appears with idle animations. Your selected companion still appears everywhere else.",
            )
            .into(),
            cx,
        );
        self.desktop_switch_row(label, help, control)
    }
    fn desktop_switch_row(
        &self,
        label: &'static str,
        help: impl IntoElement,
        control: AnyElement,
    ) -> Div {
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
                    .child(label)
                    .child(help),
            )
            .child(control)
    }
    pub(super) fn features_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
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
        let ids = [
            "corner-screenshot-visible",
            "corner-notes-visible",
            "corner-recording-visible",
        ];
        let mut corner = div().flex().flex_col();
        for (index, tool) in Tool::ALL.into_iter().enumerate() {
            let visible = self.projection.desktop.corner_tools.contains(&tool);
            let label = crate::full_surface::tool_name(tool, l == Language::English);
            let control =
                self.settings_switch(ids[index], label, visible, enabled, cx, move |this, cx| {
                    let mut next = this.projection.desktop.clone();
                    next.set_tool_visible(tool, !visible);
                    this.save_desktop(next, cx);
                });
            corner = corner.child(
                div()
                    .min_h(px(38.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(
                        svg()
                            .path(crate::full_surface::tool_icon(tool))
                            .size(px(15.))
                            .text_color(p.neutral),
                    )
                    .child(div().flex_1().min_w(px(0.)).child(label))
                    .child(control),
            );
        }
        div().flex().flex_col()
            .child(self.group_heading(l.text("功能", "Features")))
            .child(div().flex().gap(px(18.))
                .child(feature("icons/tool-screenshot.svg", l.text("截图与录屏", "Screen capture"), screen_switch))
                .child(feature("icons/tool-notes.svg", l.text("便签", "Notes"), notes_switch)))
            .child(self.notice_bar("screen-enable-error", self.projection.screen_notice.clone().map(|e| (e, true))))
            .child(self.notice_bar("notes-enable-error", self.projection.notes_notice.clone().map(|e| (e, true))))
            .child(self.group_separator())
            .child(self.group_heading(l.text("Full 角落", "Full corner")))
            .child(corner)
            .child(div().mt(px(6.)).text_size(px(12.)).line_height(px(18.)).text_color(p.neutral).child(l.text(
                "选择角落扇面中的工具。隐藏录屏入口后，仍可从截图内开始录屏。",
                "Choose the tools in the corner fan. Recording is also available inside screenshot capture.",
            )))
            .child(self.notice_bar("desktop-error", self.projection.desktop_error.clone()
                .or_else(|| self.notice.as_ref().filter(|(_, danger)| *danger).map(|(message, _)| message.clone()))
                .map(|error| (error, true))))
            .into_any_element()
    }
}
