use super::*;

pub(super) const COLORS: [[u8; 4]; 7] = [
    [227, 71, 76, 255],
    [24, 125, 244, 255],
    [25, 154, 77, 255],
    [239, 114, 13, 255],
    [255, 218, 56, 255],
    [255, 255, 255, 255],
    [35, 36, 39, 255],
];
pub(super) const FONTS: [&str; 3] = if cfg!(windows) {
    ["Segoe UI", "Microsoft YaHei UI", "Consolas"]
} else {
    ["Helvetica Neue", "PingFang SC", "Menlo"]
};

impl CaptureEditor {
    pub(super) fn change_mode(
        &mut self,
        g: Group,
        tool: Tool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = if g == Group::Region {
            &mut self.region
        } else {
            &mut self.pen
        };
        if *mode == tool {
            return;
        }
        self.styles[*mode as usize] = self.style.clone();
        self.style = self.styles[tool as usize].clone();
        *mode = tool;
        self.tool = Some(tool);
        if let Some(id) = self.selected {
            let style = self.style.clone();
            self.doc.update(id, |a| {
                a.tool = tool;
                a.style = style;
            });
            self.changed(w, cx);
        }
        self.remember_properties();
        cx.notify();
    }
    pub(super) fn value_limits(&self, g: Group) -> (f32, f32) {
        match g {
            Group::Text | Group::Number => (4., 512.),
            Group::Region if self.region == Tool::Mosaic => (2., 256.),
            _ => (1., 256.),
        }
    }
    pub(super) fn value_label(&self, g: Group) -> &'static str {
        match g {
            Group::Text | Group::Number => self.language.text("字号", "Size"),
            Group::Region if self.region == Tool::Mosaic => self.language.text("粒度", "Block"),
            _ => self.language.text("粗细", "Width"),
        }
    }
    fn style_chip(&self, id: impl Into<ElementId>, name: &str, active: bool) -> Stateful<Div> {
        let m = NeutralMaterial::new(self.night);
        let p = Palette::new(self.night);
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(name.to_owned())
            .h(px(28.))
            .px(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .text_size(px(12.))
            .cursor_pointer()
            .text_color(if active { p.blue } else { p.primary_text() })
            .bg(if active {
                p.blue.opacity(0.12)
            } else {
                transparent_black()
            })
            .hover(move |s| s.bg(m.control_hover()))
    }
    fn colors(&self, cx: &mut Context<Self>) -> Div {
        let p = Palette::new(self.night);
        let mut row = div().flex().items_center().flex_shrink_0().gap(px(1.));
        for (i, color) in COLORS.into_iter().enumerate() {
            let active = self.style.color == color;
            row = row.child(
                div()
                    .id(("capture-color", i))
                    .role(Role::Button)
                    .aria_label(format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]))
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(if active { p.blue } else { transparent_black() })
                    .cursor_pointer()
                    .hover(move |el| el.border_color(p.control_border()))
                    .child(
                        div()
                            .size(px(16.))
                            .rounded(px(5.))
                            .bg(rgb(u32::from_be_bytes([0, color[0], color[1], color[2]])))
                            .border_1()
                            .border_color(p.control_border()),
                    )
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.style.color = color;
                        v.update_selected_style(w, cx);
                    })),
            )
        }
        row
    }
    fn measure_control(&self, g: Group, cx: &mut Context<Self>) -> Div {
        let m = NeutralMaterial::new(self.night);
        let p = Palette::new(self.night);
        let value = self.parameter_value(g);
        let (lo, hi) = self.value_limits(g);
        let step = |increase: bool, cx: &mut Context<Self>| {
            let name = if increase {
                self.language.text("增大", "Increase")
            } else {
                self.language.text("减小", "Decrease")
            };
            self.style_chip(("capture-step", usize::from(increase)), name, false)
                .w(px(24.))
                .px_0()
                .text_size(px(15.))
                .child(if increase { "+" } else { "−" })
                .on_click(cx.listener(move |v, _, w, cx| {
                    let next =
                        (v.parameter_value(g) + if increase { 1. } else { -1. }).clamp(lo, hi);
                    v.set_parameter_value(g, next, true, w, cx);
                }))
        };
        let label = self.value_label(g);
        let [r, gc, b, _] = self.style.color;
        let line = matches!(g, Group::Arrow | Group::Pen)
            || g == Group::Region && self.region == Tool::RegionOutline;
        let sample = div()
            .w(px(36.))
            .h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .text_color(p.neutral)
            .text_size(px(11.));
        let sample = if line {
            sample.child(
                div()
                    .w(px(28.))
                    .h(px(value.clamp(1., 16.)))
                    .rounded_full()
                    .bg(rgb(u32::from_be_bytes([0, r, gc, b])))
                    .border_1()
                    .border_color(p.neutral.opacity(0.22)),
            )
        } else {
            sample.child(label)
        };
        let number = div()
            .id("capture-parameter-slider")
            .role(Role::Button)
            .aria_label(format!("{label} {value:.0} px"))
            .track_focus(&self.slider_focus)
            .w(px(34.))
            .h(px(26.))
            .rounded(px(5.))
            .bg(m.selected_segment())
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.))
            .cursor_col_resize()
            .child(format!("{value:.0}"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                    w.focus(&v.slider_focus, cx);
                    v.scrub = Some((e.position.x.as_f32(), v.parameter_value(g), false));
                    v.parameter_drag = Some(g);
                    cx.stop_propagation();
                }),
            )
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                let d = match e.keystroke.key.as_str() {
                    "left" | "down" => -1.,
                    "right" | "up" => 1.,
                    _ => return,
                };
                v.set_parameter_value(g, (v.parameter_value(g) + d).clamp(lo, hi), true, w, cx);
                cx.stop_propagation();
            }));
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(px(1.))
            .rounded(px(7.))
            .bg(m.well())
            .child(sample)
            .child(step(false, cx))
            .child(number)
            .child(step(true, cx))
    }
    pub(super) fn style_row(&self, g: Group, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let m = NeutralMaterial::new(self.night);
        let p = Palette::new(self.night);
        let l = self.language;
        let (x, width, y, above, room) = self.property_placement(g, w);
        let mut row = div()
            .flex()
            .flex_wrap()
            .w_full()
            .items_center()
            .justify_between()
            .gap(px(5.))
            .flex_shrink_0();
        let modes = match g {
            Group::Region => vec![
                (Tool::RegionOutline, l.text("描边", "Outline")),
                (Tool::RegionFill, l.text("填充", "Fill")),
                (Tool::Mosaic, l.text("马赛克", "Mosaic")),
            ],
            Group::Pen => vec![
                (Tool::Pen, l.text("画笔", "Pen")),
                (Tool::Highlight, l.text("高亮", "Highlight")),
            ],
            _ => vec![],
        };
        if !modes.is_empty() {
            let mut segment = div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .bg(m.well())
                .rounded(px(7.));
            for (tool, name) in modes {
                let active = if g == Group::Region {
                    self.region == tool
                } else {
                    self.pen == tool
                };
                segment = segment.child(
                    self.style_chip(("capture-mode", tool as usize), name, active)
                        .child(name)
                        .on_click(cx.listener(move |v, _, w, cx| v.change_mode(g, tool, w, cx))),
                );
            }
            row = row.child(segment);
        }
        let text = matches!(g, Group::Text | Group::Number);
        if text {
            let name = if self.style.font_family.is_empty() {
                FONTS[0]
            } else {
                self.style.font_family.as_str()
            };
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .flex_shrink_0()
                    .child(
                        self.style_chip("capture-font", name, self.compact.fonts)
                            .w(px(115.))
                            .gap(px(4.))
                            .bg(m.well())
                            .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
                            .child(
                                svg()
                                    .path(if above {
                                        "icons/chevron-up.svg"
                                    } else {
                                        "icons/chevron-down.svg"
                                    })
                                    .size(px(12.))
                                    .text_color(p.neutral),
                            )
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.compact.fonts = !v.compact.fonts;
                                cx.notify();
                            })),
                    )
                    .child(
                        self.style_chip("capture-bold", l.text("粗体", "Bold"), self.style.bold)
                            .w(px(25.))
                            .font_weight(FontWeight::BOLD)
                            .child("B")
                            .on_click(cx.listener(|v, _, w, cx| {
                                v.style.bold = !v.style.bold;
                                v.update_selected_style(w, cx);
                            })),
                    ),
            )
        } else if g == Group::Arrow {
            row = row.child(
                div()
                    .px(px(6.))
                    .text_size(px(12.))
                    .text_color(p.neutral)
                    .child(l.text("箭头粗细", "Arrow width")),
            );
        }
        if g != Group::Region || self.region != Tool::RegionFill {
            row = row.child(self.measure_control(g, cx));
        }
        if g != Group::Region || self.region != Tool::Mosaic {
            row = row.child(self.colors(cx));
        }
        let mut panel = div()
            .id("capture-properties-panel")
            .occlude()
            .w(px(width))
            .max_h(px(room.max(0.)))
            .overflow_y_scroll()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(5.))
            .rounded(px(11.))
            .bg(m.settings_film())
            .border_1()
            .border_color(m.control_edge())
            .shadow(m.menu_shadow())
            .on_mouse_move(cx.listener(|v, e, w, cx| {
                if v.scrub.is_some() {
                    v.pointer_move(e, w, cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, w, cx| {
                    if v.finish_parameter_drag(w, cx) {
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, _, w, cx| {
                    v.dismiss_layer(w, cx);
                    cx.stop_propagation();
                }),
            );
        let mut extra = div()
            .flex()
            .flex_wrap()
            .w_full()
            .items_center()
            .gap(px(5.))
            .flex_shrink_0();
        let mut show_extra = false;
        if text && self.compact.fonts {
            show_extra = true;
            for (i, name) in FONTS.into_iter().enumerate() {
                let active =
                    self.style.font_family == name || (i == 0 && self.style.font_family.is_empty());
                extra = extra.child(
                    self.style_chip(("font-choice", i), name, active)
                        .font_family(name)
                        .child(name)
                        .on_click(cx.listener(move |v, _, w, cx| {
                            v.style.font_family = name.into();
                            v.compact.fonts = false;
                            v.update_selected_style(w, cx);
                        })),
                );
            }
        }
        if g == Group::Text
            && let Some(id) = self.selected
            && self
                .doc
                .objects
                .iter()
                .any(|a| a.id == id && a.tool == Tool::Text)
        {
            show_extra = true;
            let name = l.text("修改文字", "Edit text");
            extra = extra.child(
                self.style_chip("capture-edit-text", name, false)
                    .child(name)
                    .on_click(cx.listener(move |v, _, w, cx| {
                        if let Some(a) = v.doc.objects.iter().find(|a| a.id == id) {
                            let at = a.points[0];
                            v.parameters = None;
                            v.compact.fonts = false;
                            v.begin_text(Some(id), at, w, cx);
                        }
                    })),
            );
        }
        if show_extra && above {
            panel = panel.child(extra).child(row);
        } else {
            panel = panel.child(row).children(show_extra.then_some(extra));
        }
        anchored()
            .anchor(if above {
                Anchor::BottomLeft
            } else {
                Anchor::TopLeft
            })
            .position(point(px(x), px(y)))
            .snap_to_window_with_margin(Edges::all(px(8.)))
            .child(panel)
            .into_any_element()
    }
}
