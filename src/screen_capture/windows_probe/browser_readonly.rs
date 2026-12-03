use super::{center, output};
use crate::screen_capture::{CandidateSnapshot, PixelRect, freeze_candidates, window_bounds};
use ::windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::{
            Accessibility::{
                CUIAutomation8, IUIAutomation2, IUIAutomationElement, TreeScope_Element,
                UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId,
                UIA_ControlTypePropertyId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
                UIA_GroupControlTypeId, UIA_HyperlinkControlTypeId, UIA_ImageControlTypeId,
                UIA_IsOffscreenPropertyId, UIA_ListItemControlTypeId, UIA_TextControlTypeId,
                UIA_ToolBarControlTypeId,
            },
            HiDpi::{
                DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                SetThreadDpiAwarenessContext,
            },
            WindowsAndMessaging::{
                EnumWindows, GA_ROOT, GetAncestor, GetWindowThreadProcessId, WindowFromPoint,
            },
        },
    },
    core::BOOL,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ffi::c_void,
    fs,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct Dpi(DPI_AWARENESS_CONTEXT);
impl Drop for Dpi {
    fn drop(&mut self) {
        unsafe {
            let _ = SetThreadDpiAwarenessContext(self.0);
        }
    }
}

#[derive(Default)]
struct Filter {
    pid: Option<u32>,
    hwnd: Option<isize>,
}
struct Browser {
    pid: u32,
    hwnd: isize,
    exe: String,
    bounds: PixelRect,
}
struct Target {
    element: IUIAutomationElement,
    rect: PixelRect,
    role: &'static str,
    category: usize,
    document_depth: usize,
}
struct Observation {
    browser: Browser,
    documents: usize,
    toolbar_nodes: usize,
    visited: usize,
    partial: bool,
    targets: Vec<Target>,
}

fn browser_name(pid: u32) -> Option<String> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        },
    };
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut path = [0u16; 32768];
    let mut len = path.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len) };
    unsafe { CloseHandle(process) };
    if ok == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&path[..len as usize]);
    let name = std::path::Path::new(&path)
        .file_name()?
        .to_str()?
        .to_ascii_lowercase();
    matches!(name.as_str(), "chrome.exe" | "msedge.exe").then_some(name)
}

fn browser_windows(filter: Filter) -> Vec<Browser> {
    struct Context {
        filter: Filter,
        windows: Vec<Browser>,
    }
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        let context = unsafe { &mut *(data.0 as *mut Context) };
        if context.windows.len() >= 3 {
            return BOOL(0);
        }
        let id = hwnd.0 as isize;
        if context.filter.hwnd.is_some_and(|expected| expected != id) {
            return BOOL(1);
        }
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if context.filter.pid.is_some_and(|expected| expected != pid) {
            return BOOL(1);
        }
        if let Some(exe) = browser_name(pid)
            && let Ok(bounds) = window_bounds(id)
        {
            context.windows.push(Browser {
                pid,
                hwnd: id,
                exe,
                bounds,
            });
        }
        BOOL(1)
    }
    let mut context = Context {
        filter,
        windows: vec![],
    };
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut context as *mut Context as isize)) };
    context.windows
}

fn rect(native: RECT) -> Option<PixelRect> {
    let rect = PixelRect {
        x: native.left,
        y: native.top,
        width: u32::try_from(i64::from(native.right) - i64::from(native.left)).ok()?,
        height: u32::try_from(i64::from(native.bottom) - i64::from(native.top)).ok()?,
    };
    rect.checked_end().ok()?;
    Some(rect)
}

fn role(control_type: i32) -> Option<(&'static str, usize)> {
    if control_type == UIA_ButtonControlTypeId.0 {
        Some(("Button", 0))
    } else if control_type == UIA_EditControlTypeId.0 {
        Some(("Edit", 1))
    } else if control_type == UIA_TextControlTypeId.0 {
        Some(("Text", 2))
    } else if control_type == UIA_ImageControlTypeId.0 {
        Some(("Image", 2))
    } else if control_type == UIA_HyperlinkControlTypeId.0 {
        Some(("Hyperlink", 2))
    } else if control_type == UIA_GroupControlTypeId.0 {
        Some(("Group", 2))
    } else if control_type == UIA_ListItemControlTypeId.0 {
        Some(("ListItem", 2))
    } else {
        None
    }
}

fn observe(
    automation: &IUIAutomation2,
    browser: Browser,
    deadline: Instant,
) -> Result<Observation, &'static str> {
    let cache = unsafe { automation.CreateCacheRequest() }.map_err(|_| "uia_cache_unavailable")?;
    unsafe {
        cache
            .SetTreeScope(TreeScope_Element)
            .map_err(|_| "uia_cache_unavailable")?;
        for property in [
            UIA_ControlTypePropertyId,
            UIA_BoundingRectanglePropertyId,
            UIA_IsOffscreenPropertyId,
        ] {
            cache
                .AddProperty(property)
                .map_err(|_| "uia_cache_unavailable")?;
        }
    }
    let walker = unsafe { automation.RawViewWalker() }.map_err(|_| "uia_tree_unavailable")?;
    let root = unsafe {
        automation.ElementFromHandleBuildCache(HWND(browser.hwnd as *mut c_void), &cache)
    }
    .map_err(|_| "uia_root_unavailable")?;
    let mut queue = VecDeque::from([(root, 0usize, None::<(usize, Option<PixelRect>)>)]);
    let mut result = Observation {
        browser,
        documents: 0,
        toolbar_nodes: 0,
        visited: 0,
        partial: false,
        targets: vec![],
    };
    let mut counts = [0; 3];
    while let Some((element, depth, parent_document)) = queue.pop_front() {
        if Instant::now() >= deadline || result.visited >= 4096 {
            result.partial = true;
            break;
        }
        result.visited += 1;
        let control_type = unsafe { element.CachedControlType() }
            .map(|id| id.0)
            .unwrap_or(0);
        let bounds = unsafe { element.CachedBoundingRectangle() }
            .ok()
            .and_then(rect);
        let document = if control_type == UIA_DocumentControlTypeId.0 {
            result.documents += 1;
            Some((depth, bounds))
        } else {
            parent_document
        };
        if document.is_none() && role(control_type).is_some() {
            result.toolbar_nodes += 1;
        }
        let offscreen = unsafe { element.CachedIsOffscreen() }
            .map(|value| value.as_bool())
            .unwrap_or(true);
        if !offscreen
            && control_type != UIA_DocumentControlTypeId.0
            && let Some((document_depth, document_bounds)) = document
            && let Some(bounds) = bounds
            && Some(bounds) != document_bounds
            && let Some((role, category)) = role(control_type)
            && counts[category] < 8
        {
            counts[category] += 1;
            result.targets.push(Target {
                element: element.clone(),
                rect: bounds,
                role,
                category,
                document_depth,
            });
        }
        if control_type == UIA_ToolBarControlTypeId.0 && document.is_none() {
            result.toolbar_nodes += 1;
        }
        if depth >= 64 {
            result.partial = true;
            continue;
        }
        let mut child = unsafe { walker.GetFirstChildElementBuildCache(&element, &cache) }.ok();
        while let Some(element) = child {
            if Instant::now() >= deadline || result.visited + queue.len() >= 4096 {
                result.partial = true;
                break;
            }
            child = unsafe { walker.GetNextSiblingElementBuildCache(&element, &cache) }.ok();
            queue.push_back((element, depth + 1, document));
        }
    }
    Ok(result)
}

fn inconclusive(reason: &'static str) -> Value {
    json!({"status":"inconclusive", "reason":reason})
}

fn partial_details(snapshot: &CandidateSnapshot, hwnd: isize) -> Option<Value> {
    snapshot.warnings.iter().find_map(|warning| {
        let details = warning.strip_prefix("E_CAPTURE_ACCESSIBILITY_PARTIAL: ")?;
        let fields: BTreeMap<_, _> = details
            .split_ascii_whitespace()
            .filter_map(|field| field.split_once('='))
            .collect();
        if fields.get("hwnd")?.parse::<isize>().ok()? != hwnd {
            return None;
        }
        let reason = match fields.get("reason").copied()? {
            "time" => "time",
            "global_nodes" => "global_nodes",
            "window_nodes" => "window_nodes",
            "depth_or_children" => "depth_or_children",
            _ => return None,
        };
        let number = |key: &str| {
            fields
                .get(key)
                .and_then(|value| value.parse::<usize>().ok())
        };
        Some(
            json!({"reason":reason, "visited":number("visited"), "total":number("total"),
            "window_limit":number("window_limit"), "global_limit":number("global_limit"),
            "depth_limit":number("depth_limit"), "budget_ms":number("budget_ms")}),
        )
    })
}

fn candidate_status(
    snapshot: &CandidateSnapshot,
    hwnd: isize,
    expected: PixelRect,
    stable: bool,
    unobscured: bool,
) -> (bool, &'static str) {
    let (x, y) = center(expected);
    let candidates = snapshot.candidates_at(x, y);
    let front_matches = candidates
        .iter()
        .any(|candidate| !candidate.is_element && candidate.window_id == Some(hwnd));
    let matches = candidates.iter().any(|candidate| {
        candidate.is_element && candidate.window_id == Some(hwnd) && candidate.bounds == expected
    });
    let status = if !stable {
        "inconclusive_source_changed"
    } else if !unobscured || !front_matches {
        "inconclusive_occluded_or_front_changed"
    } else if matches {
        "matched"
    } else if partial_details(snapshot, hwnd).is_some() {
        "inconclusive_partial"
    } else {
        "missing_internal_candidate"
    };
    (matches, status)
}

fn run() -> Value {
    let mut filter = Filter::default();
    if let Ok(value) = std::env::var("AMEOW_CAPTURE_BROWSER_PID") {
        let Ok(pid) = value.parse::<u32>() else {
            return inconclusive("invalid_pid_filter");
        };
        filter.pid = Some(pid);
    }
    if let Ok(value) = std::env::var("AMEOW_CAPTURE_BROWSER_HWND") {
        let parsed = if let Some(hex) = value.strip_prefix("0x") {
            isize::from_str_radix(hex, 16)
        } else {
            value.parse::<isize>()
        };
        let Ok(hwnd) = parsed else {
            return inconclusive("invalid_hwnd_filter");
        };
        filter.hwnd = Some(hwnd);
    }
    let previous =
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if previous.0.is_null() {
        return inconclusive("physical_dpi_context_unavailable");
    }
    let _dpi = Dpi(previous);
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.is_err() {
        return inconclusive("uia_com_unavailable");
    }
    let _apartment = Apartment;
    let automation: IUIAutomation2 =
        match unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) } {
            Ok(value) => value,
            Err(_) => return inconclusive("uia_automation_unavailable"),
        };
    if unsafe {
        automation
            .SetConnectionTimeout(100)
            .and_then(|()| automation.SetTransactionTimeout(100))
    }
    .is_err()
    {
        return inconclusive("uia_native_timeouts_unavailable");
    }
    let windows = browser_windows(filter);
    if windows.is_empty() {
        return inconclusive("no_visible_readable_chrome_or_edge_window");
    }
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut observations = Vec::new();
    let mut reports = Vec::new();
    for browser in windows {
        let identity = json!({"pid":browser.pid, "hwnd":browser.hwnd, "process":browser.exe, "bounds":browser.bounds});
        match observe(&automation, browser, deadline) {
            Ok(observation) => observations.push((identity, observation)),
            Err(reason) => {
                reports.push(json!({"window":identity, "status":"inconclusive", "reason":reason}))
            }
        }
    }
    let snapshot = match freeze_candidates() {
        Ok(value) => value,
        Err(_) => return inconclusive("library_snapshot_unavailable"),
    };
    let warning_codes: BTreeSet<_> = snapshot
        .warnings
        .iter()
        .filter_map(|value| value.split_once(':').map(|(code, _)| code))
        .filter(|code| {
            code.starts_with("E_CAPTURE_")
                && code
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
        })
        .collect();
    let mut matched = [0; 3];
    let mut failed = 0;
    let mut partial_missing = 0;
    for (identity, observation) in observations {
        let library_partial = partial_details(&snapshot, observation.browser.hwnd);
        let mut elements = Vec::new();
        for target in observation.targets {
            let Some(expected) = target.rect.intersection(observation.browser.bounds) else {
                continue;
            };
            let (x, y) = center(expected);
            let visible_root = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
            let current = unsafe { target.element.CurrentBoundingRectangle() }
                .ok()
                .and_then(rect);
            let offscreen = unsafe { target.element.CurrentIsOffscreen() }
                .map(|value| value.as_bool())
                .unwrap_or(true);
            let stable = current == Some(target.rect)
                && !offscreen
                && window_bounds(observation.browser.hwnd).ok() == Some(observation.browser.bounds);
            let unobscured = visible_root.0 as isize == observation.browser.hwnd;
            let (matches, status) = candidate_status(
                &snapshot,
                observation.browser.hwnd,
                expected,
                stable,
                unobscured,
            );
            match status {
                "matched" => matched[target.category] += 1,
                "inconclusive_partial" => partial_missing += 1,
                "missing_internal_candidate" => failed += 1,
                _ => {}
            }
            let category = ["button", "input", "content"][target.category];
            elements.push(json!({"role":target.role, "category":category,
                "document_ancestor":true, "document_depth":target.document_depth,
                "raw_bounds":target.rect, "expected_clipped_bounds":expected,
                "status":status, "boundary_matched":matches, "stable":stable, "unobscured":unobscured}));
        }
        reports.push(json!({"window":identity, "document_nodes":observation.documents,
            "browser_chrome_nodes_excluded":observation.toolbar_nodes,
            "snapshot_partial":library_partial.is_some(), "snapshot_limits":library_partial,
            "visited_nodes":observation.visited, "partial_tree":observation.partial, "elements":elements}));
    }
    let status = if failed > 0 {
        "fail"
    } else if partial_missing > 0 {
        "inconclusive_partial"
    } else if matched.iter().all(|count| *count > 0) {
        "pass"
    } else {
        "inconclusive"
    };
    json!({"status":status, "matched":{"button":matched[0],"input":matched[1],"content":matched[2]},
        "missing_internal_candidates":failed, "unverified_partial_candidates":partial_missing, "snapshot_warning_codes":warning_codes, "windows":reports,
        "coverage":"observed stable unobscured Document descendants only; missing role categories remain inconclusive"})
}

#[test]
fn incomplete_window_does_not_hide_a_complete_window_miss() {
    use crate::screen_capture::CaptureCandidate;
    let window = PixelRect {
        x: 0,
        y: 0,
        width: 2560,
        height: 1400,
    };
    let raw = PixelRect {
        x: 2547,
        y: 582,
        width: 34,
        height: 35,
    };
    let expected = raw.intersection(window).unwrap();
    assert_eq!(expected.width, 13);
    let mut snapshot = CandidateSnapshot {
        candidates: vec![CaptureCandidate {
            bounds: window,
            label: String::new(),
            window_id: Some(1),
            is_element: false,
        }],
        warnings: vec![],
    };
    assert_eq!(
        candidate_status(&snapshot, 1, expected, true, true).1,
        "missing_internal_candidate"
    );
    snapshot.warnings.push("E_CAPTURE_ACCESSIBILITY_PARTIAL: hwnd=2 reason=window_nodes visited=2048 total=2048 window_limit=2048 global_limit=4096 depth_limit=32 budget_ms=1400".into());
    assert_eq!(
        candidate_status(&snapshot, 1, expected, true, true).1,
        "missing_internal_candidate"
    );
    snapshot.warnings.push("E_CAPTURE_ACCESSIBILITY_PARTIAL: hwnd=1 reason=window_nodes visited=2048 total=4096 window_limit=2048 global_limit=4096 depth_limit=32 budget_ms=1400".into());
    assert_eq!(
        candidate_status(&snapshot, 1, expected, true, true).1,
        "inconclusive_partial"
    );
    snapshot.candidates.push(CaptureCandidate {
        bounds: expected,
        label: String::new(),
        window_id: Some(1),
        is_element: true,
    });
    assert_eq!(
        candidate_status(&snapshot, 1, expected, true, true),
        (true, "matched")
    );
}

/// Run explicitly against existing Chrome/Edge windows. A successful Rust test with
/// JSON status=inconclusive does not establish browser recognition coverage.
#[test]
#[ignore = "read-only existing browser UIA proof; optional AMEOW_CAPTURE_BROWSER_PID/HWND"]
fn browser_readonly() {
    let out = output();
    let path = out.join("browser-readonly.json");
    assert!(
        !path.exists(),
        "choose a fresh browser proof output directory"
    );
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("capture-browser-proof".into())
        .spawn(move || {
            let _ = tx.send(run());
        })
        .unwrap();
    let result = match rx.recv_timeout(Duration::from_secs(15)) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => inconclusive("native_provider_timeout"),
        Err(mpsc::RecvTimeoutError::Disconnected) => inconclusive("native_worker_exited"),
    };
    let report = json!({"schema":1,"probe":"browser_readonly","result":result,
        "browser_actions":"none","clipboard":"untouched","screenshots":false,
        "privacy":"no window titles, accessible names, URLs, values or page text recorded"});
    fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    eprintln!(
        "browser_readonly status={} (JSON evidence determines coverage)",
        result["status"]
    );
    assert_ne!(
        result["status"], "fail",
        "stable Document target missing from library snapshot; see browser-readonly.json"
    );
}
