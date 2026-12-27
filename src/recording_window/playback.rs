use super::*;
use crate::ui_tooltip::TooltipExt as _;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Speed,
    Tracks,
    Format,
    Save,
    Retake,
    Close,
}
#[derive(Clone, Copy)]
pub(super) enum Edge {
    Move,
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
    Nw,
}
#[derive(Clone, Copy)]
struct CropDrag {
    edge: Edge,
    start: Point<Pixels>,
    rect: CaptureRect,
}

#[derive(Default)]
pub(super) struct PlaybackState {
    menu: Option<Menu>,
    pub(super) draft: Option<CaptureRect>,
    drag: Option<CropDrag>,
    viewport: Rc<Cell<Option<Bounds<Pixels>>>>,
    tooltips: std::cell::RefCell<Option<crate::ui_tooltip::Host>>,
}

fn full_crop(width: u32, height: u32) -> CaptureRect {
    CaptureRect {
        x: 0,
        y: 0,
        width,
        height,
    }
}

fn reshape(
    rect: CaptureRect,
    edge: Edge,
    dx: i32,
    dy: i32,
    width: u32,
    height: u32,
) -> CaptureRect {
    let (w, h) = (width as i64, height as i64);
    let (mut l, mut t) = (rect.x as i64, rect.y as i64);
    let (mut r, mut b) = (l + rect.width as i64, t + rect.height as i64);
    let (dx, dy) = (dx as i64, dy as i64);
    let (mw, mh) = (2_i64.min(w), 2_i64.min(h));
    if matches!(edge, Edge::Move) {
        l = (l + dx).clamp(0, w - rect.width as i64);
        t = (t + dy).clamp(0, h - rect.height as i64);
        r = l + rect.width as i64;
        b = t + rect.height as i64;
    } else {
        if matches!(edge, Edge::W | Edge::Nw | Edge::Sw) {
            l = (l + dx).clamp(0, r - mw);
        }
        if matches!(edge, Edge::E | Edge::Ne | Edge::Se) {
            r = (r + dx).clamp(l + mw, w);
        }
        if matches!(edge, Edge::N | Edge::Nw | Edge::Ne) {
            t = (t + dy).clamp(0, b - mh);
        }
        if matches!(edge, Edge::S | Edge::Sw | Edge::Se) {
            b = (b + dy).clamp(t + mh, h);
        }
    }
    CaptureRect {
        x: l as i32,
        y: t as i32,
        width: (r - l) as u32,
        height: (b - t) as u32,
    }
}

fn image_rect(bounds: Bounds<Pixels>, width: u32, height: u32) -> (f32, f32, f32, f32) {
    let (vw, vh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let scale = (vw / width.max(1) as f32).min(vh / height.max(1) as f32);
    let (w, h) = (width as f32 * scale, height as f32 * scale);
    ((vw - w) / 2., (vh - h) / 2., w, h)
}

fn short_time(time: Duration) -> String {
    let seconds = time.as_secs();
    if seconds >= 3600 {
        format!(
            "{:02}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

fn step_time(at: Duration, forward: bool, step: Duration, duration: Duration) -> Duration {
    if forward {
        at.saturating_add(step).min(duration)
    } else {
        at.saturating_sub(step)
    }
}

impl RecordingWindow {
    fn playback_icon(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        enabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = Palette::new(self.night);
        let m = tokens::NeutralMaterial::new(self.night);
        let tip = self.playback.tooltips.borrow().as_ref().cloned();
        gpui_base::Button::new(id)
            .accessibility_label(label)
            .disabled(!enabled)
            .size(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .opacity(if enabled { 1. } else { 0.45 })
            .child(svg().path(icon).size(px(16.)).text_color(p.primary_text()))
            .when_some(tip, |s, tip| {
                s.tooltip_above(&tip, move |_, cx| {
                    cx.new(|_| crate::settings_window::HelpTooltip {
                        text: label.into(),
                        night: p.night,
                    })
                    .into()
                })
            })
            .when(enabled, |s| {
                s.cursor_pointer()
                    .hover(move |s| s.bg(m.control_hover()))
                    .on_click(cx.listener(move |v, _, w, cx| action(v, w, cx)))
            })
            .into_any_element()
    }

    fn playback_primary(
        &self,
        id: &'static str,
        label: &'static str,
        enabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let blue = Palette::new(self.night).blue;
        gpui_base::Button::new(id)
            .accessibility_label(label)
            .disabled(!enabled)
            .h(px(32.))
            .px(px(12.))
            .rounded(px(6.))
            .bg(blue)
            .text_color(if self.night {
                rgb(0x102338).into()
            } else {
                gpui::white()
            })
            .opacity(if enabled { 1. } else { 0.45 })
            .child(label)
            .when(enabled, |s| {
                s.cursor_pointer()
                    .on_click(cx.listener(move |v, _, _, cx| action(v, cx)))
            })
            .into_any_element()
    }

    fn playback_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        if matches!(menu, Menu::Close | Menu::Retake) {
            self.pause_playback(cx);
        }
        self.playback.menu = if self.playback.menu == Some(menu) {
            None
        } else {
            Some(menu)
        };
        cx.notify();
    }

    pub(super) fn dismiss_playback_menu(&mut self, cx: &mut Context<Self>) -> bool {
        if self.playback.menu.take().is_none() {
            return false;
        }
        cx.notify();
        true
    }

    fn playback_seek(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let playhead = matches!(self.dragging, Some(DragPoint::Playhead));
        self.seek(x, cx);
        if playhead {
            if let Some(range) = self.range {
                self.position = self.position.clamp(
                    range.start,
                    range
                        .end
                        .saturating_sub(Duration::from_millis(1))
                        .max(range.start),
                );
            }
        }
    }

    pub(super) fn crop_start(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.source.as_ref() else {
            return;
        };
        self.playback.draft = Some(
            self.edits
                .crop
                .unwrap_or(full_crop(source.width, source.height)),
        );
        self.playback.menu = None;
        self.editing_crop = true;
        self.invalidate_preview(cx);
        cx.notify();
    }

    pub(super) fn crop_finish(&mut self, apply: bool, cx: &mut Context<Self>) {
        if apply {
            if let (Some(rect), Some(source)) = (self.playback.draft, self.source.as_ref()) {
                self.edits.crop = if rect == full_crop(source.width, source.height) {
                    None
                } else {
                    Some(rect)
                };
                self.save_selection(cx);
            }
        }
        self.playback.draft = None;
        self.playback.drag = None;
        self.editing_crop = false;
        self.invalidate_preview(cx);
        cx.notify();
    }

    pub(super) fn crop_begin(&mut self, edge: Edge, position: Point<Pixels>) {
        if let Some(rect) = self.playback.draft {
            self.playback.drag = Some(CropDrag {
                edge,
                start: position,
                rect,
            });
        }
    }

    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) fn crop_image_bounds(&self) -> Option<Bounds<Pixels>> {
        let bounds = self.playback.viewport.get()?;
        let source = self.source.as_ref()?;
        let (x, y, w, h) = image_rect(bounds, source.width, source.height);
        Some(Bounds {
            origin: bounds.origin + point(px(x), px(y)),
            size: size(px(w), px(h)),
        })
    }

    pub(super) fn crop_move(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some(drag), Some(bounds), Some(source)) = (
            self.playback.drag,
            self.playback.viewport.get(),
            self.source.as_ref(),
        ) else {
            return;
        };
        let (_, _, w, h) = image_rect(bounds, source.width, source.height);
        if w <= 0. || h <= 0. {
            return;
        }
        let dx = (f32::from(position.x - drag.start.x) * source.width as f32 / w).round() as i32;
        let dy = (f32::from(position.y - drag.start.y) * source.height as f32 / h).round() as i32;
        self.playback.draft = Some(reshape(
            drag.rect,
            drag.edge,
            dx,
            dy,
            source.width,
            source.height,
        ));
        cx.notify();
    }

    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) fn fixture_playback_menu(&mut self, name: &str) {
        self.playback.menu = Some(match name {
            "retake" => Menu::Retake,
            "close" => Menu::Close,
            "speed" => Menu::Speed,
            "tracks" => Menu::Tracks,
            "format" => Menu::Format,
            "save" => Menu::Save,
            _ => unreachable!(),
        });
    }
    pub(super) fn preview_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.prefer_character_input {
            return false;
        }
        match event.keystroke.key.as_str() {
            "escape" if self.playback.menu.is_some() => self.dismiss_playback_menu(cx),
            "escape" if self.editing_crop => {
                self.crop_finish(false, cx);
                true
            }
            "enter" if self.editing_crop => {
                self.crop_finish(true, cx);
                true
            }
            "escape" if !self.exporting() && !self.picker_pending && !self.exiting => {
                self.playback.menu = Some(Menu::Close);
                cx.notify();
                true
            }
            "escape" => true,
            "space"
                if !self.editing_crop
                    && !self.exporting()
                    && !self.picker_pending
                    && !self.exiting =>
            {
                self.toggle_playback(cx);
                true
            }
            "tab" => {
                if event.keystroke.modifiers.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
                true
            }
            _ => false,
        }
    }

    fn nudge_time(&mut self, drag: DragPoint, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.exporting() || self.picker_pending || self.exiting || self.playback.menu.is_some() {
            return;
        }
        let (Some(range), Some(source)) = (self.range, self.source.as_ref()) else {
            return;
        };
        let step = Duration::from_millis(if event.keystroke.modifiers.shift {
            1000
        } else {
            100
        });
        let at = if matches!(drag, DragPoint::Start) {
            range.start
        } else {
            range.end
        };
        let at = match event.keystroke.key.as_str() {
            "left" => step_time(at, false, step, source.duration),
            "right" => step_time(at, true, step, source.duration),
            _ => return,
        };
        self.pause_playback(cx);
        self.dragging = Some(drag);
        self.set_seek_position(at, cx);
        self.dragging = None;
        self.save_selection(cx);
        cx.stop_propagation();
    }
    fn nudge_crop(&mut self, edge: Edge, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let (Some(rect), Some(source)) = (self.playback.draft, &self.source) else {
            return;
        };
        let step = if event.keystroke.modifiers.shift {
            10
        } else {
            1
        };
        let (dx, dy) = match event.keystroke.key.as_str() {
            "left" => (-step, 0),
            "right" => (step, 0),
            "up" => (0, -step),
            "down" => (0, step),
            _ => return,
        };
        self.playback.draft = Some(reshape(rect, edge, dx, dy, source.width, source.height));
        cx.stop_propagation();
        cx.notify();
    }
    fn playback_timeline(&self, cx: &mut Context<Self>) -> AnyElement {
        let (Some(source), Some(range)) = (&self.source, self.range) else {
            return div().into_any_element();
        };
        let p = Palette::new(self.night);
        let total = source.duration.as_secs_f64().max(0.001);
        let start = (range.start.as_secs_f64() / total) as f32;
        let end = (range.end.as_secs_f64() / total) as f32;
        let pos = (self.position.as_secs_f64() / total).clamp(0., 1.) as f32;
        let bounds = self.timeline.clone();
        let mut track = div()
            .id("record-timeline")
            .relative()
            .flex_1()
            .h(px(26.))
            .min_w_0()
            .cursor_pointer()
            .child(
                canvas(|_, _, _| (), move |b, _, _, _| bounds.set(Some(b)))
                    .absolute()
                    .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .top(px(9.))
                    .w_full()
                    .h(px(7.))
                    .rounded(px(3.))
                    .bg(p.neutral.opacity(0.2)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(9.))
                    .left(relative(start))
                    .right(relative(1. - end))
                    .h(px(7.))
                    .rounded(px(3.))
                    .bg(p.blue.opacity(0.4)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(9.))
                    .left(relative(start))
                    .right(relative(1. - pos.clamp(start, end)))
                    .h(px(7.))
                    .bg(p.blue),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(pos))
                    .top(px(3.))
                    .w(px(2.))
                    .h(px(19.))
                    .bg(p.primary_text()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, e: &MouseDownEvent, _, cx| {
                    if !v.exporting() && !v.picker_pending && !v.exiting {
                        v.dragging = Some(DragPoint::Playhead);
                        v.playback_seek(e.position.x, cx);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
                if v.dragging.is_some() && e.pressed_button == Some(MouseButton::Left) {
                    v.playback_seek(e.position.x, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    if v.dragging.take().is_some() {
                        v.save_selection(cx);
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    if v.dragging.take().is_some() {
                        v.save_selection(cx);
                    }
                }),
            );
        for (id, at, drag, label) in [
            (
                "record-in-handle",
                start,
                DragPoint::Start,
                self.language.text("入点", "In point"),
            ),
            (
                "record-out-handle",
                end,
                DragPoint::End,
                self.language.text("出点", "Out point"),
            ),
        ] {
            let focus = self.trim_focus[if matches!(drag, DragPoint::Start) {
                0
            } else {
                1
            }]
            .clone();
            track = track.child(
                div()
                    .id(id)
                    .aria_label(label)
                    .track_focus(&focus)
                    .focus_visible(move |s| s.border_2().border_color(p.primary_text()))
                    .on_key_down(
                        cx.listener(move |v, e: &KeyDownEvent, _, cx| v.nudge_time(drag, e, cx)),
                    )
                    .absolute()
                    .left(relative(at))
                    .top(px(1.))
                    .ml(px(-7.))
                    .w(px(14.))
                    .h(px(23.))
                    .rounded(px(5.))
                    .bg(p.blue)
                    .cursor_col_resize()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().w(px(2.)).h(px(9.)).bg(gpui::white()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, _, w, cx| {
                            w.focus(&focus, cx);
                            if !v.exporting() && !v.picker_pending && !v.exiting {
                                v.dragging = Some(drag);
                                v.pause_playback(cx);
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            );
        }
        div()
            .h(px(36.))
            .w_full()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(9.))
            .border_1()
            .border_color(tokens::NeutralMaterial::new(self.night).control_edge())
            .bg(tokens::NeutralMaterial::new(self.night).menu_fill())
            .text_size(px(11.))
            .text_color(p.neutral)
            .child(short_time(range.start))
            .child(track)
            .child(short_time(range.end))
            .into_any_element()
    }

    fn crop_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let (Some(crop), Some(source), Some(bounds)) = (
            self.playback.draft,
            self.source.as_ref(),
            self.playback.viewport.get(),
        ) else {
            return div().into_any_element();
        };
        let (x, y, w, h) = image_rect(bounds, source.width, source.height);
        let left = x + crop.x as f32 / source.width.max(1) as f32 * w;
        let top = y + crop.y as f32 / source.height.max(1) as f32 * h;
        let cw = crop.width as f32 / source.width.max(1) as f32 * w;
        let ch = crop.height as f32 / source.height.max(1) as f32 * h;
        let accent = Palette::new(self.night).blue;
        let shade = gpui::black().opacity(0.55);
        let mut layer = div()
            .absolute()
            .size_full()
            .child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px((top - y).max(0.)))
                    .bg(shade),
            )
            .child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(top + ch))
                    .w(px(w))
                    .h(px((y + h - top - ch).max(0.)))
                    .bg(shade),
            )
            .child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(top))
                    .w(px((left - x).max(0.)))
                    .h(px(ch))
                    .bg(shade),
            )
            .child(
                div()
                    .absolute()
                    .left(px(left + cw))
                    .top(px(top))
                    .w(px((x + w - left - cw).max(0.)))
                    .h(px(ch))
                    .bg(shade),
            )
            .child(
                div()
                    .id("record-crop-move")
                    .track_focus(&self.crop_focus[Edge::Move as usize])
                    .focus_visible(move |s| s.border_2().border_color(accent))
                    .on_key_down(
                        cx.listener(|v, e: &KeyDownEvent, _, cx| v.nudge_crop(Edge::Move, e, cx)),
                    )
                    .aria_label(self.language.text("移动裁切区域", "Move crop"))
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(cw))
                    .h(px(ch))
                    .border_1()
                    .border_color(gpui::white())
                    .cursor_move()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|v, e: &MouseDownEvent, w, cx| {
                            w.focus(&v.crop_focus[Edge::Move as usize], cx);
                            v.crop_begin(Edge::Move, e.position);
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(relative(1. / 3.))
                            .h_full()
                            .w(px(1.))
                            .bg(gpui::white().opacity(0.35)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(relative(2. / 3.))
                            .h_full()
                            .w(px(1.))
                            .bg(gpui::white().opacity(0.35)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(relative(1. / 3.))
                            .w_full()
                            .h(px(1.))
                            .bg(gpui::white().opacity(0.35)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(relative(2. / 3.))
                            .w_full()
                            .h(px(1.))
                            .bg(gpui::white().opacity(0.35)),
                    ),
            );
        for (id, edge, hx, hy, label) in [
            (
                "nw",
                Edge::Nw,
                0.,
                0.,
                self.language.text("左上角", "Top left"),
            ),
            ("n", Edge::N, 0.5, 0., self.language.text("上边", "Top")),
            (
                "ne",
                Edge::Ne,
                1.,
                0.,
                self.language.text("右上角", "Top right"),
            ),
            ("e", Edge::E, 1., 0.5, self.language.text("右边", "Right")),
            (
                "se",
                Edge::Se,
                1.,
                1.,
                self.language.text("右下角", "Bottom right"),
            ),
            ("s", Edge::S, 0.5, 1., self.language.text("下边", "Bottom")),
            (
                "sw",
                Edge::Sw,
                0.,
                1.,
                self.language.text("左下角", "Bottom left"),
            ),
            ("w", Edge::W, 0., 0.5, self.language.text("左边", "Left")),
        ] {
            layer = layer.child(
                div()
                    .id(SharedString::from(format!("record-crop-{id}")))
                    .aria_label(format!(
                        "{} · {label}",
                        self.language.text("裁切手柄", "Crop handle")
                    ))
                    .track_focus(&self.crop_focus[edge as usize])
                    .focus_visible(move |s| s.rounded(px(3.)).bg(accent))
                    .on_key_down(
                        cx.listener(move |v, e: &KeyDownEvent, _, cx| v.nudge_crop(edge, e, cx)),
                    )
                    .absolute()
                    .left(px((left + cw * hx - 8.)
                        .clamp(0., (f32::from(bounds.size.width) - 16.).max(0.))))
                    .top(px((top + ch * hy - 8.)
                        .clamp(0., (f32::from(bounds.size.height) - 16.).max(0.))))
                    .w(px(16.))
                    .h(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(div().size(px(8.)).rounded(px(2.)).bg(gpui::white()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                            w.focus(&v.crop_focus[edge as usize], cx);
                            v.crop_begin(edge, e.position);
                            cx.stop_propagation();
                        }),
                    ),
            );
        }
        layer.into_any_element()
    }

    fn playback_popup(&self, menu: Menu, cx: &mut Context<Self>) -> AnyElement {
        let l = self.language;
        let p = Palette::new(self.night);
        let m = tokens::NeutralMaterial::new(self.night);
        let (width, height) = self.playback.viewport.get().map_or((620., 256.), |bounds| {
            (
                f32::from(bounds.size.width),
                f32::from(bounds.size.height) + 112.,
            )
        });
        let panel_height = match menu {
            Menu::Speed => 150.,
            Menu::Tracks => 115.,
            Menu::Format if self.gif => 150.,
            Menu::Retake | Menu::Close => 160.,
            _ => 80.,
        };
        let desired_right: f32 = match menu {
            Menu::Speed => 268.,
            Menu::Tracks => 196.,
            Menu::Format => 138.,
            Menu::Retake => 86.,
            _ => 6.,
        };
        let mut panel = div()
            .absolute()
            .right(px(desired_right.min((width - 214.).max(6.))))
            .bottom(px(120_f32.min((height - panel_height - 6.).max(6.))))
            .w(px(208_f32.min((width - 12.).max(1.))))
            .id("record-popup")
            .occlude()
            .shadow(m.menu_shadow())
            .max_h(px((height - 12.).max(1.)))
            .overflow_y_scroll()
            .p(px(5.))
            .rounded(px(10.))
            .border_1()
            .border_color(m.control_edge())
            .bg(m.menu_fill())
            .flex()
            .flex_col()
            .gap(px(3.));
        match menu {
            Menu::Speed => {
                for (id, speed) in [
                    ("speed-half", 0.5),
                    ("speed-one", 1.0),
                    ("speed-one-half", 1.5),
                    ("speed-two", 2.0),
                ] {
                    panel = panel.child(self.button(
                        id,
                        format!(
                            "{}  {speed:.1}×",
                            if self.edits.speed == speed {
                                "✓"
                            } else {
                                " "
                            }
                        ),
                        true,
                        cx,
                        move |v, _, cx| {
                            v.edits.speed = speed;
                            v.playback.menu = None;
                            v.invalidate_preview(cx);
                            v.save_selection(cx);
                            cx.notify();
                        },
                    ));
                }
            }
            Menu::Format => {
                for (id, gif, label) in [
                    ("record-format-mp4", false, "MP4"),
                    ("record-format-gif", true, "GIF"),
                ] {
                    panel = panel.child(self.button(
                        id,
                        format!("{}  {label}", if self.gif == gif { "✓" } else { " " }),
                        true,
                        cx,
                        move |v, _, cx| {
                            v.pause_playback(cx);
                            v.gif = gif;
                            if !gif {
                                v.playback.menu = None;
                            }
                            v.save_selection(cx);
                            cx.notify();
                        },
                    ));
                }
                if self.gif {
                    panel = panel
                        .child(self.button(
                            "record-gif-width",
                            format!("{} {} px", l.text("最大宽度", "Max width"), self.gif_width),
                            true,
                            cx,
                            |v, _, cx| {
                                v.gif_width = match v.gif_width {
                                    640 => 960,
                                    960 => 1280,
                                    _ => 640,
                                };
                                v.save_selection(cx);
                                cx.notify();
                            },
                        ))
                        .child(self.button(
                            "record-gif-fps",
                            format!("{} fps · {}", self.gif_fps, l.text("无声", "Silent")),
                            true,
                            cx,
                            |v, _, cx| {
                                v.gif_fps = match v.gif_fps {
                                    8 => 12,
                                    12 => 20,
                                    _ => 8,
                                };
                                v.save_selection(cx);
                                cx.notify();
                            },
                        ));
                }
            }
            Menu::Tracks => {
                let available = self
                    .source
                    .as_ref()
                    .map(RecordedSource::captured_tracks)
                    .unwrap_or_default();
                for (id, label, present, selected, which) in [
                    (
                        "record-output-audio",
                        l.text("系统声音", "System audio"),
                        available.system_audio && !self.gif,
                        self.tracks.system_audio,
                        0,
                    ),
                    (
                        "record-output-cursor",
                        l.text("鼠标指针", "Pointer"),
                        available.cursor,
                        self.tracks.cursor,
                        1,
                    ),
                    (
                        "record-output-clicks",
                        l.text("点击效果", "Clicks"),
                        available.clicks,
                        self.tracks.clicks,
                        2,
                    ),
                ] {
                    let suffix = if !present {
                        if which == 0 && self.gif {
                            l.text("GIF 无声", "GIF is silent")
                        } else {
                            l.text("未采集", "Not captured")
                        }
                    } else if selected {
                        "✓"
                    } else {
                        ""
                    };
                    panel = panel.child(self.button(
                        id,
                        format!("{label}  {suffix}"),
                        present,
                        cx,
                        move |v, _, cx| {
                            match which {
                                0 => v.tracks.system_audio = !v.tracks.system_audio,
                                1 => v.tracks.cursor = !v.tracks.cursor,
                                _ => v.tracks.clicks = !v.tracks.clicks,
                            }
                            v.invalidate_preview(cx);
                            v.save_selection(cx);
                            cx.notify();
                        },
                    ));
                }
            }
            Menu::Save => {
                panel = panel.child(self.button(
                    "record-save-as",
                    l.text("另存为…", "Save as…"),
                    true,
                    cx,
                    |v, _, cx| {
                        v.playback.menu = None;
                        v.save_as(cx);
                    },
                ));
            }
            Menu::Retake | Menu::Close => {
                panel = panel.child(
                    div()
                        .px(px(8.))
                        .py(px(5.))
                        .text_size(px(13.))
                        .text_color(p.primary_text())
                        .child(if menu == Menu::Retake {
                            l.text("重新录制？", "Record again?")
                        } else {
                            l.text("关闭回放？", "Close preview?")
                        }),
                );
                panel = panel.child(
                    div()
                        .px(px(8.))
                        .pb(px(6.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(p.neutral)
                        .child(if menu == Menu::Retake {
                            l.text(
                                "放弃当前录制，再选择录制区域。",
                                "Discard this recording and select an area again.",
                            )
                        } else {
                            l.text(
                                "未保存的录制可稍后找回。",
                                "You can recover an unsaved recording later.",
                            )
                        }),
                );
                panel = panel.child(self.button(
                    "record-confirm-cancel",
                    l.text("保留当前录制", "Keep this recording"),
                    true,
                    cx,
                    |v, _, cx| {
                        v.playback.menu = None;
                        cx.notify();
                    },
                ));
                panel = panel.child(self.button(
                    "record-confirm-action",
                    if menu == Menu::Retake {
                        l.text("放弃并重录", "Discard and retake")
                    } else {
                        l.text("关闭回放", "Close preview")
                    },
                    true,
                    cx,
                    move |v, w, cx| {
                        v.playback.menu = None;
                        if menu == Menu::Retake {
                            v.retake(cx);
                        } else {
                            v.close_preview(w, cx);
                        }
                    },
                ));
            }
        }
        panel.into_any_element()
    }

    pub(super) fn preview(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.language;
        let p = Palette::new(self.night);
        let m = tokens::NeutralMaterial::new(self.night);
        let tip = {
            let mut host = self.playback.tooltips.borrow_mut();
            host.get_or_insert_with(|| crate::ui_tooltip::Host::new(cx))
                .clone()
        };
        let idle = !self.exporting() && !self.picker_pending && !self.exiting;
        let bounds = self.playback.viewport.clone();
        let weak = cx.weak_entity();
        let picture = div()
            .id("record-preview-image")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .bg(gpui::black())
            .flex()
            .items_center()
            .justify_center()
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, _, cx| {
                        if bounds.get() != Some(b) {
                            bounds.set(Some(b));
                            let weak = weak.clone();
                            cx.defer(move |cx| {
                                let _ = weak.update(cx, |_, cx| cx.notify());
                            });
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .when_some(self.frame.clone(), |s, frame| {
                s.child(img(frame).size_full().object_fit(ObjectFit::Contain))
            })
            .when(self.frame.is_none(), |s| {
                s.child(
                    div()
                        .text_color(gpui::white())
                        .child(l.text("正在读取预览…", "Loading preview…")),
                )
            })
            .when(self.editing_crop, |s| s.child(self.crop_overlay(cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    if !v.editing_crop && !v.exporting() && !v.picker_pending && !v.exiting {
                        if v.playback.menu.take().is_some() {
                            cx.notify();
                        } else {
                            v.toggle_playback(cx);
                        }
                    }
                }),
            )
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
                if v.playback.drag.is_some() && e.pressed_button == Some(MouseButton::Left) {
                    v.crop_move(e.position, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    if v.playback.drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    if v.playback.drag.take().is_some() {
                        cx.notify();
                    }
                }),
            );
        let mut bar = div()
            .h(px(44.))
            .flex()
            .items_center()
            .gap(px(3.))
            .p(px(4.))
            .rounded(px(10.))
            .border_1()
            .border_color(m.control_edge())
            .bg(m.menu_fill());
        if self.exporting() {
            bar = bar
                .child(
                    div()
                        .px(px(8.))
                        .text_size(px(12.))
                        .text_color(p.neutral)
                        .child(if self.export_start == ExportStart::Cancelled {
                            l.text("正在取消导出…", "Cancelling export…")
                        } else {
                            l.text("正在导出…", "Exporting…")
                        }),
                )
                .child(self.button(
                    "record-cancel-export",
                    l.text("取消导出", "Cancel export"),
                    self.export_start != ExportStart::Cancelled,
                    cx,
                    |v, _, cx| v.cancel_export(cx),
                ));
        } else if self.editing_crop {
            bar = bar
                .child(self.button(
                    "record-crop-reset",
                    l.text("恢复全画面", "Full frame"),
                    idle,
                    cx,
                    |v, _, cx| {
                        if let Some(source) = v.source.as_ref() {
                            v.playback.draft = Some(full_crop(source.width, source.height));
                            cx.notify();
                        }
                    },
                ))
                .child(self.button(
                    "record-crop-cancel",
                    l.text("取消", "Cancel"),
                    idle,
                    cx,
                    |v, _, cx| v.crop_finish(false, cx),
                ))
                .child(self.playback_primary(
                    "record-crop-apply",
                    l.text("应用裁切", "Apply crop"),
                    idle,
                    cx,
                    |v, cx| v.crop_finish(true, cx),
                ));
        } else {
            let duration = self.source.as_ref().map(|s| s.duration).unwrap_or_default();
            bar = bar
                .child(self.playback_icon(
                    "record-play",
                    if self.playing {
                        "icons/pause.svg"
                    } else {
                        "icons/play.svg"
                    },
                    if self.playing {
                        l.text("暂停", "Pause")
                    } else {
                        l.text("播放", "Play")
                    },
                    idle,
                    cx,
                    |v, _, cx| v.toggle_playback(cx),
                ))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.neutral)
                        .child(format!(
                            "{} / {}",
                            short_time(self.position),
                            short_time(duration)
                        )),
                )
                .child(self.button(
                    "record-speed",
                    format!("{:.1}×", self.edits.speed),
                    idle,
                    cx,
                    |v, _, cx| v.playback_menu(Menu::Speed, cx),
                ))
                .child(self.playback_icon(
                    "record-crop",
                    "icons/crop.svg",
                    l.text("裁画面", "Crop"),
                    idle,
                    cx,
                    |v, _, cx| v.crop_start(cx),
                ))
                .child(self.playback_icon(
                    "record-tracks",
                    "icons/layers.svg",
                    l.text("轨道", "Tracks"),
                    idle,
                    cx,
                    |v, _, cx| v.playback_menu(Menu::Tracks, cx),
                ))
                .child(self.button(
                    "record-format",
                    if self.gif { "GIF" } else { "MP4" },
                    idle,
                    cx,
                    |v, _, cx| v.playback_menu(Menu::Format, cx),
                ))
                .child(self.playback_icon(
                    "record-retake",
                    "icons/rotate-ccw.svg",
                    l.text("重新录制", "Record again"),
                    idle,
                    cx,
                    |v, _, cx| v.playback_menu(Menu::Retake, cx),
                ))
                .child(self.playback_icon(
                    "record-copy",
                    "icons/copy.svg",
                    l.text("复制文件", "Copy file"),
                    idle,
                    cx,
                    |v, _, cx| v.save_default(true, cx),
                ))
                .child(self.playback_primary(
                    "record-export",
                    l.text("保存", "Save"),
                    idle,
                    cx,
                    |v, cx| v.save_default(false, cx),
                ))
                .child(self.playback_icon(
                    "record-save-menu",
                    "icons/chevron-down.svg",
                    l.text("保存选项", "Save options"),
                    idle,
                    cx,
                    |v, _, cx| v.playback_menu(Menu::Save, cx),
                ))
                .child(self.playback_icon(
                    "record-close",
                    "icons/x.svg",
                    l.text("关闭", "Close"),
                    idle,
                    cx,
                    |v, _, cx| v.playback_menu(Menu::Close, cx),
                ));
        }
        let mut footer = div()
            .h(px(112.))
            .flex_none()
            .px(px(8.))
            .py(px(6.))
            .flex()
            .flex_col()
            .gap(px(5.));
        if !self.editing_crop {
            footer = footer.child(self.playback_timeline(cx));
        }
        footer = footer.child(div().flex().justify_end().child(bar));
        div()
            .id("recording-preview-root")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(picture)
            .child(footer)
            .when(self.playback.menu.is_some(), |s| {
                s.child(
                    div()
                        .id("record-popup-dismiss")
                        .absolute()
                        .size_full()
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|v, _, _, cx| {
                                v.dismiss_playback_menu(cx);
                                cx.stop_propagation();
                            }),
                        ),
                )
            })
            .when(self.selection_failed, |s| {
                s.child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .bottom(px(116.))
                        .child(self.button(
                            "record-retry-selection",
                            l.text("重试保存选段", "Retry saving selection"),
                            true,
                            cx,
                            |v, _, cx| {
                                v.selection_failed = false;
                                v.notice = None;
                                v.persist_next_selection(cx);
                                cx.notify();
                            },
                        )),
                )
            })
            .when_some(self.export_notice.clone(), |s, text| {
                s.child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .bottom(px(116.))
                        .rounded(px(6.))
                        .p(px(6.))
                        .bg(m.menu_fill())
                        .text_size(px(11.))
                        .text_color(p.neutral)
                        .child(text),
                )
            })
            .when_some(self.playback.menu, |s, menu| {
                s.child(self.playback_popup(menu, cx))
            })
            .tooltip_root(&tip)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn keyboard_trim_cannot_pass_the_recording_ends() {
        let total = Duration::from_secs(10);
        let step = Duration::from_secs(1);
        assert_eq!(
            step_time(Duration::from_millis(9500), true, step, total),
            total
        );
        assert_eq!(
            step_time(Duration::from_millis(500), false, step, total),
            Duration::ZERO
        );
        assert_eq!(
            step_time(Duration::from_secs(4), true, step, total),
            Duration::from_secs(5)
        );
    }
    #[::core::prelude::v1::test]
    fn crop_handles_stay_inside_source_and_do_not_flip() {
        let r = CaptureRect {
            x: 20,
            y: 10,
            width: 60,
            height: 40,
        };
        assert_eq!(
            reshape(r, Edge::Nw, 100, 100, 100, 80),
            CaptureRect {
                x: 78,
                y: 48,
                width: 2,
                height: 2
            }
        );
        assert_eq!(
            reshape(r, Edge::Se, 100, 100, 100, 80),
            CaptureRect {
                x: 20,
                y: 10,
                width: 80,
                height: 70
            }
        );
        assert_eq!(
            reshape(r, Edge::Move, -100, 100, 100, 80),
            CaptureRect {
                x: 0,
                y: 40,
                width: 60,
                height: 40
            }
        );
        for (edge, expected) in [
            (
                Edge::N,
                CaptureRect {
                    x: 20,
                    y: 15,
                    width: 60,
                    height: 35,
                },
            ),
            (
                Edge::Ne,
                CaptureRect {
                    x: 20,
                    y: 15,
                    width: 65,
                    height: 35,
                },
            ),
            (
                Edge::E,
                CaptureRect {
                    x: 20,
                    y: 10,
                    width: 65,
                    height: 40,
                },
            ),
            (
                Edge::Se,
                CaptureRect {
                    x: 20,
                    y: 10,
                    width: 65,
                    height: 45,
                },
            ),
            (
                Edge::S,
                CaptureRect {
                    x: 20,
                    y: 10,
                    width: 60,
                    height: 45,
                },
            ),
            (
                Edge::Sw,
                CaptureRect {
                    x: 25,
                    y: 10,
                    width: 55,
                    height: 45,
                },
            ),
            (
                Edge::W,
                CaptureRect {
                    x: 25,
                    y: 10,
                    width: 55,
                    height: 40,
                },
            ),
            (
                Edge::Nw,
                CaptureRect {
                    x: 25,
                    y: 15,
                    width: 55,
                    height: 35,
                },
            ),
        ] {
            assert_eq!(reshape(r, edge, 5, 5, 100, 80), expected);
        }
    }
    #[::core::prelude::v1::test]
    fn crop_geometry_excludes_letterbox() {
        let bounds = Bounds {
            origin: point(px(50.), px(30.)),
            size: size(px(400.), px(400.)),
        };
        assert_eq!(image_rect(bounds, 1600, 900), (0., 87.5, 400., 225.));
    }
}
