use super::shadow_raster::{self, Shape};
use objc2::{AnyThread, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSBackingStoreType, NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSImage, NSWindow,
    NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};

/// AppKit moves child windows with their parent. Only resize or backing-scale
/// changes or appearance switches need a new bitmap.
#[derive(Default)]
pub(crate) struct PinLight {
    child: Option<((Shape, bool, bool), Retained<NSWindow>)>,
}
impl PinLight {
    fn clear(&mut self) {
        if let Some((_, child)) = self.child.take() {
            if let Some(owner) = child.parentWindow() {
                owner.removeChildWindow(&child);
                owner.setHasShadow(true);
            }
            child.orderOut(None);
        }
    }
    pub(crate) fn sync(
        &mut self,
        w: &gpui::Window,
        selected: bool,
        thumbnail: bool,
    ) -> Result<(), String> {
        if (!selected && !thumbnail) || !w.is_visible() {
            self.clear();
            return Ok(());
        }
        let owner = crate::native::handle(w)
            .window()
            .ok_or("PIN window unavailable")?;
        if !owner.isVisible() {
            self.clear();
            return Ok(());
        }
        let f = owner.frame();
        let scale = owner.backingScaleFactor();
        let shape = Shape {
            width: (f.size.width * scale).round() as u32,
            height: (f.size.height * scale).round() as u32,
            dpi: (scale * 96.).round() as u32,
        };
        let appearance = (shape, selected, thumbnail);
        if self
            .child
            .as_ref()
            .is_some_and(|(key, _)| *key == appearance)
        {
            return Ok(());
        }
        let mut pixels = shadow_raster::render(shape, selected, thumbnail)?;
        let padding = pixels.padding as f64 / scale;
        let size = NSSize::new(pixels.width as f64 / scale, pixels.height as f64 / scale);
        let frame = NSRect::new(
            NSPoint::new(f.origin.x - padding, f.origin.y - padding),
            size,
        );
        // Null planes ask AppKit to own a packed, premultiplied RGBA bitmap.
        let rep=unsafe {NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(NSBitmapImageRep::alloc(),std::ptr::null_mut(),pixels.width as isize,pixels.height as isize,8,4,true,false,NSDeviceRGBColorSpace,pixels.width as isize*4,32)}.ok_or("PIN shadow bitmap unavailable")?;
        let dst = rep.bitmapData();
        if dst.is_null() {
            return Err("PIN shadow buffer unavailable".into());
        }
        for pixel in pixels.bgra.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        unsafe {
            std::ptr::copy_nonoverlapping(pixels.bgra.as_ptr(), dst, pixels.bgra.len());
        }
        rep.setSize(size);
        let image = NSImage::initWithSize(NSImage::alloc(), size);
        image.addRepresentation(&rep);
        let color = NSColor::colorWithPatternImage(&image);
        if let Some((key, child)) = &mut self.child {
            child.setBackgroundColor(Some(&color));
            child.setFrame_display(frame, true);
            *key = appearance;
        } else {
            let child = unsafe {
                NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(crate::native::marker()),
                    frame,
                    NSWindowStyleMask::Borderless,
                    NSBackingStoreType::Buffered,
                    false,
                )
            };
            unsafe {
                child.setReleasedWhenClosed(false);
            }
            child.setOpaque(false);
            child.setHasShadow(false);
            child.setIgnoresMouseEvents(true);
            child.setExcludedFromWindowsMenu(true);
            child.setLevel(owner.level());
            child.setBackgroundColor(Some(&color));
            unsafe {
                owner.addChildWindow_ordered(&child, NSWindowOrderingMode::Below);
            }
            owner.setHasShadow(false);
            self.child = Some((appearance, child));
        }
        Ok(())
    }
}
impl Drop for PinLight {
    fn drop(&mut self) {
        self.clear();
    }
}
