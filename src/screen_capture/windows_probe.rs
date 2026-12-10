mod browser_readonly;
use super::*;
use ::windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        Graphics::{
            Dwm::DwmFlush,
            Gdi::{
                CreateBitmap, DeleteObject, HBITMAP, HGDIOBJ, RDW_ALLCHILDREN, RDW_INVALIDATE,
                RDW_UPDATENOW, RedrawWindow,
            },
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, DispatchMessageW, GetWindowRect, MSG, PM_REMOVE,
                PeekMessageW, STM_SETIMAGE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE,
                SWP_NOZORDER, SendMessageW, SetWindowPos, ShowWindow, TranslateMessage,
                WINDOW_STYLE, WS_BORDER, WS_CHILD, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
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
    let background = if std::env::var_os("AMEOW_CAPTURE_LAYERED_FIXTURE").is_some() {
        let back = Window(unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("STATIC"),
                w!("Owned background window"),
                WS_POPUP | WS_BORDER,
                x + 160,
                y + 155,
                260,
                130,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        });
        let button = |label, x, y| unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("BUTTON"),
                label,
                WS_CHILD | WS_VISIBLE,
                x,
                y,
                100,
                24,
                Some(back.0),
                None,
                None,
                None,
            )
            .unwrap()
        };
        let covered = button(w!("Covered button"), 20, 20);
        let exposed = button(w!("Exposed button"), 138, 85);
        unsafe {
            let _ = ShowWindow(back.0, SW_SHOWNOACTIVATE);
        }
        Some((back, bounds(covered), bounds(exposed)))
    } else {
        None
    };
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
    let priority_target = if std::env::var_os("AMEOW_CAPTURE_BRANCH_FIXTURE").is_some() {
        let child = |parent, class, label, x, y, width, height, style| unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                class,
                label,
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                width,
                height,
                Some(parent),
                None,
                None,
                None,
            )
            .unwrap()
        };
        let crowded = child(
            window.0,
            w!("BUTTON"),
            w!("Separate crowded group"),
            4,
            150,
            134,
            61,
            WINDOW_STYLE(7),
        );
        for _ in 0..2100 {
            child(
                crowded,
                w!("BUTTON"),
                w!("Crowded group control"),
                10,
                19,
                90,
                25,
                WINDOW_STYLE(0),
            );
        }
        let target_group = child(
            window.0,
            w!("BUTTON"),
            w!("Target group"),
            178,
            151,
            170,
            60,
            WINDOW_STYLE(7),
        );
        let inner = child(
            target_group,
            w!("BUTTON"),
            w!("Inner group"),
            8,
            8,
            150,
            48,
            WINDOW_STYLE(7),
        );
        Some(bounds(child(
            inner,
            w!("BUTTON"),
            w!("Priority target button"),
            12,
            14,
            110,
            23,
            WINDOW_STYLE(0),
        )))
    } else {
        None
    };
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
        if let Some((back, _, _)) = &background {
            SetWindowPos(
                back.0,
                Some(window.0),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | ::windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE,
            )
            .unwrap();
        }
        // Ready must include the bitmap children, not just the parent's WM_PAINT.
        RedrawWindow(
            Some(window.0),
            None,
            None,
            RDW_ALLCHILDREN | RDW_UPDATENOW | RDW_INVALIDATE,
        )
        .ok()
        .expect("owned fixture redraw failed");
        DwmFlush().expect("owned fixture initial presentation failed");
    }
    let ready = serde_json::json!({
        "pid":std::process::id(), "hwnd":window.0.0 as isize,
        "edit_hwnd":edit.0 as isize,
        "window":bounds(window.0), "button":bounds(button), "edit":bounds(edit),
        "red":bounds(red), "blue":bounds(blue),
        "priority_target": priority_target,
        "background": background.as_ref().map(|(back, covered, exposed)| serde_json::json!({
            "hwnd":back.0.0 as isize,"covered":covered,"exposed":exposed,
        })),
        "no_activate":true, "mouse_input":false,
        "ready_after":"RedrawWindow root and all children, synchronous WM_PAINT, DwmFlush",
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
    let end = Instant::now() + Duration::from_secs(60);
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

fn start_owned_fixture(out: &std::path::Path) -> (Helper, serde_json::Value) {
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
        output: out.to_owned(),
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
    let ready = serde_json::from_slice(&fs::read(out.join("fixture-ready.json")).unwrap()).unwrap();
    (helper, ready)
}

fn elapsed_ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

#[test]
#[ignore = "fixture process for an embedded child owned by a distinct PID"]
fn fixture_embedded_child() {
    use ::windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

    let out = output();
    let parent = HWND(
        std::env::var("AMEOW_CAPTURE_FIXTURE_PARENT")
            .unwrap()
            .parse::<isize>()
            .unwrap() as *mut _,
    );
    let expected_pid: u32 = std::env::var("AMEOW_CAPTURE_FIXTURE_PARENT_PID")
        .unwrap()
        .parse()
        .unwrap();
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(parent, Some(&mut pid)) };
    assert_eq!(pid, expected_pid);
    assert_ne!(pid, std::process::id());
    let dpi = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    assert!(!dpi.0.is_null());
    let create = |label, x| {
        Window(unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("EDIT"),
                label,
                WS_VISIBLE | WS_CHILD | WS_BORDER,
                x,
                152,
                95,
                28,
                Some(parent),
                None,
                None,
                None,
            )
            .unwrap()
        })
    };
    let first = create(w!("Owned embedded edit A"), 20);
    let second = create(w!("Owned embedded edit B"), 139);
    let ready = serde_json::json!({
        "pid": std::process::id(), "first":bounds(first.0), "second":bounds(second.0),
        "first_hwnd":first.0.0 as isize, "second_hwnd":second.0.0 as isize,
    });
    fs::write(
        out.join("embedded.tmp"),
        serde_json::to_vec(&ready).unwrap(),
    )
    .unwrap();
    fs::rename(out.join("embedded.tmp"), out.join("embedded.json")).unwrap();
    let end = Instant::now() + Duration::from_secs(25);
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
    drop((first, second));
    unsafe {
        let _ = SetThreadDpiAwarenessContext(dpi);
    }
}

#[test]
#[ignore = "owned no-activate Win32 host and separate embedded control process"]
fn candidate_embedded_child_owned() {
    use ::windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, HWND_TOP, IsChild,
    };

    let out = output();
    let mut foreground = vec![unsafe { GetForegroundWindow() }];
    let (host, ready) = start_owned_fixture(&out);
    let hwnd = ready["hwnd"].as_i64().unwrap() as isize;
    let embedded_path = out.join("embedded");
    fs::create_dir(&embedded_path).unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "screen_capture::windows_probe::fixture_embedded_child",
            "--ignored",
        ])
        .env("AMEOW_CAPTURE_PROBE_OUTPUT", &embedded_path)
        .env("AMEOW_CAPTURE_FIXTURE_PARENT", hwnd.to_string())
        .env(
            "AMEOW_CAPTURE_FIXTURE_PARENT_PID",
            host.child.id().to_string(),
        )
        .creation_flags(0x08000000)
        .spawn()
        .unwrap();
    let mut embedded = Helper {
        child,
        output: embedded_path.clone(),
    };
    let ready_path = embedded_path.join("embedded.json");
    let end = Instant::now() + Duration::from_secs(5);
    while !ready_path.exists() {
        assert!(
            embedded.child.try_wait().unwrap().is_none(),
            "embedded helper exited early"
        );
        assert!(Instant::now() < end, "embedded helper did not become ready");
        thread::sleep(Duration::from_millis(10));
    }
    let controls: serde_json::Value =
        serde_json::from_slice(&fs::read(ready_path).unwrap()).unwrap();
    assert_eq!(
        controls["pid"].as_u64(),
        Some(u64::from(embedded.child.id()))
    );
    for key in ["first_hwnd", "second_hwnd"] {
        let child_id = controls[key].as_i64().unwrap() as isize;
        let child = HWND(child_id as *mut _);
        assert!(unsafe { IsChild(HWND(hwnd as *mut _), child) }.as_bool());
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(child, Some(&mut pid)) };
        assert_eq!(pid, embedded.child.id());
    }
    let first: PixelRect = serde_json::from_value(controls["first"].clone()).unwrap();
    let second: PixelRect = serde_json::from_value(controls["second"].clone()).unwrap();
    let point = center(first);
    let mut runs = Vec::new();
    for _ in 0..6 {
        let start = Instant::now();
        let (done, completion) = std::sync::mpsc::channel();
        let mut query = super::windows::prepare_owned_fixture_at(
            hwnd,
            host.child.id(),
            Duration::ZERO,
            done,
            move || Some(point),
        )
        .unwrap();
        let window_ms = elapsed_ms(start);
        let initial = query.initial.candidates_at(point.0, point.1);
        assert_eq!(initial.len(), 1);
        assert!(!initial[0].is_element);
        let mut final_snapshot = query.initial.clone();
        let mut first_ms = None;
        let mut second_ms = None;
        let (x, y) = center(second);
        while let Some(snapshot) = query.next_update() {
            if snapshot
                .candidates_at(point.0, point.1)
                .iter()
                .any(|c| c.is_element && c.bounds == first)
            {
                first_ms.get_or_insert_with(|| elapsed_ms(start));
            }
            if snapshot
                .candidates_at(x, y)
                .first()
                .is_some_and(|c| c.is_element && c.bounds == second && c.window_id == Some(hwnd))
            {
                second_ms.get_or_insert_with(|| elapsed_ms(start));
            }
            final_snapshot = snapshot;
        }
        completion.recv_timeout(Duration::from_secs(2)).unwrap();
        let uia_only = query.pending.as_ref().unwrap().provider_snapshot();
        let uia_hits = |(x, y), bounds| {
            uia_only
                .candidates_at(x, y)
                .iter()
                .any(|candidate| candidate.is_element && candidate.bounds == bounds)
        };
        foreground.push(unsafe { GetForegroundWindow() });
        runs.push(serde_json::json!({
            "window_ms":window_ms, "first_ms":first_ms, "second_ms":second_ms,
            "settled_ms":elapsed_ms(start),
            "uia_same_hwnd": [uia_hits(point, first), uia_hits((x, y), second)],
            "first_candidates": final_snapshot.candidates_at(point.0, point.1).iter().map(|c| c.bounds).collect::<Vec<_>>(),
            "second_candidates": final_snapshot.candidates_at(x, y).iter().map(|c| c.bounds).collect::<Vec<_>>(),
            "warnings":final_snapshot.warnings,
        }));
    }
    let new_query = || {
        let (done, completion) = std::sync::mpsc::channel();
        let query = super::windows::prepare_owned_fixture_at(
            hwnd,
            host.child.id(),
            Duration::ZERO,
            done,
            move || Some(point),
        )
        .unwrap();
        (query, completion)
    };
    let has_target = |snapshot: &CandidateSnapshot, rect| {
        snapshot
            .candidates
            .iter()
            .any(|c| c.is_element && c.bounds == rect && c.window_id == Some(hwnd))
    };
    let (mut stale, completion) = new_query();
    let target_seen = stale.next_update().is_some_and(|s| has_target(&s, first));
    let first_id = controls["first_hwnd"].as_i64().unwrap() as isize;
    let first_hwnd = HWND(first_id as *mut _);
    unsafe {
        SetWindowPos(
            first_hwnd,
            Some(HWND_TOP),
            120,
            152,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE,
        )
        .unwrap();
    }
    let moved = bounds(first_hwnd);
    assert_ne!(moved, first);
    assert!(moved.intersection(second).is_some());
    let settled = stale.finish();
    completion.recv_timeout(Duration::from_secs(2)).unwrap();
    let stale_rejected = !has_target(&settled, first) && !has_target(&settled, moved);
    let (covered, completion) = new_query();
    let covered = covered.finish();
    completion.recv_timeout(Duration::from_secs(2)).unwrap();
    let covered_rejected = !has_target(&covered, second);
    foreground.push(unsafe { GetForegroundWindow() });
    for &window in &foreground {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        assert!(![host.child.id(), embedded.child.id(), std::process::id()].contains(&pid));
    }
    fs::write(
        out.join("embedded-report.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "first":first, "second":second, "runs":runs, "parent_pid":host.child.id(),
            "child_pid":embedded.child.id(), "foreground_unchanged_at_checkpoints":foreground.windows(2).all(|pair| pair[0] == pair[1]),
            "own_pid_foreground_at_checkpoints":false,
            "motion_check":{"first_batch_had_original":target_seen,"stale_rejected":stale_rejected,
                "moved":moved,"covered_rejected":covered_rejected,
                "front_still_found":has_target(&covered, moved)},
            "physical_input":false, "desktop_pixels":false,
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(runs.iter().all(|run| run["first_ms"].is_number()
        && run["second_ms"].is_number()
        && run["uia_same_hwnd"] == serde_json::json!([false, false])));
    assert!(target_seen && stale_rejected && covered_rejected && has_target(&covered, moved));
}

#[test]
#[ignore = "no-activate owned Win32 HWND with real accessibility provider, no desktop read"]
fn candidate_priority_owned() {
    let out = output();
    let (helper, ready) = start_owned_fixture(&out);
    let pid = helper.child.id();
    assert_eq!(ready["pid"].as_u64(), Some(u64::from(pid)));
    let hwnd = ready["hwnd"].as_i64().unwrap() as isize;
    let target: PixelRect = serde_json::from_value(ready["priority_target"].clone()).unwrap();
    let (x, y) = center(target);
    let mut runs = Vec::new();
    for attempt in 0..12 {
        let prioritize = matches!(attempt % 4, 0 | 3);
        let start = Instant::now();
        let (done, completion) = std::sync::mpsc::channel();
        let mut preparation =
            super::windows::prepare_owned_fixture_at(hwnd, pid, Duration::ZERO, done, move || {
                prioritize.then_some((x, y))
            })
            .unwrap();
        let initial_ms = elapsed_ms(start);
        let initial = preparation.initial.candidates_at(x, y);
        assert_eq!(initial.len(), 1);
        assert!(!initial[0].is_element);
        let mut first_target_ms = None;
        let mut updates = 0;
        let mut last = preparation.initial.clone();
        while let Some(snapshot) = preparation.next_update() {
            updates += 1;
            if snapshot
                .candidates_at(x, y)
                .iter()
                .any(|c| c.is_element && c.bounds == target)
            {
                first_target_ms.get_or_insert_with(|| elapsed_ms(start));
            }
            last = snapshot;
        }
        completion.recv_timeout(Duration::from_secs(2)).unwrap();
        runs.push(serde_json::json!({
            "prioritize":prioritize,
            "initial_ms": initial_ms, "first_target_ms": first_target_ms,
            "settled_ms":elapsed_ms(start),"updates":updates,
            "visible_candidates":last.candidates_at(x,y).iter().map(|c|c.bounds).collect::<Vec<_>>(),
            "total_candidates":last.candidates.len(),"warnings":last.warnings,
        }));
    }
    fs::write(
        out.join("priority-report.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "target":target,"runs":runs,"provider":"real Win32 accessibility on owned HWND",
            "physical_input":false,"desktop_pixels":false
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(
        runs.iter()
            .filter(|run| run["prioritize"] == true)
            .all(|run| run["first_target_ms"].as_f64().is_some())
    );
}

#[test]
#[ignore = "two no-activate owned windows, explicit test points, real accessibility provider"]
fn candidate_priority_layered_owned() {
    let out = output();
    let (helper, ready) = start_owned_fixture(&out);
    let front = ready["hwnd"].as_i64().unwrap() as isize;
    let back = ready["background"]["hwnd"].as_i64().unwrap() as isize;
    let covered: PixelRect =
        serde_json::from_value(ready["background"]["covered"].clone()).unwrap();
    let exposed: PixelRect =
        serde_json::from_value(ready["background"]["exposed"].clone()).unwrap();
    let (covered_x, covered_y) = center(covered);
    let (exposed_x, exposed_y) = center(exposed);
    let start = Instant::now();
    let (done, completion) = std::sync::mpsc::channel();
    let mut query = super::windows::prepare_owned_roots_at(
        &[front, back],
        helper.child.id(),
        Duration::ZERO,
        done,
        move || Some((exposed_x, exposed_y)),
    )
    .unwrap();
    assert_eq!(
        query.initial.candidates_at(covered_x, covered_y)[0].window_id,
        Some(front)
    );
    assert_eq!(
        query.initial.candidates_at(exposed_x, exposed_y)[0].window_id,
        Some(back)
    );
    let mut batches = Vec::new();
    while let Some(snapshot) = query.next_update() {
        let at_covered = snapshot.candidates_at(covered_x, covered_y);
        assert!(!at_covered.is_empty());
        assert!(at_covered.iter().all(|item| item.window_id == Some(front)));
        let at_exposed = snapshot.candidates_at(exposed_x, exposed_y);
        assert!(at_exposed.iter().all(|item| item.window_id == Some(back)));
        batches.push(serde_json::json!({
            "elapsed_ms":elapsed_ms(start), "covered_count":at_covered.len(),
            "exposed_hit":at_exposed.first().is_some_and(|item| item.is_element && item.bounds == exposed),
            "back_has_covered_element":snapshot.candidates.iter().any(|item| item.is_element && item.window_id == Some(back) && item.bounds == covered),
        }));
    }
    completion.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(batches.iter().any(|batch| batch["exposed_hit"] == true));
    fs::write(
        out.join("layered-report.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "batches":batches, "covered":covered,"exposed":exposed,"physical_input":false,
            "focus_requested":false,"initial_order":"front, back",
        }))
        .unwrap(),
    )
    .unwrap();
}

/// A/B shares the same real UIA walker and its unchanged budgets. A waits after
/// owned pixels (legacy sequencing); B starts before pixels and publishes later.
/// The 32 ms timer simulates host settlement; this test never hides the user's app.
#[test]
#[ignore = "owned NOACTIVATE window/UIA timing; AMEOW_CAPTURE_PROBE_OUTPUT must be fresh"]
fn candidate_preparation_owned_ab() {
    let out = output();
    let (helper, ready) = start_owned_fixture(&out);
    let rect = |key| serde_json::from_value::<PixelRect>(ready[key].clone()).unwrap();
    let window = rect("window");
    let hwnd = ready["hwnd"].as_i64().unwrap() as isize;
    let pid = ready["pid"].as_u64().unwrap() as u32;
    assert_eq!(
        pid,
        helper.child.id(),
        "only the owned fixture may be queried"
    );
    let mut rows = Vec::new();
    for (scenario, delay) in [
        ("native", Duration::ZERO),
        ("controlled_slow_plus_native", Duration::from_millis(350)),
    ] {
        for trial in 0..6 {
            for prepared in [false, true] {
                let run = || -> Result<serde_json::Value, String> {
                    let start = Instant::now();
                    thread::sleep(Duration::from_millis(32));
                    let settled_ms = elapsed_ms(start);
                    let flush_start = Instant::now();
                    unsafe { DwmFlush() }.map_err(|e| e.to_string())?;
                    let flush_ms = elapsed_ms(flush_start);
                    let (sender, receiver) = std::sync::mpsc::channel();
                    let candidate_start;
                    let candidate_prepare_ms;
                    let initial_count;
                    let mut preparation;
                    let pixel_start;
                    let pixels;
                    if prepared {
                        candidate_start = Instant::now();
                        preparation =
                            super::windows::prepare_owned_fixture(hwnd, pid, delay, sender)?;
                        candidate_prepare_ms = elapsed_ms(candidate_start);
                        initial_count = preparation.initial.candidates.len();
                        pixel_start = Instant::now();
                        pixels = capture_region(window)?;
                    } else {
                        pixel_start = Instant::now();
                        pixels = capture_region(window)?;
                        candidate_start = Instant::now();
                        preparation =
                            super::windows::prepare_owned_fixture(hwnd, pid, delay, sender)?;
                        candidate_prepare_ms = elapsed_ms(candidate_start);
                        initial_count = preparation.initial.candidates.len();
                    }
                    let pixels_done = Instant::now();
                    // B can hand image + windows to the editor here, before finish.
                    let initial_ready = Instant::now();
                    let mut delivered_updates = 0;
                    let mut first_internal_ms = None;
                    let candidates = if prepared {
                        let mut latest = preparation.initial.clone();
                        while let Some(update) = preparation.next_update() {
                            delivered_updates += 1;
                            if first_internal_ms.is_none()
                                && update.candidates.iter().any(|c| c.is_element)
                            {
                                first_internal_ms = Some(elapsed_ms(start));
                            }
                            latest = update;
                        }
                        latest
                    } else {
                        let snapshot = preparation.finish();
                        if snapshot.candidates.iter().any(|c| c.is_element) {
                            first_internal_ms = Some(elapsed_ms(start));
                        }
                        snapshot
                    };
                    let all_ready = Instant::now();
                    let completion = receiver.recv_timeout(Duration::from_secs(3));
                    let (provider_finished, provider_ms) = completion.map_err(|e| {
                        format!(
                            "provider completion missing: {e}; warnings={:?}",
                            candidates.warnings
                        )
                    })?;
                    let matched = |key| {
                        candidates.candidates.iter().any(|c| {
                            c.is_element && c.window_id == Some(hwnd) && c.bounds == rect(key)
                        })
                    };
                    let red = sample(&pixels, window, rect("red"));
                    let blue = sample(&pixels, window, rect("blue"));
                    let elements = candidates
                        .candidates
                        .iter()
                        .filter(|c| c.is_element)
                        .count();
                    let correct = matched("button")
                        && matched("edit")
                        && red == [240, 32, 16, 255]
                        && blue == [16, 96, 240, 255]
                        && initial_count == 1
                        && candidates.warnings.is_empty();
                    let ready_at = if prepared { initial_ready } else { all_ready };
                    if trial == 0 && scenario == "native" && prepared {
                        image::save_buffer_with_format(
                            out.join("owned-ab-fixture.png"),
                            &pixels.rgba,
                            pixels.width,
                            pixels.height,
                            image::ColorType::Rgba8,
                            image::ImageFormat::Png,
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    Ok(serde_json::json!({
                        "scenario":scenario, "trial":trial + 1, "path":if prepared {"prepared"} else {"legacy_sequential"},
                        "cache_state":if trial == 0 && scenario == "native" && !prepared {"first_provider_touch_only_not_OS_cold"} else {"subsequent_provider_touch"},
                        "sample_class":if trial == 0 {"first_pair"} else {"warm_pair"},
                        "controlled_delay_ms":delay.as_secs_f64()*1000.,
                        "settle_timer_actual_ms":settled_ms, "dwm_flush_ms":flush_ms,
                        "candidate_start_from_trigger_ms":candidate_start.duration_since(start).as_secs_f64()*1000.,
                        "candidate_prepare_ms":candidate_prepare_ms,
                        "owned_pixels_ms":if prepared {pixels_done.duration_since(pixel_start).as_secs_f64()*1000.} else {candidate_start.duration_since(pixel_start).as_secs_f64()*1000.},
                        "pixels_done_from_trigger_ms":if prepared {pixels_done.duration_since(start).as_secs_f64()*1000.} else {candidate_start.duration_since(start).as_secs_f64()*1000.},
                        "initial_ready_from_trigger_ms":ready_at.duration_since(start).as_secs_f64()*1000.,
                        "all_candidates_from_trigger_ms":all_ready.duration_since(start).as_secs_f64()*1000.,
                        "first_internal_from_trigger_ms":first_internal_ms, "delivered_updates":delivered_updates,
                        "provider_completion_from_trigger_ms":provider_finished.duration_since(start).as_secs_f64()*1000.,
                        "real_provider_ms":provider_ms.as_secs_f64()*1000.,
                        "initial_windows":initial_count, "actual_elements":elements,
                        "button_matched":matched("button"), "edit_matched":matched("edit"),
                        "red_rgba":red, "blue_rgba":blue, "warnings":candidates.warnings,
                        "correct":correct
                    }))
                };
                rows.push(run().unwrap_or_else(|error| serde_json::json!({"scenario":scenario,"trial":trial+1,"path":if prepared {"prepared"} else {"legacy_sequential"},"correct":false,"error":error})));
            }
        }
    }
    let failures = rows.iter().filter(|r| r["correct"] != true).count();
    let mut summaries = Vec::new();
    for scenario in ["native", "controlled_slow_plus_native"] {
        for path in ["legacy_sequential", "prepared"] {
            let mut times: Vec<f64> = rows
                .iter()
                .filter(|r| {
                    r["scenario"] == scenario
                        && r["path"] == path
                        && r["sample_class"] == "warm_pair"
                        && r["correct"] == true
                })
                .filter_map(|r| r["initial_ready_from_trigger_ms"].as_f64())
                .collect();
            times.sort_by(f64::total_cmp);
            summaries.push(serde_json::json!({
                "scenario":scenario, "path":path, "successful_warm_runs":times.len(),
                "initial_ready_median_ms":times.get(times.len()/2),
                "initial_ready_min_ms":times.first(), "initial_ready_max_ms":times.last(),
            }));
        }
    }
    let report = serde_json::json!({
        "schema":1, "scope":"owned 360x220 Win32 fixture only; no full desktop, GPUI first frame or production latency claim",
        "fixture_pid":pid, "runner_pid":std::process::id(), "fixture_hwnd":hwnd,
        "capture_api":"capture_region(window_bounds), never desktop crop",
        "candidate_api":"same production accessible_candidates, one explicitly owned HWND only; no EnumWindows/ElementFromPoint",
        "baseline":"same-binary paired scheduling experiment: legacy sequential order settle, DwmFlush, pixels, UIA worker + wait versus overlapped preparation; shared hardened provider walk and unchanged budgets; not an old/new App comparison",
        "controlled_slow":"350ms artificial pre-provider delay plus separately timed genuine UIA; not a real slow provider measurement",
        "cold_limit":"first provider touch in runner; OS UIA service/cache is not reset; no true cold-cache claim",
        "clipboard":"untouched", "pointer_input":false, "activation_requested":false,
        "errors":failures, "warm_summaries":summaries, "runs":rows,
    });
    fs::write(
        out.join("owned-ab-report.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    drop(helper);
    assert_eq!(failures, 0, "see owned-ab-report.json");
}

#[test]
#[ignore = "owned native geometry/content boundary proof; fresh AMEOW_CAPTURE_PROBE_OUTPUT required"]
fn candidate_preparation_owned_geometry() {
    let out = output();
    let (helper, ready) = start_owned_fixture(&out);
    let window: PixelRect = serde_json::from_value(ready["window"].clone()).unwrap();
    let hwnd = ready["hwnd"].as_i64().unwrap() as isize;
    let pid = ready["pid"].as_u64().unwrap() as u32;
    assert_eq!(pid, helper.child.id());
    let native = HWND(hwnd as *mut std::ffi::c_void);
    let red_rect: PixelRect = serde_json::from_value(ready["red"].clone()).unwrap();
    let frozen = capture_region(window).unwrap();
    let (sender, _receiver) = std::sync::mpsc::channel();
    let preparation =
        super::windows::prepare_owned_fixture(hwnd, pid, Duration::from_millis(350), sender)
            .unwrap();
    unsafe {
        SetWindowPos(
            native,
            None,
            window.x + 8,
            window.y + 8,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    }
    .unwrap();
    let moved = preparation.finish();
    unsafe {
        SetWindowPos(
            native,
            None,
            window.x,
            window.y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    }
    .unwrap();
    unsafe { DwmFlush() }.unwrap();
    let root_changed_rejected = !moved.candidates.iter().any(|c| c.is_element)
        && moved
            .warnings
            .iter()
            .any(|w| w.starts_with("E_CAPTURE_ACCESSIBILITY_CHANGED"));
    let edit_hwnd = HWND(ready["edit_hwnd"].as_i64().unwrap() as isize as *mut std::ffi::c_void);
    let old_edit: PixelRect = serde_json::from_value(ready["edit"].clone()).unwrap();
    let frozen_before_inner_move = capture_region(window).unwrap();
    let (sender, _receiver) = std::sync::mpsc::channel();
    let preparation =
        super::windows::prepare_owned_fixture(hwnd, pid, Duration::from_millis(350), sender)
            .unwrap();
    unsafe {
        SetWindowPos(
            edit_hwnd,
            None,
            20,
            165,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    }
    .unwrap();
    let new_edit = bounds(edit_hwnd);
    let internal_change = preparation.finish();
    let late_inner_bounds_present = internal_change
        .candidates
        .iter()
        .any(|c| c.is_element && c.bounds == new_edit);
    assert_eq!(
        bounds(native),
        window,
        "capture only the still-owned window region"
    );
    unsafe { DwmFlush() }.unwrap();
    let pixels_after_inner_move = capture_region(window).unwrap();
    let pixels_changed_with_static_root =
        frozen_before_inner_move.rgba != pixels_after_inner_move.rgba;
    for (name, pixels) in [
        ("owned-before-inner-move.png", &frozen_before_inner_move),
        ("owned-after-inner-move.png", &pixels_after_inner_move),
    ] {
        image::save_buffer_with_format(
            out.join(name),
            &pixels.rgba,
            pixels.width,
            pixels.height,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .unwrap();
    }
    let report = serde_json::json!({
        "schema":1, "fixture_pid":pid, "root_move_rejected":root_changed_rejected,
        "root_move_warnings":moved.warnings, "frozen_red_rgba":sample(&frozen, window, red_rect),
        "internal_move":{"old":old_edit, "new":new_edit, "late_inner_bounds_present":late_inner_bounds_present, "warnings":internal_change.warnings, "root_bounds_unchanged":bounds(native)==window, "pixels_changed_with_static_root":pixels_changed_with_static_root},
        "hard_boundary":"root identity/geometry checks reject moved roots, but cannot detect in-place layout or pixel changes. Late UIA may describe later content than the frozen image. No atomic pixel/UIA guarantee.",
        "capture_scope":"owned window region only before mutation; never recapture exposed desktop after moving fixture",
        "clipboard":"untouched", "pointer_input":false, "activation_requested":false,
    });
    fs::write(
        out.join("owned-geometry-report.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    drop(helper);
    assert!(root_changed_rejected, "see owned-geometry-report.json");
    assert_eq!(sample(&frozen, window, red_rect), [240, 32, 16, 255]);
    assert_ne!(old_edit, new_edit);
    assert!(
        pixels_changed_with_static_root,
        "controlled internal pixel change did not occur"
    );
    assert!(
        late_inner_bounds_present,
        "dynamic boundary not observed; inspect report, do not claim atomicity"
    );
}

// Rejected experiment: stable timing ranges overlapped; production retains extend.
fn rejected_preallocated_bgra_to_rgba(bgra: &[u8], rgba: &mut [u8]) {
    debug_assert_eq!(bgra.len(), rgba.len());
    debug_assert_eq!(bgra.len() % 4, 0);
    for (target, source) in rgba.chunks_exact_mut(4).zip(bgra.chunks_exact(4)) {
        target.copy_from_slice(&[source[2], source[1], source[0], 255]);
    }
}

#[test]
#[ignore = "rejected BGRA preallocation experiment; synthetic 1080p/4K only, no desktop/UIA"]
fn bgra_conversion_synthetic_ab() {
    let out = output();
    let mut rows = Vec::new();
    let mut errors = 0;
    for (width, height) in [(1920, 1080), (3840, 2160)] {
        let bytes = PixelImage::byte_len(width, height).unwrap();
        let bgra: Vec<u8> = (0..bytes)
            .map(|i| (i.wrapping_mul(37).wrapping_add(i / 7) % 256) as u8)
            .collect();
        for trial in 1..=6 {
            let start = Instant::now();
            let input = std::hint::black_box(&bgra);
            let mut legacy = Vec::new();
            legacy.try_reserve_exact(bytes).unwrap();
            for pixel in input.chunks_exact(4) {
                legacy.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
            }
            let legacy_ms = elapsed_ms(start);
            std::hint::black_box(&legacy);
            let start = Instant::now();
            let input = std::hint::black_box(&bgra);
            let mut preallocated = Vec::new();
            preallocated.try_reserve_exact(bytes).unwrap();
            preallocated.resize(bytes, 0);
            rejected_preallocated_bgra_to_rgba(input, &mut preallocated);
            let preallocated_ms = elapsed_ms(start);
            std::hint::black_box(&preallocated);
            let equal = legacy == preallocated;
            let correct = preallocated.len() == bytes
                && preallocated
                    .chunks_exact(4)
                    .zip(bgra.chunks_exact(4))
                    .all(|(p, b)| p == [b[2], b[1], b[0], 255]);
            errors += usize::from(!equal || !correct);
            rows.push(serde_json::json!({
                "width":width, "height":height, "bytes":bytes, "trial":trial,
                "sample_class":if trial == 1 {"first_pair"} else {"warm_pair"},
                "legacy_extend_ms":legacy_ms, "preallocated_chunks_ms":preallocated_ms,
                "byte_equal":equal, "expected_rgba_matches":correct,
            }));
        }
    }
    fs::write(out.join("synthetic-bgra-report.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "schema":1, "scope":"synthetic allocation + BGRA-to-RGBA conversion only, no GDI, desktop, UIA or GPUI first frame",
        "profile":if cfg!(debug_assertions) {"debug"} else {"release"},
        "order":"A,B repeated six times per size; first pair separate, five warm pairs",
        "allocation":"both timed; production reserves then extends, rejected probe-local alternative reserves then resizes to zero and writes chunks",
        "decision":"rejected: stable 1080p/4K timing ranges overlapped; production retains reserve plus extend; no speedup claim",
        "desktop_capture":false, "errors":errors, "runs":rows,
    })).unwrap()).unwrap();
    assert_eq!(errors, 0, "see synthetic-bgra-report.json");
}

#[test]
#[ignore = "owned window/UIA proof; requires fresh AMEOW_CAPTURE_PROBE_OUTPUT, changes no clipboard"]
fn capture_native_fixture() {
    let out = output();
    let (helper, ready) = start_owned_fixture(&out);
    let rect = |key| serde_json::from_value::<PixelRect>(ready[key].clone()).unwrap();
    let window = rect("window");
    let hwnd = ready["hwnd"].as_i64().unwrap() as isize;
    let pid = ready["pid"].as_u64().unwrap() as u32;
    assert_eq!(pid, helper.child.id());
    let (sender, _receiver) = std::sync::mpsc::channel();
    let snapshot = super::windows::prepare_owned_fixture(hwnd, pid, Duration::ZERO, sender)
        .expect("owned UIA setup failed")
        .finish();
    let mut results = Vec::new();
    for key in ["button", "edit"] {
        let expected = rect(key);
        let (x, y) = center(expected);
        let candidates = snapshot.candidates_at(x, y);
        let matches = candidates
            .iter()
            .any(|c| c.is_element && c.window_id == Some(hwnd) && c.bounds == expected);
        let evidence: Vec<_> = candidates.iter().map(|c| serde_json::json!({
            "bounds":c.bounds, "label":c.label, "window_id":c.window_id, "is_element":c.is_element,
        })).collect();
        results.push(serde_json::json!({"control":key, "expected":expected, "matched":matches, "candidates":evidence}));
    }
    let crop = capture_region(window).expect("owned window region capture failed");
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
        "native_source":"GDI owned-window region and UIAutomation8 raw view of owned HWND only",
        "window":window, "controls":results, "displays":mappings, "warnings":snapshot.warnings,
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
