use super::*;
use ameow_next::desktop_preferences::{Cat, Preferences, Tool};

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
    fn choose_cat(&mut self, cat: Cat, cx: &mut Context<Self>) {
        if cat == self.projection.desktop.cat {
            return;
        }
        let mut next = self.projection.desktop.clone();
        next.cat = cat;
        self.save_desktop(next, cx);
    }
    fn cat_choices(&self, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let ids = ["corner-cat-milk", "corner-cat-ginger", "corner-cat-soot"];
        let labels = [
            l.text("奶团", "Milk"),
            l.text("小橘", "Ginger"),
            l.text("煤球", "Soot"),
        ];
        let mut choices = div()
            .id("corner-cat-choices")
            .role(Role::RadioGroup)
            .aria_label(l.text("猫咪", "Cat"))
            .w_full()
            .flex()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(tokens::THEME_CARD_RADIUS))
            .border_1()
            .border_color(material.control_edge())
            .bg(material.well());
        for (index, cat) in Cat::ALL.into_iter().enumerate() {
            let selected = self.projection.desktop.cat == cat;
            let (container, focus) = self.control_container(ids[index], enabled, cx);
            let control = gpui_base::Button::new(ids[index])
                .role(Role::RadioButton)
                .accessibility_label(labels[index])
                .disabled(!enabled)
                .track_focus(&focus)
                .aria_toggled(if selected {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .w_full()
                .min_w(px(0.))
                .h(px(56.))
                .rounded(px(tokens::THEME_CARD_RADIUS))
                .border_1()
                .border_color(transparent_black())
                .bg(if selected {
                    material.selected_segment()
                } else {
                    transparent_black()
                })
                .flex()
                .flex_col()
                .gap(px(2.))
                .items_center()
                .justify_center()
                .text_size(px(11.))
                .text_color(if enabled && selected {
                    p.primary_text()
                } else {
                    p.neutral
                })
                .opacity(if enabled { 1. } else { 0.5 })
                .child(crate::full_corner::cat_element(
                    cat,
                    crate::full_corner::CatPose::default(),
                    p.night,
                ))
                .child(labels[index])
                .when(enabled, |s| {
                    s.cursor_pointer()
                        .hover(move |s| s.bg(material.control_hover()))
                        .active(move |s| s.bg(material.well()))
                        .when(self.keyboard_focus, |s| {
                            s.focus(move |s| s.border_color(p.blue))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.choose_cat(cat, cx)))
                        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                            let next = match event.keystroke.key.as_str() {
                                "left" | "up" => (index + 2) % 3,
                                "right" | "down" => (index + 1) % 3,
                                "home" => 0,
                                "end" => 2,
                                _ => return,
                            };
                            this.choose_cat(Cat::ALL[next], cx);
                            if let Some(focus) = this.control_focus.borrow().get(ids[next]) {
                                window.focus(focus, cx);
                            }
                            this.reveal_focus.set(true);
                            cx.stop_propagation();
                        }))
                });
            choices = choices.child(container.flex_1().min_w(px(0.)).child(control));
        }
        choices.into_any_element()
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
            .child(self.settings_row(l.text("猫咪", "Cat"), self.cat_choices(enabled, cx)))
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
