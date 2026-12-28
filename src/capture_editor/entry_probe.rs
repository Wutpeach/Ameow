#[cfg(test)]
use super::{ImageData, render_image};
#[cfg(test)]
use std::time::Instant;

#[cfg(all(feature = "screen-tools-fixture", debug_assertions, windows))]
pub(super) fn run(output: std::path::PathBuf) {
    use super::*;
    use windows::Win32::{Foundation::*, Graphics::Dwm::*, UI::WindowsAndMessaging::*};
    assert!(output.is_absolute() && !output.exists());
    std::fs::create_dir_all(&output).unwrap();
    let initial_foreground = unsafe { GetForegroundWindow() };
    let started = Instant::now();
    let reentry = std::env::args().any(|arg| arg == "--capture-reentry-proof");
    struct Driver;
    impl Render for Driver {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }
    gpui_platform::application().with_assets(crate::Assets).run(move |cx| {
        gpui_component::init(cx);
        tokens::sync_kit_theme(false, cx);
        let mappings = screen_capture::displays().unwrap();
        let left = mappings.iter().map(|m| m.physical.x).min().unwrap();
        let top = mappings.iter().map(|m| m.physical.y).min().unwrap();
        let right = mappings.iter().map(|m| m.physical.x + m.physical.width as i32).max().unwrap();
        let bottom = mappings.iter().map(|m| m.physical.y + m.physical.height as i32).max().unwrap();
        let (width, height) = ((right-left) as u32, (bottom-top) as u32);
        let mut owner = EditorOwner::new(output.clone()).unwrap();
        owner.fixture_hidden = true;
        owner.fixture_show_overlay = !reentry;
        owner.fixture_cloaked_geometry = reentry;
        owner.selection_controls.pointer = false;
        owner.set_entry_trace(started);
        let opened = owner.open_prepared(DesktopSnapshot {
            bounds: PixelRect { x:left, y:top, width, height },
            image: PixelImage::new(width, height, [29, 79, 131, 255].repeat((width*height) as usize)).unwrap(),
        }, CandidateSnapshot::default(), output.clone(), Language::Chinese, false, false, cx);
        cx.spawn(async move |cx| {
        opened.await.unwrap();
        let (created_ms, views) = cx.update(|cx| {
        let created_ms = started.elapsed().as_secs_f64()*1000.;
        let views = owner.windows.borrow().iter().filter_map(|v| v.upgrade()).collect::<Vec<_>>();
        assert!(views.iter().all(|v| Arc::ptr_eq(
            views[0].read(cx).image.as_ref().unwrap(), v.read(cx).image.as_ref().unwrap())),
            "initial display image was not shared across overlays");
        (created_ms, views)
        });
        let handle = cx.open_window(WindowOptions {
            show:false, focus:false,
            window_bounds:Some(WindowBounds::Windowed(Bounds::new(point(px(-30000.),px(-30000.)),size(px(100.),px(100.))))),
            ..Default::default()
        },|_,cx|cx.new(|_|Driver)).await.unwrap();
        handle.update(cx, |_, w, cx| {
            w.spawn(cx, async move |cx| {
                cx.background_executor().timer(Duration::from_millis(20)).await;
                let before = cx.update(|_,cx| views.iter().map(|v| v.read(cx).handle.update(cx, |_,w,_| window_state(w)).unwrap()).collect::<Vec<_>>()).unwrap();
                assert!(before.iter().all(|s| s["popup"]==true && s["thickFrame"]==false));
                let mut samples = Vec::new();
                for _ in 0..120 {
                    cx.background_executor().timer(Duration::from_millis(16)).await;
                    let states = cx.update(|_,cx| views.iter().map(|v| {
                        v.read(cx).handle.update(cx, |_,w,_| window_state(w)).unwrap()
                    }).collect::<Vec<_>>()).unwrap();
                    let shown = states.iter().all(|s| s["visible"]==true && s["cloaked"]==reentry);
                    samples.push(serde_json::json!({"elapsed_ms":started.elapsed().as_secs_f64()*1000.,"windows":states}));
                    if shown { break; }
                }
                let after = samples.last().unwrap()["windows"].as_array().unwrap();
                assert!(after.iter().all(|s| s["visible"]==true && s["cloaked"]==reentry), "normal platform loop never primed prepared overlay");
                for (before, after) in before.iter().zip(after) {
                    assert_eq!(before["outer"],after["outer"]);
                    assert_eq!(before["client"],after["client"]);
                    assert_eq!(after["toolWindow"],true);
                    assert_eq!(after["appWindow"],false);
                }
                let shown_ms = started.elapsed().as_secs_f64()*1000.;
                for frame in 0..3 {
                    cx.update(|_,cx| {
                        views[0].read(cx).handle.update(cx,|_,w,_| {
                            let raster=w.render_to_image().unwrap();
                            assert_eq!(raster.get_pixel(raster.width()/2,raster.height()/3).0,[29,79,131,255],
                                "owned scene does not contain the prepared source pixels");
                            image::imageops::thumbnail(&raster,960,540).save(output.join(format!("owned-scene-{frame}.png"))).unwrap();
                        }).unwrap();
                    }).unwrap();
                    cx.background_executor().timer(Duration::from_millis(16)).await;
                }
                let first = views[0].clone();
                cx.update(|_,cx| {
                    let v=first.read(cx);
                    let bounds=PixelRect { x:v.desktop.x+v.view_rect.x as i32+72,
                        y:v.desktop.y+v.view_rect.y as i32+72,width:360,height:250 };
                    owner.update_candidates(CandidateSnapshot {
                        candidates:vec![screen_capture::CaptureCandidate {
                            bounds,label:"Owned candidate".into(),window_id:None,is_element:false,
                        }],warnings:Vec::new(),
                    },cx);
                }).unwrap();
                let mut gesture = Vec::new();
                for (name, message, buttons, x, y) in [
                    ("candidate", WM_MOUSEMOVE, 0, 120, 120),
                    ("pressed", WM_LBUTTONDOWN, 1, 120, 120),
                    ("dragging", WM_MOUSEMOVE, 1, 300, 240),
                    ("selected", WM_LBUTTONUP, 0, 300, 240),
                ] {
                    cx.update(|_,cx| {
                        let hwnd=first.read(cx).handle.update(cx,|_,w,_|native::hwnd(w).unwrap()).unwrap();
                        unsafe { PostMessageW(Some(hwnd),message,WPARAM(buttons),LPARAM((y << 16) | x)).unwrap(); }
                    }).unwrap();
                    cx.background_executor().timer(Duration::from_millis(35)).await;
                    gesture.push(cx.update(|_,cx| {
                        let v=first.read(cx);
                        let selection=v.doc.selection;
                        let candidate=v.candidate;
                        assert!(candidate.is_some(), "directed pointer missed the owned candidate");
                        v.handle.update(cx,|_,w,_| {
                            let raster=w.render_to_image().unwrap();
                            image::imageops::crop_imm(&raster, 48, 44, 420, 316).to_image()
                                .save(output.join(format!("gesture-{name}.png"))).unwrap();
                            serde_json::json!({"phase":name,"selection":selection,"candidate":candidate,
                                "candidateInterior":raster.get_pixel(100,130).0,
                                "dragInterior":raster.get_pixel(178,150).0})
                        }).unwrap()
                    }).unwrap());
                    if name == "dragging" {
                        cx.update(|_,cx| owner.update_candidates(CandidateSnapshot::default(),cx)).unwrap();
                    }
                }
                let source_color = serde_json::json!([29,79,131,255]);
                assert_eq!(gesture[0]["candidateInterior"],source_color);
                assert_eq!(gesture[1]["candidateInterior"],source_color,"mouse down darkened the candidate before the drag");
                assert_eq!(gesture[2]["dragInterior"],source_color);
                assert_eq!(gesture[3]["dragInterior"],source_color);
                let selection = cx.update(|_,cx| {
                    let v=first.read(cx);
                    assert!(v.selected_area,"first owned HWND drag was lost");
                    v.doc.selection
                }).unwrap();
                let input_ms=started.elapsed().as_secs_f64()*1000.;
                let mut outside_drag = Vec::new();
                for (name, message, buttons, x, y) in [
                    ("outside-down", WM_LBUTTONDOWN, 1, 340, 165),
                    ("outside-out", WM_MOUSEMOVE, 1, 378, 165),
                    ("outside-cross", WM_MOUSEMOVE, 1, 290, 165),
                    ("outside-in", WM_MOUSEMOVE, 1, 238, 165),
                    ("outside-up", WM_LBUTTONUP, 0, 238, 165),
                ] {
                    cx.update(|_,cx| {
                        let hwnd=first.read(cx).handle.update(cx,|_,w,_|native::hwnd(w).unwrap()).unwrap();
                        unsafe { PostMessageW(Some(hwnd),message,WPARAM(buttons),LPARAM((y << 16) | x)).unwrap(); }
                    }).unwrap();
                    cx.background_executor().timer(Duration::from_millis(24)).await;
                    outside_drag.push(cx.update(|_,cx| {
                        let v=first.read(cx);
                        assert_eq!(v.pointer,[x as f32,y as f32],"outside drag event not received");
                        let rect=v.doc.selection;
                        v.handle.update(cx,|_,w,_| {
                            let raster=w.render_to_image().unwrap();
                            image::imageops::crop_imm(&raster, 70, 70, 352, 226).to_image()
                                .save(output.join(format!("gesture-{name}.png"))).unwrap();
                        }).unwrap();
                        serde_json::json!({"phase":name,"pointer":[x,y],"rect":rect})
                    }).unwrap());
                }
                assert_eq!(outside_drag[4]["rect"]["width"],118.);
                cx.update(|_,cx| {
                    first.update(cx,|v,_| {
                        assert!(v.drag.is_none());
                        assert!(v.doc.undo());
                        assert_eq!(v.doc.selection,selection,"outside drag should undo as one step");
                    });
                }).unwrap();
                cx.update(|_,cx| {
                    let hwnd=first.read(cx).handle.update(cx,|_,w,_|native::hwnd(w).unwrap()).unwrap();
                    unsafe {
                        for _ in 0..2 { PostMessageW(Some(hwnd),WM_KEYDOWN,WPARAM(0x1b),LPARAM(0)).unwrap(); }
                    }
                }).unwrap();
                let mut reopened = None;
                for _ in 0..90 {
                    cx.background_executor().timer(Duration::from_millis(1)).await;
                    let opening = cx.update(|_,cx| {
                        if !first.read(cx).closed { return None; }
                        Some(owner.open_prepared(repeat_snapshot(first.read(cx)), CandidateSnapshot::default(),
                            output.clone(), Language::Chinese, false, false, cx))
                    }).unwrap();
                    if let Some(opening) = opening {
                        opening.await.unwrap();
                        reopened = Some(cx.update(|_, cx| {
                            let reopened = owner.windows.borrow().iter().filter_map(|v|v.upgrade()).collect::<Vec<_>>();
                            assert_eq!(reopened.len(), views.len());
                            assert!(reopened.iter().all(|v| !views.contains(v)));
                            #[cfg(feature = "notes-fixture")]
                            owner.exit_fixture_discard(cx);
                            reopened.len()
                        }).unwrap());
                    }
                    if reopened.is_some() { break; }
                }
                let reopened = reopened.expect("owned Esc did not close selection before re-entry");
                let selected_region = Rc::new(RefCell::new(None));
                let (region_owner, opened) = cx.update(|_,cx| {
                    let mut region_owner = EditorOwner::new(output.join("region-proof")).unwrap();
                    region_owner.fixture_hidden = true;
                    region_owner.fixture_show_overlay = !reentry;
                    region_owner.fixture_cloaked_geometry = reentry;
                    let selected = selected_region.clone();
                    let opened = region_owner.select_region_prepared(
                        repeat_snapshot(first.read(cx)), CandidateSnapshot::default(), Language::Chinese,
                        false, Box::new(move |rect,_| *selected.borrow_mut()=Some(rect)), cx,
                    );
                    (region_owner, opened)
                }).unwrap();
                opened.await.unwrap();
                let region = region_owner.windows.borrow()[0].upgrade().unwrap();
                let mut region_ready = false;
                for _ in 0..90 {
                    cx.background_executor().timer(Duration::from_millis(16)).await;
                    region_ready = cx.update(|_,cx| {
                        region.read(cx).handle.update(cx, |_,w,_| window_state(w)["visible"]==true).unwrap()
                    }).unwrap();
                    if region_ready { break; }
                }
                assert!(region_ready,"owned recording region overlay did not prime");
                let region_expected = cx.update(|_,cx| {
                    let v=region.read(cx);
                    let expected = PixelRect { x:v.desktop.x+v.view_rect.x as i32+120,
                        y:v.desktop.y+v.view_rect.y as i32+120,width:180,height:120 };
                    let hwnd=v.handle.update(cx,|_,w,_|native::hwnd(w).unwrap()).unwrap();
                    unsafe {
                        PostMessageW(Some(hwnd),WM_LBUTTONDOWN,WPARAM(1),LPARAM((120 << 16) | 120)).unwrap();
                        PostMessageW(Some(hwnd),WM_MOUSEMOVE,WPARAM(1),LPARAM((240 << 16) | 300)).unwrap();
                        PostMessageW(Some(hwnd),WM_LBUTTONUP,WPARAM(0),LPARAM((240 << 16) | 300)).unwrap();
                        PostMessageW(Some(hwnd),WM_KEYDOWN,WPARAM(0x0d),LPARAM(0)).unwrap();
                    }
                    expected
                }).unwrap();
                for _ in 0..90 {
                    if selected_region.borrow().is_some() { break; }
                    cx.background_executor().timer(Duration::from_millis(10)).await;
                }
                assert_eq!(*selected_region.borrow(),Some(Some(region_expected)));
                let (pins, opened) = cx.update(|_,cx| {
                    let mut pins = EditorOwner::new(output.join("pin-proof")).unwrap();
                    pins.fixture_hidden = true;
                    pins.selection_controls.pointer = false;
                    let opened = pins.open_prepared(repeat_snapshot(first.read(cx)),CandidateSnapshot::default(),output.clone(),Language::Chinese,
                        false,true,cx);
                    (pins, opened)
                }).unwrap();
                opened.await.unwrap();
                let pin = pins.windows.borrow()[0].upgrade().unwrap();
                // Exercise conversion after the actual overlay frame is installed.
                for _ in 0..90 {
                    if cx.update(|_,cx|pin.read(cx).handle.update(cx,|_,w,_|window_state(w)["thickFrame"]==false && window_state(w)["cloaked"]==true).unwrap()).unwrap(){break;}
                    cx.background_executor().timer(Duration::from_millis(10)).await;
                }
                let before_pin=cx.update(|_,cx| {
                    pin.read(cx).handle.update(cx,|_,w,cx| {
                        let before=window_state(w);
                        assert_eq!(before["visible"],false);
                        assert_eq!(before["cloaked"],true);
                        assert_eq!(before["thickFrame"],false);
                        pin.update(cx,|v,cx| {
                            v.doc.set_selection(Rect { x:40.,y:40.,width:240.,height:180. });
                            v.selected_area=true;
                            v.action(Action::Pin,w,cx);
                            assert!(v.pin.is_some());
                        });
                        before
                    }).unwrap()
                }).unwrap();
                cx.background_executor().timer(Duration::from_millis(80)).await;
                let pin_state=cx.update(|_,cx|pin.read(cx).handle.update(cx,|_,w,_| {
                    assert_eq!(native::pin_bounds(w).size,w.viewport_size());
                    window_state(w)
                }).unwrap()).unwrap();
                assert_eq!(pin_state["visible"],false);
                assert_eq!(pin_state["client"],serde_json::json!([0,0,240,180]));
                for i in 0..2 {assert_eq!(pin_state["outer"][i].as_i64().unwrap(),before_pin["outer"][i].as_i64().unwrap()+40);}
                assert_eq!(pin_state["popup"],true);
                assert_eq!(pin_state["thickFrame"],false);
                assert_eq!(pin_state["toolWindow"],true);
                assert_eq!(pin_state["appWindow"],false);
                let final_foreground = unsafe{GetForegroundWindow()};
                let foreground_same = initial_foreground == final_foreground;
                let mut foreground_pid = 0;
                unsafe{GetWindowThreadProcessId(final_foreground,Some(&mut foreground_pid));}
                let foreground = serde_json::json!({"initialHwnd":initial_foreground.0 as usize,"finalHwnd":final_foreground.0 as usize,"finalPid":foreground_pid,"fixturePid":std::process::id(),"same":foreground_same});
                std::fs::write(output.join("foreground.json"),serde_json::to_vec_pretty(&foreground).unwrap()).unwrap();
                assert_ne!(foreground_pid, std::process::id(), "fixture owns system foreground");
                std::fs::write(output.join("receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({
                    "source":"generated full virtual-desktop-sized pixels; display metadata only",
                    "scope":if reentry { "AsyncApp update -> production open_prepared/open_document at real monitor coordinates; shown but DWM-cloaked throughout, no focus or private capture; not visible end-to-end latency" } else { "AsyncApp update -> production open_prepared/open_document; native show offscreen without focus; not visible DWM frames" },
                    "created_ms":created_ms,"all_native_shown_observed_ms":shown_ms,"owned_input_observed_ms":input_ms,
                    "initial":before,"native_samples":samples,"first_message_drag_selection":selection,
                    "shared_initial_image":true,"before_pin":before_pin,"converted_pin_window":pin_state,"gesture":gesture,"outside_drag":outside_drag,
                    "esc_closed":true,"reopened_overlays":reopened,"recording_region":region_expected,
                    "foreground_same_at_end":foreground_same,"foreground":foreground,"physical_input":false,"private_desktop_capture":false,"async_app_borrow":true,"real_geometry_cloaked":reentry
                })).unwrap()).unwrap();
                cx.update(|_,cx|cx.quit()).unwrap();
            }).detach();
        }).unwrap();
        }).detach();
    });

    fn repeat_snapshot(original: &CaptureEditor) -> DesktopSnapshot {
        DesktopSnapshot {
            bounds: original.desktop,
            image: PixelImage::new(
                original.doc.source.width,
                original.doc.source.height,
                original.doc.source.rgba.clone(),
            )
            .unwrap(),
        }
    }

    fn window_state(window: &Window) -> serde_json::Value {
        let hwnd = super::native::hwnd(window).unwrap();
        let mut outer = RECT::default();
        let mut client = RECT::default();
        let mut cloaked = 0u32;
        unsafe {
            GetWindowRect(hwnd, &mut outer).unwrap();
            GetClientRect(hwnd, &mut client).unwrap();
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                &mut cloaked as *mut _ as *mut _,
                std::mem::size_of_val(&cloaked) as u32,
            )
            .unwrap();
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let extended = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            serde_json::json!({"visible":IsWindowVisible(hwnd).as_bool(),"cloaked":cloaked!=0,
                "outer":[outer.left,outer.top,outer.right,outer.bottom],"client":[client.left,client.top,client.right,client.bottom],
                "popup":style&WS_POPUP.0!=0,"thickFrame":style&WS_THICKFRAME.0!=0,
                "toolWindow":extended&WS_EX_TOOLWINDOW.0!=0,"appWindow":extended&WS_EX_APPWINDOW.0!=0,
                "transitionReadback":"set-only DWM attribute; production prepare checks setter HRESULT"})
        }
    }
}

#[cfg(all(feature = "screen-tools-fixture", debug_assertions, not(windows)))]
pub(super) fn run(_: std::path::PathBuf) {
    panic!("Windows overlay proof only");
}

#[test]
fn display_conversion_preserves_channels_alpha_and_source() {
    let source = ImageData {
        width: 3,
        height: 1,
        rgba: vec![0, 1, 255, 0, 15, 88, 17, 127, 254, 81, 5, 255],
    };
    let image = render_image(source.clone());
    assert_eq!(
        image.as_bytes(0).unwrap(),
        [255, 1, 0, 0, 17, 88, 15, 127, 5, 81, 254, 255]
    );
    assert_eq!(
        source.rgba,
        [0, 1, 255, 0, 15, 88, 17, 127, 254, 81, 5, 255]
    );
}

#[test]
#[ignore = "Generated pixels only; set AMEOW_CAPTURE_ENTRY_PROBE_OUTPUT to an absolute JSON path"]
fn display_conversion_paired() {
    let output = std::path::PathBuf::from(
        std::env::var_os("AMEOW_CAPTURE_ENTRY_PROBE_OUTPUT").expect("absolute output path"),
    );
    assert!(output.is_absolute() && !output.exists());
    let mut runs = Vec::new();
    for [width, height] in [[1920, 1080], [3840, 2160]] {
        let source = ImageData {
            width,
            height,
            rgba: [21, 81, 169, 255].repeat((width * height) as usize),
        };
        for pair in 0..6 {
            for alternate in [false, true] {
                let started = Instant::now();
                let image = if alternate {
                    render_image(source.clone())
                } else {
                    let mut image = source.clone();
                    for pixel in image.rgba.chunks_exact_mut(4) {
                        pixel.swap(0, 2);
                    }
                    super::render_bgra(image)
                };
                let elapsed = started.elapsed().as_secs_f64() * 1000.;
                let bytes = image.as_bytes(0).unwrap();
                assert_eq!(bytes.len(), source.rgba.len());
                assert!(bytes.chunks_exact(4).all(|p| p == [169, 81, 21, 255]));
                runs.push(serde_json::json!({
                    "width":width,"height":height,"pair":pair,"alternate":alternate,
                    "clone_and_conversion_ms":elapsed,"exact_pixels":true
                }));
            }
        }
    }
    std::fs::write(output, serde_json::to_vec_pretty(&serde_json::json!({
        "scope":"Generated RGBA clone + display BGRA conversion; debug profile; not capture or first frame",
        "runs":runs,"errors":0
    })).unwrap()).unwrap();
}
