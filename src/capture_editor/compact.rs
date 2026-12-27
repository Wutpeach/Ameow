use super::*;

const KEYS: [&str; 6] = ["Q", "W", "E", "R", "A", "S"];
pub(super) const WIDTH: f32 = 542.;
const DELAY: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Tool(Group),
    Style(Group),
    Record,
    Copy,
    Pin,
    Save,
    More,
    Close,
    Undo,
    Redo,
    Delete,
}
use Item::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Popup {
    Save { save_as: bool },
    Record,
}

#[derive(Default)]
pub(super) struct Interaction {
    pub(super) popup: Option<Popup>,
    pub(super) fonts: bool,
    pub(super) ink: properties::Ink,
    hover: Option<(Item, Instant)>,
    timer: Option<Task<()>>,
}
impl Interaction {
    pub(super) fn clear_hover(&mut self) -> bool {
        self.timer = None;
        self.hover.take().is_some()
    }
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) fn tip_visible(&self) -> bool {
        self.tip().is_some()
    }
    fn tip(&self) -> Option<Item> {
        self.hover
            .filter(|(_, since)| since.elapsed() >= DELAY)
            .map(|(item, _)| item)
    }
}

#[derive(Clone, Copy, Debug)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}
impl Area {
    fn center(self) -> f32 {
        self.x + self.w / 2.
    }
    fn bottom(self) -> f32 {
        self.y + self.h
    }
    fn contains(self, [x, y]: [f32; 2]) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.bottom()).contains(&y)
    }
    fn overlaps(self, other: Self) -> bool {
        self.x < other.x + other.w
            && self.x + self.w > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }
    fn place(self, el: Stateful<Div>) -> Stateful<Div> {
        el.absolute()
            .left(px(self.x))
            .top(px(self.y))
            .w(px(self.w))
            .h(px(self.h))
    }
}

struct Layout {
    outward_up: bool,
    bar: Area,
    history: Option<Area>,
}
impl Layout {
    fn size(viewport: f32) -> [f32; 2] {
        let available = (viewport - 16.).max(0.);
        if available >= WIDTH {
            [WIDTH, 44.]
        } else {
            [available.min(316.), 80.]
        }
    }
    fn button(&self, item: Item) -> Area {
        let bar = self.bar;
        let split = bar.h > 44.;
        let tool = |g: Group| {
            let stride = if split { (bar.w - 10.) / 6. } else { 51. };
            Area {
                x: bar.x + 5. + g.slot() as f32 * stride,
                y: if split && !self.outward_up {
                    bar.bottom() - 39.
                } else {
                    bar.y + 5.
                },
                w: stride - 2.,
                h: 34.,
            }
        };
        match item {
            Tool(g) => tool(g),
            Style(g) => {
                let t = tool(g);
                Area {
                    x: t.x + t.w - 14.,
                    y: t.bottom() - 14.,
                    w: 14.,
                    h: 14.,
                }
            }
            Undo | Redo | Delete => {
                let strip = self.history.unwrap();
                let offset = match item {
                    Undo => 3.,
                    Redo => 33.,
                    _ => 69.,
                };
                Area {
                    x: strip.x + offset,
                    y: strip.y + 3.,
                    w: 28.,
                    h: 28.,
                }
            }
            _ => {
                let (offset, width) = match item {
                    Record => (0., 32.),
                    Copy => (45., 32.),
                    Pin => (79., 32.),
                    Save => (113., 32.),
                    More => (145., 19.),
                    Close => (181., 32.),
                    _ => unreachable!(),
                };
                let scale = ((bar.w - 10.) / 213.).min(1.);
                Area {
                    x: bar.x
                        + if split {
                            (bar.w - 213. * scale) / 2.
                        } else {
                            323.
                        }
                        + offset * scale,
                    y: if split && !self.outward_up {
                        bar.y + 5.
                    } else {
                        bar.bottom() - 39.
                    },
                    w: width * scale,
                    h: 34.,
                }
            }
        }
    }
    fn items(&self) -> impl Iterator<Item = Item> {
        Group::BUTTONS
            .into_iter()
            .map(Tool)
            .chain([Record, Copy, Pin, Save, More, Close])
            .chain(self.history.into_iter().flat_map(|h| {
                [Undo, Redo, Delete]
                    .into_iter()
                    .take(if h.w > 64. { 3 } else { 2 })
            }))
    }
}

impl CaptureEditor {
    pub(super) fn uses_compact(&self) -> bool {
        self.has_controls()
            && self.selected_area
            && self.pin.is_none()
            && !self.radial
            && self.selection_complete.is_none()
    }
    pub(super) fn overlay_size(&self, width: f32) -> [f32; 2] {
        if self.uses_compact() {
            return Layout::size(width);
        }
        let [w, h, _] = toolbar_size((width - 16.).max(0.), None, false, self.selected.is_some());
        [w, h]
    }
    fn layout(&self, w: &Window) -> Layout {
        let viewport = self.viewport(w);
        let [vw, vh] = viewport;
        let rect = self.screen_rect(self.doc.selection, w);
        let [x, y, sw, sh] = rect;
        let [bw, bh] = Layout::size(vw);
        let (below, anchor, _) = self.overlay_toolbar_position(rect, viewport);
        let bar = Area {
            x: (x + sw - bw).clamp(8., (vw - bw - 8.).max(8.)),
            y: if below { anchor } else { anchor - bh },
            w: bw,
            h: bh,
        };
        let mut layout = Layout {
            bar,
            history: None,
            outward_up: !below,
        };
        if self.drag.is_some()
            || self.text_target.is_some()
            || self.compact.popup.is_some()
            || self.help_open
        {
            return layout;
        }
        let selected = self
            .selected
            .and_then(|id| self.doc.objects.iter().find(|o| o.id == id));
        let delete = selected.is_some();
        if !delete && !self.doc.can_undo() && !self.doc.can_redo() {
            return layout;
        }
        let width = if delete { 100. } else { 64. };
        let right = (x + sw).min(vw);
        let top = y.max(0.);
        let inside = right - x.max(0.) >= width + 20. && (y + sh).min(vh) - top >= 54.;
        let reserved = if right - x.max(0.) >= 120. {
            100.
        } else {
            width
        };
        let left = (right - reserved - 10.).clamp(8., (vw - width - 8.).max(8.));
        let object = selected.map(|o| {
            let [x, y, w, h] = self.screen_rect(o.bounds(), w);
            Area {
                x: x - 4.,
                y: y - 4.,
                w: w + 8.,
                h: h + 8.,
            }
        });
        let inside_slots = [(left, top + 10.), (x.max(0.) + 10., top + 10.)];
        let candidates = inside_slots
            .into_iter()
            .filter(|_| inside)
            .chain([
                (left, top - 44.),
                (right + 12., top.max(8.)),
                (x - width - 12., top.max(8.)),
                (left, y + sh + 10.),
                (left, bar.y - 72.),
                (left, bar.bottom() + 8.),
            ])
            .map(|(x, y)| Area {
                x,
                y,
                w: width,
                h: 34.,
            })
            .filter(|a| {
                a.x >= 8.
                    && a.y >= 8.
                    && a.x + a.w <= vw - 8.
                    && a.bottom() <= vh - 8.
                    && !a.overlaps(bar)
                    && !(a.x < 158. && a.bottom() > vh - 62.)
                    && !Group::BUTTONS
                        .into_iter()
                        .any(|g| a.overlaps(layout.button(Style(g))))
            });
        layout.history = candidates
            .clone()
            .find(|a| object.is_none_or(|r| !a.overlaps(r)))
            .or_else(|| candidates.into_iter().next());
        layout
    }
    fn active_lift(&self) -> Option<Group> {
        if self.compact.popup.is_some()
            || self.drag.is_some()
            || self.text_target.is_some()
            || self.help_open
        {
            return None;
        }
        match self.compact.hover.map(|v| v.0) {
            Some(Tool(g) | Style(g)) if self.parameters != Some(g) => Some(g),
            Some(_) => None,
            None if self.parameters.is_none() => self.current_tool().map(|_| self.group()),
            None => None,
        }
    }
    pub(super) fn track_compact(&mut self, e: &MouseMoveEvent, w: &Window, cx: &mut Context<Self>) {
        if !self.uses_compact()
            || self.drag.is_some()
            || self.help_open
            || self.text_target.is_some()
            || self.compact.popup.is_some()
            || e.pressed_button.is_some()
        {
            self.compact.clear_hover();
            return;
        }
        let layout = self.layout(w);
        let at = self.pointer;
        let next = Group::BUTTONS
            .into_iter()
            .filter(|g| self.parameters != Some(*g))
            .map(Style)
            .find(|&i| layout.button(i).contains(at))
            .or_else(|| layout.items().find(|&i| layout.button(i).contains(at)));
        if next == self.compact.hover.map(|v| v.0) {
            return;
        }
        self.compact.clear_hover();
        if let Some(item) = next {
            self.compact.hover = Some((item, Instant::now()));
            self.compact.timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(DELAY).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            }));
        }
        cx.notify();
    }
    pub(super) fn compact_anchor(&self, g: Group, w: &Window) -> ([f32; 4], f32, bool) {
        let layout = self.layout(w);
        let bar = layout.bar;
        (
            [bar.x, bar.y, bar.w, bar.h],
            layout.button(Tool(g)).center(),
            layout.outward_up,
        )
    }
    pub(super) fn property_placement(&self, g: Group, w: &Window) -> (f32, f32, f32, bool, f32) {
        let [width, height] = self.viewport(w);
        if !self.uses_compact() {
            let (x, pw) = property_span(self.parameter_anchor[0], width);
            let y = self.parameter_anchor[1];
            let above = y > height / 2.;
            return (
                x,
                pw,
                if above { y - 24. } else { y + 24. },
                above,
                height - 16.,
            );
        }
        let (bar, center, above) = self.compact_anchor(g, w);
        let pw = 296_f32.min((width - 16.).max(0.));
        let x = (center - pw / 2.).clamp(8., (width - pw - 8.).max(8.));
        if above {
            (x, pw, bar[1] - 8., true, (bar[1] - 16.).max(0.))
        } else {
            let bottom = bar[1] + bar[3];
            (x, pw, bottom + 8., false, (height - bottom - 16.).max(0.))
        }
    }
    pub(super) fn compact_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.compact.clear_hover() {
            cx.notify();
        }
        let mask_key = self.selected_area
            && !self.plain_pin()
            && self.selection_complete.is_none()
            && self.has_controls()
            && self.menu.is_none()
            && e.keystroke.key.eq_ignore_ascii_case("r");
        if (!self.uses_compact() && !mask_key && !self.compact.fonts) || self.text_target.is_some()
        {
            return false;
        }
        let k = &e.keystroke;
        let key = k.key.as_str();
        if e.is_held && matches!(key, "escape" | "enter" | "s") {
            return true;
        }

        let plain =
            !k.modifiers.control && !k.modifiers.platform && !k.modifiers.alt && !k.modifiers.shift;
        if key == "escape" && self.compact.fonts {
            self.compact.fonts = false;
            cx.notify();
            return true;
        }
        if !self.uses_compact() && !mask_key {
            return false;
        }
        if plain && let Some(index) = KEYS.iter().position(|t| key.eq_ignore_ascii_case(t)) {
            if e.is_held || self.drag.is_some() || self.scrub.is_some() {
                return true;
            }
            let group = Group::BUTTONS[index];
            self.compact.popup = None;
            self.help_open = false;
            self.double_click_selection = None;
            if self.parameters == Some(group) {
                self.dismiss_layer(w, cx);
            } else if self.current_tool().is_some() && self.group() == group {
                self.parameters(group, false, cx);
            } else {
                self.choose(group, w, cx);
            }
            return true;
        }
        if let Some(popup) = self.compact.popup {
            if key == "escape" {
                self.dismiss_layer(w, cx);
                return true;
            }
            if plain && matches!(key, "up" | "down" | "enter") {
                if e.is_held {
                    return true;
                }
                if let Popup::Save { save_as } = popup {
                    if key == "enter" {
                        self.action(
                            if save_as {
                                Action::SaveAs
                            } else {
                                Action::Save
                            },
                            w,
                            cx,
                        );
                    } else {
                        self.compact.popup = Some(Popup::Save { save_as: !save_as });
                        cx.notify();
                    }
                }
                return true;
            }
            self.compact.popup = None;
            cx.notify();
        }
        false
    }
}

impl Item {
    fn description(self, lang: Language, can_escape: bool) -> (&'static str, &'static str) {
        let mac = cfg!(target_os = "macos");
        match self {
            Tool(g) => (g.label(lang == Language::Chinese), KEYS[g.slot()]),
            Style(g) => (
                match g {
                    Group::Arrow => lang.text("箭头属性", "Arrow style"),
                    Group::Region => lang.text("形状属性", "Shape style"),
                    Group::Mosaic => lang.text("遮挡方式", "Mask settings"),
                    Group::Pen => lang.text("画笔属性", "Pen style"),
                    Group::Text => lang.text("文字属性", "Text style"),
                    Group::Number => lang.text("序号属性", "Number style"),
                },
                "",
            ),
            Record => (lang.text("配置选区录屏", "Set up region recording"), ""),
            Copy => (lang.text("复制并退出", "Copy and exit"), "Enter"),
            Pin => (lang.text("贴图", "Pin"), lang.text("中键", "Middle click")),
            Save => (
                lang.text("保存", "Save"),
                if mac { "Cmd+S" } else { "Ctrl+S" },
            ),
            More => (
                lang.text("保存选项 · 另存为", "Save options · Save as"),
                if mac { "Cmd+Shift+S" } else { "Ctrl+Shift+S" },
            ),
            Close => (
                lang.text("关闭截图", "Close capture"),
                if can_escape { "Esc" } else { "" },
            ),
            Undo => (
                lang.text("撤销", "Undo"),
                if mac { "Cmd+Z" } else { "Ctrl+Z" },
            ),
            Redo => (
                lang.text("重做", "Redo"),
                if mac { "Cmd+Shift+Z" } else { "Ctrl+Shift+Z" },
            ),
            Delete => (
                lang.text("删除", "Delete"),
                if mac { "Backspace" } else { "Delete" },
            ),
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Tool(Group::Arrow) => "icons/arrow-up-right.svg",
            Tool(Group::Region) => "icons/square.svg",
            Tool(Group::Mosaic) => "icons/layout-grid.svg",
            Tool(Group::Pen) => "icons/pencil.svg",
            Tool(Group::Text) => "icons/type.svg",
            Tool(Group::Number) => unreachable!(),
            Style(_) | More => "icons/chevron-up.svg",
            Record => "icons/video.svg",
            Copy => "icons/copy.svg",
            Pin => "icons/pin.svg",
            Save => "icons/save.svg",
            Close => "icons/x.svg",
            Undo => "icons/undo-2.svg",
            Redo => "icons/redo-2.svg",
            Delete => "icons/trash.svg",
        }
    }
}

impl CaptureEditor {
    fn description(&self, item: Item) -> (&'static str, &'static str) {
        let (name, key) = item.description(
            self.language,
            self.tool.is_none() && self.selected.is_none(),
        );
        let current = self.tool.is_some() || self.selected.is_some();
        if matches!(item,Style(group) if current && group==self.group()) {
            return (name, "P");
        }
        (name, if self.enabled(item) { key } else { "" })
    }
    fn enabled(&self, item: Item) -> bool {
        match item {
            Undo => self.doc.can_undo(),
            Redo => self.doc.can_redo(),
            Record => self.can_record() && !self.busy,
            Save | More => !self.busy,
            _ => true,
        }
    }
    fn click_item(&mut self, item: Item, w: &mut Window, cx: &mut Context<Self>) {
        if !self.enabled(item) || self.drag.is_some() || self.scrub.is_some() {
            return;
        }
        self.double_click_selection = None;
        self.help_open = false;
        self.compact.clear_hover();
        if self.text_target.is_some() {
            self.commit_text(w, cx);
        }
        self.measure_end(true, w, cx);
        let popup = self.compact.popup.take();
        if !matches!(item, Tool(_) | Style(_)) {
            self.parameters = None;
            self.compact.fonts = false;
        }
        w.focus(&self.focus, cx);
        match item {
            Tool(g) => self.toggle_tool(g, w, cx),
            Style(g) => self.parameters(g, false, cx),
            More => {
                if !matches!(popup, Some(Popup::Save { .. })) {
                    self.compact.popup = Some(Popup::Save { save_as: false });
                }
            }
            Record if !self.doc.objects.is_empty() && self.recording_setup_handler.is_none() => {
                if popup != Some(Popup::Record) {
                    self.compact.popup = Some(Popup::Record);
                }
            }
            Record => self.action(Action::Record, w, cx),
            Copy => self.action(Action::Copy, w, cx),
            Pin => self.action(Action::Pin, w, cx),
            Save => self.action(Action::Save, w, cx),
            Close => self.action(Action::Close, w, cx),
            Undo => self.action(Action::Undo, w, cx),
            Redo => self.action(Action::Redo, w, cx),
            Delete => self.action(Action::Delete, w, cx),
        }
        cx.notify();
    }
    fn icon_button(&self, item: Item, b: Area, up: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::new(self.night);
        let active = match item {
            Tool(g) => (self.tool.is_some() || self.selected.is_some()) && self.group() == g,
            More => matches!(self.compact.popup, Some(Popup::Save { .. })),
            Record => self.compact.popup == Some(Popup::Record),
            _ => false,
        };
        let enabled = self.enabled(item);
        let ink = if active { p.blue } else { p.primary_text() };
        let (label, shortcut) = self.description(item);
        let lift = matches!(item, Style(_));
        let id = match item {
            Tool(g) => ("capture-tool", g.index()),
            Style(g) => ("capture-tool-properties", g.index()),
            _ => (item.icon(), 0),
        };
        let button = div()
            .id(id)
            .role(Role::Button)
            .aria_label(if shortcut.is_empty() {
                label.to_owned()
            } else {
                format!("{label} {shortcut}")
            })
            .flex()
            .justify_center()
            .items_center()
            .gap(px(4.))
            .rounded(px(7.))
            .text_color(ink)
            .opacity(if enabled { 1. } else { 0.32 })
            .bg(if active {
                p.blue.opacity(0.10)
            } else {
                transparent_black()
            })
            .when(enabled && !lift, |el| {
                el.cursor_pointer().hover(move |s| {
                    s.bg(if active {
                        p.blue.opacity(0.15)
                    } else {
                        p.neutral.opacity(0.13)
                    })
                })
            })
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |v, _, w, cx| {
                    if let Tool(g) | Style(g) = item {
                        v.click_item(Style(g), w, cx);
                    } else if v.compact.popup.is_some() {
                        v.dismiss_layer(w, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |v, _, w, cx| {
                v.click_item(item, w, cx);
                cx.stop_propagation();
            }));
        let icon_size = match item {
            More => 13.,
            Style(_) => 9.,
            Undo | Redo | Delete => 16.,
            Close => 18.,
            _ => 18.,
        };
        let icon = if item == Tool(Group::Number) {
            div()
                .size(px(16.))
                .rounded_full()
                .border_2()
                .border_color(ink)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.))
                .line_height(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("1")
                .into_any_element()
        } else if lift {
            svg()
                .data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 6 6"><path d="M6 0v6H0z" fill="black"/></svg>"#)
                .size(px(6.))
                .text_color(ink)
                .opacity(0.68)
                .into_any_element()
        } else {
            svg()
                .path(if matches!(item, More) && !up {
                    "icons/chevron-down.svg"
                } else {
                    item.icon()
                })
                .size(px(icon_size))
                .text_color(ink)
                .into_any_element()
        };
        let button = if lift {
            button.cursor_pointer().child(icon)
        } else {
            button
                .child(icon)
                .when(matches!(item, Tool(_)), |el| {
                    el.child(
                        div()
                            .w(px(10.))
                            .text_center()
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if active { p.blue } else { p.neutral })
                            .child(shortcut),
                    )
                })
                .when(
                    matches!(item, Tool(g) if self.parameters == Some(g)),
                    |el| {
                        el.child(
                            div()
                                .absolute()
                                .bottom(px(1.))
                                .left(px((b.w - 14.) / 2.))
                                .w(px(14.))
                                .h(px(2.))
                                .rounded_full()
                                .bg(p.blue),
                        )
                    },
                )
        };
        b.place(button).into_any_element()
    }
    fn strip(&self, area: Area, id: &'static str) -> Stateful<Div> {
        let m = NeutralMaterial::new(self.night);
        area.place(
            div()
                .id(id)
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .rounded(px(if id == "capture-toolbar" { 12. } else { 9. }))
                .bg(m.settings_film())
                .border_1()
                .border_color(m.control_edge())
                .shadow(m.menu_shadow())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation()),
        )
    }
    fn compact_popup(
        &self,
        popup: Popup,
        layout: &Layout,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lang = self.language;
        let [vw, vh] = self.viewport(w);
        let m = NeutralMaterial::new(self.night);
        let p = Palette::new(self.night);
        let record = popup == Popup::Record;
        let anchor = layout.button(if record { Record } else { More });
        let width = if record { 268_f32 } else { 208_f32 }.min((vw - 16.).max(0.));
        let x = if record {
            anchor.center() - width / 2.
        } else {
            layout.bar.x + layout.bar.w - width
        }
        .clamp(8., (vw - width - 8.).max(8.));
        let above = layout.outward_up;
        let y = if above {
            layout.bar.y - 6.
        } else {
            layout.bar.bottom() + 6.
        };
        let mut panel = div()
            .id("capture-actions")
            .occlude()
            .w(px(width))
            .max_h(px((if above { y - 8. } else { vh - y - 8. }).max(0.)))
            .overflow_y_scroll()
            .rounded(px(10.))
            .p(px(4.))
            .bg(m.menu_fill())
            .shadow(m.menu_shadow())
            .border_1()
            .border_color(m.control_edge())
            .text_size(px(13.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, _, w, cx| {
                    v.dismiss_layer(w, cx);
                    cx.stop_propagation();
                }),
            );
        if record {
            panel = panel
                .child(div().p(px(8.)).line_height(px(19.)).child(lang.text(
                    "录屏不包含截图标注。原截图会保留。",
                    "Recording excludes annotations. Your screenshot stays open.",
                )))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_end()
                        .child(self.button(
                            "capture-record-cancel",
                            lang.text("取消", "Cancel"),
                            Action::Back,
                            cx,
                        ))
                        .child(
                            self.button(
                                "capture-configure",
                                lang.text("配置录屏", "Set up recording"),
                                Action::Record,
                                cx,
                            )
                            .bg(m.well()),
                        ),
                );
        } else {
            for (index, (label, action, icon)) in [
                (lang.text("保存", "Save"), Action::Save, "icons/save.svg"),
                (
                    lang.text("另存为…", "Save as…"),
                    Action::SaveAs,
                    "icons/files.svg",
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let selected = matches!(popup, Popup::Save{save_as} if usize::from(save_as)==index);
                let shortcut = if index == 0 { Save } else { More }
                    .description(lang, false)
                    .1;
                panel = panel.child(
                    div()
                        .id(("capture-save-choice", index))
                        .role(Role::Button)
                        .aria_label(format!("{label} {shortcut}"))
                        .w_full()
                        .h(px(33.))
                        .px(px(11.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(7.))
                        .text_size(px(13.))
                        .text_color(p.primary_text())
                        .cursor_pointer()
                        .hover(move |el| el.bg(m.well()))
                        .when(selected, |el| el.bg(m.well()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |v, _, w, cx| v.action(action, w, cx)))
                        .child(svg().path(icon).size(px(16.)).text_color(p.neutral))
                        .child(div().flex_1().min_w(px(0.)).child(label))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.neutral)
                                .child(shortcut),
                        ),
                );
            }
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
    pub(super) fn compact_toolbar(&self, w: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let layout = self.layout(w);
        let bar = layout.bar;
        let m = NeutralMaterial::new(self.night);
        let mut elements = Vec::with_capacity(20);
        elements.push(self.strip(bar, "capture-toolbar").into_any_element());
        if let Some(history) = layout.history {
            elements.push(self.strip(history, "capture-history").into_any_element());
        }
        for item in [Record, Copy, Close, Delete] {
            if item == Record && bar.h > 44.
                || item == Delete && layout.history.is_none_or(|r| r.w < 100.)
            {
                continue;
            }
            let area = layout.button(item);
            elements.push(
                div()
                    .absolute()
                    .left(px(area.x - 6.))
                    .top(px(area.y + (area.h - 17.) / 2.))
                    .h(px(17.))
                    .w(px(1.))
                    .bg(m.control_edge())
                    .into_any_element(),
            );
        }
        for item in layout.items() {
            elements.push(self.icon_button(item, layout.button(item), layout.outward_up, cx));
        }
        if let Some(group) = self.active_lift() {
            elements.push(self.icon_button(
                Style(group),
                layout.button(Style(group)),
                layout.outward_up,
                cx,
            ));
        }
        if let Some(popup) = self.compact.popup {
            elements.push(self.compact_popup(popup, &layout, w, cx));
        } else if self.wheel.changed && self.parameters.is_none() {
            let g = self.group();
            elements.push(
                anchored()
                    .anchor(if layout.outward_up {
                        Anchor::BottomCenter
                    } else {
                        Anchor::TopCenter
                    })
                    .position(point(
                        px(layout.button(Tool(g)).center()),
                        px(if layout.outward_up {
                            bar.y - 30.
                        } else {
                            bar.bottom() + 30.
                        }),
                    ))
                    .snap_to_window_with_margin(Edges::all(px(8.)))
                    .child(
                        div()
                            .rounded(px(7.))
                            .px(px(10.))
                            .py(px(5.))
                            .text_size(px(12.))
                            .bg(m.menu_fill())
                            .shadow(m.menu_shadow())
                            .child(self.wheel_label(g)),
                    )
                    .into_any_element(),
            );
        } else if let Some(item) = self
            .compact
            .tip()
            .filter(|it| layout.items().any(|i| i == *it) || matches!(it, Style(_)))
        {
            let (label, key) = self.description(item);
            let b = layout.button(item);
            let (y, below) = match item {
                Tool(_) | Style(_) => (bar.y - 7., bar.bottom() + 7.),
                Undo | Redo | Delete => (b.y - 9., b.bottom() + 9.),
                _ => (bar.y - 7., bar.bottom() + 7.),
            };
            let above = y >= 36.
                && (matches!(item, Undo | Redo | Delete)
                    || layout.outward_up
                    || below + 36. > self.viewport(w)[1]);
            let fill = NeutralMaterial::new(!self.night).menu_fill();
            let ink = Palette::new(!self.night).primary_text();
            let tip = div()
                .h(px(28.))
                .px(px(10.))
                .rounded(px(7.))
                .flex()
                .gap(px(9.))
                .items_center()
                .bg(fill)
                .shadow(m.menu_shadow())
                .text_color(ink)
                .text_size(px(12.))
                .child(label)
                .when(!key.is_empty(), |el| {
                    el.child(div().opacity(0.82).child(key))
                });
            elements.push(
                anchored()
                    .anchor(if above {
                        Anchor::BottomCenter
                    } else {
                        Anchor::TopCenter
                    })
                    .position(point(px(b.center()), px(if above { y } else { below })))
                    .snap_to_window_with_margin(Edges::all(px(8.)))
                    .child(tip)
                    .into_any_element(),
            );
        }
        elements
    }
}

#[cfg(test)]
mod tests {
    use super::{Area, Group, Item, Layout, WIDTH};

    #[test]
    fn controls_fit_two_rows_or_one_without_overlapping_or_moving_for_history() {
        for (vw, expected) in [
            (320., [304., 80.]),
            (557., [316., 80.]),
            (558., [WIDTH, 44.]),
            (1920., [WIDTH, 44.]),
        ] {
            let [w, h] = Layout::size(vw);
            assert_eq!([w, h], expected);
            let mut layout = Layout {
                outward_up: true,
                bar: Area {
                    x: 8.,
                    y: 80.,
                    w,
                    h,
                },
                history: None,
            };
            let controls = layout
                .items()
                .map(|i| (i, layout.button(i)))
                .collect::<Vec<_>>();
            for (i, b) in &controls {
                assert!(
                    b.w >= 19.
                        && b.h >= 28.
                        && b.x >= 8.
                        && b.x + b.w <= 8. + w
                        && b.y >= 80.
                        && b.bottom() <= 80. + h
                );
                assert!(
                    controls
                        .iter()
                        .all(|(other, r)| i == other || !b.overlaps(*r))
                );
            }
            layout.history = Some(Area {
                x: 20.,
                y: 8.,
                w: 100.,
                h: 34.,
            });
            for (i, b) in controls {
                let after = layout.button(i);
                assert_eq!([b.x, b.y, b.w, b.h], [after.x, after.y, after.w, after.h]);
            }
            for g in Group::BUTTONS {
                let t = layout.button(Item::Tool(g));
                let style = layout.button(Item::Style(g));
                assert!(style.x >= t.x && style.bottom() <= t.bottom());
                assert!(style.x + style.w <= t.x + t.w && style.y >= t.y);
            }
        }
    }

    #[test]
    fn full_bar_has_stable_group_centers_and_separate_save_hit_areas() {
        let layout = Layout {
            outward_up: false,
            bar: Area {
                x: 100.,
                y: 200.,
                w: WIDTH,
                h: 44.,
            },
            history: None,
        };
        for (index, group) in Group::BUTTONS.into_iter().enumerate() {
            let tool = layout.button(Item::Tool(group));
            assert_eq!(tool.center(), 129.5 + index as f32 * 51.);
            let marker = layout.button(Item::Style(group));
            assert!(tool.contains([marker.center(), marker.y + marker.h / 2.]));
        }
        let save = layout.button(Item::Save);
        let more = layout.button(Item::More);
        let copy = layout.button(Item::Copy);
        let close = layout.button(Item::Close);
        assert_eq!([copy.x, save.x, more.x, close.x], [468., 536., 568., 604.]);
        assert!(!save.overlaps(more));
    }

    #[test]
    fn narrow_rows_keep_tools_near_the_outward_property_panel() {
        for outward_up in [false, true] {
            let layout = Layout {
                outward_up,
                bar: Area {
                    x: 8.,
                    y: 100.,
                    w: 304.,
                    h: 80.,
                },
                history: None,
            };
            let tool = layout.button(Item::Tool(Group::Arrow));
            let output = layout.button(Item::Copy);
            assert_eq!(tool.y < output.y, outward_up);
            assert!(!tool.overlaps(output));
        }
    }
}
