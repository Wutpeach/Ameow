use crate::{
    capture_editor::{RadialItem, RadialLayout, radial},
    tokens::{NeutralMaterial, Palette},
    ui_text::Language,
};
use gpui::{prelude::*, *};
#[cfg(test)]
use core::prelude::v1::test;
use std::{cell::RefCell, rc::Rc, sync::Arc};

type Save = Box<dyn Fn(RadialLayout, &mut App) -> Result<(), String>>;

#[derive(Clone, Copy)]
struct PointerEdit {
    item: RadialItem,
    slot: Option<usize>,
    start: Point<Pixels>,
    position: Point<Pixels>,
    dragging: bool,
}
impl PointerEdit {
    fn threshold(start: Point<Pixels>, end: Point<Pixels>) -> bool {
        (end.x - start.x).as_f32().hypot((end.y - start.y).as_f32()) >= 6.
    }
}

pub(super) struct RadialSettings {
    layout: RadialLayout,
    undo: Option<RadialLayout>,
    selected: Option<RadialItem>,
    actions: bool,
    pointer: Option<PointerEdit>,
    hovered_slot: Option<usize>,
    bounds: Rc<RefCell<[Bounds<Pixels>; 8]>>,
    root_bounds: Rc<RefCell<Bounds<Pixels>>>,
    language: Language,
    night: bool,
    save: Save,
    error: Option<String>,
    focus: FocusHandle,
    controls: [FocusHandle; 24],
    icons: [[Arc<RenderImage>; 2]; 11],
    activation: Option<Subscription>,
    blur: Option<Subscription>,
}
impl RadialSettings {
    pub fn new(
        layout: RadialLayout,
        language: Language,
        night: bool,
        save: impl Fn(RadialLayout, &mut App) -> Result<(), String> + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            layout,
            undo: None,
            selected: None,
            actions: false,
            pointer: None,
            hovered_slot: None,
            bounds: Rc::new(RefCell::new([Bounds::default(); 8])),
            root_bounds: Rc::default(),
            language,
            night,
            save: Box::new(save),
            error: None,
            focus: cx.focus_handle(),
            controls: std::array::from_fn(|_| cx.focus_handle().tab_stop(true).tab_index(0)),
            icons: Self::icons(night),
            activation: None,
            blur: None,
        }
    }
    fn icons(night: bool) -> [[Arc<RenderImage>; 2]; 11] {
        std::array::from_fn(|i| {
            std::array::from_fn(|selected| {
                radial::item_icon(RadialItem::ALL[i], selected == 1, night)
            })
        })
    }
    pub fn sync(
        &mut self,
        layout: RadialLayout,
        language: Language,
        night: bool,
        cx: &mut Context<Self>,
    ) {
        if self.layout != layout {
            self.layout = layout;
            self.undo = None;
            self.cancel();
        }
        self.language = language;
        if self.night != night {
            self.night = night;
            self.icons = Self::icons(night);
        }
        cx.notify();
    }
    fn cancel(&mut self) {
        self.pointer = None;
        self.selected = None;
        self.hovered_slot = None;
    }
    fn commit(&mut self, next: RadialLayout, undo: bool, cx: &mut Context<Self>) {
        if next == self.layout {
            return;
        }
        match (self.save)(next, cx) {
            Ok(()) => {
                if undo {
                    self.undo = Some(self.layout);
                }
                self.layout = next;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }
    fn place(&mut self, slot: usize, cx: &mut Context<Self>) {
        if let Some(item) = self.selected {
            self.commit(self.layout.placed(item, slot), true, cx);
        } else {
            self.selected = self.layout.0[slot];
            cx.notify();
        }
    }
    fn remove(&mut self, cx: &mut Context<Self>) {
        if let Some(item) = self.selected {
            self.commit(self.layout.removed(item), true, cx);
            if self.layout.slot(item).is_none() {
                self.selected = None;
            }
        }
        cx.notify();
    }
    fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some(layout) = self.undo {
            self.commit(layout, false, cx);
            if self.layout == layout {
                self.undo = None;
                self.cancel();
            }
        }
    }
    fn activate(&mut self, index: usize, cx: &mut Context<Self>) {
        match index {
            0 | 1 => {
                self.actions = index == 1;
                self.cancel();
            }
            2 => self.undo(cx),
            3 => {
                self.commit(RadialLayout::default(), true, cx);
                self.cancel();
            }
            4..=14 => {
                let item = RadialItem::ALL[index - 4];
                self.selected = if self.selected == Some(item) {
                    None
                } else {
                    Some(item)
                };
            }
            15..=22 => self.place(index - 15, cx),
            23 => self.remove(cx),
            _ => {}
        }
        cx.notify();
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        let primary = e.keystroke.modifiers.control || e.keystroke.modifiers.platform;
        if key == "escape" {
            self.cancel();
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if primary && key == "z" {
            self.undo(cx);
            cx.stop_propagation();
            return;
        }
        if matches!(key, "delete" | "backspace") {
            self.remove(cx);
            cx.stop_propagation();
            return;
        }
        if let Ok(slot) = key.parse::<usize>() {
            if (1..=8).contains(&slot) {
                self.place(slot - 1, cx);
                w.focus(&self.controls[14 + slot], cx);
                cx.stop_propagation();
                return;
            }
        }
        let current = self.controls.iter().position(|focus| focus.is_focused(w));
        if matches!(key, "enter" | "space") {
            if let Some(index) = current {
                self.activate(index, cx);
                cx.stop_propagation();
            }
        } else if matches!(key, "left" | "right" | "up" | "down") {
            let delta = if matches!(key, "left" | "up") { -1 } else { 1 };
            let visible: Vec<usize> = (0..24)
                .filter(|index| match index {
                    2 => self.undo.is_some(),
                    4..=14 => RadialItem::ALL[*index - 4].annotation() != self.actions,
                    23 => self
                        .selected
                        .is_some_and(|item| self.layout.slot(item).is_some()),
                    _ => true,
                })
                .collect();
            let at = current
                .and_then(|index| visible.iter().position(|v| *v == index))
                .unwrap_or(0);
            let index = visible[(at as isize + delta).rem_euclid(visible.len() as isize) as usize];
            w.focus(&self.controls[index], cx);
            cx.stop_propagation();
            cx.notify();
        }
    }
    fn begin(
        &mut self,
        item: RadialItem,
        slot: Option<usize>,
        at: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pointer = Some(PointerEdit {
            item,
            slot,
            start: at,
            position: at,
            dragging: false,
        });
        w.focus(
            &self.controls[slot.map_or(4 + item.index(), |slot| 15 + slot)],
            cx,
        );
        cx.stop_propagation();
        cx.notify();
    }
    fn move_pointer(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(pointer) = &mut self.pointer else {
            return;
        };
        pointer.position = e.position;
        pointer.dragging |= PointerEdit::threshold(pointer.start, e.position);
        if pointer.dragging {
            self.selected = Some(pointer.item);
            self.hovered_slot = self
                .bounds
                .borrow()
                .iter()
                .position(|bounds| bounds.contains(&e.position));
        }
        cx.notify();
    }
    fn release(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(pointer) = self.pointer.take() else {
            return;
        };
        let target = self
            .bounds
            .borrow()
            .iter()
            .position(|bounds| bounds.contains(&e.position));
        self.hovered_slot = None;
        if pointer.dragging || PointerEdit::threshold(pointer.start, e.position) {
            if let Some(slot) = target {
                self.selected = Some(pointer.item);
                self.commit(self.layout.placed(pointer.item, slot), true, cx);
            } else {
                self.selected = None;
            }
        } else if let Some(slot) = pointer.slot {
            self.place(slot, cx);
        } else {
            self.selected = if self.selected == Some(pointer.item) {
                None
            } else {
                Some(pointer.item)
            };
        }
        cx.stop_propagation();
        cx.notify();
    }
    fn text_button(
        &self,
        index: usize,
        label: &'static str,
        _w: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::new(self.night);
        let focus = self.controls[index].clone();
        div()
            .id(("radial-command", index))
            .track_focus(&focus)
            .px(px(4.))
            .h(px(28.))
            .flex()
            .items_center()
            .rounded(px(5.))
            .text_size(px(11.))
            .text_color(p.neutral)
            .border_1()
            .border_color(transparent_black())
            .focus(|s| s.border_color(p.blue))
            .hover(|s| s.bg(p.badge))
            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                w.focus(&focus, cx);
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |v, _, _, cx| v.activate(index, cx)))
            .child(label)
            .into_any_element()
    }
}
impl Render for RadialSettings {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.activation.is_none() {
            self.activation = Some(cx.observe_window_activation(w, |v, w, cx| {
                if !w.is_window_active() {
                    v.cancel();
                    cx.notify();
                }
            }));
            self.blur = Some(cx.on_focus_out(&self.focus, w, |v, _, w, cx| {
                if !v.focus.contains_focused(w, cx) {
                    v.cancel();
                    cx.notify();
                }
            }));
        }
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        let chinese = self.language == Language::Chinese;
        let mut tabs = div().flex().items_center().gap(px(2.));
        for (index, label) in [
            (0, self.language.text("标注", "Annotation")),
            (1, self.language.text("操作", "Actions")),
        ] {
            let focus = self.controls[index].clone();
            let selected = self.actions == (index == 1);
            tabs = tabs.child(
                div()
                    .id(("radial-tab", index))
                    .track_focus(&focus)
                    .aria_label(label)
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .text_size(px(12.))
                    .bg(if selected {
                        m.well()
                    } else {
                        transparent_black()
                    })
                    .text_color(if selected {
                        p.primary_text()
                    } else {
                        p.neutral
                    })
                    .border_1()
                    .border_color(transparent_black())
                    .focus(|s| s.border_color(p.blue))
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        w.focus(&focus, cx);
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |v, _, _, cx| v.activate(index, cx)))
                    .child(label),
            );
        }
        let mut header = div().flex().items_center().justify_between().child(tabs);
        let mut commands = div().flex().gap(px(5.));
        if self.undo.is_some() {
            commands =
                commands.child(self.text_button(2, self.language.text("撤销", "Undo"), w, cx));
        }
        commands = commands.child(self.text_button(
            3,
            self.language.text("恢复默认", "Restore defaults"),
            w,
            cx,
        ));
        header = header.child(commands);
        let mut library = div()
            .flex()
            .flex_wrap()
            .content_start()
            .gap(px(6.))
            .w(px(174.))
            .pt(px(8.));
        for item in RadialItem::ALL
            .into_iter()
            .filter(|item| item.annotation() != self.actions)
        {
            let selected = self.selected == Some(item);
            let placed = self.layout.slot(item).is_some();
            let focus = self.controls[4 + item.index()].clone();
            let mut chip = div()
                .id(("radial-library", item.index()))
                .track_focus(&focus)
                .aria_label(item.label(chinese))
                .h(px(30.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(5.))
                .rounded(px(15.))
                .border_1()
                .border_color(if selected { p.blue } else { m.control_edge() })
                .focus(|s| s.border_color(p.blue))
                .bg(if selected {
                    p.blue.opacity(0.08).into()
                } else {
                    m.settings_film()
                })
                .text_size(px(11.))
                .text_color(p.primary_text())
                .hover(|s| s.bg(m.well()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, e: &MouseDownEvent, w, cx| v.begin(item, None, e.position, w, cx)),
                )
                .child(img(self.icons[item.index()][usize::from(selected)].clone()).size(px(15.)))
                .child(item.label(chinese));
            if placed {
                chip = chip.child(
                    svg()
                        .path("icons/check.svg")
                        .size(px(11.))
                        .text_color(p.neutral),
                );
            }
            library = library.child(chip);
        }
        let mut preview = div().relative().size(px(208.)).flex_none().child(
            div()
                .absolute()
                .inset(px(28.))
                .rounded_full()
                .border_1()
                .border_color(m.control_edge()),
        );
        for slot in 0..8 {
            let item = self.layout.0[slot];
            let a = RadialLayout::angle(slot);
            let focus = self.controls[15 + slot].clone();
            let selected = item.is_some() && item == self.selected;
            let bounds = self.bounds.clone();
            let direction = if chinese {
                ["上", "右上", "右", "右下", "下", "左下", "左", "左上"][slot]
            } else {
                ["N", "NE", "E", "SE", "S", "SW", "W", "NW"][slot]
            };
            let label = format!(
                "{} · {} · {}",
                slot + 1,
                direction,
                item.map_or(self.language.text("空位", "Empty"), |item| item
                    .label(chinese))
            );
            let mut node = div()
                .id(("radial-slot", slot))
                .track_focus(&focus)
                .aria_label(label)
                .absolute()
                .left(px(104. + a.cos() * 75. - 17.))
                .top(px(104. + a.sin() * 75. - 17.))
                .size(px(34.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(if selected || self.hovered_slot == Some(slot) {
                    p.blue
                } else {
                    m.control_edge()
                })
                .focus(|s| s.border_color(p.blue))
                .bg(if selected || self.hovered_slot == Some(slot) {
                    p.blue.opacity(0.08)
                } else {
                    m.well()
                })
                .child(
                    canvas(
                        |_, _, _| (),
                        move |rect, _, _, _| {
                            bounds.borrow_mut()[slot] = rect;
                        },
                    )
                    .absolute()
                    .inset_0(),
                );
            if let Some(item) = item {
                node = node
                    .child(
                        img(self.icons[item.index()][usize::from(selected)].clone()).size(px(19.)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                            v.begin(item, Some(slot), e.position, w, cx)
                        }),
                    );
            } else {
                node = node
                    .child(
                        svg()
                            .path("icons/plus.svg")
                            .size(px(15.))
                            .text_color(p.neutral),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, _, w, cx| {
                            w.focus(&v.controls[15 + slot], cx);
                            cx.stop_propagation();
                        }),
                    )
                    .on_click(cx.listener(move |v, _, _, cx| v.place(slot, cx)));
            }
            preview = preview.child(node);
        }
        let mut context = div().h(px(28.)).flex().justify_center();
        if self
            .selected
            .is_some_and(|item| self.layout.slot(item).is_some())
        {
            context =
                context.child(self.text_button(23, self.language.text("移除", "Remove"), w, cx));
        }
        if let Some(slot) = self.hovered_slot {
            if let Some(item) = self.selected {
                let from = self.layout.slot(item);
                let label = if from == Some(slot) {
                    self.language.text("原位", "Already here")
                } else if from.is_some() {
                    if self.layout.0[slot].is_some() {
                        self.language.text("交换", "Swap")
                    } else {
                        self.language.text("移动", "Move")
                    }
                } else if self.layout.0[slot].is_some() {
                    self.language.text("替换", "Replace")
                } else {
                    self.language.text("添加", "Add")
                };
                context = context.child(
                    div()
                        .px(px(6.))
                        .h(px(28.))
                        .flex()
                        .items_center()
                        .text_size(px(11.))
                        .text_color(p.neutral)
                        .child(label),
                );
            }
        }
        let root_bounds = self.root_bounds.clone();
        let mut root = div()
            .id("radial-settings")
            .font(crate::tokens::desktop_ui_font())
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap(px(4.))
            .relative()
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(Self::move_pointer))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    if v.pointer.take().is_some() {
                        v.cancel();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    v.cancel();
                    cx.notify();
                }),
            )
            .on_mouse_down_out(cx.listener(|v, _, _, cx| {
                v.cancel();
                cx.notify();
            }))
            .child(header)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(library)
                    .child(div().flex().flex_col().child(preview).child(context)),
            );
        root = root.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, _, _| {
                    *root_bounds.borrow_mut() = bounds;
                },
            )
            .absolute()
            .inset_0(),
        );
        if let Some(pointer) = self.pointer.filter(|pointer| pointer.dragging) {
            let origin = self.root_bounds.borrow().origin;
            root = root.child(
                div()
                    .absolute()
                    .left(pointer.position.x - origin.x + px(12.))
                    .top(pointer.position.y - origin.y + px(12.))
                    .h(px(28.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .rounded(px(14.))
                    .bg(m.settings_film())
                    .border_1()
                    .border_color(m.control_edge())
                    .shadow(m.menu_shadow())
                    .text_size(px(11.))
                    .text_color(p.primary_text())
                    .child(img(self.icons[pointer.item.index()][0].clone()).size(px(15.)))
                    .child(pointer.item.label(chinese)),
            );
        }
        if let Some(error) = &self.error {
            root = root.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.red)
                    .child(error.clone()),
            );
        }
        root
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dragging_starts_at_six_pixels() {
        assert!(!PointerEdit::threshold(
            point(px(10.), px(10.)),
            point(px(15.9), px(10.))
        ));
        assert!(PointerEdit::threshold(
            point(px(10.), px(10.)),
            point(px(16.), px(10.))
        ));
        assert!(PointerEdit::threshold(
            point(px(10.), px(10.)),
            point(px(14.), px(15.))
        ));
    }
}
#[cfg(all(test, windows, feature = "screen-tools-fixture"))]
#[path = "capture_editor/radial_native_test.rs"]
mod native_test;
