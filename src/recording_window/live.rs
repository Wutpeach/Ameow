use super::*;
use crate::capture_annotation::{Annotation, Point as InkPoint, Style, Tool};
use gpui_base::ElementExt as _;
use std::cell::OnceCell;
use std::sync::Mutex;

pub(super) mod overlay;
mod timeline;

const COLORS: [[u8; 4]; 8] = [
    [240, 77, 71, 255],
    [251, 150, 55, 255],
    [255, 204, 50, 255],
    [37, 174, 115, 255],
    [19, 134, 255, 255],
    [136, 91, 223, 255],
    [32, 37, 46, 255],
    [255, 255, 255, 255],
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    More,
    Ink,
}

pub(super) struct LiveState {
    pub(super) overlay: overlay::Overlay,
    pub(super) drawing: bool,
    pub(super) tool: Tool,
    pub(super) style: Style,
    timeline: Arc<Mutex<timeline::Timeline>>,
    pub(super) draft: Option<usize>,
    installed: Option<Arc<RecordingSession>>,
    mini: bool,
    menu: Option<Menu>,
    color: usize,
    width_focus: OnceCell<FocusHandle>,
    pub(super) width_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(super) width_rail_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    width_drag: bool,
    _width_lifecycle: Option<(Subscription, Subscription)>,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) control_bounds: Cell<Option<Bounds<Pixels>>>,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) palette_bounds: Cell<Option<Bounds<Pixels>>>,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) stop_bounds: Cell<Option<Bounds<Pixels>>>,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) color_bounds: [Cell<Option<Bounds<Pixels>>>; 8],
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) stop_clicks: Cell<usize>,
}

impl Default for LiveState {
    fn default() -> Self {
        let style = Style {
            color: COLORS[0],
            width: 4.,
            font_size: 28.,
            ..Style::default()
        };
        Self {
            overlay: Default::default(),
            drawing: false,
            tool: Tool::Arrow,
            style,
            timeline: Arc::new(Mutex::new(timeline::Timeline::default())),
            draft: None,
            installed: None,
            mini: false,
            menu: None,
            color: 0,
            width_focus: OnceCell::new(),
            width_bounds: Rc::default(),
            width_rail_bounds: Rc::default(),
            width_drag: false,
            _width_lifecycle: None,
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            control_bounds: Cell::new(None),
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            palette_bounds: Cell::new(None),
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            stop_bounds: Cell::new(None),
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            color_bounds: Default::default(),
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            stop_clicks: Cell::new(0),
        }
    }
}

impl LiveState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<RecordingWindow>) -> Self {
        let activation = cx.observe_window_activation(window, |v, window, _| {
            if !window.is_window_active() {
                v.live.width_drag = false;
            }
        });
        let visibility =
            cx.observe_window_visibility(window, |v, _, _, _| v.live.width_drag = false);
        Self {
            _width_lifecycle: Some((activation, visibility)),
            ..Self::default()
        }
    }

    pub(super) fn cancel_width_drag(&mut self) {
        self.width_drag = false;
    }

    /// Points and basis are relative physical pixels in the current capture rectangle.
    pub(super) fn begin(
        &mut self,
        mut annotation: Annotation,
        at: Duration,
        basis: (u32, u32),
    ) -> usize {
        match annotation.tool {
            Tool::Mosaic => {
                annotation.style.mosaic_size =
                    (annotation.style.width * 3.).round().clamp(2., 256.) as u32
            }
            Tool::Text | Tool::Number => {
                annotation.style.font_size = (annotation.style.width * 2. + 18.).clamp(4., 512.)
            }
            _ => {}
        }
        let id = self
            .timeline
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .begin(annotation, at, basis);
        self.draft = Some(id);
        id
    }

    pub(super) fn point(&mut self, at: Duration, point: InkPoint, basis: (u32, u32)) {
        if let Some(id) = self.draft {
            self.timeline
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .point(id, at, point, basis);
        }
    }

    pub(super) fn finish(&mut self) {
        self.cancel_width_drag();
        if let Some(id) = self.draft.take() {
            self.timeline
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .finish(id);
        }
    }

    pub(super) fn visible(&self, at: Duration, width: u32, height: u32) -> Vec<Annotation> {
        self.timeline
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .visible(at, width, height)
    }
}

fn live_time(value: Duration) -> String {
    let n = value.as_secs();
    if n >= 3600 {
        format!("{:02}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60)
    } else {
        format!("{:02}:{:02}", n / 60, n % 60)
    }
}

impl RecordingWindow {
    pub(super) fn restore_live_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let palette_visible =
            self.page == Page::Recording && self.live.drawing && self.live.menu == Some(Menu::Ink);
        if !palette_visible
            && self
                .live
                .width_focus
                .get()
                .is_some_and(|focus| focus.is_focused(window))
        {
            window.focus(&self.focus, cx);
        }
    }

    fn ink_time(&self) -> Duration {
        self.session
            .as_ref()
            .map(|s| s.snapshot().elapsed)
            .unwrap_or_default()
    }

    pub(super) fn ink_undo(&mut self, clear: bool, cx: &mut Context<Self>) {
        self.live.finish();
        let at = self.ink_time();
        let mut timeline = self.live.timeline.lock().unwrap_or_else(|e| e.into_inner());
        if clear {
            timeline.clear(at)
        } else {
            timeline.undo(at)
        }
        drop(timeline);
        cx.notify();
    }

    fn live_button(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        active: bool,
        enabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = Palette::new(self.night);
        let m = tokens::NeutralMaterial::new(self.night);
        let button = gpui_base::Button::new(id)
            .accessibility_label(label)
            .disabled(!enabled)
            .size(px(30.))
            .flex_none()
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .opacity(if enabled { 1. } else { 0.45 })
            .when(active, |s| {
                s.bg(p.blue.opacity(if self.night { 0.22 } else { 0.11 }))
            })
            .when(id == "live-stop", |s| {
                s.child(div().size(px(13.)).rounded(px(3.)).bg(p.red))
            })
            .when(id == "live-ink", |s| {
                let c = self.live.style.color;
                s.child(
                    div()
                        .size(px(14.))
                        .rounded_full()
                        .border_1()
                        .border_color(m.control_edge())
                        .bg(rgb((u32::from(c[0]) << 16)
                            | (u32::from(c[1]) << 8)
                            | u32::from(c[2]))),
                )
                .child(
                    svg()
                        .path("icons/chevron-down.svg")
                        .size(px(9.))
                        .text_color(p.neutral),
                )
            })
            .when(id == "live-number", |s| {
                s.child(
                    div()
                        .size(px(15.))
                        .rounded_full()
                        .border_1()
                        .border_color(if active { p.blue } else { p.primary_text() })
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(10.))
                        .text_color(if active { p.blue } else { p.primary_text() })
                        .child("1"),
                )
            })
            .when(
                id != "live-stop" && id != "live-ink" && id != "live-number",
                |s| {
                    s.child(svg().path(icon).size(px(16.)).text_color(if active {
                        p.blue
                    } else {
                        p.primary_text()
                    }))
                },
            )
            .when(enabled, |s| {
                s.cursor_pointer()
                    .hover(move |s| s.bg(m.control_hover()))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.live.cancel_width_drag();
                        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
                        if id == "live-stop" {
                            v.live.stop_clicks.set(v.live.stop_clicks.get() + 1);
                        }
                        action(v, w, cx);
                    }))
            });
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        let button = if id == "live-stop" {
            let view = cx.entity();
            button
                .on_prepaint(move |bounds, _, cx| view.read(cx).live.stop_bounds.set(Some(bounds)))
        } else {
            button
        };
        button.into_any_element()
    }

    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) fn fixture_live_state(&mut self, state: &str) {
        self.live.cancel_width_drag();
        self.live.drawing = matches!(state, "live-tools" | "live-colors");
        self.live.mini = matches!(
            state,
            "live-compact" | "live-compact-unavailable" | "live-compact-notice"
        );
        self.live.menu = match state {
            "live-colors" => Some(Menu::Ink),
            "live-more" => Some(Menu::More),
            _ => None,
        };
        self.snapshot.as_mut().unwrap().phase = if state == "live-paused" {
            RecordingPhase::Paused
        } else {
            RecordingPhase::Recording
        };
    }
    pub(super) fn live_size(&self) -> Size<Pixels> {
        let width = if self.live.mini && !self.live.drawing {
            258.
        } else {
            336.
        };
        let height = 44.
            + if self.live.drawing { 42. } else { 0. }
            + match self.live.menu {
                Some(Menu::More) => 72.,
                Some(Menu::Ink) => 42.,
                None => 0.,
            };
        size(px(width), px(height))
    }

    pub(super) fn live_key(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.is_held || self.page != Page::Recording {
            return false;
        }
        let key = event.keystroke.key.to_ascii_lowercase();
        let mods = event.keystroke.modifiers;
        if (mods.control || mods.platform) && !mods.alt && key == "z" && self.live.drawing {
            self.ink_undo(false, cx);
            return true;
        }
        if mods.control || mods.platform || mods.alt {
            return false;
        }
        self.live.cancel_width_drag();
        match key.as_str() {
            "escape" if self.live.menu.is_some() => self.live.menu = None,
            "escape" if self.live.drawing => {
                self.live.finish();
                self.live.drawing = false;
            }
            "space" => self.toggle_recording_pause(cx),
            "q" | "w" | "e" | "r" | "a" | "s" => {
                self.live.finish();
                self.live.tool = match key.as_str() {
                    "q" => Tool::Arrow,
                    "w" => Tool::RegionOutline,
                    "e" => Tool::Pen,
                    "r" => Tool::Mosaic,
                    "a" => Tool::Text,
                    _ => Tool::Number,
                };
                self.live.drawing = true;
                self.live.mini = false;
                self.live.menu = None;
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn live_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active()
            || !window.is_visible()
            || self.live.menu != Some(Menu::Ink)
            || !self.live.drawing
        {
            self.live.cancel_width_drag();
        }
        if self.page == Page::Recording {
            if self.live.drawing
                && let Some(session) = self.session.clone()
            {
                if !self
                    .live
                    .installed
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &session))
                {
                    if let Some(old) = self.live.installed.take() {
                        old.clear_frame_painter();
                    }
                    self.live.timeline = Arc::new(Mutex::new(timeline::Timeline::default()));
                    self.live.draft = None;
                    self.live.mini = false;
                    timeline::install_painter(&session, self.live.timeline.clone());
                    self.live.installed = Some(session);
                }
            }
        } else {
            self.live.finish();
            self.live.drawing = false;
            self.live.menu = None;
            if self.page != Page::Settling {
                if let Some(session) = self.live.installed.take() {
                    session.clear_frame_painter();
                }
            }
        }
        overlay::sync(self, window, cx);
    }

    fn set_ink_width(&mut self, value: f32, cx: &mut Context<Self>) {
        self.live.style.width = value.round().clamp(1., 12.);
        cx.notify();
    }

    fn ink_width_at(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if let Some(bounds) = self.live.width_rail_bounds.get() {
            let start = bounds.left().as_f32();
            let width = bounds.size.width.as_f32().max(1.);
            self.set_ink_width(1. + 11. * ((x.as_f32() - start) / width).clamp(0., 1.), cx);
        }
    }

    fn ink_width_slider(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::new(self.night);
        let focus = self
            .live
            .width_focus
            .get_or_init(|| cx.focus_handle())
            .clone();
        let ratio = (self.live.style.width - 1.) / 11.;
        let bounds = self.live.width_bounds.clone();
        let rail_bounds = self.live.width_rail_bounds.clone();
        let increase = cx.weak_entity();
        let decrease = cx.weak_entity();
        let movement = cx.weak_entity();
        let release = cx.weak_entity();
        div()
            .id("live-width-slider")
            .role(Role::Slider)
            .aria_label(self.language.text("标注粗细", "Annotation width"))
            .aria_numeric_value(self.live.style.width as f64)
            .aria_min_numeric_value(1.)
            .aria_max_numeric_value(12.)
            .aria_numeric_value_step(1.)
            .track_focus(&focus)
            .relative()
            .w(px(64.))
            .h(px(26.))
            .flex_none()
            .rounded(px(6.))
            .border_1()
            .border_color(transparent_black())
            .focus_visible(move |s| s.border_color(p.blue))
            .cursor_pointer()
            .on_a11y_action(AccessibleAction::Increment, move |_, _, cx| {
                let _ = increase.update(cx, |v, cx| v.set_ink_width(v.live.style.width + 1., cx));
            })
            .on_a11y_action(AccessibleAction::Decrement, move |_, _, cx| {
                let _ = decrease.update(cx, |v, cx| v.set_ink_width(v.live.style.width - 1., cx));
            })
            .on_prepaint(move |rect, _, _| bounds.set(Some(rect.dilate(px(1.)))))
            .child(
                div()
                    .absolute()
                    .left(px(6.5))
                    .right(px(6.5))
                    .top(px(10.))
                    .h(px(4.))
                    .rounded_full()
                    .bg(p.control_border())
                    .on_prepaint(move |rect, _, _| rail_bounds.set(Some(rect)))
                    .child(div().w(relative(ratio)).h_full().rounded_full().bg(p.blue))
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
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let movement = movement.clone();
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                            if phase.bubble() {
                                let _ = movement.update(cx, |v, cx| {
                                    if v.live.width_drag {
                                        if e.pressed_button == Some(MouseButton::Left) {
                                            v.ink_width_at(e.position.x, cx);
                                        } else {
                                            v.live.width_drag = false;
                                        }
                                    }
                                });
                            }
                        });
                        let release = release.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase.bubble() {
                                let _ = release.update(cx, |v, _| v.live.width_drag = false);
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                    w.focus(&focus, cx);
                    v.live.width_drag = true;
                    v.ink_width_at(e.position.x, cx);
                    cx.stop_propagation();
                }),
            )
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, cx| {
                let value = match e.keystroke.key.as_str() {
                    "left" | "down" => v.live.style.width - 1.,
                    "right" | "up" => v.live.style.width + 1.,
                    "home" => 1.,
                    "end" => 12.,
                    _ => return,
                };
                v.set_ink_width(value, cx);
                cx.stop_propagation();
            }))
            .into_any_element()
    }

    pub(super) fn controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.language;
        let p = Palette::new(self.night);
        let m = tokens::NeutralMaterial::new(self.night);
        let enabled = self.page == Page::Recording;
        let paused = self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.phase == RecordingPhase::Paused);
        let elapsed = self
            .snapshot
            .as_ref()
            .map(|s| s.elapsed)
            .unwrap_or_default();
        let settling = self.page == Page::Settling;
        let starting = !settling
            && self
                .snapshot
                .as_ref()
                .is_some_and(|s| s.phase == RecordingPhase::Starting);
        let dot = if paused || settling || starting {
            p.neutral
        } else {
            p.red
        };
        let status = if settling {
            l.text("正在结束…", "Finishing…").to_owned()
        } else if starting {
            l.text("正在启动…", "Starting…").to_owned()
        } else if paused {
            format!("{} {}", live_time(elapsed), l.text("已暂停", "Paused"))
        } else {
            live_time(elapsed)
        };
        let warning = self.notice.as_ref().map(|text| {
            let target_lost = text.contains("目标") && text.contains("不可见")
                || text == "Recording target is no longer visible";
            let summary = if target_lost {
                l.text("目标不可见", "Target hidden")
            } else {
                l.text("录制异常", "Recording issue")
            };
            (summary, format!("{text} · {status}"))
        });
        let mut status_region = div()
            .id("live-status")
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(4.));
        if let Some((summary, detail)) = warning {
            status_region = status_region
                .aria_label(detail.clone())
                .tooltip(move |_, cx| {
                    cx.new(|_| crate::settings_window::HelpTooltip {
                        text: detail.clone(),
                        night: p.night,
                    })
                    .into()
                })
                .child(
                    svg()
                        .path("icons/circle-alert.svg")
                        .size(px(14.))
                        .flex_none()
                        .text_color(p.orange),
                )
                .child(div().text_size(px(12.)).flex_none().child(summary))
                .child(
                    div()
                        .text_size(px(11.))
                        .flex_none()
                        .text_color(p.neutral)
                        .child(live_time(elapsed)),
                );
        } else {
            status_region = status_region
                .child(div().size(px(6.)).flex_none().rounded_full().bg(dot))
                .child(div().text_size(px(11.)).child(status));
        }
        let bar = div()
            .id("live-control-bar")
            .h(px(40.))
            .flex_none()
            .px(px(5.))
            .flex()
            .items_center()
            .gap(px(2.))
            .rounded(px(10.))
            .border_1()
            .border_color(m.control_edge())
            .bg(m.menu_fill())
            .child(
                div()
                    .w(px(18.))
                    .flex_none()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.neutral)
                    .child(
                        svg()
                            .path("icons/grip-vertical.svg")
                            .size(px(15.))
                            .text_color(p.neutral),
                    ),
            )
            .child(status_region)
            .when(!self.live.mini, |s| {
                let sound = matches!(
                    self.snapshot.as_ref().map(|s| &s.system_audio),
                    Some(
                        SystemAudioStatus::Starting
                            | SystemAudioStatus::Capturing
                            | SystemAudioStatus::Captured
                    )
                ) || (self.snapshot.is_none() && self.audio);
                let audio_status = match self.snapshot.as_ref().map(|s| &s.system_audio) {
                    Some(SystemAudioStatus::Starting) => {
                        l.text("系统声音准备中", "Starting system audio").to_owned()
                    }
                    Some(SystemAudioStatus::Capturing | SystemAudioStatus::Captured) => {
                        l.text("系统声音已开启", "System audio on").to_owned()
                    }
                    Some(SystemAudioStatus::Unavailable(reason)) => format!(
                        "{} · {reason}",
                        l.text("系统声音不可用", "System audio unavailable")
                    ),
                    None if self.audio => {
                        l.text("系统声音准备中", "Starting system audio").to_owned()
                    }
                    _ => l.text("系统声音已关闭", "System audio off").to_owned(),
                };
                let failed = matches!(
                    self.snapshot.as_ref().map(|s| &s.system_audio),
                    Some(SystemAudioStatus::Unavailable(_))
                );
                s.when(self.notice.is_none(), |s| {
                    s.child(
                        div()
                            .id("live-audio-status")
                            .aria_label(audio_status)
                            .w(px(30.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(if sound {
                                        "icons/volume-2.svg"
                                    } else {
                                        "icons/volume-x.svg"
                                    })
                                    .size(px(16.))
                                    .text_color(if failed { p.red } else { p.neutral }),
                            ),
                    )
                })
                .child(self.live_button(
                    "live-draw",
                    "icons/pencil.svg",
                    l.text("实时标注", "Live annotation"),
                    self.live.drawing,
                    enabled,
                    cx,
                    |v, _, cx| {
                        v.live.finish();
                        v.live.drawing = !v.live.drawing;
                        v.live.menu = None;
                        cx.notify();
                    },
                ))
            })
            .child(self.live_button(
                "live-pause",
                if paused {
                    "icons/play.svg"
                } else {
                    "icons/pause.svg"
                },
                if paused {
                    l.text("继续", "Resume")
                } else {
                    l.text("暂停", "Pause")
                },
                false,
                enabled,
                cx,
                |v, _, cx| v.toggle_recording_pause(cx),
            ))
            .child(self.live_button(
                "live-stop",
                "icons/square.svg",
                if self.quick {
                    l.text("停止并保存 MP4", "Stop and save MP4")
                } else {
                    l.text("停止并回放", "Stop and review")
                },
                false,
                enabled,
                cx,
                |v, _, cx| v.stop(cx),
            ))
            .when(!self.live.mini || self.notice.is_none(), |s| {
                s.child(self.live_button(
                    "live-more",
                    "icons/ellipsis.svg",
                    l.text("更多操作", "More actions"),
                    self.live.menu == Some(Menu::More),
                    enabled,
                    cx,
                    |v, _, cx| {
                        v.live.menu = if v.live.menu == Some(Menu::More) {
                            None
                        } else {
                            Some(Menu::More)
                        };
                        cx.notify();
                    },
                ))
            });
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        let bar = {
            let view = cx.entity();
            bar.on_prepaint(move |bounds, _, cx| {
                view.read(cx)
                    .live
                    .control_bounds
                    .set(Some(bounds.dilate(px(1.))))
            })
        };
        let mut root = div().size_full().flex().flex_col().gap(px(2.)).child(bar);
        if self.live.drawing {
            let specs = [
                (
                    "live-arrow",
                    "icons/arrow-up-right.svg",
                    l.text("箭头 Q", "Arrow Q"),
                    Tool::Arrow,
                ),
                (
                    "live-rect",
                    "icons/sheet-square.svg",
                    l.text("形状 W", "Shape W"),
                    Tool::RegionOutline,
                ),
                (
                    "live-pen",
                    "icons/pencil.svg",
                    l.text("画笔 E", "Pen E"),
                    Tool::Pen,
                ),
                (
                    "live-mosaic",
                    "icons/blocks.svg",
                    l.text("马赛克 R", "Mosaic R"),
                    Tool::Mosaic,
                ),
                (
                    "live-text",
                    "icons/type.svg",
                    l.text("文字 A", "Text A"),
                    Tool::Text,
                ),
                (
                    "live-number",
                    "icons/sheet-circle.svg",
                    l.text("序号 S", "Number S"),
                    Tool::Number,
                ),
            ];
            let mut row = div()
                .id("live-ink-controls")
                .overflow_x_scroll()
                .h(px(40.))
                .px(px(5.))
                .flex()
                .items_center()
                .gap(px(1.))
                .rounded(px(10.))
                .border_1()
                .border_color(m.control_edge())
                .bg(m.menu_fill());
            for (id, icon, label, tool) in specs {
                row = row.child(self.live_button(
                    id,
                    icon,
                    label,
                    self.live.tool == tool,
                    enabled,
                    cx,
                    move |v, _, cx| {
                        v.live.finish();
                        v.live.tool = tool;
                        v.live.menu = None;
                        cx.notify();
                    },
                ));
            }
            row = row
                .child(self.live_button(
                    "live-ink",
                    "icons/sliders-horizontal.svg",
                    l.text("颜色与粗细", "Color and width"),
                    self.live.menu == Some(Menu::Ink),
                    enabled,
                    cx,
                    |v, _, cx| {
                        v.live.menu = if v.live.menu == Some(Menu::Ink) {
                            None
                        } else {
                            Some(Menu::Ink)
                        };
                        cx.notify();
                    },
                ))
                .child(self.live_button(
                    "live-undo",
                    "icons/rotate-ccw.svg",
                    l.text("撤销上一条标注", "Undo annotation"),
                    false,
                    enabled,
                    cx,
                    |v, _, cx| v.ink_undo(false, cx),
                ))
                .child(self.live_button(
                    "live-clear",
                    "icons/trash.svg",
                    l.text("清空当前标注", "Clear annotations"),
                    false,
                    enabled,
                    cx,
                    |v, _, cx| v.ink_undo(true, cx),
                ))
                .child(self.live_button(
                    "live-close-ink",
                    "icons/x.svg",
                    l.text("收起标注", "Close annotation"),
                    false,
                    enabled,
                    cx,
                    |v, _, cx| {
                        v.live.finish();
                        v.live.drawing = false;
                        v.live.menu = None;
                        cx.notify();
                    },
                ));
            root = root.child(row);
        }
        if self.live.menu == Some(Menu::More) {
            let detail = match self.snapshot.as_ref().map(|s| &s.system_audio) {
                Some(SystemAudioStatus::Unavailable(reason)) => format!(
                    "{} · {reason}",
                    l.text("系统声音不可用", "System audio unavailable")
                ),
                _ => {
                    let action = if self.quick {
                        l.text("停止后保存 MP4", "Stop and save MP4")
                    } else {
                        l.text("停止后回放", "Stop and review")
                    };
                    if self.stop_label.is_empty() {
                        action.to_owned()
                    } else {
                        format!("{action}  {}", self.stop_label)
                    }
                }
            };
            root = root.child(
                div()
                    .h(px(68.))
                    .flex_col()
                    .justify_center()
                    .gap(px(3.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(m.control_edge())
                    .bg(m.menu_fill())
                    .child(
                        div()
                            .id("live-more-detail")
                            .aria_label(detail.clone())
                            .w_full()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(p.neutral)
                            .child(detail),
                    )
                    .child(self.button(
                        "live-mini",
                        if self.live.mini {
                            l.text("展开控制条", "Expand controls")
                        } else {
                            l.text("收起控制条", "Compact controls")
                        },
                        enabled,
                        cx,
                        |v, _, cx| {
                            v.live.mini = !v.live.mini;
                            v.live.finish();
                            v.live.drawing = false;
                            v.live.menu = None;
                            cx.notify();
                        },
                    )),
            );
        }
        if self.live.menu == Some(Menu::Ink) && self.live.drawing {
            let mut colors = div().flex().flex_none().items_center();
            for (index, color) in COLORS.iter().copied().enumerate() {
                let id = [
                    "live-red",
                    "live-orange",
                    "live-yellow",
                    "live-green",
                    "live-blue",
                    "live-purple",
                    "live-black",
                    "live-white",
                ][index];
                let names = [
                    l.text("红", "Red"),
                    l.text("橙", "Orange"),
                    l.text("黄", "Yellow"),
                    l.text("绿", "Green"),
                    l.text("蓝", "Blue"),
                    l.text("紫", "Purple"),
                    l.text("黑", "Black"),
                    l.text("白", "White"),
                ];
                let swatch =
                    rgb(((color[0] as u32) << 16) | ((color[1] as u32) << 8) | color[2] as u32);
                let chip = gpui_base::Button::new(id)
                    .accessibility_label(if self.live.color == index {
                        format!("{} · {}", names[index], l.text("已选", "Selected"))
                    } else {
                        names[index].to_owned()
                    })
                    .size(px(26.))
                    .flex_none()
                    .rounded(px(6.))
                    .hover(move |s| s.bg(m.control_hover()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(20.))
                            .rounded_full()
                            .border_1()
                            .border_color(if self.live.color == index {
                                p.blue
                            } else {
                                m.control_edge()
                            })
                            .bg(swatch)
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(self.live.color == index, |s| {
                                let ink = if matches!(index, 5 | 6) {
                                    rgb(0xffffff)
                                } else {
                                    rgb(0x20252e)
                                };
                                s.child(svg().path("icons/check.svg").size(px(14.)).text_color(ink))
                            }),
                    )
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.live.cancel_width_drag();
                        v.live.color = index;
                        v.live.style.color = color;
                        cx.notify();
                    }));
                #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
                let chip = {
                    let view = cx.entity();
                    chip.on_prepaint(move |bounds, _, cx| {
                        view.read(cx).live.color_bounds[index].set(Some(bounds))
                    })
                };
                colors = colors.child(chip);
            }
            let palette = div()
                .id("live-ink-palette")
                .h(px(40.))
                .flex_none()
                .px(px(3.))
                .rounded(px(10.))
                .border_1()
                .border_color(m.control_edge())
                .bg(m.menu_fill())
                .flex()
                .items_center()
                .justify_between()
                .gap(px(2.))
                .child(colors)
                .child(div().w(px(1.)).h(px(18.)).flex_none().bg(m.control_edge()))
                .child(self.ink_width_slider(cx))
                .child(
                    div()
                        .w(px(32.))
                        .h(px(26.))
                        .flex_none()
                        .rounded(px(6.))
                        .bg(m.selected_segment())
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.))
                        .child(format!("{:.0}", self.live.style.width))
                        .child(div().text_size(px(11.)).text_color(p.neutral).child("px")),
                );
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            let palette = {
                let view = cx.entity();
                palette.on_prepaint(move |bounds, _, cx| {
                    view.read(cx)
                        .live
                        .palette_bounds
                        .set(Some(bounds.dilate(px(1.))))
                })
            };
            root = root.child(palette);
        }
        root.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Annotation, Duration, InkPoint, LiveState, Style, Tool};

    #[test]
    fn width_choice_changes_text_and_mosaic_sizes() {
        let mut live = LiveState::default();
        let style = Style {
            width: 9.,
            ..Style::default()
        };
        let mut text = Annotation::new(Tool::Text, InkPoint::new(2., 2.), style.clone());
        text.text = "A".into();
        live.begin(text, Duration::ZERO, (100, 100));
        live.finish();
        live.begin(
            Annotation::new(Tool::Mosaic, InkPoint::new(5., 5.), style),
            Duration::ZERO,
            (100, 100),
        );
        live.point(Duration::ZERO, InkPoint::new(20., 20.), (100, 100));
        live.finish();
        let marks = live.visible(Duration::ZERO, 100, 100);
        assert_eq!(marks[0].style.font_size, 36.);
        assert_eq!(marks[1].style.mosaic_size, 27);
        let resized = live.visible(Duration::ZERO, 200, 200);
        assert_eq!(resized[0].style.font_size, 72.);
        assert_eq!(resized[1].style.mosaic_size, 54);
    }
}
