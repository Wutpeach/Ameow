use super::*;
mod finder;
use crate::recording_window::{self, Recovered};
use ameow_next::download::process_supervisor::Control;
use ameow_next::screen_recording::RecoverableRecording;
use ameow_next::screen_recording::{
    CaptureRect, RecordingPreferences, RecordingTarget, RecordingTargets,
};

#[cfg(windows)]
fn pick_output_directory(
    directory: PathBuf,
    owner: usize,
    prompt: &str,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))] probe: Option<PathBuf>,
) -> Result<Option<PathBuf>, ()> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::{
        Win32::{
            Foundation::HWND,
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize,
            },
            UI::Shell::{
                FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem,
                SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
            },
        },
        core::{HRESULT, PCWSTR},
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    unsafe {
        let setup_error = |_stage: &str, _error: &windows::core::Error| {
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            if let Some(output) = probe.as_ref() {
                let _=std::fs::write(output,serde_json::to_vec_pretty(&serde_json::json!({"phase":"setup-failed","stage":_stage,"hresult":_error.code().0,"error":_error.to_string()})).unwrap());
            }
        };
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|error| setup_error("CoInitializeEx", &error))?;
        let _apartment = Apartment;
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|error| setup_error("CoCreateInstance", &error))?;
        dialog
            .SetOptions(
                dialog
                    .GetOptions()
                    .map_err(|error| setup_error("GetOptions", &error))?
                    | FOS_PICKFOLDERS
                    | FOS_FORCEFILESYSTEM,
            )
            .map_err(|error| setup_error("SetOptions", &error))?;
        let title: Vec<u16> = prompt.encode_utf16().chain([0]).collect();
        dialog
            .SetTitle(PCWSTR(title.as_ptr()))
            .map_err(|error| setup_error("SetTitle", &error))?;
        let path: Vec<u16> = directory
            .as_os_str()
            .encode_wide()
            .map(|unit| {
                if unit == b'/' as u16 {
                    b'\\' as u16
                } else {
                    unit
                }
            })
            .chain([0])
            .collect();
        // A missing former output folder can fall back to the dialog default.
        let _folder_result =
            SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(path.as_ptr()), None)
                .and_then(|folder| dialog.SetFolder(&folder));
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        let probe = probe
            .map(|path| {
                picker_probe::Guard::install(&dialog, &directory, owner, path, &_folder_result)
            })
            .transpose()?;
        let shown = dialog.Show(Some(HWND(owner as *mut _)));
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        if let Some(probe) = probe {
            probe.finish(&dialog, &shown)?;
        }
        match shown {
            Ok(()) => {}
            Err(error) if error.code() == HRESULT(0x800704C7_u32 as i32) => return Ok(None),
            Err(_) => return Err(()),
        }
        let item = dialog.GetResult().map_err(|_| ())?;
        let path = item.GetDisplayName(SIGDN_FILESYSPATH).map_err(|_| ())?;
        let selected = PathBuf::from(std::ffi::OsString::from_wide(path.as_wide()));
        CoTaskMemFree(Some(path.0.cast()));
        Ok(Some(selected))
    }
}

#[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
mod picker_probe {
    use super::*;
    use std::{cell::RefCell, os::windows::ffi::OsStringExt};
    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
            System::Com::CoTaskMemFree,
            UI::{
                Shell::{IFileOpenDialog, SIGDN_FILESYSPATH},
                WindowsAndMessaging::*,
            },
        },
        core::HRESULT,
    };

    const CANCELLED: HRESULT = HRESULT(0x800704C7_u32 as i32);
    struct State {
        dialog: IFileOpenDialog,
        owner: usize,
        hwnd: usize,
        class: String,
        foreground: usize,
        activation_blocked: usize,
        moved_offscreen: usize,
        expected: PathBuf,
        folder_before_show: Option<PathBuf>,
        created_owner: usize,
        created_offscreen: bool,
        ticks: usize,
        setup: serde_json::Value,
        output: PathBuf,
        last_folder: Option<PathBuf>,
        close_result: Option<i32>,
        initialized_folder: Option<PathBuf>,
    }
    thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

    pub(super) struct Guard {
        hook: HHOOK,
        initialized_hook: HHOOK,
        timer: usize,
        output: PathBuf,
    }

    unsafe extern "system" fn hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if code < 0 {
            return unsafe { CallNextHookEx(None, code, wp, lp) };
        }
        if code as u32 == HCBT_ACTIVATE || code as u32 == HCBT_SETFOCUS {
            STATE.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut() {
                    if let Some(state) = slot.as_mut() {
                        state.activation_blocked += 1;
                    }
                }
            });
            return LRESULT(1);
        }
        STATE.with(|slot| {
            let Ok(mut slot) = slot.try_borrow_mut() else {
                return;
            };
            let Some(state) = slot.as_mut() else {
                return;
            };
            let hwnd = HWND(wp.0 as *mut _);
            if code as u32 == HCBT_CREATEWND {
                let create = unsafe { &mut *(lp.0 as *mut CBT_CREATEWNDW) };
                let cs = unsafe { &mut *create.lpcs };
                if cs.style as u32 & WS_CHILD.0 == 0 {
                    cs.x = -20000;
                    cs.y = -20000;
                    cs.style &= !(WS_VISIBLE.0 as i32);
                    cs.dwExStyle |= WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
                    let mut class = [0u16; 64];
                    let count = unsafe { GetClassNameW(hwnd, &mut class) };
                    let class = if cs.lpszClass.0 as usize == 32770 {
                        "#32770".to_owned()
                    } else {
                        String::from_utf16_lossy(&class[..count.max(0) as usize])
                    };
                    if class == "#32770" {
                        state.hwnd = wp.0;
                        state.class = class;
                        state.created_owner = cs.hwndParent.0 as usize;
                        state.created_offscreen = cs.x == -20000
                            && cs.y == -20000
                            && cs.dwExStyle.0 & WS_EX_NOACTIVATE.0 != 0;
                    }
                }
            } else if code as u32 == HCBT_MOVESIZE && unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd
            {
                let rect = unsafe { &mut *(lp.0 as *mut RECT) };
                let width = rect.right - rect.left;
                let height = rect.bottom - rect.top;
                *rect = RECT {
                    left: -20000,
                    top: -20000,
                    right: -20000 + width,
                    bottom: -20000 + height,
                };
                state.moved_offscreen += 1;
            }
        });
        unsafe { CallNextHookEx(None, code, wp, lp) }
    }

    unsafe extern "system" fn timeout(_: HWND, _: u32, _: usize, _: u32) {
        let next = STATE.with(|slot| {
            let mut slot = slot.borrow_mut();
            let state = slot.as_mut()?;
            state.ticks += 1;
            Some((
                state.dialog.clone(),
                state.expected.clone(),
                state.hwnd,
                state.ticks,
            ))
        });
        let Some((dialog, expected, hwnd, ticks)) = next else {
            return;
        };
        let current = folder(&dialog);
        let close = if same_folder(current.as_deref(), &expected) || ticks >= 24 {
            Some(
                unsafe { dialog.Close(CANCELLED) }
                    .map(|_| 0)
                    .unwrap_or_else(|error| error.code().0),
            )
        } else {
            None
        };
        if close.is_some() && hwnd != 0 {
            let _ =
                unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        STATE.with(|slot| {
            let mut slot=slot.borrow_mut();if let Some(state)=slot.as_mut(){
                state.last_folder=current;state.close_result=close;
                let _=std::fs::write(&state.output,serde_json::to_vec_pretty(&serde_json::json!({"phase":"waiting-for-native-cancel","ticks":state.ticks,"directory":state.last_folder,"expected":state.expected,"closeHresult":close,"setup":state.setup,"nativeDialogCreated":state.hwnd!=0})).unwrap());
            }
        });
    }

    unsafe extern "system" fn initialized(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if code >= 0 {
            let event = unsafe { &*(lp.0 as *const CWPRETSTRUCT) };
            if event.message == WM_INITDIALOG {
                let probe = STATE.with(|slot| {
                    let slot = slot.borrow();
                    let state = slot.as_ref()?;
                    (state.hwnd == event.hwnd.0 as usize)
                        .then(|| (state.dialog.clone(), state.expected.clone()))
                });
                if let Some((dialog, expected)) = probe {
                    let current = folder(&dialog);
                    if same_folder(current.as_deref(), &expected) {
                        STATE.with(|slot| {
                            if let Some(state) = slot.borrow_mut().as_mut() {
                                state.initialized_folder = current;
                            }
                        });
                        unsafe {
                            SendMessageW(event.hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
                        }
                    }
                }
            }
        }
        unsafe { CallNextHookEx(None, code, wp, lp) }
    }

    fn same_folder(current: Option<&Path>, expected: &Path) -> bool {
        current.is_some_and(|current| {
            match (
                std::fs::canonicalize(current),
                std::fs::canonicalize(expected),
            ) {
                (Ok(current), Ok(expected)) => current == expected,
                _ => current == expected,
            }
        })
    }

    fn folder(dialog: &IFileOpenDialog) -> Option<PathBuf> {
        unsafe {
            let name = dialog
                .GetFolder()
                .ok()?
                .GetDisplayName(SIGDN_FILESYSPATH)
                .ok()?;
            let path = PathBuf::from(std::ffi::OsString::from_wide(name.as_wide()));
            CoTaskMemFree(Some(name.0.cast()));
            Some(path)
        }
    }

    impl Guard {
        pub(super) fn install(
            dialog: &IFileOpenDialog,
            expected: &Path,
            owner: usize,
            output: PathBuf,
            folder_result: &windows::core::Result<()>,
        ) -> Result<Self, ()> {
            let folder_before_show = folder(dialog);
            let setup = serde_json::json!({"setFolderSucceeded":folder_result.is_ok(),"setFolderHresult":folder_result.as_ref().err().map(|error|error.code().0),"requestedDirectory":expected,"folderBeforeShow":folder_before_show});
            std::fs::write(
                &output,
                serde_json::to_vec_pretty(
                    &serde_json::json!({"phase":"before-show","setup":setup}),
                )
                .map_err(|_| ())?,
            )
            .map_err(|_| ())?;
            STATE.with(|slot| {
                *slot.borrow_mut() = Some(State {
                    dialog: dialog.clone(),
                    owner,
                    hwnd: 0,
                    class: String::new(),
                    foreground: unsafe { GetForegroundWindow().0 as usize },
                    activation_blocked: 0,
                    moved_offscreen: 0,
                    expected: expected.to_path_buf(),
                    folder_before_show,
                    created_owner: 0,
                    created_offscreen: false,
                    ticks: 0,
                    setup,
                    output: output.clone(),
                    last_folder: None,
                    close_result: None,
                    initialized_folder: None,
                })
            });
            let hook = unsafe {
                SetWindowsHookExW(
                    WH_CBT,
                    Some(hook),
                    None,
                    windows_sys::Win32::System::Threading::GetCurrentThreadId(),
                )
            };
            let hook = match hook {
                Ok(hook) => hook,
                Err(_) => {
                    STATE.with(|slot| slot.borrow_mut().take());
                    return Err(());
                }
            };
            let timer = unsafe { SetTimer(None, 0, 250, Some(timeout)) };
            let initialized_hook = unsafe {
                SetWindowsHookExW(
                    WH_CALLWNDPROCRET,
                    Some(initialized),
                    None,
                    windows_sys::Win32::System::Threading::GetCurrentThreadId(),
                )
            };
            let initialized_hook = match initialized_hook {
                Ok(hook) => hook,
                Err(_) => {
                    unsafe {
                        let _ = KillTimer(None, timer);
                        let _ = UnhookWindowsHookEx(hook);
                    }
                    STATE.with(|slot| slot.borrow_mut().take());
                    return Err(());
                }
            };
            let guard = Self {
                hook,
                initialized_hook,
                timer,
                output,
            };
            if timer == 0 {
                return Err(());
            }
            Ok(guard)
        }

        pub(super) fn finish(
            self,
            dialog: &IFileOpenDialog,
            result: &windows::core::Result<()>,
        ) -> Result<(), ()> {
            let current = folder(dialog);
            let after = unsafe { GetForegroundWindow().0 as usize };
            let receipt = STATE.with(|slot| {
                let slot=slot.borrow(); let state=slot.as_ref().unwrap();
                let cancelled=result.as_ref().err().is_some_and(|error| error.code()==CANCELLED);
                let native_ok=state.hwnd!=0 && state.class=="#32770" && state.created_offscreen && state.created_owner==state.owner && same_folder(state.initialized_folder.as_deref(),&state.expected) && same_folder(current.as_deref(),&state.expected) && cancelled;
                serde_json::json!({"ok":false,"nativeProofOk":native_ok,"nativeDialogCreated":state.hwnd!=0,"class":state.class,"hwnd":state.hwnd,"owner":state.owner,"createdOwner":state.created_owner,"createdOffscreen":state.created_offscreen,"directoryBeforeShow":state.folder_before_show,"initializedFolder":state.initialized_folder,"directory":current,"expected":state.expected,"cancelled":cancelled,"showHresult":result.as_ref().err().map(|error|error.code().0),"ticks":state.ticks,"closeHresult":state.close_result,"folderAtCancel":state.last_folder,"setup":state.setup,"foregroundBefore":state.foreground,"foregroundDuringCleanup":after,"activationBlocked":state.activation_blocked,"offscreenMoves":state.moved_offscreen,"pid":std::process::id(),"thread":unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }})
            });
            std::fs::write(
                &self.output,
                serde_json::to_vec_pretty(&receipt).map_err(|_| ())?,
            )
            .map_err(|_| ())?;
            if receipt["nativeProofOk"] == true {
                Ok(())
            } else {
                Err(())
            }
        }
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                let _ = KillTimer(None, self.timer);
                let _ = UnhookWindowsHookEx(self.hook);
                let _ = UnhookWindowsHookEx(self.initialized_hook);
            }
            STATE.with(|slot| slot.borrow_mut().take());
        }
    }
}

/// The source ID and its bounds must come from the same target snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Region,
    Display(u64),
    Window(u64),
}

#[derive(Clone, Debug)]
pub(crate) struct Setup {
    pub source: Source,
    pub preferences: RecordingPreferences,
    pub quick: bool,
    pub targets: RecordingTargets,
}

pub(crate) enum Change {
    Preferences(RecordingPreferences),
    Directory(PathBuf),
}
type Save = Rc<dyn Fn(Change, &mut App) -> Result<(), String>>;
type Begin = Rc<
    dyn Fn(
        RecordingTarget,
        CaptureRect,
        RecordingPreferences,
        bool,
        &mut App,
    ) -> Result<(), String>,
>;
type Recover = Rc<dyn Fn(Recovered, Control, &mut App) -> Task<Result<(), String>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    Source,
    Mode,
    Pointer,
    Delay,
    More,
    Recoveries,
}

pub(crate) struct Session {
    pub setup: Setup,
    pub(super) menu: Option<Menu>,
    region: Option<Rect>,
    saving: bool,
    save: Save,
    begin: Begin,
    root: PathBuf,
    output: PathBuf,
    recover: Recover,
    pub(super) finder: finder::Finder,
    preparing: Option<Control>,
    more_hint: bool,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) fixture_directory: Option<Result<Option<PathBuf>, ()>>,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) fixture_directory_start: Option<PathBuf>,
    #[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
    pub(super) fixture_native_directory: Option<PathBuf>,
}

impl Session {
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) fn fixture_output(&self) -> &Path {
        &self.output
    }
    #[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
    pub(super) fn fixture_picker_pending(&self) -> bool {
        self.saving
    }

    pub fn new(
        setup: Setup,
        root: PathBuf,
        output: PathBuf,
        save: impl Fn(Change, &mut App) -> Result<(), String> + 'static,
        begin: impl Fn(
            RecordingTarget,
            CaptureRect,
            RecordingPreferences,
            bool,
            &mut App,
        ) -> Result<(), String>
        + 'static,
        recover: impl Fn(Recovered, Control, &mut App) -> Task<Result<(), String>> + 'static,
    ) -> Self {
        Self {
            setup,
            menu: None,
            region: None,
            saving: false,
            save: Rc::new(save),
            begin: Rc::new(begin),
            root,
            output,
            recover: Rc::new(recover),
            finder: Default::default(),
            preparing: None,
            more_hint: false,
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            fixture_directory: None,
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            fixture_directory_start: None,
            #[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
            fixture_native_directory: None,
        }
    }
}

#[derive(Clone, Copy)]
enum Command {
    Menu(Menu),
    Source(Source),
    Quick(bool),
    Audio,
    Cursor,
    Clicks,
    Delay(u32),
    Begin,
    Back,
    Later,
    Rescan,
    Directory,
    Recover(usize),
    #[cfg(target_os = "macos")]
    Permission,
    Close,
}

impl CaptureEditor {
    pub(super) fn enter_recording(&mut self, session: Session, cx: &mut Context<Self>) {
        self.recording = Some(session);
        #[cfg(windows)]
        self.update_followers(self.selected_area.then_some(self.doc.selection), cx);
        self.tool = None;
        self.selected = None;
        self.parameters = None;
        self.help_open = false;
        self.compact = Default::default();
        self.message = None;
        self.image_dirty = true;
        self.scan_recordings(cx);
        cx.notify();
    }

    pub(super) fn recording_begin(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.drag.is_some() {
            return;
        }
        let Some(recording) = self.recording.as_ref() else {
            return;
        };
        if recording.saving || recording.menu.is_some() || recording.preparing.is_some() {
            return;
        }
        if recording.setup.source == Source::Region && !self.selected_area {
            self.message = Some(
                self.language
                    .text("请先框选录制区域", "Select a recording region first")
                    .into(),
            );
            cx.notify();
            return;
        }
        let rect = self.physical_selection();
        let region = CaptureRect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        };
        let (target, bounds) = match recording.setup.take(region) {
            Ok(value) => value,
            Err(error) => {
                self.message = Some(if error == "E_SCREEN_RECORD_CROSS_DISPLAY" {
                    self.language
                        .text(
                            "请在单一显示器内框选录制区域",
                            "Select a region within one display",
                        )
                        .into()
                } else {
                    error
                });
                cx.notify();
                return;
            }
        };
        let result = (recording.begin)(
            target,
            bounds,
            recording.setup.preferences,
            recording.setup.quick,
            cx,
        );
        match result {
            Ok(()) => {
                self.close_peers(cx);
                self.finish_overlay(cx);
                self.closed = true;
                w.remove_window();
            }
            Err(error) => {
                self.message = Some(error);
                cx.notify();
            }
        }
    }

    fn recording_command(&mut self, command: Command, w: &mut Window, cx: &mut Context<Self>) {
        let Some(recording) = &self.recording else {
            return;
        };
        if recording.saving || recording.preparing.is_some() {
            return;
        }
        if (recording.menu.is_some()
            && matches!(command, Command::Begin | Command::Audio | Command::Close))
            || (matches!(recording.menu, Some(Menu::More | Menu::Recoveries))
                && matches!(
                    command,
                    Command::Menu(Menu::Mode | Menu::Delay | Menu::Source | Menu::Pointer)
                ))
            || (recording.menu == Some(Menu::Recoveries)
                && matches!(command, Command::Menu(Menu::More)))
        {
            self.dismiss_recording_menu(cx);
            return;
        }
        self.set_window_preview(None, cx);
        let recording = self.recording.as_mut().unwrap();
        recording.more_hint = false;
        recording.finder.reset_cursor();
        recording.finder.dismiss_offer();
        self.message = None;
        match command {
            Command::Begin => return self.recording_begin(w, cx),
            Command::Close => {
                self.close(w, cx);
                return;
            }
            Command::Later => {}
            Command::Rescan => {
                recording.menu = None;
                self.scan_recordings(cx);
            }
            Command::Back => {
                recording.menu = Some(Menu::More);
            }
            Command::Directory => return self.choose_recording_directory(w, cx),
            Command::Recover(index) => return self.recover_recording(index, w, cx),
            #[cfg(target_os = "macos")]
            Command::Permission => {
                recording.menu = None;
                if !ameow_next::screen_recording::request_pointer_permission() {
                    self.message = Some(
                        self.language
                            .text(
                                "请在系统设置的输入监控中允许 Ameow 后重试",
                                "Allow Ameow in System Settings > Input Monitoring, then retry",
                            )
                            .into(),
                    );
                }
            }
            Command::Menu(menu) => {
                if menu == Menu::Recoveries && recording.finder.entries.is_empty() {
                    return;
                }
                recording.menu = if recording.menu == Some(menu) {
                    None
                } else {
                    Some(menu)
                }
            }
            Command::Source(source) => {
                if recording.setup.source == Source::Region && self.selected_area {
                    recording.region = Some(self.doc.selection);
                }
                let bounds = match source {
                    Source::Region => None,
                    Source::Display(id) => recording
                        .setup
                        .targets
                        .displays
                        .iter()
                        .find(|v| v.id == id)
                        .map(|v| v.bounds),
                    Source::Window(id) => recording
                        .setup
                        .targets
                        .windows
                        .iter()
                        .find(|v| v.id == id)
                        .map(|v| v.bounds),
                };
                recording.setup.source = source;
                recording.menu = None;
                if let Some(bounds) = bounds {
                    self.doc.selection = relative_window(bounds, self.desktop);
                    self.selected_area = true;
                } else if let Some(region) = recording.region {
                    self.doc.selection = region;
                    self.selected_area = true;
                } else {
                    self.selected_area = false;
                }
                #[cfg(windows)]
                self.update_followers(self.selected_area.then_some(self.doc.selection), cx);
            }
            Command::Quick(value) => {
                recording.setup.quick = value;
                recording.menu = None;
            }
            Command::Audio | Command::Cursor | Command::Clicks | Command::Delay(_) => {
                let mut next = recording.setup.preferences;
                match command {
                    Command::Audio => next.system_audio = !next.system_audio,
                    Command::Cursor => next.cursor = !next.cursor,
                    Command::Clicks => next.clicks = !next.clicks,
                    Command::Delay(value) => next.countdown = value,
                    _ => {}
                }
                recording.saving = true;
                let save = recording.save.clone();
                let view = cx.weak_entity();
                cx.defer(move |cx| {
                    let result = save(Change::Preferences(next), cx);
                    let _ = view.update(cx, |v, cx| {
                        if let Some(recording) = &mut v.recording {
                            recording.saving = false;
                            match result {
                                Ok(()) => {
                                    recording.setup.preferences = next;
                                    v.message = None;
                                }
                                Err(error) => v.message = Some(error),
                            }
                        }
                        cx.notify();
                    });
                });
            }
        }
        cx.notify();
    }

    pub(super) fn dismiss_recording_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(session) = &mut self.recording else {
            return false;
        };
        if let Some(control) = &session.preparing {
            control.cancel();
            return true;
        }
        if session.saving {
            return true;
        }
        if session.menu.take().is_none() && !session.finder.dismiss_offer() {
            return false;
        }
        session.finder.reset_cursor();
        self.set_window_preview(None, cx);
        cx.notify();
        true
    }

    fn choose_recording_directory(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let session = self.recording.as_mut().unwrap();
        session.menu = None;
        session.saving = true;
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        {
            session.fixture_directory_start = Some(session.output.clone());
        }
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        if let Some(choice) = session.fixture_directory.take() {
            return self.finish_recording_directory(choice, cx);
        }
        #[cfg(windows)]
        let picker = {
            let directory = session.output.clone();
            let owner = native::hwnd(w).map(|handle| handle.0 as usize).unwrap_or(0);
            let prompt = self.language.text("选择保存文件夹", "Choose output folder");
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            let probe = session.fixture_native_directory.take();
            cx.background_executor().spawn(async move {
                std::thread::spawn(move || {
                    pick_output_directory(
                        directory,
                        owner,
                        prompt,
                        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
                        probe,
                    )
                })
                .join()
                .unwrap_or(Err(()))
            })
        };
        #[cfg(not(windows))]
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                self.language
                    .text("选择保存文件夹", "Choose output folder")
                    .into(),
            ),
        });
        cx.spawn_in(w, async move |this, cx| {
            #[cfg(windows)]
            let picked = picker.await;
            #[cfg(not(windows))]
            let picked = match picker.await {
                Ok(Ok(paths)) => Ok(paths.and_then(|paths| paths.into_iter().next())),
                _ => Err(()),
            };
            let _ = this.update_in(cx, |v, w, cx| {
                w.focus(&v.focus, cx);
                v.finish_recording_directory(picked, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_recording_directory(
        &mut self,
        picked: Result<Option<PathBuf>, ()>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = &mut self.recording else {
            return;
        };
        session.saving = false;
        let path = match picked {
            Ok(Some(path)) => path,
            Ok(None) => {
                cx.notify();
                return;
            }
            Err(()) => {
                self.message = Some(
                    self.language
                        .text("无法读取文件夹，请重试", "Could not read folder. Try again")
                        .into(),
                );
                cx.notify();
                return;
            }
        };
        session.saving = true;
        let save = session.save.clone();
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let result = save(Change::Directory(path.clone()), cx);
            let _ = view.update(cx, |v, cx| {
                let Some(session) = &mut v.recording else {
                    return;
                };
                session.saving = false;
                match result {
                    Ok(()) => {
                        session.output = path;
                        v.message = Some(format!(
                            "{} · {}",
                            v.language.text("保存到", "Save to"),
                            directory_label(&session.output)
                        ));
                        v.scan_recordings(cx);
                    }
                    Err(reason) => {
                        v.message = Some(format!(
                            "{} · {reason}",
                            v.language
                                .text("未更改目录，请重试", "Folder unchanged. Try again")
                        ))
                    }
                }
                cx.notify();
            });
        });
    }

    fn recover_recording(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let session = self.recording.as_mut().unwrap();
        let Some(entry) = session.finder.entries.get(index).cloned() else {
            return;
        };
        let root = session.root.clone();
        let control = Control::default();
        session.menu = None;
        session.preparing = Some(control.clone());
        self.message = Some(
            self.language
                .text(
                    "正在找回录屏 · Esc 取消",
                    "Recovering recording · Esc to cancel",
                )
                .into(),
        );
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { recording_window::prepare_recovery(root, entry, &control) })
                .await;
            let opening = this
                .update_in(cx, |v, _, cx| {
                    let session = v.recording.as_ref()?;
                    let control = session.preparing.as_ref()?;
                    if v.closed || control.is_cancelled() {
                        return None;
                    }
                    Some(result.map(|value| (session.recover)(value, control.clone(), cx)))
                })
                .ok()
                .flatten();
            let Some(opening) = opening else {
                return;
            };
            let result = match opening {
                Ok(task) => task.await,
                Err(error) => Err(error),
            };
            let _ = this.update_in(cx, |v, w, cx| {
                let Some(session) = &mut v.recording else {
                    return;
                };
                let Some(control) = session.preparing.take() else {
                    return;
                };
                v.message = None;
                if !v.closed && !control.is_cancelled() {
                    match result {
                        Ok(()) => {
                            v.close(w, cx);
                        }
                        Err(reason) => {
                            v.message = Some(format!(
                                "{} · {reason}",
                                v.language
                                    .text("未能找回录屏，请重试", "Recovery failed. Try again")
                            ));
                            v.scan_recordings(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn clear_recording_hover(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.recording
            && std::mem::take(&mut session.more_hint)
        {
            cx.notify();
        }
        self.set_window_preview(None, cx);
    }

    fn set_window_preview(&mut self, id: Option<u64>, cx: &mut Context<Self>) {
        if self.window_preview.map(|(id, _)| id) == id {
            return;
        }
        let Some(session) = &self.recording else {
            return;
        };
        self.window_preview = id.and_then(|id| {
            if session.menu != Some(Menu::Source) {
                return None;
            }
            let bounds = session
                .setup
                .targets
                .windows
                .iter()
                .find(|t| t.id == id)?
                .bounds;
            Some((id, relative_window(bounds, self.desktop)))
        });
        #[cfg(windows)]
        self.update_followers(self.selected_area.then_some(self.doc.selection), cx);
        #[cfg(target_os = "macos")]
        for peer in self
            .peers
            .borrow()
            .iter()
            .filter(|p| p.entity_id() != cx.entity_id())
            .filter_map(|p| p.upgrade())
            .collect::<Vec<_>>()
        {
            peer.update(cx, |v, cx| {
                v.window_preview = self.window_preview;
                cx.notify();
            });
        }
        cx.notify();
    }

    fn visible_window_rect(&self, rect: Rect, w: &Window) -> Option<[f32; 4]> {
        let [x, y, width, height] = self.screen_rect(rect, w);
        let [vx, vy, vw, vh] = self.screen_rect(self.view_rect, w);
        let left = x.max(vx);
        let top = y.max(vy);
        let width = (x + width).min(vx + vw) - left;
        let height = (y + height).min(vy + vh) - top;
        (width > 0. && height > 0.).then_some([left, top, width, height])
    }

    pub(super) fn recording_outline(&self, rect: Rect, w: &Window) -> Div {
        let Some([left, top, width, height]) = self.visible_window_rect(rect, w) else {
            return div().absolute();
        };
        let color = Palette::new(self.night).orange;
        div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .border_1()
            .border_color(black().opacity(0.78))
            .child(
                div()
                    .size_full()
                    .border_2()
                    .border_color(color)
                    .bg(color.opacity(0.07)),
            )
    }

    fn recording_button(
        &self,
        id: impl Into<ElementId>,
        label: String,
        command: Command,
        active: bool,
        primary: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let material = NeutralMaterial::new(self.night);
        let palette = Palette::new(self.night);
        let (icon, text, dropdown) = match command {
            Command::Menu(Menu::Source) => (Some("icons/crop.svg"), true, true),
            Command::Menu(Menu::Mode) => (Some("icons/video.svg"), true, true),
            Command::Menu(Menu::Pointer) => (Some("icons/mouse-pointer-2.svg"), false, false),
            Command::Menu(Menu::Delay) => (Some("icons/clock.svg"), true, true),
            Command::Audio => (
                Some(if active {
                    "icons/volume-2.svg"
                } else {
                    "icons/volume-x.svg"
                }),
                false,
                false,
            ),
            Command::Begin => (Some("icons/circle-dot.svg"), true, false),
            Command::Menu(Menu::More) => (Some("icons/ellipsis.svg"), false, false),
            Command::Close => (Some("icons/x.svg"), false, false),

            _ => (None, true, false),
        };
        let ink = if primary {
            white()
        } else if active {
            palette.blue
        } else {
            palette.primary_text()
        };
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label.clone())
            .h(px(34.))
            .px(px(9.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .gap(px(6.))
            .justify_center()
            .flex_shrink_0()
            .cursor_pointer()
            .text_size(px(12.))
            .when(active, |el| el.bg(material.well()).text_color(palette.blue))
            .when(primary, |el| el.bg(rgb(0xdf363e)).text_color(white()))
            .hover(move |el| {
                if primary {
                    el.bg(rgb(0xcb2734))
                } else {
                    el.bg(material.control_hover())
                }
            })
            .when_some(icon, |el, icon| {
                el.child(svg().path(icon).size(px(16.)).text_color(ink))
            })
            .when(
                matches!(
                    command,
                    Command::Menu(Menu::Pointer) | Command::Audio | Command::Close
                ),
                |el| {
                    let hint = label.clone();
                    el.tooltip(move |_, cx| {
                        cx.new(|_| crate::settings_window::HelpTooltip {
                            text: hint.clone(),
                            night: palette.night,
                        })
                        .into()
                    })
                },
            )
            .when(matches!(command, Command::Menu(Menu::More)), |el| {
                el.on_hover(cx.listener(|v, over: &bool, _, cx| {
                    if let Some(session) = &mut v.recording {
                        session.more_hint = *over;
                        cx.notify();
                    }
                }))
            })
            .when(text, |el| el.child(div().min_w_0().truncate().child(label)))
            .when(dropdown, |el| {
                el.child(
                    svg()
                        .path("icons/chevron-down.svg")
                        .size(px(12.))
                        .text_color(palette.neutral),
                )
            })
            .on_click(cx.listener(move |v, _, w, cx| v.recording_command(command, w, cx)))
    }

    pub(super) fn recording_controls(&self, w: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(recording) = &self.recording else {
            return vec![];
        };
        if self.drag.is_some() {
            return vec![];
        }
        let language = self.language;
        let material = NeutralMaterial::new(self.night);
        let palette = Palette::new(self.night);
        let [vw, vh] = self.viewport(w);
        let no_delay = recording.setup.preferences.countdown == 0;
        let width = match (language, no_delay) {
            (Language::English, false) => 484_f32,
            (Language::English, true) => 520.,
            (_, true) => 532.,
            (_, false) => 510.,
        }
        .min((vw - 16.).max(0.));
        let (left, top) = recording_bar_origin(
            self.selected_area
                .then(|| self.screen_rect(self.doc.selection, w)),
            [vw, vh],
            width,
        );
        let source = match recording.setup.source {
            Source::Region => language.text("区域", "Region"),
            Source::Display(_) => language.text("全屏", "Display"),
            Source::Window(_) => language.text("窗口", "Window"),
        };
        let mode = if recording.setup.quick {
            language.text("快速录制", "Quick")
        } else {
            language.text("普通录制", "Normal")
        };
        let audio = if recording.setup.preferences.system_audio {
            language.text("系统声 开", "Audio on")
        } else {
            language.text("系统声 关", "Audio off")
        };
        let pointer = language.text("指针与点击效果", "Pointer and clicks");
        let delay = if recording.setup.preferences.countdown == 0 {
            language.text("无延迟", "No delay").to_owned()
        } else {
            format!("{}s", recording.setup.preferences.countdown)
        };
        let buttons = [
            (
                "record-source",
                source.to_owned(),
                Command::Menu(Menu::Source),
                false,
                false,
            ),
            (
                "record-mode",
                mode.to_owned(),
                Command::Menu(Menu::Mode),
                false,
                false,
            ),
            (
                "record-audio",
                audio.to_owned(),
                Command::Audio,
                recording.setup.preferences.system_audio,
                false,
            ),
            (
                "record-pointer",
                pointer.to_owned(),
                Command::Menu(Menu::Pointer),
                recording.setup.preferences.cursor || recording.setup.preferences.clicks,
                false,
            ),
            (
                "record-delay",
                delay,
                Command::Menu(Menu::Delay),
                false,
                false,
            ),
            (
                "record-start",
                language.text("开始录制", "Start").to_owned(),
                Command::Begin,
                false,
                true,
            ),
            (
                "record-more",
                recording.more_label(language).to_owned(),
                Command::Menu(Menu::More),
                matches!(recording.menu, Some(Menu::More | Menu::Recoveries)),
                false,
            ),
            (
                "record-close",
                language.text("关闭", "Close").to_owned(),
                Command::Close,
                false,
                false,
            ),
        ];
        let bar = div()
            .id("recording-setup-bar")
            .occlude()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(44.))
            .p(px(5.))
            .rounded(px(10.))
            .bg(material.settings_film())
            .border_1()
            .border_color(material.control_edge())
            .shadow(material.menu_shadow())
            .flex()
            .items_center()
            .gap(px(2.))
            .overflow_x_scroll()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(
                buttons
                    .into_iter()
                    .map(|(id, label, cmd, active, primary)| {
                        self.recording_button(id, label, cmd, active, primary, cx)
                    }),
            )
            .into_any_element();
        let mut result = vec![bar];
        if recording.more_hint
            && recording.menu.is_none()
            && self.message.is_none()
            && !recording.finder.offer_visible()
        {
            result.push(
                div()
                    .absolute()
                    .left(px((left + width
                        - if matches!(language, Language::English) {
                            214.
                        } else {
                            164.
                        })
                    .max(8.)))
                    .top(px(if top >= 42. { top - 36. } else { top + 50. }))
                    .bg(material.menu_fill())
                    .shadow(material.menu_shadow())
                    .rounded(px(6.))
                    .px(px(10.))
                    .py(px(6.))
                    .text_size(px(12.))
                    .child(recording.more_label(language))
                    .into_any_element(),
            );
        }
        if let Some((id, rect)) = self.window_preview
            && let Some((index, t)) = recording
                .setup
                .targets
                .windows
                .iter()
                .enumerate()
                .find(|(_, t)| t.id == id)
        {
            let (badge_left, badge_top, prefix) = match self.visible_window_rect(rect, w) {
                Some([x, y, _, _]) => (
                    (x + 8.).min((vw - 380.).max(8.)),
                    (y + 8.).min((vh - 34.).max(8.)),
                    language.text("预览", "Preview"),
                ),
                None => (
                    8.,
                    if top < vh / 2. { vh - 42. } else { 8. },
                    language.text("其他屏幕", "Other display"),
                ),
            };
            let label = format!("{prefix} {} · {}", index + 1, preview_title(&t.label));
            result.insert(
                0,
                div()
                    .absolute()
                    .left(px(badge_left))
                    .top(px(badge_top))
                    .max_w(px((vw - 16.).clamp(0., 372.)))
                    .px(px(9.))
                    .py(px(5.))
                    .bg(material.menu_fill())
                    .rounded(px(6.))
                    .shadow(material.menu_shadow())
                    .text_size(px(12.))
                    .truncate()
                    .child(label)
                    .into_any_element(),
            );
        }
        if matches!(recording.menu, Some(Menu::More | Menu::Recoveries)) {
            result.push(self.finder_panel(recording, [left + width, top, vw, vh], cx));
        } else if let Some(menu) = recording.menu {
            let mut items: Vec<(String, Command, bool)> = Vec::new();
            match menu {
                Menu::More | Menu::Recoveries => unreachable!(),
                Menu::Source => {
                    items.push((
                        language.text("区域", "Region").into(),
                        Command::Source(Source::Region),
                        recording.setup.source == Source::Region,
                    ));
                    for target in &recording.setup.targets.windows {
                        items.push((
                            target.label.clone(),
                            Command::Source(Source::Window(target.id)),
                            recording.setup.source == Source::Window(target.id),
                        ));
                    }
                    for target in &recording.setup.targets.displays {
                        items.push((
                            format!(
                                "{} · {}",
                                language.text("全屏", "Full screen"),
                                target.label
                            ),
                            Command::Source(Source::Display(target.id)),
                            recording.setup.source == Source::Display(target.id),
                        ));
                    }
                }
                Menu::Mode => {
                    items.push((
                        language
                            .text("普通录制 · 停止后预览", "Normal · preview after stopping")
                            .into(),
                        Command::Quick(false),
                        !recording.setup.quick,
                    ));
                    items.push((
                        language
                            .text("快速录制 · 直接保存 MP4", "Quick · save MP4 directly")
                            .into(),
                        Command::Quick(true),
                        recording.setup.quick,
                    ));
                }
                Menu::Pointer => {
                    items.push((
                        language.text("显示鼠标指针", "Show pointer").into(),
                        Command::Cursor,
                        recording.setup.preferences.cursor,
                    ));
                    items.push((
                        language.text("显示点击效果", "Show clicks").into(),
                        Command::Clicks,
                        recording.setup.preferences.clicks,
                    ));
                }
                Menu::Delay => {
                    for value in [0, 3, 5] {
                        items.push((
                            if value == 0 {
                                language.text("无延迟", "No delay").to_owned()
                            } else {
                                format!("{value} {}", language.text("秒", "seconds"))
                            },
                            Command::Delay(value),
                            recording.setup.preferences.countdown == value,
                        ));
                    }
                }
            }
            let panel_width = (match menu {
                Menu::Source => 352_f32,
                Menu::More | Menu::Recoveries => 280.,
                _ => 260.,
            })
            .min((vw - 16.).max(0.));

            let above = (top - 14.).max(0.);
            let below = (vh - top - 58.).max(0.);
            let panel_height = (items.len() as f32 * 34. + 12.)
                .min(above.max(below))
                .min(352.);
            let panel_top = if above >= panel_height {
                top - panel_height - 6.
            } else {
                (top + 50.).min((vh - panel_height - 8.).max(0.))
            };
            let panel = div()
                .id(("recording-setup-menu", menu as usize))
                .occlude()
                .absolute()
                .left(px((left
                    + match menu {
                        Menu::Source => 0.,
                        Menu::Mode => 70.,
                        Menu::Pointer => 165.,
                        Menu::Delay => 235.,
                        Menu::More | Menu::Recoveries => (width - panel_width).max(0.),
                    })
                .min((vw - panel_width - 8.).max(0.))))
                .top(px(panel_top))
                .w(px(panel_width))
                .h(px(panel_height))
                .p(px(5.))
                .rounded(px(10.))
                .bg(material.menu_fill())
                .border_1()
                .border_color(material.control_edge())
                .shadow(material.menu_shadow())
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .on_scroll(cx.listener(|v, _, _, cx| v.set_window_preview(None, cx)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(
                    items
                        .into_iter()
                        .enumerate()
                        .map(|(i, (label, cmd, active))| {
                            if let Command::Source(Source::Window(id)) = cmd {
                                let target = &recording.setup.targets.windows[i - 1];
                                let rect = target.bounds;
                                let over = self
                                    .window_preview
                                    .is_some_and(|(preview, _)| preview == id);
                                let dimensions = format!("{} × {}", rect.width, rect.height);
                                return div()
                                    .id(("record-window", i))
                                    .role(Role::Button)
                                    .aria_label(format!("{label} · {dimensions}"))
                                    .w_full()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(7.))
                                    .px(px(9.))
                                    .h(px(34.))
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .text_size(px(12.))
                                    .when(active, |el| {
                                        el.bg(material.well()).text_color(palette.blue)
                                    })
                                    .when(over, |el| el.bg(palette.orange.opacity(0.16)))
                                    .child(
                                        div()
                                            .w(px(16.))
                                            .flex_none()
                                            .text_color(if over {
                                                palette.orange
                                            } else {
                                                palette.neutral
                                            })
                                            .child(i.to_string()),
                                    )
                                    .child(div().flex_1().min_w_0().truncate().child(label))
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_color(palette.neutral)
                                            .text_size(px(11.))
                                            .child(dimensions),
                                    )
                                    .when(active, |el| {
                                        el.child(
                                            svg()
                                                .path("icons/check.svg")
                                                .size(px(14.))
                                                .text_color(palette.blue),
                                        )
                                    })
                                    .on_mouse_move(cx.listener(move |v, _, _, cx| {
                                        v.set_window_preview(Some(id), cx)
                                    }))
                                    .on_hover(cx.listener(move |v, over: &bool, _, cx| {
                                        if *over {
                                            v.set_window_preview(Some(id), cx);
                                        } else if v
                                            .window_preview
                                            .is_some_and(|(preview, _)| preview == id)
                                        {
                                            v.set_window_preview(None, cx);
                                        }
                                    }))
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        v.recording_command(cmd, w, cx)
                                    }));
                            }
                            self.recording_button(
                                ("record-menu-item", i),
                                label,
                                cmd,
                                active,
                                false,
                                cx,
                            )
                            .w_full()
                            .justify_start()
                            .when(
                                active && menu == Menu::Source,
                                |el| {
                                    el.child(
                                        svg()
                                            .path("icons/check.svg")
                                            .size(px(14.))
                                            .text_color(palette.blue),
                                    )
                                },
                            )
                        }),
                )
                .into_any_element();
            result.push(panel);
        }
        if recording.menu.is_none()
            && self.message.is_none()
            && !recording.saving
            && recording.preparing.is_none()
            && recording.finder.offer_visible()
        {
            result.push(self.interruption_prompt(recording, [left + width, top, vw, vh], cx));
        }
        if let Some(message) = &self.message {
            result.push(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(if top >= 46. { top - 38. } else { top + 50. }))
                    .max_w(px(width))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .bg(material.menu_fill())
                    .border_1()
                    .border_color(material.control_edge())
                    .text_color(palette.primary_text())
                    .text_size(px(12.))
                    .truncate()
                    .child(message.clone())
                    .into_any_element(),
            );
        }
        result
    }
}

fn preview_title(label: &str) -> String {
    let len = label.chars().count();
    if len <= 24 {
        return label.to_owned();
    }
    let start = label.chars().take(12).collect::<String>();
    let end = label.chars().skip(len - 10).collect::<String>();
    format!("{start}…{end}")
}

fn directory_label(path: &Path) -> String {
    path.file_name()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn relative_window(bounds: CaptureRect, desktop: PixelRect) -> Rect {
    Rect {
        x: (i64::from(bounds.x) - i64::from(desktop.x)) as f32,
        y: (i64::from(bounds.y) - i64::from(desktop.y)) as f32,
        width: bounds.width as f32,
        height: bounds.height as f32,
    }
}

fn recording_bar_origin(
    selection: Option<[f32; 4]>,
    [width, height]: [f32; 2],
    bar_width: f32,
) -> (f32, f32) {
    let (mut x, mut y) = selection.map_or((8., height - 52.), |[x, y, w, h]| {
        (x + w - bar_width, y + h + 8.)
    });
    if y + 44. > height - 8. {
        y = selection.map_or(height - 52., |[_, y, _, _]| y - 52.);
    }
    x = x.clamp(
        8_f32.min((width - bar_width).max(0.)),
        (width - bar_width - 8.).max(0.),
    );
    y = y.clamp(8_f32.min((height - 44.).max(0.)), (height - 52.).max(0.));
    (x, y)
}

impl Setup {
    pub fn new(preferences: RecordingPreferences, targets: RecordingTargets) -> Self {
        Self {
            source: Source::Region,
            preferences,
            quick: false,
            targets,
        }
    }

    /// Resolve an ID and its bounds from the same source list.
    pub fn take(&self, region: CaptureRect) -> Result<(RecordingTarget, CaptureRect), String> {
        self.take_for_platform(region, cfg!(target_os = "macos"))
    }

    fn take_for_platform(
        &self,
        region: CaptureRect,
        single_display: bool,
    ) -> Result<(RecordingTarget, CaptureRect), String> {
        match self.source {
            Source::Region if region.width > 0 && region.height > 0 => {
                if single_display
                    && self
                        .targets
                        .displays
                        .iter()
                        .filter(|display| contains(display.bounds, region))
                        .count()
                        != 1
                {
                    return Err("E_SCREEN_RECORD_CROSS_DISPLAY".into());
                }
                Ok((RecordingTarget::Region(region), region))
            }
            Source::Region => Err("E_SCREEN_RECORD_REGION: select a non-empty region".into()),
            Source::Display(id) => self
                .targets
                .displays
                .iter()
                .find(|target| target.id == id)
                .map(|target| (RecordingTarget::Display(id), target.bounds))
                .ok_or_else(|| "E_SCREEN_RECORD_TARGET: display no longer available".into()),
            Source::Window(id) => self
                .targets
                .windows
                .iter()
                .find(|target| target.id == id)
                .map(|target| (RecordingTarget::Window(id), target.bounds))
                .ok_or_else(|| "E_SCREEN_RECORD_TARGET: window no longer available".into()),
        }
    }
}

pub(crate) fn resolve_current_target(
    target: RecordingTarget,
    bounds: CaptureRect,
) -> Result<(RecordingTarget, CaptureRect), String> {
    let mut setup = Setup::new(
        RecordingPreferences::default(),
        ameow_next::screen_recording::available_targets()?,
    );
    setup.source = match target {
        RecordingTarget::Region(_) => Source::Region,
        RecordingTarget::Display(id) => Source::Display(id),
        RecordingTarget::Window(id) => Source::Window(id),
    };
    setup.take(bounds)
}

fn contains(display: CaptureRect, region: CaptureRect) -> bool {
    i64::from(region.x) >= i64::from(display.x)
        && i64::from(region.y) >= i64::from(display.y)
        && i64::from(region.x) + i64::from(region.width)
            <= i64::from(display.x) + i64::from(display.width)
        && i64::from(region.y) + i64::from(region.height)
            <= i64::from(display.y) + i64::from(display.height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ameow_next::screen_recording::CaptureTarget;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> CaptureRect {
        CaptureRect {
            x,
            y,
            width,
            height,
        }
    }

    fn setup() -> Setup {
        Setup::new(
            RecordingPreferences::default(),
            RecordingTargets {
                displays: vec![CaptureTarget {
                    id: 7,
                    label: "Display".into(),
                    bounds: rect(-1920, 0, 1920, 1080),
                }],
                windows: vec![CaptureTarget {
                    id: 11,
                    label: "Window".into(),
                    bounds: rect(-500, 20, 400, 300),
                }],
            },
        )
    }

    #[::core::prelude::v1::test]
    fn region_is_preserved_and_empty_region_is_rejected() {
        let setup = setup();
        let region = rect(-100, 25, 50, 60);
        let (target, bounds) = setup.take(region).unwrap();
        assert!(matches!(target, RecordingTarget::Region(value) if value == region));
        assert_eq!(bounds, region);
        assert!(setup.take(rect(0, 0, 0, 10)).is_err());
        assert!(!setup.quick);
    }

    #[::core::prelude::v1::test]
    fn source_ids_keep_their_own_physical_bounds() {
        let mut setup = setup();
        setup.source = Source::Display(7);
        let (target, bounds) = setup.take(rect(1, 2, 3, 4)).unwrap();
        assert!(matches!(target, RecordingTarget::Display(7)));
        assert_eq!(bounds, rect(-1920, 0, 1920, 1080));
        setup.source = Source::Window(11);
        let (target, bounds) = setup.take(rect(1, 2, 3, 4)).unwrap();
        assert!(matches!(target, RecordingTarget::Window(11)));
        assert_eq!(bounds, rect(-500, 20, 400, 300));
        setup.source = Source::Window(7);
        assert!(setup.take(rect(1, 2, 3, 4)).is_err());
    }

    #[::core::prelude::v1::test]
    fn setup_bar_flips_above_selection_and_stays_on_screen() {
        assert_eq!(
            recording_bar_origin(Some([100., 90., 300., 200.]), [900., 640.], 500.),
            (8., 298.)
        );
        assert_eq!(
            recording_bar_origin(Some([100., 520., 300., 110.]), [900., 640.], 500.),
            (8., 468.)
        );
        let (x, y) = recording_bar_origin(Some([0., 0., 320., 240.]), [320., 240.], 304.);
        assert!(x >= 0. && x + 304. <= 320. && y >= 0. && y + 44. <= 240.);
    }

    #[::core::prelude::v1::test]
    fn mac_region_must_fit_one_unambiguous_display() {
        let mut setup = setup();
        setup.targets.displays.push(CaptureTarget {
            id: 8,
            label: "Other".into(),
            bounds: rect(0, 0, 1920, 1080),
        });
        assert!(
            setup
                .take_for_platform(rect(-100, 0, 100, 100), true)
                .is_ok()
        );
        assert!(
            setup
                .take_for_platform(rect(-100, 0, 101, 100), true)
                .is_err()
        );
        assert!(
            setup
                .take_for_platform(rect(-100, 0, 101, 100), false)
                .is_ok()
        );
        setup.targets.displays.push(CaptureTarget {
            id: 9,
            label: "Mirrored".into(),
            bounds: rect(-1920, 0, 1920, 1080),
        });
        assert!(
            setup
                .take_for_platform(rect(-100, 0, 100, 100), true)
                .is_err()
        );
    }
}
