mod browser_readonly;
use super::*;
use ::windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        Graphics::Gdi::{CreateBitmap, DeleteObject, HBITMAP, HGDIOBJ, UpdateWindow},
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, DispatchMessageW, GetWindowRect, MSG, PM_REMOVE,
                PeekMessageW, STM_SETIMAGE, SW_SHOWNOACTIVATE, SendMessageW, ShowWindow,
                TranslateMessage, WINDOW_STYLE, WS_BORDER, WS_CHILD, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
            },
        },
    },
    core::w,
};
use std::os::windows::process::CommandExt;
use std::{
    fs,
    path::PathBuf,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

fn output() -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os("AMEOW_CAPTURE_PROBE_OUTPUT")
            .expect("set AMEOW_CAPTURE_PROBE_OUTPUT to a dedicated evidence directory"),
    );
    assert!(path.is_absolute(), "probe output must be absolute");
    fs::create_dir_all(&path).unwrap();
    path
}

struct Window(HWND);
struct Bitmap(HBITMAP);
impl Drop for Bitmap {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
    }
}
fn marker(hwnd: HWND, rgba: [u8; 4]) -> Bitmap {
    let bgra = [rgba[2], rgba[1], rgba[0], 0].repeat(40 * 30);
    let bitmap = Bitmap(unsafe { CreateBitmap(40, 30, 1, 32, Some(bgra.as_ptr().cast())) });
    assert!(!bitmap.0.0.is_null());
    unsafe {
        SendMessageW(
            hwnd,
            STM_SETIMAGE,
            Some(WPARAM(0)),
            Some(LPARAM(bitmap.0.0 as isize)),
        );
    }
    bitmap
}
impl Drop for Window {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}
fn bounds(hwnd: HWND) -> PixelRect {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r) }.unwrap();
    PixelRect {
        x: r.left,
        y: r.top,
        width: (r.right - r.left) as u32,
        height: (r.bottom - r.top) as u32,
    }
}

#[test]
#[ignore = "owned helper process; invoked only by capture_native_fixture"]
fn fixture_window() {
    assert_eq!(
        std::env::var("AMEOW_CAPTURE_FIXTURE_CHILD").as_deref(),
        Ok("1")
    );
    let out = output();
    let dpi = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    assert!(!dpi.0.is_null());
    let display = displays()
        .unwrap()
        .into_iter()
        .find(|m| m.physical.contains(0, 0))
        .unwrap();
    let x = display.physical.x + 40;
    let y = display.physical.y + 60;
    let window = Window(
        unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("STATIC"),
                w!("Ameow owned capture fixture"),
                WS_POPUP | WS_BORDER,
                x,
                y,
                360,
                220,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap(),
    );
    let button = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("BUTTON"),
            w!("Capture fixture button"),
            WS_CHILD | WS_VISIBLE,
            20,
            65,
            210,
            36,
            Some(window.0),
            None,
            None,
            None,
        )
    }
    .unwrap();
    let edit = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("EDIT"),
            w!("Owned edit text"),
            WS_CHILD | WS_VISIBLE | WS_BORDER,
            20,
            115,
            300,
            32,
            Some(window.0),
            None,
            None,
            None,
        )
    }
    .unwrap();
    let red = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(14),
            20,
            15,
            40,
            30,
            Some(window.0),
            None,
            None,
            None,
        )
    }
    .unwrap();
    let blue = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(14),
            80,
            15,
            40,
            30,
            Some(window.0),
            None,
            None,
            None,
        )
    }
    .unwrap();
    let red_bitmap = marker(red, [240, 32, 16, 255]);
    let blue_bitmap = marker(blue, [16, 96, 240, 255]);
    unsafe {
        let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
        let _ = UpdateWindow(window.0);
    }
    let ready = serde_json::json!({
        "pid":std::process::id(), "hwnd":window.0.0 as isize,
        "window":bounds(window.0), "button":bounds(button), "edit":bounds(edit),
        "red":bounds(red), "blue":bounds(blue),
        "no_activate":true, "mouse_input":false,
    });
    fs::write(
        out.join("fixture-ready.tmp"),
        serde_json::to_vec_pretty(&ready).unwrap(),
    )
    .unwrap();
    fs::rename(
        out.join("fixture-ready.tmp"),
        out.join("fixture-ready.json"),
    )
    .unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end && !out.join("fixture-stop").exists() {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    drop(window);
    drop(red_bitmap);
    drop(blue_bitmap);
    unsafe {
        let _ = SetThreadDpiAwarenessContext(dpi);
    }
}

struct Helper {
    child: Child,
    output: PathBuf,
}
impl Drop for Helper {
    fn drop(&mut self) {
        let _ = fs::write(self.output.join("fixture-stop"), b"stop");
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn center(r: PixelRect) -> (i32, i32) {
    (r.x + r.width as i32 / 2, r.y + r.height as i32 / 2)
}
fn sample(image: &PixelImage, bounds: PixelRect, rect: PixelRect) -> [u8; 4] {
    let (x, y) = center(rect);
    let offset = ((y - bounds.y) as usize * image.width as usize + (x - bounds.x) as usize) * 4;
    image.rgba[offset..offset + 4].try_into().unwrap()
}

#[test]
#[ignore = "real desktop/UIA proof; requires AMEOW_CAPTURE_PROBE_OUTPUT, changes no clipboard"]
fn capture_native_fixture() {
    let out = output();
    assert!(
        !out.join("fixture-ready.json").exists(),
        "choose a fresh output directory"
    );
    assert!(
        !out.join("fixture-stop").exists(),
        "choose a fresh output directory"
    );
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "screen_capture::windows_probe::fixture_window",
            "--ignored",
            "--nocapture",
        ])
        .env("AMEOW_CAPTURE_FIXTURE_CHILD", "1")
        .creation_flags(0x08000000)
        .spawn()
        .unwrap();
    let mut helper = Helper {
        child,
        output: out.clone(),
    };
    let end = Instant::now() + Duration::from_secs(5);
    while !out.join("fixture-ready.json").exists() {
        assert!(Instant::now() < end, "fixture did not become ready");
        assert!(
            helper.child.try_wait().unwrap().is_none(),
            "fixture exited early"
        );
        thread::sleep(Duration::from_millis(10));
    }
    let ready: serde_json::Value =
        serde_json::from_slice(&fs::read(out.join("fixture-ready.json")).unwrap()).unwrap();
    let rect = |key| serde_json::from_value::<PixelRect>(ready[key].clone()).unwrap();
    let window = rect("window");
    let hwnd = ready["hwnd"].as_i64().unwrap() as isize;
    let mut results = Vec::new();
    for key in ["button", "edit"] {
        let expected = rect(key);
        let (x, y) = center(expected);
        let candidates = candidates_at(x, y).expect("native UIA lookup failed");
        let matches = candidates
            .iter()
            .any(|c| c.is_element && c.window_id == Some(hwnd) && c.bounds == expected);
        let evidence: Vec<_> = candidates.iter().map(|c| serde_json::json!({
            "bounds":c.bounds, "label":c.label, "window_id":c.window_id, "is_element":c.is_element,
        })).collect();
        results.push(serde_json::json!({"control":key, "expected":expected, "matched":matches, "candidates":evidence}));
    }
    let snapshot = capture_desktop().expect("GDI desktop capture failed");
    let crop = snapshot.crop(window).expect("owned window crop failed");
    let red = sample(&crop, window, rect("red"));
    let blue = sample(&crop, window, rect("blue"));
    let png = out.join("owned-fixture.png");
    image::save_buffer_with_format(
        &png,
        &crop.rgba,
        crop.width,
        crop.height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();
    let mut wgc_ok = true;
    let wgc = if std::env::var_os("AMEOW_CAPTURE_PROBE_WGC").as_deref()
        == Some(std::ffi::OsStr::new("1"))
    {
        let mut attempts = Vec::new();
        for attempt in 1..=3 {
            let result = match capture_window(hwnd) {
                Ok(frame) => {
                    let name = if attempt == 1 {
                        "owned-fixture-wgc.png".into()
                    } else {
                        format!("owned-fixture-wgc-{attempt}.png")
                    };
                    let path = out.join(name);
                    image::save_buffer_with_format(
                        &path,
                        &frame.rgba,
                        frame.width,
                        frame.height,
                        image::ColorType::Rgba8,
                        image::ImageFormat::Png,
                    )
                    .unwrap();
                    let mut matched = frame.width == window.width && frame.height == window.height;
                    let samples = if matched {
                        let r = sample(&frame, window, rect("red"));
                        let b = sample(&frame, window, rect("blue"));
                        matched = r == [240, 32, 16, 255] && b == [16, 96, 240, 255];
                        serde_json::json!({"red_rgba":r, "blue_rgba":b})
                    } else {
                        serde_json::Value::Null
                    };
                    wgc_ok &= matched;
                    serde_json::json!({"attempt":attempt, "status":"captured", "width":frame.width, "height":frame.height, "samples":samples, "matched":matched, "image":path})
                }
                Err(error) => {
                    wgc_ok = false;
                    serde_json::json!({"attempt":attempt, "status":"error", "error":error})
                }
            };
            attempts.push(result);
        }
        serde_json::json!({"status":if wgc_ok {"captured"} else {"failed"}, "matched":wgc_ok, "required_captures":3, "attempts":attempts})
    } else {
        serde_json::json!({"status":"not_requested"})
    };
    let mappings: Vec<_> = displays().unwrap().into_iter().map(|m| serde_json::json!({
        "id":m.id, "physical":m.physical,
        "logical":{"x":m.logical.x,"y":m.logical.y,"width":m.logical.width,"height":m.logical.height},
        "scale_x":m.scale_x, "scale_y":m.scale_y,
    })).collect();
    let report = serde_json::json!({
        "schema":1, "fixture_pid":ready["pid"], "runner_pid":std::process::id(),
        "native_source":"GDI desktop snapshot and UIAutomation8 raw view",
        "window":window, "desktop":snapshot.bounds, "controls":results, "displays":mappings,
        "red_rgba":red, "blue_rgba":blue, "image":png, "wgc":wgc,
        "clipboard":"untouched", "mouse_input":false, "activation_requested":false,
        "scope":"owned Win32 controls only; no browser coverage or human OS input",
    });
    fs::write(
        out.join("report.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    assert!(
        results.iter().all(|r| r["matched"] == true),
        "internal target mismatch; see report.json"
    );
    assert_eq!(red, [240, 32, 16, 255], "red marker mismatch");
    assert_eq!(blue, [16, 96, 240, 255], "blue marker mismatch");
    assert_eq!((crop.width, crop.height), (window.width, window.height));
    assert!(wgc_ok, "requested WGC source proof failed; see report.json");
    drop(helper);
}
