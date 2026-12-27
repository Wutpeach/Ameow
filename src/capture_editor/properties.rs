pub(super) mod adjust;
mod sheet;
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

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) enum Field {
    #[default]
    Primary,
    Opacity,
    Radius,
    Diameter,
    Start,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Ink {
    #[default]
    Main,
    Outline,
    Background,
}
#[derive(Clone, Copy)]
pub(super) struct Scrub {
    pub group: Group,
    pub field: Field,
    pub x: f32,
    pub initial: f32,
    pub changed: bool,
}

impl CaptureEditor {
    pub(super) fn begin_scrub(&mut self, group: Group, field: Field, x: f32) {
        self.scrub = Some(Scrub {
            group,
            field,
            x,
            initial: self.field_value(group, field),
            changed: false,
        });
    }
    fn mode(
        &mut self,
        g: Group,
        tool: Tool,
        w: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Style),
    ) {
        let mode = if g == Group::Region {
            &mut self.region
        } else {
            &mut self.pen
        };
        if *mode != tool && g == Group::Pen {
            self.styles[*mode as usize] = self.style.clone();
            self.style = self.styles[tool as usize].clone();
        }
        change(&mut self.style);
        *mode = tool;
        self.styles[tool as usize] = self.style.clone();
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
            Group::Mosaic => (2., 256.),
            _ => (1., 256.),
        }
    }
    pub(super) fn value_label(&self, g: Group) -> &'static str {
        match g {
            Group::Text | Group::Number => self.language.text("字号", "Size"),
            Group::Mosaic if self.style.filter == Filter::Blur => {
                self.language.text("强度", "Blur")
            }
            Group::Mosaic => self.language.text("粒度", "Block"),
            _ => self.language.text("粗细", "Width"),
        }
    }
    pub(super) fn field_limits(&self, g: Group, f: Field) -> (f32, f32) {
        match f {
            Field::Primary => self.value_limits(g),
            Field::Diameter => (1., 512.),
            Field::Radius => (0., 512.),
            Field::Start => (1., 9999.),
            Field::Opacity => (1., 100.),
        }
    }
    pub(super) fn field_value(&self, g: Group, f: Field) -> f32 {
        match f {
            Field::Primary => self.parameter_value(g),
            Field::Diameter => self.style.brush_size as f32,
            Field::Radius => self.style.radius as f32,
            Field::Start => self
                .selected
                .and_then(|id| self.doc.objects.iter().find(|obj| obj.id == id))
                .map_or(self.style.start, |obj| obj.number) as f32,
            Field::Opacity => {
                (f32::from(self.style.ink(self.tool_for(g))[3]) * 100. / 255.).round()
            }
        }
    }
    pub(super) fn adjust(
        &mut self,
        g: Group,
        f: Field,
        value: f32,
        history: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.field_value(g, f) == value {
            return;
        }
        match f {
            Field::Primary => return self.set_parameter_value(g, value, history, w, cx),
            Field::Radius => self.style.radius = value as u32,
            Field::Diameter => self.style.brush_size = value as u32,
            Field::Opacity if matches!(g, Group::Region | Group::Pen | Group::Arrow) => {
                self.style.opacity = Some((value * 255. / 100.).round() as u8)
            }
            Field::Opacity => return,
            Field::Start => self.style.start = value as u32,
        }
        self.apply_style(history, f == Field::Start, w, cx);
    }
    fn field_name(&self, g: Group, f: Field) -> &'static str {
        let l = self.language;
        match f {
            Field::Primary => self.value_label(g),
            Field::Diameter => l.text("笔刷", "Brush"),
            Field::Radius => l.text("圆角", "Radius"),
            Field::Opacity => l.text("不透明度", "Opacity"),
            Field::Start if self.selected.is_some() => l.text("序号", "Value"),
            Field::Start => l.text("起始", "Start"),
        }
    }
    fn formatted(&self, g: Group, f: Field) -> String {
        let value = self.field_value(g, f);
        match f {
            Field::Start => glyphs::label(value as u32, self.style.letters),
            Field::Opacity => format!("{value:.0}%"),
            _ => format!("{value:.0}"),
        }
    }
    pub(super) fn wheel_label(&self, g: Group) -> String {
        if self.wheel.opacity {
            format!(
                "{}  {}",
                self.field_name(g, Field::Opacity),
                self.formatted(g, Field::Opacity)
            )
        } else {
            format!("{}  {:.0} px", self.value_label(g), self.parameter_value(g))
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
            let active = match self.compact.ink {
                Ink::Main => Some(self.style.color),
                Ink::Outline => self.style.outline,
                Ink::Background => self.style.background,
            } == Some(color);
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
                        match v.compact.ink {
                            Ink::Main => v.style.color = color,
                            Ink::Outline => v.style.outline = Some(color),
                            Ink::Background => v.style.background = Some(color),
                        }
                        v.update_selected_style(w, cx);
                    })),
            )
        }
        row
    }
    fn measure_control(&self, g: Group, f: Field, cx: &mut Context<Self>) -> Div {
        let m = NeutralMaterial::new(self.night);
        let p = Palette::new(self.night);
        let value = self.field_value(g, f);
        let (lo, hi) = self.field_limits(g, f);
        let step = |increase: bool, cx: &mut Context<Self>| {
            let name = if increase {
                self.language.text("增大", "Increase")
            } else {
                self.language.text("减小", "Decrease")
            };
            self.style_chip(
                ("capture-step", 2 * (f as usize) + usize::from(increase)),
                name,
                false,
            )
            .w(px(24.))
            .px_0()
            .text_size(px(15.))
            .child(if increase { "+" } else { "−" })
            .on_click(cx.listener(move |v, _, w, cx| {
                let next = (v.field_value(g, f) + if increase { 1. } else { -1. }).clamp(lo, hi);
                v.adjust(g, f, next, true, w, cx);
            }))
        };
        let label = self.field_name(g, f);
        let [r, gc, b, _] = self.style.color;
        let line = f == Field::Primary
            && (matches!(g, Group::Arrow | Group::Pen)
                || g == Group::Region && self.region == Tool::RegionOutline);
        let sample = div()
            .w(px(if f == Field::Opacity {
                48.
            } else if line {
                36.
            } else {
                42.
            }))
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
            .id(("capture-parameter-slider", f as usize))
            .role(Role::Button)
            .aria_label(format!("{label} {}", self.formatted(g, f)))
            .track_focus(&self.slider_focus[f as usize])
            .w(px(if matches!(f, Field::Start | Field::Opacity) {
                46.
            } else {
                34.
            }))
            .h(px(26.))
            .rounded(px(5.))
            .bg(m.selected_segment())
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.))
            .cursor_col_resize()
            .child(self.formatted(g, f))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                    w.focus(&v.slider_focus[f as usize], cx);
                    v.begin_scrub(g, f, e.position.x.as_f32());
                    cx.stop_propagation();
                }),
            )
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                let d = match e.keystroke.key.as_str() {
                    "left" | "down" => -1.,
                    "right" | "up" => 1.,
                    _ => return,
                };
                v.adjust(g, f, (v.field_value(g, f) + d).clamp(lo, hi), true, w, cx);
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
    fn option(
        &self,
        id: &'static str,
        name: &'static str,
        active: bool,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Style) + 'static,
    ) -> Stateful<Div> {
        self.style_chip(id, name, active)
            .child(name)
            .on_click(cx.listener(move |v, _, w, cx| {
                let before = v.style.clone();
                change(&mut v.style);
                if v.style != before {
                    v.update_selected_style(w, cx);
                }
            }))
    }
    fn palette_target(
        &self,
        ink: Ink,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let active = self.compact.ink == ink;
        let color = match ink {
            Ink::Main => Some(self.style.color),
            Ink::Outline => self.style.outline,
            Ink::Background => self.style.background,
        };
        let edge = Palette::new(self.night).control_border();
        self.style_chip(("ink-target", ink as usize), label, active)
            .gap(px(4.))
            .child(
                div()
                    .size(px(11.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(edge)
                    .when_some(color, |v, c| {
                        v.bg(rgb(u32::from_be_bytes([0, c[0], c[1], c[2]])))
                    }),
            )
            .child(label)
            .on_click(cx.listener(move |v, _, w, cx| {
                let previous = v.compact.ink;
                v.compact.ink = ink;
                if ink != Ink::Main {
                    let slot = if ink == Ink::Outline {
                        &mut v.style.outline
                    } else {
                        &mut v.style.background
                    };
                    if slot.is_none() {
                        let [r, g, b, _] = v.style.color;
                        let light =
                            u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 155000;
                        *slot = Some(if light { COLORS[6] } else { COLORS[5] });
                        v.update_selected_style(w, cx);
                    } else if previous == ink {
                        *slot = None;
                        v.compact.ink = Ink::Main;
                        v.update_selected_style(w, cx);
                    }
                }
                cx.notify();
            }))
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
        let group = || {
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .bg(m.well())
                .rounded(px(7.))
        };
        let st = &self.style;
        match g {
            Group::Arrow => {
                let mut choices = group();
                for (key, d, name) in [
                    ("line", Direction::Line, l.text("直线", "Line")),
                    ("forward", Direction::Forward, l.text("单向", "One")),
                    ("both", Direction::Both, l.text("双向", "Both")),
                ] {
                    choices =
                        choices.child(
                            self.option(key, name, st.direction == d, cx, move |s| s.direction = d),
                        );
                }
                row = row.child(choices);
            }
            Group::Region => {
                row = row.child(
                    group()
                        .child(self.option(
                            "rect",
                            l.text("矩形", "Rectangle"),
                            st.shape == Shape::Rectangle,
                            cx,
                            |s| s.shape = Shape::Rectangle,
                        ))
                        .child(self.option(
                            "oval",
                            l.text("椭圆", "Ellipse"),
                            st.shape == Shape::Ellipse,
                            cx,
                            |s| s.shape = Shape::Ellipse,
                        )),
                );
            }
            Group::Pen => {
                let mut choices = group();
                for (i, (tool, soft, name)) in [
                    (Tool::Pen, false, l.text("画笔", "Pen")),
                    (Tool::Highlight, false, l.text("荧光", "Highlight")),
                    (Tool::Pen, true, l.text("软笔", "Soft")),
                ]
                .into_iter()
                .enumerate()
                {
                    let active = self.pen == tool && (tool == Tool::Highlight || soft == st.soft);
                    choices = choices.child(
                        self.style_chip(("pen-mode", i), name, active)
                            .child(name)
                            .on_click(cx.listener(move |v, _, w, cx| {
                                if !active {
                                    v.mode(g, tool, w, cx, |s| s.soft = soft);
                                }
                            })),
                    );
                }
                row = row.child(choices);
            }
            Group::Mosaic => {
                let mut masks = group();
                for (kind, name) in [
                    (Mask::Rectangle, l.text("矩形", "Box")),
                    (Mask::Stroke, l.text("涂抹", "Brush")),
                ] {
                    masks = masks.child(
                        self.style_chip(("mask-kind", kind as usize), name, st.mask == kind)
                            .child(name)
                            .on_click(cx.listener(move |v, _, w, cx| {
                                // Changing the next gesture must never reduce the area of an existing mask.
                                if v.style.mask != kind {
                                    v.selected = None;
                                    v.tool = Some(Tool::Mosaic);
                                    v.style.mask = kind;
                                    v.update_selected_style(w, cx);
                                }
                            })),
                    );
                }
                row = row.child(masks).child(
                    group()
                        .child(self.option(
                            "pixelate",
                            l.text("像素化", "Pixelate"),
                            st.filter == Filter::Pixelate,
                            cx,
                            |s| s.filter = Filter::Pixelate,
                        ))
                        .child(self.option(
                            "blur",
                            l.text("模糊", "Blur"),
                            st.filter == Filter::Blur,
                            cx,
                            |s| s.filter = Filter::Blur,
                        )),
                );
            }
            _ => {}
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
                            .w(px(if width >= 490. { 145. } else { 115. }))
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
        }
        if g != Group::Region || self.region != Tool::RegionFill {
            row = row.child(self.measure_control(g, Field::Primary, cx));
        }
        if g != Group::Mosaic {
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

        let dash = |cx: &mut Context<Self>| {
            self.option("dash", l.text("虚线", "Dashed"), st.dashed, cx, |s| {
                s.dashed = !s.dashed
            })
        };
        if !text || !self.compact.fonts {
            match g {
                Group::Arrow => {
                    if st.direction != Direction::Line {
                        extra = extra.child(
                            group()
                                .child(self.option(
                                    "tip-solid",
                                    l.text("实心箭头", "Solid tip"),
                                    st.tip == Tip::Solid,
                                    cx,
                                    |s| s.tip = Tip::Solid,
                                ))
                                .child(self.option(
                                    "tip-open",
                                    l.text("开放箭头", "Open tip"),
                                    st.tip == Tip::Open,
                                    cx,
                                    |s| s.tip = Tip::Open,
                                )),
                        );
                    }
                    extra = extra.child(dash(cx));
                }
                Group::Region => {
                    let solid = self.region == Tool::RegionFill;
                    let mut fills = group();
                    for (i, (mode, fill, name)) in [
                        (Tool::RegionOutline, false, l.text("空心", "None")),
                        (Tool::RegionOutline, true, l.text("填充", "Tint")),
                        (Tool::RegionFill, false, l.text("实色", "Solid")),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let active = mode == self.region && (solid || fill == st.fill);
                        fills = fills.child(
                            self.style_chip(("region-fill", i), name, active)
                                .child(name)
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    if !active {
                                        v.mode(g, mode, w, cx, |s| s.fill = fill);
                                    }
                                })),
                        );
                    }
                    extra = extra.child(fills);
                    if !solid {
                        extra = extra.child(dash(cx));
                    }
                    if st.shape == Shape::Rectangle {
                        extra = extra.child(self.measure_control(g, Field::Radius, cx));
                    }
                }
                Group::Pen => {
                    extra = extra.child(
                        group()
                            .child(self.option(
                                "round",
                                l.text("圆头", "Round"),
                                st.brush == Brush::Round,
                                cx,
                                |s| s.brush = Brush::Round,
                            ))
                            .child(self.option(
                                "square",
                                l.text("方头", "Square"),
                                st.brush == Brush::Square,
                                cx,
                                |s| s.brush = Brush::Square,
                            )),
                    );
                    if self.pen == Tool::Highlight || !st.soft {
                        extra = extra.child(dash(cx));
                    }
                }
                Group::Mosaic => {
                    if st.mask == Mask::Stroke {
                        extra = extra.child(self.measure_control(g, Field::Diameter, cx));
                    }
                    let warning = if st.filter == Filter::Blur {
                        l.text("模糊仍可能辨认内容", "Blur can leave details readable")
                    } else {
                        l.text("贴图保留原图", "PIN retains the original")
                    };
                    extra = extra.child(
                        div()
                            .px(px(5.))
                            .text_size(px(11.))
                            .text_color(p.neutral)
                            .child(warning),
                    );
                }
                Group::Text => {
                    extra = extra
                        .child(
                            group()
                                .child(self.option(
                                    "italic",
                                    l.text("斜体", "Italic"),
                                    st.italic,
                                    cx,
                                    |s| s.italic = !s.italic,
                                ))
                                .child(self.option(
                                    "underline",
                                    l.text("下划线", "Underline"),
                                    st.underline,
                                    cx,
                                    |s| s.underline = !s.underline,
                                )),
                        )
                        .child(
                            group()
                                .child(self.palette_target(Ink::Main, l.text("文字", "Text"), cx))
                                .child(self.palette_target(
                                    Ink::Outline,
                                    l.text("描边", "Outline"),
                                    cx,
                                ))
                                .child(self.palette_target(
                                    Ink::Background,
                                    l.text("底色", "Fill"),
                                    cx,
                                )),
                        );
                }
                Group::Number => {
                    extra = extra
                        .child(
                            group()
                                .child(self.option(
                                    "digits",
                                    l.text("数字", "123"),
                                    !st.letters,
                                    cx,
                                    |s| s.letters = false,
                                ))
                                .child(self.option(
                                    "letters",
                                    l.text("字母", "ABC"),
                                    st.letters,
                                    cx,
                                    |s| s.letters = true,
                                )),
                        )
                        .child(self.measure_control(g, Field::Start, cx))
                        .child(
                            group()
                                .child(self.option(
                                    "disk",
                                    l.text("实心", "Solid"),
                                    !st.hollow,
                                    cx,
                                    |s| s.hollow = false,
                                ))
                                .child(self.option(
                                    "ring",
                                    l.text("空心", "Hollow"),
                                    st.hollow,
                                    cx,
                                    |s| s.hollow = true,
                                )),
                        );
                    if self.selected.is_none() {
                        extra = extra.child(div().text_size(px(12.)).text_color(p.neutral).child(
                            format!(
                                "{} {}",
                                l.text("下一个", "Next"),
                                glyphs::label(self.next_number(), st.letters)
                            ),
                        ));
                    }
                }
            }
            if matches!(g, Group::Arrow | Group::Pen | Group::Region) {
                extra =
                    extra
                        .child(div().flex_1())
                        .child(self.measure_control(g, Field::Opacity, cx));
            }
        }
        if self.radial && self.pin.is_none() && matches!(g, Group::Region | Group::Mosaic) {
            let other = if g == Group::Region {
                Group::Mosaic
            } else {
                Group::Region
            };
            let label = other.label(l == Language::Chinese);
            extra = extra.child(
                self.style_chip("switch-shape-mask", label, false)
                    .child(label)
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.parameters(other, v.parameter_from_menu, cx)
                    })),
            );
        }
        if !self.uses_compact() {
            extra = extra.child(self.button(
                "properties-close",
                l.text("返回", "Back"),
                Action::Back,
                cx,
            ));
        }

        if text && self.compact.fonts {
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
        if above {
            panel = panel.child(extra).child(row);
        } else {
            panel = panel.child(row).child(extra);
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
