use super::*;

const NOTICE_SHADOW_INSET: f32 = 10.;
pub(super) const NOTICE_TOP: f32 = 37.;
pub(super) const NOTICE_HEIGHT: f32 = 22.;

pub(super) struct State {
    pub(super) active: bool,
    pub(super) presence: crate::ui_motion::Presence,
    pub(super) native: Option<AnyWindowHandle>,
    place: Option<popup::Placement>,
    opening: bool,
    generation: u64,
    epoch: u64,
    timer: Option<Task<()>>,
}

impl Default for State {
    fn default() -> Self {
        Self { active: false, presence: crate::ui_motion::Presence { alpha: 0., open: false },
            native: None, place: None, opening: false, generation: 0, epoch: 0, timer: None }
    }
}

struct Notice {
    owner: WeakEntity<NotesWindow>,
    _changes: Subscription,
}

impl Render for Notice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p(px(NOTICE_SHADOW_INSET))
            .children(self.owner.upgrade().map(|owner| owner.read(cx).deleted_notice_surface()))
    }
}

impl NotesWindow {
    pub(super) fn show_deleted_notice(&mut self, cx: &mut Context<Self>) {
        if !self.visible { return; }
        self.deletion_notice.active = true;
        self.deletion_notice.generation = self.deletion_notice.generation.wrapping_add(1);
        let generation = self.deletion_notice.generation;
        self.deletion_notice.timer = Some(cx.spawn(async move |owner, cx| {
            cx.background_executor().timer(Duration::from_millis(1750)).await;
            let _ = owner.update(cx, |v, cx| {
                if v.deletion_notice.generation == generation {
                    v.deletion_notice.active = false;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn clear_deleted_notice(&mut self, cx: &mut App) {
        self.motion.clear_presence("deleted-notice");
        self.deletion_notice.epoch = self.deletion_notice.epoch.wrapping_add(1);
        self.pending_deletions.clear();
        self.deletion_notice.active = false;
        self.deletion_notice.timer = None;
        self.deletion_notice.opening = false;
        self.deletion_notice.place = None;
        self.deletion_notice.presence = crate::ui_motion::Presence { alpha: 0., open: false };
        if let Some(handle) = self.deletion_notice.native.take() {
            let _ = handle.update(cx, |_, w, _| { native::hide(w); w.remove_window(); });
        }
    }

    pub(super) fn deleted_notice_surface(&self) -> AnyElement {
        let p = self.palette();
        let material = tokens::NeutralMaterial::new(p.night);
        let presence = self.deletion_notice.presence;
        let notice = div().id("notes-deleted-notice").h(px(NOTICE_HEIGHT)).px(px(12.))
            .relative()
            .flex().items_center().justify_center().gap(px(6.))
            .rounded(px(9.)).bg(material.control_edge())
            .shadow(vec![
                BoxShadow { inset: false, color: black().opacity(if p.night { 0.22 } else { 0.08 }),
                    offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.) },
                BoxShadow { inset: false, color: black().opacity(if p.night { 0.24 } else { 0.10 }),
                    offset: point(px(0.), px(2.)), blur_radius: px(7.), spread_radius: px(-2.) },
                BoxShadow { inset: false, color: p.green.opacity(if p.night { 0.14 } else { 0.10 }),
                    offset: point(px(0.), px(-1.)), blur_radius: px(6.), spread_radius: px(-2.) },
            ])
            .opacity(presence.alpha).text_size(px(11.)).line_height(px(16.))
            .text_color(p.primary_text())
            .child(div().absolute().inset(px(0.75)).rounded(px(8.25))
                .bg(material.settings_film()).border_1().border_color(material.rim().opacity(0.65)))
            .child(div().absolute().inset(px(1.5)).rounded(px(7.5))
                .bg(linear_gradient(180.,
                    linear_color_stop(p.green.opacity(if p.night { 0.11 } else { 0.08 }), 0.),
                    linear_color_stop(p.green.opacity(0.), 1.))))
            .child(div().size(px(4.)).rounded_full().bg(p.green))
            .child(self.language.text("笔记已删除", "Note deleted"));
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let notice = {
            use gpui_base::ElementExt as _;
            let bounds = self.chrome_bounds.clone();
            notice.on_prepaint(move |rect, _, _| { bounds.borrow_mut().insert("notes-deleted-notice", rect); })
        };
        notice.into_any_element()
    }

    pub(super) fn reconcile_deleted_notice(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.deletion_notice.presence.visible() || !self.visible {
            if let Some(handle) = self.deletion_notice.native.take() {
                let _ = handle.update(cx, |_, w, _| { native::hide(w); w.remove_window(); });
            }
            self.deletion_notice.place = None;
            return;
        }
        let Some((origin, _, scale)) = native::popup_space(w, cx) else { return; };
        let width = px(if self.language == Language::Chinese { 104. } else { 112. });
        let place = popup::Placement {
            bounds: Bounds::new(origin + point((w.viewport_size().width - width) / 2.,
                px(NOTICE_TOP)),
                size(width, px(NOTICE_HEIGHT))).dilate(px(NOTICE_SHADOW_INSET)), scale, travel: px(0.),
        };
        if let Some(handle) = self.deletion_notice.native {
            if self.deletion_notice.place != Some(place) {
                let _ = handle.update(cx, |_, popup, cx| native::place_popup(popup, place, cx));
                self.deletion_notice.place = Some(place);
            }
            return;
        }
        if self.deletion_notice.opening { return; }
        self.deletion_notice.opening = true;
        let epoch = self.deletion_notice.epoch;
        let owner = cx.weak_entity();
        w.defer(cx, move |parent, cx| {
            let Some(editor) = owner.upgrade() else { return; };
            if editor.read(cx).deletion_notice.epoch != epoch { return; }
            if !editor.read(cx).visible || !editor.read(cx).deletion_notice.presence.visible() {
                editor.update(cx, |v, _| v.deletion_notice.opening = false);
                return;
            }
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(place.bounds)), kind: WindowKind::PopUp,
                titlebar: None, show: false, focus: false, is_movable: false, is_resizable: false,
                is_minimizable: false, window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            };
            let observed_editor = editor.clone();
            let notice_owner = owner.clone();
            let opening = cx.open_window(options, move |popup, cx| {
                let view = cx.new(|cx| Notice { owner: notice_owner,
                    _changes: cx.observe(&observed_editor, |_, _, cx| cx.notify()) });
                cx.new(|cx| gpui_component::Root::new(view, popup, cx).bg(transparent_black()))
            });
            parent.spawn(cx, async move |cx| {
                let result = opening.await;
                let completed = cx.update(|parent, cx| {
                    let Some(editor) = owner.upgrade() else {
                        if let Ok(handle) = &result {
                            let _ = handle.update(cx, |_, popup, _| popup.remove_window());
                        }
                        return;
                    };
                    let current = editor.read(cx);
                    if current.deletion_notice.epoch != epoch {
                        if let Ok(handle) = &result {
                            let _ = handle.update(cx, |_, popup, _| popup.remove_window());
                        }
                        return;
                    }
                    let visible = current.visible && current.deletion_notice.presence.visible();
                    let show = current.show_native_windows();
                    editor.update(cx, |v, _| v.deletion_notice.opening = false);
                    if !visible {
                        if let Ok(handle) = &result {
                            let _ = handle.update(cx, |_, popup, _| popup.remove_window());
                        }
                        return;
                    }
                    if let Ok(handle) = &result {
                        editor.update(cx, |v, _| {
                            v.deletion_notice.native = Some((*handle).into());
                            v.deletion_notice.place = Some(place);
                        });
                        let _ = handle.update(cx, |_, popup, cx| {
                            native::place_popup(popup, place, cx);
                            native::configure_popup(parent, popup, true, false, cx);
                            native::retire_popup(popup);
                            if show { native::show_popup(popup, false); }
                        });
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
}
