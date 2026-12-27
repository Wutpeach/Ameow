use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::{
            Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute},
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{Result, w},
};

const SUBCLASS: usize = 0x414d4e53;
const CLASS: windows::core::PCWSTR = w!("Ameow.Notes.PassiveShadow");
#[cfg(all(feature = "notes-fixture", debug_assertions))]
const FIXTURE_VISIBILITY: u32 = WM_APP + 0x4e53;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shape {
    width: i32,
    height: i32,
    dpi: u32,
}

impl Shape {
    fn scale(self) -> f32 {
        self.dpi as f32 / 96.
    }
    fn padding(self) -> i32 {
        (32. * self.scale()).ceil() as i32
    }
    fn size(self) -> Option<SIZE> {
        let padding = self.padding().checked_mul(2)?;
        let cx = self.width.checked_add(padding)?;
        let cy = self.height.checked_add(padding)?;
        // Bound native bitmap allocation, including pathological external resizes.
        (self.dpi > 0 && self.width > 0 && self.height > 0 && cx as i64 * cy as i64 <= 16_777_216)
            .then_some(SIZE { cx, cy })
    }
    fn alpha(self, x: i32, y: i32) -> u8 {
        let scale = self.scale();
        let padding = self.padding() as f32;
        let x = (x as f32 + 0.5 - padding) / scale;
        let y = (y as f32 + 0.5 - padding) / scale;
        let width = self.width as f32 / scale;
        let height = self.height as f32 / scale;
        let radius = super::super::chrome::NOTES_SURFACE_RADIUS
            .min(width * 0.5)
            .min(height * 0.5);
        let distance = |offset: f32| {
            let dx = (x - width * 0.5).abs() - (width * 0.5 - radius);
            let dy = (y - offset - height * 0.5).abs() - (height * 0.5 - radius);
            dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - radius
        };
        // Only the exterior belongs to this HWND. A filled centre becomes a
        // visible black slab whenever DWM presents the two resized surfaces
        // on different frames. Keep the accepted exterior falloff unchanged.
        if distance(0.) <= 0. {
            return 0;
        }
        let alpha = 0.16 / (1. + (distance(2.) * 1.7 / 3.).exp())
            + 0.12 / (1. + (distance(6.) * 1.7 / 9.).exp());
        (alpha * 255.).round() as u8
    }
}

struct Texture {
    shape: Shape,
    capacity: SIZE,
    bits: *mut u32,
    kernel: Rc<Kernel>,
    dirty: bool,
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}

// A rounded rectangle's four corners and straight edges are translation
// invariant. Evaluate the distance field once per DPI, not for every pixel
// of a full-sized window during every WM_SIZE. The middle remains transparent.
struct Kernel {
    shape: Shape,
    cut: i32,
    pixels: Vec<u32>,
}

impl Kernel {
    fn new(dpi: u32) -> Self {
        let edge = (128. * dpi as f32 / 96.).ceil() as i32;
        let shape = Shape {
            width: edge,
            height: edge,
            dpi,
        };
        let size = shape.size().expect("bounded shadow kernel");
        let pixels = (0..size.cy)
            .flat_map(|y| (0..size.cx).map(move |x| (shape.alpha(x, y) as u32) << 24))
            .collect();
        Self {
            shape,
            cut: shape.padding() + (26. * shape.scale()).ceil() as i32,
            pixels,
        }
    }
    fn paint(&self, shape: Shape, pixels: &mut [u32], stride: usize) {
        let size = shape.size().expect("validated shadow dimensions");
        let reference = self.shape.size().unwrap();
        if size.cx < self.cut * 2 || size.cy < self.cut * 2 {
            for y in 0..size.cy {
                for x in 0..size.cx {
                    pixels[y as usize * stride + x as usize] = (shape.alpha(x, y) as u32) << 24;
                }
            }
            return;
        }
        let cut = self.cut as usize;
        let width = size.cx as usize;
        let reference_width = reference.cx as usize;
        for y in 0..size.cy {
            let source_y = if y < self.cut {
                y
            } else if y >= size.cy - self.cut {
                reference.cy - (size.cy - y)
            } else {
                self.cut
            };
            let source = &self.pixels[source_y as usize * reference_width..][..reference_width];
            let row = &mut pixels[y as usize * stride..][..width];
            row[..cut].copy_from_slice(&source[..cut]);
            row[cut..width - cut].fill(source[cut]);
            row[width - cut..].copy_from_slice(&source[reference_width - cut..]);
        }
    }
}

impl Texture {
    fn new(shape: Shape, kernel: Rc<Kernel>) -> Result<Self> {
        let size = shape.size().ok_or_else(|| {
            windows::core::Error::from_hresult(windows::Win32::Foundation::E_INVALIDARG)
        })?;
        let capacity = SIZE {
            cx: (size.cx + 63) / 64 * 64,
            cy: (size.cy + 63) / 64 * 64,
        };
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            return Err(windows::core::Error::from_win32());
        }
        let mut texture = Self {
            shape,
            capacity,
            bits: std::ptr::null_mut(),
            kernel,
            dirty: true,
            dc,
            bitmap: HBITMAP::default(),
            previous: HGDIOBJ::default(),
        };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: capacity.cx,
                biHeight: -capacity.cy,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        texture.bitmap =
            unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)? };
        texture.previous = unsafe { SelectObject(dc, texture.bitmap.into()) };
        if bits.is_null() || texture.previous.is_invalid() || texture.previous.0 as isize == -1 {
            return Err(windows::core::Error::from_win32());
        }
        texture.bits = bits.cast();
        texture.paint(shape);
        Ok(texture)
    }
    fn paint(&mut self, shape: Shape) {
        self.shape = shape;
        let pixels = unsafe {
            std::slice::from_raw_parts_mut(
                self.bits,
                (self.capacity.cx * self.capacity.cy) as usize,
            )
        };
        self.kernel.paint(shape, pixels, self.capacity.cx as usize);
        self.dirty = true;
    }
    fn upload(&self, hwnd: HWND, at: POINT) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            BlendFlags: 0,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&at),
                self.shape.size().as_ref().map(|s| s as *const _),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }
}

impl Drop for Texture {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_invalid() && self.previous.0 as isize != -1 {
                SelectObject(self.dc, self.previous);
            }
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
            let _ = DeleteDC(self.dc);
        }
    }
}

struct Shadow {
    hwnd: Cell<HWND>,
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    notes: HWND,
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    raster_count: Cell<usize>,
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    pair_count: Cell<usize>,
    texture: RefCell<Option<Texture>>,
    syncing: Cell<bool>,
    visibility_transaction: Cell<bool>,
    pending: Cell<bool>,
    hidden: Cell<bool>,
    dead: Cell<bool>,
}

impl Shadow {
    fn prepare(&self, shape: Shape) -> Result<()> {
        if shape.size().is_none() {
            return Err(windows::core::Error::from_hresult(
                windows::Win32::Foundation::E_INVALIDARG,
            ));
        }
        let mut cache = self.texture.borrow_mut();
        if cache.as_ref().map(|t| t.shape) == Some(shape) {
            return Ok(());
        }
        let size = shape.size().unwrap();
        if let Some(texture) = cache.as_mut() {
            if texture.shape.dpi == shape.dpi
                && texture.capacity.cx >= size.cx
                && texture.capacity.cy >= size.cy
            {
                texture.paint(shape);
                return Ok(());
            }
        }
        let kernel = cache
            .as_ref()
            .filter(|t| t.shape.dpi == shape.dpi)
            .map(|t| t.kernel.clone())
            .unwrap_or_else(|| Rc::new(Kernel::new(shape.dpi)));
        *cache = Some(Texture::new(shape, kernel)?);
        Ok(())
    }
    fn prepare_resize(&self, notes: HWND, position: &WINDOWPOS) {
        if self.dead.get()
            || self.syncing.get()
            || self.visibility_transaction.get()
            || position.flags.contains(SWP_NOSIZE)
        {
            return;
        }
        // Prepare only: never publish guessed geometry or re-enter the parent.
        // WINDOWPOSCHANGED reconciles constraints and uploads actual geometry.
        let result = (|| -> Result<()> {
            unsafe {
                let mut outer = RECT::default();
                let mut client = RECT::default();
                GetWindowRect(notes, &mut outer)?;
                GetClientRect(notes, &mut client)?;
                let shape = Shape {
                    width: position.cx - (outer.right - outer.left - client.right),
                    height: position.cy - (outer.bottom - outer.top - client.bottom),
                    dpi: GetDpiForWindow(notes),
                };
                if shape.width > 0 && shape.height > 0 {
                    self.prepare(shape)?;
                }
                Ok(())
            }
        })();
        if let Err(error) = result {
            self.destroy();
            eprintln!("Notes shadow preparation failed: {error}");
        }
    }
    fn hide(&self) {
        let hwnd = self.hwnd.get();
        if !hwnd.is_invalid() && unsafe { IsWindowVisible(hwnd) }.as_bool() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
    fn destroy(&self) {
        self.dead.set(true);
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        unsafe {
            let _ = RemovePropW(self.notes, w!("AMEOW_NOTES_SHADOW_HWND"));
            let _ = RemovePropW(self.notes, w!("AMEOW_NOTES_SHADOW_RASTER_COUNT"));
            let _ = RemovePropW(self.notes, w!("AMEOW_NOTES_SHADOW_PAIR_COUNT"));
        }
        let hwnd = self.hwnd.replace(HWND::default());
        if !hwnd.is_invalid() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
                let _ = DestroyWindow(hwnd);
            }
        }
    }
    fn sync(&self, notes: HWND) {
        if self.dead.get() {
            return;
        }
        if self.visibility_transaction.get() {
            self.pending.set(true);
            return;
        }
        if self.syncing.replace(true) {
            self.pending.set(true);
            return;
        }
        loop {
            self.pending.set(false);
            if let Err(error) = self.update(notes, true) {
                self.destroy();
                eprintln!("Notes shadow disabled: {error}");
            }
            if self.dead.get() || !self.pending.get() {
                break;
            }
        }
        if self.dead.get() {
            self.texture.borrow_mut().take();
        }
        self.syncing.set(false);
    }
    fn update(&self, notes: HWND, present: bool) -> Result<()> {
        unsafe {
            let hwnd = self.hwnd.get();
            if IsIconic(notes).as_bool() {
                self.hide();
                return Ok(());
            }
            let mut client = RECT::default();
            let mut origin = POINT::default();
            GetClientRect(notes, &mut client)?;
            if !ClientToScreen(notes, &mut origin).as_bool() {
                return Err(windows::core::Error::from_win32());
            }
            let shape = Shape {
                width: client.right - client.left,
                height: client.bottom - client.top,
                dpi: GetDpiForWindow(notes),
            };
            if shape.width == 0 || shape.height == 0 {
                self.hide();
                return Ok(());
            }
            if shape.dpi == 0 || shape.size().is_none() {
                return Err(windows::core::Error::from_win32());
            }
            let at = POINT {
                x: origin.x - shape.padding(),
                y: origin.y - shape.padding(),
            };
            self.prepare(shape)?;
            {
                let mut cache = self.texture.borrow_mut();
                if let Some(texture) = cache.as_mut().filter(|t| t.dirty) {
                    texture.upload(hwnd, at)?;
                    if self.dead.get() {
                        return Ok(());
                    }
                    #[cfg(all(feature = "notes-fixture", debug_assertions))]
                    {
                        let count = self.raster_count.get().saturating_add(1);
                        self.raster_count.set(count);
                        let _ = SetPropW(
                            notes,
                            w!("AMEOW_NOTES_SHADOW_RASTER_COUNT"),
                            Some(windows::Win32::Foundation::HANDLE(count as *mut _)),
                        );
                    }
                    texture.dirty = false;
                }
            }
            if self.dead.get() {
                return Ok(());
            }
            if !present {
                return Ok(());
            }
            if self.hidden.get() || !IsWindowVisible(notes).as_bool() || IsIconic(notes).as_bool() {
                self.hide();
                return Ok(());
            }
            let mut affinity = 0;
            let mut current_affinity = 0;
            GetWindowDisplayAffinity(notes, &mut affinity)?;
            GetWindowDisplayAffinity(hwnd, &mut current_affinity)?;
            if affinity != current_affinity {
                SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(affinity))?;
            }
            let topmost = GetWindowLongPtrW(notes, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
            let shadow_topmost =
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
            if topmost != shadow_topmost {
                SetWindowPos(
                    hwnd,
                    Some(if topmost {
                        HWND_TOPMOST
                    } else {
                        HWND_NOTOPMOST
                    }),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )?;
            }
            if self.dead.get() {
                return Ok(());
            }
            let mut rect = RECT::default();
            GetWindowRect(hwnd, &mut rect)?;
            let size = shape.size().expect("validated shadow dimensions");
            let misplaced = rect.left != at.x
                || rect.top != at.y
                || rect.right - rect.left != size.cx
                || rect.bottom - rect.top != size.cy;
            let behind = GetWindow(hwnd, GW_HWNDPREV).ok() == Some(notes);
            let visible = IsWindowVisible(hwnd).as_bool();
            if self.hidden.get() || !IsWindowVisible(notes).as_bool() || IsIconic(notes).as_bool() {
                self.hide();
                return Ok(());
            }
            if misplaced || !behind || !visible {
                // This popup is deliberately unowned. Owned popups cannot sit behind their owner.
                SetWindowPos(
                    hwnd,
                    Some(notes),
                    at.x,
                    at.y,
                    size.cx,
                    size.cy,
                    SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                )?;
            }
            Ok(())
        }
    }
}

impl Drop for Shadow {
    fn drop(&mut self) {
        self.destroy();
    }
}

pub(super) fn install(notes: HWND) {
    unsafe {
        if GetWindowSubclass(notes, Some(notes_event), SUBCLASS, None).as_bool() {
            return;
        }
        let create = || -> Result<HWND> {
            let instance = HINSTANCE(GetModuleHandleW(None)?.0);
            let mut class = WNDCLASSW::default();
            if GetClassInfoW(Some(instance), CLASS, &mut class).is_err() {
                let class = WNDCLASSW {
                    lpfnWndProc: Some(shadow_event),
                    hInstance: instance,
                    lpszClassName: CLASS,
                    ..Default::default()
                };
                if RegisterClassW(&class) == 0 {
                    return Err(windows::core::Error::from_win32());
                }
            }
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                CLASS,
                w!(""),
                WS_POPUP | WS_DISABLED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?;
            let disable_transitions = windows::core::BOOL(1);
            if let Err(error) = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                &disable_transitions as *const _ as *const _,
                std::mem::size_of_val(&disable_transitions) as u32,
            ) {
                let _ = DestroyWindow(hwnd);
                return Err(error);
            }
            Ok(hwnd)
        };
        let hwnd = match create() {
            Ok(hwnd) => hwnd,
            Err(error) => {
                eprintln!("Notes shadow unavailable: {error}");
                return;
            }
        };
        let shadow = Rc::new(Shadow {
            hwnd: Cell::new(hwnd),
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            notes,
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            raster_count: Cell::new(0),
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            pair_count: Cell::new(0),
            texture: RefCell::new(None),
            syncing: Cell::new(false),
            visibility_transaction: Cell::new(false),
            pending: Cell::new(false),
            hidden: Cell::new(!IsWindowVisible(notes).as_bool()),
            dead: Cell::new(false),
        });
        let data = Rc::into_raw(shadow.clone());
        if !SetWindowSubclass(notes, Some(notes_event), SUBCLASS, data as usize).as_bool() {
            drop(Rc::from_raw(data));
            return;
        }
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let _ = SetPropW(
            notes,
            w!("AMEOW_NOTES_SHADOW_HWND"),
            Some(windows::Win32::Foundation::HANDLE(hwnd.0)),
        );
        shadow.sync(notes);
    }
}

fn installed(notes: HWND) -> Option<Rc<Shadow>> {
    let mut data = 0;
    if unsafe { GetWindowSubclass(notes, Some(notes_event), SUBCLASS, Some(&mut data)) }.as_bool() {
        let raw = data as *const Shadow;
        unsafe {
            Rc::increment_strong_count(raw);
        }
        Some(unsafe { Rc::from_raw(raw) })
    } else {
        None
    }
}

pub(super) fn disable(notes: HWND) {
    if let Some(shadow) = installed(notes) {
        shadow.destroy();
        if let Ok(mut cache) = shadow.texture.try_borrow_mut() {
            cache.take();
        }
    }
}

pub(super) fn paired_visibility(notes: HWND, visible: bool) -> bool {
    let Some(shadow) = installed(notes) else {
        return false;
    };
    if shadow.dead.get()
        || shadow.syncing.get()
        || shadow.visibility_transaction.get()
        || unsafe { IsIconic(notes).as_bool() || IsZoomed(notes).as_bool() }
    {
        return false;
    }
    shadow.visibility_transaction.set(true);
    let result = (|| -> Result<()> {
        unsafe {
            let hwnd = shadow.hwnd.get();
            let mut at = POINT::default();
            let mut size = SIZE::default();
            if visible {
                // Prepare pixels without publishing a separate visibility change.
                shadow.update(notes, false)?;
                if shadow.dead.get() {
                    return Err(windows::core::Error::from_hresult(
                        windows::Win32::Foundation::E_FAIL,
                    ));
                }
                let shape = shadow
                    .texture
                    .borrow()
                    .as_ref()
                    .map(|t| t.shape)
                    .ok_or_else(|| {
                        windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)
                    })?;
                if !ClientToScreen(notes, &mut at).as_bool() {
                    return Err(windows::core::Error::from_win32());
                }
                at.x -= shape.padding();
                at.y -= shape.padding();
                size = shape.size().expect("cached shadow dimensions");
                let mut affinity = 0;
                let mut current = 0;
                GetWindowDisplayAffinity(notes, &mut affinity)?;
                GetWindowDisplayAffinity(hwnd, &mut current)?;
                if affinity != current {
                    SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(affinity))?;
                }
            }
            shadow.hidden.set(!visible);
            let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            let batch = BeginDeferWindowPos(2)?;
            // Stage shadow first, then Notes at the same topmost insertion point.
            // This promotes both in one batch and leaves Notes immediately above its shadow.
            let batch = DeferWindowPos(
                batch,
                hwnd,
                if visible { Some(HWND_TOPMOST) } else { None },
                at.x,
                at.y,
                size.cx,
                size.cy,
                flags
                    | if visible {
                        SWP_SHOWWINDOW
                    } else {
                        SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER
                    },
            )?;
            let batch = DeferWindowPos(
                batch,
                notes,
                if visible { Some(HWND_TOPMOST) } else { None },
                0,
                0,
                0,
                0,
                flags
                    | SWP_NOMOVE
                    | SWP_NOSIZE
                    | if visible {
                        SWP_SHOWWINDOW
                    } else {
                        SWP_HIDEWINDOW | SWP_NOZORDER
                    },
            )?;
            EndDeferWindowPos(batch)
        }
    })();
    shadow.visibility_transaction.set(false);
    match result {
        Ok(()) => {
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            if !shadow.dead.get() {
                let count = shadow.pair_count.get().saturating_add(1);
                shadow.pair_count.set(count);
                unsafe {
                    let _ = SetPropW(
                        notes,
                        w!("AMEOW_NOTES_SHADOW_PAIR_COUNT"),
                        Some(windows::Win32::Foundation::HANDLE(count as *mut _)),
                    );
                }
            }
            shadow.sync(notes);
            true
        }
        Err(error) => {
            shadow.destroy();
            shadow.texture.borrow_mut().take();
            eprintln!("Notes shadow visibility failed: {error}");
            false
        }
    }
}

fn resize_hit(hwnd: HWND, lp: LPARAM) -> Option<LRESULT> {
    unsafe {
        if IsZoomed(hwnd).as_bool()
            || GetWindowLongPtrW(hwnd, GWL_STYLE) & WS_THICKFRAME.0 as isize == 0
        {
            return None;
        }
        let mut outer = RECT::default();
        let mut client = RECT::default();
        let mut origin = POINT::default();
        GetWindowRect(hwnd, &mut outer).ok()?;
        GetClientRect(hwnd, &mut client).ok()?;
        if !ClientToScreen(hwnd, &mut origin).as_bool() {
            return None;
        }
        let x = lp.0 as i16 as i32;
        let y = (lp.0 >> 16) as i16 as i32;
        if x < outer.left || x >= outer.right || y < outer.top || y >= outer.bottom {
            return None;
        }
        let dpi = GetDpiForWindow(hwnd);
        let top = GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi)
            + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        let left = x <= origin.x;
        let right = x >= origin.x + client.right - 1;
        let top = y <= origin.y + top;
        let bottom = y >= origin.y + client.bottom;
        let hit = match (left, right, top, bottom) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, _, _, _) => HTLEFT,
            (_, true, _, _) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            _ => return None,
        };
        Some(LRESULT(hit as isize))
    }
}

unsafe extern "system" fn notes_event(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let raw = data as *const Shadow;
    unsafe {
        Rc::increment_strong_count(raw);
    }
    let shadow = unsafe { Rc::from_raw(raw) };
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    if message == FIXTURE_VISIBILITY {
        let visible = match wp.0 {
            0 => false,
            1 | 2 => true,
            _ => return LRESULT(0),
        };
        if !paired_visibility(hwnd, visible) {
            unsafe {
                if visible {
                    let _ = SetWindowPos(
                        hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                } else {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
        return LRESULT(1);
    }
    if message == WM_NCDESTROY {
        // Keep this callback's Rc alive across DefSubclassProc and nested destruction.
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(notes_event), id);
        }
        shadow.destroy();
        drop(unsafe { Rc::from_raw(raw) });
        return unsafe { DefSubclassProc(hwnd, message, wp, lp) };
    }
    if message == WM_NCHITTEST {
        if let Some(hit) = resize_hit(hwnd, lp) {
            return hit;
        }
    }
    if message == WM_SHOWWINDOW {
        shadow.hidden.set(wp.0 == 0);
    }
    if (message == WM_SHOWWINDOW && wp.0 == 0)
        || (message == WM_SIZE && wp.0 == SIZE_MINIMIZED as usize)
    {
        if !shadow.visibility_transaction.get() {
            shadow.hide();
        }
    }
    if message == WM_WINDOWPOSCHANGING && lp.0 != 0 {
        let position = unsafe { &*(lp.0 as *const WINDOWPOS) };
        shadow.prepare_resize(hwnd, position);
        if position.flags.contains(SWP_HIDEWINDOW) {
            shadow.hidden.set(true);
            if !shadow.visibility_transaction.get() {
                shadow.hide();
            }
        } else if position.flags.contains(SWP_SHOWWINDOW) {
            shadow.hidden.set(false);
        }
    }
    let result = unsafe { DefSubclassProc(hwnd, message, wp, lp) };
    if matches!(
        message,
        WM_WINDOWPOSCHANGED
            | WM_SHOWWINDOW
            | WM_SIZE
            | WM_DPICHANGED
            | WM_ACTIVATE
            | WM_STYLECHANGED
            | WM_EXITSIZEMOVE
    ) {
        shadow.sync(hwnd);
    }
    result
}

unsafe extern "system" fn shadow_event(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match message {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, message, wp, lp) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shadow_follows_rounded_card_and_fades_outside() {
        let shape = Shape {
            width: 368,
            height: 440,
            dpi: 96,
        };
        let p = shape.padding();
        assert!(shape.alpha(p, p) < shape.alpha(p + 18, p - 1));
        assert_eq!(shape.alpha(p + 184, p + 220), 0);
        assert!(shape.alpha(p + 184, p - 2) > shape.alpha(p + 184, p - 12));
        assert_eq!(shape.alpha(0, 0), 0);
        assert_eq!(shape.alpha(p + 184, 0), 0);
        assert_eq!(shape.alpha(p + 184, shape.size().unwrap().cy - 1), 0);
    }
    #[test]
    fn shadow_dimensions_scale_and_reject_oversized_bitmaps() {
        let shape = Shape {
            width: 368,
            height: 440,
            dpi: 96,
        };
        let scaled = Shape {
            width: 736,
            height: 880,
            dpi: 192,
        };
        assert_eq!(scaled.padding(), shape.padding() * 2);
        assert_eq!(scaled.size().unwrap().cx, shape.size().unwrap().cx * 2);
        assert_eq!(scaled.size().unwrap().cy, shape.size().unwrap().cy * 2);
        assert!(
            Shape {
                width: i32::MAX,
                ..shape
            }
            .size()
            .is_none()
        );
    }
    #[test]
    fn shadow_cached_edges_match_analytic_exterior_at_each_dpi() {
        for dpi in [96, 120, 144, 192] {
            let kernel = Kernel::new(dpi);
            for (width, height) in [(320, 160), (359, 223), (464, 340), (711, 509)] {
                let shape = Shape {
                    width: width * dpi as i32 / 96,
                    height: height * dpi as i32 / 96,
                    dpi,
                };
                let size = shape.size().unwrap();
                let mut pixels = vec![u32::MAX; (size.cx * size.cy) as usize];
                kernel.paint(shape, &mut pixels, size.cx as usize);
                for y in 0..size.cy {
                    for x in 0..size.cx {
                        let cached = (pixels[(y * size.cx + x) as usize] >> 24) as i32;
                        assert!(
                            (cached - shape.alpha(x, y) as i32).abs() <= 1,
                            "{shape:?} ({x},{y})"
                        );
                    }
                }
            }
        }
    }
}
