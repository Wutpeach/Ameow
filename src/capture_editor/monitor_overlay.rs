use super::*;

#[derive(Default)]
pub(super) struct OverlayFollower {
    pub(super) prepared: bool,
    pub(super) requested: bool,
    revision: u64,
}

impl EditorOwner {
    pub(super) fn starting_display(
        &self,
        mapping: &[DisplayMapping],
        desktop: PixelRect,
        hidden: bool,
    ) -> Result<Option<u64>, String> {
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        if let Some(id) = self.fixture_starting_display {
            return Ok(Some(id));
        }
        if hidden {
            return Ok(None);
        }
        if mapping
            .iter()
            .any(|m| desktop.intersection(m.physical) != Some(m.physical))
        {
            return Err("Screenshot display geometry changed; retry capture".into());
        }
        let (x, y) = native::cursor_position()?;
        mapping
            .iter()
            .find(|display| display.physical.contains(x, y))
            .map(|display| Some(display.id))
            .ok_or_else(|| "Screenshot pointer display changed; retry capture".into())
    }
}

impl CaptureEditor {
    pub(super) fn watch_capture_displays(&mut self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        self._subscriptions.push(cx.observe_displays(move |_, cx| {
            let Some(view) = weak.upgrade() else { return };
            let editor = view.read(cx);
            if !editor.closed && editor.pin.is_none() {
                let _ = editor.handle.update(cx, |_, w, cx| {
                    view.update(cx, |v, cx| v.close(w, cx));
                });
            }
        }));
    }

    pub(super) fn update_followers(&self, rect: Option<Rect>, cx: &mut Context<Self>) {
        if !self.monitor_selection || self.overlay_follower.is_some() {
            return;
        }
        let current = cx.entity_id();
        for view in self
            .peers
            .borrow()
            .iter()
            .filter(|peer| peer.entity_id() != current)
            .filter_map(|peer| peer.upgrade())
        {
            let peer = view.read(cx);
            if peer.closed || peer.overlay_follower.is_none() {
                continue;
            }
            let rect = rect.filter(|rect| intersects(*rect, peer.view_rect));
            let preview = self
                .window_preview
                .filter(|(_, r)| intersects(*r, peer.view_rect));
            let _ = peer.handle.update(cx, |_, w, cx| {
                view.update(cx, |v, cx| {
                    v.window_preview = preview;
                    v.preview_selection(rect, w, cx);
                });
            });
        }
    }

    fn preview_selection(&mut self, rect: Option<Rect>, w: &mut Window, cx: &mut Context<Self>) {
        let follower = self.overlay_follower.as_mut().unwrap();
        let requested = rect.is_some() || self.window_preview.is_some();
        if !requested && !follower.requested {
            return;
        }
        self.doc.selection = rect.unwrap_or_default();
        if requested != follower.requested {
            follower.requested = requested;
            follower.revision += 1;
            if follower.prepared {
                if requested {
                    self.request_follower_frame(w, cx);
                } else {
                    self.overlay_opening = None;
                    if let Err(error) = native::cloak_overlay(w, true) {
                        eprintln!("Screenshot peer cloak failed: {error}");
                    }
                    self.queue_follower_visibility(w, cx, false);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn requests_follower_frame(&self, revision: u64) -> bool {
        !self.closed
            && self
                .overlay_follower
                .as_ref()
                .is_some_and(|follower| follower.requested && follower.revision == revision)
    }

    pub(super) fn request_follower_frame(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let revision = self.overlay_follower.as_ref().unwrap().revision;
        self.overlay_opening = Some(OverlayOpening {
            show: true,
            focus: false,
            revision: Some(revision),
        });
        self.queue_follower_visibility(w, cx, true);
    }

    fn queue_follower_visibility(&self, w: &mut Window, cx: &mut Context<Self>, show: bool) {
        let revision = self.overlay_follower.as_ref().unwrap().revision;
        // Native visibility changes can synchronously re-enter GPUI's window callbacks.
        cx.spawn_in(w, async move |this, cx| {
            let Ok(Ok(Some(hwnd))) = this.update_in(cx, |v, w, _| {
                (!v.closed
                    && v.overlay_follower.as_ref().is_some_and(|follower| {
                        follower.revision == revision && follower.requested == show
                    }))
                .then(|| native::hwnd(w))
                .transpose()
            }) else {
                return;
            };
            let result = if show {
                native::prime_overlay(hwnd)
            } else {
                native::park_overlay(hwnd)
            };
            if let Err(error) = result {
                let _ = this.update_in(cx, |v, w, cx| {
                    v.message = Some(error);
                    v.close(w, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn track_cross_screen_motion(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        canvas(
            |_, _, _| {},
            move |bounds, _, w, _| {
                w.on_mouse_event(move |event: &MouseMoveEvent, phase, w, cx| {
                    if phase == DispatchPhase::Capture
                        && event.pressed_button == Some(MouseButton::Left)
                        && !bounds.contains(&event.position)
                    {
                        let _ = view.update(cx, |editor, cx| {
                            if matches!(editor.drag, Some(Drag::Select { .. })) {
                                editor.pointer_move(event, w, cx);
                            }
                        });
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }
}

pub(super) fn physical_source_point(
    p: Point<Pixels>,
    dpi_scale: f32,
    origin: Rect,
    size: [u32; 2],
) -> ImagePoint {
    ImagePoint::new(
        (origin.x + (p.x.as_f32() * dpi_scale).round()).clamp(0., size[0] as f32),
        (origin.y + (p.y.as_f32() * dpi_scale).round()).clamp(0., size[1] as f32),
    )
}

#[::core::prelude::v1::test]
fn signed_mouse_coordinates_use_the_origin_dpi_across_the_seam() {
    let right = Rect {
        x: 2560.,
        y: 0.,
        width: 1920.,
        height: 1080.,
    };
    let left = Rect {
        x: 0.,
        y: 0.,
        width: 2560.,
        height: 1440.,
    };
    let from_right = physical_source_point(
        point(px(-241. / 1.25), px(299. / 1.25)),
        1.25,
        right,
        [4480, 1440],
    );
    let from_left = physical_source_point(
        point(px(2801. / 1.5), px(299. / 1.5)),
        1.5,
        left,
        [4480, 1440],
    );
    assert_eq!((from_right.x, from_right.y), (2319., 299.));
    assert_eq!((from_left.x, from_left.y), (2801., 299.));
}

fn intersects(a: Rect, b: Rect) -> bool {
    a.width >= 1.
        && a.height >= 1.
        && a.x < b.x + b.width
        && a.x + a.width > b.x
        && a.y < b.y + b.height
        && a.y + a.height > b.y
}
