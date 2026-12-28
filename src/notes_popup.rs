use super::*;

const QUERY_ENTER_MS: u64 = 150;
const QUERY_EXIT_MS: u64 = 95;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Query(Panel),
    Style(Panel),
    Slash,
}

impl Kind {
    fn takes_keys(self) -> bool {
        matches!(self, Self::Query(_))
    }

    fn animated(self) -> bool {
        matches!(self, Self::Query(Panel::Browse | Panel::Deleted | Panel::Format))
    }

    fn slides(self) -> bool {
        matches!(self, Self::Query(Panel::Browse | Panel::Deleted | Panel::Format))
    }

    fn exit_ms(self) -> u64 {
        if self.slides() { QUERY_EXIT_MS } else { 85 }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Placement {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) scale: f32,
    pub(super) travel: Pixels,
}

impl Placement {
    fn at_progress(mut self, progress: f32) -> Self {
        self.bounds.origin.y += self.travel * (1. - progress);
        self
    }
}

fn query_placement(anchor: Bounds<Pixels>, desired: Size<Pixels>, available: Bounds<Pixels>, scale: f32) -> Option<Placement> {
    let padding = size(px(2. * chrome::QUERY_SHADOW_X), px(chrome::QUERY_SHADOW_TOP + chrome::QUERY_SHADOW_BOTTOM));
    let card_area = Bounds::new(available.origin + point(px(chrome::QUERY_SHADOW_X), px(chrome::QUERY_SHADOW_TOP)),
        size((available.size.width - padding.width).max(px(1.)), (available.size.height - padding.height).max(px(1.))));
    let width = desired.width.min(card_area.size.width);
    let below = (anchor.bottom() + px(if cfg!(windows) { 10. } else { 6. })).max(card_area.top());
    let above = (anchor.top() - px(if cfg!(windows) { 14. } else { 6. })).min(card_area.bottom());
    let below_room = (card_area.bottom() - below).max(px(0.));
    let above_room = (above - card_area.top()).max(px(0.));
    let flipped = below_room < desired.height && above_room > below_room;
    let height = desired.height.min(if flipped { above_room } else { below_room });
    if height < px(48.) { return None; }
    let card = Bounds::new(point((anchor.left() - width / 2.).clamp(card_area.left(), card_area.right() - width),
        if flipped { above - height } else { below }), size(width, height));
    let bounds = Bounds::new(card.origin - point(px(chrome::QUERY_SHADOW_X), px(chrome::QUERY_SHADOW_TOP)), card.size + padding);
    let travel = if flipped { px(7.).min((available.bottom() - bounds.bottom()).max(px(0.))) }
        else { -px(7.).min((bounds.top() - available.top()).max(px(0.))) };
    Some(Placement { bounds, scale, travel })
}

#[derive(Clone, Copy)]
struct OpenPopup {
    kind: Kind,
    handle: AnyWindowHandle,
    place: Placement,
    animate_entry: bool,
}

#[derive(Default)]
pub(super) struct Owner {
    requested: Option<(Kind, Placement)>,
    generation: u64,
    opened: Option<OpenPopup>,
    closing: Option<(OpenPopup, std::time::Instant)>,
    parked: bool,
}

pub(super) struct Popup {
    owner: WeakEntity<NotesWindow>,
    kind: Kind,
    clock: std::time::Instant,
    progress: crate::ui_motion::Scalar,
    opacity: crate::ui_motion::Scalar,
    last_position: Option<(Placement, Pixels)>,
    _changes: Subscription,
}

impl Render for Popup {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let window = w.window_handle();
        let mut live = false;
        let mut alpha = 1.;
        let content = self
            .owner
            .update(cx, |v, cx| {
                let opened = v.popup.opened.filter(|popup| popup.handle == window);
                live = v.visible && v.popup_kind() == Some(self.kind) && opened.is_some();
                let closing = v.popup.closing.filter(|(popup, _)| v.visible && popup.handle == window);
                let Some(popup) = opened.filter(|_| live).or(closing.map(|(p, _)| p)) else {
                    return div().into_any_element();
                };
                if self.kind.animated() {
                    let now = self.clock.elapsed().as_millis() as u64;
                    let started = closing.map_or(now, |(_, at)| {
                        at.saturating_duration_since(self.clock).as_millis() as u64
                    });
                    let instant = v.reduced || v.popup.parked || (live && !popup.animate_entry);
                    let enter = if self.kind.slides() { QUERY_ENTER_MS } else { 120 };
                    let (target, duration) = if live { (1., enter) } else { (0., self.kind.exit_ms()) };
                    self.progress.set(target, started, duration, instant);
                    self.opacity.set(target, started, duration, instant);
                    alpha = self.opacity.sample(now);
                    if popup.place.travel != px(0.) {
                        let from = popup.place;
                        let position = from.at_progress(self.progress.sample(now)).bounds.origin.y;
                        if self.last_position != Some((from, position)) {
                            self.last_position = Some((from, position));
                            let owner = self.owner.clone();
                            w.defer(cx, move |w, cx| {
                                let Some(owner) = owner.upgrade() else { return; };
                                let state = &owner.read(cx).popup;
                                let current = if live { state.opened } else { state.closing.map(|(p, _)| p) };
                                if !state.parked && current.is_some_and(|p| p.handle == window && p.place == from) {
                                    native::move_popup_y(w, position, from.scale);
                                }
                            });
                        }
                    }
                    if self.progress.moving(now) || self.opacity.moving(now) {
                        w.request_animation_frame();
                    }
                }
                match self.kind {
                    Kind::Query(panel) => {
                        let composing = live && v
                            .field
                            .update(cx, |field, cx| field.marked_text_range(w, cx).is_some());
                        v.query_panel(panel, live, composing, w, cx)
                    }
                    Kind::Style(panel) => v.small_menu(panel, true, cx),
                    Kind::Slash => v.slash_menu(1., w, cx),
                }
            })
            .ok();
        let owner = self.owner.clone();
        let kind = self.kind;
        div()
            .size_full()
            .when(kind.slides(), |root| root.px(px(chrome::QUERY_SHADOW_X))
                .pt(px(chrome::QUERY_SHADOW_TOP)).pb(px(chrome::QUERY_SHADOW_BOTTOM)))
            .opacity(alpha)
            .font_family(tokens::DESKTOP_FONT)
            .when(live, |root| root.capture_key_down(move |event, w, cx| {
                let _ = owner.update(cx, |v, cx| {
                    if v.popup.opened.is_some_and(|p| p.kind == kind && p.handle == window) {
                        v.query_key(event, w, cx);
                    }
                });
            }))
            .children(content)
    }
}

impl NotesWindow {
    pub(super) fn keep_note_selection(&mut self, id: &str, cx: &mut Context<Self>) {
        let rows = self.note_rows(self.panel == Panel::Deleted);
        if let Some(index) = rows.iter().position(|row| row.id == id) {
            if index == self.menu_cursor {
                return;
            }
            self.menu_cursor = index;
        } else {
            let handle = self.popup.opened.map_or(self.handle, |popup| popup.handle);
            let _ = handle.update(cx, |_, w, cx| {
                if self.note_row_focus.iter().any(|focus| focus.is_focused(w)) {
                    w.focus(&self.field.read(cx).focus_handle(cx), cx);
                }
            });
            self.menu_cursor = self.menu_cursor.min(rows.len().saturating_sub(1));
        }
        self.menu_scroll.scroll_to_item(self.menu_cursor);
    }

    pub(super) fn deleted_popup_matches(&self, origin: AnyWindowHandle) -> bool {
        self.visible && self.panel == Panel::Deleted && !self.popup.parked
            && if self.native_menus() {
                self.popup.opened.is_some_and(|popup| popup.handle == origin)
            } else {
                self.handle == origin
            }
    }

    pub(super) fn query_composing(&self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        self.field
            .update(cx, |field, cx| field.marked_text_range(w, cx).is_some())
    }

    pub(super) fn query_popup_open(&self) -> bool {
        self.popup.opened.is_some_and(|p| p.kind.takes_keys())
    }

    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    pub(super) fn fixture_popup(&self) -> Option<AnyWindowHandle> {
        self.popup.opened.map(|p| p.handle)
    }

    pub(super) fn restore_parent_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let was_active = self.popup.opened.is_some_and(|p| {
            p.kind.takes_keys()
                && p.handle
                    .update(cx, |_, popup, _| native::active(popup))
                    .unwrap_or(false)
        });
        self.popup.requested = None;
        self.popup.generation = self.popup.generation.wrapping_add(1);
        self.popup.parked = false;
        self.remove_closing_popup(cx);
        if was_active && self.visible && self.show_native_windows() {
            native::show(w, cx);
        }
        if let Some(popup) = self.popup.opened.take() {
            let handle = popup.handle;
            if popup.kind.animated() && !self.reduced && self.visible {
                self.popup.closing = Some((popup, std::time::Instant::now()));
                let _ = handle.update(cx, |_, popup, cx| {
                    popup.blur(cx);
                    native::retire_popup(popup);
                    popup.refresh();
                });
                cx.spawn(async move |owner, cx| {
                    cx.background_executor().timer(Duration::from_millis(popup.kind.exit_ms() + 24)).await;
                    let _ = owner.update(cx, |v, cx| {
                        if v.popup.closing.is_some_and(|(p, _)| p.handle == handle) {
                            v.remove_closing_popup(cx);
                        }
                    });
                }).detach();
            } else {
                remove_popup(handle, cx);
            }
        }
    }
    pub(super) fn popup_kind(&self) -> Option<Kind> {
        if !self.visible || self.current.editor.is_locked() {
            return None;
        }
        match self.panel {
            panel if panel.query() || panel == Panel::Link => Some(Kind::Query(panel)),
            panel if panel.small_menu() => Some(Kind::Style(panel)),
            Panel::Editor if self.slash.is_some() && !self.current.editor.composing() => {
                Some(Kind::Slash)
            }
            _ => None,
        }
    }

    pub(super) fn native_menus(&self) -> bool {
        #[cfg(all(test, feature = "screen-tools-fixture"))]
        if self.export_test_gate.is_some() {
            return false;
        }
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        if self.hidden_fixture && !self.native_popup_fixture {
            return false;
        }
        true
    }

    fn popup_position(&self, kind: Kind, w: &Window, cx: &App) -> Option<Placement> {
        let (origin, work, scale) = native::popup_space(w, cx)?;
        let client = w.viewport_size();
        let margin = px(8.);
        let available = Bounds::new(
            work.origin + point(margin, margin),
            size(
                (work.size.width - margin * 2.).max(px(1.)),
                (work.size.height - margin * 2.).max(px(1.)),
            ),
        );
        let (anchor, desired, prefer_above) = match kind {
            Kind::Query(panel) => {
                let notice_lane = if matches!(panel, Panel::Browse | Panel::Deleted) {
                    chrome::DELETED_NOTICE_LANE
                } else { 0. };
                if kind.slides() {
                    return query_placement(Bounds::new(origin + point(client.width / 2., px(chrome::HEADER_HEIGHT + notice_lane)), Size::default()),
                        size((client.width - px(32.)).min(px(352.)), self.query_height(panel)), available, scale);
                }
                (
                    Bounds::new(
                        point(client.width / 2., px(chrome::HEADER_HEIGHT + notice_lane)),
                        size(px(0.), px(0.)),
                    ),
                    size(
                        (client.width - px(32.)).min(px(352.)) + px(if kind.slides() { 2. * chrome::QUERY_SHADOW_X } else { 0. }),
                        self.query_height(panel) + px(if kind.slides() { chrome::QUERY_SHADOW_TOP + chrome::QUERY_SHADOW_BOTTOM } else { 0. }),
                    ),
                    false,
                )
            }
            Kind::Style(panel) => {
                (
                    chrome::style_menu_anchor(panel, client),
                    size(
                        px(180.),
                        px(if panel == Panel::Headings { 130. } else { 100. }),
                    ),
                    true,
                )
            }
            Kind::Slash => {
                let (mut at, line) = self.slash.as_ref()?.anchor?;
                let (caret, caret_height) = self
                    .current_layout(w)
                    .and_then(|layout| layout.caret(self.current.editor.state.selection.head))
                    .unwrap_or((at, line));
                if caret.y < px(chrome::HEADER_HEIGHT)
                    || caret.y >= chrome::editor_clear_bottom(client) + caret_height
                {
                    return None;
                }
                let bottom = (caret.y + caret_height).max(at.y + line);
                at.y = caret.y.min(at.y);
                (
                    Bounds::new(at, size(px(0.), bottom - at.y)),
                    size(px(248.), self.slash_height(true, px(chrome::SLASH_MAX_HEIGHT))),
                    false,
                )
            }
        };
        let anchor = Bounds::new(anchor.origin + origin, anchor.size);
        let width = desired.width.min(available.size.width);
        let below = (anchor.bottom() + px(6.)).max(available.top());
        let above = (anchor.top() - px(6.)).min(available.bottom());
        let below_room = (available.bottom() - below).max(px(0.));
        let above_room = (above - available.top()).max(px(0.));
        let above_first = if prefer_above {
            above_room >= desired.height || above_room > below_room
        } else {
            below_room < desired.height && above_room > below_room
        };
        let height = desired
            .height
            .min(if above_first { above_room } else { below_room });
        let height = if kind == Kind::Slash { self.slash_height(true, height) } else { height };
        if height < px(48.) {
            return None;
        }
        let x = (if matches!(kind, Kind::Query(_)) {
            anchor.left() - width / 2.
        } else {
            anchor.left()
        })
        .clamp(available.left(), available.right() - width);
        let y = if above_first { above - height } else { below };
        let travel = if !kind.slides() {
            px(0.)
        } else if above_first {
            px(7.).min((available.bottom() - y - height).max(px(0.)))
        } else {
            -px(7.).min((y - available.top()).max(px(0.)))
        };
        Some(Placement {
            bounds: Bounds::new(point(x, y), size(width, height)),
            scale,
            travel,
        })
    }

    pub(super) fn reconcile_popup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let desired = self
            .popup_kind()
            .and_then(|kind| self.popup_position(kind, w, cx).map(|at| (kind, at)));
        if desired == self.popup.requested {
            return;
        }
        self.popup.requested = desired;
        self.popup.generation = self.popup.generation.wrapping_add(1);
        let generation = self.popup.generation;
        let owner = cx.weak_entity();
        w.defer(cx, move |w, cx| {
            let Some(editor) = owner.upgrade() else {
                return;
            };
            let current = editor.read(cx);
            if current.popup.generation != generation || current.popup.requested != desired || !current.visible {
                return;
            }
            let Some((kind, place)) = desired else {
                editor.update(cx, |v, cx| v.dismiss_popup(cx));
                return;
            };
            let parked = current.popup.parked;
            let show = current.show_native_windows();
            if let Some(previous) = current.popup.opened {
                if previous.kind == kind
                    && previous.handle
                        .update(cx, |_, popup, cx| {
                            native::place_popup(popup, place, cx);
                            if parked && show {
                                native::show_popup(popup, false);
                            }
                        })
                        .is_ok()
                {
                    editor.update(cx, |v, _| {
                        v.popup.opened = Some(OpenPopup { place, animate_entry: false, ..previous });
                        v.popup.parked = false;
                    });
                    return;
                }
                editor.update(cx, |v, cx| v.close_popup_window(cx));
            }
            editor.update(cx, |v, cx| v.remove_closing_popup(cx));
            let passive = !kind.takes_keys();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(place.bounds)),
                kind: WindowKind::PopUp,
                titlebar: None,
                show: false,
                focus: false,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            };
            let observed_editor = editor.clone();
            let popup_owner = owner.clone();
            let opening = cx.open_window(options, move |popup, cx| {
                let surface = cx.new(|cx| Popup {
                    owner: popup_owner,
                    kind,
                    clock: std::time::Instant::now(),
                    progress: crate::ui_motion::Scalar::new(0.),
                    opacity: crate::ui_motion::Scalar::new(if kind.slides() { 0.8 } else { 0.2 }),
                    last_position: None,
                    _changes: cx.observe(&observed_editor, |_, _, cx| cx.notify()),
                });
                cx.new(|cx| gpui_component::Root::new(surface, popup, cx).bg(transparent_black()))
            });
            w.spawn(cx, async move |cx| {
                let result = opening.await;
                let completed = cx.update(|w, cx| {
                    let Some(editor) = owner.upgrade() else {
                        if let Ok(handle) = &result {
                            remove_popup((*handle).into(), cx);
                        }
                        return;
                    };
                    let current = editor.read(cx);
                    if current.popup.generation != generation || current.popup.requested != desired || !current.visible {
                        if let Ok(handle) = &result {
                            remove_popup((*handle).into(), cx);
                        }
                        return;
                    }
                    let show = current.show_native_windows();
                    let parked = current.popup.parked;
                    let animate_entry = kind.animated() && !parked && !current.reduced;
                    match result.as_ref() {
                        Ok(handle) => {
                            editor.update(cx, |v, _| {
                                v.popup.opened = Some(OpenPopup { kind, handle: (*handle).into(), place, animate_entry });
                                v.popup.parked = false;
                            });
                            let field = editor.read(cx).field.clone();
                            let _ = handle.update(cx, |_, popup, cx| {
                                native::place_popup(popup, place.at_progress(if animate_entry { 0. } else { 1. }), cx);
                                native::configure_popup(w, popup, passive, kind.slides(), cx);
                                popup.on_window_should_close(cx, move |popup, cx| {
                                    let _ = owner.update(cx, |v, cx| {
                                        if kind.takes_keys() && v.query_composing(popup, cx) {
                                            return;
                                        }
                                        v.on_editor(popup, cx, move |v, w, cx| {
                                            if kind == Kind::Slash {
                                                v.cancel_slash();
                                                cx.notify();
                                            } else {
                                                v.panel(Panel::Editor, w, cx);
                                            }
                                        });
                                    });
                                    false
                                });
                                if !passive {
                                    popup.focus(&field.read(cx).focus_handle(cx), cx);
                                }
                                if show {
                                    native::show_popup(popup, !parked && !passive);
                                }
                            });
                        }
                        Err(_) => editor.update(cx, |v, cx| {
                            if kind == Kind::Slash {
                                v.cancel_slash();
                                cx.notify();
                            } else {
                                v.panel(Panel::Editor, w, cx);
                            }
                        }),
                    }
                });
                if completed.is_err() {
                    if let Ok(handle) = result {
                        let _ = handle.update(cx, |_, popup, _| popup.remove_window());
                    }
                }
            }).detach();
        });
    }

    pub(super) fn show_native_windows(&self) -> bool {
        #[cfg(all(test, feature = "screen-tools-fixture"))]
        if self.export_test_gate.is_some() {
            return false;
        }
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        if self.hidden_fixture {
            return false;
        }
        true
    }

    fn close_popup_window(&mut self, cx: &mut App) {
        if let Some(popup) = self.popup.opened.take() {
            remove_popup(popup.handle, cx);
        }
    }

    fn remove_closing_popup(&mut self, cx: &mut App) {
        if let Some((popup, _)) = self.popup.closing.take() {
            remove_popup(popup.handle, cx);
        }
    }

    pub(super) fn dismiss_popup(&mut self, cx: &mut App) {
        self.popup.requested = None;
        self.popup.generation = self.popup.generation.wrapping_add(1);
        self.popup.parked = false;
        self.remove_closing_popup(cx);
        self.close_popup_window(cx);
    }

    pub(super) fn suspend_popup(&mut self, cx: &mut App) {
        self.popup.requested = None;
        self.popup.generation = self.popup.generation.wrapping_add(1);
        self.popup.parked = true;
        self.remove_closing_popup(cx);
        if let Some(popup) = self.popup.opened {
            let _ = popup.handle.update(cx, |_, w, _| native::hide(w));
        }
    }

    pub(super) fn summon_focus(&self, w: &mut Window, cx: &mut Context<Self>, activate: bool) {
        if (self.panel.query() || self.panel == Panel::Link) && self.native_menus() {
            w.blur(cx);
            if let Some(opened) = self.popup.opened.filter(|p| p.kind.takes_keys()) {
                let _ = opened.handle.update(cx, |_, popup, cx| {
                    popup.focus(&self.field.read(cx).focus_handle(cx), cx);
                    if activate {
                        native::show_popup(popup, true);
                    }
                });
            }
        } else if self.panel.query() || self.panel == Panel::Link {
            w.focus(&self.field.read(cx).focus_handle(cx), cx);
        } else if self.panel.small_menu() && !self.native_menus() {
            w.focus(&self.menu_focus, cx);
        } else {
            w.focus(&self.focus, cx);
        }
    }

    pub(super) fn on_editor(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if w.window_handle() == self.handle {
            action(self, w, cx);
            return;
        }
        let origin = w.window_handle();
        let owner = cx.weak_entity();
        let parent = self.handle;
        cx.defer(move |cx| {
            let _ = parent.update(cx, |_, w, cx| {
                let _ = owner.update(cx, |v, cx| {
                    if v.visible && v.popup.opened.is_some_and(|p| p.handle == origin) {
                        action(v, w, cx);
                    }
                });
            });
        });
    }
}

fn remove_popup(handle: AnyWindowHandle, cx: &mut App) {
    let _ = handle.update(cx, |_, w, _| {
        native::hide(w);
        w.remove_window();
    });
}

#[cfg(test)]
mod query_geometry_tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn query_visible_card_keeps_anchor_and_size() {
        let anchor = Bounds::new(point(px(447.), px(228.)), Size::default());
        let area = Bounds::new(point(px(8.), px(8.)), size(px(1904.), px(1056.)));
        let placement = query_placement(anchor, size(px(352.), px(116.)), area, 1.).unwrap();
        assert_eq!(placement.bounds.size - size(px(2.*chrome::QUERY_SHADOW_X),px(chrome::QUERY_SHADOW_TOP+chrome::QUERY_SHADOW_BOTTOM)),size(px(352.),px(116.)));
        assert_eq!(placement.bounds.origin + point(px(chrome::QUERY_SHADOW_X),px(chrome::QUERY_SHADOW_TOP)),
            point(px(271.),px(if cfg!(windows) {238.} else {234.})));
    }
    #[::core::prelude::v1::test]
    fn query_shadow_and_motion_fit_work_area_when_flipped_or_clamped() {
        let area = Bounds::new(point(px(8.),px(8.)),size(px(624.),px(284.)));
        for (x,y) in [(10.,210.),(630.,210.),(320.,60.)] {
            let p = query_placement(Bounds::new(point(px(x),px(y)),Size::default()),size(px(352.),px(116.)),area,1.).unwrap();
            for progress in [0.,0.5,1.] {
                let b=p.at_progress(progress).bounds;
                assert!(b.left()>=area.left() && b.right()<=area.right());
                assert!(b.top()>=area.top() && b.bottom()<=area.bottom());
            }
        }
    }
}
