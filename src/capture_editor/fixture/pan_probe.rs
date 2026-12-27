use super::*;
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::{Input::KeyboardAndMouse::GetCapture, WindowsAndMessaging::*},
};

// Deliver messages only to our own invisible window. GPUI reads Shift from
// the keyboard rather than wParam, so supply that bit at the editor boundary.
fn post(cx: &mut AsyncWindowContext, msg: u32, buttons: usize, x: i32, y: i32) {
    cx.update(|w, _| {
        let hwnd = native::hwnd(w).unwrap();
        let coord = |v: i32| (v as f32 * w.scale_factor()).round() as i16 as u16 as isize;
        unsafe {
            assert!(
                !w.is_visible()
                    && !IsWindowVisible(hwnd).as_bool()
                    && GetForegroundWindow() != hwnd
            );
            PostMessageW(
                Some(hwnd),
                msg,
                WPARAM(buttons),
                LPARAM(coord(x) | (coord(y) << 16)),
            )
            .unwrap();
        }
    })
    .unwrap();
}
pub(super) fn proof(w: &mut Window, out: &Path, name: &str, thumbnail: bool) {
    let raster = w.render_to_image().unwrap();
    for (mode, image) in [
        ("light", native::pin_shadow_evidence(w, &raster)),
        ("dark", native::pin_dark(w, &raster)),
    ] {
        image
            .unwrap()
            .save(out.join(format!("{name}-{mode}.png")))
            .unwrap();
    }
    let info = native::pin_shadow_receipt(w).unwrap();
    assert_eq!(info["thumbnail"], thumbnail);
    assert_eq!(info["uploadedCurrentPixels"], true);
    assert_eq!(info["shadowVisible"], false);
    std::fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&info).unwrap(),
    )
    .unwrap();
}
pub(super) async fn check(
    view: &Entity<CaptureEditor>,
    out: &Path,
    cx: &mut AsyncWindowContext,
    full: &image::RgbaImage,
) {
    use selection_fixture::press_key;
    let original = cx
        .update(|w, cx| {
            proof(w, out, "full", false);
            view.update(cx, |v, _| v.render_pixels(false).unwrap().rgba)
        })
        .unwrap();
    post(cx, WM_RBUTTONDOWN, 2, 189, 59);
    post(cx, WM_MOUSEMOVE, 2, 249, 119);
    post(cx, WM_RBUTTONUP, 0, 249, 119);
    frame(cx).await;
    cx.update(|w, cx| {
        assert_eq!(w.viewport_size(), size(px(60.), px(60.)));
        proof(w, out, "custom", false);
        view.update(cx, |v, _| v.viewer.fixture_shift = true);
    })
    .unwrap();
    let mut samples = vec![];
    for (name, msg, buttons, x, y, expected_x, expected_y, held) in [
        ("down", WM_LBUTTONDOWN, 5, 30, 30, 189, 59, true),
        ("inside", WM_MOUSEMOVE, 5, 20, 25, 199, 64, true),
        ("leave", 0x02a3, 0, 0, 0, 199, 64, true),
        ("outside1", WM_MOUSEMOVE, 5, -15, 20, 234, 69, true),
        ("outside2", WM_MOUSEMOVE, 1, -70, 15, 289, 74, true),
        ("back", WM_MOUSEMOVE, 1, 15, 20, 204, 69, true),
        ("outside3", WM_MOUSEMOVE, 1, 110, 10, 109, 79, true),
        ("up", WM_LBUTTONUP, 0, 120, 12, 99, 77, false),
        ("idle", WM_MOUSEMOVE, 0, 8, 9, 99, 77, false),
    ] {
        post(cx, msg, buttons, x, y);
        frame(cx).await;
        let sample = cx
            .update(|w, cx| {
                let v = view.read(cx);
                let captured = unsafe { GetCapture() } == native::hwnd(w).unwrap();
                let image = w.render_to_image().unwrap();
                image.save(out.join(format!("{name}.png"))).unwrap();
                let origin = v.viewer.image(w.viewport_size()).origin;
                let source = [-origin.x.as_f32(), -origin.y.as_f32()];
                let scale = w.scale_factor();
                let exact = if scale == 1. {
                    image
                        == image::imageops::crop_imm(full, expected_x, expected_y, 60, 60)
                            .to_image()
                } else {
                    (source[0] - expected_x as f32).abs() <= 1.
                        && (source[1] - expected_y as f32).abs() <= 1.
                };
                let busy = v.viewer.busy();
                serde_json::json!({
                    "event":name, "x":x, "y":y, "captured":captured, "busy":busy,
                    "source":source, "expected":[expected_x,expected_y], "dpi":scale,
                    "passed":exact && busy==held && captured==held
                })
            })
            .unwrap();
        samples.push(sample);
        std::fs::write(
            out.join("route.json"),
            serde_json::to_vec_pretty(&samples).unwrap(),
        )
        .unwrap();
    }
    let mut cleanup = vec![];
    for kind in [
        "capture-loss",
        "cancel-mode",
        "escape",
        "button-lost",
        "blur",
    ] {
        let before = cx.update(|w, _| w.render_to_image().unwrap()).unwrap();
        post(cx, WM_LBUTTONDOWN, 5, 30, 30);
        post(cx, WM_MOUSEMOVE, 5, 10, 20);
        frame(cx).await;
        cx.update(|w, cx| {
            assert!(view.read(cx).viewer.busy());
            assert!(before != w.render_to_image().unwrap());
            assert_eq!(unsafe { GetCapture() }, native::hwnd(w).unwrap());
        })
        .unwrap();
        match kind {
            "capture-loss" => cx
                .update(|w, _| native::release_overlay_capture(w))
                .unwrap(),
            "cancel-mode" => post(cx, WM_CANCELMODE, 0, 0, 0),
            "escape" => cx
                .update(|w, cx| {
                    press_key(w, cx, "escape");
                })
                .unwrap(),
            "button-lost" => post(cx, WM_MOUSEMOVE, 0, -25, 5),
            _ => cx
                .update(|w, cx| {
                    view.update(cx, |v, cx| {
                        v.pin_focus_lost(w);
                        cx.notify();
                    })
                })
                .unwrap(),
        }
        frame(cx).await;
        let clean = cx
            .update(|w, cx| {
                let busy = view.read(cx).viewer.busy();
                let captured = unsafe { GetCapture() } == native::hwnd(w).unwrap();
                let restored = before == w.render_to_image().unwrap();
                serde_json::json!({
                    "case":kind, "busy":busy, "captured":captured, "restored":restored,
                    "passed":restored && !busy && !captured
                })
            })
            .unwrap();
        cleanup.push(clean);
        post(cx, WM_MOUSEMOVE, 1, 4, 5);
        post(cx, WM_LBUTTONUP, 0, 4, 5);
        frame(cx).await;
        cx.update(|w, cx| {
            assert!(!view.read(cx).viewer.busy());
            assert_eq!(before, w.render_to_image().unwrap());
        })
        .unwrap();
    }
    std::fs::write(
        out.join("cleanup.json"),
        serde_json::to_vec_pretty(&cleanup).unwrap(),
    )
    .unwrap();
    post(cx, WM_RBUTTONDOWN, 2, 20, 20);
    post(cx, WM_RBUTTONUP, 0, 20, 20);
    frame(cx).await;
    cx.update(|_, cx| {
        view.read(cx)
            .pin_menu
            .unwrap()
            .update(cx, |_, popup, cx| {
                assert!(!popup.is_visible());
                popup.refresh();
                let _ = popup.draw(cx);
                screenshot(popup, &out.join("custom-menu.png"));
                press_key(popup, cx, "escape");
            })
            .unwrap();
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, cx| {
        view.update(cx, |v, _| {
            v.viewer.fixture_shift = false;
            assert!(original == v.render_pixels(false).unwrap().rgba);
        });
        press_key(w, cx, "r");
    })
    .unwrap();
    frame(cx).await;
    cx.update(|w, _| assert_eq!(w.render_to_image().unwrap(), *full))
        .unwrap();
    assert!(
        samples.iter().all(|s| s["passed"] == true),
        "pan routing failed"
    );
    assert!(
        cleanup.iter().all(|s| s["passed"] == true),
        "pan cleanup failed"
    );
}

// Last operation in the isolated square fixture. No system close messages.
pub(super) async fn close_while_dragging(
    view: &Entity<CaptureEditor>,
    out: &Path,
    cx: &mut AsyncWindowContext,
) {
    post(cx, WM_RBUTTONDOWN, 2, 80, 80);
    post(cx, WM_MOUSEMOVE, 2, 140, 140);
    post(cx, WM_RBUTTONUP, 0, 140, 140);
    frame(cx).await;
    cx.update(|_, cx| view.update(cx, |v, _| v.viewer.fixture_shift = true))
        .unwrap();
    post(cx, WM_LBUTTONDOWN, 5, 30, 30);
    post(cx, WM_MOUSEMOVE, 5, -30, 15);
    frame(cx).await;
    for _ in 0..60 {
        if cx.update(|_, cx| view.read(cx).pin_task.is_none()).unwrap() {
            break;
        }
        frame(cx).await;
    }
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let hwnd = native::hwnd(w).unwrap();
            assert!(v.viewer.busy() && unsafe { GetCapture() } == hwnd);
            assert!(v.close(w, cx));
            assert!(!v.viewer.busy() && unsafe { GetCapture() } != hwnd);
            let receipt = serde_json::json!({
                "duringPan":true, "closed":v.closed, "captured":false, "busy":false
            });
            std::fs::write(out.join("close.json"), receipt.to_string()).unwrap();
            cx.quit();
        })
    })
    .unwrap();
}
