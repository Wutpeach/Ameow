use super::*;
use crate::capture_annotation::swap_red_blue;
use gpui_component::input::{Input, InputState};

#[derive(Default)]
pub(in crate::recording_window) struct Overlay {
    window: Option<WindowHandle<Ink>>,
    opening: Option<Rc<()>>,
    rect: Option<CaptureRect>,
    interactive: bool,
}

struct Ink {
    owner: WeakEntity<RecordingWindow>,
    focus: FocusHandle,
    input: Entity<InputState>,
    text: Option<InkPoint>,
    patches: Vec<(Bounds<Pixels>, Arc<RenderImage>)>,
    rendered: Vec<Annotation>,
    basis: (u32, u32),
    interactive: bool,
}

pub(super) fn sync(v: &mut RecordingWindow, bar: &mut Window, cx: &mut Context<RecordingWindow>) {
    if let Err(error) = update(v, bar, cx) {
        v.live.drawing = false;
        v.notice = Some(error);
        close(&mut v.live.overlay, cx);
    }
}

pub(in crate::recording_window) fn close(overlay: &mut Overlay, cx: &mut App) {
    if let Some(handle) = overlay.window.take() {
        let _ = handle.update(cx, |_, w, _| w.remove_window());
    }
    *overlay = Overlay::default();
}

pub(in crate::recording_window) fn finish_text(
    v: &mut RecordingWindow,
    cx: &mut Context<RecordingWindow>,
) {
    let Some(handle) = v.live.overlay.window else {
        return;
    };
    let Ok(Some((pos, text, basis))) = handle.update(cx, |ink, _, cx| {
        let at = ink.text.take()?;
        let text = ink.input.read(cx).value().to_string();
        cx.notify();
        Some((at, text, ink.basis))
    }) else {
        return;
    };
    if !text.trim().is_empty() {
        let mut a = Annotation::new(Tool::Text, pos, v.live.style.clone());
        a.text = text;
        let at = v.ink_time();
        v.live.begin(a, at, basis);
        v.live.finish();
    }
}

fn update(
    v: &mut RecordingWindow,
    bar: &mut Window,
    cx: &mut Context<RecordingWindow>,
) -> Result<(), String> {
    let Some(anchor) = v.anchor.filter(|_| v.page == Page::Recording) else {
        close(&mut v.live.overlay, cx);
        return Ok(());
    };
    let active = v.live.drawing;
    if !active && v.live.overlay.interactive {
        finish_text(v, cx);
    }
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    let visible = !v.fixture_quiet;
    #[cfg(not(all(feature = "screen-tools-fixture", debug_assertions)))]
    let visible = true;
    let at = v.ink_time();
    let marks = v.live.visible(at, anchor.width, anchor.height);
    let overlay = &mut v.live.overlay;
    if !active && marks.is_empty() {
        close(overlay, cx);
        return Ok(());
    }
    let moved = overlay.rect != Some(anchor);
    let new = overlay.window.is_none();
    if new {
        if overlay.opening.is_some() {
            return Ok(());
        }
        let opening = Rc::new(());
        overlay.opening = Some(opening.clone());
        let owner = cx.entity().downgrade();
        let l = v.language;
        let (bounds, _) = placement::overlay_bounds(anchor)?;
        let opened = cx.open_window(
            WindowOptions {
                titlebar: None,
                focus: false,
                show: false,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_background: WindowBackgroundAppearance::Transparent,
                kind: WindowKind::PopUp,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                window_min_size: Some(size(px(1.), px(1.))),
                ..Default::default()
            },
            move |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    w.focus(&focus, cx);
                    let input = cx.new(|cx| {
                        InputState::new(w, cx)
                            .placeholder(l.text("输入标注文字", "Annotation text"))
                    });
                    Ink {
                        owner,
                        focus,
                        input,
                        text: None,
                        patches: Vec::new(),
                        rendered: Vec::new(),
                        basis: (anchor.width, anchor.height),
                        interactive: active,
                    }
                })
            },
        );
        cx.spawn_in(bar, async move |this, cx| {
            let result = opened.await;
            let handle = result.as_ref().ok().copied();
            let accepted = this
                .update_in(cx, |v, bar, cx| {
                    if !v
                        .live
                        .overlay
                        .opening
                        .as_ref()
                        .is_some_and(|pending| Rc::ptr_eq(pending, &opening))
                    {
                        return false;
                    }
                    v.live.overlay.opening = None;
                    match result {
                        Ok(handle) => {
                            if let Err(error) = handle
                                .update(cx, |_, w, _| exclude_control_from_capture(w))
                                .map_err(|error| error.to_string())
                                .and_then(|result| result)
                            {
                                v.live.drawing = false;
                                v.notice = Some(error);
                                cx.notify();
                                return false;
                            }
                            v.live.overlay.window = Some(handle);
                            v.live.overlay.interactive = !v.live.drawing;
                            sync(v, bar, cx);
                            if v.live.overlay.window == Some(handle) && visible {
                                if let Err(error) = handle
                                    .update(cx, |_, w, _| selection_visibility(w, true))
                                    .map_err(|error| error.to_string())
                                    .and_then(|result| result)
                                {
                                    v.notice = Some(error);
                                    close(&mut v.live.overlay, cx);
                                }
                            }
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            v.live.drawing = false;
                            v.notice = Some(error.to_string());
                            cx.notify();
                            false
                        }
                    }
                })
                .unwrap_or(false);
            if !accepted && let Some(handle) = handle {
                let _ = handle.update(cx, |_, w, _| w.remove_window());
            }
        })
        .detach();
        return Ok(());
    }
    let change = overlay.interactive != active;
    let handle = overlay.window.unwrap();
    handle
        .update(cx, |ink, w, cx| -> Result<(), String> {
            if new {
                exclude_control_from_capture(w)?;
            }
            if moved {
                let (bounds, scale) = placement::overlay_bounds(anchor)?;
                placement::place(w, bounds, scale, cx)?;
                ink.basis = (anchor.width, anchor.height);
                ink.rendered.clear();
            }
            if moved || change || new {
                ink.interactive = active;
                set_input(w, bar, active)?;
                if new && visible {
                    selection_visibility(w, true)?;
                }
                cx.notify();
            }
            #[cfg(windows)]
            if active && visible {
                use windows::Win32::UI::WindowsAndMessaging::*;
                let hwnd = native_handle(w)?;
                let controller = native_handle(bar)?;
                // Activating the full-screen input layer can raise it over the stop button.
                unsafe {
                    if GetForegroundWindow() == hwnd
                        && GetWindow(hwnd, GW_HWNDPREV).ok() != Some(controller)
                    {
                        SetWindowPos(
                            controller,
                            Some(HWND_TOPMOST),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                        )
                        .map_err(|e| e.to_string())?;
                    }
                }
            }
            if ink.rendered != marks || moved || marks.iter().any(|m| m.tool == Tool::Mosaic) {
                ink.refresh(marks, v.session.as_deref(), w, cx)?;
            }
            Ok(())
        })
        .map_err(|e| e.to_string())??;
    overlay.rect = Some(anchor);
    overlay.interactive = active;
    Ok(())
}

#[cfg(windows)]
fn set_input(w: &Window, bar: &Window, active: bool) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let hwnd = native_handle(w)?;
    let bar = native_handle(bar)?;
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let passive = (WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED).0;
        let style = if active { ex & !passive } else { ex | passive };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (style | WS_EX_TOOLWINDOW.0) as isize);
        if !active {
            SetLayeredWindowAttributes(
                hwnd,
                windows::Win32::Foundation::COLORREF(0),
                255,
                LWA_ALPHA,
            )
            .map_err(|e| e.to_string())?;
        }
        SetWindowPos(
            hwnd,
            Some(bar),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
#[cfg(target_os = "macos")]
fn set_input(w: &Window, bar: &Window, active: bool) -> Result<(), String> {
    let panel = crate::native::handle(w)
        .window()
        .ok_or("Annotation overlay unavailable")?;
    panel.setIgnoresMouseEvents(!active);
    panel.setHasShadow(false);
    panel.setHidesOnDeactivate(false);
    panel.setLevel(3);
    if let Some(bar) = crate::native::handle(bar).window() {
        bar.setLevel(4);
    }
    Ok(())
}

impl Ink {
    fn refresh(
        &mut self,
        marks: Vec<Annotation>,
        session: Option<&RecordingSession>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (width, height) = self.basis;
        let screen = w.viewport_size();
        let sx = screen.width.as_f32() / width as f32;
        let sy = screen.height.as_f32() / height as f32;
        let mut next = Vec::new();
        for a in &marks {
            let patch = if a.tool == Tool::Mosaic {
                session
                    .and_then(|s| {
                        s.with_latest_frame(|fw, fh, bytes| {
                            let mut a = a.clone();
                            let scale = (fw as f32 / width as f32).min(fh as f32 / height as f32);
                            for p in &mut a.points {
                                p.x *= fw as f32 / width as f32;
                                p.y *= fh as f32 / height as f32;
                            }
                            a.style.mosaic_size =
                                ((a.style.mosaic_size as f32 * scale).round() as u32).clamp(2, 256);
                            a.style.brush_size =
                                ((a.style.brush_size as f32 * scale).round() as u32).clamp(1, 512);
                            a.preview_patch(bytes, fw, fh, InkPoint::default())
                                .map(|patch| {
                                    patch.map(|(p, image)| {
                                        (
                                            p,
                                            image,
                                            screen.width.as_f32() / fw as f32,
                                            screen.height.as_f32() / fh as f32,
                                        )
                                    })
                                })
                        })
                    })
                    .transpose()?
                    .flatten()
            } else {
                let bounds = a.style_bounds()?.clipped(width, height);
                let origin = InkPoint::new(bounds.x.floor(), bounds.y.floor());
                let pw = ((bounds.x + bounds.width).ceil() - origin.x) as u32;
                let ph = ((bounds.y + bounds.height).ceil() - origin.y) as u32;
                if pw == 0 || ph == 0 {
                    continue;
                }
                let len = ameow_next::screen_capture::PixelImage::byte_len(pw, ph)?;
                a.preview_patch(&vec![0; len], pw, ph, origin)?
                    .map(|(p, image)| {
                        (InkPoint::new(origin.x + p.x, origin.y + p.y), image, sx, sy)
                    })
            };
            if let Some((point_px, mut image, xscale, yscale)) = patch {
                swap_red_blue(&mut image.rgba);
                let rect = Bounds::new(
                    point(px(point_px.x * xscale), px(point_px.y * yscale)),
                    size(
                        px(image.width as f32 * xscale),
                        px(image.height as f32 * yscale),
                    ),
                );
                let buffer = image::RgbaImage::from_raw(image.width, image.height, image.rgba)
                    .ok_or("Invalid ink patch")?;
                next.push((
                    rect,
                    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])),
                ));
            }
        }
        for (_, old) in std::mem::replace(&mut self.patches, next) {
            let _ = w.drop_image(old);
        }
        self.rendered = marks;
        cx.notify();
        Ok(())
    }
    fn coord(&self, p: Point<Pixels>, w: &Window) -> InkPoint {
        let s = w.viewport_size();
        InkPoint::new(
            (p.x.as_f32() / s.width.as_f32().max(1.)).clamp(0., 1.) * self.basis.0 as f32,
            (p.y.as_f32() / s.height.as_f32().max(1.)).clamp(0., 1.) * self.basis.1 as f32,
        )
    }
    fn down(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !self.interactive {
            return;
        }
        if self.text.is_some() {
            self.commit_text(w, cx);
            return;
        }
        let pos = self.coord(e.position, w);
        let basis = self.basis;
        let text = self
            .owner
            .update(cx, |v, cx| {
                if !v.live.drawing || v.page != Page::Recording {
                    return false;
                }
                v.live.finish();
                if v.live.tool == Tool::Text {
                    return true;
                }
                let at = v.ink_time();
                let mut a = Annotation::new(v.live.tool, pos, v.live.style.clone());
                if a.tool == Tool::Number {
                    a.number = v
                        .live
                        .visible(at, basis.0, basis.1)
                        .iter()
                        .filter(|a| a.tool == Tool::Number)
                        .count() as u32
                        + 1;
                }
                v.live.begin(a, at, basis);
                if v.live.tool == Tool::Number {
                    v.live.finish();
                }
                cx.notify();
                false
            })
            .unwrap_or(false);
        if text {
            self.text = Some(pos);
            self.input.update(cx, |i, cx| i.set_value("", w, cx));
            w.focus(&self.input.read(cx).focus_handle(cx), cx);
        } else {
            w.focus(&self.focus, cx);
        }
        self.repaint(w, cx);
    }
    fn repaint(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(owner) = self.owner.upgrade() {
            let v = owner.read(cx);
            let marks = v.live.visible(v.ink_time(), self.basis.0, self.basis.1);
            let session = v.session.clone();
            if let Err(error) = self.refresh(marks, session.as_deref(), w, cx) {
                owner.update(cx, |v, cx| {
                    v.notice = Some(error);
                    cx.notify();
                });
            }
        }
    }
    fn commit_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(pos) = self.text.take() else { return };
        let text = self.input.read(cx).value().to_string();
        if !text.trim().is_empty() {
            let _ = self.owner.update(cx, |v, cx| {
                let mut a = Annotation::new(Tool::Text, pos, v.live.style.clone());
                a.text = text;
                let at = v.ink_time();
                v.live.begin(a, at, self.basis);
                v.live.finish();
                cx.notify();
            });
        }
        w.focus(&self.focus, cx);
        self.repaint(w, cx);
    }
    fn drag(&mut self, p: Point<Pixels>, end: bool, w: &mut Window, cx: &mut Context<Self>) {
        let pos = self.coord(p, w);
        if self
            .owner
            .update(cx, |v, _| {
                if v.live.draft.is_none() {
                    return false;
                }
                v.live.point(v.ink_time(), pos, self.basis);
                if end {
                    v.live.finish();
                }
                true
            })
            .unwrap_or(false)
        {
            self.repaint(w, cx);
        }
    }
    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.text.is_some() {
            if self
                .input
                .update(cx, |i, cx| i.marked_text_range(w, cx).is_some())
            {
                return;
            }
            match event.keystroke.key.as_str() {
                "escape" => {
                    self.text = None;
                    w.focus(&self.focus, cx);
                    cx.notify();
                }
                "enter" => self.commit_text(w, cx),
                _ => return,
            }
            cx.stop_propagation();
        } else if self
            .owner
            .update(cx, |v, cx| v.live_key(event, w, cx))
            .unwrap_or(false)
        {
            cx.stop_propagation();
            self.repaint(w, cx);
        }
    }
}
impl Render for Ink {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = w.viewport_size();
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus)
            .when(self.interactive, |s| {
                s.bg(rgba(0x00000001)).cursor(CursorStyle::Crosshair)
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::down))
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, w, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    v.drag(e.position, false, w, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, e: &MouseUpEvent, w, cx| v.drag(e.position, true, w, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, e: &MouseUpEvent, w, cx| v.drag(e.position, true, w, cx)),
            )
            .capture_key_down(cx.listener(Self::key))
            .children(self.patches.iter().map(|(r, im)| {
                img(im.clone())
                    .absolute()
                    .left(r.left())
                    .top(r.top())
                    .w(r.size.width)
                    .h(r.size.height)
            }))
            .when_some(self.text, |s, p| {
                s.child(
                    div()
                        .absolute()
                        .left(px((p.x / self.basis.0 as f32 * screen.width.as_f32())
                            .min((screen.width.as_f32() - 240.).max(0.))))
                        .top(px((p.y / self.basis.1 as f32 * screen.height.as_f32())
                            .min((screen.height.as_f32() - 40.).max(0.))))
                        .w(px(240.).min(screen.width))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(Input::new(&self.input)),
                )
            })
    }
}

#[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
pub(in crate::recording_window) fn fixture_text(view: &Entity<RecordingWindow>, cx: &mut App) {
    let handle = view.read(cx).live.overlay.window.unwrap();
    handle
        .update(cx, |ink, w, cx| {
            ink.text = Some(InkPoint::new(40., 80.));
            ink.input
                .update(cx, |input, cx| input.set_value("annotation", w, cx));
        })
        .unwrap();
}

#[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
pub(in crate::recording_window) fn verify(
    view: &Entity<RecordingWindow>,
    cx: &mut App,
    output: &std::path::Path,
    draw: bool,
) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let handle = view
        .read(cx)
        .live
        .overlay
        .window
        .expect("native annotation overlay");
    AnyWindowHandle::from(handle)
        .update(cx, |_, w, cx| {
            assert!(!w.is_visible());
            let hwnd = native_handle(w).unwrap();
            let mut affinity = 0;
            unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) }.unwrap();
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
            let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
            assert_eq!(style & WS_EX_TRANSPARENT.0 == 0, draw);
            if draw {
                let _ = w.draw(cx);
                let size = w.viewport_size();
                fixture::pointer(
                    w,
                    cx,
                    point(size.width * 0.11, size.height * 0.19),
                    point(size.width * 0.47, size.height * 0.57),
                );
                fixture::raster(w, cx, output, "ink-layer");
            }
        })
        .unwrap();
    assert!(
        !view
            .read(cx)
            .live
            .visible(Duration::MAX, 640, 360)
            .is_empty()
    );
}
