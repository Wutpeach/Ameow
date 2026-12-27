use super::*;

#[cfg(feature = "notes-fixture")]
impl EditorOwner {
    pub(crate) fn exit_fixture_unhandled(root: PathBuf, output: PathBuf, cx: &mut App) -> Self {
        let mut owner = Self::new(root).unwrap();
        owner.fixture_hidden = true;
        owner.fixture_cloaked_geometry =
            std::env::args().any(|arg| arg == "--capture-reentry-proof");
        let display = screen_capture::displays().unwrap().remove(0).physical;
        owner
            .open_prepared(
                DesktopSnapshot {
                    bounds: PixelRect {
                        width: 240,
                        height: 160,
                        ..display
                    },
                    image: PixelImage::new(240, 160, vec![180; 240 * 160 * 4]).unwrap(),
                },
                CandidateSnapshot::default(),
                output,
                Language::Chinese,
                false,
                true,
                false,
                cx,
            )
            .unwrap();
        owner
    }
    pub(crate) fn exit_fixture_discard(&mut self, cx: &mut App) {
        for view in self
            .windows
            .iter()
            .filter_map(|v| v.upgrade())
            .collect::<Vec<_>>()
        {
            if view.read(cx).closed {
                continue;
            }
            let handle = view.read(cx).handle;
            handle
                .update(cx, |_, w, cx| {
                    view.update(cx, |v, cx| {
                        v.close(w, cx);
                    })
                })
                .unwrap();
        }
    }

    #[cfg(windows)]
    pub(crate) fn exit_fixture_has_host_marker(&self, cx: &App) -> bool {
        self.active_peers
            .borrow()
            .iter()
            .filter_map(|view| view.upgrade())
            .any(|view| {
                view.read(cx)
                    .doc
                    .source
                    .rgba
                    .starts_with(&[231, 84, 70, 255])
            })
    }

    #[cfg(windows)]
    pub(crate) fn exit_fixture_snap_raster(&self, output: &Path, cx: &mut App) {
        let editor = self
            .windows
            .iter()
            .filter_map(|view| view.upgrade())
            .find(|view| view.read(cx).candidate.is_some())
            .expect("initial window candidate on the pointer's display");
        let view = editor.read(cx);
        let candidate = view.candidate.unwrap();
        view.handle
            .update(cx, |_, window, cx| {
                let view = editor.read(cx);
                let [x, y, width, height] = view.screen_rect(candidate, window);
                let scale = window.scale_factor();
                let raster = window.render_to_image().unwrap();
                let left = ((x - 16.) * scale).clamp(0., (raster.width() - 1) as f32) as u32;
                let top = ((y - 32.) * scale).clamp(0., (raster.height() - 1) as f32) as u32;
                let right = ((x + width + 16.) * scale)
                    .clamp((left + 1) as f32, raster.width() as f32)
                    as u32;
                let bottom = ((y + height + 16.) * scale)
                    .clamp((top + 1) as f32, raster.height() as f32)
                    as u32;
                image::imageops::crop_imm(&raster, left, top, right - left, bottom - top)
                    .to_image()
                    .save(output)
                    .unwrap();
            })
            .unwrap();
    }
}

fn mouse(position: [f32; 2]) -> Point<Pixels> {
    point(px(position[0]), px(position[1]))
}
fn stroke(
    v: &mut CaptureEditor,
    g: Group,
    from: [f32; 2],
    to: [f32; 2],
    w: &mut Window,
    cx: &mut Context<CaptureEditor>,
) {
    v.choose(g, w, cx);
    v.pointer_down(
        &MouseDownEvent {
            button: MouseButton::Left,
            position: mouse(from),
            click_count: 1,
            ..Default::default()
        },
        w,
        cx,
    );
    v.pointer_move(
        &MouseMoveEvent {
            position: mouse(to),
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        },
        w,
        cx,
    );
    v.pointer_up(
        &MouseUpEvent {
            button: MouseButton::Left,
            position: mouse(to),
            click_count: 1,
            ..Default::default()
        },
        w,
        cx,
    );
}
async fn frame(cx: &mut AsyncWindowContext) {
    cx.background_executor()
        .timer(Duration::from_millis(80))
        .await;
    cx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
}
fn screenshot(w: &mut Window, path: &Path) {
    w.render_to_image()
        .expect("native screenshot editor raster")
        .save(path)
        .unwrap();
}
fn check_drafts(view: &Entity<CaptureEditor>, w: &mut Window, cx: &mut App, output: &Path) {
    let base = view.read(cx).image.clone().unwrap();
    let count = view.read(cx).doc.objects.len();
    for tool in [
        Tool::Arrow,
        Tool::RegionOutline,
        Tool::RegionFill,
        Tool::Mosaic,
        Tool::Pen,
        Tool::Highlight,
    ] {
        view.update(cx, |v, cx| {
            v.tool = Some(tool);
            v.pointer_down(
                &MouseDownEvent {
                    button: MouseButton::Left,
                    position: mouse([185., 155.]),
                    click_count: 1,
                    ..Default::default()
                },
                w,
                cx,
            );
            v.pointer_move(
                &MouseMoveEvent {
                    position: mouse([356., 243.]),
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                },
                w,
                cx,
            );
        });
        w.refresh();
        let _ = w.draw(cx);
        let v = view.read(cx);
        assert!(Arc::ptr_eq(&base, v.image.as_ref().unwrap()));
        assert!(v.draft_image.is_some(), "missing {tool:?} draft");
        assert_eq!(v.doc.objects.len(), count);
        if tool == Tool::Arrow {
            let file = if v.pin.is_some() {
                "draft-pin.png"
            } else {
                "draft-overlay.png"
            };
            screenshot(w, &output.join(file));
        }
        view.update(cx, |v, cx| {
            v.key_down(
                &KeyDownEvent {
                    keystroke: Keystroke::parse("escape").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                },
                w,
                cx,
            );
            assert!(v.drag.is_none());
            v.tool = None;
        });
    }
    w.refresh();
    let _ = w.draw(cx);
    assert!(view.read(cx).draft_image.is_none());
    assert_eq!(view.read(cx).doc.objects.len(), count);
}
fn extended_example(v: &mut CaptureEditor, w: &mut Window, cx: &mut Context<CaptureEditor>) {
    for a in &mut v.doc.objects {
        let style = &mut a.style;
        match a.tool {
            Tool::Arrow => {
                style.width = 6.;
                style.tip = Tip::Open;
                style.direction = Direction::Both;
                style.dashed = true;
            }
            Tool::RegionOutline => {
                style.shape = Shape::Ellipse;
                style.fill = true;
                style.color = properties::COLORS[1];
                style.width = 5.;
                style.dashed = true;
            }
            Tool::RegionFill => {
                style.radius = 19;
                style.color = properties::COLORS[2];
                style.opacity = Some(175);
            }
            Tool::Pen => {
                style.soft = true;
                style.width = 16.;
                style.color = properties::COLORS[1];
            }
            Tool::Highlight => {
                style.width = 26.;
                style.opacity = Some(149);
                style.brush = Brush::Square;
            }
            Tool::Number => {
                a.number = 27;
                style.start = 27;
                style.font_size = 62.;
                style.letters = true;
                style.hollow = true;
            }
            Tool::Text => {
                style.font_size = 34.;
                style.bold = true;
                style.underline = true;
                style.italic = true;
                style.background = Some([24, 31, 54, 255]);
                style.color = properties::COLORS[1];
                style.outline = Some([255; 4]);
            }
            Tool::Mosaic => {}
        }
    }
    let mut shape = Annotation::new(
        Tool::RegionOutline,
        ImagePoint::new(145., 295.),
        Style {
            radius: 14,
            dashed: true,
            color: properties::COLORS[3],
            width: 3.,
            ..Default::default()
        },
    );
    shape.points.push(ImagePoint::new(463., 402.));
    v.doc.add(shape);
    v.styles[Tool::Mosaic as usize] = Style {
        mask: Mask::Stroke,
        filter: Filter::Blur,
        brush_size: 41,
        mosaic_size: 15,
        ..Default::default()
    };
    stroke(v, Group::Mosaic, [723., 327.], [824., 431.], w, cx);
    let id = v.selected.unwrap();
    assert_eq!(v.doc.objects.last().unwrap().style.mask, Mask::Stroke);
    v.doc.update(id, |a| a.style.brush_size = 47);
    assert!(v.doc.undo());
    assert!(v.doc.redo());
    v.selected = None;
    v.tool = None;
    v.changed(w, cx);
}
pub(crate) fn run(output: PathBuf) {
    let night = std::env::args().any(|a| a == "--capture-dark");
    let args = std::env::args().collect::<Vec<_>>();
    #[cfg(windows)]
    if args.iter().any(|arg| arg == "--capture-monitor-proof") {
        super::monitor_probe::run(output, night);
        return;
    }
    if args.iter().any(|arg| arg == "--capture-entry-proof") {
        super::entry_probe::run(output);
        return;
    }
    if args.iter().any(|arg| arg == "--capture-selection-polish") {
        super::selection_fixture::run(output, night);
        return;
    }
    if args.iter().any(|arg| arg == "--capture-recording-setup") {
        super::selection_fixture::run_recording(output, night);
        return;
    }
    if let Some(index) = args.iter().position(|a| a == "--capture-restore-from") {
        run_restore(
            output,
            PathBuf::from(args.get(index + 1).expect("restore source")),
            night,
        );
        return;
    }
    assert!(output.is_absolute());
    std::fs::create_dir_all(&output).unwrap();
    let extended = args.iter().any(|a| a == "--capture-annotation-proof");
    let floating = args.iter().any(|a| a == "--capture-floating");
    let square = args.iter().any(|a| a == "--capture-pin-square");
    let transition = args.iter().any(|a| a == "--capture-pin-transition");
    let synthetic = floating
        || transition
        || square
        || args.iter().any(|arg| arg == "--capture-synthetic-source");
    let mut desktop = screen_capture::displays()
        .unwrap()
        .into_iter()
        .next()
        .expect("source display")
        .physical;
    desktop.width = desktop.width.min(1000);
    desktop.height = desktop.height.min(700);
    let image = if synthetic {
        PixelImage {
            width: desktop.width,
            height: desktop.height,
            rgba: (0..desktop.width * desktop.height)
                .flat_map(|index| {
                    let x = index % desktop.width;
                    let y = index / desktop.width;
                    if extended
                        && (335..430).contains(&y)
                        && ((480..680).contains(&x) || (707..840).contains(&x))
                    {
                        if (x / 5 + y / 8) % 3 == 0 {
                            [57, 77, 106, 255]
                        } else {
                            [244, 248, 255, 255]
                        }
                    } else if x > 120 && x < 880 && y > 120 && y < 580 {
                        [232, 238, 246, 255]
                    } else {
                        [249, 249, 250, 255]
                    }
                })
                .collect(),
        }
    } else {
        screen_capture::capture_desktop()
            .expect("real native desktop capture before editor")
            .crop(desktop)
            .expect("frozen display pixels")
    };
    let doc = Document::new(ImageData {
        width: image.width,
        height: image.height,
        rgba: image.rgba,
    })
    .unwrap();
    let source_identity = serde_json::json!({"bounds":[desktop.x,desktop.y,desktop.width,desktop.height],"source":if synthetic {"generated isolated fixture pixels; no user desktop capture"}else{"native capture_desktop and frozen display crop before window creation"}});
    gpui_platform::application().with_assets(crate::Assets).run(move|cx:&mut App|{
        gpui_component::init(cx);tokens::sync_kit_theme(night,cx);
        cx.on_window_closed(|cx,_|{if cx.windows().is_empty(){cx.quit();}}).detach();
        let store=EditorOwner::new(output.clone()).unwrap().store;let final_store=store.clone();
        let mut view=None;
        let window=cx.open_window(WindowOptions{
            window_bounds:Some(WindowBounds::Windowed(Bounds::new(point(px(-20000.),px(-20000.)),size(px(1000.),px(700.))))),
            show:false,focus:false,titlebar:None,app_owns_titlebar_drag:true,is_movable:true,is_resizable:true,
            inactive_frame_interval: if transition || floating {None} else {WindowOptions::default().inactive_frame_interval},
            ..Default::default()
        },|w,cx|{
            let editor=cx.new(|cx|CaptureEditor::new(doc,desktop,output.clone(),store,Language::Chinese,night,true,true,None,None,
                Rect{x:0.,y:0.,width:desktop.width as f32,height:desktop.height as f32},Rc::default(),Arc::new(CandidateSnapshot::default()),w,cx));
            view=Some(editor.clone());cx.new(|cx|gpui_component::Root::new(editor,w,cx))
        }).unwrap();
        let view=view.unwrap();view.update(cx,|v,_|v.peers.borrow_mut().push(view.downgrade()));
        window.update(cx,|_,w,cx|{native::place(w,Bounds::new(point(px(-20000.),px(-20000.)),size(px(1000.),px(700.))),cx).unwrap();w.spawn(cx,async move|cx|{
            frame(cx).await;
            #[cfg(windows)]
            if transition {
                pin_transition::run(&view,&output,cx).await;
                cx.update(|_,cx|cx.quit()).unwrap();
                return;
            }
            if floating {
                floating_probe::run(&view,&output,cx).await;
                cx.update(|_,cx|cx.quit()).unwrap();
                return;
            }
            if square {
                check_square_pin(&view,&output,cx).await;
                #[cfg(windows)]
                pan_probe::close_while_dragging(&view,&output,cx).await;
                #[cfg(not(windows))]
                cx.update(|_,cx|cx.quit()).unwrap();
                return;
            }
            cx.update(|w,cx|view.update(cx,|v,cx|{
                v.pointer_down(&MouseDownEvent{button:MouseButton::Left,position:mouse([80.,70.]),click_count:1,..Default::default()},w,cx);
                v.pointer_move(&MouseMoveEvent{position:mouse([880.,560.]),pressed_button:Some(MouseButton::Left),..Default::default()},w,cx);
                v.pointer_up(&MouseUpEvent{button:MouseButton::Left,position:mouse([880.,560.]),click_count:1,..Default::default()},w,cx);
                assert!(v.selected_area);assert!(v.doc.selection.width>0.);
            })).unwrap();frame(cx).await;
            cx.update(|w,_|screenshot(w,&output.join("01-selection.png"))).unwrap();
            cx.update(|w,cx|check_drafts(&view,w,cx,&output)).unwrap();
            cx.update(|w,cx|view.update(cx,|v,cx|{
                stroke(v,Group::Arrow,[180.,160.],[380.,250.],w,cx);
                stroke(v,Group::Region,[470.,145.],[700.,290.],w,cx);
                stroke(v,Group::Mosaic,[480.,335.],[680.,430.],w,cx);
                v.region=Tool::RegionFill;stroke(v,Group::Region,[480.,475.],[620.,520.],w,cx);
                v.pen=Tool::Pen;stroke(v,Group::Pen,[160.,490.],[385.,505.],w,cx);
                v.pen=Tool::Highlight;v.styles[Tool::Highlight as usize].width=18.;v.styles[Tool::Highlight as usize].color=[255,220,0,255];
                stroke(v,Group::Pen,[160.,450.],[385.,455.],w,cx);
                let at=v.image_point(mouse([160.,330.]),w);v.begin_text(None,at,w,cx);
                v.input.update(cx,|i,cx|i.replace_and_mark_text_in_range(None,"zhong",Some(5..5),w,cx));
                assert!(v.input.update(cx,|i,cx|i.marked_text_range(w,cx).is_some()));
                v.key_down(&KeyDownEvent{keystroke:Keystroke{key:"p".into(),..Default::default()},is_held:false,prefer_character_input:false},w,cx);
                v.key_down(&KeyDownEvent{keystroke:Keystroke::parse("2").unwrap(),is_held:false,prefer_character_input:false},w,cx);
                assert_ne!(v.group(),Group::Region);
                assert!(v.parameters.is_none());
                v.input.update(cx,|i,cx|i.replace_text_in_range(None,"中文标注 · 可编辑",w,cx));v.commit_text(w,cx);
                stroke(v,Group::Number,[770.,180.],[770.,180.],w,cx);
                assert_eq!(v.doc.objects.len(),8);
                if extended{extended_example(v,w,cx);}
                let before=v.doc.render().unwrap();v.doc.undo();v.doc.redo();assert_eq!(v.doc.render().unwrap(),before);
                let source=v.doc.source.clone();let arrow=v.doc.objects[0].id;v.doc.move_object(arrow,20.,10.);assert_eq!(v.doc.source,source);
                v.changed(w,cx);v.tool=None;v.selected=None;v.menu=Some(Menu::new([430.,310.],v.viewport(w)));
                let menu=v.menu.as_mut().unwrap();menu.held=false;menu.active=Some(RadialItem::Region);menu.opened=Instant::now()-Duration::from_secs(1);
            })).unwrap();frame(cx).await;
            cx.update(|w,_|screenshot(w,&output.join("02-radial.png"))).unwrap();
            cx.update(|_,cx|view.update(cx,|v,cx|{v.parameters=Some(Group::Region);v.parameter_anchor=[660.,320.];cx.notify();})).unwrap();frame(cx).await;
            cx.update(|w,_|screenshot(w,&output.join("03-properties.png"))).unwrap();
            cx.update(|w,cx|view.update(cx,|v,cx|{v.parameters=None;v.menu=None;v.radial=false;
                let image=v.doc.render().unwrap();write_png(&image,&output.join("export.png")).unwrap();
                assert!(write_png(&image,&output.join("export.png")).is_err());
                v.changed(w,cx);
            })).unwrap();frame(cx).await;
            cx.update(|w,_|screenshot(w,&output.join("04-toolbar.png"))).unwrap();
            cx.update(|w,cx|view.update(cx,|v,cx|{
                let previous=v.doc.objects.clone();
                let store=defaults::DefaultsStore::open(&output).unwrap();
                v.defaults=Some(Rc::new(RefCell::new(store)));
                v.choose(Group::Arrow,w,cx);v.style.width=9.;v.update_selected_style(w,cx);
                assert_eq!(v.doc.objects,previous);
                assert_eq!(defaults::DefaultsStore::open(&output).unwrap().value.styles[Tool::Arrow as usize].width,9.);
                let mut layout=RadialLayout([None;8]);layout=layout.placed(RadialItem::SaveAs,7);v.radial_layout=layout;
                v.menu=Some(Menu::new([430.,310.],v.viewport(w)));v.menu.as_mut().unwrap().layout=layout;
                v.key_down(&KeyDownEvent{keystroke:Keystroke{key:"1".into(),..Default::default()},is_held:false,prefer_character_input:false},w,cx);
                assert!(v.menu.is_some());assert_eq!(v.doc.objects,previous);
                let source=v.doc.source.clone();
                v.recording_handler=Some(Rc::new(|region,_|{assert!(region.is_some());Err("fixture refused recording request".into())}));
                v.action(Action::Record,w,cx);assert_eq!(v.doc.objects,previous);assert_eq!(v.doc.source,source);
                assert_eq!(v.message.as_deref(),Some("fixture refused recording request"));
                v.menu=None;v.recording_handler=None;v.message=None;
            })).unwrap();
            let option_root=output.clone();
            cx.update(|w,cx|view.update(cx,|v,cx|{
                v.selection_handler=Some(Rc::new(move|options,_|{let mut p=ameow_next::screen_tools::Preferences::load(&option_root)?;p.set_selection_options(options);p.persist(&option_root)}));
                v.tool=None;v.selected=None;v.selection_controls.assist=false;v.pointer=[350.,300.];v.pointer_stamp=Some(Arc::new(pointer::PointerStamp::generated_fixture(100,100)));
                assert!(!v.selection_controls.pointer);
                let clean=v.render_pixels(false).unwrap();
                assert_eq!(clean,v.doc.render().unwrap());
                write_png(&clean,&output.join("pointer-default-off.png")).unwrap();
                v.action(Action::Assist,w,cx);assert!(!v.selection_controls.assist);assert!(v.selection_saving);
            })).unwrap();frame(cx).await;
            cx.update(|w,cx|view.update(cx,|v,cx|{assert!(v.selection_controls.assist);assert!(ameow_next::screen_tools::Preferences::load(&output).unwrap().selection_assist);assert!(!v.magnifier_visible());assert_eq!(v.sample_pixel(w).0,[350,300]);v.action(Action::Help,w,cx);})).unwrap();frame(cx).await;
            cx.update(|w,cx|view.update(cx,|v,cx|v.action(Action::Pointer,w,cx))).unwrap();frame(cx).await;
            cx.update(|_,cx|view.update(cx,|v,_|{
                assert!(v.selection_controls.pointer);
                assert!(ameow_next::screen_tools::Preferences::load(&output).unwrap().selection_pointer);
                let rendered=v.render_pixels(false).unwrap();
                let path=output.join("pointer-explicit-on.png");
                write_png(&rendered,&path).unwrap();
                let x=100-v.doc.selection.x.floor() as u32;
                let y=100-v.doc.selection.y.floor() as u32;
                let png=image::open(path).unwrap().into_rgba8();
                let clean=image::open(output.join("pointer-default-off.png")).unwrap().into_rgba8();
                assert_eq!(png.get_pixel(x,y).0,[12,34,56,255]);
                assert_ne!(clean.get_pixel(x,y),png.get_pixel(x,y));
            })).unwrap();
            #[cfg(windows)] {
            let locked=cx.update(|w,cx|{use std::os::windows::fs::OpenOptionsExt;let lock=std::fs::OpenOptions::new().read(true).share_mode(0).open(output.join("screen-tools.json")).unwrap();view.update(cx,|v,cx|v.action(Action::Pointer,w,cx));lock}).unwrap();frame(cx).await;
            cx.update(|_,cx|view.update(cx,|v,_|{assert!(v.selection_controls.pointer);assert!(v.message.as_ref().is_some_and(|m|m.contains("E_SCREEN_SETTINGS_READ")));})).unwrap();drop(locked);
            }
            cx.update(|w,cx|view.update(cx,|v,cx|v.action(Action::Pointer,w,cx))).unwrap();frame(cx).await;
            cx.update(|_w,cx|view.update(cx,|v,_|{assert!(!v.selection_controls.pointer);assert!(!ameow_next::screen_tools::Preferences::load(&output).unwrap().selection_pointer);let clean=v.render_pixels(true).unwrap();let original=v.doc.render_full().unwrap();assert_eq!(clean,original);})).unwrap();
            cx.update(|w,_|screenshot(w,&output.join("07-selection-controls.png"))).unwrap();
            if extended{cx.update(|_,cx|write_png(&view.read(cx).render_pixels(false).unwrap(),&output.join("before-pin.png")).unwrap()).unwrap();}
            if night {cx.update(|_,cx|view.update(cx,|v,_|v.language=Language::English)).unwrap();}
            let started = Instant::now();
            cx.update(|w,cx|view.update(cx,|v,cx|{v.action(Action::Pin,w,cx);assert!(v.pin.is_some());})).unwrap();
            let action_ms = started.elapsed().as_secs_f64()*1000.;
            cx.update(|w,cx|{
                w.refresh();
                let _ = w.draw(cx);
                assert!(!w.is_visible());
                let v = view.read(cx);
                assert_eq!(v.image.as_ref().unwrap().size(0).width.0 as u32, v.doc.source.width);
            }).unwrap();
            let drawn_ms = started.elapsed().as_secs_f64()*1000.;
            for _ in 0..60{
                frame(cx).await;
                if cx.update(|_,cx|view.read(cx).pin_task.is_none()).unwrap(){break;}
            }
            let settled_ms = started.elapsed().as_secs_f64()*1000.;
            pin_proof(&view,&output,cx).await;
            cx.update(|w,cx|{
                view.update(cx,|v,cx|{assert!(v.pin_task.is_none());assert!(v.save_pin(w,cx).unwrap());
                    let restored=final_store.restore::<Document>();assert!(restored.errors.is_empty());assert_eq!(restored.pins.len(),1);
                    assert_eq!(restored.pins[0].document.objects,v.doc.objects);
                    assert_eq!(restored.pins[0].document.source,v.doc.source);
                    let closed=final_store.create(&v.doc,v.placement(w,cx)).unwrap();final_store.close(&closed).unwrap();
                    assert_eq!(final_store.restore::<Document>().pins.len(),1);
                    std::fs::write(output.join("receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({
                        "pinActionMs":action_ms,"pinHiddenDrawMs":drawn_ms,"pinSaveObservedMs":settled_ms,
                        "source":source_identity,"nativeRender":true,"scriptedProductionCallbacks":true,
                        "actualSystemPointer":false,"actualPhysicalKeyboardIME":false,"platform":std::env::consts::OS,"night":night,"perDisplayOverlay":"NOT VERIFIED",
                        "objects":v.doc.objects.len(),"nativeChineseText":true,"compositionShortcutPriority":true,
                        "sourcePixelsPreserved":true,"pngNoClobber":true,"openPinObjectsRestored":true,
                        "closedPinExcluded":true,"pinId":v.pin,"userUX":"NOT VERIFIED", "selectionPreferencesPersisted":true,"selectionSaveFailurePreservesConfirmed":cfg!(windows),"magnifierReadsFrozenSource":true,"pointerIncludeExcludeComposites":true,"pointerSource":"generated stamp, not native cursor input"
                    })).unwrap()).unwrap();
                });cx.quit();
            }).unwrap();
        }).detach();}).unwrap();
    });
}

fn run_restore(output: PathBuf, source: PathBuf, night: bool) {
    assert!(output.is_absolute() && source.is_absolute());
    std::fs::create_dir_all(&output).unwrap();
    gpui_platform::application().with_assets(crate::Assets).run(move|cx:&mut App|{
        gpui_component::init(cx);tokens::sync_kit_theme(night,cx);
        cx.on_window_closed(|cx,_|{if cx.windows().is_empty(){cx.quit();}}).detach();
        let mut owner=EditorOwner::new(source).unwrap();owner.fixture_hidden=true;
        owner.restore(output.clone(),Language::Chinese,night,true,true,cx).unwrap();
        let restored=owner.windows.iter().filter_map(|v|v.upgrade()).collect::<Vec<_>>();
        if restored.is_empty(){
            std::fs::write(output.join("receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({"restoreAPI":"EditorOwner::restore","restoredWindows":0,"closedPinExcluded":true,"physicalInput":false})).unwrap()).unwrap();
            cx.quit();return;
        }
        assert_eq!(restored.len(),1);let view=restored[0].clone();let handle=view.read(cx).handle;let store=owner.store.clone();
        handle.update(cx,|_,w,cx|{w.spawn(cx,async move|cx|{
            frame(cx).await;
            cx.update(|w,cx|{
                assert!(view.read(cx).plain_pin() && !w.is_visible());
                screenshot(w,&output.join("restored-plain.png"));
                pin_frame_proof(w,&output);
                selection_fixture::press_key(w,cx,"space");
            }).unwrap();
            frame(cx).await;
            cx.update(|w,cx|view.update(cx,|v,cx|{
                assert!(v.pin_return.is_some());
                if v.doc.objects.len()==10 {
                    assert!(v.doc.objects.iter().any(|a|a.style.letters && a.style.hollow && a.number==27));
                    assert!(v.doc.objects.iter().any(|a|a.style.mask==Mask::Stroke && a.style.filter==Filter::Blur && a.style.brush_size==47));
                    assert!(v.doc.objects.iter().any(|a|a.style.outline.is_some()&&a.style.background.is_some()&&a.style.italic&&a.style.underline));
                    let saved=v.doc.objects.clone();
                    assert!(v.doc.undo()); // Last action moved the arrow.
                    assert_ne!(v.doc.objects[0].points,saved[0].points);
                    assert!(v.doc.undo());assert_eq!(v.doc.objects.last().unwrap().style.brush_size,41);
                    assert!(v.doc.redo() && v.doc.redo());assert_eq!(v.doc.objects,saved);
                    write_png(&v.doc.render().unwrap(),&output.join("before-edit.png")).unwrap();
                }else{assert_eq!(v.doc.objects.len(),8);}
                let original=v.doc.source.clone();
                let text=v.doc.objects.iter().find(|a|a.tool==Tool::Text).unwrap();let id=text.id;let at=text.points[0];
                v.begin_text(Some(id),at,w,cx);v.input.update(cx,|i,cx|i.set_value("重启后仍可修改",w,cx));v.commit_text(w,cx);
                let arrow=v.doc.objects.iter().find(|a|a.tool==Tool::Arrow).unwrap().id;v.doc.move_object(arrow,8.,4.);v.doc.undo();v.doc.redo();
                assert_eq!(v.doc.source,original);v.changed(w,cx);
            })).unwrap();
            let guarded=cx.update(|_,cx|owner.has_open_work(cx)).unwrap();assert!(guarded);
            for _ in 0..60{frame(cx).await;if cx.update(|_,cx|view.read(cx).pin_task.is_none()).unwrap(){break;}}
            cx.update(|w,cx|{
                assert!(view.read(cx).pin_task.is_none());assert!(!owner.has_open_work(cx));
                screenshot(w,&output.join("06-restored-edit.png"));
                let receipt=view.update(cx,|v,cx|{let text=v.doc.objects.iter().find(|a|a.tool==Tool::Text).unwrap().text.clone();assert_eq!(text,"重启后仍可修改");
                    let objects=v.doc.objects.len();assert!(v.close(w,cx));serde_json::json!({"restoreAPI":"EditorOwner::restore","restoredWindows":1,"editedOriginalObjects":true,"objects":objects,"text":text,"sourcePixelsPreserved":true,"pendingSaveGuard":guarded,"savedGuardCleared":true,"explicitWindowClose":true,"physicalInput":false})});
                assert!(store.restore::<Document>().pins.is_empty());
                std::fs::write(output.join("receipt.json"),serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();cx.quit();
            }).unwrap();
        }).detach();}).unwrap();
    });
}

fn pin_frame_proof(w: &Window, _output: &Path) {
    assert!(!w.is_visible());
    #[cfg(windows)]
    unsafe {
        use windows::Win32::{
            Foundation::{POINT, RECT},
            Graphics::{Dwm::*, Gdi::ClientToScreen},
            UI::WindowsAndMessaging::*,
        };
        let hwnd = native::hwnd(w).unwrap();
        assert!(!IsWindowVisible(hwnd).as_bool());
        assert_ne!(GetForegroundWindow(), hwnd);
        let (mut outer, mut inner, mut origin) =
            (RECT::default(), RECT::default(), POINT::default());
        GetWindowRect(hwnd, &mut outer).unwrap();
        GetClientRect(hwnd, &mut inner).unwrap();
        assert!(ClientToScreen(hwnd, &mut origin).as_bool());
        assert_eq!(
            (
                outer.left,
                outer.top,
                outer.right - outer.left,
                outer.bottom - outer.top
            ),
            (origin.x, origin.y, inner.right, inner.bottom)
        );
        assert_eq!(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0, 0);
        assert_ne!(
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0,
            0
        );
        let mut nc = 0u32;
        let ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_ENABLED,
            (&mut nc as *mut u32).cast(),
            4,
        )
        .is_ok();
        std::fs::write(_output.join("pin-frame.json"),serde_json::json!({"outerMatchesClient":true,"visible":false,"client":[origin.x,origin.y,inner.right,inner.bottom],"topmost":true,"ncEnabled":ok.then_some(nc),"visibleShadow":"not observed"}).to_string()).unwrap();
    }
}
async fn pin_proof(view: &Entity<CaptureEditor>, output: &Path, cx: &mut AsyncWindowContext) {
    use selection_fixture::{click, press_key};
    let original = cx
        .update(|w, cx| {
            let v = view.read(cx);
            assert!(v.plain_pin());
            assert!(v.pin_task.is_none());
            assert!(v.message.is_none(), "{:?}", v.message);
            pin_frame_proof(w, output);
            screenshot(w, &output.join("05-pin.png"));
            write_png(
                &v.render_pixels(false).unwrap(),
                &output.join("pin-flat.png"),
            )
            .unwrap();
            let b = native::pin_bounds(w);
            assert_eq!(b.size, w.viewport_size());
            b
        })
        .unwrap();
    inspect_pin(view, output, cx, original).await;
    for attempt in 0..3 {
        cx.update(|w, cx| {
            assert!(!w.is_visible());
            click(w, cx, MouseButton::Right, [12., 12.]);
        })
        .unwrap();
        frame(cx).await;
        cx.update(|w, cx| {
            assert_eq!(native::pin_bounds(w), original);
            let popup = view.read(cx).pin_menu.expect("right click opens menu");
            popup
                .update(cx, |_, menu, cx| {
                    assert!(!menu.is_visible());
                    menu.refresh();
                    let _ = menu.draw(cx);
                    if attempt == 0 {
                        press_key(menu, cx, "down");
                        screenshot(menu, &output.join("pin-menu.png"));
                        menu.resize(size(px(280.), px(150.)));
                        menu.bounds_changed(cx);
                        menu.refresh();
                        let _ = menu.draw(cx);
                        press_key(menu, cx, "end");
                        screenshot(menu, &output.join("pin-menu-keyboard-short.png"));
                        press_key(menu, cx, "escape");
                    }
                    if attempt == 2 {
                        click(menu, cx, MouseButton::Left, [100., 130.]);
                    }
                })
                .unwrap();
            if attempt == 1 {
                click(w, cx, MouseButton::Left, [20., 20.]);
            }
        })
        .unwrap();
        frame(cx).await;
        cx.update(|w, cx| {
            let v = view.read(cx);
            assert!(v.pin_menu.is_none() && !v.closed);
            assert_eq!(v.pin_return.is_some(), attempt == 2);
            assert_eq!(v.pin_image_bounds(w), original);
        })
        .unwrap();
    }
    cx.update(|w, cx| {
        screenshot(w, &output.join("pin-edit.png"));
        check_drafts(view, w, cx, output);
        press_key(w, cx, "r");
        assert_eq!(view.read(cx).tool, Some(Tool::Mosaic));
        press_key(w, cx, "escape");
        press_key(w, cx, "1");
        press_key(w, cx, "p");
        assert!(view.read(cx).parameters.is_some());
        press_key(w, cx, "escape");
        assert!(view.read(cx).tool.is_some() && view.read(cx).parameters.is_none());
        press_key(w, cx, "escape");
        assert!(view.read(cx).pin_return.is_some() && view.read(cx).tool.is_none());
        press_key(w, cx, "escape");
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        press_key(w, cx, "escape");
        let v = view.read(cx);
        assert!(v.plain_pin() && !v.closed);
        assert_eq!(native::pin_bounds(w), original);
        screenshot(w, &output.join("pin-done.png"));
        w.dispatch_event(
            ScrollEvent {
                position: mouse([400., 245.]),
                delta: ScrollDelta::Lines(point(0., -3.)),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    frame(cx).await;
    let (zoomed, placement) = cx
        .update(|w, cx| {
            assert!(native::pin_bounds(w).size.width < original.size.width);
            screenshot(w, &output.join("pin-zoom.png"));
            let zoomed = native::pin_bounds(w);
            let placement = view.read(cx).placement(w, cx);
            press_key(w, cx, "r");
            (zoomed, placement)
        })
        .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        assert!(view.read(cx).pin_reduced());
        w.dispatch_event(
            ScrollEvent {
                position: mouse([10., 7.]),
                delta: ScrollDelta::Lines(point(0., 3.)),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        assert!(w.viewport_size().width > px(60.));
        assert!(view.read(cx).pin_thumbnail());
        assert_eq!(view.read(cx).placement(w, cx), placement);
        press_key(w, cx, "r");
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        assert_eq!(native::pin_bounds(w), zoomed);
        assert_eq!(view.read(cx).placement(w, cx), placement);
        screenshot(w, &output.join("pin-zoom-return.png"));
        assert_eq!(
            view.read(cx).doc.render().unwrap(),
            view.read(cx).render_pixels(false).unwrap()
        );
        native::place(w, Bounds::new(original.origin, size(px(32.), px(20.))), cx).unwrap();
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        assert_eq!(
            w.viewport_size(),
            size(px(32.), px(20.)),
            "{:?}",
            native::pin_bounds(w)
        );
        screenshot(w, &output.join("tiny.png"));
        press_key(w, cx, "space");
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        assert!(view.read(cx).pin_return.is_some());
        screenshot(w, &output.join("tiny-edit.png"));
        press_key(w, cx, "space");
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        assert_eq!(w.viewport_size(), size(px(32.), px(20.)));
        click(w, cx, MouseButton::Right, [4., 4.]);
    })
    .unwrap();
    frame(cx).await;
    cx.update(|_, cx| {
        view.read(cx)
            .pin_menu
            .unwrap()
            .update(cx, |_, menu, cx| {
                assert!(!menu.is_visible());
                menu.refresh();
                let _ = menu.draw(cx);
                screenshot(menu, &output.join("tiny-menu.png"));
                click(menu, cx, MouseButton::Left, [100., 194.]);
            })
            .unwrap();
    })
    .unwrap();
    for _ in 0..60 {
        frame(cx).await;
        if cx.update(|_, cx| view.read(cx).pin_task.is_none()).unwrap() {
            break;
        }
    }
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert!(v.plain_pin() && v.pin_menu.is_none());
        assert_eq!(
            (w.viewport_size().width.as_f32() * w.scale_factor()).round() as u32,
            v.doc.source.width
        );
        screenshot(w, &output.join("pin-reset.png"));
        press_key(w, cx, "r");
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert!(v.pin_reduced());
        assert!(v.pin_task.is_none());
        assert_eq!(
            v.placement(w, cx).bounds[2],
            v.doc.source.width as f32 / w.scale_factor()
        );
        screenshot(w, &output.join("before-restart.png"));
    })
    .unwrap();
}

async fn inspect_pin(
    view: &Entity<CaptureEditor>,
    output: &Path,
    cx: &mut AsyncWindowContext,
    full: Bounds<Pixels>,
) {
    use MouseButton::{Left, Right};
    use selection_fixture::{click, press_key};
    fn event(w: &mut Window, cx: &mut App, button: MouseButton, at: [f32; 2], phase: &str) {
        let modifiers = Modifiers {
            shift: button == MouseButton::Left,
            ..Default::default()
        };
        let position = mouse(at);
        let input = match phase {
            "down" => MouseDownEvent {
                button,
                click_count: 1,
                position,
                modifiers,
                ..Default::default()
            }
            .to_platform_input(),
            "move" => MouseMoveEvent {
                pressed_button: Some(button),
                position,
                modifiers,
            }
            .to_platform_input(),
            _ => MouseUpEvent {
                button,
                click_count: 1,
                position,
                modifiers,
                ..Default::default()
            }
            .to_platform_input(),
        };
        w.dispatch_event(input, cx);
    }
    fn draw(w: &mut Window, cx: &mut App) {
        w.refresh();
        let _ = w.draw(cx);
        assert!(!w.is_visible());
    }
    #[cfg(windows)]
    let shadow = |w: &mut Window, name: &str| {
        let image = w.render_to_image().unwrap();
        native::pin_shadow_evidence(w, &image)
            .unwrap()
            .save(output.join(format!("{name}.png")))
            .unwrap();
        let receipt = native::pin_shadow_receipt(w).unwrap();
        assert_eq!(receipt["shadowVisible"], false);
        assert_eq!(receipt["uploadedCurrentPixels"], true);
        assert_eq!(receipt["clientPixels"], receipt["windowPixels"]);
        assert_eq!(
            receipt["selected"],
            !matches!(name, "shadow-rest" | "shadow-blur")
        );
        std::fs::write(
            output.join(format!("{name}.json")),
            serde_json::to_vec_pretty(&receipt).unwrap(),
        )
        .unwrap();
    };
    let (base, revision, placement) = cx
        .update(|w, cx| {
            assert!(!w.is_visible());
            #[cfg(windows)]
            shadow(w, "shadow-rest");
            click(w, cx, Left, [200., 100.]);
            #[cfg(windows)]
            shadow(w, "shadow-selected");
            event(w, cx, Right, [80., 90.], "down");
            event(w, cx, Right, [160., 220.], "move");
            view.update(cx, |v, _| v.pin_focus_lost(w));
            event(w, cx, Right, [160., 220.], "up");
            draw(w, cx);
            #[cfg(windows)]
            shadow(w, "shadow-blur");
            assert!(!view.read(cx).pin_reduced() && view.read(cx).pin_menu.is_none());
            event(w, cx, Right, [80., 90.], "down");
            event(w, cx, Right, [160., 220.], "move");
            press_key(w, cx, "escape");
            event(w, cx, Right, [160., 220.], "up");
            assert!(!view.read(cx).pin_reduced() && view.read(cx).pin_menu.is_none());
            let v = view.read(cx);
            let before = (
                v.image.clone().unwrap(),
                v.edit_revision,
                v.placement(w, cx),
            );
            w.dispatch_event(
                MouseMoveEvent {
                    position: mouse([148., 283.]),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            press_key(w, cx, "r");
            w.dispatch_event(
                KeyDownEvent {
                    keystroke: Keystroke::parse("r").unwrap(),
                    is_held: true,
                    prefer_character_input: false,
                }
                .to_platform_input(),
                cx,
            );
            before
        })
        .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        assert!(view.read(cx).pin_reduced());
        assert_eq!(w.viewport_size(), size(px(60.), px(60.)));
        assert_eq!(view.read(cx).placement(w, cx), placement);
        screenshot(w, &output.join("square.png"));
        #[cfg(windows)]
        shadow(w, "square-shadow");
        let original = image::open(output.join("05-pin.png")).unwrap().into_rgba8();
        let check_pixels = |file: &str, x| {
            let actual = image::open(output.join(file)).unwrap().into_rgba8();
            let expected = image::imageops::crop_imm(&original, x, 253, 60, 60).to_image();
            assert!(
                actual == expected,
                "{file} should contain the unscaled source area"
            );
        };
        if w.scale_factor() == 1. {
            check_pixels("square.png", 118);
        }
        event(w, cx, Left, [46., 26.], "down");
        assert!(!view.read(cx).viewer.busy());
        event(w, cx, Left, [11., 26.], "move");
        event(w, cx, Left, [11., 26.], "up");
        draw(w, cx);
        screenshot(w, &output.join("square-pan.png"));
        if w.scale_factor() == 1. {
            check_pixels("square-pan.png", 118);
        }
        event(w, cx, Right, [8., 9.], "down");
        event(w, cx, Right, [10., 10.], "move");
        event(w, cx, Right, [10., 10.], "up");
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        #[cfg(windows)]
        shadow(w, "square-menu-active");
        view.read(cx)
            .pin_menu
            .unwrap()
            .update(cx, |_, menu, cx| {
                draw(menu, cx);
                screenshot(menu, &output.join("restore-menu.png"));
                click(menu, cx, Left, [100., 164.]);
            })
            .unwrap();
    })
    .unwrap();
    frame(cx).await;
    // The hidden owner stays inactive. Settle its delayed menu focus check
    // before dispatching the next independent right drag.
    #[cfg(windows)]
    for _ in 0..10 {
        if cx
            .update(|w, _| native::pin_shadow_receipt(w).unwrap()["selected"] == false)
            .unwrap()
        {
            break;
        }
        frame(cx).await;
    }
    cx.update(|w, cx| {
        assert_eq!(native::pin_bounds(w), full);
        assert!(!view.read(cx).pin_reduced());
        #[cfg(windows)]
        assert_eq!(native::pin_shadow_receipt(w).unwrap()["selected"], false);
        screenshot(w, &output.join("square-reset.png"));
        event(w, cx, Right, [48., 212.], "down");
        event(w, cx, Right, [408., 352.], "move");
        draw(w, cx);
        screenshot(w, &output.join("right-drag.png"));
        event(w, cx, Right, [408., 352.], "up");
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w,cx|{
        let region=native::pin_bounds(w);
        assert_eq!(region,Bounds::new(full.origin+mouse([48.,212.]),size(px(360.),px(140.))));
        assert_eq!(view.read(cx).placement(w,cx),placement);
        screenshot(w,&output.join("detail.png"));
        #[cfg(windows)] shadow(w,"detail-shadow");
        event(w,cx,Left,[200.,90.],"down");
        let start=Instant::now();
        for i in 1..=120 {event(w,cx,Left,[200.-i as f32,90.-i as f32/2.],"move");}
        let elapsed=start.elapsed().as_secs_f64()*1000.;
        event(w,cx,Left,[80.,30.],"up");draw(w,cx);
        assert_eq!(native::pin_bounds(w),region);
        screenshot(w,&output.join("pan.png"));
        let v=view.read(cx);
        assert!(Arc::ptr_eq(&base,v.image.as_ref().unwrap()));
        assert_eq!(v.edit_revision,revision);assert!(v.pin_task.is_none());
        write_png(&v.render_pixels(false).unwrap(),&output.join("detail-output.png")).unwrap();
        std::fs::write(output.join("view.json"),serde_json::json!({"events":120,"dispatchMs":elapsed,"scope":"Hidden GPUI Shift drag dispatch without frame presentation", "sameImage":true,"noViewWrite":true,"noRevisionChange":true,"noPhysicalInput":true}).to_string()).unwrap();
        press_key(w,cx,"r");
    }).unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        assert_eq!(native::pin_bounds(w), full);
        assert_eq!(view.read(cx).placement(w, cx), placement);
        screenshot(w, &output.join("detail-reset.png"));
        press_key(w, cx, "r");
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        let mut b = native::pin_bounds(w);
        b.origin += mouse([80., 40.]);
        native::place(w, b, cx).unwrap();
        press_key(w, cx, "r");
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        let moved = native::pin_bounds(w);
        assert_eq!(moved.size, full.size);
        let error = moved.origin - full.origin - mouse([80., 40.]);
        assert!(error.x.as_f32().abs() <= 1. && error.y.as_f32().abs() <= 1.);
        native::place(w, full, cx).unwrap();
        press_key(w, cx, "r");
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| press_key(w, cx, "space")).unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        assert_eq!(view.read(cx).pin_return, Some(full));
        assert!(!view.read(cx).pin_reduced());
        press_key(w, cx, "space");
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, _| assert_eq!(native::pin_bounds(w), full))
        .unwrap();
}

// All inputs are dispatched to the fixture's own hidden GPUI windows.
async fn check_square_pin(
    view: &Entity<CaptureEditor>,
    output: &Path,
    cx: &mut AsyncWindowContext,
) {
    use selection_fixture::{click, press_key};
    let mut cases = vec![];
    for (name, width, height, at, expected) in [
        ("wide", 720, 180, [219., 89.], [189, 59, 60]),
        ("portrait", 180, 600, [96., 378.], [66, 348, 60]),
        ("strip", 920, 72, [919., 71.], [860, 12, 60]),
        ("outside", 400, 240, [-9., 15.], [170, 90, 60]),
        ("thin", 320, 38, [1., 2.], [0, 0, 38]),
        ("menu", 480, 300, [120., 135.], [90, 105, 60]),
        ("scaled", 800, 490, [244., 210.], [214, 180, 60]),
    ] {
        let origin = mouse([-20000., -20000.]);
        let dpi = cx.update(|w, _| w.scale_factor()).unwrap();
        let physical = |logical: u32| (logical as f32 * dpi).round() as u32;
        let (width, height) = (physical(width), physical(height));
        let expected = expected.map(physical);
        let pixels = (0..width * height)
            .flat_map(|i| {
                let (x, y) = (i % width, i / width);
                if x % 36 < 2 || y % 36 < 2 {
                    [47, 67, 102, 255]
                } else if (x / 36 + y / 36) % 2 == 0 {
                    [68 + (x % 36) as u8, 120 + (y % 36) as u8, 205, 255]
                } else {
                    [255, 190 + (x % 36) as u8, 90 + (y % 36) as u8, 255]
                }
            })
            .collect();
        cx.update(|w, cx| {
            assert!(!w.is_visible());
            let scale = w.scale_factor();
            let bounds = Bounds::new(
                origin,
                size(px(width as f32 / scale), px(height as f32 / scale)),
            );
            native::place(w, bounds, cx).unwrap();
            view.update(cx, |v, cx| {
                v.doc = Document::new(ImageData {
                    width,
                    height,
                    rgba: pixels,
                })
                .unwrap();
                v.doc.selection = Rect {
                    x: 0.,
                    y: 0.,
                    width: width as f32,
                    height: height as f32,
                };
                v.view_rect = v.doc.selection;
                v.selected_area = true;
                if v.pin.is_none() {
                    v.action(Action::Pin, w, cx);
                } else {
                    v.changed(w, cx);
                }
            });
        })
        .unwrap();
        frame(cx).await;
        if name == "scaled" {
            cx.update(|w, cx| {
                w.dispatch_event(
                    ScrollEvent {
                        position: mouse(at),
                        delta: ScrollDelta::Lines(point(0., -3.)),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            frame(cx).await;
        }
        let (full, raster, placement) = cx
            .update(|w, cx| {
                let full = native::pin_bounds(w);
                let raster = w.render_to_image().unwrap();
                raster
                    .save(output.join(format!("{name}-full.png")))
                    .unwrap();
                let placement = view.read(cx).placement(w, cx);
                w.dispatch_event(
                    MouseMoveEvent {
                        position: mouse(at),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                if name == "menu" {
                    click(w, cx, MouseButton::Right, at);
                } else {
                    press_key(w, cx, "r");
                }
                (full, raster, placement)
            })
            .unwrap();
        if name == "menu" {
            frame(cx).await;
            cx.update(|_, cx| {
                view.read(cx)
                    .pin_menu
                    .unwrap()
                    .update(cx, |_, popup, cx| {
                        assert!(!popup.is_visible());
                        popup.refresh();
                        let _ = popup.draw(cx);
                        screenshot(popup, &output.join("menu.png"));
                        click(popup, cx, MouseButton::Left, [100., 164.]);
                    })
                    .unwrap()
            })
            .unwrap();
        }
        frame(cx).await;
        let result = cx
            .update(|w, cx| {
                let b = native::pin_bounds(w);
                let delta = b.origin - full.origin;
                let image = w.render_to_image().unwrap();
                image
                    .save(output.join(format!("{name}-local.png")))
                    .unwrap();
                assert!(view.read(cx).pin_thumbnail());
                #[cfg(windows)]
                if name=="wide" || name=="menu" {
                    pan_probe::proof(w,output,name,true);
                }
                let [x, y, side] = expected;
                let exact =
                    image == image::imageops::crop_imm(&raster, x, y, side, side).to_image();
                let correct = exact && (delta.x.as_f32()*dpi).round()==x as f32
                    && (delta.y.as_f32()*dpi).round()==y as f32 && image.dimensions()==(side,side);
                assert_eq!(view.read(cx).placement(w, cx), placement);
                press_key(w, cx, "r");
                serde_json::json!({
                    "case":name,"dpi":dpi,"at":at,"expected":expected,
                    "actual":[(delta.x.as_f32()*dpi).round(),(delta.y.as_f32()*dpi).round(),image.width(),image.height()],
                    "samePixels":exact,"passed":correct
                })
            })
            .unwrap();
        frame(cx).await;
        cx.update(|w, _| {
            assert_eq!(native::pin_bounds(w), full);
            assert_eq!(w.render_to_image().unwrap(), raster);
        })
        .unwrap();
        #[cfg(windows)]
        if name == "wide" {
            pan_probe::check(view, output, cx, &raster).await;
        }
        cases.push(result);
    }
    std::fs::write(
        output.join("cases.json"),
        serde_json::to_vec_pretty(&cases).unwrap(),
    )
    .unwrap();
    assert!(
        cases.iter().all(|r| r["passed"] == true),
        "R did not preserve the pointed pixels: {cases:?}"
    );
}

#[cfg(windows)]
mod pan_probe;

#[cfg(windows)]
pub(super) mod pin_transition;

mod floating_probe;
