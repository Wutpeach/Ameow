use super::*;
use std::cell::Cell;

#[derive(Clone, Copy)]
enum DragKind {
    Slider {
        group: Group,
        field: Field,
    },
    Number {
        group: Group,
        field: Field,
        start: f32,
        moved: bool,
    },
}

struct Editing {
    group: Group,
    field: Field,
    input: Entity<InputState>,
    _blur: Subscription,
}

#[derive(Default)]
pub(in crate::capture_editor) struct Measure {
    bounds: [Rc<Cell<Option<Bounds<Pixels>>>>; 5],
    drag: Option<DragKind>,
    editing: Option<Editing>,
    keyboard: Option<(Group, Field)>,
    key_task: Option<Task<()>>,
}

// A quadratic scale reserves more of the track for common small values while
// keeping both endpoints, including the full 9999 sequence range, reachable.
fn fraction(value: f32, lo: f32, hi: f32) -> f32 {
    ((value.clamp(lo, hi) - lo) / (hi - lo)).sqrt()
}

fn value_at(x: f32, bounds: Bounds<Pixels>, lo: f32, hi: f32) -> f32 {
    let width = bounds.size.width.as_f32();
    if width <= 0. || !x.is_finite() {
        return lo;
    }
    let ratio = ((x - bounds.origin.x.as_f32()) / width).clamp(0., 1.);
    (lo + (hi - lo) * ratio * ratio).round().clamp(lo, hi)
}

fn parse_value(text: &str, lo: f32, hi: f32) -> Option<f32> {
    let value = text.trim().parse::<f32>().ok()?;
    value.is_finite().then(|| value.round().clamp(lo, hi))
}

impl CaptureEditor {
    pub(in crate::capture_editor) fn sheet_measure(
        &self,
        g: Group,
        f: Field,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::new(self.night);
        let material = NeutralMaterial::new(self.night);
        let (lo, hi) = self.field_limits(g, f);
        let value = self.field_value(g, f).clamp(lo, hi);
        let ratio = fraction(value, lo, hi);
        let bounds = self.measure.bounds[f as usize].clone();
        let record_bounds = bounds.clone();
        let name = self.field_name(g, f);
        let accessible = format!("{} {}", name, self.formatted(g, f));
        let edit = self
            .measure
            .editing
            .as_ref()
            .filter(|e| e.group == g && e.field == f);
        let label_width = (width - 84.).clamp(0., 50.);
        let value_width = (width - label_width - 18.).clamp(0., 58.);
        let increase = cx.weak_entity();
        let decrease = cx.weak_entity();
        let slider = div()
            .id(("sheet-measure-slider", f as usize))
            .role(Role::Slider)
            .aria_label(accessible.clone())
            .aria_numeric_value(value as f64)
            .aria_min_numeric_value(lo as f64)
            .aria_max_numeric_value(hi as f64)
            .aria_numeric_value_step(1.)
            .track_focus(&self.slider_focus[f as usize])
            .relative()
            .flex_1()
            .min_w(px(0.))
            .h(px(26.))
            .rounded(px(6.))
            .border_1()
            .border_color(transparent_black())
            .focus_visible(move |style| style.border_color(p.blue))
            .cursor_pointer()
            .on_a11y_action(AccessibleAction::Increment, move |_, w, cx| {
                let _ = increase.update(cx, |v, cx| {
                    let (lo, hi) = v.field_limits(g, f);
                    v.adjust(g, f, (v.field_value(g, f) + 1.).clamp(lo, hi), true, w, cx);
                });
            })
            .on_a11y_action(AccessibleAction::Decrement, move |_, w, cx| {
                let _ = decrease.update(cx, |v, cx| {
                    let (lo, hi) = v.field_limits(g, f);
                    v.adjust(g, f, (v.field_value(g, f) - 1.).clamp(lo, hi), true, w, cx);
                });
            })
            .child(
                div()
                    .absolute()
                    .left(px(6.5))
                    .right(px(6.5))
                    .top(px(11.))
                    .h(px(4.))
                    .rounded_full()
                    .bg(p.control_border())
                    .child(div().w(relative(ratio)).h_full().rounded_full().bg(p.blue))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |rect, _, _, _| record_bounds.set(Some(rect)),
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(relative(ratio))
                            .top(px(-4.5))
                            .ml(px(-6.5))
                            .size(px(13.))
                            .rounded_full()
                            .bg(if self.night {
                                p.primary_text()
                            } else {
                                p.surface
                            })
                            .border_1()
                            .border_color(p.control_border()),
                    ),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                    v.measure_end(true, w, cx);
                    v.finish_parameter_drag(w, cx);
                    w.focus(&v.slider_focus[f as usize], cx);
                    v.begin_scrub(g, f, e.position.x.as_f32());
                    v.measure.drag = Some(DragKind::Slider { group: g, field: f });
                    if let Some(rect) = bounds.get() {
                        let (lo, hi) = v.field_limits(g, f);
                        v.measure_apply_drag(value_at(e.position.x.as_f32(), rect, lo, hi), w, cx);
                    }
                    cx.stop_propagation();
                }),
            );
        let mut number = div()
            .id(("sheet-measure-value", f as usize))
            .role(Role::Button)
            .aria_label(accessible)
            .w(px(value_width))
            .flex_shrink_0()
            .h(px(26.))
            .rounded(px(6.))
            .border_1()
            .border_color(if edit.is_some() {
                p.blue
            } else {
                material.control_edge()
            })
            .bg(material.selected_segment())
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.))
            .text_color(p.primary_text());
        if let Some(edit) = edit {
            number = number.child(
                Input::new(&edit.input)
                    .aria_label(name)
                    .appearance(false)
                    .h(px(24.)),
            );
        } else {
            let suffix = match f {
                Field::Opacity => "%",
                Field::Start => "",
                _ => "px",
            };
            number = number
                .cursor_col_resize()
                .child(self.formatted(g, f).trim_end_matches('%').to_owned())
                .when(!suffix.is_empty(), |el| {
                    el.child(div().text_size(px(11.)).text_color(p.neutral).child(suffix))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                        v.measure_end(true, w, cx);
                        v.finish_parameter_drag(w, cx);
                        w.focus(&v.slider_focus[f as usize], cx);
                        let start = e.position.x.as_f32();
                        v.begin_scrub(g, f, start);
                        v.measure.drag = Some(DragKind::Number {
                            group: g,
                            field: f,
                            start,
                            moved: false,
                        });
                        cx.stop_propagation();
                    }),
                );
        }
        div()
            .w(px(width.max(0.)))
            .h(px(35.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .w(px(label_width))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_size(px(12.))
                    .text_color(p.neutral)
                    .child(name),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(slider)
                    .child(number),
            )
    }

    fn measure_apply_drag(&mut self, value: f32, w: &mut Window, cx: &mut Context<Self>) {
        let Some(mut scrub) = self.scrub else {
            return;
        };
        if self.field_value(scrub.group, scrub.field) == value {
            return;
        }
        if !scrub.changed && self.selected.is_some() {
            self.doc.checkpoint();
        }
        scrub.changed = true;
        self.scrub = Some(scrub);
        self.adjust(scrub.group, scrub.field, value, false, w, cx);
    }

    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(in crate::capture_editor) fn measure_input(&self) -> Option<Entity<InputState>> {
        self.measure.editing.as_ref().map(|e| e.input.clone())
    }
    pub(in crate::capture_editor) fn measure_dragging(&self) -> bool {
        self.measure.drag.is_some()
    }
    pub(in crate::capture_editor) fn settle_measure_key(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.measure.keyboard.take().is_some() {
            self.measure.key_task = None;
            self.finish_parameter_drag(w, cx);
        }
    }
    pub(in crate::capture_editor) fn measure_move(
        &mut self,
        e: &MouseMoveEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.measure.keyboard.is_some() {
            return true;
        }
        let Some(drag) = self.measure.drag else {
            return false;
        };
        if e.pressed_button != Some(MouseButton::Left) {
            self.measure_end(true, w, cx);
            self.finish_parameter_drag(w, cx);
            return true;
        }
        let x = e.position.x.as_f32();
        match drag {
            DragKind::Slider { group, field } => {
                if let Some(bounds) = self.measure.bounds[field as usize].get() {
                    let (lo, hi) = self.field_limits(group, field);
                    self.measure_apply_drag(value_at(x, bounds, lo, hi), w, cx);
                }
            }
            DragKind::Number {
                group,
                field,
                start,
                mut moved,
            } => {
                moved |= (x - start).abs() > 2.;
                self.measure.drag = Some(DragKind::Number {
                    group,
                    field,
                    start,
                    moved,
                });
                if moved && let Some(scrub) = self.scrub {
                    let (lo, hi) = self.field_limits(group, field);
                    self.measure_apply_drag(
                        (scrub.initial + ((x - start) / 3.).round()).clamp(lo, hi),
                        w,
                        cx,
                    );
                }
            }
        }
        true
    }

    pub(in crate::capture_editor) fn measure_up(
        &mut self,
        e: &MouseUpEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.measure.drag else {
            return;
        };
        self.measure_move(
            &MouseMoveEvent {
                position: e.position,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            },
            w,
            cx,
        );
        let drag = self.measure.drag.take().unwrap_or(drag);
        if let DragKind::Number {
            group,
            field,
            moved: false,
            ..
        } = drag
        {
            let initial = format!("{:.0}", self.field_value(group, field));
            let input = cx.new(|cx| InputState::new(w, cx));
            input.update(cx, |input, cx| {
                input.set_value(initial, w, cx);
                input.select_all(w, cx);
            });
            let focus = input.read(cx).focus_handle(cx);
            let blur = cx.on_focus_out(&focus, w, |v, _, w, cx| {
                v.measure_end(true, w, cx);
            });
            self.measure.editing = Some(Editing {
                group,
                field,
                input,
                _blur: blur,
            });
            w.focus(&focus, cx);
            cx.notify();
        }
    }

    pub(in crate::capture_editor) fn measure_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(edit) = &self.measure.editing {
            let input = edit.input.clone();
            if input.read(cx).focus_handle(cx).is_focused(w) {
                if input.update(cx, |input, cx| input.marked_text_range(w, cx).is_some()) {
                    return true;
                }
                match e.keystroke.key.as_str() {
                    "enter" => {
                        self.measure_end(true, w, cx);
                        w.focus(&self.focus, cx);
                    }
                    "escape" => {
                        self.measure_end(false, w, cx);
                        w.focus(&self.focus, cx);
                    }
                    _ => {}
                }
                return true;
            }
        }
        let Some(g) = self.parameters else {
            return false;
        };
        let Some(index) = self
            .slider_focus
            .iter()
            .position(|focus| focus.is_focused(w))
        else {
            return false;
        };
        let Some(f) = [
            Field::Primary,
            Field::Opacity,
            Field::Radius,
            Field::Diameter,
            Field::Start,
        ]
        .get(index)
        .copied() else {
            return false;
        };
        if e.keystroke.modifiers.control
            || e.keystroke.modifiers.platform
            || e.keystroke.modifiers.alt
        {
            return false;
        }
        let delta = match e.keystroke.key.as_str() {
            "left" | "down" => -1.,
            "right" | "up" => 1.,
            _ => return false,
        };
        let (lo, hi) = self.field_limits(g, f);
        let next = (self.field_value(g, f) + delta).clamp(lo, hi);
        if next != self.field_value(g, f) {
            if self.measure.keyboard != Some((g, f)) || self.scrub.is_none() {
                self.finish_parameter_drag(w, cx);
                self.begin_scrub(g, f, 0.);
                self.measure.keyboard = Some((g, f));
            }
            self.measure_apply_drag(next, w, cx);
            self.measure.key_task = Some(cx.spawn_in(w, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(380))
                    .await;
                let _ = this.update_in(cx, |v, w, cx| {
                    v.measure.keyboard = None;
                    v.measure.key_task = None;
                    v.finish_parameter_drag(w, cx);
                });
            }));
        }
        true
    }

    pub(in crate::capture_editor) fn measure_end(
        &mut self,
        commit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.measure.drag = None;
        self.measure.keyboard = None;
        self.measure.key_task = None;
        if let Some(edit) = self.measure.editing.take() {
            let composing = edit
                .input
                .update(cx, |input, cx| input.marked_text_range(w, cx).is_some());
            if commit && !composing {
                let text = edit.input.read(cx).value();
                let (lo, hi) = self.field_limits(edit.group, edit.field);
                if let Some(value) = parse_value(&text, lo, hi) {
                    self.adjust(edit.group, edit.field, value, true, w, cx);
                }
            }
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{fraction, parse_value, value_at};
    use gpui::{Bounds, point, px, size};

    #[test]
    fn slider_reaches_full_ranges_and_roundtrips_small_values() {
        let bounds = Bounds::new(point(px(20.), px(0.)), size(px(1000.), px(4.)));
        for (lo, hi) in [(0., 512.), (1., 100.), (1., 9999.), (4., 512.)] {
            assert_eq!(value_at(-10., bounds, lo, hi), lo);
            assert_eq!(value_at(2000., bounds, lo, hi), hi);
            for value in [lo, (lo + 5.).min(hi), (lo + 20.).min(hi), hi] {
                let x = 20. + 1000. * fraction(value, lo, hi);
                assert_eq!(value_at(x, bounds, lo, hi), value);
            }
        }
    }

    #[test]
    fn number_input_clamps_valid_values_and_ignores_invalid_or_nonfinite() {
        assert_eq!(parse_value(" 27 ", 1., 9999.), Some(27.));
        assert_eq!(parse_value("4.6", 1., 100.), Some(5.));
        assert_eq!(parse_value("99999", 1., 100.), Some(100.));
        assert_eq!(parse_value("-1", 1., 100.), Some(1.));
        for text in ["", "ABC", "NaN", "inf", "-inf"] {
            assert_eq!(parse_value(text, 1., 100.), None);
        }
    }
}
