pub(crate) use crate::capture_annotation::swap_red_blue;
use crate::capture_annotation::{
    Annotation, Document, ImageData, Point as ImagePoint, Rect, Style, Tool,
};
use crate::capture_pin::{PinPlacement, PinStore};
use crate::{
    tokens::{self, NeutralMaterial, Palette},
    ui_text::Language,
};
use ameow_next::screen_capture::{
    self, CandidateSnapshot, DesktopSnapshot, DisplayMapping, PixelImage, PixelRect,
};
use gpui::{prelude::*, *};
use gpui_component::input::{Input, InputState};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
#[cfg(all(test, feature = "screen-tools-fixture"))]
mod copy_completion_tests;
mod defaults;
#[cfg(any(test, all(feature = "screen-tools-fixture", debug_assertions)))]
mod entry_probe;
#[cfg(all(test, feature = "screen-tools-fixture"))]
mod gesture_tests;
#[cfg(windows)]
mod monitor_overlay;
#[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
mod monitor_probe;
pub(crate) mod native;
#[cfg(all(test, feature = "screen-tools-fixture"))]
mod pin_tests;
mod pointer;
pub(crate) mod radial;
mod selection;
#[cfg(test)]
mod toolbar_layout_tests;
use ameow_next::screen_tools::SelectionOptions;
pub(crate) use ameow_next::screen_tools::radial_layout::{RadialItem, RadialLayout};
use radial::{Group, Menu};
const HISTORY_WIDTH: f32 = 56.;
const OUTPUT_WIDTHS: [f32; 5] = [56., 44., 56., 68., 56.];

fn toolbar_size(available: f32, tool: Option<f32>, pinned: bool, selected: bool) -> [f32; 3] {
    let limit = (available - 10.).max(1.);
    let mut used = 0.;
    let mut width: f32 = 0.;
    let mut rows = 1;
    let mut add = |item: f32| {
        if used > 0. && used + 2. + item > limit {
            rows += 1;
            used = 0.;
        }
        used += if used > 0. { 2. + item } else { item };
        width = width.max(used);
    };
    if let Some(tool) = tool {
        for _ in Group::ALL {
            add(tool);
        }
        for _ in 0..3 {
            add(HISTORY_WIDTH);
        }
    } else if selected {
        add(HISTORY_WIDTH);
    }
    let output =
        OUTPUT_WIDTHS.iter().sum::<f32>() + 8. - if pinned { OUTPUT_WIDTHS[1] + 2. } else { 0. };
    if output <= limit {
        add(output);
    } else {
        if used > 0. {
            rows += 1;
        }
        width = limit;
        let mut row = 0.;
        for (index, button) in OUTPUT_WIDTHS.into_iter().enumerate() {
            if pinned && index == 1 {
                continue;
            }
            if row > 0. && row + button > limit {
                rows += 1;
                row = 0.;
            }
            row += button + 2.;
        }
    }
    [
        (width + 10.).min(available),
        10. + rows as f32 * 32. + (rows - 1) as f32 * 2.,
        output.min(limit),
    ]
}

fn property_span(anchor: f32, viewport: f32) -> (f32, f32) {
    let width = 276_f32.min((viewport - 16.).max(0.));
    let left = anchor.clamp(8., (viewport - width - 8.).max(8.));
    (left, width)
}

type RecordingHandler = Rc<dyn Fn(Option<PixelRect>, &mut App) -> Result<(), String>>;
type SelectionHandler = Rc<dyn Fn(SelectionOptions, &mut App) -> Result<(), String>>;
#[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
mod fixture;
#[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
mod selection_fixture;
#[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
pub(crate) use fixture::run as run_fixture;
#[cfg(all(feature = "screen-tools-fixture", not(debug_assertions)))]
compile_error!("Capture fixtures must not ship in release builds");
type SelectionComplete = Box<dyn FnOnce(Option<PixelRect>, &mut App)>;
type SharedSelection = Rc<RefCell<Option<SelectionComplete>>>;
type OverlayPeers = Rc<RefCell<Vec<WeakEntity<CaptureEditor>>>>;
type OverlayCloseHandler = Rc<dyn Fn(&mut App)>;
type OverlayClosed = Rc<RefCell<Option<OverlayCloseHandler>>>;
#[cfg(windows)]
struct OverlayOpening {
    show: bool,
    focus: bool,
    revision: Option<u64>,
}
fn candidate_warning(candidates: &CandidateSnapshot, language: Language) -> Option<String> {
    candidates
        .warnings
        .iter()
        .find(|warning| !warning.starts_with("E_CAPTURE_ACCESSIBILITY_CHANGED:"))
        .map(|warning| {
            if warning.starts_with("E_CAPTURE_ACCESSIBILITY_PARTIAL:") {
                language
                    .text(
                        "部分界面元素未完整读取，可手动框选或调整",
                        "Some elements could not be read. Select or adjust a region manually",
                    )
                    .to_owned()
            } else {
                warning.clone()
            }
        })
}

#[cfg(test)]
mod candidate_warning_tests {
    use super::{CandidateSnapshot, Language, candidate_warning};

    const CHANGED: &str = "E_CAPTURE_ACCESSIBILITY_CHANGED: hwnd=196900 source identity or geometry changed; late elements discarded";

    fn snapshot(warnings: &[&str]) -> CandidateSnapshot {
        CandidateSnapshot {
            warnings: warnings
                .iter()
                .map(|warning| (*warning).to_owned())
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn changed_candidates_remain_diagnostic_without_a_visible_warning() {
        let candidates = snapshot(&[CHANGED, CHANGED]);
        for language in [Language::Chinese, Language::English] {
            assert_eq!(candidate_warning(&candidates, language), None);
        }
        assert_eq!(candidates.warnings, [CHANGED, CHANGED]);
    }

    #[test]
    fn changed_candidate_does_not_hide_a_later_partial_hint() {
        let candidates = snapshot(&[CHANGED, "E_CAPTURE_ACCESSIBILITY_PARTIAL: time"]);
        assert_eq!(
            candidate_warning(&candidates, Language::Chinese).as_deref(),
            Some("部分界面元素未完整读取，可手动框选或调整")
        );
        assert_eq!(
            candidate_warning(&candidates, Language::English).as_deref(),
            Some("Some elements could not be read. Select or adjust a region manually")
        );
    }

    #[test]
    fn actual_errors_keep_their_message_and_visible_order() {
        let error = "E_CAPTURE_ACCESSIBILITY_TIMEOUT: provider unavailable";
        for warnings in [vec![CHANGED, error], vec![error, CHANGED]] {
            assert_eq!(
                candidate_warning(&snapshot(&warnings), Language::English).as_deref(),
                Some(error)
            );
        }
        let candidates = snapshot(&[CHANGED, "E_CAPTURE_ACCESSIBILITY_PARTIAL: time", error]);
        assert_eq!(
            candidate_warning(&candidates, Language::English).as_deref(),
            Some("Some elements could not be read. Select or adjust a region manually")
        );
    }
}

pub(crate) struct EditorOwner {
    store: PinStore,
    windows: Vec<WeakEntity<CaptureEditor>>,
    active_peers: OverlayPeers,
    restored: bool,
    radial_layout: RadialLayout,
    defaults: Rc<RefCell<defaults::DefaultsStore>>,
    recording_handler: Option<RecordingHandler>,
    selection_controls: SelectionOptions,
    selection_handler: Option<SelectionHandler>,
    close_handler: Option<OverlayCloseHandler>,
    entry_trace: Option<Instant>,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    fixture_hidden: bool,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    fixture_show_overlay: bool,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    fixture_cloaked_geometry: bool,
    #[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
    fixture_starting_display: Option<u64>,
}
impl EditorOwner {
    pub fn new(root: PathBuf) -> Result<Self, String> {
        Ok(Self {
            store: PinStore::open(root.join("pins"))?,
            radial_layout: RadialLayout::default(),
            defaults: Rc::new(RefCell::new(defaults::DefaultsStore::open(&root)?)),
            recording_handler: None,
            selection_controls: SelectionOptions::default(),
            selection_handler: None,
            close_handler: None,
            entry_trace: None,
            windows: Vec::new(),
            active_peers: Rc::default(),
            restored: false,
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            fixture_hidden: false,
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            fixture_show_overlay: false,
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            fixture_cloaked_geometry: false,
            #[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
            fixture_starting_display: None,
        })
    }
    pub fn open_prepared(
        &mut self,
        snapshot: DesktopSnapshot,
        candidates: CandidateSnapshot,
        output_dir: PathBuf,
        language: Language,
        night: bool,
        reduced: bool,
        radial: bool,
        cx: &mut App,
    ) -> Result<(), String> {
        if self.reactivate_screenshot(cx)? {
            return Ok(());
        }
        let bounds = snapshot.bounds;
        let doc = Document::new(ImageData {
            width: snapshot.image.width,
            height: snapshot.image.height,
            rgba: snapshot.image.rgba,
        })?;
        self.open_document(
            doc, bounds, candidates, output_dir, language, night, reduced, radial, None, None, cx,
        )
    }
    pub fn restore(
        &mut self,
        output_dir: PathBuf,
        language: Language,
        night: bool,
        reduced: bool,
        radial: bool,
        cx: &mut App,
    ) -> Result<(), String> {
        if self.restored {
            return Ok(());
        }
        let restored = self.store.restore::<Document>();
        let mut errors = restored
            .errors
            .into_iter()
            .map(|(p, e)| format!("{}: {e}", p.display()))
            .collect::<Vec<_>>();
        for pin in restored.pins {
            if let Err(error) = pin.document.validate() {
                errors.push(error);
                continue;
            }
            let rect = PixelRect {
                x: 0,
                y: 0,
                width: pin.document.source.width,
                height: pin.document.source.height,
            };
            if let Err(e) = self.open_document(
                pin.document,
                rect,
                CandidateSnapshot::default(),
                output_dir.clone(),
                language,
                night,
                reduced,
                radial,
                Some((pin.id, pin.placement)),
                None,
                cx,
            ) {
                errors.push(e);
            }
        }
        self.restored = true;
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("\n"))
        }
    }
    pub fn select_region_prepared(
        &mut self,
        snapshot: DesktopSnapshot,
        candidates: CandidateSnapshot,
        language: Language,
        night: bool,
        complete: SelectionComplete,
        cx: &mut App,
    ) -> Result<(), String> {
        let bounds = snapshot.bounds;
        let doc = Document::new(ImageData {
            width: snapshot.image.width,
            height: snapshot.image.height,
            rgba: snapshot.image.rgba,
        })?;
        self.open_document(
            doc,
            bounds,
            candidates,
            PathBuf::new(),
            language,
            night,
            true,
            false,
            None,
            Some(complete),
            cx,
        )
    }
    fn open_document(
        &mut self,
        doc: Document,
        desktop: PixelRect,
        candidates: CandidateSnapshot,
        output_dir: PathBuf,
        language: Language,
        night: bool,
        reduced: bool,
        radial: bool,
        pin: Option<(String, PinPlacement)>,
        complete: Option<SelectionComplete>,
        cx: &mut App,
    ) -> Result<(), String> {
        let mut displays = cx.displays();
        if let Some(preferred) = pin.as_ref().and_then(|(_, p)| p.display) {
            displays.sort_by_key(|d| d.uuid().ok().map(|id| *id.as_bytes()) != Some(preferred));
        }
        if displays.is_empty() {
            return Err("No display available".into());
        }
        let (peers, overlay_closed) = if pin.is_none() {
            self.begin_overlay(complete.is_some())
        } else {
            (Rc::default(), None)
        };
        let complete = complete.map(|f| Rc::new(RefCell::new(Some(f))));
        let mapping = screen_capture::displays()?;
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        let hidden = self.fixture_hidden;
        #[cfg(not(all(feature = "screen-tools-fixture", debug_assertions)))]
        let hidden = false;
        #[cfg(windows)]
        let starting_display = if pin.is_none() && complete.is_none() {
            self.starting_display(&mapping, desktop, hidden)?
        } else {
            None
        };
        #[cfg(windows)]
        if let Some(id) = starting_display {
            if !displays.iter().any(|display| u64::from(display.id()) == id) {
                return Err("Screenshot pointer display disconnected; retry capture".into());
            }
            displays.sort_by_key(|display| u64::from(display.id()) != id);
        }
        let candidates = Arc::new(candidates);
        let (pointer_stamp, pointer_error) = if !hidden && pin.is_none() && complete.is_none() {
            match pointer::capture() {
                Ok(stamp) => (stamp.map(Arc::new), None),
                Err(error) => (None, Some(error)),
            }
        } else {
            (None, None)
        };
        let initial_image = if pin.is_none() {
            let started = Instant::now();
            let mut pixels = doc.render_full()?;
            if self.selection_controls.pointer && pointer_error.is_none() {
                if let Some(stamp) = &pointer_stamp {
                    stamp.paint(&mut pixels, desktop);
                }
            }
            let image = render_image(pixels);
            if let Some(trigger) = self
                .entry_trace
                .filter(|_| std::env::var_os("AMEOW_CAPTURE_TRACE").is_some())
            {
                eprintln!(
                    "capture_trace phase=initial_raster_prepared elapsed_ms={} phase_ms={}",
                    trigger.elapsed().as_millis(),
                    started.elapsed().as_millis()
                );
            }
            Some(image)
        } else {
            None
        };
        let display_count = displays.len();
        let mut document = Some(doc);
        let opened = (|| -> Result<(), String> {
            for (index, display) in displays.into_iter().enumerate() {
                let bounds = pin
                    .as_ref()
                    .map(|(_, p)| recover_bounds(p.bounds, p.display, cx))
                    .unwrap_or_else(|| display.bounds());
                #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
                let cloaked_geometry = self.fixture_cloaked_geometry;
                #[cfg(not(all(feature = "screen-tools-fixture", debug_assertions)))]
                let cloaked_geometry = false;
                let bounds = if hidden && !cloaked_geometry {
                    Bounds::new(point(px(-20000.), px(-20000.)), bounds.size)
                } else {
                    bounds
                };
                let view_rect = if pin.is_some() {
                    document.as_ref().unwrap().selection
                } else {
                    display_source_rect(display.as_ref(), desktop, &mapping)?
                };
                #[cfg(windows)]
                let passive = starting_display.is_some_and(|id| id != u64::from(display.id()));
                if view_rect.width < 1. || view_rect.height < 1. {
                    continue;
                }
                let store = self.store.clone();
                let output_dir = output_dir.clone();
                let doc = if index + 1 == display_count {
                    document.take().unwrap()
                } else {
                    document.as_ref().unwrap().clone()
                };
                let pin = pin.clone();
                let complete = complete.clone();
                let peers_for_view = peers.clone();
                let candidates = candidates.clone();
                let defaults = self.defaults.clone();
                let radial_layout = self.radial_layout;
                let recording_handler = self.recording_handler.clone();
                let selection_controls = self.selection_controls;
                let selection_handler = self.selection_handler.clone();
                let pointer_stamp = pointer_stamp.clone();
                let pointer_error = pointer_error.clone();
                let overlay_closed = overlay_closed.clone();
                let initial_image = initial_image.clone();
                let entry_trace = self
                    .entry_trace
                    .filter(|_| std::env::var_os("AMEOW_CAPTURE_TRACE").is_some());
                let mut editor = None;
                let overlay = cfg!(windows) && pin.is_none();
                #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
                let show_overlay = !hidden || self.fixture_show_overlay;
                #[cfg(not(all(feature = "screen-tools-fixture", debug_assertions)))]
                let show_overlay = !hidden;
                #[cfg(windows)]
                let mut overlay_rect = None;
                let open_started = entry_trace.map(|_| Instant::now());
                let _handle = cx
                    .open_window(
                        WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(bounds)),
                            show: !hidden && !overlay,
                            focus: !hidden && !overlay,
                            display_id: Some(display.id()),
                            titlebar: None,
                            app_owns_titlebar_drag: true,
                            is_movable: true,
                            is_resizable: true,
                            is_minimizable: false,
                            window_min_size: Some(size(px(180.), px(140.))),
                            kind: if overlay {
                                WindowKind::PopUp
                            } else {
                                WindowKind::Normal
                            },
                            ..Default::default()
                        },
                        |w, cx| {
                            if let (Some(trigger), Some(open_started)) = (entry_trace, open_started) {
                                eprintln!(
                                    "capture_trace phase=native_window_created elapsed_ms={} phase_ms={}",
                                    trigger.elapsed().as_millis(),
                                    open_started.elapsed().as_millis()
                                );
                            }
                            #[cfg(windows)]
                            let position_error = if overlay {
                                let rect = if hidden && !cloaked_geometry && starting_display.is_none() {
                                    let scale = w.scale_factor();
                                    PixelRect {
                                        x: (bounds.origin.x.as_f32() * scale) as i32,
                                        y: (bounds.origin.y.as_f32() * scale) as i32,
                                        width: (bounds.size.width.as_f32() * scale) as u32,
                                        height: (bounds.size.height.as_f32() * scale) as u32,
                                    }
                                } else {
                                    let mut physical = mapping
                                        .iter()
                                        .find(|m| m.id == u64::from(display.id()))
                                        .expect("display_source_rect verified mapping")
                                        .physical;
                                    if hidden && !cloaked_geometry {
                                        physical.x = -20000 + physical.x - desktop.x;
                                        physical.y = -20000 + physical.y - desktop.y;
                                    }
                                    physical
                                };
                                overlay_rect = Some(rect);
                                None
                            } else {
                                native::place(w, bounds, cx).err()
                            };
                            #[cfg(not(windows))]
                            let position_error = native::place(w, bounds, cx).err();
                            let view = cx.new(|cx| {
                                let new_started = Instant::now();
                                let mut editor = CaptureEditor::new(
                                    doc,
                                    desktop,
                                    output_dir,
                                    store,
                                    language,
                                    night,
                                    reduced,
                                    radial,
                                    pin,
                                    complete,
                                    view_rect,
                                    peers_for_view,
                                    candidates,
                                    w,
                                    cx,
                                );
                                if let Some(started) = entry_trace {
                                    eprintln!(
                                        "capture_trace phase=editor_new elapsed_ms={} phase_ms={}",
                                        started.elapsed().as_millis(),
                                        new_started.elapsed().as_millis()
                                    );
                                    editor.entry_trace = Some(started);
                                }
                                editor.radial_layout = radial_layout;
                                editor.styles = defaults.borrow().value.styles.clone();
                                editor.region = defaults.borrow().value.region;
                                editor.pen = defaults.borrow().value.pen;
                                editor.defaults = Some(defaults);
                                editor.recording_handler = recording_handler;
                                editor.selection_controls = selection_controls;
                                editor.selection_handler = selection_handler;
                                editor.overlay_closed = overlay_closed;
                                #[cfg(windows)]
                                if starting_display.is_some() {
                                    editor.monitor_selection = true;
                                    if passive {
                                        editor.overlay_follower = Some(Default::default());
                                    } else {
                                        editor.watch_capture_displays(cx);
                                    }
                                }
                                if let Some(image) = initial_image {
                                    editor.image = Some(image);
                                    editor.image_dirty = false;
                                }
                                editor.pointer_stamp = pointer_stamp;
                                editor.pointer_error = pointer_error;
                                if selection_controls.pointer && editor.pointer_error.is_some() {
                                    editor.message = editor.pointer_error.clone();
                                }
                                if let Some(error) = position_error {
                                    editor.message = Some(error);
                                }
                                if !overlay {
                                    editor.update_candidate_at(w);
                                }
                                editor
                            });
                            editor = Some(view.clone());
                            cx.new(|cx| gpui_component::Root::new(view, w, cx))
                        },
                    )
                    .map_err(|e| format!("Open screenshot editor: {e}"))?;
                let view = editor.expect("editor created with native window");
                peers.borrow_mut().push(view.downgrade());
                self.windows.push(view.downgrade());
                #[cfg(windows)]
                if let Some(rect) = overlay_rect {
                    let view = view.downgrade();
                    // SetWindowPos synchronously reports monitor changes. Run native
                    // preparation after releasing AppCell, before requesting a frame.
                    cx.spawn(async move |cx| {
                        let Some(view) = view.upgrade() else { return };
                        let Ok(Some(hwnd)) = _handle
                            .update(cx, |_, w, cx| {
                                let editor = view.read(cx);
                                (!editor.closed && editor.pin.is_none())
                                    .then(|| native::hwnd(w))
                                    .transpose()
                            })
                            .and_then(|result| result.map_err(anyhow::Error::msg))
                        else {
                            return;
                        };
                        let result = native::prepare_overlay(hwnd, rect, passive).and_then(|()| {
                            _handle
                                .update(cx, |_, w, cx| {
                                    w.bounds_changed(cx);
                                    let focus = !hidden
                                        && (starting_display.is_some()
                                            || native::pointer_inside(w));
                                    view.update(cx, |v, cx| {
                                        if let Some(follower) = &mut v.overlay_follower {
                                            follower.prepared = true;
                                            if follower.requested {
                                                v.request_follower_frame(w, cx);
                                            }
                                            return;
                                        }
                                        let pointer = w.mouse_position();
                                        v.pointer = [pointer.x.as_f32(), pointer.y.as_f32()];
                                        let [width, height] = v.viewport(w);
                                        if (0.0..width).contains(&v.pointer[0])
                                            && (0.0..height).contains(&v.pointer[1])
                                        {
                                            v.update_candidate_at(w);
                                        }
                                        v.overlay_opening = Some(OverlayOpening {
                                            show: show_overlay,
                                            focus,
                                            revision: None,
                                        });
                                        cx.notify();
                                    });
                                })
                                .map_err(|error| error.to_string())?;
                            if !passive && (show_overlay || cloaked_geometry) {
                                native::prime_overlay(hwnd)?;
                            }
                            Ok(())
                        });
                        if let Err(error) = result {
                            eprintln!("Screenshot overlay preparation failed: {error}");
                            let _ = _handle.update(cx, |_, w, cx| {
                                view.update(cx, |v, cx| {
                                    v.message = Some(error);
                                    v.close(w, cx);
                                });
                            });
                        }
                    })
                    .detach();
                }
                if self
                    .windows
                    .last()
                    .and_then(|v| v.upgrade())
                    .is_some_and(|v| v.read(cx).pin.is_some())
                {
                    break;
                }
            }
            Ok(())
        })();
        if let Err(error) = opened {
            for view in peers.borrow().iter().filter_map(|peer| peer.upgrade()) {
                let handle = view.read(cx).handle;
                let _ = handle.update(cx, |_, w, cx| {
                    view.update(cx, |v, _| {
                        v.closed = true;
                        v.selection_complete = None;
                        v.overlay_closed = None;
                        w.remove_window();
                    });
                });
            }
            if let Some(handler) = overlay_closed.and_then(|shared| shared.borrow_mut().take()) {
                cx.defer(move |cx| handler(cx));
            }
            self.windows
                .retain(|view| view.upgrade().is_some_and(|v| !v.read(cx).closed));
            return Err(error);
        }
        Ok(())
    }
    pub fn set_radial(&mut self, radial: bool, cx: &mut App) {
        for v in self.windows.iter().filter_map(|v| v.upgrade()) {
            v.update(cx, |v, cx| {
                v.radial = radial;
                if !radial {
                    v.menu = None;
                }
                cx.notify();
            });
        }
    }
    fn begin_overlay(&mut self, region_only: bool) -> (OverlayPeers, Option<OverlayClosed>) {
        let peers: OverlayPeers = Rc::default();
        self.active_peers = peers.clone();
        let closed = (!region_only).then(|| Rc::new(RefCell::new(self.close_handler.clone())));
        (peers, closed)
    }
    pub fn set_close_handler(&mut self, handler: impl Fn(&mut App) + 'static, _cx: &mut App) {
        self.close_handler = Some(Rc::new(handler));
    }
    pub fn set_entry_trace(&mut self, started: Instant) {
        self.entry_trace = Some(started);
    }
    pub fn update_candidates(&mut self, snapshot: CandidateSnapshot, cx: &mut App) {
        let candidates = Arc::new(snapshot);
        for view in self
            .active_peers
            .borrow()
            .iter()
            .filter_map(|v| v.upgrade())
        {
            view.update(cx, |v, cx| {
                if v.closed
                    || !v.has_controls()
                    || v.pin.is_some()
                    || v.selected_area
                    || v.drag.is_some()
                {
                    return;
                }
                let previous_warning = candidate_warning(&v.candidates, v.language);
                if v.message.is_none() || v.message == previous_warning {
                    v.message = candidate_warning(&candidates, v.language);
                }
                v.candidates = candidates.clone();
                v.refresh_candidate();
                cx.notify();
            });
        }
    }
    pub fn set_radial_layout(&mut self, layout: RadialLayout, cx: &mut App) {
        self.radial_layout = layout;
        for view in self.windows.iter().filter_map(|v| v.upgrade()) {
            view.update(cx, |v, cx| {
                v.radial_layout = layout;
                v.menu = None;
                v.ring_cache = None;
                cx.notify();
            });
        }
    }
    pub fn set_recording_handler(
        &mut self,
        handler: impl Fn(Option<PixelRect>, &mut App) -> Result<(), String> + 'static,
        cx: &mut App,
    ) {
        let handler: RecordingHandler = Rc::new(handler);
        self.recording_handler = Some(handler.clone());
        for view in self.windows.iter().filter_map(|v| v.upgrade()) {
            view.update(cx, |v, cx| {
                v.recording_handler = Some(handler.clone());
                cx.notify();
            });
        }
    }
    pub fn set_selection_options(
        &mut self,
        options: SelectionOptions,
        handler: impl Fn(SelectionOptions, &mut App) -> Result<(), String> + 'static,
        cx: &mut App,
    ) {
        let handler: SelectionHandler = Rc::new(handler);
        self.selection_controls = options;
        self.selection_handler = Some(handler.clone());
        for view in self.windows.iter().filter_map(|v| v.upgrade()) {
            view.update(cx, |v, cx| {
                v.apply_selection_options(options);
                v.selection_handler = Some(handler.clone());
                cx.notify();
            });
        }
    }
    pub fn reactivate_screenshot(&mut self, cx: &mut App) -> Result<bool, String> {
        self.windows
            .retain(|v| v.upgrade().is_some_and(|v| !v.read(cx).closed));
        let Some(view) = self.windows.iter().filter_map(|v| v.upgrade()).find(|v| {
            let v = v.read(cx);
            v.has_controls() && v.pin.is_none() && v.selection_complete.is_none()
        }) else {
            return Ok(false);
        };
        view.read(cx)
            .handle
            .update(cx, |_, w, _| native::activate_overlay(w))
            .map_err(|error| error.to_string())??;
        Ok(true)
    }
    pub fn settle(&mut self, cx: &mut App) -> Result<bool, String> {
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        let activate = !self.fixture_hidden;
        #[cfg(not(all(feature = "screen-tools-fixture", debug_assertions)))]
        let activate = true;
        let windows = self
            .windows
            .iter()
            .filter_map(|v| v.upgrade())
            .collect::<Vec<_>>();
        if let Some(view) = windows.iter().find(|v| {
            let v = v.read(cx);
            !v.closed
                && v.has_controls()
                && (v.busy
                    || (v.selection_complete.is_none()
                        && v.pin.is_none()
                        && (!v.handled || v.text_target.is_some())))
        }) {
            let message = view
                .read(cx)
                .language
                .text(
                    "截图尚未处理，请先复制、保存、PIN 或主动关闭。",
                    "Finish the screenshot by copying, saving, pinning, or explicitly closing it.",
                )
                .to_owned();
            let handle = view.read(cx).handle;
            let _ = handle.update(cx, |_, w, cx| {
                view.update(cx, |v, cx| {
                    v.message = Some(message.clone());
                    cx.notify();
                });
                if activate {
                    let _ = native::activate_overlay(w);
                }
            });
            return Err(message);
        }
        for view in &windows {
            if view.read(cx).closed {
                continue;
            }
            let handle = view.read(cx).handle;
            let ready = handle
                .update(cx, |_, w, cx| view.update(cx, |v, cx| v.save_pin(w, cx)))
                .map_err(|e| e.to_string())??;
            if !ready {
                return Ok(false);
            }
        }
        self.windows.clear();
        for view in windows {
            if view.read(cx).closed {
                continue;
            }
            let handle = view.read(cx).handle;
            let _ = handle.update(cx, |_, w, cx| {
                view.update(cx, |v, cx| {
                    v.complete(None, cx);
                    v.finish_overlay(cx);
                    v.closed = true;
                    w.remove_window();
                })
            });
        }
        self.restored = false;
        Ok(true)
    }
    pub fn has_open_work(&self, cx: &App) -> bool {
        self.windows.iter().filter_map(|v| v.upgrade()).any(|v| {
            let v = v.read(cx);
            !v.closed
                && v.has_controls()
                && (v.busy
                    || v.text_target.is_some()
                    || v.pin_task.is_some()
                    || v.pin_save_failed
                    || (v.pin.is_none() && !v.handled))
        })
    }
}

enum Drag {
    Select {
        start: ImagePoint,
    },
    Resize {
        original: Rect,
        handle: usize,
    },
    MoveSelection {
        start: ImagePoint,
        original: Rect,
    },
    ResizeFromOutside {
        original: Rect,
        start: ImagePoint,
    },
    Draw {
        object: Annotation,
    },
    MoveObject {
        start: ImagePoint,
        original: Annotation,
    },
}
#[derive(Clone, Copy)]
enum Action {
    Record,
    Pointer,
    Assist,
    Help,
    Copy,
    CopyKeep,
    Save,
    SaveAs,
    Pin,
    Close,
    Undo,
    Redo,
    Delete,
    Parameters,
    Tools,
    Confirm,
    Back,
}
struct CaptureEditor {
    handle: AnyWindowHandle,
    focus: FocusHandle,
    doc: Document,
    desktop: PixelRect,
    output_dir: PathBuf,
    store: PinStore,
    pin: Option<String>,
    pin_tools: bool,
    zoom: f32,
    closed: bool,
    selected_area: bool,
    double_click_selection: Option<Rect>,
    selection_complete: Option<SharedSelection>,
    view_rect: Rect,
    peers: OverlayPeers,
    overlay_closed: Option<OverlayClosed>,
    entry_trace: Option<Instant>,
    input_traced: bool,
    first_frame_scheduled: bool,
    #[cfg(windows)]
    overlay_opening: Option<OverlayOpening>,
    #[cfg(windows)]
    monitor_selection: bool,
    #[cfg(windows)]
    overlay_follower: Option<monitor_overlay::OverlayFollower>,
    candidates: Arc<CandidateSnapshot>,
    language: Language,
    night: bool,
    reduced: bool,
    radial: bool,
    radial_layout: RadialLayout,
    defaults: Option<Rc<RefCell<defaults::DefaultsStore>>>,
    recording_handler: Option<RecordingHandler>,
    selection_controls: SelectionOptions,
    selection_handler: Option<SelectionHandler>,
    selection_saving: bool,
    pointer_stamp: Option<Arc<pointer::PointerStamp>>,
    pointer_error: Option<String>,
    magnifier_cache: Option<([u32; 2], Arc<RenderImage>)>,
    color_format: selection::ColorFormat,
    relative_coordinates: bool,
    shift_color_pending: bool,
    shift_color_down: bool,
    color_copied_at: Option<Instant>,
    tool: Option<Tool>,
    style: Style,
    styles: [Style; 8],
    region: Tool,
    pen: Tool,
    selected: Option<u64>,
    drag: Option<Drag>,
    menu: Option<Menu>,
    parameters: Option<Group>,
    parameter_from_menu: bool,
    parameter_anchor: [f32; 2],
    parameter_drag: Option<Group>,
    slider_focus: FocusHandle,
    pointer: [f32; 2],
    candidate: Option<Rect>,
    candidate_motion: Option<selection::CandidateMotion>,
    candidate_index: usize,
    candidate_choice: Option<screen_capture::CaptureCandidate>,
    candidate_point: Option<(i32, i32)>,
    image: Option<Arc<RenderImage>>,
    draft_image: Option<Arc<RenderImage>>,
    image_dirty: bool,
    icons: [[Arc<RenderImage>; 2]; 11],
    ring_cache: Option<(Option<RadialItem>, u8, Arc<RenderImage>)>,
    input: Entity<InputState>,
    text_target: Option<(Option<u64>, ImagePoint)>,
    message: Option<String>,
    saved: Option<PathBuf>,
    busy: bool,
    export_failed: bool,
    handled: bool,
    #[cfg(test)]
    copy_image: Option<Rc<dyn Fn(&PixelImage) -> Result<(), String>>>,
    pin_save_failed: bool,
    pin_saved: Option<(u64, PinPlacement)>,
    pin_task: Option<Task<()>>,
    pin_saving: bool,
    pin_pending: bool,
    close_when_saved: bool,
    edit_revision: u64,
    _subscriptions: Vec<Subscription>,
}
impl CaptureEditor {
    #[allow(clippy::too_many_arguments)]
    fn new(
        doc: Document,
        desktop: PixelRect,
        output_dir: PathBuf,
        store: PinStore,
        language: Language,
        night: bool,
        reduced: bool,
        radial: bool,
        pin: Option<(String, PinPlacement)>,
        complete: Option<SharedSelection>,
        view_rect: Rect,
        peers: OverlayPeers,
        candidates: Arc<CandidateSnapshot>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        w.focus(&focus, cx);
        let input = cx.new(|cx| {
            InputState::new(w, cx).placeholder(language.text("输入标注文字", "Annotation text"))
        });
        let weak = cx.weak_entity();
        w.on_window_should_close(cx, move |w, cx| {
            let _ = weak.update(cx, |v, cx| v.close(w, cx));
            false
        });
        let subscriptions = vec![
            cx.observe_window_bounds(w, |v, w, cx| {
                if v.pin.is_some() {
                    v.schedule_pin(w, cx);
                }
            }),
            cx.observe_window_activation(w, |v, w, cx| {
                if !w.is_window_active() {
                    v.cancel_drag(w, cx);
                    if v.menu.as_ref().is_some_and(|menu| menu.held) {
                        v.menu = None;
                    }
                    v.finish_parameter_drag(w, cx);
                    v.shift_color_pending = false;
                    v.shift_color_down = false;
                    cx.notify();
                }
            }),
        ];
        let selected_area = pin.is_some();
        Self {
            handle: w.window_handle(),
            focus,
            doc,
            desktop,
            output_dir,
            store,
            pin: pin.as_ref().map(|p| p.0.clone()),
            pin_tools: false,
            zoom: pin.as_ref().map(|p| p.1.zoom).unwrap_or(1.),
            closed: false,
            selected_area,
            double_click_selection: None,
            selection_complete: complete,
            view_rect,
            peers,
            overlay_closed: None,
            entry_trace: None,
            input_traced: false,
            first_frame_scheduled: false,
            #[cfg(windows)]
            overlay_opening: None,
            #[cfg(windows)]
            monitor_selection: false,
            #[cfg(windows)]
            overlay_follower: None,
            message: candidate_warning(&candidates, language),
            candidates,
            language,
            night,
            reduced,
            radial,
            radial_layout: RadialLayout::default(),
            defaults: None,
            recording_handler: None,
            selection_controls: SelectionOptions::default(),
            selection_handler: None,
            selection_saving: false,
            pointer_stamp: None,
            pointer_error: None,
            magnifier_cache: None,
            color_format: selection::ColorFormat::default(),
            relative_coordinates: false,
            shift_color_pending: false,
            shift_color_down: false,
            color_copied_at: None,
            tool: None,
            style: Style::default(),
            styles: std::array::from_fn(|index| {
                let mut s = Style::default();
                if index == Tool::Highlight as usize {
                    s.width = 16.;
                    s.color = [255, 218, 56, 255];
                }
                s
            }),
            region: Tool::RegionOutline,
            pen: Tool::Pen,
            selected: None,
            drag: None,
            menu: None,
            parameters: None,
            parameter_from_menu: false,
            parameter_anchor: [12., 12.],
            parameter_drag: None,
            slider_focus: cx.focus_handle(),
            pointer: [w.mouse_position().x.as_f32(), w.mouse_position().y.as_f32()],
            candidate: None,
            candidate_motion: None,
            candidate_index: 0,
            candidate_choice: None,
            candidate_point: None,
            image: None,
            draft_image: None,
            image_dirty: true,
            icons: std::array::from_fn(|index| {
                std::array::from_fn(|active| {
                    radial::item_icon(RadialItem::ALL[index], active == 1, night)
                })
            }),
            ring_cache: None,
            input,
            text_target: None,
            saved: None,
            busy: false,
            export_failed: false,
            handled: false,
            #[cfg(test)]
            copy_image: None,
            pin_save_failed: false,
            pin_saved: pin.as_ref().map(|(_, placement)| (0, *placement)),
            pin_task: None,
            pin_saving: false,
            pin_pending: false,
            close_when_saved: false,
            edit_revision: 0,
            _subscriptions: subscriptions,
        }
    }
    fn viewport(&self, w: &Window) -> [f32; 2] {
        [
            w.viewport_size().width.as_f32(),
            w.viewport_size().height.as_f32(),
        ]
    }
    fn has_controls(&self) -> bool {
        #[cfg(windows)]
        return self.overlay_follower.is_none();
        #[cfg(not(windows))]
        true
    }
    fn transform(&self, w: &Window) -> (f32, [f32; 2], Rect) {
        let r = if self.pin.is_some() {
            self.doc.selection
        } else {
            self.view_rect
        };
        let [width, height] = self.viewport(w);
        let top = if self.pin.is_some() { 38. } else { 0. };
        let scale = (width / r.width).min((height - top) / r.height).max(0.001)
            * if self.pin.is_some() { self.zoom } else { 1. };
        (
            scale,
            [
                (width - r.width * scale) / 2.,
                top + (height - top - r.height * scale) / 2.,
            ],
            r,
        )
    }
    fn image_point(&self, p: Point<Pixels>, w: &Window) -> ImagePoint {
        #[cfg(windows)]
        if self.monitor_selection && self.pin.is_none() {
            return monitor_overlay::physical_source_point(
                p,
                w.scale_factor(),
                self.view_rect,
                [self.doc.source.width, self.doc.source.height],
            );
        }
        let (s, o, r) = self.transform(w);
        ImagePoint::new(
            ((p.x.as_f32() - o[0]) / s + r.x).clamp(0., self.doc.source.width as f32),
            ((p.y.as_f32() - o[1]) / s + r.y).clamp(0., self.doc.source.height as f32),
        )
    }
    fn screen_rect(&self, r: Rect, w: &Window) -> [f32; 4] {
        let (s, o, base) = self.transform(w);
        [
            o[0] + (r.x - base.x) * s,
            o[1] + (r.y - base.y) * s,
            r.width * s,
            r.height * s,
        ]
    }
    fn complete(&mut self, result: Option<PixelRect>, cx: &mut App) {
        if let Some(done) = self
            .selection_complete
            .take()
            .and_then(|f| f.borrow_mut().take())
        {
            cx.defer(move |cx| done(result, cx));
        }
    }
    fn finish_overlay(&mut self, cx: &mut App) {
        if let Some(handler) = self
            .overlay_closed
            .take()
            .and_then(|shared| shared.borrow_mut().take())
        {
            cx.defer(move |cx| handler(cx));
        }
    }
    fn physical_selection(&self) -> PixelRect {
        selection::pixel_bounds(
            self.doc.selection,
            [self.doc.source.width, self.doc.source.height],
            [self.desktop.x, self.desktop.y],
        )
    }
    fn placement(&self, w: &Window, cx: &App) -> PinPlacement {
        let b = w.bounds();
        PinPlacement {
            bounds: [
                b.origin.x.as_f32(),
                b.origin.y.as_f32(),
                b.size.width.as_f32(),
                b.size.height.as_f32(),
            ],
            zoom: self.zoom,
            display: w
                .display(cx)
                .and_then(|d| d.uuid().ok())
                .map(|id| *id.as_bytes()),
        }
    }
    fn save_pin(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<bool, String> {
        if self.pin.is_none() {
            return Ok(true);
        }
        self.finish_parameter_drag(w, cx);
        self.cancel_drag(w, cx);
        self.commit_text(w, cx);
        if self.pin_task.is_none() && !self.pin_save_failed {
            self.schedule_pin(w, cx);
        }
        if self.pin_task.is_some() {
            return Ok(false);
        }
        if self.pin_save_failed {
            return Err(self
                .language
                .text(
                    "贴图保存失败，请在贴图中重试保存。",
                    "PIN save failed. Retry saving in the PIN window.",
                )
                .into());
        }
        Ok(true)
    }
    fn schedule_pin(&mut self, w: &Window, cx: &mut Context<Self>) {
        if self.pin.is_none() || self.closed {
            return;
        }
        if self.pin_saving {
            self.pin_pending = true;
            return;
        }
        if self.pin_task.is_some() && self.pin_saved.is_none() {
            return;
        }
        if self.pin_saved == Some((self.edit_revision, self.placement(w, cx)))
            && !self.pin_save_failed
            && !self.close_when_saved
        {
            self.pin_task = None;
            return;
        }
        self.pin_task = Some(cx.spawn_in(w, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            let Ok(Some((store, id, doc, placement, revision, created))) =
                this.update_in(cx, |v, w, cx| {
                    let id = v.pin.clone()?;
                    v.pin_saving = true;
                    v.pin_pending = false;
                    let mut doc = v.doc.clone();
                    if let Some(Drag::MoveObject { original, .. }) = &v.drag {
                        if let Some(object) = doc.objects.iter_mut().find(|a| a.id == original.id) {
                            *object = original.clone();
                        }
                    }
                    Some((
                        v.store.clone(),
                        id,
                        doc,
                        v.placement(w, cx),
                        v.edit_revision,
                        v.pin_saved.is_some(),
                    ))
                })
            else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    if created {
                        store.save(&id, &doc, placement)
                    } else {
                        store.create_reserved(&id, &doc, placement)
                    }
                })
                .await;
            let _ = this.update_in(cx, |v, w, cx| {
                v.pin_task = None;
                v.pin_saving = false;
                if result.is_ok() {
                    v.pin_saved = Some((revision, placement));
                    if v.pin_save_failed {
                        v.message = None;
                    }
                }
                v.pin_save_failed = result.is_err();
                if let Err(e) = result {
                    v.message = Some(e);
                    v.close_when_saved = false;
                }
                if v.pin_pending {
                    v.pin_pending = false;
                    v.schedule_pin(w, cx);
                }
                if v.close_when_saved && v.pin_task.is_none() && !v.pin_save_failed {
                    v.close_when_saved = false;
                    v.close(w, cx);
                }
                cx.notify();
            });
        }));
    }
    fn close_peers(&self, cx: &mut Context<Self>) {
        let current = cx.entity_id();
        for peer in self
            .peers
            .borrow()
            .iter()
            .filter(|v| v.entity_id() != current)
            .filter_map(|v| v.upgrade())
        {
            let handle = peer.read(cx).handle;
            if handle == self.handle {
                continue;
            }
            let _ = handle.update(cx, |_, w, cx| {
                peer.update(cx, |v, _| {
                    #[cfg(windows)]
                    if v.overlay_follower.as_ref().is_some_and(|f| f.requested) {
                        let _ = native::cloak_overlay(w, true);
                    }
                    v.selection_complete = None;
                    v.closed = true;
                    w.remove_window();
                })
            });
        }
    }
    fn close(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.pin_task.is_some() {
            self.close_when_saved = true;
            return false;
        }
        if self.busy {
            self.message = Some(
                self.language
                    .text("正在保存，请稍后关闭", "Saving; try closing again shortly")
                    .into(),
            );
            cx.notify();
            return false;
        }
        if let Some(id) = &self.pin {
            if let Err(e) = self.store.close(id) {
                self.message = Some(e);
                cx.notify();
                return false;
            }
        }
        self.close_peers(cx);
        self.complete(None, cx);
        self.finish_overlay(cx);
        self.closed = true;
        w.remove_window();
        true
    }
    fn changed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.image_dirty = true;
        self.edit_changed(w, cx);
    }
    fn edit_changed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.saved = None;
        self.handled = false;
        self.edit_revision = self.edit_revision.wrapping_add(1);
        self.schedule_pin(w, cx);
        cx.notify();
    }
    fn group(&self) -> Group {
        match self
            .selected
            .and_then(|id| self.doc.objects.iter().find(|a| a.id == id).map(|a| a.tool))
            .or(self.tool)
        {
            Some(Tool::RegionOutline | Tool::RegionFill | Tool::Mosaic) => Group::Region,
            Some(Tool::Pen | Tool::Highlight) => Group::Pen,
            Some(Tool::Text) => Group::Text,
            Some(Tool::Number) => Group::Number,
            _ => Group::Arrow,
        }
    }
    fn toggle_tool(&mut self, group: Group, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool.is_some() && self.group() == group {
            self.finish_parameter_drag(w, cx);
            self.tool = None;
            self.selected = None;
            self.parameters = None;
            w.focus(&self.focus, cx);
            cx.notify();
        } else {
            self.choose(group, w, cx);
        }
    }
    fn choose(&mut self, g: Group, w: &mut Window, cx: &mut Context<Self>) {
        self.finish_parameter_drag(w, cx);
        if let Some(defaults) = &self.defaults {
            self.styles = defaults.borrow().value.styles.clone();
            self.region = defaults.borrow().value.region;
            self.pen = defaults.borrow().value.pen;
        }
        self.tool = Some(match g {
            Group::Arrow => Tool::Arrow,
            Group::Region => self.region,
            Group::Pen => self.pen,
            Group::Text => Tool::Text,
            Group::Number => Tool::Number,
        });
        self.style = self.styles[self.tool.unwrap() as usize].clone();
        self.selected = None;
        self.parameters = None;
        if let Some(menu) = &mut self.menu {
            menu.close_from = menu.progress(self.reduced);
            menu.closing = Some(Instant::now());
        }
        w.focus(&self.focus, cx);
        cx.notify();
    }
    fn run_item(&mut self, item: RadialItem, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(group) = Group::from_item(item) {
            self.choose(group, w, cx);
            return;
        }
        self.menu = None;
        match item {
            RadialItem::Copy => self.action(Action::Copy, w, cx),
            RadialItem::Pin => self.action(Action::Pin, w, cx),
            RadialItem::PinCopy => {
                self.handled = false;
                self.action(Action::CopyKeep, w, cx);
                if self.handled {
                    self.action(Action::Pin, w, cx);
                }
            }
            RadialItem::Save => self.action(Action::Save, w, cx),
            RadialItem::SaveAs => self.action(Action::SaveAs, w, cx),
            RadialItem::Close => self.action(Action::Close, w, cx),
            _ => unreachable!(),
        }
    }
    fn parameters(&mut self, g: Group, from_menu: bool, cx: &mut Context<Self>) {
        if self.parameter_drag.is_some() {
            return;
        }
        if g != self.group() || (self.selected.is_none() && self.tool.is_none()) {
            self.selected = None;
            self.tool = Some(match g {
                Group::Arrow => Tool::Arrow,
                Group::Region => self.region,
                Group::Pen => self.pen,
                Group::Text => Tool::Text,
                Group::Number => Tool::Number,
            });
            self.style = self.styles[self.tool.unwrap() as usize].clone();
        }
        self.parameters = Some(g);
        self.parameter_from_menu = from_menu;
        self.parameter_anchor = self.pointer;
        cx.notify();
    }
    fn dismiss_layer(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.double_click_selection = None;
        if self.drag.is_some() {
            self.cancel_drag(w, cx);
        } else if self.parameters.take().is_some() {
            if !self.parameter_from_menu {
                self.menu = None;
            }
            w.focus(&self.focus, cx);
        } else if let Some(menu) = &mut self.menu {
            if menu.closing.is_some() {
                self.menu = None;
            } else {
                menu.close_from = menu.progress(self.reduced);
                menu.closing = Some(Instant::now());
            }
        } else if self.text_target.take().is_some() {
            w.focus(&self.focus, cx);
        } else if self.tool.is_some() || self.selected.is_some() {
            self.tool = None;
            self.selected = None;
        } else {
            self.close(w, cx);
        }
        cx.notify();
    }
    fn begin_text(
        &mut self,
        id: Option<u64>,
        at: ImagePoint,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = id
            .and_then(|id| self.doc.objects.iter().find(|a| a.id == id))
            .map(|a| a.text.clone())
            .unwrap_or_default();
        self.input.update(cx, |i, cx| i.set_value(value, w, cx));
        self.text_target = Some((id, at));
        let focus = self.input.read(cx).focus_handle(cx);
        w.focus(&focus, cx);
        cx.notify();
    }
    fn commit_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some((id, at)) = self.text_target.take() else {
            return;
        };
        let text = self.input.read(cx).value().to_string();
        if let Some(id) = id {
            self.doc.update(id, |a| a.text = text);
        } else if !text.is_empty() {
            let mut a = Annotation::new(Tool::Text, at, self.style.clone());
            a.text = text;
            self.selected = Some(self.doc.add(a));
        }
        w.focus(&self.focus, cx);
        self.changed(w, cx);
    }
    fn pointer_down(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.trace_input();
        let first_selection = self.double_click_selection.take();
        self.pointer = [e.position.x.as_f32(), e.position.y.as_f32()];
        self.shift_color_pending = false;
        if self.parameters.is_some() {
            self.dismiss_layer(w, cx);
            cx.stop_propagation();
            return;
        }
        if let Some(m) = &self.menu {
            if let Some(g) = m.hit(self.pointer, false) {
                self.run_item(g, w, cx);
            } else {
                if let Some(menu) = &mut self.menu {
                    menu.close_from = menu.progress(self.reduced);
                    menu.closing = Some(Instant::now());
                }
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        if self.text_target.is_some() {
            self.commit_text(w, cx);
            return;
        }
        w.focus(&self.focus, cx);
        let p = self.image_point(e.position, w);
        if self.selection_complete.is_some()
            && self.selected_area
            && e.click_count >= 2
            && self.doc.selection.contains(p)
        {
            self.action(Action::Confirm, w, cx);
            return;
        }
        if !self.selected_area {
            self.update_candidate_at(w);
            self.candidate_motion = None;
            self.drag = Some(Drag::Select { start: p });
            self.doc.selection = Rect::from_points(p, p);
            cx.notify();
            return;
        }
        let r = self.doc.selection;
        let scale = self.transform(w).0;
        let corner = [
            ImagePoint::new(r.x, r.y),
            ImagePoint::new(r.x + r.width, r.y),
            ImagePoint::new(r.x + r.width, r.y + r.height),
            ImagePoint::new(r.x, r.y + r.height),
        ]
        .iter()
        .position(|a| (p.x - a.x).hypot(p.y - a.y) < 8. / scale);
        let hit = self.doc.hit_test(p, 6. / scale);
        if self.selection_complete.is_none()
            && self.pin.is_none()
            && self.drag.is_none()
            && !matches!(self.tool, Some(Tool::Text | Tool::Number))
            && r.contains(p)
            && corner.is_none()
            && hit.is_none()
        {
            if e.click_count == 1 {
                self.double_click_selection = Some(r);
            } else if e.click_count == 2 && first_selection == Some(r) {
                self.action(Action::Copy, w, cx);
                return;
            }
        }
        if self.tool.is_none()
            && let Some(id) = hit
        {
            self.selected = Some(id);
            self.tool = None;
            if let Some(a) = self.doc.objects.iter().find(|a| a.id == id) {
                self.style = a.style.clone();
                if matches!(
                    a.tool,
                    Tool::RegionOutline | Tool::RegionFill | Tool::Mosaic
                ) {
                    self.region = a.tool;
                }
                if matches!(a.tool, Tool::Pen | Tool::Highlight) {
                    self.pen = a.tool;
                }
            }
            if e.click_count >= 2
                && self
                    .doc
                    .objects
                    .iter()
                    .any(|a| a.id == id && a.tool == Tool::Text)
            {
                self.begin_text(Some(id), p, w, cx);
                return;
            }
            let original = self
                .doc
                .objects
                .iter()
                .find(|a| a.id == id)
                .unwrap()
                .clone();
            self.drag = Some(Drag::MoveObject { start: p, original });
            cx.notify();
            return;
        }
        self.selected = None;
        if let Some(tool) = self.tool {
            if tool == Tool::Text {
                self.begin_text(None, p, w, cx);
                return;
            }
            let mut object = Annotation::new(tool, p, self.style.clone());
            if tool == Tool::Number {
                object.number = self
                    .doc
                    .objects
                    .iter()
                    .filter(|a| a.tool == Tool::Number)
                    .map(|a| a.number)
                    .max()
                    .unwrap_or(0)
                    + 1;
                self.selected = Some(self.doc.add(object));
                self.changed(w, cx);
                return;
            }
            self.drag = Some(Drag::Draw { object });
            return;
        }
        if self.pin.is_none() {
            if let Some(handle) = corner {
                self.drag = Some(Drag::Resize {
                    original: r,
                    handle,
                });
            } else if r.contains(p) {
                self.drag = Some(Drag::MoveSelection {
                    start: p,
                    original: r,
                });
            } else {
                self.drag = Some(Drag::ResizeFromOutside {
                    original: r,
                    start: p,
                });
                self.doc.selection = selection::resize_from_outside(r, p, p);
            }
        }
        cx.notify();
    }
    fn refresh_candidate(&mut self) {
        let candidate = self.candidate_point.and_then(|at| {
            let items = self.candidates.candidates_at(at.0, at.1);
            if let Some(choice) = &self.candidate_choice {
                if let Some(index) = items.iter().position(|candidate| {
                    candidate.bounds == choice.bounds
                        && candidate.window_id == choice.window_id
                        && candidate.is_element == choice.is_element
                }) {
                    self.candidate_index = index;
                } else {
                    self.candidate_choice = None;
                    self.candidate_index = 0;
                }
            }
            items
                .get(self.candidate_index % items.len().max(1))
                .cloned()
        });
        let next = candidate.map(|c| {
            Rect {
                x: (c.bounds.x - self.desktop.x) as f32,
                y: (c.bounds.y - self.desktop.y) as f32,
                width: c.bounds.width as f32,
                height: c.bounds.height as f32,
            }
            .clipped(self.doc.source.width, self.doc.source.height)
        });
        if next != self.candidate {
            let now = Instant::now();
            let presented = self
                .candidate_motion
                .as_ref()
                .map(|motion| motion.sample(now))
                .or(self.candidate);
            self.candidate_motion = if self.reduced {
                None
            } else {
                presented
                    .zip(next)
                    .map(|(from, to)| selection::CandidateMotion::new(from, to, now))
            };
            self.candidate = next;
        }
    }
    fn update_candidate_at(&mut self, w: &Window) {
        let p = self.image_point(point(px(self.pointer[0]), px(self.pointer[1])), w);
        let at = (self.desktop.x + p.x as i32, self.desktop.y + p.y as i32);
        if self.candidate_point == Some(at) {
            return;
        }
        if self.candidate.is_none_or(|r| !r.contains(p)) {
            self.candidate_index = 0;
            self.candidate_choice = None;
        }
        self.candidate_point = Some(at);
        self.refresh_candidate();
    }
    fn cancel_drag(&mut self, _w: &Window, _cx: &mut Context<Self>) {
        #[cfg(windows)]
        if self.monitor_selection && matches!(self.drag, Some(Drag::Select { .. })) {
            self.update_followers(None, _cx);
            native::release_overlay_capture(_w);
        }
        self.double_click_selection = None;
        match self.drag.take() {
            Some(
                Drag::Resize { original, .. }
                | Drag::MoveSelection { original, .. }
                | Drag::ResizeFromOutside { original, .. },
            ) => self.doc.selection = original,
            Some(Drag::MoveObject { original, .. }) => {
                if let Some(a) = self.doc.objects.iter_mut().find(|a| a.id == original.id) {
                    *a = original;
                }
                self.image_dirty = true;
            }
            _ => {}
        }
    }
    fn pointer_move(&mut self, e: &MouseMoveEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.trace_input();
        self.pointer = [e.position.x.as_f32(), e.position.y.as_f32()];
        if let Some(g) = self.parameter_drag {
            let (x, panel_width) = property_span(self.parameter_anchor[0], self.viewport(w)[0]);
            let slider_width = (panel_width - 28.).max(1.);
            let (min, max) = self.parameter_limits(g);
            let value = (min
                + (self.pointer[0] - x - 14.).clamp(0., slider_width) / slider_width * (max - min))
                .round();
            self.set_parameter_value(g, value, false, w, cx);
            return;
        }
        if self.parameters.is_some() {
            return;
        }
        if let Some(menu) = &mut self.menu {
            if menu.closing.is_none() {
                let active = menu.hit(self.pointer, menu.held);
                if active != menu.active {
                    menu.active = active;
                    cx.notify();
                }
            }
            return;
        }
        let p = self.image_point(e.position, w);
        match &mut self.drag {
            Some(Drag::Select { start }) => {
                if self.doc.selection.width == 0.
                    && self.doc.selection.height == 0.
                    && *start != p
                    && let Some(trigger) = self.entry_trace
                {
                    eprintln!(
                        "capture_trace phase=first_drag_update elapsed_ms={}",
                        trigger.elapsed().as_millis()
                    );
                }
                self.doc.selection = Rect::from_points(*start, p)
                    .clipped(self.doc.source.width, self.doc.source.height);
                #[cfg(windows)]
                self.update_followers(Some(self.doc.selection), cx);
            }
            Some(Drag::Resize { original, handle }) => {
                let r = *original;
                let opposite = match handle {
                    0 => ImagePoint::new(r.x + r.width, r.y + r.height),
                    1 => ImagePoint::new(r.x, r.y + r.height),
                    2 => ImagePoint::new(r.x, r.y),
                    _ => ImagePoint::new(r.x + r.width, r.y),
                };
                self.doc.selection = Rect::from_points(opposite, p);
            }
            Some(Drag::MoveSelection { start, original }) => {
                let mut r = *original;
                r.x = (r.x + p.x - start.x).clamp(0., self.doc.source.width as f32 - r.width);
                r.y = (r.y + p.y - start.y).clamp(0., self.doc.source.height as f32 - r.height);
                self.doc.selection = r;
            }
            Some(Drag::ResizeFromOutside { original, start }) => {
                self.doc.selection = selection::resize_from_outside(*original, *start, p);
            }
            Some(Drag::MoveObject { start, original }) => {
                if let Some(a) = self.doc.objects.iter_mut().find(|a| a.id == original.id) {
                    *a = original.clone();
                    for at in &mut a.points {
                        at.x += p.x - start.x;
                        at.y += p.y - start.y;
                    }
                }
                self.image_dirty = true;
            }
            Some(Drag::Draw { object }) => {
                if matches!(object.tool, Tool::Pen | Tool::Highlight) {
                    if object
                        .points
                        .last()
                        .is_none_or(|a| (a.x - p.x).hypot(a.y - p.y) > 1.)
                    {
                        object.points.push(p);
                    }
                } else {
                    object.points.truncate(1);
                    object.points.push(p);
                }
            }
            None => {
                if !self.selected_area {
                    self.update_candidate_at(w);
                }
            }
        }
        cx.notify();
    }
    fn finish_parameter_drag(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.parameter_drag.take().is_none() {
            return false;
        }
        self.remember_properties();
        self.changed(w, cx);
        true
    }
    fn pointer_up(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.finish_parameter_drag(w, cx) {
            return;
        }
        if self.drag.is_some() {
            self.pointer_move(
                &MouseMoveEvent {
                    position: e.position,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                },
                w,
                cx,
            );
        }
        let Some(drag) = self.drag.take() else {
            return;
        };
        let edits_pixels = matches!(drag, Drag::MoveObject { .. } | Drag::Draw { .. });
        match drag {
            Drag::MoveObject { original, .. } => {
                if let Some(edited) = self
                    .doc
                    .objects
                    .iter()
                    .find(|a| a.id == original.id)
                    .cloned()
                {
                    if edited != original {
                        let id = original.id;
                        if let Some(a) = self.doc.objects.iter_mut().find(|a| a.id == id) {
                            *a = original;
                        }
                        self.doc.update(id, |a| *a = edited);
                    }
                }
            }
            Drag::Resize { original, .. }
            | Drag::MoveSelection { original, .. }
            | Drag::ResizeFromOutside { original, .. } => {
                let selection = self.doc.selection;
                self.doc.selection = original;
                self.doc.set_selection(selection);
            }
            Drag::Draw { object } => {
                if object.points.iter().all(|p| *p == object.points[0]) {
                    cx.notify();
                    return;
                }
                self.double_click_selection = None;
                self.selected = Some(self.doc.add(object));
            }
            Drag::Select { .. } => {
                if self.doc.selection.width < 3. || self.doc.selection.height < 3. {
                    if let Some(r) = self.candidate {
                        self.doc.selection = r;
                    }
                }
                self.selected_area =
                    self.doc.selection.width >= 1. && self.doc.selection.height >= 1.;
                if self.selected_area {
                    self.close_peers(cx);
                } else {
                    #[cfg(windows)]
                    self.update_followers(None, cx);
                }
            }
        }
        // The overlay displays the full frozen image. Only its mask changes with the selection.
        self.image_dirty |= edits_pixels;
        self.edit_changed(w, cx);
    }
    fn key_down(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.trace_input();
        self.shift_color_pending = false;
        let key = e.keystroke.key.as_str();
        let mods = e.keystroke.modifiers;
        let field = self.input.read(cx).focus_handle(cx).is_focused(w);
        if field {
            let composing = self
                .input
                .update(cx, |i, cx| i.marked_text_range(w, cx).is_some());
            if composing {
                return;
            }
            if key == "escape" {
                self.text_target = None;
                w.focus(&self.focus, cx);
                cx.stop_propagation();
                cx.notify();
            } else if key == "enter" {
                self.commit_text(w, cx);
                cx.stop_propagation();
            }
            return;
        }
        let primary = if cfg!(target_os = "macos") {
            mods.platform
        } else {
            mods.control
        };
        if self.magnifier_keys_active()
            && !mods.control
            && !mods.platform
            && !mods.alt
            && !mods.shift
        {
            if e.is_held && matches!(key, "c" | "p") {
                cx.stop_propagation();
                return;
            }
            if key == "c" {
                let (_, color) = self.sample_pixel(w);
                cx.write_to_clipboard(ClipboardItem::new_string(self.color_format.label(color)));
                let stamp = Instant::now();
                self.color_copied_at = Some(stamp);
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(900))
                        .await;
                    let _ = this.update(cx, |v, cx| {
                        if v.color_copied_at == Some(stamp) {
                            v.color_copied_at = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if key == "p" {
                self.relative_coordinates = !self.relative_coordinates;
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
        if key == "tab" && !mods.control && !self.selected_area {
            if let Some(at) = self.candidate_point {
                let items = self.candidates.candidates_at(at.0, at.1);
                let count = items.len();
                if count > 0 {
                    self.candidate_index =
                        (self.candidate_index + if mods.shift { count - 1 } else { 1 }) % count;
                    self.candidate_choice = items.get(self.candidate_index).cloned();
                    self.refresh_candidate();
                    cx.notify();
                }
            }
            cx.stop_propagation();
            return;
        }
        if key == "tab"
            && mods.control
            && self.radial
            && self.selected_area
            && self.pin.is_none()
            && self.selection_complete.is_none()
        {
            if e.is_held {
                return;
            }
            self.parameters = None;
            let resume = self
                .menu
                .as_ref()
                .filter(|m| m.closing.is_some())
                .map(|m| m.progress(self.reduced));
            let mut menu = Menu::new(self.pointer, self.viewport(w));
            menu.layout = self.radial_layout;
            menu.chinese = self.language == Language::Chinese;
            if let Some(progress) = resume {
                menu.opened = Instant::now()
                    - Duration::from_secs_f32(
                        progress
                            * (if self.reduced {
                                radial::REDUCED_MS
                            } else {
                                radial::ENTER_MS
                            }) as f32
                            / 1000.,
                    );
            }
            self.menu = Some(menu);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if !primary && !mods.alt && !mods.shift && self.pin.is_none() {
            if key == "f" {
                self.action(Action::Assist, w, cx);
                cx.stop_propagation();
                return;
            }
            if key == "i" {
                self.action(Action::Pointer, w, cx);
                cx.stop_propagation();
                return;
            }
            if matches!(key, "f1" | "?") {
                self.action(Action::Help, w, cx);
                cx.stop_propagation();
                return;
            }
        }
        if self.menu.is_some() {
            if key == "escape" {
                self.dismiss_layer(w, cx);
            } else if let Ok(index) = key.parse::<usize>() {
                if (1..=8).contains(&index) {
                    if let Some(item) = self.radial_layout.0[index - 1] {
                        self.run_item(item, w, cx);
                    }
                }
            }
            cx.stop_propagation();
            return;
        }
        if key == "escape" {
            self.dismiss_layer(w, cx);
            cx.stop_propagation();
            return;
        }
        if self.selection_complete.is_some() {
            if key == "enter" && self.selected_area {
                let rect = self.physical_selection();
                self.complete(Some(rect), cx);
                self.closed = true;
                w.remove_window();
            }
            return;
        }
        let action = match (key, primary, mods.shift) {
            ("c", true, _) => Some(Action::CopyKeep),
            ("s", true, true) => Some(Action::SaveAs),
            ("s", true, false) => Some(Action::Save),
            ("z", true, true) => Some(Action::Redo),
            ("z", true, false) => Some(Action::Undo),
            ("y", true, _) => Some(Action::Redo),
            ("delete" | "backspace", false, _) => Some(Action::Delete),
            ("p", false, _) => Some(Action::Parameters),
            ("enter", false, _) => Some(Action::Copy),
            _ => None,
        };
        if let Some(action) = action {
            self.action(action, w, cx);
            cx.stop_propagation();
        } else if self.selected_area
            && !mods.control
            && !mods.platform
            && !mods.alt
            && !mods.shift
            && !e.is_held
            && self.drag.is_none()
            && let Ok(index) = key.parse::<usize>()
            && let Some(slot) = index.checked_sub(1)
        {
            if self.radial && self.pin.is_none() {
                if let Some(&Some(item)) = self.radial_layout.0.get(slot) {
                    self.run_item(item, w, cx);
                    cx.stop_propagation();
                }
            } else if let Some(&group) = Group::ALL.get(slot) {
                self.choose(group, w, cx);
                cx.stop_propagation();
            }
        }
    }
    fn key_up(&mut self, e: &KeyUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.key == "tab" {
            let choice = self
                .menu
                .as_ref()
                .filter(|m| m.held)
                .and_then(|m| m.hit(self.pointer, true));
            if let Some(g) = choice {
                self.run_item(g, w, cx);
            } else if let Some(m) = &mut self.menu {
                m.held = false;
            }
            cx.stop_propagation();
            cx.notify();
        }
    }
    fn modifiers_changed(
        &mut self,
        e: &ModifiersChangedEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_shift = std::mem::replace(&mut self.shift_color_down, e.shift);
        let field = self.input.read(cx).focus_handle(cx).is_focused(w);
        if field || !self.magnifier_keys_active() || e.control || e.platform || e.alt {
            self.shift_color_pending = false;
            return;
        }
        if e.shift && !was_shift {
            self.shift_color_pending = true;
        } else if !e.shift && was_shift && std::mem::take(&mut self.shift_color_pending) {
            self.color_format.toggle();
            self.color_copied_at = None;
            cx.notify();
        }
    }
    fn trace_input(&mut self) {
        if !self.input_traced {
            if let Some(started) = self.entry_trace {
                eprintln!(
                    "capture_trace phase=first_input_dispatch elapsed_ms={}",
                    started.elapsed().as_millis()
                );
                self.input_traced = true;
            }
        }
    }
    fn action(&mut self, a: Action, w: &mut Window, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        if self.busy && matches!(a, Action::Copy | Action::CopyKeep) {
            self.message = Some(
                self.language
                    .text("正在保存，请稍后复制", "Saving; try copying again shortly")
                    .into(),
            );
            cx.notify();
            return;
        }
        if matches!(
            a,
            Action::Copy | Action::CopyKeep | Action::Save | Action::SaveAs | Action::Pin
        ) && self.drag.is_some()
        {
            self.pointer_up(
                &MouseUpEvent {
                    position: point(px(self.pointer[0]), px(self.pointer[1])),
                    ..Default::default()
                },
                w,
                cx,
            );
        }
        if matches!(
            a,
            Action::Copy | Action::CopyKeep | Action::Save | Action::SaveAs | Action::Pin
        ) && self.text_target.is_some()
        {
            self.commit_text(w, cx);
        }
        match a {
            Action::Pointer | Action::Assist | Action::Help => {
                if self.selection_saving {
                    return;
                }
                let mut next = self.selection_controls;
                match a {
                    Action::Pointer => next.pointer = !next.pointer,
                    Action::Assist => next.assist = !next.assist,
                    _ => next.help = !next.help,
                }
                if matches!(a, Action::Pointer) && next.pointer && self.pointer_error.is_some() {
                    self.message = self.pointer_error.clone();
                    cx.notify();
                    return;
                }
                let Some(handler) = self.selection_handler.clone() else {
                    self.message = Some("E_SCREEN_SETTINGS_READ: preferences unavailable".into());
                    cx.notify();
                    return;
                };
                self.selection_saving = true;
                let weak = cx.weak_entity();
                cx.defer(move |cx| {
                    let result = handler(next, cx);
                    let _ = weak.update(cx, |v, cx| {
                        v.selection_saving = false;
                        match result {
                            Ok(()) => {
                                v.apply_selection_options(next);
                                v.message = None;
                            }
                            Err(error) => v.message = Some(error),
                        }
                        cx.notify();
                    });
                });
                cx.notify();
            }
            Action::Record => {
                if self.busy {
                    return;
                }
                if self.text_target.is_some() {
                    self.commit_text(w, cx);
                }
                if let Some(handler) = self.recording_handler.clone() {
                    match handler(self.selected_area.then(|| self.physical_selection()), cx) {
                        Ok(()) => {
                            self.menu = None;
                            self.parameters = None;
                            self.close_peers(cx);
                            if w.is_visible() {
                                w.minimize_window();
                            }
                            self.finish_overlay(cx);
                        }
                        Err(error) => self.message = Some(error),
                    }
                }
                cx.notify();
            }
            Action::Back => self.dismiss_layer(w, cx),
            Action::Confirm => {
                if self.selected_area && self.selection_complete.is_some() {
                    let rect = self.physical_selection();
                    self.complete(Some(rect), cx);
                    self.closed = true;
                    w.remove_window();
                }
            }
            Action::Tools => {
                self.pin_tools = !self.pin_tools;
                cx.notify();
            }
            Action::Close => {
                self.close(w, cx);
            }
            Action::Parameters => self.parameters(self.group(), false, cx),
            Action::Undo => {
                self.doc.undo();
                self.selected = None;
                self.changed(w, cx);
            }
            Action::Redo => {
                self.doc.redo();
                self.selected = None;
                self.changed(w, cx);
            }
            Action::Delete => {
                if let Some(id) = self.selected.take() {
                    self.doc.remove(id);
                    self.changed(w, cx);
                }
            }
            Action::Copy | Action::CopyKeep => match self.render_pixels(false) {
                Ok(image) => {
                    let image = PixelImage {
                        width: image.width,
                        height: image.height,
                        rgba: image.rgba,
                    };
                    #[cfg(test)]
                    let result = match &self.copy_image {
                        Some(copy) => copy(&image),
                        None => screen_capture::copy_image(&image),
                    };
                    #[cfg(not(test))]
                    let result = screen_capture::copy_image(&image);
                    match result {
                        Ok(()) => {
                            self.handled = true;
                            self.message = Some(self.language.text("已复制", "Copied").into());
                            if matches!(a, Action::Copy) && self.pin.is_none() {
                                self.close(w, cx);
                            }
                            cx.notify();
                        }
                        Err(e) => {
                            self.message = Some(e);
                            cx.notify();
                        }
                    }
                }
                Err(e) => {
                    self.message = Some(e);
                    cx.notify();
                }
            },
            Action::Save => self.export(None, w, cx),
            Action::SaveAs => {
                if self.busy {
                    return;
                }
                self.busy = true;
                let pick = cx.prompt_for_new_path(&self.output_dir, Some("Screenshot.png"));
                cx.spawn_in(w, async move |this, cx| {
                    let result = pick.await;
                    let _ = this.update_in(cx, |v, w, cx| {
                        v.busy = false;
                        match result {
                            Ok(Ok(Some(path))) => v.export(Some(path), w, cx),
                            Ok(Ok(None)) => {}
                            Ok(Err(error)) => v.message = Some(error.to_string()),
                            Err(error) => v.message = Some(error.to_string()),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Action::Pin => {
                if self.pin.is_some() {
                    return;
                }
                let b = w.bounds();
                let r = self.doc.selection;
                let screen = self.screen_rect(r, w);
                let scale = w.scale_factor();
                let placement = PinPlacement {
                    bounds: [
                        b.origin.x.as_f32() + screen[0],
                        b.origin.y.as_f32() + screen[1],
                        (r.width / scale).clamp(180., 1000.),
                        (r.height / scale + 38.).clamp(140., 800.),
                    ],
                    zoom: 1.,
                    display: w
                        .display(cx)
                        .and_then(|d| d.uuid().ok())
                        .map(|id| *id.as_bytes()),
                };
                let document = match self.pin_document() {
                    Ok(doc) => doc,
                    Err(error) => {
                        self.message = Some(error);
                        cx.notify();
                        return;
                    }
                };
                match self.store.reserve_id() {
                    Ok(id) => {
                        self.close_peers(cx);
                        self.finish_overlay(cx);
                        self.doc = document;
                        self.pin = Some(id);
                        self.menu = None;
                        self.parameters = None;
                        self.tool = None;
                        let bounds = recover_bounds(placement.bounds, placement.display, cx);
                        let handle = self.handle;
                        let weak = cx.weak_entity();
                        cx.defer(move |cx| {
                            let _ = handle.update(cx, |_, w, cx| {
                                if let Err(error) = native::promote_pin(w)
                                    .and_then(|()| native::place(w, bounds, cx))
                                {
                                    let _ = weak.update(cx, |v, cx| {
                                        v.message = Some(error);
                                        cx.notify();
                                    });
                                }
                            });
                        });
                        self.changed(w, cx);
                    }
                    Err(e) => {
                        self.message = Some(e);
                        cx.notify();
                    }
                }
            }
        }
    }
    fn export(&mut self, path: Option<PathBuf>, _w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let image = match self.render_pixels(false) {
            Ok(i) => i,
            Err(e) => {
                self.export_failed = true;
                self.message = Some(e);
                cx.notify();
                return;
            }
        };
        let path = path.unwrap_or_else(|| {
            self.output_dir.join(format!(
                "Screenshot-{}.png",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ))
        });
        self.busy = true;
        let revision = self.edit_revision;
        let work = cx
            .background_executor()
            .spawn(async move { write_png(&image, &path).map(|()| path) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |v, cx| {
                v.busy = false;
                match result {
                    Ok(path) => {
                        v.export_failed = false;
                        v.handled = v.edit_revision == revision;
                        v.saved = Some(path);
                        v.message = Some(v.language.text("已保存", "Saved").into());
                    }
                    Err(e) => {
                        v.export_failed = true;
                        v.message = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn apply_selection_options(&mut self, next: SelectionOptions) {
        if self.pin.is_none() && self.selection_controls.pointer != next.pointer {
            self.saved = None;
            self.handled = false;
            self.edit_revision = self.edit_revision.wrapping_add(1);
            self.image_dirty = true;
        }
        self.selection_controls = next;
    }
    fn pointer_for_output(&self) -> Result<Option<&pointer::PointerStamp>, String> {
        if self.pin.is_some() || !self.selection_controls.pointer {
            return Ok(None);
        }
        if let Some(error) = &self.pointer_error {
            return Err(error.clone());
        }
        Ok(self.pointer_stamp.as_deref())
    }
    fn pin_document(&self) -> Result<Document, String> {
        let stamp = self.pointer_for_output()?;
        let mut doc = self.doc.cropped_for_pin()?;
        if let Some(stamp) = stamp {
            stamp.paint(Arc::make_mut(&mut doc.source), self.physical_selection());
        }
        Ok(doc)
    }
    fn render_pixels(&self, full: bool) -> Result<ImageData, String> {
        let stamp = self.pointer_for_output()?;
        self.doc.render_with_underlay(full, |image, cropped| {
            if let Some(stamp) = stamp {
                stamp.paint(
                    image,
                    if cropped {
                        self.physical_selection()
                    } else {
                        self.desktop
                    },
                );
            }
        })
    }
}
fn render_image(mut image: ImageData) -> Arc<RenderImage> {
    swap_red_blue(&mut image.rgba);
    render_bgra(image)
}
fn render_bgra(image: ImageData) -> Arc<RenderImage> {
    Arc::new(RenderImage::new(vec![image::Frame::new(
        image::RgbaImage::from_raw(image.width, image.height, image.rgba).unwrap(),
    )]))
}
fn recover_bounds(saved: [f32; 4], preferred: Option<[u8; 16]>, cx: &App) -> Bounds<Pixels> {
    let displays = cx.displays();
    let mut bounds = Bounds::new(
        point(px(saved[0]), px(saved[1])),
        size(
            px(saved[2].clamp(180., 4000.)),
            px(saved[3].clamp(140., 3000.)),
        ),
    );
    if let Some(display) = displays
        .iter()
        .find(|d| preferred.is_some() && d.uuid().ok().map(|id| *id.as_bytes()) == preferred)
        .or_else(|| {
            displays
                .iter()
                .find(|d| d.bounds().contains(&bounds.origin))
        })
        .or_else(|| displays.iter().find(|d| d.bounds().intersects(&bounds)))
        .or(displays.first())
    {
        let available = display.visible_bounds();
        bounds.size.width = bounds.size.width.min(available.size.width);
        bounds.size.height = bounds.size.height.min(available.size.height);
        bounds.origin.x = bounds
            .origin
            .x
            .max(available.left())
            .min(available.right() - bounds.size.width);
        bounds.origin.y = bounds
            .origin
            .y
            .max(available.top())
            .min(available.bottom() - bounds.size.height);
    }
    bounds
}
fn display_source_rect(
    display: &dyn PlatformDisplay,
    desktop: PixelRect,
    mappings: &[DisplayMapping],
) -> Result<Rect, String> {
    let id = u64::from(display.id());
    let mapping = mappings
        .iter()
        .find(|m| m.id == id)
        .ok_or("Screenshot display mapping unavailable; retry capture")?;
    Ok(Rect {
        x: (mapping.physical.x - desktop.x) as f32,
        y: (mapping.physical.y - desktop.y) as f32,
        width: mapping.physical.width as f32,
        height: mapping.physical.height as f32,
    }
    .clipped(desktop.width, desktop.height))
}
fn write_png(image: &ImageData, path: &Path) -> Result<(), String> {
    use std::io::Write;
    image.validate()?;
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("Choose a destination directory")?;
    let mut pending = tempfile::Builder::new()
        .prefix(".ameow-screenshot-")
        .tempfile_in(directory)
        .map_err(|e| format!("Save failed; choose Save as or retry: {e}"))?;
    let encoder = image::codecs::png::PngEncoder::new(pending.as_file_mut());
    image::ImageEncoder::write_image(
        encoder,
        &image.rgba,
        image.width,
        image.height,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|e| format!("Encode screenshot: {e}"))?;
    pending.flush().map_err(|e| e.to_string())?;
    pending.as_file().sync_all().map_err(|e| e.to_string())?;
    pending.persist_noclobber(path).map_err(|e| {
        format!(
            "Save failed; existing files are preserved. Choose Save as or retry: {}",
            e.error
        )
    })?;
    Ok(())
}

#[cfg(test)]
mod output_tests {
    use super::{ImageData, write_png};
    #[test]
    fn png_output_preserves_existing_files_and_missing_directory_can_retry() {
        let root = tempfile::tempdir().unwrap();
        let image = ImageData {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 128, 255, 255],
        };
        let destination = root.path().join("saved.png");
        std::fs::write(&destination, b"existing file").unwrap();
        assert!(write_png(&image, &destination).is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), b"existing file");
        let recovered = root.path().join("recovered").join("retry.png");
        assert!(write_png(&image, &recovered).is_err());
        std::fs::create_dir(recovered.parent().unwrap()).unwrap();
        write_png(&image, &recovered).unwrap();
        let decoded = image::open(&recovered).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (2, 1));
        assert_eq!(decoded.as_raw(), &image.rgba);
    }
}

impl CaptureEditor {
    fn selection_button(
        &self,
        id: &'static str,
        label: &'static str,
        action: Action,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        div()
            .id(id)
            .aria_label(label)
            .h(px(28.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(6.))
            .bg(if active {
                p.blue.opacity(0.10)
            } else {
                transparent_black()
            })
            .text_color(if active { p.blue } else { p.primary_text() })
            .text_size(px(12.))
            .hover(|s| s.bg(m.well()))
            .opacity(if self.selection_saving { 0.6 } else { 1. })
            .on_click(cx.listener(move |v, _, w, cx| v.action(action, w, cx)))
            .child(label)
            .into_any_element()
    }
    fn capture_controls(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.pin.is_some()
            || (self.selection_handler.is_none() && self.recording_handler.is_none())
        {
            return None;
        }
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        let mut bar = div()
            .id("capture-options")
            .absolute()
            .top(px(12.))
            .left(px(12.))
            .flex()
            .items_center()
            .gap(px(4.))
            .p(px(4.))
            .rounded(px(10.))
            .bg(m.settings_film())
            .border_1()
            .border_color(m.control_edge())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if self.selection_complete.is_none() && self.recording_handler.is_some() {
            bar = bar
                .child(
                    div()
                        .px(px(8.))
                        .text_size(px(13.))
                        .text_color(p.blue)
                        .child(self.language.text("截图", "Screenshot")),
                )
                .child(self.button(
                    "capture-record",
                    self.language.text("录屏", "Record"),
                    Action::Record,
                    cx,
                ));
        }
        if self.selection_handler.is_some() {
            if self.selection_complete.is_none() {
                bar = bar.child(self.selection_button(
                    "capture-pointer",
                    self.language.text("包含指针", "Pointer"),
                    Action::Pointer,
                    self.selection_controls.pointer,
                    cx,
                ));
            }
            bar = bar
                .child(self.selection_button(
                    "capture-assist",
                    self.language.text("定位辅助", "Magnifier"),
                    Action::Assist,
                    self.selection_controls.assist,
                    cx,
                ))
                .child(self.selection_button(
                    "capture-help",
                    self.language.text("快捷键帮助", "Shortcut help"),
                    Action::Help,
                    self.selection_controls.help,
                    cx,
                ));
        }
        Some(bar.into_any_element())
    }
    fn magnifier_visible(&self) -> bool {
        self.has_controls()
            && self.pin.is_none()
            && self.selection_controls.assist
            && self.shows_size_badge()
            && self.menu.is_none()
            && self.parameters.is_none()
            && self.text_target.is_none()
            && self.tool.is_none()
            && self.selected.is_none()
    }
    fn magnifier_inside_view(&self, _w: &Window) -> bool {
        #[cfg(windows)]
        if self.monitor_selection {
            let [width, height] = self.viewport(_w);
            return (0.0..width).contains(&self.pointer[0])
                && (0.0..height).contains(&self.pointer[1]);
        }
        true
    }
    fn magnifier_keys_active(&self) -> bool {
        self.magnifier_visible() && !self.busy
    }
    fn sample_pixel(&self, w: &Window) -> ([u32; 2], [u8; 3]) {
        let point = self.image_point(point(px(self.pointer[0]), px(self.pointer[1])), w);
        let x = (point.x.floor() as u32).min(self.doc.source.width - 1);
        let y = (point.y.floor() as u32).min(self.doc.source.height - 1);
        let at = (y as usize * self.doc.source.width as usize + x as usize) * 4;
        ([x, y], self.doc.source.rgba[at..at + 3].try_into().unwrap())
    }
    fn shows_size_badge(&self) -> bool {
        !self.selected_area
            || self.selection_complete.is_some()
            || matches!(
                self.drag,
                Some(
                    Drag::Resize { .. }
                        | Drag::ResizeFromOutside { .. }
                        | Drag::MoveSelection { .. }
                )
            )
    }
    fn magnifier_origin(&self, w: &Window) -> [f32; 2] {
        let viewport = self.viewport(w);
        let selection = if self.selected_area || matches!(self.drag, Some(Drag::Select { .. })) {
            Some(self.doc.selection)
        } else {
            self.candidate
        };
        let selection_rect = selection.map(|r| self.screen_rect(r, w));
        let avoid = selection.zip(selection_rect).map(|(r, rect)| {
            if !self.shows_size_badge() {
                return rect;
            }
            let [x, y, width, height] = rect;
            let [badge_x, badge_top] = selection::badge_anchor(rect, viewport[1]);
            let dimensions = self.source_dimensions(r);
            let badge_width = dimensions.chars().count() as f32 * 8. + 16.;
            let badge_left = badge_x.min((viewport[0] - badge_width - 8.).max(8.));
            let left = x.min(badge_left);
            let top = y.min(badge_top);
            [
                left,
                top,
                (x + width).max(badge_left + badge_width) - left,
                (y + height).max(badge_top + selection::BADGE_HEIGHT) - top,
            ]
        });
        let mut at = selection::panel_origin(self.pointer, viewport, avoid);
        if let Some(rect) =
            selection_rect.filter(|_| self.selected_area && self.selection_complete.is_none())
        {
            let (below, y, height) = self.overlay_toolbar_position(rect, viewport);
            let top = if below { y } else { y - height };
            let bottom = top + height;
            let panel_height = selection::PANEL_SIZE[1];
            if at[1] < bottom && at[1] + panel_height > top {
                let before = top - panel_height - 4.;
                let after = bottom + 4.;
                if let Some(clear) = [before, after]
                    .into_iter()
                    .filter(|y| *y >= 8. && *y + panel_height <= viewport[1] - 8.)
                    .min_by(|a, b| (a - at[1]).abs().total_cmp(&(b - at[1]).abs()))
                {
                    at[1] = clear;
                }
            }
        }
        at
    }
    fn source_dimensions(&self, r: Rect) -> String {
        let bounds =
            selection::pixel_bounds(r, [self.doc.source.width, self.doc.source.height], [0, 0]);
        format!("{} × {}", bounds.width, bounds.height)
    }
    fn magnifier(&mut self, w: &mut Window) -> AnyElement {
        use selection::{LENS_CELL, LENS_COLUMNS, LENS_ROWS, PANEL_SIZE};
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        let ([x, y], color) = self.sample_pixel(w);
        if self
            .magnifier_cache
            .as_ref()
            .is_none_or(|(at, _)| *at != [x, y])
        {
            let lens_width = LENS_COLUMNS * LENS_CELL;
            let lens_height = LENS_ROWS * LENS_CELL;
            let rgba = selection::lens_bgra(&self.doc.source, x, y);
            if let Some((_, previous)) = self.magnifier_cache.take() {
                let _ = w.drop_image(previous);
            }
            self.magnifier_cache = Some((
                [x, y],
                render_bgra(ImageData {
                    width: lens_width,
                    height: lens_height,
                    rgba,
                }),
            ));
        }
        let [width, height] = self.viewport(w);
        let coordinates = if self.relative_coordinates {
            let origin = if self.selected_area {
                self.doc.selection
            } else {
                self.view_rect
            };
            [
                i64::from(x) - origin.x.floor() as i64,
                i64::from(y) - origin.y.floor() as i64,
            ]
        } else {
            [
                i64::from(self.desktop.x) + i64::from(x),
                i64::from(self.desktop.y) + i64::from(y),
            ]
        };
        let [left, top] = self.magnifier_origin(w);
        let lens_width = (LENS_COLUMNS * LENS_CELL) as f32;
        let lens_height = (LENS_ROWS * LENS_CELL) as f32;
        let center_x = (LENS_COLUMNS / 2 * LENS_CELL) as f32;
        let center_y = (LENS_ROWS / 2 * LENS_CELL) as f32;
        let swatch = rgb(u32::from_be_bytes([0, color[0], color[1], color[2]]));
        let lens = div()
            .relative()
            .w(px(lens_width))
            .h(px(lens_height))
            .child(img(self.magnifier_cache.as_ref().unwrap().1.clone()).size_full())
            .child(
                div()
                    .absolute()
                    .left(px(center_x - 1.))
                    .top(px(center_y - 1.))
                    .size(px(LENS_CELL as f32 + 2.))
                    .border_1()
                    .border_color(white()),
            )
            .child(
                div()
                    .absolute()
                    .left(px(center_x))
                    .top(px(center_y))
                    .size(px(LENS_CELL as f32))
                    .bg(swatch)
                    .border_1()
                    .border_color(black()),
            );
        let coordinate_space = if self.relative_coordinates {
            self.language.text("相对", "Relative")
        } else {
            self.language.text("屏幕", "Screen")
        };
        let copied = self.color_copied_at.is_some();
        div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(PANEL_SIZE[0].min(width)))
            .h(px(PANEL_SIZE[1].min(height)))
            .overflow_hidden()
            .p(px(8.))
            .text_size(px(12.))
            .line_height(px(16.))
            .rounded(px(8.))
            .bg(m.menu_fill())
            .border_1()
            .border_color(m.control_edge())
            .shadow(m.menu_shadow())
            .child(lens)
            .child(
                div()
                    .mt(px(4.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(div().text_color(p.neutral).child(coordinate_space))
                            .child(format!("{}, {}", coordinates[0], coordinates[1])),
                    )
                    .child(
                        div()
                            .px(px(4.))
                            .rounded(px(4.))
                            .bg(m.well())
                            .text_size(px(11.))
                            .text_color(if copied { p.primary_text() } else { p.neutral })
                            .child(if copied {
                                self.language.text("已复制", "Copied")
                            } else {
                                "F1"
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .size(px(12.))
                            .border_1()
                            .border_color(p.control_border())
                            .bg(swatch),
                    )
                    .child(self.color_format.label(color)),
            )
            .into_any_element()
    }
    fn button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        action: Action,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.toolbar_button(id, label, action, cx)
            .on_scroll(|_, _, cx| cx.stop_propagation())
    }
    fn toolbar_button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        action: Action,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        let copy = self.pin.is_none() && matches!(action, Action::Copy);
        div()
            .id(id)
            .h(px(30.))
            .px(px(9.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .text_size(px(12.))
            .text_color(p.primary_text())
            .cursor_pointer()
            .hover(move |s| s.bg(if copy { m.control_hover() } else { m.well() }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |v, _, w, cx| v.action(action, w, cx)))
            .child(label.into())
    }
    fn tool_width(&self) -> f32 {
        if self.pin.is_some() {
            56.
        } else if self.language == Language::Chinese {
            76.
        } else {
            92.
        }
    }
    fn tool_button(&self, g: Group, cx: &mut Context<Self>) -> Stateful<Div> {
        let active = (self.tool.is_some() || self.selected.is_some()) && self.group() == g;
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        div()
            .id(("capture-tool", g.index()))
            .role(Role::Button)
            .aria_label(g.label(self.language == Language::Chinese))
            .h(px(32.))
            .w(px(self.tool_width()))
            .flex_shrink_0()
            .flex()
            .items_center()
            .rounded(px(8.))
            .bg(if active {
                m.selected_segment()
            } else {
                m.control_fill()
            })
            .text_size(px(12.))
            .text_color(if active { p.blue } else { p.primary_text() })
            .cursor_pointer()
            .hover(move |s| s.bg(m.control_hover()))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                    v.pointer = [e.position.x.as_f32(), e.position.y.as_f32()];
                    v.parameters(g, false, cx);
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |v, _, w, cx| v.toggle_tool(g, w, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(3.))
                    .child(img(self.icons[g.index()][usize::from(active)].clone()).size(px(20.)))
                    .children(
                        self.pin
                            .is_none()
                            .then_some(g.label(self.language == Language::Chinese)),
                    ),
            )
            .child(
                div()
                    .id(("capture-tool-properties", g.index()))
                    .role(Role::Button)
                    .w(px(20.))
                    .h(px(32.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .hover(move |s| s.bg(m.well()))
                    .aria_label(format!(
                        "{} {}",
                        g.label(self.language == Language::Chinese),
                        self.language.text("属性", "style")
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                            v.pointer = [e.position.x.as_f32(), e.position.y.as_f32()];
                            v.parameters(g, false, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        svg()
                            .path("icons/chevron-down.svg")
                            .size(px(12.))
                            .text_color(p.neutral),
                    ),
            )
    }
    fn toolbar(&self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        let [width, height] = self.viewport(w);
        let [x, y, selection_width, selection_height] = self.screen_rect(self.doc.selection, w);
        let pinned = self.pin.is_some();
        let full = if pinned { self.pin_tools } else { !self.radial };
        let selected = self.selected.is_some();
        let lang = self.language;
        let available = (width - 16.).max(0.);
        let [bar_width, bar_height, output_width] =
            toolbar_size(available, full.then(|| self.tool_width()), pinned, selected);
        let mut bar = div()
            .id("capture-toolbar")
            .occlude()
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(2.))
            .p(px(4.))
            .rounded(px(12.))
            .bg(m.settings_film())
            .border_1()
            .border_color(m.control_edge())
            .shadow(m.menu_shadow())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation());
        if full {
            for group in Group::ALL {
                bar = bar.child(self.tool_button(group, cx));
            }
            for (enabled, id, label, action) in [
                (
                    self.doc.can_undo(),
                    "capture-undo",
                    lang.text("撤销", "Undo"),
                    Action::Undo,
                ),
                (
                    self.doc.can_redo(),
                    "capture-redo",
                    lang.text("重做", "Redo"),
                    Action::Redo,
                ),
                (
                    selected,
                    "capture-delete",
                    lang.text("删除", "Delete"),
                    Action::Delete,
                ),
            ] {
                let control = if enabled {
                    self.toolbar_button(id, label, action, cx)
                        .w(px(HISTORY_WIDTH))
                        .flex_shrink_0()
                        .into_any_element()
                } else {
                    div()
                        .w(px(HISTORY_WIDTH))
                        .h(px(30.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.))
                        .text_color(p.neutral)
                        .opacity(0.4)
                        .child(label)
                        .into_any_element()
                };
                bar = bar.child(control);
            }
        } else if selected {
            bar = bar.child(
                self.toolbar_button(
                    "capture-properties",
                    lang.text("属性", "Style"),
                    Action::Parameters,
                    cx,
                )
                .w(px(HISTORY_WIDTH))
                .flex_shrink_0(),
            );
        }
        let mut output = div()
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .w(px(output_width))
            .items_center()
            .gap(px(2.));
        for ((id, label, action), item_width) in [
            ("capture-copy", lang.text("复制", "Copy"), Action::Copy),
            ("capture-pin", "PIN", Action::Pin),
            ("capture-save", lang.text("保存", "Save"), Action::Save),
            (
                "capture-save-as",
                lang.text(if pinned { "另存" } else { "另存为" }, "Save as"),
                Action::SaveAs,
            ),
            ("capture-close", lang.text("关闭", "Close"), Action::Close),
        ]
        .into_iter()
        .zip(OUTPUT_WIDTHS)
        {
            if pinned && matches!(action, Action::Pin) {
                continue;
            }
            let button = self
                .toolbar_button(id, label, action, cx)
                .w(px(item_width))
                .flex_shrink_0();
            output = output.child(if matches!(action, Action::Copy) && !pinned {
                button.bg(m.well()).font_weight(FontWeight::SEMIBOLD)
            } else {
                button
            });
        }
        bar = bar.child(output);
        if pinned {
            let left =
                (x + selection_width - bar_width).clamp(8., (width - bar_width - 8.).max(8.));
            let top = if full {
                38.
            } else {
                (height - bar_height - 8.).max(38.)
            };
            return bar
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(bar_width))
                .max_h(px((height - top - 8.).max(0.)))
                .overflow_y_scroll()
                .into_any_element();
        }
        let (below, anchor_y, _) = self
            .overlay_toolbar_position([x, y, selection_width, selection_height], [width, height]);
        anchored()
            .anchor(if below {
                Anchor::TopRight
            } else {
                Anchor::BottomRight
            })
            .position(point(
                px((x + selection_width).clamp(8., (width - 8.).max(8.))),
                px(anchor_y),
            ))
            .snap_to_window_with_margin(Edges::all(px(8.)))
            .child(
                bar.w(px(bar_width))
                    .max_h(px((height - 16.).max(0.)))
                    .overflow_y_scroll(),
            )
            .into_any_element()
    }
    fn overlay_toolbar_position(
        &self,
        [_, y, _, selection_height]: [f32; 4],
        [width, height]: [f32; 2],
    ) -> (bool, f32, f32) {
        let bar_height = toolbar_size(
            (width - 16.).max(0.),
            (!self.radial).then(|| self.tool_width()),
            false,
            self.selected.is_some(),
        )[1]
        .min((height - 16.).max(0.));
        let below = y + selection_height + 8.;
        if below + bar_height <= height - 8. {
            (true, below, bar_height)
        } else if y - 8. - bar_height >= 8. {
            (false, y - 8., bar_height)
        } else {
            (false, height - 8., bar_height)
        }
    }
    fn radial_view(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let menu = self.menu.as_ref().unwrap();
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        let progress = menu.progress(self.reduced);
        let step = (progress * 255.).round() as u8;
        if self
            .ring_cache
            .as_ref()
            .is_none_or(|(active, s, _)| *active != menu.active || *s != step)
        {
            if let Some((_, _, old)) = self.ring_cache.take() {
                let _ = w.drop_image(old);
            }
            self.ring_cache = Some((
                menu.active,
                step,
                radial::ring(
                    menu.active.and_then(|item| menu.layout.slot(item)),
                    progress,
                    self.night,
                    self.reduced,
                ),
            ));
        }
        let c = menu.center;
        let mut layer = div()
            .id("capture-radial-layer")
            .occlude()
            .absolute()
            .inset_0()
            .child(
                img(self.ring_cache.as_ref().unwrap().2.clone())
                    .absolute()
                    .left(px(c[0] - 108.))
                    .top(px(c[1] - 108.))
                    .size(px(radial::DIAMETER)),
            );
        for (i, item) in menu.layout.0.into_iter().enumerate() {
            let Some(item) = item else { continue };
            let active = menu.active == Some(item);
            let delay = if self.reduced { 0. } else { i as f32 * 10. };
            let t = if menu.closing.is_some() {
                progress
            } else if self.reduced {
                1.
            } else {
                ((menu.opened.elapsed().as_secs_f32() * 1000. - delay) / 160.).clamp(0., 1.)
            };
            let a = RadialLayout::angle(i)
                - if self.reduced {
                    0.
                } else {
                    10f32.to_radians() * (1. - t).powi(3)
                };
            let x = c[0] + a.cos() * 106.;
            let y = c[1] + a.sin() * 106.;
            let name = item.label(self.language == Language::Chinese);
            let [lx, ly, label_width, _] =
                radial::label_bounds(i, self.language == Language::Chinese);
            let base = RadialLayout::angle(i);
            let (lx, ly) = (
                c[0] + lx + x - (c[0] + base.cos() * 106.),
                c[1] + ly + y - (c[1] + base.sin() * 106.),
            );
            let icon = div()
                .absolute()
                .left(px(x - 22.))
                .top(px(y - 22.))
                .size(px(44.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(12.))
                .bg(m.settings_film())
                .border_1()
                .when(active, |s| s.border_2())
                .border_color(if active { p.blue } else { m.control_edge() })
                .opacity(if self.reduced { progress } else { t })
                .child(img(self.icons[item.index()][usize::from(active)].clone()).size(px(24.)));
            let name = div()
                .absolute()
                .left(px(lx))
                .top(px(ly))
                .w(px(label_width))
                .h(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .rounded(px(14.))
                .border_1()
                .border_color(m.control_edge())
                .bg(if active {
                    rgb(0x0b71f2).into()
                } else {
                    m.settings_film()
                })
                .text_color(if active { white() } else { p.primary_text() })
                .text_size(px(14.))
                .opacity(if self.reduced { progress } else { t })
                .child(name)
                .child(
                    div()
                        .h(px(18.))
                        .min_w(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .bg(if active {
                            white().opacity(0.12)
                        } else {
                            m.well()
                        })
                        .border_1()
                        .border_color(m.control_edge())
                        .text_size(px(11.))
                        .child((i + 1).to_string()),
                );
            layer = layer.child(icon).child(name);
        }
        if menu.animating(self.reduced) {
            w.request_animation_frame();
        }
        let _ = cx;
        layer.into_any_element()
    }
    fn property_view(&self, g: Group, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        let [width, height] = self.viewport(w);
        let (x, panel_width) = property_span(self.parameter_anchor[0], width);
        let y = self.parameter_anchor[1];
        let above = y > height / 2.;
        let slider_width = (panel_width - 28.).max(1.);
        let mut panel = div()
            .id("capture-properties-panel")
            .occlude()
            .w(px(panel_width))
            .max_h(px((height - 16.).clamp(0., 360.)))
            .overflow_y_scroll()
            .p(px(14.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(px(14.))
            .bg(m.menu_fill())
            .border_1()
            .border_color(m.control_edge())
            .shadow(m.menu_shadow())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, _, w, cx| {
                    v.dismiss_layer(w, cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(15.))
                            .child(g.label(self.language == Language::Chinese)),
                    )
                    .child(self.button(
                        "properties-close",
                        self.language.text("返回", "Back"),
                        Action::Back,
                        cx,
                    )),
            );
        let modes = match g {
            Group::Region => vec![
                (Tool::RegionOutline, self.language.text("描边", "Outline")),
                (Tool::RegionFill, self.language.text("填充", "Fill")),
                (Tool::Mosaic, self.language.text("马赛克", "Mosaic")),
            ],
            Group::Pen => vec![
                (Tool::Pen, self.language.text("普通", "Pen")),
                (Tool::Highlight, self.language.text("高亮", "Highlight")),
            ],
            _ => Vec::new(),
        };
        if !modes.is_empty() {
            let mut row = div()
                .flex()
                .flex_wrap()
                .gap(px(4.))
                .p(px(4.))
                .rounded(px(10.))
                .bg(m.well());
            for (tool, label) in modes {
                let active = if g == Group::Region {
                    self.region == tool
                } else {
                    self.pen == tool
                };
                row = row.child(
                    div()
                        .id(("capture-mode", tool as usize))
                        .h(px(30.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .bg(if active {
                            m.selected_segment()
                        } else {
                            m.control_fill()
                        })
                        .text_size(px(12.))
                        .cursor_pointer()
                        .child(label)
                        .on_click(cx.listener(move |v, _, w, cx| {
                            let previous = if g == Group::Region { v.region } else { v.pen };
                            v.styles[previous as usize] = v.style.clone();
                            v.style = v.styles[tool as usize].clone();
                            if g == Group::Region {
                                v.region = tool;
                            } else {
                                v.pen = tool;
                            }
                            v.tool = Some(tool);
                            if let Some(id) = v.selected {
                                let style = v.style.clone();
                                v.doc.update(id, |a| {
                                    a.tool = tool;
                                    a.style = style;
                                });
                                v.changed(w, cx);
                            }
                            v.update_selected_style(w, cx);
                            cx.notify();
                        })),
                );
            }
            panel = panel.child(row);
        }
        let mut colors = div().flex().flex_wrap().gap(px(8.));
        for (index, color) in [
            [227, 71, 76, 255],
            [24, 125, 244, 255],
            [25, 154, 77, 255],
            [239, 114, 13, 255],
            [255, 218, 56, 255],
            [255, 255, 255, 255],
            [35, 36, 39, 255],
        ]
        .into_iter()
        .enumerate()
        {
            let rgb_color = rgb((color[0] as u32) << 16 | (color[1] as u32) << 8 | color[2] as u32);
            colors = colors.child(
                div()
                    .id(("capture-color", index))
                    .size(px(26.))
                    .rounded(px(6.))
                    .bg(rgb_color)
                    .border_2()
                    .border_color(if self.style.color == color {
                        p.blue
                    } else {
                        m.control_edge()
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.style.color = color;
                        v.update_selected_style(w, cx);
                        cx.notify();
                    })),
            );
        }
        panel = panel.child(colors);
        let (min, max) = self.parameter_limits(g);
        let value = self.parameter_value(g);
        let fraction = ((value - min) / (max - min)).clamp(0., 1.);
        panel = panel.child(
            div()
                .id("capture-parameter-slider")
                .relative()
                .w_full()
                .h(px(18.))
                .cursor_pointer()
                .track_focus(&self.slider_focus)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                        w.focus(&v.slider_focus, cx);
                        if let Some(id) = v.selected {
                            if v.doc.objects.iter().any(|a| a.id == id) {
                                v.doc.checkpoint();
                            }
                        }
                        v.parameter_drag = Some(g);
                        let value = (min
                            + (e.position.x.as_f32() - x - 14.).clamp(0., slider_width)
                                / slider_width
                                * (max - min))
                            .round();
                        v.set_parameter_value(g, value, false, w, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                    let delta = match e.keystroke.key.as_str() {
                        "left" | "down" => -1.,
                        "right" | "up" => 1.,
                        _ => return,
                    };
                    let value = (v.parameter_value(g) + delta).clamp(min, max);
                    v.set_parameter_value(g, value, true, w, cx);
                    cx.stop_propagation();
                }))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(7.))
                        .h(px(4.))
                        .rounded(px(2.))
                        .bg(m.well()),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(fraction * (slider_width - 14.).max(0.)))
                        .top(px(2.))
                        .size(px(14.))
                        .rounded_full()
                        .bg(p.blue),
                ),
        );
        let sizes: Vec<f32> = if matches!(g, Group::Text | Group::Number) {
            vec![16., 24., 32., 48.]
        } else if g == Group::Region && self.region == Tool::Mosaic {
            vec![6., 12., 20., 32.]
        } else {
            vec![2., 4., 8., 16.]
        };
        let mut row = div().flex().flex_wrap().items_center().gap(px(6.)).child(
            div()
                .text_size(px(12.))
                .child(if matches!(g, Group::Text | Group::Number) {
                    self.language.text("字号", "Size")
                } else {
                    self.language.text("粗细", "Width")
                }),
        );
        for (index, value) in sizes.into_iter().enumerate() {
            row = row.child(
                div()
                    .id(("capture-width", index))
                    .h(px(28.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .bg(m.well())
                    .text_size(px(12.))
                    .cursor_pointer()
                    .child(format!("{value:.0}"))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        if matches!(g, Group::Text | Group::Number) {
                            v.style.font_size = value;
                        } else if g == Group::Region && v.region == Tool::Mosaic {
                            v.style.mosaic_size = value as u32;
                        } else {
                            v.style.width = value;
                        }
                        v.update_selected_style(w, cx);
                        cx.notify();
                    })),
            );
        }
        panel = panel.child(row);
        let value = if matches!(g, Group::Text | Group::Number) {
            self.style.font_size
        } else if g == Group::Region && self.region == Tool::Mosaic {
            self.style.mosaic_size as f32
        } else {
            self.style.width
        };
        let mut exact = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .child(self.language.text("精确值", "Value"));
        for (index, (label, delta)) in [("−", -1.), ("+", 1.)].into_iter().enumerate() {
            exact = exact.child(
                div()
                    .id(("capture-step", index))
                    .h(px(28.))
                    .w(px(30.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .bg(m.well())
                    .cursor_pointer()
                    .child(label)
                    .on_click(cx.listener(move |v, _, w, cx| {
                        if matches!(g, Group::Text | Group::Number) {
                            v.style.font_size = (v.style.font_size + delta).clamp(4., 512.);
                        } else if g == Group::Region && v.region == Tool::Mosaic {
                            v.style.mosaic_size =
                                (v.style.mosaic_size as f32 + delta).clamp(2., 256.) as u32;
                        } else {
                            v.style.width = (v.style.width + delta).clamp(1., 256.);
                        }
                        v.update_selected_style(w, cx);
                        cx.notify();
                    })),
            );
        }
        panel = panel.child(exact.child(format!("{value:.0}")));
        if matches!(g, Group::Text | Group::Number) {
            let families = if cfg!(windows) {
                ["Segoe UI", "Microsoft YaHei UI", "Consolas"]
            } else {
                ["Helvetica Neue", "PingFang SC", "Menlo"]
            };
            let family = if self.style.font_family.is_empty() {
                families[0].to_owned()
            } else {
                self.style.font_family.clone()
            };
            let current = families.iter().position(|f| *f == family).unwrap_or(0);
            panel = panel.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .child(
                        div()
                            .id("capture-font")
                            .h(px(32.))
                            .px(px(10.))
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .items_center()
                            .overflow_hidden()
                            .rounded(px(10.))
                            .bg(m.well())
                            .text_size(px(13.))
                            .cursor_pointer()
                            .child(family)
                            .on_click(cx.listener(move |v, _, w, cx| {
                                v.style.font_family =
                                    families[(current + 1) % families.len()].into();
                                v.update_selected_style(w, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("capture-bold")
                            .h(px(32.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .bg(if self.style.bold {
                                m.selected_segment()
                            } else {
                                m.well()
                            })
                            .text_size(px(13.))
                            .cursor_pointer()
                            .child(self.language.text("粗体", "Bold"))
                            .on_click(cx.listener(|v, _, w, cx| {
                                v.style.bold = !v.style.bold;
                                v.update_selected_style(w, cx);
                                cx.notify();
                            })),
                    ),
            );
        }
        if let Some(id) = self.selected {
            if self
                .doc
                .objects
                .iter()
                .any(|a| a.id == id && a.tool == Tool::Text)
            {
                panel = panel.child(
                    div()
                        .id("capture-edit-text")
                        .h(px(30.))
                        .flex()
                        .items_center()
                        .text_size(px(13.))
                        .cursor_pointer()
                        .child(self.language.text("修改文字", "Edit text"))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            if let Some(a) = v.doc.objects.iter().find(|a| a.id == id) {
                                let at = a.points[0];
                                v.parameters = None;
                                v.begin_text(Some(id), at, w, cx);
                            }
                        })),
                );
            }
        }
        anchored()
            .anchor(if above {
                Anchor::BottomLeft
            } else {
                Anchor::TopLeft
            })
            .position(point(px(x), px(if above { y - 24. } else { y + 24. })))
            .snap_to_window_with_margin(Edges::all(px(8.)))
            .child(panel)
            .into_any_element()
    }
    fn update_selected_style(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(tool) = self.tool {
            self.styles[tool as usize] = self.style.clone();
        }
        if let Some(id) = self.selected {
            let style = self.style.clone();
            self.doc.update(id, |a| a.style = style);
            self.changed(w, cx);
        }
        self.remember_properties();
        cx.notify();
    }
    fn remember_properties(&mut self) {
        let Some(store) = &self.defaults else {
            return;
        };
        let mut next = store.borrow().value.clone();
        let tool = self
            .selected
            .and_then(|id| self.doc.objects.iter().find(|a| a.id == id).map(|a| a.tool))
            .or(self.tool);
        if let Some(tool) = tool {
            next.styles[tool as usize] = self.style.clone();
        }
        next.region = self.region;
        next.pen = self.pen;
        if let Err(error) = store.borrow_mut().save(next) {
            self.message = Some(error);
        }
    }
    fn parameter_limits(&self, g: Group) -> (f32, f32) {
        if matches!(g, Group::Text | Group::Number) {
            (4., 128.)
        } else if g == Group::Region && self.region == Tool::Mosaic {
            (2., 64.)
        } else {
            (1., 32.)
        }
    }
    fn parameter_value(&self, g: Group) -> f32 {
        if matches!(g, Group::Text | Group::Number) {
            self.style.font_size
        } else if g == Group::Region && self.region == Tool::Mosaic {
            self.style.mosaic_size as f32
        } else {
            self.style.width
        }
    }
    fn set_parameter_value(
        &mut self,
        g: Group,
        value: f32,
        history: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(g, Group::Text | Group::Number) {
            self.style.font_size = value;
        } else if g == Group::Region && self.region == Tool::Mosaic {
            self.style.mosaic_size = value as u32;
        } else {
            self.style.width = value;
        }
        if history {
            self.update_selected_style(w, cx);
        } else {
            if let Some(tool) = self.tool {
                self.styles[tool as usize] = self.style.clone();
            }
            if let Some(id) = self.selected {
                if let Some(a) = self.doc.objects.iter_mut().find(|a| a.id == id) {
                    a.style = self.style.clone();
                    self.image_dirty = true;
                }
            }
            cx.notify();
        }
    }
}
impl Render for CaptureEditor {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        let [width, height] = self.viewport(w);
        if self
            .menu
            .as_ref()
            .is_some_and(|menu| menu.closing.is_some() && !menu.animating(self.reduced))
        {
            self.menu = None;
        }
        if self.image_dirty {
            let image_started = Instant::now();
            let result = self.render_pixels(self.pin.is_none()).or_else(|error| {
                self.message = Some(error);
                if self.pin.is_some() {
                    self.doc.render()
                } else {
                    self.doc.render_full()
                }
            });
            match result {
                Ok(image) => {
                    if let Some(previous) = self.image.take() {
                        let _ = w.drop_image(previous);
                    }
                    let conversion_started = Instant::now();
                    self.image = Some(render_image(image));
                    if let Some(started) = self.entry_trace {
                        eprintln!(
                            "capture_trace phase=display_conversion elapsed_ms={} phase_ms={}",
                            started.elapsed().as_millis(),
                            conversion_started.elapsed().as_millis()
                        );
                    }
                }
                Err(e) => self.message = Some(e),
            }
            self.image_dirty = false;
            if let Some(started) = self.entry_trace {
                eprintln!(
                    "capture_trace phase=editor_image_ready elapsed_ms={} phase_ms={}",
                    started.elapsed().as_millis(),
                    image_started.elapsed().as_millis()
                );
            }
        }
        let (scale, origin, image_rect) = self.transform(w);
        let image_origin = if self.pin.is_some() {
            origin
        } else {
            [
                origin[0] - image_rect.x * scale,
                origin[1] - image_rect.y * scale,
            ]
        };
        let image_size = if self.pin.is_some() {
            [image_rect.width, image_rect.height]
        } else {
            [self.doc.source.width as f32, self.doc.source.height as f32]
        };
        let mut root = div()
            .id("capture-editor")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(p.surface)
            .font(tokens::desktop_ui_font())
            .text_color(p.primary_text())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .on_modifiers_changed(cx.listener(Self::modifiers_changed))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::pointer_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::pointer_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::pointer_up))
            .on_mouse_move(cx.listener(Self::pointer_move))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, _, w, cx| {
                    if let Some(menu) = &v.menu {
                        if let Some(g) = menu.hit(v.pointer, false).and_then(Group::from_item) {
                            v.parameters(g, true, cx);
                        } else {
                            v.dismiss_layer(w, cx);
                        }
                    } else {
                        v.dismiss_layer(w, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|v, _, w, cx| {
                    if v.selected_area && v.selection_complete.is_none() {
                        v.action(Action::Pin, w, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .on_scroll(cx.listener(|v, e: &ScrollEvent, w, cx| {
                if v.pin.is_some() && v.parameters.is_none() && v.text_target.is_none() {
                    let delta = e.delta.pixel_delta(px(24.)).y.as_f32();
                    if delta != 0. {
                        v.zoom = (v.zoom * (if delta > 0. { 1.1 } else { 0.9 })).clamp(0.1, 8.);
                        v.schedule_pin(w, cx);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }
            }));
        if let Some(old) = self.draft_image.take() {
            let _ = w.drop_image(old);
        }
        if let Some(image) = &self.image {
            root = root.child(
                img(image.clone())
                    .absolute()
                    .left(px(image_origin[0]))
                    .top(px(image_origin[1]))
                    .w(px(image_size[0] * scale))
                    .h(px(image_size[1] * scale)),
            );
            if let Some(Drag::Draw { object }) = &self.drag {
                let size = image.size(0);
                let width = size.width.0 as u32;
                let height = size.height.0 as u32;
                let offset = if self.pin.is_some() {
                    ImagePoint::new(image_rect.x.floor(), image_rect.y.floor())
                } else {
                    ImagePoint::default()
                };
                match object.preview_patch(image.as_bytes(0).unwrap(), width, height, offset) {
                    Ok(Some((at, patch))) => {
                        let sx = image_size[0] * scale / width as f32;
                        let sy = image_size[1] * scale / height as f32;
                        let extent = [patch.width as f32 * sx, patch.height as f32 * sy];
                        let preview = render_image(patch);
                        root = root.child(
                            img(preview.clone())
                                .absolute()
                                .left(px(image_origin[0] + at.x * sx))
                                .top(px(image_origin[1] + at.y * sy))
                                .w(px(extent[0]))
                                .h(px(extent[1])),
                        );
                        self.draft_image = Some(preview);
                    }
                    Ok(None) => {}
                    Err(error) => self.message = Some(error),
                }
            }
        }
        let mut size_badge = None;
        #[cfg(windows)]
        if self.monitor_selection && self.has_controls() {
            root = root.child(self.track_cross_screen_motion(cx));
        }
        if self.pin.is_none() {
            let now = Instant::now();
            if self.reduced
                || self
                    .candidate_motion
                    .as_ref()
                    .is_some_and(|motion| !motion.active(now))
            {
                self.candidate_motion = None;
            }
            let manual_preview = self.selected_area
                || (self.drag.is_some()
                    && self.doc.selection.width >= 1.
                    && self.doc.selection.height >= 1.);
            let r = if !self.has_controls() {
                (self.doc.selection.width > 0.).then_some(self.doc.selection)
            } else if manual_preview {
                Some(self.doc.selection)
            } else {
                if self.candidate_motion.is_some() {
                    w.request_animation_frame();
                }
                self.candidate_motion
                    .as_ref()
                    .map(|motion| motion.sample(now))
                    .or(self.candidate)
            };
            if let Some(r) = r {
                let [x, y, rw, rh] = self.screen_rect(r, w);
                for (index, (lx, ly, lw, lh)) in [
                    (0., 0., width, y),
                    (0., y + rh, width, height - y - rh),
                    (0., y, x, rh),
                    (x + rw, y, width - x - rw, rh),
                ]
                .into_iter()
                .enumerate()
                {
                    root = root.child(
                        div()
                            .id(("capture-shade", index))
                            .absolute()
                            .left(px(lx))
                            .top(px(ly))
                            .w(px(lw.max(0.)))
                            .h(px(lh.max(0.)))
                            .bg(black().opacity(0.32)),
                    );
                }
                let outset = if rw <= 2. || rh <= 2. { 1. } else { 0. };
                for (offset, color) in [(outset + 1., black().opacity(0.70)), (outset, p.blue)] {
                    root = root.child(
                        div()
                            .absolute()
                            .left(px(x - offset))
                            .top(px(y - offset))
                            .w(px(rw + 2. * offset))
                            .h(px(rh + 2. * offset))
                            .border_1()
                            .border_color(color),
                    );
                }
                if self.selected_area {
                    for (index, (hx, hy)) in [(x, y), (x + rw, y), (x + rw, y + rh), (x, y + rh)]
                        .into_iter()
                        .enumerate()
                    {
                        root = root.child(
                            div()
                                .id(("capture-handle", index))
                                .absolute()
                                .left(px(hx - 3.))
                                .top(px(hy - 3.))
                                .size(px(6.))
                                .bg(white())
                                .border_1()
                                .border_color(p.blue),
                        );
                    }
                }
                if self.has_controls() && self.shows_size_badge() {
                    let [badge_x, badge_y] = selection::badge_anchor([x, y, rw, rh], height);
                    let dimensions = self.source_dimensions(if manual_preview {
                        r
                    } else {
                        self.candidate.unwrap_or(r)
                    });
                    size_badge = Some(
                        anchored()
                            .position(point(px(badge_x), px(badge_y)))
                            .snap_to_window_with_margin(Edges::all(px(8.)))
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(2.))
                                    .rounded(px(6.))
                                    .bg(m.menu_fill())
                                    .border_1()
                                    .border_color(m.control_edge())
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .child(dimensions),
                            ),
                    );
                }
            }
        }
        if let Some(id) = self.selected {
            if let Some(a) = self.doc.objects.iter().find(|a| a.id == id) {
                let [x, y, rw, rh] = self.screen_rect(a.bounds().expanded(3.), w);
                root = root.child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(rw))
                        .h(px(rh))
                        .border_1()
                        .border_color(p.blue),
                );
            }
        }
        if self.pin.is_some() {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(36.))
                    .flex()
                    .items_center()
                    .px(px(10.))
                    .bg(m.settings_film())
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .flex()
                            .items_center()
                            .window_control_area(WindowControlArea::Drag)
                            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                                w.start_window_move();
                                cx.stop_propagation();
                            })
                            .text_size(px(12.))
                            .child(format!(
                                "PIN  {:.0}%",
                                self.transform(w).0 * w.scale_factor() * 100.
                            )),
                    )
                    .child(self.button(
                        "pin-tools",
                        self.language.text("标注", "Annotate"),
                        Action::Tools,
                        cx,
                    ))
                    .child(self.button(
                        "pin-close",
                        self.language.text("关闭", "Close"),
                        Action::Close,
                        cx,
                    )),
            );
        }
        if self.magnifier_visible() && self.magnifier_inside_view(w) {
            root = root.child(self.magnifier(w));
        }
        root = root.children(size_badge);
        if self.selected_area && self.selection_complete.is_none() {
            root = root.child(self.toolbar(w, cx));
        }
        if self.has_controls()
            && let Some(controls) = self.capture_controls(cx)
        {
            root = root.child(controls);
        }
        if self.has_controls() && self.pin.is_none() && self.selection_controls.help {
            let lang = self.language;
            root = root.child(
                div()
                    .absolute()
                    .top(px(54.))
                    .left(px(12.))
                    .max_w(px((width - 24.).min(432.).max(0.)))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .bg(m.menu_fill())
                    .border_1()
                    .border_color(m.control_edge())
                    .text_size(px(12.))
                    .line_height(px(19.))
                    .child(div().child(lang.text(
                        "F 定位辅助 · I 指针 · F1 帮助 · Esc 返回",
                        "F Magnifier · I Pointer · F1 Help · Esc Back",
                    )))
                    .child(div().child(lang.text(
                        "定位辅助：Shift 切换 HEX / RGB · C 复制颜色 · P 切换坐标",
                        "Magnifier: Shift HEX / RGB · C Copy color · P Coordinate space",
                    )))
                    .when(self.selection_complete.is_none() && !self.radial, |panel| {
                        panel.child(div().child(lang.text(
                            "1–5 选择工具 · P 属性 · 再点当前工具回到选择",
                            "1–5 Tools · P Style · Click the active tool to deselect",
                        )))
                    })
                    .when(self.selection_complete.is_none() && self.radial, |panel| {
                        panel.child(div().child(lang.text(
                            "Ctrl+Tab 圆盘 · 1–8 固定方向 · 标注时 P 属性",
                            "Ctrl+Tab Radial · 1–8 Directions · P Annotation style",
                        )))
                    }),
            );
        }
        if self.selection_complete.is_some() {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(16.))
                    .left(px(16.))
                    .p(px(10.))
                    .rounded(px(10.))
                    .bg(m.menu_fill())
                    .text_size(px(13.))
                    .child(self.language.text(
                        "拖动选区 · Enter 确认 · Esc 取消",
                        "Drag a region · Enter to confirm · Esc to cancel",
                    ))
                    .child(self.button(
                        "capture-confirm",
                        self.language.text("使用选区", "Use region"),
                        Action::Confirm,
                        cx,
                    ))
                    .child(self.button(
                        "capture-cancel",
                        self.language.text("取消", "Cancel"),
                        Action::Close,
                        cx,
                    )),
            );
        } else if self.radial && self.pin.is_none() && self.selected_area {
            let label = if self.tool.is_some() {
                self.group().label(self.language == Language::Chinese)
            } else {
                self.language.text("选择", "Select")
            };
            root = root.child(
                div()
                    .id("capture-hint")
                    .absolute()
                    .bottom(px(16.))
                    .left(px(16.))
                    .p(px(9.))
                    .rounded(px(10.))
                    .bg(m.settings_film())
                    .border_1()
                    .border_color(m.control_edge())
                    .text_size(px(12.))
                    .child(format!(
                        "{label}{}   Ctrl+Tab{}   Esc",
                        if self.tool.is_some() {
                            format!("  {:.0}px", self.parameter_value(self.group()))
                        } else {
                            String::new()
                        },
                        if self.tool.is_some() || self.selected.is_some() {
                            "   P"
                        } else {
                            ""
                        }
                    ))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|v, _, _, cx| v.parameters(v.group(), false, cx))),
            );
        }
        if self.has_controls()
            && let Some(message) = &self.message
        {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(16.))
                    .right(px(16.))
                    .max_w(px((width - 32.).clamp(0., 420.)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                    .p(px(10.))
                    .rounded(px(10.))
                    .bg(m.menu_fill())
                    .border_1()
                    .border_color(m.control_edge())
                    .text_size(px(12.))
                    .child(if self.pin_save_failed {
                        self.language.text("贴图未保存", "PIN not saved").to_owned()
                    } else {
                        message.clone()
                    })
                    .when(self.pin_save_failed, |notice| {
                        notice.child(
                            div()
                                .id("capture-pin-retry")
                                .mt(px(6.))
                                .cursor_pointer()
                                .child(self.language.text("重试保存", "Retry save"))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|v, _, w, cx| {
                                    v.schedule_pin(w, cx);
                                    cx.notify();
                                })),
                        )
                    }),
            );
        }
        if self.menu.is_some() {
            root = root.child(self.radial_view(w, cx));
        }
        if let Some(g) = self.parameters {
            root = root.child(self.property_view(g, w, cx));
        }
        if let Some((_, at)) = self.text_target {
            let field_width = (width - 16.).min(330.).max(140.);
            let [x, y, _, _] = self.screen_rect(
                Rect {
                    x: at.x,
                    y: at.y,
                    width: 1.,
                    height: 1.,
                },
                w,
            );
            root = root.child(
                div()
                    .id("capture-text-field")
                    .occlude()
                    .absolute()
                    .left(px(x.clamp(8., (width - field_width - 8.).max(8.))))
                    .top(px(y.clamp(8., (height - 60.).max(8.))))
                    .w(px(field_width))
                    .p(px(6.))
                    .rounded(px(10.))
                    .bg(m.menu_fill())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .child(Input::new(&self.input)),
            );
        }
        #[cfg(windows)]
        if let Some(opening) = self.overlay_opening.take() {
            let view = cx.weak_entity();
            let trace = self.entry_trace;
            // open_window builds a scene without presenting it. The first
            // callback precedes presentation; the second follows that submit.
            w.on_next_frame(move |w, _cx| {
                w.on_next_frame(move |w, cx| {
                    let Some(view) = view.upgrade() else {
                        return;
                    };
                    let editor = view.read(cx);
                    if editor.closed || editor.pin.is_some()
                        || opening.revision.is_some_and(|revision| !editor.requests_follower_frame(revision)) {
                        return;
                    }
                    let result = if opening.show {
                        native::show_overlay(w, opening.focus)
                    } else {
                        Ok(())
                    };
                    if let Err(error) = result {
                        view.update(cx, |v, cx| {
                            v.message = Some(error);
                            v.close(w, cx);
                        });
                    }
                    if let Some(started) = trace {
                        eprintln!(
                            "capture_trace phase=overlay_show_requested elapsed_ms={} visible={} candidate={}",
                            started.elapsed().as_millis(),
                            opening.show,
                            view.read(cx).candidate.is_some()
                        );
                    }
                });
            });
        }
        if !self.first_frame_scheduled {
            if let Some(started) = self.entry_trace {
                self.first_frame_scheduled = true;
                w.on_next_frame(move |_, _| {
                    eprintln!(
                        "capture_trace phase=frame_callback elapsed_ms={}",
                        started.elapsed().as_millis()
                    );
                });
            }
        }
        root
    }
}
