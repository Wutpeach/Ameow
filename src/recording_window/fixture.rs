use super::*;

#[cfg(feature = "notes-fixture")]
pub(crate) fn exit_open(
    root: PathBuf,
    output: PathBuf,
    cx: &mut App,
) -> (WindowHandle<RecordingWindow>, Entity<RecordingWindow>) {
    let handle = cx
        .open_window(
            WindowOptions {
                show: false,
                focus: false,
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(-20000.), px(-20000.)),
                    size(px(540.), px(480.)),
                ))),
                ..Default::default()
            },
            |w, cx| {
                cx.new(|cx| {
                    let mut view = RecordingWindow::new(
                        root,
                        output,
                        Language::Chinese,
                        false,
                        String::new(),
                        false,
                        w,
                        cx,
                    );
                    view.fixture_quiet = true;
                    view
                })
            },
        )
        .unwrap();
    (handle, handle.entity(cx).unwrap())
}
#[cfg(feature = "notes-fixture")]
pub(crate) fn exit_start(view: &Entity<RecordingWindow>, window: u64, cx: &mut App) {
    view.update(cx, |v, cx| {
        v.target = Some(RecordingTarget::Window(window));
        v.audio = false;
        v.start(cx);
    });
}
#[cfg(feature = "notes-fixture")]
pub(crate) fn exit_source(
    view: &Entity<RecordingWindow>,
    source: RecordedSource,
    runtime: MediaRuntime,
    cx: &mut App,
) {
    view.update(cx, |v, cx| {
        v.runtime = Some(runtime);
        v.show_source(source, None, cx);
    });
}
#[cfg(feature = "notes-fixture")]
pub(crate) fn exit_state(view: &Entity<RecordingWindow>, cx: &App) -> serde_json::Value {
    let v = view.read(cx);
    serde_json::json!({"active":v.active(),"busy":v.busy(),"exiting":v.exiting,
        "picker":v.picker_pending,"exportStarting":v.export_start!=ExportStart::Idle,"exporting":v.exporting(),
        "selectionFailed":v.selection_failed,"notice":v.notice,"source":v.source.as_ref().map(|s|s.path.clone()),
        "native":v.session.as_ref().map(|s|format!("{:?}",s.snapshot().phase))})
}
#[cfg(feature = "notes-fixture")]
pub(crate) fn exit_fail_selection(view: &Entity<RecordingWindow>, missing: PathBuf, cx: &mut App) {
    view.update(cx, |v, cx| {
        v.source.as_mut().unwrap().recovery_directory = missing;
        v.save_selection(cx);
    });
}
#[cfg(feature = "notes-fixture")]
pub(crate) fn exit_retry_selection(view: &Entity<RecordingWindow>, cx: &mut App) {
    view.update(cx, |v, cx| {
        v.selection_failed = false;
        v.notice = None;
        v.persist_next_selection(cx);
    });
}
#[cfg(feature = "notes-fixture")]
pub(crate) fn exit_picker_begin(view: &Entity<RecordingWindow>, cx: &mut App) {
    view.update(cx, |v, cx| assert!(v.begin_save_picker(cx)));
}
#[cfg(all(test, feature = "notes-fixture"))]
pub(crate) fn exit_picker_fail(view: &Entity<RecordingWindow>, cx: &mut App) {
    view.update(cx, |v, cx| v.finish_save_picker(Err("picker failed".into()), cx));
}
#[cfg(feature = "notes-fixture")]
pub(crate) fn exit_picker_complete(
    view: &Entity<RecordingWindow>,
    path: Option<PathBuf>,
    cx: &mut App,
) {
    view.update(cx, |v, cx| v.finish_save_picker(Ok(path), cx));
}
#[cfg(feature = "notes-fixture")]
pub(crate) fn exit_export(view: &Entity<RecordingWindow>, path: PathBuf, cx: &mut App) {
    view.update(cx, |v, cx| v.export_to(path, cx));
}

#[cfg(windows)]
fn assert_passive() {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut owner = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut owner));
    }
    assert_ne!(
        owner,
        std::process::id(),
        "the hidden recording fixture became foreground"
    );
}

async fn tick(cx: &mut AsyncWindowContext) {
    cx.background_executor()
        .timer(Duration::from_millis(60))
        .await;
    cx.update(|w, cx| {
        #[cfg(windows)]
        assert_passive();
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
}
fn pointer(w: &mut Window, cx: &mut App, from: Point<Pixels>, to: Point<Pixels>) {
    w.dispatch_event(
        MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    w.dispatch_event(
        MouseMoveEvent {
            position: to,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    w.dispatch_event(
        MouseUpEvent {
            button: MouseButton::Left,
            position: to,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
}
fn raster(w: &mut Window, cx: &mut App, output: &std::path::Path, name: &str) {
    w.refresh();
    let _ = w.draw(cx);
    let pixels = w.render_to_image().expect("native recording raster");
    assert!(pixels.width() >= 360 && pixels.height() >= 120);
    pixels.save(output.join(format!("{name}.png"))).unwrap();
}
async fn saved(view: &Entity<RecordingWindow>, cx: &mut AsyncWindowContext) {
    for _ in 0..80 {
        tick(cx).await;
        if cx
            .update(|_, cx| {
                let v = view.read(cx);
                v.selection_save.is_none() && v.selection_next.is_none()
            })
            .unwrap()
        {
            return;
        }
    }
    panic!("recording selection did not settle");
}

async fn media(
    view: &Entity<RecordingWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
    recovery: PathBuf,
    cache: PathBuf,
) -> serde_json::Value {
    let preview_state = output.join("source-preview-state");
    let (runtime, source) = cx
        .background_executor()
        .spawn(async move {
            let recovery = std::fs::canonicalize(recovery).unwrap();
            let entry = recording::recoverable_sources(recovery.parent().unwrap())
                .unwrap()
                .into_iter()
                .find(|entry| entry.recovery_directory == recovery)
                .expect("recoverable recording source");
            let runtime = MediaRuntime::prepare(cache).expect("trusted media subset");
            let mut source = entry.source.expect("finalized recorded source");
            std::fs::create_dir_all(&preview_state).unwrap();
            for file in ["tracks.json", "pointer.jsonl", "session.json"] {
                let input = source.recovery_directory.join(file);
                if input.exists() {
                    std::fs::copy(input, preview_state.join(file)).unwrap();
                }
            }
            source.recovery_directory = preview_state;
            (runtime, source)
        })
        .await;
    let duration = source.duration;
    let range = TimeRange {
        start: duration.mul_f64(0.2),
        end: duration.mul_f64(0.8),
    };
    let source_path = source.path.clone();
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.cancel_exit(cx);
            v.runtime = Some(runtime);
            v.show_source(source, None, cx);
            v.compact = false;
            if let Some(previous) = v.frame.take() {
                let _ = w.drop_image(previous);
            }
            v.range = v.source.as_ref().map(RecordedSource::full_range);
            v.gif = false;
            v.position = Duration::ZERO;
            v.output = output.join("exports");
            v.start_playback(cx);
            w.resize(size(px(780.), px(580.)));
        })
    })
    .unwrap();
    for _ in 0..100 {
        tick(cx).await;
        if cx
            .update(|_, cx| view.read(cx).position > Duration::from_millis(120))
            .unwrap()
        {
            break;
        }
    }
    cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            assert!(
                v.position > Duration::from_millis(120),
                "preview did not advance: {:?}",
                v.notice
            );
            v.pause_playback(cx);
            v.range = Some(range);
            v.position = (range.start + Duration::from_millis(500))
                .min(range.end.saturating_sub(Duration::from_millis(1)));
            v.frame_requested = None;
            v.save_selection(cx);
        })
    })
    .unwrap();
    saved(view, cx).await;
    for _ in 0..100 {
        tick(cx).await;
        if cx
            .update(|_, cx| {
                let v = view.read(cx);
                v.audio_wait.is_none()
                    && !v.frame_busy
                    && v.frame.is_some()
                    && v.frame_requested == Some(v.position)
            })
            .unwrap()
        {
            break;
        }
    }
    cx.update(|w, cx| {
        let state = view.read(cx);
        assert!(
            state.frame.is_some()
                && !state.frame_busy
                && state.frame_requested == Some(state.position)
        );
        raster(w, cx, output, "preview-recorded-source");
    })
    .unwrap();
    let mut exports = Vec::new();
    for gif in [false, true] {
        let destination = output.join("exports").join(if gif {
            "ui-selection.gif"
        } else {
            "ui-selection.mp4"
        });
        cx.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.gif = gif;
                v.notice = None;
                v.export_to(destination.clone(), cx);
            })
        })
        .unwrap();
        let mut settled = false;
        for _ in 0..2400 {
            tick(cx).await;
            if cx.update(|_, cx| !view.read(cx).exporting()).unwrap() {
                settled = true;
                break;
            }
        }
        assert!(settled, "UI export did not settle");
        let bytes = std::fs::metadata(&destination)
            .unwrap_or_else(|e| panic!("UI export missing: {e}"))
            .len();
        cx.update(|_, cx| {
            let v = view.read(cx);
            assert!(v.notice.is_none(), "{:?}", v.notice);
            assert_eq!(v.range, Some(range));
        })
        .unwrap();
        assert!(bytes > 0);
        exports.push(
            serde_json::json!({"path":destination,"bytes":bytes,"format":if gif{"GIF"}else{"MP4"}}),
        );
    }
    serde_json::json!({"source":source_path,"range":range,"preview":"native frame decode and production playback handlers","exports":exports})
}

pub(crate) fn run(args: &[String]) {
    let output = args
        .iter()
        .position(|v| v == "--recording-fixture")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
        .expect("--recording-fixture <absolute-output-directory>");
    let value = |flag: &str| {
        args.iter()
            .position(|v| v == flag)
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
    };
    let recovery = value("--recording-recovery");
    let cache = value("--recording-runtime-root");
    assert_eq!(
        recovery.is_some(),
        cache.is_some(),
        "real-source preview needs recovery and runtime root"
    );
    assert!(output.is_absolute());
    std::fs::create_dir_all(&output).unwrap();
    let night = args.iter().any(|v| v == "--dark");
    let english = args.iter().any(|v| v == "--english");
    let language = if english {
        Language::English
    } else {
        Language::Chinese
    };
    let result = Rc::new(Cell::new(false));
    let done = result.clone();
    gpui_platform::application().with_assets(crate::Assets).run(move |cx: &mut App| {
        #[cfg(target_os = "macos")] cx.set_activation_policy(ActivationPolicy::Accessory);
        gpui_component::init(cx);
        tokens::sync_kit_theme(night, cx);
        let root = output.join("isolated-data");
        std::fs::create_dir_all(&root).unwrap();
        let handle = cx.open_window(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(-20000.),px(-20000.)), size(px(780.),px(580.))))),
            titlebar: None, focus: false, show: false, ..Default::default()
        }, |w, cx| cx.new(|cx| RecordingWindow::new(root.clone(), root.clone(), language, night, "Ctrl+Alt+Shift+R".into(), false, w, cx))).unwrap();
        let view = handle.entity(cx).unwrap();
        handle.update(cx, |v, w, cx| {
            #[cfg(windows)] unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW,SetWindowLongPtrW,GWL_EXSTYLE,WS_EX_NOACTIVATE,WS_EX_TOOLWINDOW};
                let hwnd = native_handle(w).unwrap();
                let style = GetWindowLongPtrW(hwnd,GWL_EXSTYLE);
                SetWindowLongPtrW(hwnd,GWL_EXSTYLE,style | WS_EX_NOACTIVATE.0 as isize | WS_EX_TOOLWINDOW.0 as isize);
            }
            v.targets = Some(RecordingTargets { displays: vec![CaptureTarget { id: 101, label: "Display 1".into(), bounds: CaptureRect {x:0,y:0,width:2560,height:1440} }], windows: vec![CaptureTarget { id:202,label:"Owned teaching fixture".into(),bounds:CaptureRect{x:40,y:60,width:640,height:360} }] });
            v.target = Some(RecordingTarget::Display(101));
            w.resize(size(px(540.),px(560.)));
            w.refresh();cx.notify();
        }).unwrap();
        handle.update(cx, |_, w, cx| {w.spawn(cx, async move |cx| {
            for _ in 0..3 { tick(cx).await; }
            cx.update(|w,cx| {
                view.update(cx, |v,cx| {
                    let confirmed = v.preferences;
                    let confirmed_audio = v.audio;
                    let mut candidate = confirmed;
                    candidate.cursor = !candidate.cursor;
                    candidate.system_audio = !candidate.system_audio;
                    candidate.fps = 60;
                    std::fs::write(root.join("screen-tools.json"), b"{invalid").unwrap();
                    v.save_preferences(candidate,cx);
                    assert_eq!(v.preferences, confirmed);
                    assert_eq!(v.audio, confirmed_audio);
                    assert!(v.notice.is_some());
                    std::fs::remove_file(root.join("screen-tools.json")).unwrap();
                    v.save_preferences(candidate,cx);
                    assert_eq!(v.preferences, candidate);
                    assert_eq!(v.audio, candidate.system_audio);
                    v.save_preferences(confirmed,cx);
                });
                exclude_control_from_capture(w).unwrap();
                #[cfg(windows)] {
                    let mut affinity = 0;
                    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity(native_handle(w).unwrap(), &mut affinity) }.unwrap();
                    assert_eq!(affinity, windows::Win32::UI::WindowsAndMessaging::WDA_EXCLUDEFROMCAPTURE.0);
                }
                raster(w,cx,&output,"configure");
            }).unwrap();
            cx.update(|w,cx| {
                view.update(cx, |v,cx| {v.page=Page::Recording;v.compact=true;v.snapshot=Some(RecordingSnapshot {phase:RecordingPhase::Recording,elapsed:Duration::from_secs(3723),system_audio:SystemAudioStatus::Capturing,source:None,recovery_directory:root.clone(),error:None});cx.notify();});
                w.resize(size(px(440.),px(132.)));
            }).unwrap();
            tick(cx).await;
            cx.update(|w,cx|raster(w,cx,&output,"recording")).unwrap();
            cx.update(|_,cx|view.update(cx, |v,cx|{v.page=Page::Settling;cx.notify();})).unwrap();
            tick(cx).await;
            cx.update(|w,cx|raster(w,cx,&output,"settling")).unwrap();
            let source = RecordedSource { path:root.join("synthetic-source.mkv"),recovery_directory:root.clone(),duration:Duration::from_secs(10),width:640,height:360,has_system_audio:false };
            cx.update(|w,cx| {
                view.update(cx,|v,cx| {
                    v.page=Page::Preview;v.compact=false;v.source=Some(source.clone());v.range=Some(source.full_range());v.position=Duration::from_secs(5);
                    let buffer=image::RgbaImage::from_fn(640,360,|x,y|if (x/80+y/60)%2==0{image::Rgba([218,208,195,255])}else{image::Rgba([134,151,160,255])});
                    v.frame=Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])));cx.notify();
                });w.resize(size(px(780.),px(580.)));
            }).unwrap();
            tick(cx).await;
            cx.update(|w,cx|raster(w,cx,&output,"preview-mp4")).unwrap();
            let bounds=cx.update(|_,cx|view.read(cx).timeline.get().expect("painted timeline")).unwrap();
            let y=bounds.origin.y+px(13.);
            cx.update(|w,cx|pointer(w,cx,point(bounds.origin.x+px(3.),y),point(bounds.origin.x+bounds.size.width*0.2,y))).unwrap();
            tick(cx).await;
            cx.update(|w,cx|pointer(w,cx,point(bounds.origin.x+bounds.size.width-px(3.),y),point(bounds.origin.x+bounds.size.width*0.8,y))).unwrap();
            saved(&view,cx).await;
            let selected=cx.update(|_,cx|view.read(cx).range.unwrap()).unwrap();
            assert!((selected.start.as_secs_f64()-2.).abs()<0.1 && (selected.end.as_secs_f64()-8.).abs()<0.1,"manual range was {selected:?}");
            assert_eq!(source.saved_selection(),selected);
            cx.update(|_,cx|view.update(cx,|v,cx|{v.gif=true;v.save_selection(cx);cx.notify();})).unwrap();
            saved(&view,cx).await;
            cx.update(|w,cx|raster(w,cx,&output,"preview-gif")).unwrap();
            let missing=root.join("retry-selection");
            cx.update(|_,cx|view.update(cx,|v,cx| {v.source.as_mut().unwrap().recovery_directory=missing.clone();v.save_selection(cx);})).unwrap();
            for _ in 0..80 {tick(cx).await;if cx.update(|_,cx|view.read(cx).selection_failed).unwrap(){break;}}
            cx.update(|w,cx| {
                view.update(cx,|v,cx| {assert!(v.selection_failed);assert!(!v.prepare_exit(cx));v.cancel_exit(cx);});
                raster(w,cx,&output,"selection-retry");
            }).unwrap();
            std::fs::create_dir_all(&missing).unwrap();
            cx.update(|_,cx|view.update(cx,|v,cx|{v.selection_failed=false;v.notice=None;v.persist_next_selection(cx);})).unwrap();
            saved(&view,cx).await;
            assert_eq!(std::fs::read(missing.join("selection.json")).ok().and_then(|b|serde_json::from_slice::<TimeRange>(&b).ok()),Some(selected));
            let media_result = if let (Some(recovery), Some(cache)) = (recovery, cache) {Some(media(&view,cx,&output,recovery,cache).await)} else {None};
            cx.update(|w,cx| {
                view.update(cx,|v,cx| { assert!(v.prepare_exit(cx)); assert!(v.prepared_preview.is_none()); });
                #[cfg(windows)] assert_passive();
                let receipt=serde_json::json!({"mode":"hidden GPUI raster and controlled platform events","syntheticStates":true,"foregroundPolicy":"offscreen no-activate owned window; fixture PID checked each tick; external foreground identity is not assumed stable","nativeCapture":"NOT VERIFIED by this fixture","physicalInput":"NOT VERIFIED","systemAudio":"NOT VERIFIED by this fixture","checks":["configure/recording/settling/MP4/GIF render","manual in/out handles through controlled pointer events","selection persists","save failure blocks exit and retry settles"],"selection":selected,"night":night,"english":english,"exe":std::env::current_exe().unwrap(),"buildCommit":option_env!("AMEOW_DEV_BUILD_COMMIT"),"buildSourceSha256":option_env!("AMEOW_DEV_BUILD_SOURCE_SHA256"),"quads":w.painted_quads().len()});
                let mut receipt=receipt;receipt["recordedSourceUI"]=serde_json::to_value(media_result).unwrap();
                std::fs::write(output.join("receipt.json"),serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
                done.set(true);cx.quit();
            }).unwrap();
        }).detach();}).unwrap();
    });
    assert!(result.get(), "fixture did not finish");
}

#[cfg(feature = "notes-fixture")]
pub(crate) fn exit_notify_capture_released(view: &Entity<RecordingWindow>, cx: &mut App) {
    view.update(cx, |v, cx| {
        v.page = Page::Configure;
        cx.emit(RecordingEvent::Active(false));
        cx.emit(RecordingEvent::CaptureStateChanged);
    });
}

/// Exercise the real recorder configuration without enumerating windows or starting capture.
pub(crate) fn capture_region(
    output: &std::path::Path,
    region: ameow_next::screen_capture::PixelRect,
    language: Language,
    night: bool,
    cx: &mut App,
) {
    let path = output.to_owned();
    let handle = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(-20000.), px(-20000.)),
                    size(px(540.), px(560.)),
                ))),
                titlebar: None,
                show: false,
                focus: false,
                ..Default::default()
            },
            |w, cx| {
                cx.new(|cx| {
                    RecordingWindow::new(
                        path.clone(),
                        path,
                        language,
                        night,
                        String::new(),
                        false,
                        w,
                        cx,
                    )
                })
            },
        )
        .unwrap();
    handle.update(cx, |r, w, cx| {
        r.fixture_quiet = true;
        r.targets = Some(RecordingTargets {
            displays: vec![CaptureTarget {
                id: 1,
                label: "Display 1".into(),
                bounds: CaptureRect { x: -900, y: 0, width: 900, height: 640 },
            }],
            windows: vec![],
        });
        r.page = Page::Preparing;
        assert!(r.configure_region(Some(region), cx).is_err());
        assert!(r.target.is_none());
        r.page = Page::Configure;
        r.configure_region(Some(region), cx).unwrap();
        let Some(RecordingTarget::Region(b)) = r.target else { panic!("expected selected region") };
        assert_eq!((b.x,b.y,b.width,b.height), (region.x,region.y,region.width,region.height));
        assert!(r.page == Page::Configure && !r.capturing() && r.session.is_none() && !w.is_visible());
        crate::capture_editor::native::place(w, Bounds::new(point(px(-20000.),px(-20000.)),size(px(540.),px(560.))), cx).unwrap();
    }).unwrap();
    AnyWindowHandle::from(handle)
        .update(cx, |_, w, cx| {
            raster(w, cx, output, "record-setup");
            w.remove_window();
        })
        .unwrap();
}
