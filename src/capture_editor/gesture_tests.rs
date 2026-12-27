use super::{
    Action, Annotation, CaptureEditor, Document, Drag, Group, ImageData, ImagePoint, Language,
    PinStore, PixelRect, RadialItem, Rect, Tool, defaults,
};
use gpui::{
    AppContext, Context, Empty, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseMoveEvent,
    TestAppContext, Window, point, px,
};
use std::{cell::RefCell, rc::Rc};

fn key_down(key: &'static str) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke::parse(key).unwrap(),
        is_held: false,
        prefer_character_input: false,
    }
}

fn tab_up() -> KeyUpEvent {
    KeyUpEvent {
        keystroke: Keystroke::parse("tab").unwrap(),
    }
}

fn move_pointer(
    view: &mut CaptureEditor,
    x: f32,
    y: f32,
    pressed: bool,
    w: &mut Window,
    cx: &mut Context<CaptureEditor>,
) {
    view.pointer_move(
        &MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button: pressed.then_some(MouseButton::Left),
            ..Default::default()
        },
        w,
        cx,
    );
}

fn across_deactivation(
    before: impl FnOnce(&mut CaptureEditor, &mut Window, &mut Context<CaptureEditor>),
    after: impl FnOnce(&mut CaptureEditor, &mut Window, &mut Context<CaptureEditor>),
) {
    let root = tempfile::tempdir().unwrap();
    let mut app = TestAppContext::single();
    let mut editor = None;
    let (_, visual) = app.add_window_view(|w, cx| {
        let doc = Document::new(ImageData {
            width: 64,
            height: 64,
            rgba: vec![100; 64 * 64 * 4],
        })
        .unwrap();
        editor = Some(cx.new(|cx| {
            let mut view = CaptureEditor::new(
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
                true,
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
            view.defaults = Some(Rc::new(RefCell::new(
                defaults::DefaultsStore::open(root.path()).unwrap(),
            )));
            view.selected_area = true;
            view.pointer = [400., 400.];
            view
        }));
        Empty
    });
    let editor = editor.unwrap();
    visual.update(|w, _| w.activate_window());
    visual.run_until_parked();
    visual.update(|w, cx| {
        editor.update(cx, |v, cx| {
            assert!(w.is_window_active());
            before(v, w, cx);
            v.shift_color_pending = true;
            v.shift_color_down = true;
        })
    });
    visual.deactivate_window();
    visual.update(|w, cx| {
        editor.update(cx, |v, _| {
            assert!(!w.is_window_active());
            assert!(
                !v.shift_color_pending && !v.shift_color_down,
                "activation observer did not run"
            );
            w.activate_window();
        })
    });
    visual.run_until_parked();
    visual.update(|w, cx| {
        editor.update(cx, |v, cx| {
            assert!(w.is_window_active());
            after(v, w, cx);
        })
    });
}

// Seed the same state as capture-parameter-slider mouse-down without real input.
fn begin_slider(
    v: &mut CaptureEditor,
    selected: bool,
    w: &mut Window,
    cx: &mut Context<CaptureEditor>,
) {
    v.choose(Group::Pen, w, cx);
    if selected {
        let mut object = Annotation::new(Tool::Pen, ImagePoint::new(4., 4.), v.style.clone());
        object.points.push(ImagePoint::new(20., 20.));
        v.selected = Some(v.doc.add(object));
    }
    v.parameters(Group::Pen, false, cx);
    v.parameter_anchor = [12., 12.];
    v.begin_scrub(Group::Pen, super::properties::Field::Primary, 108.);
}

#[test]
fn menu_missing_release_does_not_select_on_plain_tab() {
    across_deactivation(
        |v, w, cx| {
            v.key_down(&key_down("ctrl-tab"), w, cx);
            assert!(v.menu.as_ref().unwrap().held);
        },
        |v, w, cx| {
            move_pointer(v, 400., 80., false, w, cx);
            v.key_down(&key_down("tab"), w, cx);
            v.key_up(&tab_up(), w, cx);
            println!("menu missing release after refocus tool={:?}", v.tool);
            assert_eq!(
                v.tool, None,
                "stale menu gesture selected an annotation tool"
            );
        },
    );
}

#[test]
fn slider_missing_release_settles_and_ignores_buttonless_move() {
    across_deactivation(
        |v, w, cx| {
            begin_slider(v, true, w, cx);
            move_pointer(v, 150., 40., true, w, cx);
            assert_eq!(v.style.width, 17.);
            assert_eq!(v.edit_revision, 0);
        },
        |v, w, cx| {
            move_pointer(v, 300., 40., false, w, cx);
            println!(
                "slider missing release after refocus width={} revision={}",
                v.style.width, v.edit_revision
            );
            assert_eq!(
                v.style.width, 17.,
                "buttonless movement continued the stale slider gesture"
            );
            assert_eq!(v.edit_revision, 1);
            assert_eq!(v.doc.objects[0].style.width, 17.);
            let store = v.defaults.as_ref().unwrap().borrow();
            assert_eq!(
                defaults::DefaultsStore::open(&v.output_dir)
                    .unwrap()
                    .value
                    .styles[Tool::Pen as usize]
                    .width,
                17.
            );
            assert_eq!(store.value.styles[Tool::Pen as usize].width, 17.);
        },
    );
}

#[test]
fn menu_late_release_does_not_execute_close_command() {
    across_deactivation(
        |v, w, cx| {
            // Busy makes an attempted Close observable without closing even the test window.
            v.busy = true;
            v.radial_layout.0[0] = Some(RadialItem::Close);
            v.key_down(&key_down("ctrl-tab"), w, cx);
            move_pointer(v, 400., 80., false, w, cx);
        },
        |v, w, cx| {
            move_pointer(v, 400., 80., false, w, cx);
            v.key_up(&tab_up(), w, cx);
            assert!(!v.closed);
            assert_eq!(v.message, None, "late release attempted the Close command");
            assert_eq!(v.tool, None);
        },
    );
}

#[test]
fn menu_normal_release_still_selects_tool() {
    across_deactivation(
        |v, w, cx| {
            v.key_down(&key_down("ctrl-tab"), w, cx);
            move_pointer(v, 400., 80., false, w, cx);
            v.key_up(&tab_up(), w, cx);
            assert_eq!(v.tool, Some(Tool::Arrow));
        },
        |v, w, cx| {
            v.key_up(&tab_up(), w, cx);
            assert_eq!(v.tool, Some(Tool::Arrow));
            assert_eq!(v.edit_revision, 0);
        },
    );
}

#[test]
fn menu_normal_release_still_executes_close_command() {
    across_deactivation(
        |v, w, cx| {
            v.busy = true;
            v.radial_layout.0[0] = Some(RadialItem::Close);
            v.key_down(&key_down("ctrl-tab"), w, cx);
            move_pointer(v, 400., 80., false, w, cx);
            v.key_up(&tab_up(), w, cx);
            assert_eq!(
                v.message.as_deref(),
                Some("Saving; try closing again shortly")
            );
        },
        |v, _, _| assert!(!v.closed),
    );
}

#[test]
fn fixed_menu_and_parameter_panel_survive_deactivation() {
    across_deactivation(
        |v, w, cx| {
            v.choose(Group::Pen, w, cx);
            v.key_down(&key_down("ctrl-tab"), w, cx);
            v.key_up(&tab_up(), w, cx);
            assert!(!v.menu.as_ref().unwrap().held);
            v.parameters(Group::Pen, false, cx);
        },
        |v, w, cx| {
            assert!(!v.menu.as_ref().unwrap().held);
            assert_eq!(v.parameters, Some(Group::Pen));
            move_pointer(v, 300., 40., false, w, cx);
            v.key_up(&tab_up(), w, cx);
            assert_eq!(v.tool, Some(Tool::Pen));
            assert_eq!(v.style.width, 3.);
            assert_eq!(v.edit_revision, 0);
        },
    );
}

#[test]
fn slider_late_release_does_not_settle_twice_and_can_undo_redo() {
    across_deactivation(
        |v, w, cx| {
            begin_slider(v, true, w, cx);
            v.tool = None;
            move_pointer(v, 150., 40., true, w, cx);
        },
        |v, w, cx| {
            assert_eq!(v.edit_revision, 1);
            assert_eq!(v.doc.objects[0].style.width, 17.);
            assert_eq!(
                v.defaults.as_ref().unwrap().borrow().value.styles[Tool::Pen as usize].width,
                17.
            );
            for _ in 0..2 {
                v.pointer_up(&Default::default(), w, cx);
                move_pointer(v, 300., 40., false, w, cx);
                assert_eq!(v.style.width, 17.);
                assert_eq!(v.edit_revision, 1);
            }
            v.action(Action::Undo, w, cx);
            assert_eq!(v.doc.objects.len(), 1);
            assert_eq!(v.doc.objects[0].style.width, 3.);
            assert_eq!(v.edit_revision, 2);
            v.action(Action::Redo, w, cx);
            assert_eq!(v.doc.objects[0].style.width, 17.);
            assert_eq!(v.edit_revision, 3);
            v.choose(Group::Pen, w, cx);
            assert_eq!(
                v.style.width, 17.,
                "Undo does not roll back normal persisted defaults"
            );
        },
    );
}

#[test]
fn slider_normal_release_settles_once_before_deactivation() {
    across_deactivation(
        |v, w, cx| {
            begin_slider(v, true, w, cx);
            move_pointer(v, 150., 40., true, w, cx);
            v.pointer_up(&Default::default(), w, cx);
            assert_eq!(v.edit_revision, 1);
        },
        |v, w, cx| {
            v.pointer_up(&Default::default(), w, cx);
            move_pointer(v, 300., 40., false, w, cx);
            assert_eq!(v.style.width, 17.);
            assert_eq!(v.doc.objects[0].style.width, 17.);
            assert_eq!(v.styles[Tool::Pen as usize].width, 17.);
            assert_eq!(v.edit_revision, 1);
            v.action(Action::Undo, w, cx);
            assert_eq!(v.doc.objects[0].style.width, 3.);
        },
    );
}

#[test]
fn slider_unchanged_value_does_not_create_a_document_revision() {
    for normal_release in [false, true] {
        across_deactivation(
            |v, w, cx| {
                begin_slider(v, true, w, cx);
                if normal_release {
                    v.pointer_up(&Default::default(), w, cx);
                }
            },
            |v, w, cx| {
                assert_eq!(v.style.width, 3.);
                assert_eq!(v.doc.objects[0].style.width, 3.);
                assert_eq!(v.edit_revision, 0);
                v.pointer_up(&Default::default(), w, cx);
                assert_eq!(v.edit_revision, 0);
            },
        );
    }
}

#[test]
fn slider_without_selected_object_persists_default_and_can_dismiss_panel() {
    across_deactivation(
        |v, w, cx| {
            begin_slider(v, false, w, cx);
            move_pointer(v, 150., 40., true, w, cx);
        },
        |v, w, cx| {
            assert_eq!(v.edit_revision, 0);
            assert_eq!(v.styles[Tool::Pen as usize].width, 17.);
            assert!(v.doc.objects.is_empty());
            v.key_down(&key_down("escape"), w, cx);
            assert_eq!(v.parameters, None);
            v.pointer_up(&Default::default(), w, cx);
            move_pointer(v, 300., 40., false, w, cx);
            assert_eq!(v.style.width, 17.);
            assert_eq!(v.edit_revision, 0);
            assert!(!v.closed);
            v.choose(Group::Arrow, w, cx);
            v.choose(Group::Pen, w, cx);
            assert_eq!(v.style.width, 17.);
        },
    );
}

#[test]
fn font_and_mosaic_sliders_settle_their_own_defaults() {
    for (group, tool, value) in [
        (Group::Text, Tool::Text, 42.),
        (Group::Number, Tool::Number, 60.),
        (Group::Mosaic, Tool::Mosaic, 20.),
    ] {
        across_deactivation(
            |v, w, cx| {
                v.defaults.as_ref().unwrap().borrow_mut().value.region = Tool::Mosaic;
                v.choose(group, w, cx);
                assert_eq!(v.tool, Some(tool));
                v.parameters(group, false, cx);
                v.begin_scrub(group, super::properties::Field::Primary, 0.);
                move_pointer(v, (value - v.parameter_value(group)) * 3., 40., true, w, cx);
            },
            |v, w, cx| {
                move_pointer(v, 300., 40., false, w, cx);
                v.pointer_up(&Default::default(), w, cx);
                assert_eq!(v.parameter_value(group), value);
                assert_eq!(v.edit_revision, 0);
                let defaults = defaults::DefaultsStore::open(&v.output_dir).unwrap().value;
                let style = &defaults.styles[tool as usize];
                assert_eq!(
                    if tool == Tool::Mosaic {
                        style.mosaic_size as f32
                    } else {
                        style.font_size
                    },
                    value
                );
            },
        );
    }
}

#[test]
fn canvas_selection_drag_and_shift_are_still_cancelled() {
    let original = Rect {
        x: 4.,
        y: 4.,
        width: 32.,
        height: 32.,
    };
    across_deactivation(
        |v, _, _| {
            v.doc.selection = Rect {
                x: 16.,
                y: 16.,
                ..original
            };
            v.drag = Some(Drag::MoveSelection {
                start: ImagePoint::new(4., 4.),
                original,
            });
        },
        |v, w, cx| {
            assert_eq!(v.doc.selection, original);
            v.pointer_up(&Default::default(), w, cx);
            move_pointer(v, 50., 50., false, w, cx);
            assert_eq!(v.doc.selection, original);
            assert_eq!(v.edit_revision, 0);
        },
    );
}

#[test]
fn canvas_drawing_is_still_discarded_on_deactivation() {
    across_deactivation(
        |v, _, _| {
            let mut object = Annotation::new(Tool::Pen, ImagePoint::new(4., 4.), v.style.clone());
            object.points.push(ImagePoint::new(20., 20.));
            v.drag = Some(Drag::Draw { object });
        },
        |v, w, cx| {
            v.pointer_up(&Default::default(), w, cx);
            move_pointer(v, 50., 50., false, w, cx);
            assert!(v.doc.objects.is_empty());
            assert_eq!(v.edit_revision, 0);
        },
    );
}

#[test]
fn slider_switch_tool_settles_the_original_target_before_release_or_deactivation() {
    for released in [false, true] {
        for selected in [false, true] {
            across_deactivation(
                |view, window, cx| {
                    begin_slider(view, selected, window, cx);
                    move_pointer(view, 150., 40., true, window, cx);
                    view.radial_layout.0[0] = Some(RadialItem::Arrow);
                    view.key_down(&key_down("1"), window, cx);
                    assert_eq!(view.tool, Some(Tool::Arrow));
                    move_pointer(view, 195., 40., true, window, cx);
                    if released {
                        view.pointer_up(&Default::default(), window, cx);
                    }
                },
                |view, window, cx| {
                    view.pointer_up(&Default::default(), window, cx);
                    assert_eq!(view.edit_revision, u64::from(selected));
                    assert!(view.scrub.is_none());
                    assert_eq!(view.style.width, 3., "a Pen gesture changed Arrow");
                    let defaults = view.defaults.as_ref().unwrap().borrow();
                    assert_eq!(defaults.value.styles[Tool::Arrow as usize].width, 3.);
                    assert_eq!(defaults.value.styles[Tool::Pen as usize].width, 17.);
                    if selected {
                        assert_eq!(view.doc.objects[0].style.width, 17.);
                    }
                },
            );
        }
    }
}

#[test]
fn slider_active_drag_cannot_retarget_another_parameter_panel() {
    for from_menu in [false, true] {
        across_deactivation(
            |view, window, cx| {
                begin_slider(view, false, window, cx);
                move_pointer(view, 150., 40., true, window, cx);
                view.parameters(Group::Arrow, from_menu, cx);
                move_pointer(view, 195., 40., true, window, cx);
            },
            |view, window, cx| {
                view.pointer_up(&Default::default(), window, cx);
                assert_eq!(view.edit_revision, 0);
                assert_eq!(
                    view.defaults.as_ref().unwrap().borrow().value.styles[Tool::Arrow as usize]
                        .width,
                    3.
                );
                assert_eq!(
                    view.defaults.as_ref().unwrap().borrow().value.styles[Tool::Pen as usize].width,
                    32.
                );
                view.parameters(Group::Arrow, from_menu, cx);
                assert_eq!(view.tool, Some(Tool::Arrow));
                assert_eq!(view.style.width, 3.);
            },
        );
    }
}

#[test]
fn toolbar_keys_ignore_custom_radial_actions_and_allow_continuous_strokes() {
    across_deactivation(
        |v, w, cx| {
            v.radial = false;
            v.radial_layout.0 = [Some(RadialItem::Close); 8];
            for (key, group) in ["1", "2", "3", "4", "5"].into_iter().zip(Group::ALL) {
                v.key_down(&key_down(key), w, cx);
                assert!(!v.closed);
                assert!(v.tool.is_some());
                assert_eq!(v.group(), group);
            }
            v.key_down(&key_down("7"), w, cx);
            assert!(!v.closed);
            assert!(!v.magnifier_visible());
            v.key_down(&key_down("1"), w, cx);
            for n in 1..=3 {
                v.pointer_down(
                    &gpui::MouseDownEvent {
                        position: point(px(300.), px(200.)),
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                move_pointer(v, 450., 350., true, w, cx);
                assert_eq!(v.doc.objects.len(), n - 1);
                if n == 3 {
                    break;
                }
                let up = gpui::MouseUpEvent {
                    position: point(px(450.), px(350.)),
                    button: MouseButton::Left,
                    ..Default::default()
                };
                v.pointer_up(&up, w, cx);
                v.pointer_up(&up, w, cx);
                assert_eq!(v.doc.objects.len(), n);
                assert_eq!(v.tool, Some(Tool::Arrow));
            }
        },
        |v, w, cx| {
            assert!(v.drag.is_none());
            assert_eq!(v.doc.objects.len(), 2);
            v.toggle_tool(Group::Arrow, w, cx);
            assert!(v.tool.is_none() && v.selected.is_none());
            assert!(v.doc.undo());
            assert_eq!(v.doc.objects.len(), 1);
        },
    );
}

#[test]
fn help_is_local_and_closes_on_focus_loss_without_changing_saved_options() {
    across_deactivation(
        |v, w, cx| {
            v.selection_controls.help = true;
            v.selection_handler = Some(Rc::new(|_, _| panic!("help must not write preferences")));
            v.key_down(&key_down("f1"), w, cx);
            v.key_down(
                &KeyDownEvent {
                    is_held: true,
                    ..key_down("f1")
                },
                w,
                cx,
            );
            assert!(v.help_open && !v.selection_saving);
        },
        |v, w, cx| {
            assert!(!v.help_open && v.selection_controls.help);
            v.key_down(&key_down("f1"), w, cx);
            v.key_down(&key_down("ctrl-tab"), w, cx);
            assert!(!v.help_open && v.menu.is_some());
            v.key_down(&key_down("f1"), w, cx);
            assert!(!v.help_open);
        },
    );
}

#[cfg(windows)]
#[test]
fn passive_monitor_never_opens_help_or_magnifier() {
    across_deactivation(
        |v, w, cx| {
            v.monitor_selection = true;
            v.overlay_follower = Some(Default::default());
            v.selected_area = false;
            v.selection_controls.assist = true;
            v.key_down(&key_down("f1"), w, cx);
            assert!(!v.has_controls() && !v.help_open && !v.magnifier_visible());
        },
        |_, _, _| {},
    );
}

#[test]
fn compact_tool_keys_cycle_without_timeouts_and_leave_other_modes_alone() {
    across_deactivation(
        |v, w, cx| {
            v.key_down(&key_down("q"), w, cx);
            assert!(v.tool.is_none());
            v.radial = false;
            v.selected_area = false;
            v.key_down(&key_down("q"), w, cx);
            assert!(v.tool.is_none());
            v.selected_area = true;
            for (key, group) in ["q", "w", "e", "a", "s"].into_iter().zip(Group::ALL) {
                v.key_down(&key_down(key), w, cx);
                assert_eq!(v.group(), group);
                assert!(v.tool.is_some() && v.parameters.is_none());
                let tool = v.tool;
                v.key_down(
                    &KeyDownEvent {
                        is_held: true,
                        ..key_down(key)
                    },
                    w,
                    cx,
                );
                assert!(v.parameters.is_none());
                v.key_down(&key_down(key), w, cx);
                assert_eq!(v.parameters, Some(group));
                v.key_down(&key_down(key), w, cx);
                assert!(v.parameters.is_none());
                assert_eq!(v.tool, tool);
                v.key_down(&key_down(key), w, cx);
                v.key_down(&key_down("escape"), w, cx);
                assert!(v.parameters.is_none() && !v.closed);
                assert_eq!(v.tool, tool);
                v.key_down(&key_down("p"), w, cx);
                assert_eq!(v.parameters, Some(group));
                v.key_down(&key_down("escape"), w, cx);
            }
            v.key_down(&key_down("p"), w, cx);
            v.key_down(&key_down("e"), w, cx);
            assert_eq!(v.parameters, Some(Group::Pen));
            v.key_down(&key_down("escape"), w, cx);
            assert!(v.parameters.is_none());
            for key in ["shift-q", "alt-w", "ctrl-a", "ctrl-alt-s"] {
                v.key_down(&key_down(key), w, cx);
            }
            assert_eq!(v.tool, Some(Tool::Pen));
            assert!(!v.busy);
            v.pointer_down(
                &gpui::MouseDownEvent {
                    button: MouseButton::Left,
                    position: point(px(350.), px(320.)),
                    click_count: 1,
                    ..Default::default()
                },
                w,
                cx,
            );
            v.key_down(&key_down("a"), w, cx);
            assert!(matches!(v.drag, Some(Drag::Draw { .. })));
            assert_eq!(v.tool, Some(Tool::Pen));
        },
        |v, w, cx| {
            assert!(v.drag.is_none() && v.doc.objects.is_empty());
            v.key_down(&key_down("s"), w, cx);
            assert_eq!(v.tool, Some(Tool::Number));
            v.pin = Some("fixture-pin".into());
            v.key_down(&key_down("w"), w, cx);
            assert_eq!(v.tool, Some(Tool::Number));
            v.pin = None;
            v.selection_complete = Some(Rc::new(RefCell::new(None)));
            v.key_down(&key_down("e"), w, cx);
            assert_eq!(v.tool, Some(Tool::Number));
        },
    );
}

#[test]
fn wheel_targets_selected_or_next_only_and_flushes_once_on_blur() {
    across_deactivation(
        |v, w, cx| {
            let event = gpui::ScrollEvent {
                delta: gpui::ScrollDelta::Lines(point(0., 3.)),
                ..Default::default()
            };
            v.radial = false;
            v.choose(Group::Pen, w, cx);
            let old = v.doc.add(Annotation::new(
                Tool::Pen,
                ImagePoint::new(10., 10.),
                v.style.clone(),
            ));
            let width = v.style.width;
            v.wheel_adjust(&event, w, cx);
            assert_eq!(v.doc.objects[0].style.width, width);
            assert_eq!(v.style.width, width + 1.);
            v.finish_wheel(cx);
            v.selected = Some(old);
            v.style = v.doc.objects[0].style.clone();
            v.tool = None;
            for _ in 0..3 {
                v.wheel_adjust(&event, w, cx);
            }
            assert_eq!(v.doc.objects[0].style.width, width + 3.);
            assert_eq!(
                v.defaults.as_ref().unwrap().borrow().value.styles[Tool::Pen as usize].width,
                width + 1.
            );
        },
        |v, w, cx| {
            let width = v.doc.objects[0].style.width;
            assert_eq!(
                v.defaults.as_ref().unwrap().borrow().value.styles[Tool::Pen as usize].width,
                width
            );
            assert!(!v.wheel.changed);
            v.action(Action::Undo, w, cx);
            assert_eq!(v.doc.objects[0].style.width, width - 3.);
            v.action(Action::Redo, w, cx);
            assert_eq!(v.doc.objects[0].style.width, width);
        },
    );
}

#[test]
fn wheel_respects_text_fill_filters_and_pixel_deltas() {
    across_deactivation(
        |v, w, cx| {
            let mut event = gpui::ScrollEvent {
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(12.))),
                ..Default::default()
            };
            v.choose(Group::Text, w, cx);
            let size = v.style.font_size;
            for _ in 0..2 {
                v.wheel_adjust(&event, w, cx);
            }
            assert_eq!(v.style.font_size, size);
            v.wheel_adjust(&event, w, cx);
            assert_eq!(v.style.font_size, size + 1.);
            v.finish_wheel(cx);
            event.delta = gpui::ScrollDelta::Pixels(point(px(0.), px(-432.)));
            v.wheel_adjust(&event, w, cx);
            assert_eq!(v.style.font_size, size);
            v.finish_wheel(cx);
            v.choose(Group::Number, w, cx);
            let number = v.style.font_size;
            v.wheel_adjust(&event, w, cx);
            assert_eq!(v.style.font_size, number - 1.);
            v.finish_wheel(cx);
            v.choose(Group::Region, w, cx);
            v.region = Tool::RegionFill;
            v.tool = Some(Tool::RegionFill);
            let fill = v.style.clone();
            v.wheel_adjust(&event, w, cx);
            assert_eq!(v.style, fill);
            v.choose(Group::Mosaic, w, cx);
            let block = v.style.mosaic_size;
            v.wheel_adjust(&event, w, cx);
            assert_eq!(v.style.mosaic_size, block - 1);
            v.finish_wheel(cx);
            v.begin_text(None, ImagePoint::new(3., 4.), w, cx);
            v.wheel_adjust(&event, w, cx);
            assert!(!v.wheel.changed);
        },
        |_, _, _| {},
    );
}

#[test]
fn migrated_mask_defaults_do_not_steal_shape_key_and_modifier_wheel_ignores_masks() {
    use super::Mask;
    across_deactivation(
        |v, w, cx| {
            v.radial = false;
            v.defaults.as_ref().unwrap().borrow_mut().value.region = Tool::Mosaic;
            v.key_down(&key_down("w"), w, cx);
            assert_eq!(v.tool, Some(Tool::RegionOutline));
            v.key_down(&key_down("r"), w, cx);
            assert_eq!(v.tool, Some(Tool::Mosaic));
            let mut held = key_down("r");
            held.is_held = true;
            v.key_down(&held, w, cx);
            assert_eq!(v.parameters, None);
            v.key_down(&key_down("r"), w, cx);
            assert_eq!(v.parameters, Some(Group::Mosaic));
            v.key_down(&key_down("r"), w, cx);
            assert_eq!(v.parameters, None);
            v.style.mask = Mask::Stroke;
            let mut event = gpui::ScrollEvent {
                delta: gpui::ScrollDelta::Lines(point(0., -3.)),
                ..Default::default()
            };
            event.modifiers.control = cfg!(windows);
            event.modifiers.platform = cfg!(target_os = "macos");
            let original = v.style.clone();
            v.wheel_adjust(&event, w, cx);
            assert_eq!(v.style, original);
            v.key_down(&key_down("e"), w, cx);
            let id = v.doc.add(Annotation::new(
                Tool::Pen,
                ImagePoint::new(25., 25.),
                v.style.clone(),
            ));
            v.selected = Some(id);
            let old = v.style.clone();
            for _ in 0..4 {
                v.wheel_adjust(&event, w, cx);
            }
            assert_eq!(v.doc.objects[0].style.opacity, Some(204));
            assert_eq!(v.style.width, old.width);
            v.action(Action::Undo, w, cx);
            assert_eq!(v.doc.objects[0].style, old);
            v.action(Action::Redo, w, cx);
            assert_eq!(v.doc.objects[0].style.opacity, Some(204));
            v.pin = Some("isolated".into());
            v.wheel_adjust(&event, w, cx);
            assert!(!v.wheel.changed);
            v.pin = None;
            v.key_down(&key_down("4"), w, cx);
            assert_eq!(v.tool, Some(Tool::Text));
            v.key_down(&key_down("5"), w, cx);
            assert_eq!(v.tool, Some(Tool::Number));
        },
        |_, _, _| {},
    );
}

#[test]
fn letters_follow_the_last_visible_counter_and_preserve_edits_in_history() {
    use super::{glyphs, properties::Field};
    across_deactivation(
        |v, w, cx| {
            v.radial = false;
            v.choose(Group::Number, w, cx);
            v.style.letters = true;
            v.adjust(Group::Number, Field::Start, 26., true, w, cx);
            for (x, label) in [(120., "Z"), (180., "AA")] {
                v.pointer_down(
                    &gpui::MouseDownEvent {
                        position: point(px(x), px(320.)),
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                assert_eq!(
                    glyphs::label(v.doc.objects.last().unwrap().number, true),
                    label
                );
            }
            v.adjust(Group::Number, Field::Start, 5., true, w, cx);
            assert_eq!(v.doc.objects[1].number, 5);
            assert_eq!(v.next_number(), 6);
            v.action(Action::Undo, w, cx);
            assert_eq!(v.doc.objects[1].number, 27);
            assert_eq!(v.field_value(Group::Number, Field::Start), 27.);
            v.action(Action::Redo, w, cx);
            assert_eq!(v.doc.objects[1].number, 5);
            v.choose(Group::Number, w, cx);
            assert_eq!(v.next_number(), 6);
        },
        |_, _, _| {},
    );
}
