use super::*;
use MouseButton::Left;
use selection_fixture::{click, press_key};

fn draw(w: &mut Window, cx: &mut App) {
    assert!(!w.is_visible());
    w.refresh();
    let _ = w.draw(cx);
}
fn drag(w: &mut Window, cx: &mut App, a: [f32; 2], b: [f32; 2]) {
    w.dispatch_event(
        MouseDownEvent {
            position: mouse(a),
            button: Left,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    w.dispatch_event(
        MouseMoveEvent {
            position: mouse(b),
            pressed_button: Some(Left),
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    w.dispatch_event(
        MouseUpEvent {
            position: mouse(b),
            button: Left,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    draw(w, cx);
}
fn setup(view: &Entity<CaptureEditor>, w: &mut Window, cx: &mut App, selection: Rect) {
    view.update(cx, |v, cx| {
        v.radial = false;
        v.reduced = true;
        v.tool = None;
        v.parameters = None;
        v.sheet = Default::default();
        v.compact = Default::default();
        v.selected_area = true;
        v.doc.selection = selection;
        if v.night {
            v.language = Language::English;
        }
        w.focus(&v.focus, cx);
        cx.notify();
    });
    draw(w, cx);
}
pub(super) async fn run(view: &Entity<CaptureEditor>, out: &Path, cx: &mut AsyncWindowContext) {
    let standard = Rect {
        x: 140.,
        y: 55.,
        width: 746.,
        height: 216.,
    };
    #[cfg(windows)]
    live_motion(view, out, standard, cx).await;
    let mut report = vec![];
    let capture = |w: &mut Window, name: &str| screenshot(w, &out.join(format!("{name}.png")));
    cx.update(|w, cx| {
        setup(view, w, cx, standard);
        press_key(w, cx, "q");
        press_key(w, cx, "q");
        let [x, y, _, _] = view.read(cx).sheet.rect;
        w.dispatch_event(
            MouseMoveEvent {
                position: mouse([x + 105., y + 57.]),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        draw(w, cx);
    })
    .unwrap();
    cx.background_executor()
        .timer(Duration::from_millis(800))
        .await;
    cx.update(|w, cx| {
        draw(w, cx);
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        draw(w, cx);
        capture(w, "arrow-direction-tip");
    })
    .unwrap();
    cx.update(|w, cx| {
        full_size(view, out, standard, w, cx, &mut report);
    })
    .unwrap();
    hex_correction(view, out, standard, cx, &mut report).await;
    cx.update(|w, cx| {
        native::place(
            w,
            Bounds::new(mouse([-20000., -20000.]), size(px(320.), px(405.))),
            cx,
        )
        .unwrap();
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        setup(
            view,
            w,
            cx,
            Rect {
                x: 12.,
                y: 20.,
                width: 290.,
                height: 118.,
            },
        );
        press_key(w, cx, "s");
        press_key(w, cx, "s");
        capture(w, "narrow");
        let [x, y, pw, ph] = view.read(cx).sheet.rect;
        assert!(x >= 7. && x + pw <= 313. && y >= 7. && y + ph <= 398.);
        let start_width = view.read(cx).style.width;
        w.dispatch_event(
            ScrollEvent {
                position: mouse([x + 147., y + 86.]),
                delta: ScrollDelta::Lines(point(0., -10.)),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        draw(w, cx);
        capture(w, "narrow-scroll");
        assert!(
            view.read(cx).sheet.scroll.offset().y < px(0.),
            "short viewport did not scroll"
        );
        assert_eq!(start_width, view.read(cx).style.width);
        let (bar, _, above) = view.read(cx).compact_anchor(Group::Number, w);
        report.push(serde_json::json!({"narrow":true,"bar":bar,"rect":[x,y,pw,ph]}));
        click(
            w,
            cx,
            Left,
            [
                bar[0] + bar[2] / 2. + 48.,
                bar[1] + if above { 58. } else { 22. },
            ],
        );
        assert!(view.read(cx).compact.popup.is_some());
        capture(w, "narrow-save");
        setup(view, w, cx, Rect { x:12., y:20., width:290., height:118. });
        press_key(w, cx, "q");
        press_key(w, cx, "q");
        let [x, y, pw, ph] = view.read(cx).sheet.rect;
        w.dispatch_event(ScrollEvent { position: mouse([x + pw/2., y + ph/2.]), delta: ScrollDelta::Lines(point(0., -20.)), ..Default::default() }.to_platform_input(), cx);
        draw(w, cx);
        let color_y = y + 40. + view.read(cx).sheet_height(Group::Arrow) - 17.5 + view.read(cx).sheet.scroll.offset().y.as_f32();
        click(w, cx, Left, [x + pw - 28., color_y]);
        let input = view.read(cx).sheet.color.clone().expect("narrow custom color");
        draw(w, cx);
        let normal = view.read(cx).sheet.submenu_bounds.get().unwrap();
        assert_eq!(normal.size, size(px(240.), px(40.)));
        assert!(normal.left() >= px(8.) && normal.right() <= px(312.));
        capture(w, "narrow-hex-normal");
        input.update(cx, |i, cx| i.set_value("#bad", w, cx));
        press_key(w, cx, "enter");
        draw(w, cx);
        assert_eq!(view.read(cx).sheet.submenu_bounds.get(), Some(normal));
        assert!(input.read(cx).focus_handle(cx).is_focused(w));
        capture(w, "narrow-hex-invalid");
        report.push(serde_json::json!({"narrowHexPopup":[normal.origin.x.as_f32(),normal.origin.y.as_f32(),normal.size.width.as_f32(),normal.size.height.as_f32()],"fixedBounds":true}));
    })
    .unwrap();
    std::fs::write(
        out.join("checks.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
}
async fn hex_correction(
    view: &Entity<CaptureEditor>,
    out: &Path,
    standard: Rect,
    cx: &mut AsyncWindowContext,
    report: &mut Vec<serde_json::Value>,
) {
    let (input, normal) = cx
        .update(|w, cx| {
            setup(view, w, cx, standard);
            press_key(w, cx, "q");
            press_key(w, cx, "q");
            let [x, y, pw, _] = view.read(cx).sheet.rect;
            let color_y = y + 40. + view.read(cx).sheet_height(Group::Arrow) - 17.5;
            click(w, cx, Left, [x + pw - 28., color_y]);
            let input = view.read(cx).sheet.color.clone().unwrap();
            draw(w, cx);
            let normal = view.read(cx).sheet.submenu_bounds.get().unwrap();
            screenshot(w, &out.join("hex-normal.png"));
            input.update(cx, |i, cx| i.set_value("#bad", w, cx));
            press_key(w, cx, "enter");
            assert!(view.read(cx).sheet.color_error);
            assert_eq!(view.read(cx).sheet.submenu_bounds.get(), Some(normal));
            screenshot(w, &out.join("hex-invalid.png"));
            (input, normal)
        })
        .unwrap();
    cx.update(|w, cx| input.update(cx, |i, cx| i.replace_all("#236bad", w, cx)))
        .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        draw(w, cx);
        assert!(
            !view.read(cx).sheet.color_error,
            "editing must clear the previous validation error"
        );
        assert_eq!(input.read(cx).value().as_str(), "#236bad");
        assert!(input.read(cx).focus_handle(cx).is_focused(w));
        assert_eq!(view.read(cx).sheet.submenu_bounds.get(), Some(normal));
        screenshot(w, &out.join("hex-correcting.png"));
        screenshot(w, &out.join("hex.png"));
        press_key(w, cx, "enter");
        assert_eq!(view.read(cx).style.color, [35, 107, 173, 255]);
        assert!(view.read(cx).sheet.color.is_none());
    })
    .unwrap();
    report.push(serde_json::json!({"hexChangeClearsError":true,"focusRetained":true,"popup":[normal.origin.x.as_f32(),normal.origin.y.as_f32(),normal.size.width.as_f32(),normal.size.height.as_f32()]}));
}

fn motion(view: &Entity<CaptureEditor>, out: &Path, standard: Rect, w: &mut Window, cx: &mut App) {
    let mut frames = vec![];
    let dir = out.join("motion");
    std::fs::create_dir_all(&dir).unwrap();
    let start = Instant::now();
    setup(view, w, cx, standard);
    view.update(cx, |v, _| {
        v.reduced = false;
        v.sheet.clock = Some(start);
    });
    press_key(w, cx, "q");
    press_key(w, cx, "q");
    let bar = view.read(cx).compact_anchor(Group::Arrow, w).0;
    let initial = view.read(cx).sheet.rect;
    let mut turn = 0.;
    for i in 0..=50 {
        let tick = i * 20;
        view.update(cx, |v, _| {
            v.sheet.clock = Some(start + Duration::from_millis(tick))
        });
        let key = match i {
            5 => Some("s"),
            9 => Some("w"),
            20 => Some("e"),
            30 => Some("r"),
            40 => Some("a"),
            _ => None,
        };
        // Compare retargeting at the same presentation time, not against an older frame.
        draw(w, cx);
        let present = view.read(cx).sheet.rect;
        if let Some(key) = key {
            press_key(w, cx, key);
            let v = view.read(cx);
            assert_eq!(
                &present[..2],
                &v.sheet.rect[..2],
                "retarget jumped at {tick}ms"
            );
            assert_eq!(v.sheet.rect[3], v.sheet_height(v.group()) + 52.);
            assert_eq!(
                key,
                ["q", "w", "e", "r", "a", "s"][v.group().slot() as usize]
            );
        }
        let v = view.read(cx);
        let rect = v.sheet.rect;
        if i == 9 {
            turn = rect[0];
            assert!(turn > initial[0] && turn < initial[0] + 255.);
        } else if i == 10 {
            assert!(rect[0] < turn && rect[0] > initial[0] + 51.);
        }
        assert_eq!(bar, v.compact_anchor(v.group(), w).0);
        if i == 7 {
            let was = view.read(cx).style.letters;
            click(w, cx, Left, [rect[0] + 220., rect[1] + 57.]);
            assert_ne!(view.read(cx).style.letters, was, "moving panel hit");
            click(w, cx, Left, [rect[0] + 105., rect[1] + 57.]);
        }
        frames.push(serde_json::json!({"ms":tick,"group":view.read(cx).group().slot(),"rect":rect,"bar":bar}));
        let img = w.render_to_image().unwrap();
        image::imageops::crop_imm(&img, 200, 240, 720, 450)
            .to_image()
            .save(dir.join(format!("{i:03}.png")))
            .unwrap();
    }
    view.update(cx, |v, _| {
        v.sheet.clock = None;
        v.reduced = true;
    });
    press_key(w, cx, "q");
    assert_eq!(view.read(cx).sheet.rect, initial);
    std::fs::write(
        out.join("motion.json"),
        serde_json::to_vec_pretty(&frames).unwrap(),
    )
    .unwrap();
}

#[cfg(windows)]
async fn live_motion(
    view: &Entity<CaptureEditor>,
    out: &Path,
    standard: Rect,
    cx: &mut AsyncWindowContext,
) {
    let (hwnd, start, x) = cx
        .update(|w, cx| {
            setup(view, w, cx, standard);
            press_key(w, cx, "q");
            press_key(w, cx, "q");
            let x = view.read(cx).sheet.rect[0];
            view.update(cx, |v, _| v.reduced = false);
            let start = Instant::now();
            press_key(w, cx, "s");
            (native::hwnd(w).unwrap(), start, x)
        })
        .unwrap();
    let mut samples = vec![];
    // Give the hidden HWND paint opportunities without explicitly invalidating the view.
    for _ in 0..16 {
        cx.background_executor()
            .timer(Duration::from_millis(14))
            .await;
        pin_transition::pulse(hwnd);
        let rect = cx.update(|_, cx| view.read(cx).sheet.rect).unwrap();
        samples.push((start.elapsed().as_micros() as u64, rect));
    }
    std::fs::write(
        out.join("wall-microseconds.json"),
        serde_json::to_vec_pretty(&samples).unwrap(),
    )
    .unwrap();
    assert!(samples.iter().any(|(_, r)| r[0] > x && r[0] < x + 255.));
    assert!(samples.windows(2).all(|p| p[0].1[0] <= p[1].1[0]));
    assert_eq!(samples.last().unwrap().1[0], x + 255.);
}

fn full_size(
    view: &Entity<CaptureEditor>,
    out: &Path,
    standard: Rect,
    w: &mut Window,
    cx: &mut App,
    report: &mut Vec<serde_json::Value>,
) {
    let capture = |w: &mut Window, name: &str| screenshot(w, &out.join(format!("{name}.png")));
    setup(view, w, cx, standard);
    view.update(cx, |v, _| {
        v.recording_handler = Some(Rc::new(|_, _| Ok(())))
    });
    draw(w, cx);
    let bar = view.read(cx).compact_anchor(Group::Arrow, w).0;
    capture(w, "bar");
    press_key(w, cx, "q");
    press_key(w, cx, "q");
    for (i, key) in ["q", "w", "e", "r", "a", "s"].into_iter().enumerate() {
        if i > 0 {
            press_key(w, cx, key);
        }
        let g = Group::BUTTONS[i];
        let v = view.read(cx);
        assert_eq!(v.parameters, Some(g));
        assert_eq!(v.compact_anchor(g, w).0, bar);
        let rect = v.sheet.rect;
        report.push(serde_json::json!({"key":key,"rect":rect,"bar":bar}));
        capture(w, key);
        if g == Group::Text {
            click(w, cx, Left, [rect[0] + 140., rect[1] + 57.]);
            assert!(view.read(cx).compact.fonts);
            capture(w, "fonts");
            press_key(w, cx, "escape");
        }
    }
    click(w, cx, Left, [bar[0] + 477., bar[1] + 22.]);
    assert!(view.read(cx).compact.popup.is_some());
    capture(w, "save");
    press_key(w, cx, "escape");
    setup(
        view,
        w,
        cx,
        Rect {
            y: 510.,
            height: 175.,
            ..standard
        },
    );
    press_key(w, cx, "w");
    press_key(w, cx, "w");
    capture(w, "upper");
    let (bar, _, above) = view.read(cx).compact_anchor(Group::Region, w);
    assert!(above);
    let start = Instant::now();
    view.update(cx, |v, _| {
        v.reduced = false;
        v.sheet.clock = Some(start);
    });
    for (key, ms) in [("r", 0), ("w", 60)] {
        view.update(cx, |v, _| {
            v.sheet.clock = Some(start + Duration::from_millis(ms))
        });
        draw(w, cx);
        let x = view.read(cx).sheet.rect[0];
        press_key(w, cx, key);
        let v = view.read(cx);
        assert_eq!(v.sheet.rect[0], x);
        assert_eq!(v.sheet.rect[1] + v.sheet.rect[3], bar[1] - 8.);
        assert_eq!(v.sheet.rect[3], v.sheet_height(v.group()) + 52.);
    }
    view.update(cx, |v, _| {
        v.sheet.clock = None;
        v.reduced = true;
    });
    draw(w, cx);
    click(w, cx, Left, [bar[0] + 477., bar[1] + 22.]);
    capture(w, "upper-save");
    press_key(w, cx, "escape");
    setup(view, w, cx, standard);
    press_key(w, cx, "q");
    press_key(w, cx, "q");
    let [x, y, _, _] = view.read(cx).sheet.rect;
    drag(w, cx, [x + 135., y + 18.], [x + 240., y + 50.]);
    capture(w, "dragged");
    assert_eq!(view.read(cx).sheet.rect[0], x + 105.);
    assert_eq!(view.read(cx).doc.selection, standard);
    assert!(view.read(cx).doc.objects.is_empty());
    if !view.read(cx).night {
        motion(view, out, standard, w, cx);
    }
    setup(view, w, cx, standard);
    press_key(w, cx, "q");
    press_key(w, cx, "q");
    let [x, y, _, _] = view.read(cx).sheet.rect;
    click(w, cx, Left, [x + 243., y + 139.]);
    let input = view.read(cx).measure_input().expect("number editor");
    input.update(cx, |i, cx| i.set_value("16", w, cx));
    draw(w, cx);
    capture(w, "value");
    press_key(w, cx, "enter");
    assert_eq!(view.read(cx).style.width, 16.);
    click(w, cx, Left, [x + 243., y + 139.]);
    let input = view.read(cx).measure_input().unwrap();
    input.update(cx, |i, cx| i.set_value("23", w, cx));
    press_key(w, cx, "escape");
    assert_eq!(view.read(cx).style.width, 16.);
    assert_eq!(view.read(cx).parameters, Some(Group::Arrow));
    drag(w, cx, [x + 100., y + 174.], [x + 143., y + 174.]);
    assert!(
        (19.0..40.).contains(
            &view
                .read(cx)
                .field_value(Group::Arrow, properties::Field::Opacity)
        )
    );
    let before = view
        .read(cx)
        .field_value(Group::Arrow, properties::Field::Opacity);
    press_key(w, cx, "right");
    assert_eq!(
        view.read(cx)
            .field_value(Group::Arrow, properties::Field::Opacity),
        before + 1.
    );
    click(w, cx, Left, [x + 272., y + 221.]);
    assert!(view.read(cx).scrub.is_none());
    let input = view.read(cx).sheet.color.clone().unwrap();
    let before = view.read(cx).style.color;
    draw(w, cx);
    capture(w, "hex-normal");
    let normal = view.read(cx).sheet.submenu_bounds.get().unwrap();
    assert_eq!(normal.size, size(px(240.), px(40.)));
    input.update(cx, |i, cx| i.set_value("#bad", w, cx));
    press_key(w, cx, "enter");
    assert!(view.read(cx).sheet.color_error);
    assert!(view.read(cx).sheet.color.is_some());
    assert_eq!(view.read(cx).style.color, before);
    draw(w, cx);
    assert_eq!(input.read(cx).value().as_str(), "#bad");
    assert!(input.read(cx).focus_handle(cx).is_focused(w));
    assert_eq!(view.read(cx).sheet.submenu_bounds.get(), Some(normal));
    capture(w, "hex-invalid");
    input.update(cx, |i, cx| i.set_value("#236bad", w, cx));
    draw(w, cx);
    assert!(input.read(cx).focus_handle(cx).is_focused(w));
    assert_eq!(view.read(cx).sheet.submenu_bounds.get(), Some(normal));
    capture(w, "hex");
    press_key(w, cx, "enter");
    assert_eq!(view.read(cx).style.color, [35, 107, 173, 255]);
    assert!(view.read(cx).sheet.color.is_none());
    assert!(!view.read(cx).sheet.color_error);
    report.push(serde_json::json!({"hexPopup":[normal.origin.x.as_f32(),normal.origin.y.as_f32(),normal.size.width.as_f32(),normal.size.height.as_f32()],"invalidRetained":"#bad","focused":true,"corrected":"#236bad","fixedBounds":true}));
    let bar = view.read(cx).compact_anchor(Group::Text, w).0;
    click(w, cx, Left, [bar[0] + 234., bar[1] + 21.]);
    assert_eq!(view.read(cx).parameters, Some(Group::Text));
    let [x, y, _, _] = view.read(cx).sheet.rect;
    click(w, cx, Left, [x + 105., y + 57.]);
    click(w, cx, Left, [500., 105.]);
    assert!(!view.read(cx).compact.fonts && view.read(cx).text_target.is_none());
    assert_eq!(view.read(cx).parameters, Some(Group::Text));
    click(w, cx, Left, [x + 105., y + 57.]);
    press_key(w, cx, "down");
    press_key(w, cx, "enter");
    assert_eq!(view.read(cx).style.font_family, properties::FONTS[1]);
    assert_eq!(view.read(cx).doc.selection, standard);
    assert!(view.read(cx).doc.objects.is_empty());
    report.push(serde_json::json!({
        "check":"number, slider, arrow step, hex, popup isolation, font, tool switch, drag",
        "ok":true
    }));
}
