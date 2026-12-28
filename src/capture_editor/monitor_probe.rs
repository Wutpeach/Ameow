use super::*;
use serde_json::{Value, json};
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, WPARAM},
    Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
    UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::GetCapture, WindowsAndMessaging::*},
};

struct Driver;
impl Render for Driver {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub(super) fn run(output: PathBuf, night: bool) {
    assert!(output.is_absolute() && !output.exists());
    std::fs::create_dir_all(&output).unwrap();
    let foreground = unsafe { GetForegroundWindow() };
    gpui_platform::application().with_assets(crate::Assets).run(move |cx| {
        gpui_component::init(cx);
        tokens::sync_kit_theme(night, cx);
        let driver = cx.open_window(WindowOptions { show: false, focus: false, ..Default::default() },
            |_, cx| cx.new(|_| Driver));
        cx.spawn(async move |cx| {
            let _driver = driver.await.unwrap();
            let mut cx = cx;
            let mut mappings = screen_capture::displays().unwrap();
            mappings.sort_by_key(|display| display.physical.x);
            let side_by_side = mappings.windows(2).find(|pair| {
                let [left, right] = [pair[0].physical, pair[1].physical];
                left.checked_end().unwrap().0 == right.x && shared_top([left, right]).is_some()
            }).expect("monitor proof needs adjacent displays with 480 pixels of vertical overlap");
            let [left, right] = [side_by_side[0].clone(), side_by_side[1].clone()];
            let desktop = mappings.iter().map(|m| m.physical).reduce(|a,b| a.union(b).unwrap()).unwrap();
            let seam = right.physical.x;
            let top = shared_top([left.physical, right.physical]).unwrap();
            let bounds = [left.physical, right.physical];
            let mut owner = EditorOwner::new(output.clone()).unwrap();
            owner.fixture_hidden = true;
            owner.fixture_show_overlay = true;
            owner.selection_controls.pointer = false;
            let mut cases = Vec::new();
            for (case, (start, direction, commit_crossing)) in
                [(left.id, 1, true), (right.id, -1, true), (right.id, -1, false)].into_iter().enumerate()
            {
                let (active, passive) = open_pair(&mut owner, start, desktop, seam, &output, night, &mut cx).await;
                let (active_window, active_rect, start_sample) = wait_pair(&mut cx, &active, &passive, false).await;
                let native = hwnd_of(&active, &mut cx);
                let other = hwnd_of(&passive, &mut cx);
                assert_ne!(native, other);
                assert!(!start_sample["peer"]["visible"].as_bool().unwrap());
                assert_eq!(start_sample["peer"]["hit_test"], HTTRANSPARENT);
                assert_eq!(start_sample["peer"]["enabled"], false);
                let at = [seam - direction * 240, top + 180];
                let local = [seam - direction * 72, top + 300];
                let across = [seam + direction * 240, top + 300];
                post(native, WM_MOUSEMOVE, 0, across, active_rect);
                frame(&cx).await;
                assert!(!window_state(other)["visible"].as_bool().unwrap());
                post(native, WM_LBUTTONDOWN, 1, at, active_rect);
                post(native, WM_MOUSEMOVE, 1, local, active_rect);
                wait_for(&mut cx, "first local drag", |cx| active.read(cx).doc.selection.width == 168.).await;
                assert!(!window_state(other)["visible"].as_bool().unwrap());

                post(native, WM_MOUSEMOVE, 1, across, active_rect);
                let (_, _, cross_sample) = wait_pair(&mut cx, &active, &passive, true).await;
                let target = expected_rect(at, across);
                assert_eq!(cx.update(|cx| active.read(cx).physical_selection()), target);
                assert_eq!(cx.update(|cx| passive.read(cx).physical_selection()), target);
                assert!(cross_sample["capture_on_origin"].as_bool().unwrap());
                if case == 0 {
                    cx.update(|cx| {
                        for (name, view) in [("origin", &active), ("peer", &passive)] {
                            let editor = view.read(cx);
                            let view_left = editor.desktop.x + editor.view_rect.x as i32;
                            let view_top = editor.desktop.y + editor.view_rect.y as i32;
                            editor.handle.update(cx, |_, w, _| {
                                let image = w.render_to_image().unwrap();
                                let width = 315.min(image.width());
                                let x = if view_left < seam { image.width() - width } else { 0 };
                                let y = u32::try_from(top + 135 - view_top).unwrap();
                                image::imageops::crop_imm(&image, x, y, width, 225).to_image()
                                    .save(output.join(format!("crossing-{name}.png"))).unwrap();
                            }).unwrap();
                        }
                    });
                }
                post(native, WM_MOUSEMOVE, 1, local, active_rect);
                let (_, _, back_sample) = wait_pair(&mut cx, &active, &passive, false).await;
                assert_eq!(cx.update(|cx| active.read(cx).physical_selection()), expected_rect(at, local));
                assert_eq!(back_sample["peer"]["cloaked"], true);
                if commit_crossing {
                    post(native, WM_MOUSEMOVE, 1, across, active_rect);
                    wait_pair(&mut cx, &active, &passive, true).await;
                } else {
                    // Cross and retract before the next draw can submit a follower frame.
                    post(native, WM_MOUSEMOVE, 1, across, active_rect);
                    post(native, WM_MOUSEMOVE, 1, local, active_rect);
                    frame(&cx).await;
                    assert_eq!(window_state(other)["presented"], false);
                }
                let endpoint = if commit_crossing { across } else { local };
                post(native, WM_LBUTTONUP, 0, endpoint, active_rect);
                wait_for(&mut cx, "release and close peer", |cx| active.read(cx).selected_area
                    && !unsafe { IsWindow(Some(other)).as_bool() }).await;
                assert_ne!(unsafe { GetCapture() }, native);
                let exported = cx.update(|cx| {
                    let editor = active.read(cx);
                    assert!(editor.drag.is_none());
                    assert_eq!(editor.physical_selection(), expected_rect(at, endpoint));
                    let pixels = editor.render_pixels(false).unwrap();
                    let selection = editor.physical_selection();
                    assert_eq!([pixels.width, pixels.height], [selection.width, selection.height]);
                    let check = |x: u32, y: u32, color| {
                        let index = ((y * pixels.width + x) * 4) as usize;
                        assert_eq!(pixels.rgba[index..index + 4], color);
                    };
                    let left_width = (seam - selection.x).clamp(0, selection.width as i32) as u32;
                    if left_width > 0 { check(left_width - 1, 3, LEFT); }
                    if left_width < selection.width { check(left_width, 3, RIGHT); }
                    write_png(&pixels, &output.join(format!("export-{case}.png"))).unwrap();
                    selection
                });
                unsafe { PostMessageW(Some(native), WM_KEYDOWN, WPARAM(0x1b), LPARAM(0)).unwrap(); }
                wait_for(&mut cx, "Escape after selection", |_| !unsafe { IsWindow(Some(native)).as_bool() }).await;
                assert!(unsafe { GetForegroundWindow() } == foreground);
                cases.push(json!({"start_window":active_window,"start":start_sample,
                    "crossing":cross_sample,"back":back_sample,"output":exported,
                    "crossing_committed":commit_crossing,"foreground_unchanged":true}));
            }

            let (old, old_passive) = open_pair(&mut owner, left.id, desktop, seam, &output, night, &mut cx).await;
            let (_, old_rect, _) = wait_pair(&mut cx, &old, &old_passive, false).await;
            let old_hwnd = hwnd_of(&old, &mut cx);
            let old_peer = hwnd_of(&old_passive, &mut cx);
            post(old_hwnd, WM_LBUTTONDOWN, 1, [seam-240, top+180], old_rect);
            post(old_hwnd, WM_MOUSEMOVE, 1, [seam+240, top+300], old_rect);
            unsafe {
                for _ in 0..2 { PostMessageW(Some(old_hwnd), WM_KEYDOWN, WPARAM(0x1b), LPARAM(0)).unwrap(); }
            }
            wait_for(&mut cx, "Escape during crossing", |cx| old.read(cx).closed && old_passive.read(cx).closed).await;
            let (active, passive) = open_pair(&mut owner, right.id, desktop, seam, &output, night, &mut cx).await;
            let (_, _, reentry) = wait_pair(&mut cx, &active, &passive, false).await;
            assert!(!unsafe { IsWindow(Some(old_hwnd)).as_bool() || IsWindow(Some(old_peer)).as_bool() });
            assert_eq!(reentry["peer"]["visible"], false);
            assert!(unsafe { GetForegroundWindow() } == foreground);
            std::fs::write(output.join("receipt.json"), serde_json::to_vec_pretty(&json!({
                "source":"generated RGBA, actual display mapping, HWNDs placed outside the visible desktop",
                "display_bounds":bounds,"display_scales":[left.scale_x,right.scale_x],"cases":cases,
                "esc_and_reentry":reentry,"foreground_unchanged":true,"physical_input":false,
                "private_pixels":false,"night":night
            })).unwrap()).unwrap();
            cx.update(|cx| cx.quit());
        }).detach();
    });
}

const LEFT: [u8; 4] = [47, 110, 157, 255];
const RIGHT: [u8; 4] = [166, 95, 52, 255];

async fn open_pair(
    owner: &mut EditorOwner,
    start: u64,
    desktop: PixelRect,
    seam: i32,
    output: &Path,
    night: bool,
    cx: &mut AsyncApp,
) -> (Entity<CaptureEditor>, Entity<CaptureEditor>) {
    let mut line = LEFT.repeat((seam - desktop.x) as usize);
    line.extend_from_slice(&RIGHT.repeat((desktop.width as i32 - seam + desktop.x) as usize));
    let snapshot = DesktopSnapshot {
        bounds: desktop,
        image: PixelImage::new(
            desktop.width,
            desktop.height,
            line.repeat(desktop.height as usize),
        )
        .unwrap(),
    };
    let opened = cx.update(|cx| {
        owner.fixture_starting_display = Some(start);
        owner.open_prepared(
            snapshot,
            CandidateSnapshot::default(),
            output.into(),
            Language::Chinese,
            night,
            night,
            cx,
        )
    });
    opened.await.unwrap();
    cx.update(|cx| {
        let group = owner.active_peers.borrow();
        let mut peers = group.iter().filter_map(|w| w.upgrade());
        let active = peers.next().unwrap();
        assert!(active.read(cx).has_controls());
        let passive = peers
            .find(|peer| {
                let view = peer.read(cx);
                (view.desktop.x + view.view_rect.x as i32 == seam)
                    != (active.read(cx).desktop.x + active.read(cx).view_rect.x as i32 == seam)
            })
            .unwrap();
        assert!(!passive.read(cx).has_controls());
        (active, passive)
    })
}

fn shared_top([a, b]: [PixelRect; 2]) -> Option<i32> {
    let top = a.y.max(b.y);
    let bottom = a.checked_end().unwrap().1.min(b.checked_end().unwrap().1);
    (bottom - top >= 480).then_some(top)
}

fn hwnd_of(view: &Entity<CaptureEditor>, cx: &mut AsyncApp) -> HWND {
    cx.update(|cx| {
        view.read(cx)
            .handle
            .update(cx, |_, w, _| native::hwnd(w).unwrap())
            .unwrap()
    })
}

async fn frame(cx: &AsyncApp) {
    cx.background_executor()
        .timer(Duration::from_millis(24))
        .await;
}

async fn wait_for(cx: &mut AsyncApp, name: &str, mut test: impl FnMut(&mut App) -> bool) {
    for _ in 0..160 {
        if cx.update(&mut test) {
            return;
        }
        frame(cx).await;
    }
    panic!("Monitor proof did not reach {name}");
}

async fn wait_pair(
    cx: &mut AsyncApp,
    active: &Entity<CaptureEditor>,
    passive: &Entity<CaptureEditor>,
    crossing: bool,
) -> (Value, PixelRect, Value) {
    let a = hwnd_of(active, cx);
    let b = hwnd_of(passive, cx);
    wait_for(
        cx,
        if crossing {
            "cross-screen preview"
        } else {
            "only origin preview"
        },
        |cx| {
            let first = window_state(a);
            let peer = window_state(b);
            passive.read(cx).overlay_follower.as_ref().unwrap().prepared
                && first["presented"] == true
                && peer["presented"] == crossing
                && peer["visible"] == crossing
        },
    )
    .await;
    let (a_state, b_state, capture) =
        cx.update(|_| (window_state(a), window_state(b), unsafe { GetCapture() }));
    assert_eq!(b_state["enabled"], false);
    assert_eq!(b_state["hit_test"], HTTRANSPARENT);
    eprintln!("monitor_probe crossing={crossing} active={a_state} peer={b_state}");
    if !crossing {
        assert_eq!(
            b_state["pointer_hit"], false,
            "a parked peer intercepted its own point"
        );
    }
    let rect = cx.update(|cx| {
        let v = active.read(cx);
        PixelRect {
            x: v.desktop.x + v.view_rect.x as i32,
            y: v.desktop.y + v.view_rect.y as i32,
            width: v.view_rect.width as u32,
            height: v.view_rect.height as u32,
        }
    });
    (
        a_state.clone(),
        rect,
        json!({"origin":a_state,"peer":b_state,"capture_on_origin":capture == a}),
    )
}

fn window_state(hwnd: HWND) -> Value {
    use windows::Win32::{Foundation::RECT, UI::Input::KeyboardAndMouse::IsWindowEnabled};
    let mut rect = RECT::default();
    let mut cloaked = 0u32;
    unsafe {
        GetWindowRect(hwnd, &mut rect).unwrap();
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4).unwrap();
        let visible = IsWindowVisible(hwnd).as_bool();
        let center = POINT {
            x: (rect.left + rect.right) / 2,
            y: (rect.top + rect.bottom) / 2,
        };
        let hit_test = SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(LPARAM(0))).0;
        json!({"visible":visible,"cloaked":cloaked != 0,"presented":visible && cloaked == 0,
            "enabled":IsWindowEnabled(hwnd).as_bool(),"pointer_hit":WindowFromPoint(center) == hwnd,
            "hit_test":hit_test,"dpi":GetDpiForWindow(hwnd),"outer":[rect.left,rect.top,rect.right,rect.bottom]})
    }
}

fn post(hwnd: HWND, event: u32, buttons: usize, point: [i32; 2], origin: PixelRect) {
    let x = (point[0] - origin.x) as i16 as u16;
    let y = (point[1] - origin.y) as i16 as u16;
    let lparam = (u32::from(y) << 16) | u32::from(x);
    unsafe {
        PostMessageW(Some(hwnd), event, WPARAM(buttons), LPARAM(lparam as isize)).unwrap();
    }
}

fn expected_rect(a: [i32; 2], b: [i32; 2]) -> PixelRect {
    PixelRect {
        x: a[0].min(b[0]),
        y: a[1].min(b[1]),
        width: a[0].abs_diff(b[0]),
        height: a[1].abs_diff(b[1]),
    }
}
