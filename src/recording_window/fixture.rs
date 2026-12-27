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
        v.start(None, cx);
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
    view.update(cx, |v, cx| {
        v.finish_save_picker(Err("picker failed".into()), cx)
    });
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

pub(super) async fn tick(cx: &mut AsyncWindowContext) {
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
fn key(w: &mut Window, cx: &mut App, key: &'static str) {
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

pub(super) fn pointer(w: &mut Window, cx: &mut App, from: Point<Pixels>, to: Point<Pixels>) {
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
pub(super) fn raster(w: &mut Window, cx: &mut App, output: &std::path::Path, name: &str) {
    w.refresh();
    let _ = w.draw(cx);
    let pixels = w.render_to_image().expect("native recording raster");
    assert!(pixels.width() >= 240 && pixels.height() >= 40);
    pixels.save(output.join(format!("{name}.png"))).unwrap();
}
pub(super) async fn saved(view: &Entity<RecordingWindow>, cx: &mut AsyncWindowContext) {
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
            assert!(entry.source.is_some(), "finalized recorded source");
            let Recovered {
                runtime,
                mut source,
                ..
            } = prepare_recovery(cache, entry, &Preparation::default())
                .expect("recover isolated recording");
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

            if let Some(previous) = v.frame.take() {
                let _ = w.drop_image(previous);
            }
            v.range = v.source.as_ref().map(RecordedSource::full_range);
            v.gif = false;
            v.position = Duration::ZERO;
            v.output = output.join("exports");
            v.tracks.system_audio = false;
            v.start_playback(cx);
            w.resize(size(px(780.), px(580.)));
        })
    })
    .unwrap();
    let mut decoded = Vec::new();
    for _ in 0..100 {
        tick(cx).await;
        cx.update(|w, cx| {
            let v = view.read(cx);
            assert!(v.notice.is_none(), "{:?}", v.notice);
            if let Some(at) = v.frame_requested
                && v.video_playback.is_some()
                && at > Duration::ZERO
                && decoded.last() != Some(&at)
            {
                decoded.push(at);
                raster(w, cx, output, &format!("playing-{}", decoded.len()));
            }
        })
        .unwrap();
        if decoded.len() == 4 {
            break;
        }
    }
    assert!(decoded.len() >= 2, "no continuous frames decoded");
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
        view.update(cx, |v, cx| v.crop_start(cx));
    })
    .unwrap();
    tick(cx).await;
    cx.update(|w, cx| {
        let b = view.read(cx).crop_image_bounds().unwrap();
        let from = b.origin + point(px(2.), px(2.));
        let to = b.origin + point(b.size.width * 0.15, b.size.height * 0.15);
        pointer(w, cx, from, to);
    })
    .unwrap();
    tick(cx).await;
    cx.update(|w, cx| {
        let before = view.read(cx).playback.draft.unwrap();
        key(w, cx, "right");
        let after = view.read(cx).playback.draft.unwrap();
        assert_eq!((after.x, after.width), (before.x + 1, before.width - 1));
        key(w, cx, "left");
        assert_eq!(view.read(cx).playback.draft, Some(before));
        raster(w, cx, output, "crop-draft");
        view.update(cx, |v, cx| {
            v.crop_finish(true, cx);
            let crop = v.edits.crop.expect("drag should crop the source");
            assert!(crop.x > 0 && crop.y > 0);
            v.edits.speed = 1.5;
            v.save_selection(cx);
        });
    })
    .unwrap();
    saved(view, cx).await;
    for _ in 0..100 {
        tick(cx).await;
        if cx
            .update(|_, cx| {
                let v = view.read(cx);
                v.frame_requested == Some(v.position) && !v.frame_busy && v.frame.is_some()
            })
            .unwrap()
        {
            break;
        }
    }
    cx.update(|w, cx| raster(w, cx, output, "crop-applied"))
        .unwrap();
    let destination = output.join("retry").join("original-name.mp4");
    let blocker = destination.parent().unwrap();
    std::fs::File::create_new(blocker).unwrap();
    cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            assert!(v.begin_save_picker(cx));
            v.finish_save_picker(Ok(Some(destination.clone())), cx);
        })
    })
    .unwrap();
    for _ in 0..120 {
        tick(cx).await;
        if cx.update(|_, cx| !view.read(cx).exporting()).unwrap() {
            break;
        }
    }
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert!(v.notice.is_some() && v.can_retry_export());
        raster(w, cx, output, "export-retry");
    })
    .unwrap();
    std::fs::rename(blocker, output.join("retained-blocker")).unwrap();
    cx.update(|w, cx| {
        let p = point(w.viewport_size().width - px(38.), px(20.));
        pointer(w, cx, p, p);
        assert!(
            view.read(cx).exporting(),
            "Retry button did not start the export"
        );
    })
    .unwrap();
    for _ in 0..500 {
        tick(cx).await;
        if cx.update(|_, cx| !view.read(cx).exporting()).unwrap() {
            break;
        }
    }
    assert!(destination.metadata().unwrap().len() > 0);
    cx.update(|_, cx| {
        let v = view.read(cx);
        assert!(!v.can_retry_export() && v.notice.is_none());
    })
    .unwrap();
    let prior = std::fs::read(&destination).unwrap();
    cx.update(|_, cx| view.update(cx, |v, cx| v.export_to(destination.clone(), cx)))
        .unwrap();
    for _ in 0..120 {
        tick(cx).await;
        if cx.update(|_, cx| !view.read(cx).exporting()).unwrap() {
            break;
        }
    }
    cx.update(|_, cx| assert!(view.read(cx).can_retry_export() && view.read(cx).notice.is_some()))
        .unwrap();
    assert_eq!(std::fs::read(&destination).unwrap(), prior);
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
        cx.update(|_,cx|{
            let v=view.read(cx);
            std::fs::write(output.join(if gif {"gif-export.json"}else{"mp4-export.json"}),serde_json::to_vec_pretty(&serde_json::json!({"notice":v.notice,"output":v.saved_file,"result":v.export_notice})).unwrap()).unwrap();
            assert!(v.notice.is_none(),"{:?}",v.notice);
        }).unwrap();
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
    serde_json::json!({"source":source_path,"range":range,"keyboardCropVerified":true,"retryButtonVerified":true,"noOverwrite":true,"retriedDestination":destination,"decodedFrames":decoded,"preview":"native frame decode and production playback handlers","exports":exports})
}

fn capture_example(out: &std::path::Path, night: bool, cx: &mut App) {
    struct Example(bool);
    impl Render for Example {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .font(tokens::desktop_ui_font())
                .bg(Palette::new(self.0).surface)
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .w(px(450.))
                        .child(crate::settings_window::fixture_capture_example(self.0)),
                )
                .child(
                    div()
                        .w(px(310.))
                        .child(crate::settings_window::fixture_capture_example(self.0)),
                )
        }
    }
    let window = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(-20000.), px(-20000.)),
                    size(px(480.), px(410.)),
                ))),
                focus: false,
                show: false,
                titlebar: None,
                ..Default::default()
            },
            |_, cx| cx.new(|_| Example(night)),
        )
        .unwrap();
    AnyWindowHandle::from(window)
        .update(cx, |_, w, cx| {
            assert!(!w.is_visible());
            raster(w, cx, out, "settings-toolbar");
            w.remove_window();
        })
        .unwrap();
}

async fn live_controls(
    view: &Entity<RecordingWindow>,
    output: &std::path::Path,
    cx: &mut AsyncWindowContext,
) {
    let rect = |b: Bounds<Pixels>| {
        [
            b.origin.x.as_f32(),
            b.origin.y.as_f32(),
            b.size.width.as_f32(),
            b.size.height.as_f32(),
        ]
    };
    let mut geometry = Vec::new();
    let mut normal = None;
    let mut compact = None;
    for state in [
        "live-normal",
        "live-tools",
        "live-colors",
        "live-paused",
        "live-compact",
        "live-more",
        "live-unavailable",
        "live-unavailable-mini",
        "live-notice",
        "live-compact-notice",
    ] {
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.fixture_live_state(if state == "live-unavailable-mini" {
                    "live-compact-unavailable"
                } else {
                    state
                });
                v.notice = if state.contains("unavailable") {
                    Some(
                        v.language
                            .text("录制目标已不可见", "Recording target is no longer visible")
                            .into(),
                    )
                } else if state.contains("notice") {
                    Some(
                        v.language
                            .text(
                                "无法读取录制状态，请检查目标窗口",
                                "Could not read recording status. Check the target window",
                            )
                            .into(),
                    )
                } else {
                    None
                };
                w.resize(v.live_size());
                cx.notify();
            })
        })
        .unwrap();
        tick(cx).await;
        cx.update(|w,cx| {
            raster(w,cx,output,state);
            let v = view.read(cx);
            let bar = v.live.control_bounds.get().unwrap();
            assert_eq!(bar.size.height, px(40.));
            assert_eq!(v.live_size().height, px(if state == "live-tools" {86.} else if state == "live-colors" {128.} else if state == "live-more" {116.} else {44.}));
            if state == "live-normal" { normal = Some(bar); }
            if state == "live-compact" { compact = Some(bar); }
            if state == "live-unavailable" { assert_eq!(Some(bar), normal); }
            if state == "live-unavailable-mini" { assert_eq!(Some(bar), compact); }
            geometry.push(serde_json::json!({"scene":state,"bar":rect(bar),"stop":v.live.stop_bounds.get().map(rect),"palette":if state == "live-colors" {v.live.palette_bounds.get().map(rect)}else{None},"slider":if state=="live-colors"{v.live.width_bounds.get().map(rect)}else{None},"swatches":if state=="live-colors"{v.live.color_bounds.iter().map(|b|b.get().map(rect)).collect::<Vec<_>>()}else{vec![]}}));
            if state.contains("unavailable") || state.contains("notice") {
                let stop = v.live.stop_bounds.get().unwrap();
                assert!(bar.contains(&stop.center()));
                let clicks = v.live.stop_clicks.get();
                let center = stop.center();
                pointer(w,cx,center,center);
                assert_eq!(view.read(cx).live.stop_clicks.get(), clicks + 1, "warning blocked the stop control");
            }
        }).unwrap();
    }
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.notice = None;
            v.fixture_live_state("live-colors");
            w.resize(v.live_size());
            cx.notify();
        })
    })
    .unwrap();
    tick(cx).await;
    cx.update(|w, cx| {
        let color = view.read(cx).live.color_bounds[4].get().unwrap();
        assert_eq!(color.size, size(px(26.), px(26.)));
        pointer(w, cx, color.center(), color.center());
        assert_eq!(view.read(cx).live.style.color, [19, 134, 255, 255]);
        let slider = view.read(cx).live.width_bounds.get().unwrap();
        assert_eq!(slider.size, size(px(64.), px(26.)));
        let rail = view.read(cx).live.width_rail_bounds.get().unwrap();
        assert!((rail.size.width.as_f32()-49.).abs()<=1.);
        assert_eq!(rail.size.height,px(4.));
        assert!((rail.center().y-slider.center().y).as_f32().abs()<=1.);
        assert!((rail.left()-slider.left()-px(7.5)).as_f32().abs()<=1.);
        assert!((rail.right()-slider.right()+px(7.5)).as_f32().abs()<=1.);
        geometry.push(serde_json::json!({"scene":"live-colors-geometry","slider":rect(slider),"rail":rect(rail)}));
        let start = point(rail.left(), slider.center().y);
        let end = point(rail.right(), slider.center().y);
        pointer(w, cx, start, start);
        assert_eq!(view.read(cx).live.style.width, 1.);
        raster(w, cx, output, "live-colors-min");
        let middle = point(rail.left()+rail.size.width*(5./11.),slider.center().y);
        pointer(w,cx,middle,middle);
        assert_eq!(view.read(cx).live.style.width,6.);
        pointer(w, cx, start, end);
        assert_eq!(view.read(cx).live.style.width, 12.);
        raster(w, cx, output, "live-colors-max");
        key(w, cx, "left");
        assert_eq!(view.read(cx).live.style.width, 11.);
        key(w, cx, "home");
        assert_eq!(view.read(cx).live.style.width, 1.);
        key(w, cx, "end");
        assert_eq!(view.read(cx).live.style.width, 12.);
        w.dispatch_event(MouseDownEvent { button:MouseButton::Left,position:middle,click_count:1,..Default::default() }.to_platform_input(),cx);
        let held_width=view.read(cx).live.style.width;
        w.dispatch_event(MouseMoveEvent {position:end,pressed_button:None,..Default::default()}.to_platform_input(),cx);
        w.dispatch_event(MouseMoveEvent {position:start,pressed_button:Some(MouseButton::Left),..Default::default()}.to_platform_input(),cx);
        assert_eq!(view.read(cx).live.style.width,held_width,"missing release left a live drag");
        w.dispatch_event(MouseDownEvent { button:MouseButton::Left,position:middle,click_count:1,..Default::default() }.to_platform_input(),cx);
        key(w,cx,"escape");
        view.update(cx,|v,_|v.fixture_live_state("live-colors"));
        w.refresh();let _=w.draw(cx);
        w.dispatch_event(MouseMoveEvent {position:end,pressed_button:Some(MouseButton::Left),..Default::default()}.to_platform_input(),cx);
        assert_eq!(view.read(cx).live.style.width,held_width,"reopening palette resumed an old drag");
        w.dispatch_event(MouseDownEvent { button:MouseButton::Left,position:middle,click_count:1,..Default::default() }.to_platform_input(),cx);
        view.update(cx,|v,cx|v.live_tick(w,cx));
        w.dispatch_event(MouseMoveEvent {position:end,pressed_button:Some(MouseButton::Left),..Default::default()}.to_platform_input(),cx);
        assert_eq!(view.read(cx).live.style.width,held_width,"hidden/inactive window retained a drag");
        key(w,cx,"end");
        let frame_width = w.viewport_size().width - view.read(cx).live_size().width;
        w.resize(size(px(320.) - frame_width, px(128.)));
    })
    .unwrap();
    tick(cx).await;
    cx.update(|w,cx| {
        raster(w,cx,output,"live-colors-narrow");
        let v=view.read(cx);
        let palette=v.live.palette_bounds.get().unwrap();
        assert_eq!(palette.size,size(px(320.),px(40.)));
        let slider=v.live.width_bounds.get().unwrap();
        assert!(slider.right()<palette.right());
        for b in &v.live.color_bounds {let b=b.get().unwrap();assert!(b.left()>=palette.left() && b.right()<=palette.right());}
        geometry.push(serde_json::json!({"scene":"live-colors-narrow","palette":rect(palette),"slider":rect(slider),"swatches":v.live.color_bounds.iter().map(|b|rect(b.get().unwrap())).collect::<Vec<_>>(),"color":v.live.style.color,"width":v.live.style.width,"keyboardEndpoints":true}));
        view.update(cx,|v,cx| {v.fixture_live_state("reset");w.resize(v.live_size());cx.notify();});
        w.refresh();let _=w.draw(cx);
        assert!(view.read(cx).focus.is_focused(w),"hiding the width palette must restore recording keyboard focus");
    }).unwrap();
    std::fs::write(
        output.join("live-controls.json"),
        serde_json::to_vec_pretty(&geometry).unwrap(),
    )
    .unwrap();
}

#[cfg(windows)]
fn placement_only(output: PathBuf) {
    assert!(output.is_absolute());
    std::fs::create_dir(&output).expect("use a new placement evidence directory");
    let done = Rc::new(Cell::new(false));
    let finished = done.clone();
    gpui_platform::application().with_assets(crate::Assets).run(move |cx: &mut App| {
        gpui_component::init(cx);
        tokens::sync_kit_theme(false, cx);
        let root = output.join("isolated-data");
        std::fs::create_dir(&root).unwrap();
        let (handle, view) = super::open(
            root.clone(), root.clone(), Language::English, false, String::new(), cx,
        ).unwrap();
        view.update(cx, |v, _| v.fixture_quiet = true);
        let displays = ameow_next::screen_capture::displays().unwrap();
        let anchors: Vec<_> = displays.iter().map(|d| CaptureRect {
            x: d.physical.x + (d.physical.width / 4) as i32,
            y: d.physical.y + (d.physical.height / 4) as i32,
            width: (d.physical.width / 2).max(1),
            height: (d.physical.height / 2).max(1),
        }).collect();
        assert!(!anchors.is_empty());
        cx.spawn(async move |cx| {
            let mut placements = Vec::new();
            for index in (0..anchors.len()).chain((0..anchors.len()).rev()) {
                assert_passive();
                let task = handle.update(cx, |v, w, cx| {
                    assert!(!w.is_visible());
                    v.anchor = Some(anchors[index]);
                    v.placement = None;
                    v.place_for(Page::Preparing, w, cx).unwrap().unwrap()
                }).unwrap();
                task.await.unwrap();
                let bounds = handle.update(cx, |v, w, _| {
                    assert!(!w.is_visible() && v.session.is_none() && !v.capturing());
                    let b = w.bounds();
                    let d = &displays[index].logical;
                    let center = b.center();
                    assert!(center.x.as_f32() >= d.x as f32 && center.x.as_f32() < (d.x + d.width) as f32);
                    assert!(center.y.as_f32() >= d.y as f32 && center.y.as_f32() < (d.y + d.height) as f32);
                    [b.left().as_f32(), b.top().as_f32(), b.size.width.as_f32(), b.size.height.as_f32()]
                }).unwrap();
                assert_passive();
                placements.push(serde_json::json!({"display":index,"bounds":bounds}));
            }
            let (stale, latest) = handle.update(cx, |v, w, cx| {
                v.placement = None;
                let stale = v.place_for(Page::Configure, w, cx).unwrap().unwrap();
                let latest = v.place_for(Page::Preparing, w, cx).unwrap().unwrap();
                (stale, latest)
            }).unwrap();
            assert!(stale.await.is_err());
            latest.await.unwrap();
            let bounds = anchors[0];
            let cancelled = handle.update(cx, |v, w, cx| {
                v.begin_take(RecordingTarget::Region(bounds), bounds, RecordingPreferences::default(), false, w, cx).unwrap();
                v.stop(cx);
                v._work.take().unwrap()
            }).unwrap();
            cancelled.await;
            view.update(cx, |v, _| {
                assert!(!v.capturing() && v.session.is_none() && v.runtime.is_none());
            });
            let failed = view.update(cx, |v, cx| {
                v.configure_region(None, cx).unwrap();
                let failure = cx.spawn(async move |_, _| Err("injected placement failure".to_owned()));
                v.start(Some(failure), cx);
                v._work.take().unwrap()
            });
            failed.await;
            view.update(cx, |v, _| {
                assert!(!v.capturing() && v.session.is_none() && v.runtime.is_none());
                assert_eq!(v.notice.as_deref(), Some("injected placement failure"));
            });
            let closed = handle.update(cx, |v, w, cx| {
                v.begin_take(RecordingTarget::Region(bounds), bounds, RecordingPreferences::default(), false, w, cx).unwrap();
                let work = v._work.take().unwrap();
                w.remove_window();
                work
            }).unwrap();
            closed.await;
            view.update(cx, |v, _| {
                assert!(!v.capturing() && v.preparation.is_none() && v.session.is_none() && v.runtime.is_none());
            });
            assert!(std::fs::read_dir(&root).unwrap().next().is_none());
            assert_passive();
            let receipt = serde_json::json!({
                "mode":"hidden production recording window placement only",
                "captureStarted":false,"physicalInput":false,"systemAudio":false,
                "displayCount":displays.len(),"crossMonitorCovered":displays.len() > 1,
                "placements":placements,
                "checks":["forward and reverse placement","stale placement rejected","cancel before placement","placement failure blocks startup","close before placement","isolated data remains empty","hidden and never foreground"],
                "exe":std::env::current_exe().unwrap(),
                "buildCommit":option_env!("AMEOW_DEV_BUILD_COMMIT"),
                "buildSourceSha256":option_env!("AMEOW_DEV_BUILD_SOURCE_SHA256"),
            });
            std::fs::write(output.join("placement-receipt.json"), serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
            finished.set(true);
            cx.update(|cx| cx.quit());
        }).detach();
    });
    assert!(done.get(), "placement fixture did not finish");
}

pub(crate) fn run(args: &[String]) {
    let output = args
        .iter()
        .position(|v| v == "--recording-fixture")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
        .expect("--recording-fixture <absolute-output-directory>");
    #[cfg(windows)]
    if args.iter().any(|arg| arg == "--recording-placement-only") {
        placement_only(output);
        return;
    }
    let value = |flag: &str| {
        args.iter()
            .position(|v| v == flag)
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
    };
    let recovery = value("--recording-recovery");
    let owned = value("--recording-owned-pid")
        .map(|s| s.to_string_lossy().parse::<u32>().expect("owned pid"));
    let cache = value("--recording-runtime-root");
    assert_eq!(
        recovery.is_some() || owned.is_some(),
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
        capture_example(&output,night,cx);
        handle.update(cx, |v, w, cx| {
            #[cfg(windows)] unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW,SetWindowLongPtrW,GWL_EXSTYLE,WS_EX_NOACTIVATE,WS_EX_TOOLWINDOW};
                let hwnd = native_handle(w).unwrap();
                let style = GetWindowLongPtrW(hwnd,GWL_EXSTYLE);
                SetWindowLongPtrW(hwnd,GWL_EXSTYLE,style | WS_EX_NOACTIVATE.0 as isize | WS_EX_TOOLWINDOW.0 as isize);
            }
            v.target = None;
            w.resize(size(px(540.),px(560.)));
            w.refresh();cx.notify();
        }).unwrap();
        handle.update(cx, |_, w, cx| {w.spawn(cx, async move |cx| {
            for _ in 0..3 { tick(cx).await; }
            cx.update(|w,cx| {
                view.update(cx, |v,cx| {
                    let confirmed=v.output.clone();
                    let next=root.join("saved-output");
                    std::fs::write(root.join("screen-tools.json"),b"{invalid").unwrap();
                    v.save_output(next.clone(),cx);
                    assert_eq!(v.output,confirmed);
                    assert!(v.notice.is_some());
                    std::fs::remove_file(root.join("screen-tools.json")).unwrap();
                    v.save_output(next.clone(),cx);
                    assert_eq!(ameow_next::screen_tools::Preferences::load(&root).unwrap().recording_output,Some(next));
                    v.save_output(confirmed,cx);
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
                view.update(cx, |v,cx| {v.page=Page::Recording;v.snapshot=Some(RecordingSnapshot {phase:RecordingPhase::Recording,elapsed:Duration::from_secs(3723),system_audio:SystemAudioStatus::Capturing,source:None,recovery_directory:root.clone(),error:None,recovery_warning:None});cx.notify();});
                w.resize(size(px(440.),px(132.)));
            }).unwrap();
            tick(cx).await;
            cx.update(|w,cx|raster(w,cx,&output,"recording")).unwrap();
            live_controls(&view,&output,cx).await;
            cx.update(|_,cx|view.update(cx, |v,cx|{v.page=Page::Settling;cx.notify();})).unwrap();
            tick(cx).await;
            cx.update(|w,cx|raster(w,cx,&output,"settling")).unwrap();
            let source = RecordedSource { path:root.join("synthetic-source.mkv"),recovery_directory:root.clone(),duration:Duration::from_secs(10),width:640,height:360,has_system_audio:false };
            cx.update(|w,cx| {
                view.update(cx,|v,cx| {
                    v.page=Page::Preview;v.source=Some(source.clone());v.range=Some(source.full_range());v.position=Duration::from_secs(5);
                    let buffer=image::RgbaImage::from_fn(640,360,|x,y|if (x/80+y/60)%2==0{image::Rgba([218,208,195,255])}else{image::Rgba([134,151,160,255])});
                    v.frame=Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])));cx.notify();
                });w.resize(size(px(780.),px(580.)));
            }).unwrap();
            tick(cx).await;
            cx.update(|w,cx|raster(w,cx,&output,"preview-mp4")).unwrap();
            for state in ["retake","close","speed","tracks","format","save"]{
                cx.update(|_,cx|view.update(cx,|v,cx|{v.fixture_playback_menu(state);cx.notify();})).unwrap();
                tick(cx).await;
                cx.update(|w,cx|{
                    raster(w,cx,&output,&format!("menu-{state}"));
                    key(w,cx,"escape");
                    view.update(cx,|v,cx|{assert!(v.page==Page::Preview);assert!(!v.dismiss_playback_menu(cx));});
                }).unwrap();
            }
            tick(cx).await;
            let bounds=cx.update(|_,cx|view.read(cx).timeline.get().expect("painted timeline")).unwrap();
            let y=bounds.origin.y+bounds.size.height*0.5;
            cx.update(|w,cx|pointer(w,cx,point(bounds.origin.x+px(3.),y),point(bounds.origin.x+bounds.size.width*0.2,y))).unwrap();
            tick(cx).await;
            cx.update(|w,cx|pointer(w,cx,point(bounds.origin.x+bounds.size.width-px(3.),y),point(bounds.origin.x+bounds.size.width*0.8,y))).unwrap();
            saved(&view,cx).await;
            cx.update(|w,cx|{
                let before=view.read(cx).range.unwrap();
                key(w,cx,"left");
                let after=view.read(cx).range.unwrap();
                assert_eq!(after.start,before.start);
                assert_eq!(after.end+Duration::from_millis(100),before.end);
                key(w,cx,"right");
            }).unwrap();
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
            #[cfg(windows)]
            let recovery=if let Some(pid)=owned{Some(super::owned_fixture::record(&view,cx,&output,cache.clone().unwrap(),pid).await)}else{recovery};
            let media_result = if let (Some(recovery), Some(cache)) = (recovery, cache) {Some(media(&view,cx,&output,recovery,cache).await)} else {None};
            // Like the host, let an in-flight frame or selection write drain after the exit request.
            for _ in 0..80 {
                let ready=cx.update(|_,cx|view.update(cx,|v,cx| {
                    let ready=v.prepare_exit(cx);
                    assert_eq!(v.exit_error(),None);
                    if !ready {eprintln!("fixture exit pending frame={} save={} busy={}",v.frame_busy,v.selection_save.is_some(),v.busy());}
                    ready
                })).unwrap();
                if ready {break;}
                tick(cx).await;
            }
            cx.update(|w,cx| {
                view.update(cx,|v,cx| { assert!(v.prepare_exit(cx)); assert!(v.prepared_preview.is_none()); });
                #[cfg(windows)] assert_passive();
                let receipt=serde_json::json!({"mode":"hidden GPUI raster and controlled platform events","syntheticStates":true,"foregroundPolicy":"offscreen no-activate owned window; fixture PID checked each tick; external foreground identity is not assumed stable","nativeCapture":if owned.is_some(){"isolated Windows Graphics Capture window, annotation input and exclusion, silent"}else{"NOT VERIFIED by this fixture"},"physicalInput":"NOT VERIFIED","systemAudio":"NOT VERIFIED by this fixture","checks":["configure/recording/settling/MP4/GIF render","controlled pointer and keyboard trim handles","selection persists","save failure blocks exit and retry settles"],"selection":selected,"night":night,"english":english,"exe":std::env::current_exe().unwrap(),"buildCommit":option_env!("AMEOW_DEV_BUILD_COMMIT"),"buildSourceSha256":option_env!("AMEOW_DEV_BUILD_SOURCE_SHA256"),"quads":w.painted_quads().len()});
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
    handle
        .update(cx, |r, w, cx| {
            r.fixture_quiet = true;
            r.page = Page::Preparing;
            assert!(r.configure_region(Some(region), cx).is_err());
            assert!(r.target.is_none());
            r.page = Page::Configure;
            r.configure_region(Some(region), cx).unwrap();
            let Some(RecordingTarget::Region(b)) = r.target else {
                panic!("expected selected region")
            };
            assert_eq!(
                (b.x, b.y, b.width, b.height),
                (region.x, region.y, region.width, region.height)
            );
            assert!(
                r.page == Page::Configure
                    && !r.capturing()
                    && r.session.is_none()
                    && !w.is_visible()
            );
            crate::capture_editor::native::place(
                w,
                Bounds::new(point(px(-20000.), px(-20000.)), size(px(540.), px(560.))),
                cx,
            )
            .unwrap();
        })
        .unwrap();
    AnyWindowHandle::from(handle)
        .update(cx, |_, w, cx| {
            raster(w, cx, output, "record-setup");
            w.remove_window();
        })
        .unwrap();
}
