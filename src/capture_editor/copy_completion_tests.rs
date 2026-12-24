use super::{
    Action, Annotation, CaptureEditor, Document, ImageData, ImagePoint, Language, PinStore,
    PixelRect, Rect, Tool,
};
use gpui::{
    AppContext, Context, Empty, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, TestAppContext, Window, point, px,
};
use std::{cell::RefCell, rc::Rc};

fn with_editor(
    test: impl FnOnce(
        &mut CaptureEditor,
        &mut Window,
        &mut Context<CaptureEditor>,
        Rc<RefCell<Vec<(u32, u32)>>>,
    ),
) {
    with_window(|editor, visual, copies| {
        visual.update(|w, cx| {
            editor.update(cx, |v, cx| {
                w.focus(&v.focus, cx);
                test(v, w, cx, copies);
            })
        });
    });
}

fn with_window(
    test: impl FnOnce(
        gpui::Entity<CaptureEditor>,
        &mut gpui::VisualTestContext,
        Rc<RefCell<Vec<(u32, u32)>>>,
    ),
) {
    let root = tempfile::tempdir().unwrap();
    let mut app = TestAppContext::single();
    let mut editor = None;
    let copies = Rc::new(RefCell::new(Vec::new()));
    let observed = copies.clone();
    let (_, visual) = app.add_window_view(|w, cx| {
        let mut doc = Document::new(ImageData {
            width: 64,
            height: 64,
            rgba: vec![100; 64 * 64 * 4],
        })
        .unwrap();
        doc.selection = Rect {
            x: 8.,
            y: 8.,
            width: 48.,
            height: 48.,
        };
        editor = Some(cx.new(|cx| {
            let mut v = CaptureEditor::new(
                doc,
                PixelRect {
                    x: 0,
                    y: 0,
                    width: 64,
                    height: 64,
                },
                root.path().to_path_buf(),
                PinStore::open(root.path().join("pins")).unwrap(),
                Language::English,
                false,
                true,
                false,
                None,
                None,
                Rect {
                    x: 0.,
                    y: 0.,
                    width: 64.,
                    height: 64.,
                },
                Default::default(),
                Default::default(),
                w,
                cx,
            );
            v.selected_area = true;
            v.copy_image = Some(Rc::new(move |image| {
                observed.borrow_mut().push((image.width, image.height));
                Ok(())
            }));
            v
        }));
        Empty
    });
    test(editor.unwrap(), visual, copies);
}

fn down(
    v: &mut CaptureEditor,
    count: usize,
    at: gpui::Point<gpui::Pixels>,
    w: &mut Window,
    cx: &mut Context<CaptureEditor>,
) {
    v.pointer_down(
        &MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            click_count: count as _,
            ..Default::default()
        },
        w,
        cx,
    );
}
fn up(
    v: &mut CaptureEditor,
    at: gpui::Point<gpui::Pixels>,
    w: &mut Window,
    cx: &mut Context<CaptureEditor>,
) {
    v.pointer_up(
        &MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            ..Default::default()
        },
        w,
        cx,
    );
}
fn position(v: &CaptureEditor, w: &Window, x: f32, y: f32) -> gpui::Point<gpui::Pixels> {
    let [left, top, width, height] = v.screen_rect(v.doc.selection, w);
    point(px(left + width * x), px(top + height * y))
}
fn key(v: &mut CaptureEditor, name: &'static str, w: &mut Window, cx: &mut Context<CaptureEditor>) {
    v.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(name).unwrap(),
            is_held: false,
            prefer_character_input: false,
        },
        w,
        cx,
    );
}

#[test]
fn primary_copy_and_enter_have_distinct_completion() {
    with_editor(|v, w, cx, copies| {
        key(
            v,
            if cfg!(target_os = "macos") {
                "cmd-c"
            } else {
                "ctrl-c"
            },
            w,
            cx,
        );
        assert!(!v.closed);
        assert_eq!(&*copies.borrow(), &[(48, 48)]);
        key(v, "enter", w, cx);
        assert!(v.closed);
        assert_eq!(&*copies.borrow(), &[(48, 48), (48, 48)]);
        v.action(Action::Copy, w, cx);
        assert_eq!(copies.borrow().len(), 2);
    });
}

#[test]
fn button_success_closes_but_copy_failure_and_pin_stay_open() {
    with_editor(|v, w, cx, copies| {
        v.copy_image = Some(Rc::new(|_| Err("clipboard failed".into())));
        v.action(Action::Copy, w, cx);
        assert!(!v.closed);
        assert_eq!(v.message.as_deref(), Some("clipboard failed"));
        let observed = copies.clone();
        v.copy_image = Some(Rc::new(move |image| {
            observed.borrow_mut().push((image.width, image.height));
            Ok(())
        }));
        v.pin = Some("test-pin".into());
        v.action(Action::Copy, w, cx);
        assert!(!v.closed);
        v.pin = None;
        v.action(Action::Copy, w, cx);
        assert!(v.closed);
        assert_eq!(copies.borrow().len(), 2);
    });
}

#[test]
fn double_click_requires_both_presses_on_existing_blank_selection() {
    with_editor(|v, w, cx, copies| {
        let p = position(v, w, 0.5, 0.5);
        down(v, 1, p, w, cx);
        up(v, p, w, cx);
        assert!(!v.closed);
        down(v, 2, p, w, cx);
        assert!(v.closed);
        assert_eq!(&*copies.borrow(), &[(48, 48)]);
    });
    with_editor(|v, w, cx, copies| {
        let old = v.doc.selection;
        let p = position(v, w, 0.5, 0.5);
        let image_point = v.image_point(p, w);
        v.selected_area = false;
        v.candidate = Some(old);
        v.candidate_point = Some((
            v.desktop.x + image_point.x as i32,
            v.desktop.y + image_point.y as i32,
        ));
        down(v, 1, p, w, cx);
        up(v, p, w, cx);
        assert!(v.selected_area);
        down(v, 2, p, w, cx);
        assert!(!v.closed);
        assert!(copies.borrow().is_empty());
    });
}

#[test]
fn failed_double_click_copy_stays_open_and_recording_double_click_confirms() {
    with_editor(|v, w, cx, copies| {
        v.copy_image = Some(Rc::new(|_| Err("clipboard failed".into())));
        let p = position(v, w, 0.5, 0.5);
        down(v, 1, p, w, cx);
        up(v, p, w, cx);
        down(v, 2, p, w, cx);
        assert!(!v.closed);
        assert_eq!(v.message.as_deref(), Some("clipboard failed"));
        assert!(copies.borrow().is_empty());
    });
    with_editor(|v, w, cx, copies| {
        v.selection_complete = Some(Rc::new(RefCell::new(Some(Box::new(|_, _| {})))));
        let p = position(v, w, 0.5, 0.5);
        down(v, 1, p, w, cx);
        up(v, p, w, cx);
        down(v, 2, p, w, cx);
        assert!(v.closed);
        assert!(v.selection_complete.is_none());
        assert!(copies.borrow().is_empty());
    });
}

#[test]
fn copy_finishes_an_in_progress_stroke_before_exporting() {
    with_editor(|v, w, cx, copies| {
        v.tool = Some(Tool::Pen);
        let p = position(v, w, 0.3, 0.3);
        let end = position(v, w, 0.6, 0.6);
        down(v, 1, p, w, cx);
        v.pointer_move(
            &MouseMoveEvent {
                position: end,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            },
            w,
            cx,
        );
        v.action(Action::Copy, w, cx);
        assert_eq!(v.doc.objects.len(), 1);
        assert!(v.closed);
        assert_eq!(&*copies.borrow(), &[(48, 48)]);
    });
}

#[test]
fn render_failure_keeps_the_editor_open_for_copy_and_save() {
    with_editor(|v, w, cx, copies| {
        v.doc.selection.width = 0.;
        v.action(Action::Copy, w, cx);
        assert!(!v.closed);
        assert!(v.message.is_some());
        assert!(copies.borrow().is_empty());
        v.action(Action::Save, w, cx);
        assert!(!v.closed);
        assert!(!v.busy);
        assert!(v.export_failed);
    });
}

#[test]
fn text_objects_and_active_drawing_do_not_finish_capture() {
    with_editor(|v, w, cx, copies| {
        let mut text = Annotation::new(Tool::Text, ImagePoint::new(24., 24.), v.style.clone());
        text.text = "hello".into();
        v.doc.add(text);
        let p = position(v, w, 1. / 3., 1. / 3.);
        down(v, 1, p, w, cx);
        up(v, p, w, cx);
        down(v, 2, p, w, cx);
        assert!(v.text_target.is_some());
        assert!(!v.closed);
        assert!(copies.borrow().is_empty());
    });
    with_editor(|v, w, cx, copies| {
        v.tool = Some(Tool::Pen);
        let p = position(v, w, 0.3, 0.3);
        let end = position(v, w, 0.6, 0.6);
        down(v, 1, p, w, cx);
        v.pointer_move(
            &MouseMoveEvent {
                position: end,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            },
            w,
            cx,
        );
        up(v, end, w, cx);
        down(v, 2, p, w, cx);
        v.pointer_move(
            &MouseMoveEvent {
                position: end,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            },
            w,
            cx,
        );
        up(v, end, w, cx);
        assert_eq!(v.doc.objects.len(), 2);
        assert!(!v.closed);
        assert!(copies.borrow().is_empty());
    });
}

#[test]
fn save_as_cancel_and_failed_write_leave_the_selection_editable() {
    with_window(|editor, visual, _| {
        for cancel in [true, false] {
            visual.update(|w, cx| editor.update(cx, |v, cx| v.action(Action::SaveAs, w, cx)));
            visual.run_until_parked();
            assert!(visual.did_prompt_for_new_path());
            visual.simulate_new_path_selection(|dir| {
                (!cancel).then(|| dir.join("missing").join("copy.png"))
            });
            visual.run_until_parked();
            visual.update(|_, cx| {
                let v = editor.read(cx);
                assert!(!v.closed && !v.busy && !v.handled && v.saved.is_none());
                assert_eq!(v.export_failed, !cancel);
                assert_eq!(v.doc.selection.width, 48.);
            });
        }
    });
}

#[test]
fn double_click_after_drawing_does_not_leave_a_dot() {
    for tool in [
        Tool::Arrow,
        Tool::RegionOutline,
        Tool::RegionFill,
        Tool::Mosaic,
        Tool::Pen,
        Tool::Highlight,
    ] {
        with_editor(|v, w, cx, copies| {
            v.tool = Some(tool);
            let start = position(v, w, 0.15, 0.15);
            let end = position(v, w, 0.3, 0.3);
            down(v, 1, start, w, cx);
            up(v, end, w, cx);
            assert_eq!(v.doc.objects.len(), 1);
            let p = position(v, w, 0.8, 0.8);
            down(v, 1, p, w, cx);
            up(v, p, w, cx);
            down(v, 2, p, w, cx);
            assert!(v.closed, "{tool:?}");
            assert_eq!(copies.borrow().len(), 1);
            assert_eq!(v.doc.objects.len(), 1);
        });
    }
}

#[test]
fn cancel_stroke_and_corner_clicks_never_copy() {
    with_editor(|v, w, cx, copies| {
        let p = position(v, w, 0.5, 0.5);
        v.tool = Some(Tool::Arrow);
        down(v, 1, p, w, cx);
        v.dismiss_layer(w, cx);
        assert!(v.drag.is_none());
        assert!(v.doc.objects.is_empty());
        key(v, "escape", w, cx);
        assert!(v.tool.is_none());
        let corner = position(v, w, 0., 0.);
        down(v, 1, corner, w, cx);
        up(v, corner, w, cx);
        down(v, 2, corner, w, cx);
        assert!(copies.borrow().is_empty() && !v.closed);
    });
}

#[test]
fn pointer_and_redaction_pixels_match_the_frozen_crop() {
    with_editor(|v, w, cx, _| {
        v.desktop.x = -48;
        v.selection_controls.pointer = true;
        v.pointer_stamp = Some(std::sync::Arc::new(
            super::pointer::PointerStamp::generated_fixture(-32, 18),
        ));
        let pixels = v.render_pixels(false).unwrap();
        let index = (10 * 48 + 8) * 4;
        assert_eq!(&pixels.rgba[index..index + 4], &[12, 34, 56, 100]);
        assert_eq!(*v.pin_document().unwrap().source, pixels);
        let mut mask =
            Annotation::new(Tool::RegionFill, ImagePoint::new(12., 12.), v.style.clone());
        mask.style.color = [22, 25, 77, 255];
        mask.points.push(ImagePoint::new(38., 38.));
        v.doc.add(mask);
        v.copy_image = Some(Rc::new(move |image| {
            assert_eq!(&image.rgba[index..index + 4], &[22, 25, 77, 255]);
            Ok(())
        }));
        v.action(Action::CopyKeep, w, cx);
        assert!(v.handled && !v.closed);
    });
}

#[test]
fn split_save_cancel_and_shortcuts_keep_default_save_and_number_tool_distinct() {
    with_window(|editor, visual, _| {
        visual.update(|w, cx| {
            editor.update(cx, |v, cx| {
                w.focus(&v.focus, cx);
                key(v, "s", w, cx);
                assert_eq!(v.tool, Some(Tool::Number));
                assert!(!v.busy);
                v.compact.popup = Some(super::compact::Popup::Save { save_as: false });
                key(v, "down", w, cx);
                key(v, "enter", w, cx);
                assert!(v.compact.popup.is_none());
            })
        });
        visual.run_until_parked();
        assert!(visual.did_prompt_for_new_path());
        visual.simulate_new_path_selection(|_| None);
        visual.run_until_parked();
        visual.update(|w, cx| {
            editor.update(cx, |v, cx| {
                assert!(!v.busy && !v.closed && v.saved.is_none());
                key(
                    v,
                    if cfg!(target_os = "macos") {
                        "cmd-shift-s"
                    } else {
                        "ctrl-shift-s"
                    },
                    w,
                    cx,
                );
            })
        });
        visual.run_until_parked();
        assert!(visual.did_prompt_for_new_path());
        visual.simulate_new_path_selection(|dir| Some(dir.join("other.png")));
        visual.run_until_parked();
        visual.update(|w, cx| {
            editor.update(cx, |v, cx| {
                assert!(v.saved.as_ref().unwrap().ends_with("other.png"));
                key(
                    v,
                    if cfg!(target_os = "macos") {
                        "cmd-s"
                    } else {
                        "ctrl-s"
                    },
                    w,
                    cx,
                );
            })
        });
        visual.run_until_parked();
        visual.update(|_, cx| {
            let v = editor.read(cx);
            assert!(
                v.saved
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("Screenshot-")
            );
            assert!(!v.closed && !v.busy && v.tool == Some(Tool::Number));
        });
    });
}

#[test]
fn masks_survive_crop_layering_copy_and_png_without_exposing_style_alpha() {
    use super::{Filter, Mask, Style, write_png};
    with_editor(|v, w, cx, _| {
        let source = ImageData {
            width: 64,
            height: 64,
            rgba: (0..4096)
                .flat_map(|i| {
                    let b = if (i % 64 + i / 64) % 2 == 0 { 0 } else { 255 };
                    [b, b, b, 255]
                })
                .collect(),
        };
        let observed = Rc::new(RefCell::new(Vec::new()));
        let copied = observed.clone();
        v.copy_image = Some(Rc::new(move |image| {
            assert_eq!((image.width, image.height), (48, 48));
            *copied.borrow_mut() = image.rgba.clone();
            Ok(())
        }));
        for filter in [Filter::Blur, Filter::Pixelate] {
            for mask in [Mask::Rectangle, Mask::Stroke] {
                let mut doc = Document::new(source.clone()).unwrap();
                doc.selection = v.doc.selection;
                let mut underneath =
                    Annotation::new(Tool::RegionFill, ImagePoint::new(4., 15.), Style::default());
                underneath.points.push(ImagePoint::new(58., 21.));
                doc.add(underneath);
                let mut cover = Annotation::new(
                    Tool::Mosaic,
                    ImagePoint::new(3., 12.),
                    Style {
                        filter,
                        mask,
                        opacity: Some(0),
                        color: [0; 4],
                        brush_size: 28,
                        mosaic_size: 10,
                        ..Style::default()
                    },
                );
                cover.points.push(ImagePoint::new(60., 53.));
                let id = doc.add(cover);
                let mut top = Annotation::new(
                    Tool::RegionFill,
                    ImagePoint::new(10., 10.),
                    Style {
                        color: [200, 6, 10, 255],
                        ..Style::default()
                    },
                );
                top.points.push(ImagePoint::new(19., 19.));
                doc.add(top);
                let full = doc.render_full().unwrap();
                let flat = doc.render().unwrap();
                for y in 0..48 {
                    assert_eq!(
                        &flat.rgba[y * 192..(y + 1) * 192],
                        &full.rgba[((y + 8) * 64 + 8) * 4..((y + 8) * 64 + 56) * 4]
                    );
                }
                assert_eq!(flat.rgba[(4 * 48 + 4) * 4..][..4], [200, 6, 10, 255]);
                assert!((20..235).contains(&flat.rgba[(24 * 48 + 24) * 4]));
                doc.update(id, |a| {
                    a.style.opacity = Some(255);
                    a.style.dashed = true;
                    a.style.color = [255; 4];
                });
                assert_eq!(doc.render().unwrap(), flat);
                v.doc = doc;
                v.action(Action::CopyKeep, w, cx);
                assert_eq!(*observed.borrow(), flat.rgba);
                let path = v.output_dir.join(format!("{filter:?}-{mask:?}.png"));
                write_png(&v.render_pixels(false).unwrap(), &path).unwrap();
                assert_eq!(
                    image::open(path).unwrap().into_rgba8().into_raw(),
                    flat.rgba
                );
                assert_eq!(v.doc.source.as_ref(), &source);
            }
        }
    });
}

#[test]
fn plain_pin_shortcuts_leave_objects_untouched_and_copy_the_same_pixels_as_png() {
    with_window(|editor, visual, _| {
        let copied = Rc::new(RefCell::new(Vec::new()));
        let sink = copied.clone();
        let expected = visual.update(|w, cx| {
            editor.update(cx, |v, cx| {
                w.focus(&v.focus, cx);
                let mut arrow =
                    Annotation::new(Tool::Arrow, ImagePoint::new(10., 12.), v.style.clone());
                arrow.points.push(ImagePoint::new(43., 34.));
                v.doc.add(arrow);
                let flat = v.render_pixels(false).unwrap();
                v.doc = v.pin_document().unwrap();
                v.pin = Some("test-pin".into());
                v.zoom = 0.25;
                let bounds =
                    gpui::Bounds::new(point(px(0.), px(0.)), gpui::size(px(120.), px(120.)));
                let (lens, _) = super::pin_lens::Lens::crop(
                    bounds,
                    point(px(40.), px(40.)),
                    point(px(70.), px(80.)),
                    1.,
                )
                .unwrap();
                v.viewer.lens = Some(lens);
                v.copy_image = Some(Rc::new(move |img| {
                    *sink.borrow_mut() = img.rgba.clone();
                    Ok(())
                }));
                for k in [
                    "escape",
                    "delete",
                    "1",
                    "p",
                    if cfg!(windows) { "ctrl-z" } else { "cmd-z" },
                ] {
                    key(v, k, w, cx);
                }
                assert!(v.plain_pin() && !v.closed && v.tool.is_none() && v.parameters.is_none());
                assert_eq!(v.doc.objects.len(), 1);
                key(v, if cfg!(windows) { "ctrl-c" } else { "cmd-c" }, w, cx);
                key(v, if cfg!(windows) { "ctrl-s" } else { "cmd-s" }, w, cx);
                flat
            })
        });
        visual.run_until_parked();
        visual.update(|_, cx| {
            let v = editor.read(cx);
            assert!(v.plain_pin() && !v.closed && !v.busy);
            let saved = image::open(v.saved.as_ref().unwrap()).unwrap().into_rgba8();
            assert_eq!(saved.dimensions(), (expected.width, expected.height));
            assert_eq!(*copied.borrow(), expected.rgba);
            assert_eq!(saved.into_raw(), expected.rgba);
        });
    });
}
