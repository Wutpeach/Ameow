use super::*;
use crate::ui_tooltip::TooltipExt as _;

const ROW_HEIGHT: f32 = 35.;
const DIVIDER_HEIGHT: f32 = 12.;

#[derive(Clone, Copy)]
enum Row {
    Direction,
    Line,
    Shape,
    Fill,
    Brush,
    Cap,
    Mask,
    Filter,
    Font,
    TextStyle,
    Ink,
    InkEnabled,
    NumberKind,
    NumberStyle,
    EditText,
    Measure(Field),
    Colors,
    Divider,
    FilterNote,
}

impl Row {
    fn height(self) -> f32 {
        if matches!(self, Self::Divider) {
            DIVIDER_HEIGHT
        } else {
            ROW_HEIGHT
        }
    }
}

impl CaptureEditor {
    fn sheet_rows(&self, g: Group) -> Vec<Row> {
        let mut rows = match g {
            Group::Arrow => vec![Row::Direction, Row::Line],
            Group::Region => {
                let mut rows = vec![Row::Shape, Row::Fill];
                if self.style.shape == Shape::Rectangle {
                    rows.push(Row::Measure(Field::Radius));
                }
                rows
            }
            Group::Pen => vec![Row::Brush, Row::Cap],
            Group::Mosaic => {
                let mut rows = vec![
                    Row::Mask,
                    Row::Filter,
                    Row::Divider,
                    Row::Measure(Field::Primary),
                ];
                if self.style.mask == Mask::Stroke {
                    rows.push(Row::Measure(Field::Diameter));
                }
                rows.push(Row::FilterNote);
                rows
            }
            Group::Text => {
                let mut rows = vec![
                    Row::Font,
                    Row::TextStyle,
                    Row::Measure(Field::Primary),
                    Row::Divider,
                    Row::Ink,
                ];
                if self.compact.ink != Ink::Main {
                    rows.push(Row::InkEnabled);
                }
                if self.selected.is_some_and(|id| {
                    self.doc
                        .objects
                        .iter()
                        .any(|a| a.id == id && a.tool == Tool::Text)
                }) {
                    rows.push(Row::EditText);
                }
                rows
            }
            Group::Number => vec![
                Row::NumberKind,
                Row::NumberStyle,
                Row::Font,
                Row::Measure(Field::Start),
                Row::Measure(Field::Primary),
            ],
        };
        if matches!(g, Group::Arrow | Group::Region | Group::Pen) {
            rows.push(Row::Divider);
            if g != Group::Region || self.region != Tool::RegionFill {
                rows.push(Row::Measure(Field::Primary));
            }
            rows.push(Row::Measure(Field::Opacity));
        }
        if g != Group::Mosaic {
            if g != Group::Text {
                rows.push(Row::Divider);
            }
            rows.push(Row::Colors);
        }
        rows
    }

    pub(in crate::capture_editor) fn sheet_height(&self, g: Group) -> f32 {
        self.sheet_rows(g).into_iter().map(Row::height).sum()
    }

    pub(in crate::capture_editor) fn sheet_body(
        &self,
        g: Group,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = div().w(px(width)).flex().flex_col().flex_shrink_0();
        for row in self.sheet_rows(g) {
            body = body.child(match row {
                Row::Measure(field) => self.sheet_measure(g, field, width, cx),
                Row::Colors => self.sheet_colors(width, cx),
                Row::Divider => div()
                    .w_full()
                    .h(px(DIVIDER_HEIGHT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .w_full()
                            .h(px(1.))
                            .bg(NeutralMaterial::new(self.night).control_edge()),
                    ),
                Row::FilterNote => {
                    let label = if self.style.filter == Filter::Blur {
                        self.language
                            .text("模糊仍可能辨认内容", "Blur may leave details readable")
                    } else {
                        self.language
                            .text("贴图保留原图", "PIN retains the original")
                    };
                    div()
                        .w_full()
                        .h(px(ROW_HEIGHT))
                        .flex_none()
                        .flex()
                        .items_center()
                        .text_size(px(11.))
                        .text_color(Palette::new(self.night).neutral)
                        .child(label)
                }
                _ => self.sheet_options(g, row, width, cx),
            });
        }
        body
    }

    fn sheet_options(&self, g: Group, row: Row, width: f32, cx: &mut Context<Self>) -> Div {
        let l = self.language;
        let st = &self.style;
        let m = NeutralMaterial::new(self.night);
        let p = Palette::new(self.night);
        let label = match row {
            Row::Direction => l.text("方向", "Direction"),
            Row::Line => l.text("线型", "Line"),
            Row::Shape => l.text("形状", "Shape"),
            Row::Fill => l.text("填充", "Fill"),
            Row::Brush => l.text("笔触", "Brush"),
            Row::Cap => l.text("笔头", "Tip"),
            Row::Mask => l.text("范围", "Mask"),
            Row::Filter => l.text("效果", "Effect"),
            Row::Font => l.text("字体", "Font"),
            Row::TextStyle | Row::NumberStyle => l.text("样式", "Style"),
            Row::Ink => l.text("着色", "Target"),
            Row::InkEnabled => l.text("显示", "Show"),
            Row::NumberKind => l.text("编号", "Number"),
            Row::EditText => l.text("文字", "Text"),
            _ => "",
        };
        let control_width = (width - 58.).max(1.);
        let mut controls = div()
            .w(px(control_width))
            .min_w_0()
            .h(px(28.))
            .flex()
            .items_center()
            .gap(px(7.));
        match row {
            Row::Direction => {
                let mut segment = self.sheet_segment();
                for (i, (direction, name, icon)) in [
                    (
                        Direction::Line,
                        l.text("直线", "Line"),
                        "icons/sheet-line.svg",
                    ),
                    (
                        Direction::Forward,
                        l.text("单向箭头", "One arrow"),
                        "icons/sheet-arrow.svg",
                    ),
                    (
                        Direction::Both,
                        l.text("双向箭头", "Both arrows"),
                        "icons/sheet-both.svg",
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    segment = segment.child(self.sheet_style_option(
                        ("sheet-direction", i),
                        name,
                        st.direction == direction,
                        Some(icon),
                        cx,
                        move |s| s.direction = direction,
                    ));
                }
                controls = controls.child(segment);
            }
            Row::Line | Row::Cap | Row::Shape => {
                if matches!(row, Row::Shape) {
                    let mut segment = self.sheet_segment();
                    for (i, (shape, name, icon)) in [
                        (
                            Shape::Rectangle,
                            l.text("矩形", "Rectangle"),
                            "icons/sheet-square.svg",
                        ),
                        (
                            Shape::Ellipse,
                            l.text("椭圆", "Ellipse"),
                            "icons/sheet-circle.svg",
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        segment = segment.child(self.sheet_style_option(
                            ("sheet-shape", i),
                            name,
                            st.shape == shape,
                            Some(icon),
                            cx,
                            move |s| s.shape = shape,
                        ));
                    }
                    controls = controls.child(segment);
                } else if matches!(row, Row::Cap) {
                    let mut segment = self.sheet_segment();
                    for (i, (brush, name)) in [
                        (Brush::Round, l.text("圆头", "Round")),
                        (Brush::Square, l.text("方头", "Square")),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        segment = segment.child(self.sheet_style_option(
                            ("sheet-cap", i),
                            name,
                            st.brush == brush,
                            None,
                            cx,
                            move |s| s.brush = brush,
                        ));
                    }
                    controls = controls.child(segment);
                }
                let dash = matches!(row, Row::Line)
                    || matches!(row, Row::Shape) && self.region != Tool::RegionFill
                    || matches!(row, Row::Cap) && (self.pen == Tool::Highlight || !st.soft);
                if dash {
                    let mut segment = self.sheet_segment();
                    for (i, (value, name, icon)) in [
                        (false, l.text("实线", "Solid"), "icons/sheet-line.svg"),
                        (true, l.text("虚线", "Dashed"), "icons/sheet-dashed.svg"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        segment = segment.child(self.sheet_style_option(
                            ("sheet-dash", i),
                            name,
                            st.dashed == value,
                            Some(icon),
                            cx,
                            move |s| s.dashed = value,
                        ));
                    }
                    controls = controls.child(segment);
                }
                if matches!(row, Row::Line) && st.direction != Direction::Line {
                    let mut segment = self.sheet_segment();
                    for (i, (tip, name, icon)) in [
                        (
                            Tip::Solid,
                            l.text("实心箭头", "Solid tip"),
                            "icons/sheet-tip-solid.svg",
                        ),
                        (
                            Tip::Open,
                            l.text("开放箭头", "Open tip"),
                            "icons/sheet-tip-open.svg",
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        segment = segment.child(self.sheet_style_option(
                            ("sheet-tip", i),
                            name,
                            st.tip == tip,
                            Some(icon),
                            cx,
                            move |s| s.tip = tip,
                        ));
                    }
                    controls = controls.child(segment);
                }
            }
            Row::Fill => {
                let mut segment = self.sheet_segment();
                for (i, (tool, fill, name)) in [
                    (Tool::RegionOutline, false, l.text("空心", "None")),
                    (Tool::RegionOutline, true, l.text("浅填充", "Tint")),
                    (Tool::RegionFill, false, l.text("实色", "Solid")),
                ]
                .into_iter()
                .enumerate()
                {
                    let active =
                        self.region == tool && (tool == Tool::RegionFill || st.fill == fill);
                    segment = segment.child(
                        self.sheet_choice(("sheet-fill", i), name, active, None)
                            .on_click(cx.listener(move |v, _, w, cx| {
                                if !active {
                                    v.mode(g, tool, w, cx, |s| s.fill = fill);
                                }
                            })),
                    );
                }
                controls = controls.child(segment);
            }
            Row::Brush => {
                let mut segment = self.sheet_segment();
                for (i, (tool, soft, name)) in [
                    (Tool::Pen, false, l.text("画笔", "Pen")),
                    (Tool::Highlight, false, l.text("荧光笔", "Highlight")),
                    (Tool::Pen, true, l.text("软笔", "Soft")),
                ]
                .into_iter()
                .enumerate()
                {
                    let active = self.pen == tool && (tool == Tool::Highlight || st.soft == soft);
                    segment = segment.child(
                        self.sheet_choice(("sheet-brush", i), name, active, None)
                            .on_click(cx.listener(move |v, _, w, cx| {
                                if !active {
                                    v.mode(g, tool, w, cx, |s| s.soft = soft);
                                }
                            })),
                    );
                }
                controls = controls.child(segment);
            }
            Row::Mask => {
                let mut segment = self.sheet_segment();
                for (i, (kind, name)) in [
                    (Mask::Rectangle, l.text("矩形", "Box")),
                    (Mask::Stroke, l.text("涂抹", "Brush")),
                ]
                .into_iter()
                .enumerate()
                {
                    segment = segment.child(
                        self.sheet_choice(("sheet-mask", i), name, st.mask == kind, None)
                            .on_click(cx.listener(move |v, _, w, cx| {
                                if v.style.mask != kind {
                                    v.selected = None;
                                    v.tool = Some(Tool::Mosaic);
                                    v.style.mask = kind;
                                    v.update_selected_style(w, cx);
                                }
                            })),
                    );
                }
                controls = controls.child(segment);
            }
            Row::Filter => {
                let mut segment = self.sheet_segment();
                for (i, (filter, name)) in [
                    (Filter::Pixelate, l.text("像素化", "Pixelate")),
                    (Filter::Blur, l.text("模糊", "Blur")),
                ]
                .into_iter()
                .enumerate()
                {
                    segment = segment.child(self.sheet_style_option(
                        ("sheet-filter", i),
                        name,
                        st.filter == filter,
                        None,
                        cx,
                        move |s| s.filter = filter,
                    ));
                }
                controls = controls.child(segment);
            }
            Row::Font => {
                let name = if st.font_family.is_empty() {
                    FONTS[0]
                } else {
                    st.font_family.as_str()
                };
                controls = controls.child(
                    div()
                        .id("capture-font")
                        .role(Role::Button)
                        .aria_label(l.text("选择字体", "Choose font"))
                        .flex_1()
                        .min_w_0()
                        .h(px(28.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .bg(m.well())
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_size(px(12.))
                        .text_color(p.primary_text())
                        .cursor_pointer()
                        .hover(move |v| v.bg(m.control_hover()))
                        .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
                        .child(
                            svg()
                                .path("icons/chevron-down.svg")
                                .size(px(12.))
                                .text_color(p.neutral),
                        )
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.compact.fonts = !v.compact.fonts;
                            cx.notify();
                        })),
                );
                if g == Group::Number {
                    controls = controls.child(self.type_button(0, cx));
                }
            }
            Row::TextStyle => {
                for i in 0..3 {
                    controls = controls.child(self.type_button(i, cx));
                }
            }
            Row::Ink => {
                let mut segment = self.sheet_segment();
                for (i, (ink, name)) in [
                    (Ink::Main, l.text("文字", "Text")),
                    (Ink::Outline, l.text("描边", "Outline")),
                    (Ink::Background, l.text("底色", "Fill")),
                ]
                .into_iter()
                .enumerate()
                {
                    segment = segment.child(
                        self.sheet_choice(("sheet-ink", i), name, self.compact.ink == ink, None)
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.compact.ink = ink;
                                cx.notify();
                            })),
                    );
                }
                controls = controls.child(segment);
            }
            Row::InkEnabled => {
                let ink = self.compact.ink;
                let enabled = if ink == Ink::Outline {
                    st.outline.is_some()
                } else {
                    st.background.is_some()
                };
                let mut segment = self.sheet_segment();
                for (i, (on, name)) in
                    [(false, l.text("关闭", "Off")), (true, l.text("开启", "On"))]
                        .into_iter()
                        .enumerate()
                {
                    segment = segment.child(
                        self.sheet_choice(("sheet-ink-enabled", i), name, enabled == on, None)
                            .on_click(cx.listener(move |v, _, w, cx| {
                                let [r, g, b, _] = v.style.color;
                                let light =
                                    u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114
                                        > 155000;
                                let slot = if ink == Ink::Outline {
                                    &mut v.style.outline
                                } else {
                                    &mut v.style.background
                                };
                                if slot.is_some() != on {
                                    *slot = on.then_some(if light { COLORS[6] } else { COLORS[5] });
                                    v.update_selected_style(w, cx);
                                }
                            })),
                    );
                }
                controls = controls.child(segment);
            }
            Row::NumberKind | Row::NumberStyle => {
                let mut segment = self.sheet_segment();
                for (i, (value, name)) in if matches!(row, Row::NumberKind) {
                    [
                        (false, l.text("数字", "Numbers")),
                        (true, l.text("字母", "Letters")),
                    ]
                } else {
                    [
                        (false, l.text("实心", "Solid")),
                        (true, l.text("空心", "Hollow")),
                    ]
                }
                .into_iter()
                .enumerate()
                {
                    let active = if matches!(row, Row::NumberKind) {
                        st.letters == value
                    } else {
                        st.hollow == value
                    };
                    segment = segment.child(self.sheet_style_option(
                        (
                            "sheet-number",
                            usize::from(matches!(row, Row::NumberStyle)) * 2 + i,
                        ),
                        name,
                        active,
                        None,
                        cx,
                        move |s| {
                            if matches!(row, Row::NumberKind) {
                                s.letters = value
                            } else {
                                s.hollow = value
                            }
                        },
                    ));
                }
                controls = controls.child(segment);
            }
            Row::EditText => {
                if let Some(id) = self.selected {
                    let name = l.text("修改文字", "Edit text");
                    controls = controls.child(
                        self.sheet_choice("capture-edit-text", name, false, None)
                            .on_click(cx.listener(move |v, _, w, cx| {
                                if let Some(a) = v
                                    .doc
                                    .objects
                                    .iter()
                                    .find(|a| a.id == id && a.tool == Tool::Text)
                                {
                                    let at = a.points[0];
                                    v.parameters = None;
                                    v.compact.fonts = false;
                                    v.begin_text(Some(id), at, w, cx);
                                }
                            })),
                    );
                }
            }
            _ => {}
        }
        div()
            .w(px(width))
            .h(px(ROW_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .w(px(50.))
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(p.neutral)
                    .truncate()
                    .child(label),
            )
            .child(controls)
    }

    fn type_button(&self, i: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let l = self.language;
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        let (name, letter, active) = [
            (l.text("粗体", "Bold"), "B", self.style.bold),
            (l.text("斜体", "Italic"), "I", self.style.italic),
            (l.text("下划线", "Underline"), "U", self.style.underline),
        ][i];
        let mut button = div()
            .id(("sheet-text-style", i))
            .role(Role::Button)
            .aria_label(name)
            .w(px(30.))
            .h(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .text_size(px(14.))
            .text_color(if active { p.blue } else { p.primary_text() })
            .bg(if active {
                p.blue.opacity(0.12)
            } else {
                transparent_black()
            })
            .cursor_pointer()
            .hover(move |v| v.bg(m.control_hover()));
        let icon = match letter {
            "I" => "icons/italic.svg",
            "U" => "icons/sheet-underline.svg",
            _ => "icons/bold.svg",
        };
        button = button.child(svg().path(icon).size(px(16.)).text_color(if active {
            p.blue
        } else {
            p.primary_text()
        }));
        button
            .when_some(self.sheet.tooltips.clone(), |button, tip| {
                button.tooltip_above(&tip, move |_, cx| {
                    cx.new(|_| crate::settings_window::HelpTooltip {
                        text: name.into(),
                        night: p.night,
                    })
                    .into()
                })
            })
            .on_click(cx.listener(move |v, _, w, cx| {
                match i {
                    0 => v.style.bold = !v.style.bold,
                    1 => v.style.italic = !v.style.italic,
                    _ => v.style.underline = !v.style.underline,
                }
                v.update_selected_style(w, cx);
            }))
    }
    fn sheet_segment(&self) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .h(px(28.))
            .p(px(2.))
            .flex()
            .items_center()
            .rounded(px(7.))
            .bg(NeutralMaterial::new(self.night).well())
    }

    fn sheet_choice(
        &self,
        id: impl Into<ElementId>,
        name: &'static str,
        active: bool,
        icon: Option<&'static str>,
    ) -> Stateful<Div> {
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(name)
            .flex_1()
            .min_w_0()
            .h(px(24.))
            .px(px(2.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .text_size(px(12.))
            .text_color(if active { p.blue } else { p.primary_text() })
            .bg(if active {
                m.selected_segment()
            } else {
                transparent_black()
            })
            .cursor_pointer()
            .hover(move |v| v.bg(m.control_hover()))
            .when_some(icon, |v, icon| {
                v.child(
                    svg()
                        .path(icon)
                        .w(px(
                            if matches!(icon, "icons/sheet-circle.svg" | "icons/sheet-square.svg") {
                                18.
                            } else {
                                34.
                            },
                        ))
                        .h(px(18.))
                        .text_color(if active { p.blue } else { p.primary_text() }),
                )
            })
            .when(icon.is_none(), |v| v.child(name))
            .when(icon.is_some(), |v| {
                v.when_some(self.sheet.tooltips.clone(), |v, tip| {
                    v.tooltip_above(&tip, move |_, cx| {
                        cx.new(|_| crate::settings_window::HelpTooltip {
                            text: name.into(),
                            night: p.night,
                        })
                        .into()
                    })
                })
            })
    }

    fn sheet_style_option(
        &self,
        id: impl Into<ElementId>,
        name: &'static str,
        active: bool,
        icon: Option<&'static str>,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Style) + 'static,
    ) -> Stateful<Div> {
        self.sheet_choice(id, name, active, icon)
            .on_click(cx.listener(move |v, _, w, cx| {
                let before = v.style.clone();
                change(&mut v.style);
                if v.style != before {
                    v.update_selected_style(w, cx);
                }
            }))
    }
}
