use super::{
    properties::{COLORS, FONTS, Ink},
    *,
};
use crate::ui_tooltip::TooltipExt as _;
#[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
use gpui_base::ElementExt as _;

const HEADER: f32 = 40.;
const PAD: f32 = 14.;
const TRANSIT: Duration = Duration::from_millis(160);

#[derive(Default)]
pub(super) struct Sheet {
    pub(super) group: Option<Group>,
    pub(super) rect: [f32; 4],
    movement: Option<Travel>,
    free: Option<[f32; 2]>,
    pub(super) drag: Option<[f32; 2]>,
    pub(super) scroll: ScrollHandle,
    font_scroll: ScrollHandle,
    pub(super) tooltips: Option<crate::ui_tooltip::Host>,
    pub(super) color: Option<Entity<InputState>>,
    pub(super) color_error: bool,
    color_change: Option<Subscription>,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) submenu_bounds: std::cell::Cell<Option<Bounds<Pixels>>>,
    font_index: Option<usize>,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) clock: Option<Instant>,
}
struct Travel {
    start: Instant,
    from: [f32; 4],
    to: [f32; 4],
}
impl Travel {
    fn at(&self, now: Instant) -> [f32; 4] {
        let t = (now.saturating_duration_since(self.start).as_secs_f32() / TRANSIT.as_secs_f32())
            .min(1.);
        let progress = 1. - (1. - t).powi(3);
        std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * progress)
    }
}
impl Sheet {
    pub(super) fn reset_input(&mut self) {
        self.drag = None;
        self.color = None;
        self.color_error = false;
        self.color_change = None;
        self.font_index = None;
        self.font_scroll = ScrollHandle::new();
    }
    fn place(
        &mut self,
        g: Group,
        mut target: [f32; 4],
        viewport: [f32; 2],
        above: bool,
        reduced: bool,
        now: Instant,
    ) -> bool {
        let change = self.group != Some(g);
        if change {
            self.free = None;
            self.scroll = ScrollHandle::new();
            self.reset_input();
        }
        if let Some([x, y]) = self.free {
            target[0] = x.clamp(8., (viewport[0] - target[2] - 8.).max(8.));
            target[1] = y.clamp(8., (viewport[1] - target[3] - 8.).max(8.));
        }
        if reduced || self.group.is_none() || self.free.is_some() {
            self.movement = None;
        } else if change || self.movement.as_ref().is_some_and(|m| m.to != target) {
            // Keep the edge facing the toolbar fixed while fitting the new rows immediately.
            let [x, y, _, h] = self.rect;
            let y = if above { y + h - target[3] } else { y };
            let from = [
                x.clamp(8., (viewport[0] - target[2] - 8.).max(8.)),
                y.clamp(8., (viewport[1] - target[3] - 8.).max(8.)),
                target[2],
                target[3],
            ];
            self.movement = (target != from).then_some(Travel {
                start: now,
                from,
                to: target,
            });
        }
        self.group = Some(g);
        if let Some(travel) = &self.movement
            && now.saturating_duration_since(travel.start) < TRANSIT
        {
            self.rect = travel.at(now);
            true
        } else {
            self.rect = target;
            self.movement = None;
            false
        }
    }
}

impl CaptureEditor {
    pub(super) fn sheet_move(
        &mut self,
        e: &MouseMoveEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some([dx, dy]) = self.sheet.drag else {
            return false;
        };
        if e.pressed_button != Some(MouseButton::Left) {
            self.sheet.drag = None;
            return true;
        }
        let [vw, vh] = self.viewport(w);
        let [_, _, pw, ph] = self.sheet.rect;
        let x = (e.position.x.as_f32() - dx).clamp(8., (vw - pw - 8.).max(8.));
        let y = (e.position.y.as_f32() - dy).clamp(8., (vh - ph - 8.).max(8.));
        self.sheet.free = Some([x, y]);
        cx.notify();
        true
    }
    pub(super) fn sheet_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = e.keystroke.key.as_str();
        if self.sheet.drag.is_some() {
            if k == "escape" {
                self.sheet.drag = None;
                self.sheet.free = None;
                cx.notify();
            }
            return true;
        }
        if let Some(input) = self.sheet.color.clone() {
            if !input.update(cx, |i, cx| i.marked_text_range(w, cx).is_some()) {
                if k == "escape" {
                    self.close_sheet_menu(w, cx);
                } else if k == "enter" {
                    self.commit_sheet_color(w, cx);
                }
            }
            return true;
        }
        if self.compact.fonts {
            let i = self.sheet.font_index.unwrap_or_else(|| self.font_index());
            match k {
                "up" | "down" => {
                    let next = if k == "up" {
                        (i + FONTS.len() - 1) % FONTS.len()
                    } else {
                        (i + 1) % FONTS.len()
                    };
                    self.sheet.font_index = Some(next);
                    self.sheet.font_scroll.scroll_to_item(next);
                }
                "enter" => self.select_font(i, w, cx),
                "escape" => self.close_sheet_menu(w, cx),
                _ => {
                    self.close_sheet_menu(w, cx);
                    return false;
                }
            }
            cx.notify();
            return true;
        }
        false
    }
    fn close_sheet_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.compact.fonts = false;
        self.sheet.reset_input();
        w.focus(&self.focus, cx);
        cx.notify();
    }
    fn font_index(&self) -> usize {
        FONTS
            .iter()
            .position(|f| *f == self.style.font_family)
            .unwrap_or(0)
    }
    fn select_font(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.style.font_family = FONTS[i].into();
        self.close_sheet_menu(w, cx);
        self.update_selected_style(w, cx);
    }
    pub(super) fn floating_sheet(
        &mut self,
        g: Group,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tooltips = self
            .sheet
            .tooltips
            .get_or_insert_with(|| crate::ui_tooltip::Host::new(cx))
            .clone();
        let [vw, vh] = self.viewport(w);
        let (x, pw, edge, above, room) = self.property_placement(g, w);
        let wanted = self.sheet_height(g) + HEADER + 12.;
        let ph = wanted
            .min(
                if self.sheet.free.is_some() && self.sheet.group == Some(g) {
                    vh - 16.
                } else {
                    room
                },
            )
            .max(1.);
        let top = if above { edge - ph } else { edge };
        let now = Instant::now();
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        let now = self.sheet.clock.unwrap_or(now);
        let target = [x.round(), top.round(), pw, ph];
        if self
            .sheet
            .place(g, target, [vw, vh], above, self.reduced, now)
        {
            w.request_animation_frame();
        }
        let [x, y, pw, ph] = self.sheet.rect;
        let m = NeutralMaterial::new(self.night);
        let p = Palette::new(self.night);
        let label = g.label(self.language == Language::Chinese);
        let grip = svg()
            .data(br#"<svg width="22" height="16" viewBox="0 0 22 16" xmlns="http://www.w3.org/2000/svg"><path d="M6 6h.1M11 6h.1M16 6h.1M6 10h.1M11 10h.1M16 10h.1" stroke="black" stroke-width="2.4" stroke-linecap="round"/></svg>"#)
            .w(px(22.))
            .h(px(16.))
            .text_color(p.neutral.opacity(0.6));
        let head = div()
            .id("sheet-title")
            .absolute()
            .left(px(6.))
            .top(px(5.))
            .w(px((pw - 43.).max(1.)))
            .h(px(34.))
            .pl(px(8.))
            .flex()
            .items_center()
            .cursor_grab()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(13.))
                    .child(label),
            )
            .child(
                div()
                    .absolute()
                    .left(px(pw * 0.5 - 17.))
                    .top(px(9.))
                    .child(grip),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                    v.measure_end(true, w, cx);
                    v.finish_parameter_drag(w, cx);
                    v.sheet.drag = Some([e.position.x.as_f32() - x, e.position.y.as_f32() - y]);
                    v.sheet.free = Some([x, y]);
                    v.sheet.movement = None;
                    w.focus(&v.focus, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        let close = div()
            .id("sheet-close")
            .absolute()
            .right(px(8.))
            .top(px(8.))
            .size(px(26.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(self.language.text("收起属性", "Close properties"))
            .hover(move |s| s.bg(m.control_hover()))
            .child(
                svg()
                    .path("icons/x.svg")
                    .size(px(14.))
                    .text_color(p.neutral),
            )
            .on_click(cx.listener(|v, _, w, cx| v.dismiss_layer(w, cx)));
        let body_width = (pw - 2. * PAD).max(1.);
        let body = div()
            .id(("sheet-content", g.slot()))
            .absolute()
            .top(px(HEADER))
            .left(px(PAD))
            .w(px(body_width))
            .h(px((ph - HEADER - 9.).max(1.)))
            .overflow_y_scroll()
            .track_scroll(&self.sheet.scroll)
            .child(self.sheet_body(g, body_width, cx));
        let panel = div()
            .id("capture-properties-panel")
            .occlude()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(pw))
            .h(px(ph))
            .rounded(px(14.))
            .bg(m.settings_film())
            .shadow(m.menu_shadow())
            .text_color(p.primary_text())
            .text_size(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, _, w, cx| {
                    v.dismiss_layer(w, cx);
                    cx.stop_propagation();
                }),
            )
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(head)
            .child(close)
            .child(body)
            .child(
                div()
                    .absolute()
                    .top(px(HEADER - 6.))
                    .bottom(px(1.))
                    .right(px(0.))
                    .w(px(8.))
                    .child(controls::scroll_indicator(&self.sheet.scroll, p.neutral)),
            )
            .tooltip_root(&tooltips);
        // Keep drag routing independent of the occluding body and toolbar.
        let view = cx.weak_entity();
        let track = canvas(
            |_, _, _| {},
            move |_, _, w, _| {
                w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                    if phase == DispatchPhase::Capture
                        && let Some(view) = view.upgrade()
                        && (view.read(cx).sheet.drag.is_some() || view.read(cx).measure_dragging())
                    {
                        view.update(cx, |v, cx| v.pointer_move(e, w, cx));
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_full();
        let mut layers = vec![panel.into_any_element(), track.into_any_element()];
        if self.compact.fonts || self.sheet.color.is_some() {
            let mut shield = div()
                .id("sheet-submenu-shield")
                .absolute()
                .inset_0()
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation());
            for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
                shield = shield.on_mouse_down(
                    button,
                    cx.listener(|v, _, w, cx| {
                        v.close_sheet_menu(w, cx);
                        cx.stop_propagation();
                    }),
                );
            }
            layers.push(shield.into_any_element());
            layers.push(self.sheet_submenu(g, w, cx));
        }
        layers
    }
    fn ink_color(&self) -> Option<[u8; 4]> {
        match self.compact.ink {
            Ink::Main => Some(self.style.color),
            Ink::Outline => self.style.outline,
            Ink::Background => self.style.background,
        }
    }
    fn pick_color(&mut self, color: [u8; 4], w: &mut Window, cx: &mut Context<Self>) {
        match self.compact.ink {
            Ink::Main => self.style.color = color,
            Ink::Outline => self.style.outline = Some(color),
            Ink::Background => self.style.background = Some(color),
        }
        self.update_selected_style(w, cx);
    }
    fn commit_sheet_color(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = &self.sheet.color else {
            return;
        };
        let value = input.read(cx).value();
        let hex = value.trim().trim_start_matches('#');
        if hex.len() == 6
            && hex.bytes().all(|b| b.is_ascii_hexdigit())
            && let Ok(n) = u32::from_str_radix(hex, 16)
        {
            let [_, r, g, b] = n.to_be_bytes();
            self.pick_color([r, g, b, 255], w, cx);
            self.close_sheet_menu(w, cx);
        } else {
            self.sheet.color_error = true;
            w.focus(&input.read(cx).focus_handle(cx), cx);
            cx.notify();
        }
    }
    pub(super) fn sheet_colors(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let p = Palette::new(self.night);
        let palette = [
            COLORS[0],
            COLORS[3],
            COLORS[4],
            COLORS[2],
            COLORS[1],
            [136, 91, 223, 255],
            COLORS[6],
            COLORS[5],
        ];
        let active = self.ink_color();
        let size = ((width - 58. - 8.) / 9.).clamp(10., 20.);
        let row = div()
            .w(px(width))
            .h(px(35.))
            .flex_none()
            .flex()
            .items_center()
            .text_size(px(12.))
            .text_color(p.neutral)
            .child(
                div()
                    .w(px(58.))
                    .flex_none()
                    .child(self.language.text("颜色", "Color")),
            );
        let mut colors = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_between();
        for (i, color) in palette.into_iter().map(Some).chain([None]).enumerate() {
            let custom = color.is_none();
            let [r, g, b, _] = color.or(active).unwrap_or(COLORS[0]);
            let hex = format!("#{r:02X}{g:02X}{b:02X}");
            let selected = active.is_some_and(|a| color.map_or(!palette.contains(&a), |c| c == a));
            let ink = if u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 160000 {
                rgb(0x20252e)
            } else {
                rgb(0xffffff)
            };
            let mut chip = div()
                .id(("sheet-color", i))
                .role(Role::Button)
                .aria_label(if custom {
                    self.language.text("自定义颜色", "Custom color").to_owned()
                } else {
                    hex.clone()
                })
                .size(px(size))
                .flex_none()
                .rounded_full()
                .border_1()
                .border_color(p.neutral.opacity(0.22))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .hover(move |a| a.border_color(p.primary_text()));
            if custom && !selected {
                chip = chip.child(img(spectrum()).size(px(size)).flex_none());
            } else {
                chip = chip
                    .bg(rgb(u32::from_be_bytes([0, r, g, b])))
                    .when(selected, |b| {
                        b.child(
                            svg()
                                .path("icons/check.svg")
                                .size(px((size - 5.).max(6.)))
                                .text_color(ink),
                        )
                    });
            }
            colors = colors.child(chip.on_click(cx.listener(move |v, _, w, cx| {
                if let Some(c) = color {
                    v.pick_color(c, w, cx);
                } else {
                    let input = cx.new(|cx| InputState::new(w, cx));
                    input.update(cx, |i, cx| {
                        i.set_value(hex.clone(), w, cx);
                        i.select_all(w, cx);
                    });
                    w.focus(&input.read(cx).focus_handle(cx), cx);
                    v.sheet.color_error = false;
                    v.sheet.color_change = Some(cx.subscribe(&input, |v, _, event, cx| {
                        if matches!(event, gpui_component::input::InputEvent::Change) {
                            v.sheet.color_error = false;
                            cx.notify();
                        }
                    }));
                    v.sheet.color = Some(input);
                    cx.notify();
                }
            })));
        }
        row.child(colors)
    }
    fn sheet_submenu(&self, g: Group, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let [vw, vh] = self.viewport(w);
        let [x, y, pw, ph] = self.sheet.rect;
        let m = NeutralMaterial::new(self.night);
        let p = Palette::new(self.night);
        let fonts = self.compact.fonts;
        let width = (if fonts { (pw - 86.).max(180.) } else { 240. }).min((vw - 16.).max(1.));
        let height = (if fonts { 100_f32 } else { 40. }).min((vh - 16.).max(1.));
        let anchor = if fonts {
            if g == Group::Text { 0. } else { 70. }
        } else {
            self.sheet_height(g) - 35.
        };
        let top = (y + HEADER + anchor + self.sheet.scroll.offset().y.as_f32()).clamp(y, y + ph);
        let left = (x + pw - PAD - width).clamp(8., (vw - width - 8.).max(8.));
        let menu_y = (if top + 36. + height <= vh - 8. {
            top + 36.
        } else {
            top - height - 2.
        })
        .clamp(8., (vh - height - 8.).max(8.));
        let mut popup = div()
            .id("sheet-submenu")
            .occlude()
            .absolute()
            .left(px(left))
            .top(px(menu_y))
            .w(px(width))
            .h(px(height))
            .overflow_y_scroll()
            .track_scroll(&self.sheet.font_scroll)
            .rounded(px(10.))
            .p(px(4.))
            .border_1()
            .border_color(m.control_edge())
            .shadow(m.menu_shadow())
            .bg(m.menu_fill())
            .text_size(px(12.))
            .text_color(p.primary_text())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation());
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        {
            let view = cx.entity();
            popup = popup.on_prepaint(move |bounds, _, cx| {
                view.read(cx)
                    .sheet
                    .submenu_bounds
                    .set(Some(bounds.dilate(px(1.))));
            });
        }
        if let Some(input) = &self.sheet.color {
            let explanation = self.language.text(
                "请输入 6 位十六进制颜色，例如 #236BAD",
                "Enter a 6-digit hex color, for example #236BAD",
            );
            popup = popup.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(30.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(26.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(m.control_edge())
                            .bg(m.selected_segment())
                            .child(
                                Input::new(input)
                                    .appearance(false)
                                    .h(px(24.))
                                    .aria_label(explanation),
                            ),
                    )
                    .child(
                        div()
                            .id("custom-format")
                            .aria_label(explanation)
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(p.neutral)
                            .child("#RRGGBB"),
                    )
                    .child(
                        gpui_base::Button::new("custom-confirm")
                            .accessibility_label(if self.sheet.color_error {
                                explanation
                            } else {
                                self.language.text("应用颜色", "Apply color")
                            })
                            .cursor_pointer()
                            .flex_none()
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .hover(move |s| s.bg(m.well()))
                            .child(
                                svg()
                                    .path(if self.sheet.color_error {
                                        "icons/circle-alert.svg"
                                    } else {
                                        "icons/check.svg"
                                    })
                                    .size(px(16.))
                                    .text_color(if self.sheet.color_error {
                                        p.red
                                    } else {
                                        p.blue
                                    }),
                            )
                            .on_click(cx.listener(|v, _, w, cx| v.commit_sheet_color(w, cx))),
                    ),
            );
        } else {
            for (i, name) in FONTS.into_iter().enumerate() {
                let selected = self.font_index() == i;
                popup = popup.child(
                    div()
                        .id(("sheet-font-choice", i))
                        .h(px(30.))
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(8.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(self.sheet.font_index == Some(i), |el| el.bg(m.well()))
                        .hover(move |s| s.bg(m.control_hover()))
                        .child(div().font_family(name).truncate().child(name))
                        .when(selected, |el| {
                            el.child(
                                svg()
                                    .path("icons/check.svg")
                                    .size(px(14.))
                                    .text_color(p.blue),
                            )
                        })
                        .on_click(cx.listener(move |v, _, w, cx| v.select_font(i, w, cx))),
                );
            }
        }
        popup.into_any_element()
    }
}

// One reusable, supersampled colour ring. Avoid dozens of elements per frame.
fn spectrum() -> Arc<RenderImage> {
    static RING: std::sync::OnceLock<Arc<RenderImage>> = std::sync::OnceLock::new();
    RING.get_or_init(|| {
        let mut rgba = Vec::with_capacity(80 * 80 * 4);
        for y in 0..80 {
            for x in 0..80 {
                let (dx, dy) = (x as f32 - 39.5, y as f32 - 39.5);
                let hue = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
                let color: Rgba = hsla(hue, 0.83, 0.66, 1.).into();
                let alpha = (8. - (dx.hypot(dy) - 32.).abs()).clamp(0., 1.);
                rgba.extend([color.r, color.g, color.b, alpha].map(|v| (255. * v).round() as u8));
            }
        }
        render_image(ImageData {
            width: 80,
            height: 80,
            rgba,
        })
    })
    .clone()
}
