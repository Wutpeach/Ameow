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
        cx.spawn(async move |cx| { cx.update(|cx| {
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
        owner.open_prepared(DesktopSnapshot {
            bounds: PixelRect { x:left, y:top, width, height },
            image: PixelImage::new(width, height, [29, 79, 131, 255].repeat((width*height) as usize)).unwrap(),
        }, CandidateSnapshot::default(), output.clone(), Language::Chinese, false, false, true, cx).unwrap();
        let created_ms = started.elapsed().as_secs_f64()*1000.;
        let views = owner.windows.iter().filter_map(|v| v.upgrade()).collect::<Vec<_>>();
        assert!(views.iter().all(|v| Arc::ptr_eq(
            views[0].read(cx).image.as_ref().unwrap(), v.read(cx).image.as_ref().unwrap())),
            "initial display image was not shared across overlays");
        let handle = cx.open_window(WindowOptions {
            show:false, focus:false,
            window_bounds:Some(WindowBounds::Windowed(Bounds::new(point(px(-30000.),px(-30000.)),size(px(100.),px(100.))))),
            ..Default::default()
        },|_,cx|cx.new(|_|Driver)).unwrap();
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
                    let hwnd=first.read(cx).handle.update(cx,|_,w,_|native::hwnd(w).unwrap()).unwrap();
                    unsafe {
                        PostMessageW(Some(hwnd),WM_LBUTTONDOWN,WPARAM(1),LPARAM((120 << 16) | 120)).unwrap();
                        PostMessageW(Some(hwnd),WM_MOUSEMOVE,WPARAM(1),LPARAM((240 << 16) | 300)).unwrap();
                        PostMessageW(Some(hwnd),WM_LBUTTONUP,WPARAM(0),LPARAM((240 << 16) | 300)).unwrap();
                    }
                }).unwrap();
                cx.background_executor().timer(Duration::from_millis(60)).await;
                let selection = cx.update(|_,cx| {
                    let v=first.read(cx);
                    assert!(v.selected_area,"first owned HWND drag was lost");
                    v.doc.selection
                }).unwrap();
                let input_ms=started.elapsed().as_secs_f64()*1000.;
                cx.update(|_,cx| {
                    let hwnd=first.read(cx).handle.update(cx,|_,w,_|native::hwnd(w).unwrap()).unwrap();
                    unsafe {
                        for _ in 0..2 { PostMessageW(Some(hwnd),WM_KEYDOWN,WPARAM(0x1b),LPARAM(0)).unwrap(); }
                    }
                }).unwrap();
                cx.background_executor().timer(Duration::from_millis(60)).await;
                cx.update(|_,cx| { assert!(first.read(cx).closed,"owned Esc did not close selection"); }).unwrap();
                let pin = cx.update(|_,cx| {
                    let mut pins = EditorOwner::new(output.join("pin-proof")).unwrap();
                    pins.fixture_hidden = true;
                    pins.selection_controls.pointer = false;
                    let original = first.read(cx);
                    let snapshot = DesktopSnapshot { bounds: original.desktop, image: PixelImage::new(
                        original.doc.source.width,original.doc.source.height,original.doc.source.rgba.clone()).unwrap() };
                    pins.open_prepared(snapshot,CandidateSnapshot::default(),output.clone(),Language::Chinese,
                        false,true,true,cx).unwrap();
                    let pin=pins.windows[0].upgrade().unwrap();
                    pin.read(cx).handle.update(cx,|_,w,cx| {
                        assert_eq!(window_state(w)["visible"],false);
                        pin.update(cx,|v,cx| {
                            v.doc.set_selection(Rect { x:40.,y:40.,width:240.,height:180. });
                            v.selected_area=true;
                            v.action(Action::Pin,w,cx);
                            assert!(v.pin.is_some());
                        });
                    }).unwrap();
                    pin
                }).unwrap();
                cx.background_executor().timer(Duration::from_millis(80)).await;
                let pin_state=cx.update(|_,cx|pin.read(cx).handle.update(cx,|_,w,_| {
                    assert!(w.is_resizable());
                    window_state(w)
                }).unwrap()).unwrap();
                assert_eq!(pin_state["visible"],false);
                assert_eq!(pin_state["popup"],false);
                assert_eq!(pin_state["thickFrame"],true);
                assert_eq!(pin_state["toolWindow"],false);
                assert_eq!(pin_state["appWindow"],true);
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
                    "shared_initial_image":true,"converted_pin_window":pin_state,
                    "esc_closed":true,"foreground_same_at_end":foreground_same,"foreground":foreground,"physical_input":false,"private_desktop_capture":false,"async_app_borrow":true,"real_geometry_cloaked":reentry
                })).unwrap()).unwrap();
                cx.update(|_,cx|cx.quit()).unwrap();
            }).detach();
        }).unwrap();
        }); }).detach();
    });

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
