use super::*;
use ameow_next::screen_capture::CaptureCandidate;

pub(super) fn run_recording(output: PathBuf, night: bool) {
    assert!(output.is_absolute());
    std::fs::create_dir_all(&output).unwrap();
    gpui_platform::application()
        .with_assets(crate::Assets)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            tokens::sync_kit_theme(night, cx);
            let mut owner = EditorOwner::new(output.clone()).unwrap();
            let source = Arc::new(ImageData {
                width: 900,
                height: 640,
                rgba: [224, 232, 238, 255].repeat(900 * 640),
            });
            let opened = open_group_fixture(&mut owner, source, &output, night, None, cx);
            cx.spawn(async move |cx| {
            let view = opened.await;
            cx.update(|cx| {
            if let Some(cache)=std::env::var_os("AMEOW_TEST_FINDER_RUNTIME") {
                verify_recording_finder(view,output,PathBuf::from(cache),cx);
                return;
            }
            let target = ameow_next::screen_recording::CaptureTarget {
                id: 17,
                label: "Fixture display".into(),
                bounds: ameow_next::screen_recording::CaptureRect {
                    x: -900,
                    y: 0,
                    width: 900,
                    height: 640,
                },
            };
            let mut setup = recording::Setup::new(
                Default::default(),
                ameow_next::screen_recording::RecordingTargets {
                    displays: vec![target],
                    windows: vec![
                        ameow_next::screen_recording::CaptureTarget {
                            id: 34,
                            label: "画板 · 草图".into(),
                            bounds: ameow_next::screen_recording::CaptureRect {
                                x: -560,
                                y: 70,
                                width: 435,
                                height: 220,
                            },
                        },
                        ameow_next::screen_recording::CaptureTarget {
                            id: 68,
                            label: "画板 · 草图".into(),
                            bounds: ameow_next::screen_recording::CaptureRect {
                                x: -540,
                                y: 130,
                                width: 460,
                                height: 330,
                            },
                        },
                        ameow_next::screen_recording::CaptureTarget {
                            id: 97,
                            label: "画板 · 跨屏演示 · 一段很长的窗口标题用来验证文字省略和尺寸对齐"
                                .into(),
                            bounds: ameow_next::screen_recording::CaptureRect {
                                x: -540,
                                y: 130,
                                width: 460,
                                height: 330,
                            },
                        },
                    ],
                },
            );
            setup.quick = true;
            let started = Rc::new(RefCell::new(None));
            let started_record = started.clone();
            let session = recording::Session::new(
                setup,
                output.clone(),
                output.join("Videos"),
                |_, _| Ok(()),
                move |target, bounds, preferences, quick, _| {
                    assert!(quick);
                    *started_record.borrow_mut() = Some((target, bounds, preferences));
                    Ok(())
                },
                |_, _, _| panic!("unexpected recovery"),
            );
            view.update(cx, |v, cx| {
                v.doc.selection = Rect {
                    x: 100.,
                    y: 100.,
                    width: 400.,
                    height: 260.,
                };
                v.selected_area = true;
                v.enter_recording(session, cx);
            });
            #[cfg(windows)]
            if std::env::args().any(|arg| arg == "--capture-directory-native-proof") {
                verify_native_directory(view, output, cx);
                return;
            }
            let handle = view.read(cx).handle;
            handle
                .update(cx, |_, w, cx| {
                    assert!(!w.is_visible());
                    w.refresh();
                    let _ = w.draw(cx);
                    w.render_to_image()
                        .expect("recording setup raster")
                        .save(output.join("recording-setup.png"))
                        .unwrap();
                    let defaults = ameow_next::screen_recording::RecordingPreferences {
                        fps: 60,
                        system_audio: false,
                        countdown: 5,
                        ..Default::default()
                    };
                    owner.sync_recording_preferences(defaults, cx);
                    w.refresh();
                    let _ = w.draw(cx);
                    w.render_to_image()
                        .unwrap()
                        .save(output.join("recording-updated.png"))
                        .unwrap();
                    w.focus(&view.read(cx).focus.clone(), cx);
                    let [x, y, width, height] =
                        view.read(cx).screen_rect(view.read(cx).doc.selection, w);
                    let more = [(x + width - 51.).max(457.), y + height + 30.];
                    let snap = |w: &mut Window, name: &str| {
                        w.render_to_image()
                            .unwrap()
                            .save(output.join(name))
                            .unwrap()
                    };
                    let menu = |cx: &App| view.read(cx).recording.as_ref().unwrap().menu;
                    let row_center = |cx: &App, index: usize| {
                        let b = view.read(cx).recording.as_ref().unwrap().finder.row_bounds.borrow()[index];
                        [b.origin.x.as_f32() + b.size.width.as_f32()/2., b.origin.y.as_f32() + b.size.height.as_f32()/2.]
                    };
                    let geometry = |cx: &App| {
                        let finder = &view.read(cx).recording.as_ref().unwrap().finder;
                        let rect = |b: Bounds<Pixels>| [b.origin.x.as_f32(),b.origin.y.as_f32(),b.size.width.as_f32(),b.size.height.as_f32()];
                        serde_json::json!({"menu":finder.menu_bounds.get().map(rect),"rows":finder.row_bounds.borrow().iter().copied().map(rect).collect::<Vec<_>>()})
                    };
                    let mut storage_geometry = Vec::new();
                    let region = view.read(cx).doc.selection;
                    hover_at(w, cx, more);
                    snap(w, "hint.png");
                    click(w, cx, MouseButton::Left, more);
                    eprintln!(
                        "preflight more {more:?} closed={} started={}",
                        view.read(cx).closed,
                        started.borrow().is_some()
                    );
                    assert!(!view.read(cx).closed, "More closed the selection");
                    assert_eq!(menu(cx), Some(recording::Menu::More));
                    snap(w, "more.png");
                    {
                        let finder = &view.read(cx).recording.as_ref().unwrap().finder;
                        assert_eq!(finder.row_bounds.borrow().len(), 1);
                        assert_eq!(finder.row_bounds.borrow()[0].size.height, px(32.));
                        assert_eq!(finder.menu_bounds.get().unwrap().size.width, px(174.));
                    }
                    storage_geometry.push(serde_json::json!({"scene":"more", "geometry":geometry(cx)}));
                    assert!(view.read(cx).recording.as_ref().unwrap().finder.entries.is_empty());
                    view.update(cx,|v,cx|{v.language=Language::English;cx.notify();});
                    w.refresh();let _=w.draw(cx);snap(w,"more-empty-english.png");
                    storage_geometry.push(serde_json::json!({"scene":"more-empty-english", "geometry":geometry(cx)}));
                    view.update(cx,|v,cx|{v.language=Language::Chinese;cx.notify();});
                    w.refresh();let _=w.draw(cx);
                    click(w, cx, MouseButton::Left, more);
                    assert_eq!(menu(cx), None);
                    snap(w, "closed.png");
                    click(w, cx, MouseButton::Left, more);
                    press_key(w, cx, "escape");
                    assert_eq!(menu(cx), None);
                    click(w, cx, MouseButton::Left, more);
                    click(w, cx, MouseButton::Left, [30., 32.]);
                    assert_eq!(menu(cx), None);
                    click(w, cx, MouseButton::Left, more);
                    let output_before = view.read(cx).recording.as_ref().unwrap().fixture_output().to_path_buf();
                    let setup_before = view.read(cx).recording.as_ref().unwrap().setup.clone();
                    for picked in [Ok(None), Err(())] {
                        let failed = picked.is_err();
                        view.update(cx, |v, _| {
                            v.recording.as_mut().unwrap().fixture_directory = Some(picked)
                        });
                        click(w, cx, MouseButton::Left, row_center(cx, 0));
                        assert_eq!(menu(cx), None);
                        assert_eq!(view.read(cx).message.is_some(), failed);
                        assert_selection(view.read(cx), region);
                        assert!(!view.read(cx).closed);
                        let session = view.read(cx).recording.as_ref().unwrap();
                        assert_eq!(session.fixture_output(), output_before);
                        assert_eq!(session.fixture_directory_start.as_ref(), Some(&output_before));
                        assert_eq!(session.setup.source, setup_before.source);
                        assert_eq!(session.setup.preferences, setup_before.preferences);
                        assert_eq!(session.setup.quick, setup_before.quick);
                        if failed {
                            snap(w, "directory-error.png");
                        }
                        click(w, cx, MouseButton::Left, more);
                    }
                    press_key(w,cx,"escape");
                    let folder=output.join("Videos");
                    let mut entries=Vec::new();
                    for i in 0..2{
                        let directory=folder.join(format!(".ameow-recording-fixture-{i}"));
                        std::fs::create_dir_all(&directory).unwrap();
                        std::fs::write(directory.join("session.json"),b"{}").unwrap();
                        let stamp=UNIX_EPOCH+Duration::from_secs(1_798_270_000-i*3720);
                        let state=serde_json::json!({"schema":1,"phase":if i==0{"capturing"}else{"ready"},"recorded_at":stamp});
                        std::fs::write(directory.join("lifecycle.json"),state.to_string()).unwrap();
                        entries.push(ameow_next::screen_recording::RecoverableRecording{
                            recovery_directory:directory.clone(),destination:folder.clone(),recorded_at:Some(stamp),interrupted:i==0,prompt_pending:i==0,
                            source:Some(ameow_next::screen_recording::RecordedSource{path:directory.join("video.mkv"),recovery_directory:directory,duration:Duration::from_secs(85+i*68),width:1920,height:1080,has_system_audio:false}),selection:None,
                        });
                    }
                    view.update(cx,|v,cx|{v.recording.as_mut().unwrap().finder.entries=entries;cx.notify();});
                    w.refresh();let _=w.draw(cx);
                    snap(w,"interrupted.png");
                    click(w,cx,MouseButton::Left,[more[0]-12.,more[1]-50.]);
                    assert_eq!(menu(cx),None);
                    snap(w,"later.png");
                    click(w,cx,MouseButton::Left,more);
                    assert_eq!(menu(cx),Some(recording::Menu::More));
                    snap(w,"more-drafts.png");
                    {
                        let rows = view.read(cx).recording.as_ref().unwrap().finder.row_bounds.borrow();
                        assert_eq!(rows.len(), 2);
                        assert_eq!(rows[0].size.height, px(32.));
                        assert_eq!(rows[0].size, rows[1].size);
                        assert_eq!(rows[0].left(), rows[1].left());
                    }
                    storage_geometry.push(serde_json::json!({"scene":"more-drafts", "geometry":geometry(cx)}));
                    press_key(w,cx,"down");press_key(w,cx,"down");
                    snap(w,"more-keyboard.png");press_key(w,cx,"right");
                    assert_eq!(menu(cx),Some(recording::Menu::Recoveries));
                    press_key(w,cx,"left");assert_eq!(menu(cx),Some(recording::Menu::More));
                    click(w,cx,MouseButton::Left,row_center(cx, 1));
                    assert_eq!(menu(cx),Some(recording::Menu::Recoveries));
                    snap(w,"recordings.png");
                    click(w,cx,MouseButton::Left,row_center(cx, 0));
                    assert_eq!(menu(cx),Some(recording::Menu::More));
                    view.update(cx,|v,cx|{v.language=Language::English;cx.notify();});
                    w.refresh();let _=w.draw(cx);snap(w,"more-english.png");
                    assert_eq!(view.read(cx).recording.as_ref().unwrap().finder.menu_bounds.get().unwrap().size.width,px(210.));
                    storage_geometry.push(serde_json::json!({"scene":"more-english", "geometry":geometry(cx)}));
                    std::fs::write(output.join("storage-geometry.json"),serde_json::to_vec_pretty(&storage_geometry).unwrap()).unwrap();
                    view.update(cx,|v,cx|{v.language=Language::Chinese;cx.notify();});
                    press_key(w,cx,"escape");
                    assert_eq!(menu(cx),None);
                    assert_selection(view.read(cx), region);
                    assert!(!view.read(cx).closed && started.borrow().is_none());
                    click(w, cx, MouseButton::Left, more);
                    click(w, cx, MouseButton::Left, [more[0] + 26., more[1]]);
                    assert_eq!(menu(cx), None);
                    assert!(!view.read(cx).closed);
                    let source = [more[0] - 403., more[1]];
                    click(w, cx, MouseButton::Left, source);
                    assert_eq!(menu(cx), Some(recording::Menu::Source));
                    let row = [source[0] + 60., more[1] - 119.];
                    hover_at(w, cx, [row[0], row[1] - 34.]);
                    assert_eq!(view.read(cx).window_preview.map(|v| v.0), Some(34));
                    snap(w, "first.png");
                    hover_at(w, cx, row);
                    snap(w, "hover.png");
                    assert_eq!(view.read(cx).window_preview.map(|v| v.0), Some(68));
                    assert_selection(view.read(cx), region);
                    hover_at(w, cx, [30., 32.]);
                    snap(w, "leave.png");
                    assert!(view.read(cx).window_preview.is_none());
                    assert_selection(view.read(cx), region);
                    hover_at(w, cx, [row[0], row[1] + 34.]);
                    assert_eq!(view.read(cx).window_preview.map(|v| v.0), Some(97));
                    snap(w, "overlap.png");
                    press_key(w, cx, "escape");
                    assert!(view.read(cx).window_preview.is_none());
                    assert_selection(view.read(cx), region);
                    click(w, cx, MouseButton::Left, source);
                    hover_at(w, cx, row);
                    click(w, cx, MouseButton::Left, row);
                    assert_eq!(menu(cx), None);
                    snap(w, "selected.png");
                    assert!(view.read(cx).window_preview.is_none());
                    assert_selection(
                        view.read(cx),
                        Rect {
                            x: 360.,
                            y: 130.,
                            width: 460.,
                            height: 330.,
                        },
                    );
                    let [x, y, width, height] =
                        view.read(cx).screen_rect(view.read(cx).doc.selection, w);
                    let new_source = [x + width - 470., y + height + 30.];
                    click(w, cx, MouseButton::Left, new_source);
                    hover_at(w, cx, [new_source[0] + 48., new_source[1] - 153.]);
                    snap(w, "compare.png");
                    assert_eq!(
                        view.read(cx).recording.as_ref().unwrap().setup.source,
                        recording::Source::Window(68)
                    );
                    press_key(w, cx, "escape");
                    assert!(view.read(cx).window_preview.is_none());
                    view.update(cx,|v,cx|{
                        let windows=&mut v.recording.as_mut().unwrap().setup.targets.windows;
                        for n in 0..16 {
                            windows.push(ameow_next::screen_recording::CaptureTarget{id:100+n,label:format!("画板 · 画布 {}",n+1),bounds:ameow_next::screen_recording::CaptureRect{x:-950,y:-50,width:350,height:310}});
                        }
                        cx.notify();
                    });
                    click(w,cx,MouseButton::Left,new_source);
                    let in_list=[new_source[0]+50.,new_source[1]-285.];
                    hover_at(w,cx,in_list);
                    assert_eq!(view.read(cx).window_preview.map(|v|v.0),Some(68));
                    w.dispatch_event(ScrollEvent{position:position(in_list),delta:ScrollDelta::Pixels(point(px(0.),px(-204.))),..Default::default()}.to_platform_input(),cx);
                    w.refresh();let _=w.draw(cx);
                    assert_ne!(view.read(cx).window_preview.map(|v|v.0),Some(68),"stale preview after scrolling");
                    hover_at(w,cx,[in_list[0]+1.,in_list[1]]);
                    snap(w,"scroll.png");
                    assert_eq!(view.read(cx).window_preview.map(|v|v.0),Some(104));
                    press_key(w,cx,"escape");
                    assert!(view.read(cx).window_preview.is_none());
                    click(w,cx,MouseButton::Left,[new_source[0]+410.,new_source[1]]);
                    assert_eq!(menu(cx),Some(recording::Menu::More));
                    press_key(w,cx,"escape");
                    assert_eq!(menu(cx),None);
                    click(w,cx,MouseButton::Left,[new_source[0]+340.,new_source[1]]);
                    let take = started.borrow();
                    let (target, bounds, preferences) = take.as_ref().expect("begin callback");
                    assert_eq!(*preferences, defaults);
                    assert!(matches!(
                        target,
                        ameow_next::screen_recording::RecordingTarget::Window(68)
                    ));
                    assert_eq!(
                        (bounds.x, bounds.y, bounds.width, bounds.height),
                        (-540, 130, 460, 330)
                    );
                    eprintln!("preflight pass: more toggle/escape/outside/adjacent, directory cancel/failure, recovery back, hover/leave/overlap/scroll, begin Window(68) -540,130 460x330 quick 60fps silent 5s");
                })
                .unwrap();
            cx.quit();
            });
            }).detach();
        });
}

fn verify_recording_finder(view: Entity<CaptureEditor>, out: PathBuf, root: PathBuf, cx: &mut App) {
    let folder = out.join("Videos");
    let callback = out.join("opened.txt");
    let setup = recording::Setup::new(
        ameow_next::screen_recording::RecordingPreferences {
            countdown: 5,
            system_audio: false,
            ..Default::default()
        },
        ameow_next::screen_recording::RecordingTargets {
            displays: vec![],
            windows: vec![],
        },
    );
    let session = recording::Session::new(
        setup,
        root.clone(),
        folder.clone(),
        |_, _| Ok(()),
        |_, _, _, _, _| panic!("unexpected begin"),
        move |_, _, cx| {
            std::fs::write(&callback, "opened").unwrap();
            cx.defer(|cx| cx.quit());
            Task::ready(Ok(()))
        },
    );
    let region = Rect {
        x: 100.,
        y: 100.,
        width: 400.,
        height: 260.,
    };
    view.update(cx, |v, cx| {
        v.doc.selection = region;
        v.selected_area = true;
        v.enter_recording(session, cx);
    });
    let handle = view.read(cx).handle;
    handle
        .update(cx, |_, w, cx| {
            assert!(!w.is_visible());
            w.focus(&view.read(cx).focus.clone(), cx);
            w.refresh();
            let _ = w.draw(cx);
            let [x, y, width, height] = view.read(cx).screen_rect(region, w);
            let more = [x + width - 51., y + height + 30.];
            click(w, cx, MouseButton::Left, more);
            assert_eq!(
                view.read(cx).recording.as_ref().unwrap().menu,
                Some(recording::Menu::More)
            );
            w.render_to_image()
                .unwrap()
                .save(out.join("while-scanning.png"))
                .unwrap();
            w.spawn(cx, async move |cx| {
                for _ in 0..500 {
                    cx.background_executor()
                        .timer(Duration::from_millis(40))
                        .await;
                    if cx
                        .update(|_, cx| {
                            view.read(cx)
                                .recording
                                .as_ref()
                                .unwrap()
                                .finder
                                .has_pending_scan()
                        })
                        .unwrap()
                    {
                        break;
                    }
                }
                cx.update(|w, cx| {
                    let original = view.read(cx).recording.as_ref().unwrap();
                    assert!(original.finder.has_pending_scan());
                    assert!(original.finder.entries.is_empty());
                    w.refresh();
                    let _ = w.draw(cx);
                    w.render_to_image()
                        .unwrap()
                        .save(out.join("scan-ready.png"))
                        .unwrap();
                    press_key(w, cx, "escape");
                    let session = view.read(cx).recording.as_ref().unwrap();
                    assert!(session.finder.entries.iter().any(|e| e.prompt_pending));
                    assert_selection(view.read(cx), region);
                    w.render_to_image()
                        .unwrap()
                        .save(out.join("interrupted.png"))
                        .unwrap();
                    click(w, cx, MouseButton::Left, [more[0] - 55., more[1] - 50.]);
                    assert_eq!(
                        view.read(cx).recording.as_ref().unwrap().menu,
                        Some(recording::Menu::Recoveries)
                    );
                    w.render_to_image()
                        .unwrap()
                        .save(out.join("list.png"))
                        .unwrap();
                    press_key(w, cx, "escape");
                    assert_selection(view.read(cx), region);
                })
                .unwrap();
                let entries = cx
                    .background_executor()
                    .spawn(async move {
                        ameow_next::screen_recording::find_recordings(&root, &folder).unwrap()
                    })
                    .await;
                assert!(entries.iter().any(|e| e.interrupted && !e.prompt_pending));
                assert!(entries.iter().all(|e| !e.prompt_pending));
                assert!(entries.iter().all(|e| !e.destination.ends_with("fast")));
                eprintln!(
                    "Finder scan: {} draft(s), no second prompt, no published quick output",
                    entries.len()
                );
                cx.update(|w, cx| {
                    click(w, cx, MouseButton::Left, more);
                    let recovery_row = view
                        .read(cx)
                        .recording
                        .as_ref()
                        .unwrap()
                        .finder
                        .row_bounds
                        .borrow()[1];
                    click(
                        w,
                        cx,
                        MouseButton::Left,
                        [
                            recovery_row.center().x.as_f32(),
                            recovery_row.center().y.as_f32(),
                        ],
                    );
                    assert_eq!(
                        view.read(cx).recording.as_ref().unwrap().menu,
                        Some(recording::Menu::Recoveries)
                    );
                    let index = entries.iter().position(|e| e.interrupted).unwrap();
                    let entry_row = view
                        .read(cx)
                        .recording
                        .as_ref()
                        .unwrap()
                        .finder
                        .row_bounds
                        .borrow()[index + 1];
                    click(
                        w,
                        cx,
                        MouseButton::Left,
                        [entry_row.center().x.as_f32(), entry_row.center().y.as_f32()],
                    );
                    assert_selection(view.read(cx), region);
                })
                .unwrap();
                cx.background_executor()
                    .timer(Duration::from_secs(25))
                    .await;
                panic!("recovery did not reach the preview callback");
            })
            .detach();
        })
        .unwrap();
}

#[cfg(windows)]
fn verify_native_directory(view: Entity<CaptureEditor>, output: PathBuf, cx: &mut App) {
    let handle = view.read(cx).handle;
    handle.update(cx,|_,w,cx| {
        assert!(!w.is_visible());
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::*;
            let hwnd=native::hwnd(w).unwrap();
            let style=GetWindowLongPtrW(hwnd,GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd,GWL_EXSTYLE,style|WS_EX_NOACTIVATE.0 as isize|WS_EX_TOOLWINDOW.0 as isize);
        }
        let region=view.read(cx).doc.selection;
        let session=view.read(cx).recording.as_ref().unwrap();
        let setup=session.setup.clone();
        let directory=session.fixture_output().to_path_buf();
        std::fs::create_dir_all(&directory).unwrap();
        let receipt=output.join("native-directory-picker.json");
        view.update(cx,|v,_|v.recording.as_mut().unwrap().fixture_native_directory=Some(receipt.clone()));
        w.refresh();let _=w.draw(cx);
        let [x,y,width,height]=view.read(cx).screen_rect(region,w);
        click(w,cx,MouseButton::Left,[(x+width-51.).max(457.),y+height+30.]);
        assert_eq!(view.read(cx).recording.as_ref().unwrap().menu,Some(recording::Menu::More));
        let row=view.read(cx).recording.as_ref().unwrap().finder.row_bounds.borrow()[0];
        click(w,cx,MouseButton::Left,[row.center().x.as_f32(),row.center().y.as_f32()]);
        assert!(view.read(cx).recording.as_ref().unwrap().fixture_picker_pending());
        w.spawn(cx,async move |cx| {
            for _ in 0..300 {
                cx.background_executor().timer(Duration::from_millis(40)).await;
                if !cx.update(|_,cx|view.read(cx).recording.as_ref().unwrap().fixture_picker_pending()).unwrap() { break; }
            }
            cx.update(|w,cx| {
                assert!(!w.is_visible());
                let v=view.read(cx);let session=v.recording.as_ref().unwrap();
                assert!(!session.fixture_picker_pending(),"native dialog did not finish within bounded run");
                assert!(v.message.is_none(),"{:?}",v.message);
                assert_eq!(session.fixture_output(),directory);
                assert_eq!(session.setup.source,setup.source);
                assert_eq!(session.setup.preferences,setup.preferences);
                assert_eq!(session.setup.quick,setup.quick);
                assert_selection(v,region);
                let mut native:serde_json::Value=serde_json::from_slice(&std::fs::read(&receipt).expect("native picker receipt")).unwrap();
                let foreground=unsafe{windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as usize};
                native["foregroundAfter"]=serde_json::json!(foreground);
                native["ok"]=serde_json::json!(native["nativeProofOk"]==true && native["foregroundBefore"]==foreground);
                std::fs::write(&receipt,serde_json::to_vec_pretty(&native).unwrap()).unwrap();
                assert_eq!(native["ok"],true,"{native}");
                assert_eq!(native["nativeDialogCreated"],true);
                assert_eq!(native["cancelled"],true);
                eprintln!("Native directory menu click, COM creation/current-folder and cancel PASS: {native}");
                cx.quit();
            }).unwrap();
        }).detach();
    }).unwrap();
}

fn foreground(phase: &str) -> serde_json::Value {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };
        let hwnd = unsafe { GetForegroundWindow() };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let value = serde_json::json!({"phase":phase,"hwnd":hwnd.0 as usize,"windowPid":pid,"fixturePid":std::process::id()});
        eprintln!("capture_selection_foreground {value}");
        value
    }
    #[cfg(not(windows))]
    {
        serde_json::json!({"phase":phase,"foregroundIdentity":"not measured on this platform"})
    }
}

fn position(at: [f32; 2]) -> Point<Pixels> {
    point(px(at[0]), px(at[1]))
}
pub(super) fn click(w: &mut Window, cx: &mut App, button: MouseButton, at: [f32; 2]) {
    let position = position(at);
    w.dispatch_event(
        MouseDownEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    w.dispatch_event(
        MouseUpEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    w.refresh();
    let _ = w.draw(cx);
}
fn image_position(v: &CaptureEditor, at: [f32; 2], w: &Window) -> Point<Pixels> {
    let [x, y, _, _] = v.screen_rect(
        Rect {
            x: at[0],
            y: at[1],
            width: 1.,
            height: 1.,
        },
        w,
    );
    let screen = position([x, y]);
    let roundtrip = v.image_point(screen, w);
    assert!(
        (roundtrip.x - at[0]).abs() < 0.01 && (roundtrip.y - at[1]).abs() < 0.01,
        "source point {at:?} did not roundtrip through current editor transform"
    );
    screen
}
fn assert_selection(v: &CaptureEditor, expected: Rect) {
    let actual = v.doc.selection;
    for (actual, expected) in [
        (actual.x, expected.x),
        (actual.y, expected.y),
        (actual.width, expected.width),
        (actual.height, expected.height),
    ] {
        assert!(
            (actual - expected).abs() < 0.01,
            "selection {actual} != {expected}"
        );
    }
}
fn move_to(
    v: &mut CaptureEditor,
    at: [f32; 2],
    held: bool,
    w: &mut Window,
    cx: &mut Context<CaptureEditor>,
) {
    v.pointer_move(
        &MouseMoveEvent {
            position: image_position(v, at, w),
            pressed_button: held.then_some(MouseButton::Left),
            ..Default::default()
        },
        w,
        cx,
    );
}
fn down(v: &mut CaptureEditor, at: [f32; 2], w: &mut Window, cx: &mut Context<CaptureEditor>) {
    v.pointer_down(
        &MouseDownEvent {
            button: MouseButton::Left,
            position: image_position(v, at, w),
            click_count: 1,
            ..Default::default()
        },
        w,
        cx,
    );
}
fn up(v: &mut CaptureEditor, at: [f32; 2], w: &mut Window, cx: &mut Context<CaptureEditor>) {
    v.pointer_up(
        &MouseUpEvent {
            button: MouseButton::Left,
            position: image_position(v, at, w),
            click_count: 1,
            ..Default::default()
        },
        w,
        cx,
    );
}
fn key(v: &mut CaptureEditor, key: &str, w: &mut Window, cx: &mut Context<CaptureEditor>) {
    v.key_down(
        &KeyDownEvent {
            keystroke: Keystroke {
                key: key.into(),
                ..Default::default()
            },
            is_held: false,
            prefer_character_input: false,
        },
        w,
        cx,
    );
}
fn targets() -> CandidateSnapshot {
    CandidateSnapshot {
        candidates: [
            (
                PixelRect {
                    x: -840,
                    y: 70,
                    width: 760,
                    height: 470,
                },
                false,
            ),
            (
                PixelRect {
                    x: -790,
                    y: 120,
                    width: 240,
                    height: 160,
                },
                true,
            ),
            (
                PixelRect {
                    x: -490,
                    y: 150,
                    width: 290,
                    height: 260,
                },
                true,
            ),
        ]
        .into_iter()
        .map(|(bounds, is_element)| CaptureCandidate {
            bounds,
            label: "fixture implementation category".into(),
            window_id: Some(1),
            is_element,
        })
        .collect(),
        warnings: Vec::new(),
    }
}
enum Crop {
    Window,
    Source([f32; 4]),
    Magnifier,
}
fn frame(
    w: &mut Window,
    cx: &mut App,
    output: &Path,
    started: Instant,
    name: &str,
    view: &Entity<CaptureEditor>,
    crop: Crop,
) -> serde_json::Value {
    w.refresh();
    let _ = w.draw(cx);
    let draw_elapsed_ms = started.elapsed().as_millis();
    let raster = w
        .render_to_image()
        .expect("hidden native editor rendered scene");
    let v = view.read(cx);
    let crop = match crop {
        Crop::Window => [0., 0., v.viewport(w)[0], v.viewport(w)[1]],
        Crop::Source([x, y, width, height]) => v.screen_rect(
            Rect {
                x,
                y,
                width,
                height,
            },
            w,
        ),
        Crop::Magnifier => {
            let [x, y] = v.magnifier_origin(w);
            [x, y, selection::PANEL_SIZE[0], selection::PANEL_SIZE[1]]
        }
    };
    let scale = raster.width() as f32 / w.viewport_size().width.as_f32();
    let x = ((crop[0] * scale).round().max(0.) as u32).min(raster.width() - 1);
    let y = ((crop[1] * scale).round().max(0.) as u32).min(raster.height() - 1);
    let width = ((crop[2] * scale).round() as u32).min(raster.width() - x);
    let height = ((crop[3] * scale).round() as u32).min(raster.height() - y);
    image::imageops::crop_imm(&raster, x, y, width, height)
        .to_image()
        .save(output.join(format!("{name}.png")))
        .unwrap();
    serde_json::json!({"name":name,"drawElapsedMs":draw_elapsed_ms,"cropLogical":crop,"rasterScale":scale,"width":width,"height":height})
}
fn sheet(output: &Path, name: &str, frames: &[&str], columns: u32) {
    let images = frames
        .iter()
        .map(|name| {
            image::open(output.join(format!("{name}.png")))
                .unwrap()
                .to_rgba8()
        })
        .collect::<Vec<_>>();
    let width = images.iter().map(|image| image.width()).max().unwrap();
    let height = images.iter().map(|image| image.height()).max().unwrap();
    let rows = (images.len() as u32).div_ceil(columns);
    let mut combined = image::RgbaImage::new(width * columns, height * rows);
    for (index, image) in images.iter().enumerate() {
        image::imageops::overlay(
            &mut combined,
            image,
            i64::from(index as u32 % columns * width),
            i64::from(index as u32 / columns * height),
        );
    }
    combined.save(output.join(format!("{name}.png"))).unwrap();
}
fn open_group_fixture(
    owner: &mut EditorOwner,
    source: Arc<ImageData>,
    output: &Path,
    night: bool,
    complete: Option<SharedSelection>,
    cx: &mut App,
) -> Task<Entity<CaptureEditor>> {
    let (peers, closed) = owner.begin_overlay(complete.is_some());
    let editor_peers = peers.clone();
    let store = owner.store.clone();
    let created = Rc::new(RefCell::new(None));
    let created_for_builder = created.clone();
    let output = output.to_path_buf();
    let windows = owner.windows.clone();
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                position([-20000., -20000.]),
                size(px(900.), px(640.)),
            ))),
            show: false,
            focus: false,
            titlebar: None,
            ..Default::default()
        },
        move |w, cx| {
            let editor = cx.new(|cx| {
                let mut editor = CaptureEditor::new(
                    Document::new(source).unwrap(),
                    PixelRect {
                        x: -900,
                        y: 0,
                        width: 900,
                        height: 640,
                    },
                    output.to_path_buf(),
                    store,
                    Language::Chinese,
                    night,
                    true,
                    None,
                    complete,
                    Rect {
                        x: 0.,
                        y: 0.,
                        width: 900.,
                        height: 640.,
                    },
                    editor_peers,
                    Arc::new(targets()),
                    w,
                    cx,
                );
                editor.overlay_closed = closed;
                editor.selection_controls.pointer = false;
                editor
            });
            *created_for_builder.borrow_mut() = Some(editor.clone());
            cx.new(|cx| gpui_component::Root::new(editor, w, cx))
        },
    );
    cx.spawn(async move |_| {
        opened.await.unwrap();
        let view = created.borrow_mut().take().unwrap();
        windows.borrow_mut().push(view.downgrade());
        peers.borrow_mut().push(view.downgrade());
        view
    })
}

pub(super) fn run(output: PathBuf, night: bool) {
    assert!(output.is_absolute());
    std::fs::create_dir_all(&output).unwrap();
    let source = ImageData {
        width: 900,
        height: 640,
        rgba: (0..900 * 640)
            .flat_map(|index| {
                let x = index % 900;
                let y = index / 900;
                if x >= 20 && x < 100 && y >= 500 && y < 600 {
                    [24, 28, 36, 255]
                } else if x >= 735 && y >= 470 {
                    [[25, 31, 42, 255], [244, 244, 242, 255], [9, 128, 244, 255]]
                        [((x / 4 + y / 8) % 3) as usize]
                } else if x > 110 && x < 350 && y > 120 && y < 280 {
                    [220 + (x % 20) as u8, 228, 242, 255]
                } else if x > 410 && x < 700 && y > 150 && y < 410 {
                    [220, 236 + (y % 16) as u8, 225, 255]
                } else {
                    let channel = if (x / 12 + y / 12) % 2 == 0 { 248 } else { 238 };
                    [channel, channel, channel, 255]
                }
            })
            .collect(),
    };
    let started = Instant::now();
    let foreground_before = foreground("beforeApplication");
    gpui_platform::application().with_assets(crate::Assets).run(move |cx: &mut App| {
        gpui_component::init(cx);
        tokens::sync_kit_theme(night, cx);
        let mut owner = EditorOwner::new(output.clone()).unwrap();
        let store = owner.store.clone();
        let created = Rc::new(RefCell::new(None));
        let created_for_builder = created.clone();
        let output_for_builder = output.clone();
        let new_started = Instant::now();
        let opened = cx.open_window(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(position([-20000., -20000.]), size(px(900.), px(640.))))),
            show: false, focus: false, titlebar: None, app_owns_titlebar_drag: true,
            ..Default::default()
        }, move |w, cx| {
            let entity = cx.new(|cx| CaptureEditor::new(
                Document::new(source).unwrap(), PixelRect { x: -900, y: 0, width: 900, height: 640 },
                output_for_builder, store, Language::Chinese, night, false, None, None,
                Rect { x: 0., y: 0., width: 900., height: 640. }, Rc::default(), Arc::new(targets()), w, cx,
            ));
            *created_for_builder.borrow_mut() = Some(entity.clone());
            cx.new(|cx| gpui_component::Root::new(entity, w, cx))
        });
        cx.spawn(async move |cx| {
        let handle = opened.await.unwrap();
        cx.update(|cx| {
        let new_ms = new_started.elapsed().as_millis();
        let view = created.borrow_mut().take().unwrap();
        owner.windows.borrow_mut().push(view.downgrade());
        let closed_count = Rc::new(std::cell::Cell::new(0));
        let count = closed_count.clone();
        owner.set_close_handler(move |_| count.set(count.get() + 1), cx);
        let (peers, closed) = owner.begin_overlay(false);
        view.update(cx, |v, _| {
            v.peers = peers;
            v.overlay_closed = closed;
            v.selection_controls.assist = true;
            v.selection_controls.pointer = false;
            v.entry_trace = Some(started);
            v.peers.borrow_mut().push(view.downgrade());
        });
        handle.update(cx, |_, w, cx| {
            native::place(w, Bounds::new(position([-20000., -20000.]), size(px(900.), px(640.))), cx).unwrap();
            let geometry = view.update(cx, |v, _| {
                let pointer = image_position(v, [230.5, 200.5], w);
                v.pointer = [pointer.x.as_f32(), pointer.y.as_f32()];
                let (scale, origin, base) = v.transform(w);
                serde_json::json!({"scaleFactor":w.scale_factor(), "viewport":v.viewport(w),
                    "viewRect":v.view_rect, "transformScale":scale, "transformOrigin":origin, "transformBase":base,
                    "sourceSize":[v.doc.source.width,v.doc.source.height],
                    "sourcePointer":[230.5,200.5], "logicalPointer":v.pointer})
            });
            std::fs::write(output.join("geometry.json"), serde_json::to_vec_pretty(&geometry).unwrap()).unwrap();
            eprintln!("capture_selection_geometry {geometry}");
            w.spawn(cx, async move |cx| {
                let mut foreground_events = vec![foreground_before, foreground("beforeFirstDraw")];
                let mut frames = Vec::new();
                let first = cx.update(|w, cx| {
                    let capture = frame(w, cx, &output, started, "first-frame", &view, Crop::Magnifier);
                    (capture, started.elapsed().as_millis())
                }).unwrap();
                frames.push(first.0);
                let first_rendered_ms = first.1;
                let input_processed_ms = cx.update(|w, cx| view.update(cx, |v, cx| {
                    move_to(v, [230.5, 200.5], false, w, cx);
                    assert_eq!(v.candidate.expect("source point (230.5,200.5) must hit synthetic element").width, 240.);
                    assert_eq!(v.sample_pixel(w), ([230, 200], [230, 228, 242]));
                    started.elapsed().as_millis()
                })).unwrap();
                cx.update(|w,cx|view.update(cx,|v,cx|{
                    let original=v.doc.clone();
                    v.cursor=nudge::Cursor::Simulated{at:(-670,200),foreground:true};
                    key(v,"a",w,cx);key(v,"w",w,cx);
                    assert_eq!(v.sample_pixel(w).0,[229,199]);
                    assert_eq!(v.candidate_point,Some((-671,199)));
                    v.modifiers_changed(&ModifiersChangedEvent{modifiers:Modifiers{shift:true,..Default::default()},..Default::default()},w,cx);
                    v.key_down(&KeyDownEvent{keystroke:Keystroke::parse("shift-right").unwrap(),is_held:true,prefer_character_input:false},w,cx);
                    v.modifiers_changed(&Default::default(),w,cx);
                    assert_eq!(v.sample_pixel(w).0,[239,199]);
                    assert!(v.color_format!=selection::ColorFormat::Rgb);
                    down(v,[239.,199.],w,cx);key(v,"s",w,cx);key(v,"right",w,cx);
                    assert_selection(v,Rect{x:239.,y:199.,width:1.,height:1.});
                    up(v,[240.,200.],w,cx);assert_eq!(v.doc.selection.width,1.);
                    v.doc.selection=Rect{x:100.,y:100.,width:140.,height:100.};
                    down(v,[240.,200.],w,cx);key(v,"a",w,cx);
                    assert_eq!(v.doc.selection.width,139.);assert!(v.tool.is_none());
                    up(v,[239.,200.],w,cx);
                    v.cursor=nudge::Cursor::Simulated{at:(-664,196),foreground:true};
                    down(v,[236.,196.],w,cx);key(v,"d",w,cx);up(v,[237.,196.],w,cx);
                    assert_selection(v,Rect{x:100.,y:100.,width:140.,height:100.});
                    v.cursor=nudge::Cursor::Simulated{at:(-640,140),foreground:true};
                    down(v,[260.,140.],w,cx);key(v,"w",w,cx);key(v,"a",w,cx);
                    assert_selection(v,Rect{x:100.,y:100.,width:159.,height:100.});
                    key(v,"escape",w,cx);assert_eq!(v.doc.selection.width,140.);
                    v.selected_area=false;
                    v.cursor=nudge::Cursor::Simulated{at:(-641,139),foreground:false};
                    key(v,"right",w,cx);assert_eq!(v.sample_pixel(w).0,[259,139]);
                    v.cursor=nudge::Cursor::Simulated{at:(-641,139),foreground:true};
                    v.help_open=true;key(v,"right",w,cx);assert_eq!(v.sample_pixel(w).0,[259,139]);
                    v.help_open=false;
                    v.cursor=Default::default(); v.selected_area=false;v.doc=original;
                })).unwrap();
                for (name, at) in [("lens-center", [230.5, 200.5]), ("lens-top-left", [1.5, 1.5]),
                    ("lens-bottom-right", [899., 639.])] {
                    cx.update(|w, cx| view.update(cx, |v, cx| {
                        move_to(v, at, false, w, cx);
                    })).unwrap();
                    frames.push(cx.update(|w, cx| frame(w, cx, &output, started, name, &view, Crop::Magnifier)).unwrap());
                }
                cx.update(|w, cx| view.update(cx, |v, cx| {
                    move_to(v, [50.5, 550.5], false, w, cx);
                    assert_eq!(v.sample_pixel(w), ([50, 550], [24, 28, 36]));
                })).unwrap();
                frames.push(cx.update(|w, cx| frame(w, cx, &output, started, "lens-dark-source", &view, Crop::Magnifier)).unwrap());
                cx.update(|w, cx| view.update(cx, |v, cx| {
                    move_to(v, [230., 200.], false, w, cx);
                    v.modifiers_changed(&ModifiersChangedEvent { modifiers: Modifiers { shift: true, ..Default::default() }, ..Default::default() }, w, cx);
                    v.modifiers_changed(&ModifiersChangedEvent::default(), w, cx);
                    assert!(v.color_format == selection::ColorFormat::Rgb);
                    v.modifiers_changed(&ModifiersChangedEvent { modifiers: Modifiers { shift: true, control: true, ..Default::default() }, ..Default::default() }, w, cx);
                    v.modifiers_changed(&ModifiersChangedEvent { modifiers: Modifiers { shift: true, ..Default::default() }, ..Default::default() }, w, cx);
                    v.modifiers_changed(&ModifiersChangedEvent::default(), w, cx);
                    assert!(v.color_format == selection::ColorFormat::Rgb);
                    key(v, "p", w, cx);
                    assert!(v.relative_coordinates);
                })).unwrap();
                frames.push(cx.update(|w, cx| frame(w, cx, &output, started, "lens-rgb-relative", &view, Crop::Magnifier)).unwrap());
                for reduced in [false, true] {
                    let mode = if reduced { "reduced" } else { "normal" };
                    cx.update(|w, cx| view.update(cx, |v, cx| {
                        v.reduced = true;
                        move_to(v, [230., 200.], false, w, cx);
                        v.reduced = reduced;
                    })).unwrap();
                    frames.push(cx.update(|w, cx| frame(w, cx, &output, started, &format!("{mode}-candidate-before"), &view, Crop::Source([50., 50., 780., 510.]))).unwrap());
                    let switched = cx.update(|w, cx| view.update(cx, |v, cx| {
                        move_to(v, [550., 260.], false, w, cx);
                        assert_eq!(v.candidate.unwrap().width, 290.);
                        assert_eq!(v.candidate_motion.is_none(), reduced);
                        Instant::now()
                    })).unwrap();
                    for (index, delay) in [0, 45, 120].into_iter().enumerate() {
                        if delay > 0 { cx.background_executor().timer(Duration::from_millis(delay)).await; }
                        let mut capture = cx.update(|w, cx| frame(w, cx, &output, started,
                            &format!("{mode}-candidate-{index}"), &view, Crop::Source([50., 50., 780., 510.]))).unwrap();
                        capture["sinceTargetMs"] = serde_json::json!(switched.elapsed().as_millis());
                        frames.push(capture);
                    }
                }
                frames.push(cx.update(|w, cx| {
                    frame(w, cx, &output, started, "before-element-batch", &view, Crop::Source([400., 120., 435., 440.]))
                }).unwrap());
                cx.update(|_, cx| {
                    let mut refined = targets();
                    refined.candidates.push(CaptureCandidate { bounds: PixelRect { x: -390, y: 210, width: 100, height: 100 },
                        label: "late element".into(), window_id: Some(1), is_element: true });
                    owner.update_candidates(refined, cx);
                    assert_eq!(view.read(cx).candidate.unwrap().width, 100.);
                }).unwrap();
                cx.background_executor().timer(Duration::from_millis(155)).await;
                frames.push(cx.update(|w, cx| {
                    frame(w, cx, &output, started, "after-element-batch", &view, Crop::Source([400., 120., 435., 440.]))
                }).unwrap());
                cx.update(|_, cx| owner.update_candidates(targets(), cx)).unwrap();
                cx.update(|w, cx| view.update(cx, |v, cx| {
                    move_to(v, [230., 200.], false, w, cx);
                    key(v, "tab", w, cx);
                    assert_eq!(v.candidate.unwrap().width, 760.);
                })).unwrap();
                cx.update(|_, cx| {
                    let mut cumulative = targets();
                    cumulative.candidates.push(CaptureCandidate { bounds: PixelRect { x: -700, y: 180, width: 100, height: 80 },
                        label: "new child changes sorted index".into(), window_id: Some(1), is_element: true });
                    cumulative.candidates.push(CaptureCandidate { bounds: PixelRect { x: -50, y: 10, width: 40, height: 40 },
                        label: "unrelated root".into(), window_id: Some(2), is_element: false });
                    owner.update_candidates(cumulative, cx);
                    assert_eq!(view.read(cx).candidate.unwrap().width, 760.);
                }).unwrap();
                cx.update(|w, cx| view.update(cx, |v, cx| {
                    down(v, [230., 200.], w, cx);
                    up(v, [230., 200.], w, cx);
                    assert_selection(v, Rect { x: 60., y: 70., width: 760., height: 470. });
                    v.selected_area = false;
                    v.doc = Document::new(v.doc.source.clone()).unwrap();
                    move_to(v, [850., 600.], false, w, cx);
                    assert!(v.candidate_choice.is_none());
                })).unwrap();
                cx.update(|_, cx| {
                    view.update(cx, |v, _| {
                        v.language = if night {Language::English} else {Language::Chinese};
                        v.selection_controls.help = true;
                        v.recording_handler = Some(Rc::new(|_, _| Err("E_SCREEN_RECORDING_WINDOW: fixture".into())));
                        v.selection_handler = Some(Rc::new(|_, _| Ok(())));
                    });
                    let mut snapshot = targets();
                    snapshot.warnings.push("E_CAPTURE_AX_PERMISSION: FixturePanel".into());
                    owner.update_candidates(snapshot,cx);
                }).unwrap();
                frames.push(cx.update(|w,cx|frame(w,cx,&output,started,"permission",&view,Crop::Window)).unwrap());
                cx.update(|_,cx| {
                    let mut snapshot = targets();
                    snapshot.warnings.push("E_CAPTURE_ACCESSIBILITY_PARTIAL: FixturePanel".into());
                    snapshot.warnings.push("E_CAPTURE_ACCESSIBILITY_EMPTY: FixturePanel exposes no selectable internal elements".into());
                    owner.update_candidates(snapshot, cx);
                }).unwrap();
                frames.push(cx.update(|w,cx| {
                    view.update(cx,|v,cx|move_to(v,[42.,444.],false,w,cx));
                    frame(w,cx,&output,started,"before-selection",&view,Crop::Window)
                }).unwrap());
                frames.push(cx.update(|w,cx| {
                    view.update(cx,|v,cx|key(v,"f1",w,cx));
                    frame(w,cx,&output,started,"before-help",&view,Crop::Window)
                }).unwrap());
                cx.update(|w,cx|view.update(cx,|v,cx|key(v,"escape",w,cx))).unwrap();
                cx.update(|w, cx| view.update(cx, |v, cx| {
                    v.reduced = false;
                    move_to(v, [230., 200.], false, w, cx);
                    down(v, [230., 200.], w, cx);
                    up(v, [230., 200.], w, cx);
                    assert_selection(v, Rect { x: 110., y: 120., width: 240., height: 160. });
                })).unwrap();
                frames.push(cx.update(|w, cx| frame(w, cx, &output, started, "saved-toolbar", &view, Crop::Window)).unwrap());
                cx.update(|w,cx| {
                    let selection = view.read(cx).doc.selection;
                    click(w,cx,MouseButton::Middle,[80.,605.]);
                    assert!(view.read(cx).pin.is_none());
                    click(w,cx,MouseButton::Left,[80.,605.]);
                    assert!(view.read(cx).help_open);
                    click(w,cx,MouseButton::Middle,[66.,401.]);
                    assert!(view.read(cx).help_open && view.read(cx).pin.is_none());
                    click(w,cx,MouseButton::Left,[66.,401.]);
                    assert!(view.read(cx).help_open && view.read(cx).drag.is_none());
                    click(w,cx,MouseButton::Right,[66.,401.]);
                    assert!(!view.read(cx).help_open && !view.read(cx).closed);
                    click(w,cx,MouseButton::Left,[80.,605.]);
                    click(w,cx,MouseButton::Left,[450.,480.]);
                    assert!(!view.read(cx).help_open && view.read(cx).drag.is_none());
                    assert_selection(view.read(cx),selection);
                }).unwrap();
                cx.update(|w,cx| view.update(cx,|v,cx| {
                    assert!(!v.selection_controls.assist && v.selection_controls.help && !v.help_open);
                    key(v,"f",w,cx);
                    assert!(v.message.is_none() && !v.candidates.warnings.is_empty());
                })).unwrap();
                cx.update(|w,cx| view.update(cx,|v,cx| {
                    assert!(v.selection_controls.assist && v.selection_controls.help);
                    key(v,"f1",w,cx);
                    assert!(v.help_open);
                })).unwrap();
                frames.push(cx.update(|w, cx| frame(w, cx, &output, started, "saved-help", &view, Crop::Window)).unwrap());
                cx.update(|w,cx| view.update(cx,|v,cx| {
                    key(v,"f1",w,cx);
                    assert!(!v.help_open && v.selection_controls.help);
                    v.selection_controls.help = false;
                    cx.notify();
                })).unwrap();
                frames.push(cx.update(|w, cx| frame(w, cx, &output, started, "default-toolbar", &view, Crop::Window)).unwrap());
                compact_proof(&view,&output,started,&mut frames,cx).await;
                cx.update(|_,cx| view.update(cx,|v,cx| {
                    v.message=Some("E_CAPTURE_CLIPBOARD_BUSY: FixturePanel".into());
                    cx.notify();
                })).unwrap();
                frames.push(cx.update(|w, cx| frame(w, cx, &output, started, "copy-failed", &view, Crop::Window)).unwrap());
                frames.push(cx.update(|w,cx| {
                    view.update(cx,|v,cx|{v.message=Some("Save failed: FixturePanel".into());cx.notify();});
                    frame(w,cx,&output,started,"save-failed",&view,Crop::Window)
                }).unwrap());
                cx.update(|_,cx| view.update(cx,|v,cx| {
                    v.message=None;
                    cx.notify();
                })).unwrap();
                cx.update(|_, cx| {
                    owner.update_candidates(CandidateSnapshot::default(), cx);
                    assert_eq!(view.read(cx).candidates.candidates.len(), 3);
                    assert_eq!(view.read(cx).doc.selection, Rect { x: 110., y: 120., width: 240., height: 160. });
                }).unwrap();
                cx.update(|w, cx| view.update(cx, |v, cx| {
                    move_to(v, [800., 500.], false, w, cx);
                    assert_selection(v, Rect { x: 110., y: 120., width: 240., height: 160. });
                    down(v, [390., 200.], w, cx);
                    up(v, [390., 200.], w, cx);
                    assert_selection(v, Rect { x: 110., y: 120., width: 280., height: 160. });
                    v.doc.undo();
                    down(v, [200., 340.], w, cx);
                    move_to(v, [200., 370.], true, w, cx);
                    assert_selection(v, Rect { x: 110., y: 120., width: 240., height: 250. });
                })).unwrap();
                frames.push(cx.update(|w, cx| frame(w, cx, &output, started, "outside-y-drag", &view, Crop::Source([70., 85., 440., 360.]))).unwrap());
                cx.update(|w, cx| view.update(cx, |v, cx| {
                    move_to(v, [200., 200.], true, w, cx);
                    assert_selection(v, Rect { x: 110., y: 120., width: 240., height: 80. });
                    move_to(v, [80., 90.], true, w, cx);
                    assert_selection(v, Rect { x: 110., y: 120., width: 240., height: 1. });
                    up(v, [80., 90.], w, cx);
                    v.doc.undo();
                    assert_selection(v, Rect { x: 110., y: 120., width: 240., height: 160. });
                    let mut a = Annotation::new(Tool::Arrow, ImagePoint::new(150., 170.), Style::default());
                    a.points.push(ImagePoint::new(280., 230.));
                    v.doc.add(a);
                    let original = v.doc.objects.clone();
                    down(v, [410., 350.], w, cx);
                    move_to(v, [245., 195.], true, w, cx);
                    assert_selection(v, Rect { x: 110., y: 120., width: 135., height: 75. });
                    key(v, "escape", w, cx);
                    assert_selection(v, Rect { x: 110., y: 120., width: 240., height: 160. });
                    assert_eq!(v.doc.objects, original);
                    down(v, [410., 350.], w, cx);
                    move_to(v, [460., 390.], true, w, cx);
                    up(v, [460., 390.], w, cx);
                    assert_eq!(v.doc.objects, original);
                    assert_selection(v, Rect { x: 110., y: 120., width: 350., height: 270. });
                    v.doc.undo();
                    assert_eq!(v.doc.objects, original);
                    v.doc.redo();
                    v.changed(w, cx);
                })).unwrap();
                frames.push(cx.update(|w, cx| frame(w, cx, &output, started, "annotated-outside-expand", &view, Crop::Source([70., 85., 510., 420.]))).unwrap());
                cx.update(|w, cx| view.update(cx, |v, cx| {
                    let selection = v.doc.selection;
                    down(v, [selection.x, selection.y], w, cx);
                    assert!(matches!(v.drag, Some(Drag::Resize { .. })));
                    move_to(v, [selection.x - 20., selection.y - 20.], true, w, cx);
                    key(v, "escape", w, cx);
                    assert_selection(v, selection);
                    down(v, [selection.x + 10., selection.y + 10.], w, cx);
                    assert!(matches!(v.drag, Some(Drag::MoveSelection { .. })));
                    move_to(v, [selection.x + 30., selection.y + 30.], true, w, cx);
                    key(v, "escape", w, cx);
                    assert_selection(v, selection);
                    v.tool = Some(Tool::Pen);
                    assert!(!v.magnifier_keys_active());
                    let objects = v.doc.objects.len();
                    down(v, [600., 450.], w, cx);
                    move_to(v, [620., 470.], true, w, cx);
                    up(v, [620., 470.], w, cx);
                    assert_selection(v, selection);
                    assert_eq!(v.doc.objects.len(), objects + 1);
                    v.doc.undo();
                    v.selected = None;
                    v.tool = None;
                    v.begin_text(None, ImagePoint::new(180., 190.), w, cx);
                    v.input.update(cx, |i, cx| i.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, cx));
                    key(v, "p", w, cx);
                    key(v, "q", w, cx);
                    key(v, "s", w, cx);
                    assert!(v.tool.is_none());
                    key(v, "f1", w, cx);
                    assert!(!v.help_open);
                    assert!(v.parameters.is_none());
                    assert!(v.text_target.is_some());
                    assert!(!v.magnifier_visible());
                    v.text_target = None;
                    let original = v.doc.objects.clone();
                    v.recording_handler = Some(Rc::new(|region, _| { assert!(region.is_some()); Ok(()) }));
                    assert!(!w.is_visible());
                    foreground_events.push(foreground("beforeSelectedHiddenRecord"));
                    v.action(Action::Record, w, cx);
                    foreground_events.push(foreground("afterSelectedHiddenRecord"));
                    assert!(!w.is_visible());
                    assert_eq!(v.doc.objects, original);
                })).unwrap();
                cx.background_executor().timer(Duration::from_millis(20)).await;
                foreground_events.push(foreground("selectedHiddenRecordSettled"));
                assert_eq!(closed_count.get(), 1);
                let old_count = Rc::new(std::cell::Cell::new(0));
                let new_handler_count = Rc::new(std::cell::Cell::new(0));
                let region_count = Rc::new(std::cell::Cell::new(0));
                let old = cx.update(|_, cx| {
                    let count = old_count.clone();
                    owner.set_close_handler(move |_| count.set(count.get() + 1), cx);
                    let source = view.read(cx).doc.source.clone();
                    open_group_fixture(&mut owner, source, &output, night, None, cx)
                }).unwrap().await;
                let region = cx.update(|_, cx| {
                    let source = view.read(cx).doc.source.clone();
                    let old_handle = old.read(cx).handle;
                    old_handle.update(cx, |_, w, cx| old.update(cx, |v, cx| {
                        move_to(v, [230., 200.], false, w, cx);
                        v.recording_handler = Some(Rc::new(|region, _| { assert!(region.is_none()); Ok(()) }));
                        assert!(!w.is_visible());
                        foreground_events.push(foreground("beforeUnselectedHiddenRecord"));
                        v.action(Action::Record, w, cx);
                        foreground_events.push(foreground("afterUnselectedHiddenRecord"));
                        assert!(!w.is_visible());
                        assert!(!v.selected_area && !v.closed);
                    })).unwrap();
                    let count = new_handler_count.clone();
                    owner.set_close_handler(move |_| count.set(count.get() + 1), cx);
                    let count = region_count.clone();
                    let complete: SharedSelection = Rc::new(RefCell::new(Some(Box::new(move |_, _| count.set(count.get() + 1)))));
                    open_group_fixture(&mut owner, source, &output, night, Some(complete), cx)
                }).unwrap().await;
                cx.update(|_, cx| {
                    let old_handle = old.read(cx).handle;
                    let region_handle = region.read(cx).handle;
                    region_handle.update(cx, |_, w, cx| region.update(cx, |v, cx| move_to(v, [230., 200.], false, w, cx))).unwrap();
                    let mut cumulative = targets();
                    cumulative.candidates.push(CaptureCandidate { bounds: PixelRect { x: -700, y: 180, width: 100, height: 80 },
                        label: "region-only child".into(), window_id: Some(1), is_element: true });
                    owner.update_candidates(cumulative, cx);
                    assert_eq!(region.read(cx).candidate.unwrap().width, 100.);
                    assert_eq!(old.read(cx).candidate.unwrap().width, 240.);
                    assert_eq!(old.read(cx).candidates.candidates.len(), 3);
                    old_handle.update(cx, |_, w, cx| old.update(cx, |v, cx| v.close(w, cx))).unwrap();
                    assert!(!region.read(cx).closed);
                    assert!(region.read(cx).selection_complete.is_some());
                }).unwrap();
                cx.background_executor().timer(Duration::from_millis(20)).await;
                assert_eq!(old_count.get(), 1);
                assert_eq!(new_handler_count.get(), 0);
                foreground_events.push(foreground("oldScreenshotCloseSettled"));
                assert_eq!(region_count.get(), 0);
                cx.update(|_, cx| {
                    assert!(old.read(cx).closed && !region.read(cx).closed);
                    let handle = region.read(cx).handle;
                    handle.update(cx, |_, w, cx| {
                        native::place(w,Bounds::new(position([-20000.,-20000.]),size(px(900.),px(640.))),cx).unwrap();
                        region.update(cx,|v,cx| {
                            v.language=if night {Language::English}else{Language::Chinese};
                            v.selection_handler=Some(Rc::new(|_,_|panic!("region cannot toggle pointer")));
                            v.selection_controls.help=true;
                            assert!(!v.help_open);
                            key(v,"i",w,cx);
                            assert!(!v.selection_controls.pointer && !v.selection_saving);
                            down(v,[10.,450.],w,cx);
                            up(v,[260.,635.],w,cx);
                            assert!(v.selected_area);
                            move_to(v,[70.,490.],false,w,cx);
                        });
                        frames.push(frame(w,cx,&output,started,"recording-region",&region,Crop::Window));
                        region.update(cx,|v,cx|key(v,"f1",w,cx));
                        frames.push(frame(w,cx,&output,started,"recording-help",&region,Crop::Window));
                        region.update(cx, |v, cx| {key(v,"escape",w,cx);assert!(!v.help_open && !v.closed);key(v,"escape",w,cx);assert!(v.closed);});
                    }).unwrap();
                }).unwrap();
                cx.background_executor().timer(Duration::from_millis(20)).await;
                assert_eq!(region_count.get(), 1);
                assert_eq!(new_handler_count.get(), 0);
                let edge = cx
                    .update(|_, cx| {
                        let mut edge_owner = EditorOwner::new(output.clone()).unwrap();
                        let edge = open_group_fixture(
                            &mut edge_owner,
                            view.read(cx).doc.source.clone(),
                            &output,
                            night,
                            None,
                            cx,
                        );
                        edge
                    }).unwrap().await;
                cx.update(|_, cx| {
                        let preferences_root = output.clone();
                        edge.update(cx, |v, _| {
                            v.language = if night {
                                Language::English
                            } else {
                                Language::Chinese
                            };
                            v.recording_handler=Some(Rc::new(|_,_|Err("E_SCREEN_RECORDING_WINDOW: fixture".into())));
                            v.selection_handler = Some(Rc::new(move |options, _| {
                                let mut preferences =
                                    ameow_next::screen_tools::Preferences::load(&preferences_root)?;
                                preferences.set_selection_options(options);
                                preferences.persist(&preferences_root)
                            }));
                            v.selection_controls = SelectionOptions {
                                pointer: false,
                                assist: true,
                                help: false,
                            };
                            v.pointer_stamp =
                                Some(Arc::new(pointer::PointerStamp::generated_fixture(400, 300)));
                        });
                    }).unwrap();
                let edge_window = cx.update(|_, cx| edge.read(cx).handle).unwrap();
                let narrow = Rect {
                    x: 887.,
                    y: 551.,
                    width: 1.,
                    height: 79.,
                };
                let edge_roi = [190., 330., 710., 310.];
                let dispatch_key = |key: &str, modifiers, w: &mut Window, cx: &mut App| {
                    w.dispatch_event(
                        KeyDownEvent {
                            keystroke: Keystroke {
                                key: key.into(),
                                modifiers,
                                ..Default::default()
                            },
                            is_held: false,
                            prefer_character_input: false,
                        }
                        .to_platform_input(),
                        cx,
                    );
                };
                cx.update(|_, cx| {
                    edge_window
                        .update(cx, |_, w, cx| {
                            native::place(
                                w,
                                Bounds::new(position([-20000., -20000.]), size(px(900.), px(640.))),
                                cx,
                            )
                            .unwrap();
                            let focus = edge.read(cx).focus.clone();
                            w.focus(&focus, cx);
                            let _ = w.draw(cx);
                            edge.update(cx,|v,cx| {
                                v.selected_area=true;
                                v.doc.selection=Rect{x:0.,y:470.,width:216.,height:170.};
                                cx.notify();
                            });
                            frames.push(frame(w,cx,&output,started,"left-edge",&edge,Crop::Window));
                            native::place(w,Bounds::new(position([-20000.,-20000.]),size(px(320.),px(420.))),cx).unwrap();
                            edge.update(cx,|v,cx| {
                                v.doc.selection=Rect{x:0.,y:440.,width:400.,height:200.};
                                cx.notify();
                            });
                            frames.push(frame(w,cx,&output,started,"narrow-toolbar",&edge,Crop::Window));
                            press_key(w,cx,"w");
                            press_key(w,cx,"w");
                            frames.push(frame(w,cx,&output,started,"narrow-style",&edge,Crop::Window));
                            press_key(w,cx,"escape");
                            press_key(w,cx,"escape");
                            dispatch_key("f1",Modifiers::default(),w,cx);
                            frames.push(frame(w,cx,&output,started,"narrow-help",&edge,Crop::Window));
                            dispatch_key("escape",Modifiers::default(),w,cx);
                            native::place(w,Bounds::new(position([-20000.,-20000.]),size(px(900.),px(640.))),cx).unwrap();
                            edge.update(cx,|v,cx| {
                                assert!(!v.closed && !v.help_open);
                                v.selected_area=false;
                                v.doc=Document::new(v.doc.source.clone()).unwrap();
                                cx.notify();
                            });
                            w.refresh();
                            let _=w.draw(cx);
                            let start = image_position(edge.read(cx), [887., 551.], w);
                            let end = image_position(edge.read(cx), [888., 630.], w);
                            w.dispatch_event(
                                MouseDownEvent {
                                    button: MouseButton::Left,
                                    position: start,
                                    click_count: 1,
                                    ..Default::default()
                                }
                                .to_platform_input(),
                                cx,
                            );
                            w.dispatch_event(
                                MouseMoveEvent {
                                    position: end,
                                    pressed_button: Some(MouseButton::Left),
                                    ..Default::default()
                                }
                                .to_platform_input(),
                                cx,
                            );
                            assert_selection(edge.read(cx), narrow);
                            frames.push(frame(
                                w,
                                cx,
                                &output,
                                started,
                                "edge-first-drag",
                                &edge,
                                Crop::Source(edge_roi),
                            ));
                            w.dispatch_event(
                                MouseUpEvent {
                                    button: MouseButton::Left,
                                    position: end,
                                    click_count: 1,
                                    ..Default::default()
                                }
                                .to_platform_input(),
                                cx,
                            );
                            assert!(edge.read(cx).selected_area);
                            assert_selection(edge.read(cx), narrow);
                            frames.push(frame(
                                w,
                                cx,
                                &output,
                                started,
                                "edge-full-toolbar",
                                &edge,
                                Crop::Source(edge_roi),
                            ));
                            edge.update(cx, |v,cx| {
                                v.doc.set_selection(Rect{x:886.,width:2.,..narrow});
                                v.changed(w,cx);
                            });
                            frames.push(frame(w,cx,&output,started,"tiny-history",&edge,Crop::Window));
                            dispatch_key("z", Modifiers{control:cfg!(windows),platform:cfg!(target_os="macos"),..Default::default()}, w,cx);
                            assert_selection(edge.read(cx),narrow);
                            let v = edge.read(cx);
                            let [x,y,width,_]=v.screen_rect(narrow,w);
                            let left=x+width-compact::WIDTH;
                            let center=y-8.-21.;
                            let point=[left+28.,center];
                            click(w,cx,MouseButton::Left,point);
                            assert_eq!(edge.read(cx).tool,Some(Tool::Arrow));
                            hover_at(w,cx,[left+46.,center+10.]);
                            click(w,cx,MouseButton::Left,[left+46.,center+10.]);
                            assert_eq!(edge.read(cx).parameters, Some(Group::Arrow));
                            frames.push(frame(w, cx, &output, started, "toolbar-dropdown", &edge, Crop::Source([0., 0., 900., 640.])));
                            dispatch_key("escape", Modifiers::default(), w, cx);
                            w.refresh();
                            let _ = w.draw(cx);
                            assert!(edge.read(cx).parameters.is_none());
                            click(w,cx,MouseButton::Left,point);
                            assert!(edge.read(cx).tool.is_none());
                            dispatch_key("3", Modifiers::default(), w, cx);
                            assert_eq!(edge.read(cx).tool, Some(Tool::Pen));
                            dispatch_key("escape", Modifiers::default(), w, cx);
                            assert!(!edge.read(cx).closed && edge.read(cx).tool.is_none());
                            assert_selection(edge.read(cx), narrow);
                            assert!(!edge.read(cx).selection_controls.pointer);
                            dispatch_key("i", Modifiers::default(), w, cx);
                        })
                        .unwrap()
                })
                .unwrap();
                cx.update(|_, cx| {
                    edge_window
                        .update(cx, |_, w, cx| {
                            assert!(edge.read(cx).selection_controls.pointer);
                            dispatch_key("f", Modifiers::default(), w, cx);
                        })
                        .unwrap()
                })
                .unwrap();
                cx.update(|_, cx| {
                    edge_window
                        .update(cx, |_, w, cx| {
                            assert!(!edge.read(cx).magnifier_visible());
                            assert!(
                                !ameow_next::screen_tools::Preferences::load(&output)
                                    .unwrap()
                                    .selection_assist
                            );
                            dispatch_key("f1", Modifiers::default(), w, cx);
                        })
                        .unwrap()
                })
                .unwrap();
                cx.update(|_, cx| {
                    edge_window
                        .update(cx, |_, w, cx| {
                            assert!(edge.read(cx).help_open);
                            assert!(!edge.read(cx).selection_controls.help);
                            frames.push(frame(
                                w,
                                cx,
                                &output,
                                started,
                                "shortcut-help",
                                &edge,
                                Crop::Source([0., 0., 900., 640.]),
                            ));
                            dispatch_key("escape", Modifiers::default(), w, cx);
                            assert!(!edge.read(cx).help_open);
                            dispatch_key("f", Modifiers::default(), w, cx);
                        })
                        .unwrap()
                })
                .unwrap();
                cx.update(|_, cx| {
                    edge_window
                        .update(cx, |_, w, cx| {
                            assert!(!edge.read(cx).magnifier_visible());
                            let start = image_position(edge.read(cx), [899., 600.], w);
                            let end = image_position(edge.read(cx), [898., 600.], w);
                            w.dispatch_event(
                                MouseDownEvent {
                                    button: MouseButton::Left,
                                    position: start,
                                    click_count: 1,
                                    ..Default::default()
                                }
                                .to_platform_input(),
                                cx,
                            );
                            w.dispatch_event(
                                MouseMoveEvent {
                                    position: end,
                                    pressed_button: Some(MouseButton::Left),
                                    ..Default::default()
                                }
                                .to_platform_input(),
                                cx,
                            );
                            assert!(edge.read(cx).magnifier_visible());
                            edge.update(cx, |v, _| {
                                v.color_copied_at = Some(Instant::now());
                            });
                            frames.push(frame(
                                w,
                                cx,
                                &output,
                                started,
                                "lens-copy-feedback",
                                &edge,
                                Crop::Magnifier,
                            ));
                            assert!(edge.read(cx).doc.selection.width > narrow.width);
                            dispatch_key("escape", Modifiers::default(), w, cx);
                            assert_selection(edge.read(cx), narrow);
                            w.refresh();
                            let _=w.draw(cx);
                            click(w,cx,MouseButton::Left,[823.,522.]);
                            assert!(edge.read(cx).compact.popup.is_some());
                            dispatch_key("down",Modifiers::default(),w,cx);
                            dispatch_key("escape",Modifiers::default(),w,cx);
                            w.refresh();
                            let _=w.draw(cx);
                            click(w,cx,MouseButton::Left,[797.,522.]);
                        })
                        .unwrap()
                })
                .unwrap();
                for _ in 0..30 {
                    if cx.update(|_, cx| edge.read(cx).saved.is_some()).unwrap() {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(15))
                        .await;
                }
                let edge_export = cx.update(|_, cx| edge_window.update(cx, |_, w, cx| {
                    let v = edge.read(cx);
                    let path = v.saved.as_ref().expect("primary Save wrote PNG");
                    let image = image::open(path).unwrap().to_rgba8();
                    let bounds = v.physical_selection();
                    assert_eq!(image.dimensions(), (bounds.width, bounds.height));
                    assert_eq!(image.as_raw(), &v.doc.render().unwrap().rgba);
                    let export = serde_json::json!({"name":path.file_name().unwrap(),"size":image.dimensions()});
                    let _ = w.draw(cx);
                    let [x, y, width, _] = edge.read(cx).screen_rect(narrow, w);
                    let close = position([x + width - 24., y - 28.]);
                    w.dispatch_event(MouseDownEvent { button: MouseButton::Left, position: close, click_count: 1, ..Default::default() }.to_platform_input(), cx);
                    w.dispatch_event(MouseUpEvent { button: MouseButton::Left, position: close, click_count: 1, ..Default::default() }.to_platform_input(), cx);
                    assert!(edge.read(cx).closed, "the close button at the clamped toolbar edge must receive the click");
                    export
                }).unwrap()).unwrap();
                foreground_events.push(foreground("edgeFixtureSettled"));
                sheet(&output, "lens-sheet", &["lens-center", "lens-top-left", "lens-bottom-right", "lens-rgb-relative"], 4);
                sheet(&output, "lens-source-contrast-sheet", &["lens-center", "lens-dark-source"], 2);
                sheet(&output, "normal-switch-sheet", &["normal-candidate-before", "normal-candidate-0", "normal-candidate-1", "normal-candidate-2"], 2);
                sheet(&output, "reduced-switch-sheet", &["reduced-candidate-before", "reduced-candidate-0", "reduced-candidate-1", "reduced-candidate-2"], 2);
                sheet(&output, "expansion-sheet", &["outside-y-drag", "annotated-outside-expand"], 2);
                foreground_events.push(foreground("beforeReceiptAndQuit"));
                std::fs::write(output.join("selection-receipt.json"), serde_json::to_vec_pretty(&serde_json::json!({
                    "source":"generated 900x640 RGBA; no desktop capture",
                    "nativeWindow":"hidden, offscreen; GPUI draw and render_to_image",
                    "newWindowMs":new_ms,
                    "firstRasterCapturedMs":first_rendered_ms,
                    "geometry":geometry,
                    "foregroundDiagnostics":foreground_events,
                    "firstDrawCompletedMs":frames[0]["drawElapsedMs"],
                    "firstInputProcessedMs":input_processed_ms,
                    "overlayCloseCallbacks":closed_count.get(),
                    "tabChoiceSurvivedCumulativeUpdate":true,
                    "crossGroupIsolation":{"oldScreenshotCallbacks":old_count.get(),"newOrdinaryHandlerCallbacks":new_handler_count.get(),"regionCompleteCallbacks":region_count.get()},
                    "timingScope":"fixture start includes GPUI initialization; not production trigger latency",
                    "events":"production pointer_down/move/up and key/modifier callbacks, synthesized messages",
                    "checks":["frozen pixel sample and corner placement","RGB and relative coordinates",
                        "immediate candidate truth during Normal animation","Reduced no interpolation",
                        "click uses current target before animated display settles","manual selection survives later candidates",
                        "X-only and Y-only expansion","drag crossing original and opposite edge",
                        "annotation image coordinates and undo/redo retained","IME and tool priority"],
                    "edgeUi":{"firstManualSelection":[887,551,1,79],"keyboardPreferences":["I","F","F1"],
                        "escapeRestoredSelection":true,"primarySavePng":edge_export,"toolbarCloseClick":true,
                        "copyFeedback":"rendered using fixture state"},
                    "frames":frames,"physicalInput":false,"clipboardWritten":false,
                    "userUX":"NOT VERIFIED","night":night,"platform":std::env::consts::OS
                })).unwrap()).unwrap();
                cx.update(|_, cx| cx.quit()).unwrap();
            }).detach();
        }).unwrap();
        });
        }).detach();
    });
}

fn hover_at(w: &mut Window, cx: &mut App, at: [f32; 2]) {
    w.dispatch_event(
        MouseMoveEvent {
            position: position(at),
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    w.refresh();
    let _ = w.draw(cx);
}
fn dispatch_wheel(w: &mut Window, cx: &mut App, at: [f32; 2]) {
    w.dispatch_event(
        ScrollEvent {
            position: position(at),
            delta: ScrollDelta::Lines(point(0., 3.)),
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    w.refresh();
    let _ = w.draw(cx);
}
pub(super) fn press_key(w: &mut Window, cx: &mut App, key: &'static str) {
    w.dispatch_event(
        KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        }
        .to_platform_input(),
        cx,
    );
    w.refresh();
    let _ = w.draw(cx);
}

async fn compact_proof(
    view: &Entity<CaptureEditor>,
    output: &Path,
    started: Instant,
    frames: &mut Vec<serde_json::Value>,
    cx: &mut AsyncWindowContext,
) {
    let original = cx
        .update(|w, cx| {
            let original = view.update(cx, |v, cx| {
                let doc = v.doc.clone();
                v.reduced = true;
                v.doc.selection = Rect {
                    x: 110.,
                    y: 126.,
                    width: 650.,
                    height: 112.,
                };
                assert!(!v.doc.can_undo() && !v.doc.can_redo());
                assert!(v.uses_compact());
                w.focus(&v.focus, cx);
                cx.notify();
                doc
            });
            frames.push(frame(w, cx, output, started, "compact", view, Crop::Window));
            press_key(w, cx, "q");
            assert_eq!(view.read(cx).tool, Some(Tool::Arrow));
            frames.push(frame(w, cx, output, started, "hot", view, Crop::Window));
            press_key(w, cx, "q");
            assert_eq!(view.read(cx).parameters, Some(Group::Arrow));
            frames.push(frame(w, cx, output, started, "menu", view, Crop::Window));
            let at = |cx: &App, x: f32, y: f32| {
                let r = view.read(cx).sheet.rect;
                [r[0] + x, r[1] + y]
            };
            let pick = |w: &mut Window, cx: &mut App, x: f32, y: f32| {
                click(w, cx, MouseButton::Left, at(cx, x, y))
            };
            let base = view.read(cx).style.width;
            let [sx, sy] = at(cx, 250., 139.);
            w.dispatch_event(
                MouseDownEvent {
                    position: position([sx, sy]),
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            assert!(view.read(cx).scrub.is_some());
            for x in [sx + 6., sx, sx + 9.] {
                w.dispatch_event(
                    MouseMoveEvent {
                        position: position([x, sy]),
                        pressed_button: Some(MouseButton::Left),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            }
            w.dispatch_event(
                MouseUpEvent {
                    position: position([sx + 9., sy]),
                    button: MouseButton::Left,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            assert!(view.read(cx).scrub.is_none());
            assert_eq!(view.read(cx).style.width, base + 3.);
            press_key(w, cx, "left");
            assert_eq!(view.read(cx).style.width, base + 2.);
            for _ in 0..2 {
                press_key(w, cx, "left");
            }
            assert_eq!(view.read(cx).style.width, base);
            press_key(w, cx, "q");
            assert!(view.read(cx).parameters.is_none());
            let [left, top, _, _] = view.read(cx).compact_anchor(Group::Arrow, w).0;
            click(w, cx, MouseButton::Left, [left + 29., top + 21.]);
            assert!(view.read(cx).tool.is_none());
            let corner = [left + 98., top + 32.];
            hover_at(w, cx, corner);
            frames.push(frame(
                w,
                cx,
                output,
                started,
                "hover-corner",
                view,
                Crop::Window,
            ));
            click(w, cx, MouseButton::Left, corner);
            assert_eq!(view.read(cx).parameters, Some(Group::Region));
            frames.push(frame(
                w,
                cx,
                output,
                started,
                "region-style",
                view,
                Crop::Window,
            ));
            pick(w, cx, 145., 57.);
            assert_eq!(view.read(cx).style.shape, Shape::Ellipse);
            pick(w, cx, 173., 92.);
            assert!(view.read(cx).style.fill);
            frames.push(frame(w, cx, output, started, "ellipse", view, Crop::Window));
            pick(w, cx, 95., 57.);
            assert_eq!(view.read(cx).style.shape, Shape::Rectangle);
            pick(w, cx, 245., 92.);
            assert_eq!(view.read(cx).region, Tool::RegionFill);
            frames.push(frame(w, cx, output, started, "fill", view, Crop::Window));
            pick(w, cx, 103., 92.);
            assert_eq!(view.read(cx).region, Tool::RegionOutline);
            frames.push(frame(w, cx, output, started, "outline", view, Crop::Window));
            press_key(w, cx, "r");
            assert_eq!(view.read(cx).parameters, Some(Group::Mosaic));
            frames.push(frame(w, cx, output, started, "mosaic", view, Crop::Window));
            pick(w, cx, 225., 57.);
            assert_eq!(view.read(cx).style.mask, Mask::Stroke);
            frames.push(frame(
                w,
                cx,
                output,
                started,
                "mask-brush",
                view,
                Crop::Window,
            ));
            pick(w, cx, 225., 92.);
            assert_eq!(view.read(cx).style.filter, Filter::Blur);
            frames.push(frame(w, cx, output, started, "blur", view, Crop::Window));
            press_key(w, cx, "r");
            assert!(view.read(cx).parameters.is_none());
            press_key(w, cx, "e");
            assert!(view.read(cx).parameters.is_none());
            assert_eq!(view.read(cx).tool, Some(Tool::Pen));
            click(w, cx, MouseButton::Right, [left + 132., top + 21.]);
            assert_eq!(view.read(cx).parameters, Some(Group::Pen));
            for (tool, name, x) in [
                (Tool::Pen, "pen-style", 103.),
                (Tool::Highlight, "highlight", 173.),
                (Tool::Pen, "pen-reset", 103.),
            ] {
                pick(w, cx, x, 57.);
                assert_eq!(view.read(cx).pen, tool);
                frames.push(frame(w, cx, output, started, name, view, Crop::Window));
            }
            pick(w, cx, 245., 57.);
            assert!(view.read(cx).style.soft);
            frames.push(frame(w, cx, output, started, "soft", view, Crop::Window));
            press_key(w, cx, "a");
            assert_eq!(view.read(cx).parameters, Some(Group::Text));
            frames.push(frame(
                w,
                cx,
                output,
                started,
                "text-style",
                view,
                Crop::Window,
            ));
            pick(w, cx, 110., 57.);
            assert!(view.read(cx).compact.fonts);
            frames.push(frame(
                w,
                cx,
                output,
                started,
                "font-choices",
                view,
                Crop::Window,
            ));
            pick(w, cx, 145., 125.);
            assert_eq!(view.read(cx).style.font_family, properties::FONTS[1]);
            pick(w, cx, 123., 92.);
            pick(w, cx, 160., 92.);
            for x in [173., 245.] {
                pick(w, cx, x, 174.);
                pick(w, cx, 238., 209.);
            }
            pick(w, cx, 109., 244.);
            frames.push(frame(
                w,
                cx,
                output,
                started,
                "decorated",
                view,
                Crop::Window,
            ));
            let style = &view.read(cx).style;
            assert!(
                style.italic
                    && style.underline
                    && style.background.is_some()
                    && style.outline.is_some(),
                "{style:?}"
            );
            press_key(w, cx, "s");
            frames.push(frame(
                w,
                cx,
                output,
                started,
                "number-style",
                view,
                Crop::Window,
            ));
            pick(w, cx, 225., 57.);
            pick(w, cx, 225., 92.);
            let [x, y] = at(cx, 250., 162.);
            w.dispatch_event(
                MouseDownEvent {
                    position: position([x, y]),
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            w.dispatch_event(
                MouseUpEvent {
                    position: position([x + 3., y]),
                    button: MouseButton::Left,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            frames.push(frame(w, cx, output, started, "letters", view, Crop::Window));
            let style = &view.read(cx).style;
            assert!(
                style.letters && style.hollow && style.start == 2,
                "{style:?}"
            );
            press_key(w, cx, "e");
            press_key(w, cx, "escape");
            assert_eq!(view.read(cx).tool, Some(Tool::Pen));
            press_key(w, cx, "escape");
            view.update(cx, |v, cx| {
                v.doc.selection.height = 296.;
                cx.notify();
            });
            w.refresh();
            let _ = w.draw(cx);
            original
        })
        .unwrap();
    let mut timings = Vec::new();
    for (name, x) in [
        ("arrow-tip", 247.),
        ("mask-tip", 401.),
        ("tip", 639.),
        ("save-tip", 670.),
        ("record-tip", 562.),
    ] {
        let at = Instant::now();
        cx.update(|w, cx| hover_at(w, cx, [x, 451.])).unwrap();
        cx.background_executor()
            .timer(Duration::from_millis(320))
            .await;
        let early = cx
            .update(|w, cx| {
                let ms = at.elapsed().as_millis();
                if ms < 500 {
                    assert!(!view.read(cx).compact.tip_visible());
                }
                if name == "tip" {
                    frames.push(frame(
                        w,
                        cx,
                        output,
                        started,
                        "tip-before",
                        view,
                        Crop::Window,
                    ));
                }
                ms
            })
            .unwrap();
        cx.background_executor()
            .timer(Duration::from_millis(220))
            .await;
        let late = cx
            .update(|w, cx| {
                let ms = at.elapsed().as_millis();
                assert!(
                    view.read(cx).compact.tip_visible(),
                    "tooltip missing for {name}"
                );
                frames.push(frame(w, cx, output, started, name, view, Crop::Window));
                hover_at(w, cx, [745., 570.]);
                assert!(!view.read(cx).compact.tip_visible());
                ms
            })
            .unwrap();
        timings.push(serde_json::json!({"item":name,"earlyMs":early,"shownByMs":late}));
    }
    let received = Rc::new(std::cell::Cell::new(None));
    let sink = received.clone();
    let (closed, handler) = cx
        .update(|w, cx| {
            let (closed, handler) = view.update(cx, |v, _| {
                let handler = v.recording_handler.replace(Rc::new(move |r, _| {
                    sink.set(r);
                    Ok(())
                }));
                (v.overlay_closed.take(), handler)
            });
            press_key(w, cx, "q");
            view.update(cx, |v, cx| {
                down(v, [205., 330.], w, cx);
                move_to(v, [450., 216.], true, w, cx);
            });
            frames.push(frame(w, cx, output, started, "draw", view, Crop::Window));
            view.update(cx, |v, cx| up(v, [450., 216.], w, cx));
            frames.push(frame(w, cx, output, started, "history", view, Crop::Window));
            assert_eq!(view.read(cx).doc.objects.len(), 1);
            let initial = view.read(cx).style.width;
            for _ in 0..3 {
                dispatch_wheel(w, cx, [355., 278.]);
            }
            assert_eq!(view.read(cx).doc.objects[0].style.width, initial + 3.);
            assert!(view.read(cx).wheel.patch.is_some());
            frames.push(frame(w, cx, output, started, "wheel", view, Crop::Window));
            press_key(w, cx, "q");
            dispatch_wheel(w, cx, [200., 500.]);
            assert_eq!(
                view.read(cx).style.width,
                initial + 3.,
                "wheel must not leak through properties"
            );
            dispatch_wheel(w, cx, [355., 278.]);
            assert_eq!(view.read(cx).style.width, initial + 4.);
            frames.push(frame(
                w,
                cx,
                output,
                started,
                "wheel-panel",
                view,
                Crop::Window,
            ));
            press_key(w, cx, "escape");
            view.update(cx, |v, cx| {
                v.action(Action::Undo, w, cx);
                assert_eq!(v.doc.objects[0].style.width, initial + 3.);
                v.action(Action::Undo, w, cx);
                assert_eq!(v.doc.objects[0].style.width, initial);
                v.selected = Some(v.doc.objects[0].id);
                v.style = v.doc.objects[0].style.clone();
            });
            let _ = w.draw(cx);
            click(w, cx, MouseButton::Middle, [667., 153.]);
            assert!(view.read(cx).pin.is_none());
            click(w, cx, MouseButton::Left, [667., 153.]);
            assert!(view.read(cx).doc.objects.is_empty());
            frames.push(frame(w, cx, output, started, "redo", view, Crop::Window));
            click(w, cx, MouseButton::Left, [697., 153.]);
            assert_eq!(view.read(cx).doc.objects.len(), 1);
            press_key(w, cx, "escape");
            click(w, cx, MouseButton::Left, [205., 330.]);
            assert!(view.read(cx).selected.is_some());
            click(w, cx, MouseButton::Left, [696., 451.]);
            assert!(view.read(cx).compact.popup.is_some());
            press_key(w, cx, "down");
            frames.push(frame(w, cx, output, started, "save", view, Crop::Window));
            press_key(w, cx, "escape");
            assert!(view.read(cx).compact.popup.is_none() && !view.read(cx).closed);
            click(w, cx, MouseButton::Left, [696., 451.]);
            click(w, cx, MouseButton::Left, [860., 590.]);
            assert!(
                view.read(cx).drag.is_none()
                    && view.read(cx).selected.is_some()
                    && !view.read(cx).busy
                    && view.read(cx).compact.popup.is_none()
            );
            click(w, cx, MouseButton::Left, [733., 153.]);
            assert!(view.read(cx).doc.objects.is_empty());
            click(w, cx, MouseButton::Left, [667., 153.]);
            let pixels = view.read(cx).render_pixels(false).unwrap();
            assert_eq!(view.read(cx).doc.objects.len(), 1);
            click(w, cx, MouseButton::Left, [562., 451.]);
            assert!(received.get().is_none());
            frames.push(frame(
                w,
                cx,
                output,
                started,
                "record-confirm",
                view,
                Crop::Window,
            ));
            press_key(w, cx, "escape");
            assert!(received.get().is_none() && view.read(cx).compact.popup.is_none());
            click(w, cx, MouseButton::Left, [562., 451.]);
            click(
                w,
                cx,
                MouseButton::Left,
                [645., if view.read(cx).night { 550. } else { 532. }],
            );
            assert_eq!(
                received.get(),
                Some(PixelRect {
                    x: -790,
                    y: 126,
                    width: 650,
                    height: 296
                })
            );
            assert_eq!(view.read(cx).render_pixels(false).unwrap(), pixels);
            (closed, handler)
        })
        .unwrap();
    let region = received.get().unwrap();
    let (language, night) = cx
        .update(|_, cx| {
            let v = view.read(cx);
            (v.language, v.night)
        })
        .unwrap();
    crate::recording_window::fixture::capture_region(output, region, language, night, cx).await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.doc = original;
            v.overlay_closed = closed;
            v.recording_handler = handler;
            v.tool = None;
            v.selected = None;
            v.compact = Default::default();
            v.changed(w, cx);
        });
    })
    .unwrap();
    std::fs::write(output.join("compact-receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({"hover":timings,"region":[region.x,region.y,region.width,region.height],"configurationOnly":true,"simulatedPointer":true,"nudge":[1,10],"onePixelManual":true,"offCenterHandle":true,"wheelBurstUndo":true,"panelScrollIsolated":true,"scrubAndStep":true,"maskToggle":true,"softPen":true,"ellipseAndFill":true,"textDecorations":true,"hollowLetters":true,"microphoneOrScreenStarted":false,"source":"GPUI hidden generated image, dispatched window events"})).unwrap()).unwrap();
}
