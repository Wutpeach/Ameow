use crate::capture_annotation::ImageData;
use ameow_next::screen_capture::PixelRect;

pub(super) struct PointerStamp {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    black: Vec<u8>,
    white: Vec<u8>,
}
impl PointerStamp {
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(super) fn generated_fixture(x: i32, y: i32) -> Self {
        let pixels = [12, 34, 56, 0].repeat(4);
        Self {
            x,
            y,
            width: 2,
            height: 2,
            black: pixels.clone(),
            white: pixels,
        }
    }
    pub fn paint(&self, image: &mut ImageData, desktop: PixelRect) {
        for y in 0..self.height {
            for x in 0..self.width {
                let target_x = i64::from(self.x) + i64::from(x) - i64::from(desktop.x);
                let target_y = i64::from(self.y) + i64::from(y) - i64::from(desktop.y);
                if target_x < 0
                    || target_y < 0
                    || target_x >= i64::from(image.width)
                    || target_y >= i64::from(image.height)
                {
                    continue;
                }
                let source = ((y * self.width + x) * 4) as usize;
                let target = (target_y as usize * image.width as usize + target_x as usize) * 4;
                for channel in 0..3 {
                    let black = i32::from(self.black[source + channel]);
                    let white = i32::from(self.white[source + channel]);
                    image.rgba[target + channel] = (black
                        + i32::from(image.rgba[target + channel]) * (white - black) / 255)
                        .clamp(0, 255) as u8;
                }
            }
        }
    }
}

#[cfg(windows)]
pub(super) fn capture() -> Result<Option<PointerStamp>, String> {
    use std::{ffi::c_void, ptr};
    use windows::Win32::{Foundation::POINT, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
    struct Icon(HICON);
    impl Drop for Icon {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyIcon(self.0);
            }
        }
    }
    struct IconBits(ICONINFO);
    impl Drop for IconBits {
        fn drop(&mut self) {
            unsafe {
                if !self.0.hbmColor.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(self.0.hbmColor.0));
                }
                if !self.0.hbmMask.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(self.0.hbmMask.0));
                }
            }
        }
    }
    struct Surface {
        dc: HDC,
        bitmap: HBITMAP,
        previous: HGDIOBJ,
        bits: *mut c_void,
    }
    impl Drop for Surface {
        fn drop(&mut self) {
            unsafe {
                if !self.previous.0.is_null() {
                    let _ = SelectObject(self.dc, self.previous);
                }
                if !self.bitmap.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
                }
                if !self.dc.0.is_null() {
                    let _ = DeleteDC(self.dc);
                }
            }
        }
    }
    unsafe fn draw(
        icon: HICON,
        width: i32,
        height: i32,
        background: u8,
    ) -> Result<Vec<u8>, String> {
        let mut surface = Surface {
            dc: unsafe { CreateCompatibleDC(None) },
            bitmap: HBITMAP::default(),
            previous: HGDIOBJ::default(),
            bits: ptr::null_mut(),
        };
        if surface.dc.0.is_null() {
            return Err("E_CAPTURE_POINTER: create device context".into());
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        surface.bitmap = unsafe {
            CreateDIBSection(
                Some(surface.dc),
                &info,
                DIB_RGB_COLORS,
                &mut surface.bits,
                None,
                0,
            )
        }
        .map_err(|e| e.to_string())?;
        if surface.bits.is_null() {
            return Err("E_CAPTURE_POINTER: missing cursor pixels".into());
        }
        surface.previous = unsafe { SelectObject(surface.dc, HGDIOBJ(surface.bitmap.0)) };
        if surface.previous.0.is_null() || surface.previous.0 as isize == -1 {
            surface.previous = HGDIOBJ::default();
            return Err("E_CAPTURE_POINTER: select cursor bitmap".into());
        }
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(
                surface.bits.cast::<u8>(),
                width as usize * height as usize * 4,
            )
        };
        bytes.fill(background);
        unsafe { DrawIconEx(surface.dc, 0, 0, icon, width, height, 0, None, DI_NORMAL) }
            .map_err(|e| format!("E_CAPTURE_POINTER: {e}"))?;
        let mut rgba = bytes.to_vec();
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Ok(rgba)
    }
    unsafe {
        let mut cursor = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        GetCursorInfo(&mut cursor).map_err(|e| format!("E_CAPTURE_POINTER: {e}"))?;
        if cursor.flags != CURSOR_SHOWING {
            return Ok(None);
        }
        let icon = Icon(CopyIcon(HICON(cursor.hCursor.0)).map_err(|e| e.to_string())?);
        let mut bits = IconBits(ICONINFO::default());
        GetIconInfo(icon.0, &mut bits.0).map_err(|e| e.to_string())?;
        let monochrome = bits.0.hbmColor.0.is_null();
        let bitmap = if monochrome {
            bits.0.hbmMask
        } else {
            bits.0.hbmColor
        };
        let mut info = BITMAP::default();
        if GetObjectW(
            HGDIOBJ(bitmap.0),
            size_of::<BITMAP>() as i32,
            Some((&mut info as *mut BITMAP).cast()),
        ) == 0
        {
            return Err("E_CAPTURE_POINTER: read cursor bitmap".into());
        }
        let width = info.bmWidth;
        let height = info.bmHeight / if monochrome { 2 } else { 1 };
        if !(1..=512).contains(&width) || !(1..=512).contains(&height) {
            return Err("E_CAPTURE_POINTER: invalid native cursor size".into());
        }
        let mut position = POINT::default();
        GetPhysicalCursorPos(&mut position).map_err(|e| e.to_string())?;
        Ok(Some(PointerStamp {
            x: position.x.saturating_sub(bits.0.xHotspot as i32),
            y: position.y.saturating_sub(bits.0.yHotspot as i32),
            width: width as u32,
            height: height as u32,
            black: draw(icon.0, width, height, 0)?,
            white: draw(icon.0, width, height, 255)?,
        }))
    }
}

#[cfg(target_os = "macos")]
pub(super) fn capture() -> Result<Option<PointerStamp>, String> {
    use objc2::{
        msg_send,
        rc::Retained,
        runtime::{AnyClass, AnyObject},
    };
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSEvent, NSImage};
    use objc2_foundation::{NSDictionary, NSPoint};
    unsafe {
        let class = AnyClass::get(c"NSCursor").ok_or("E_CAPTURE_POINTER: NSCursor unavailable")?;
        let cursor: *mut AnyObject = msg_send![class, currentSystemCursor];
        if cursor.is_null() {
            return Ok(None);
        }
        let image: Retained<NSImage> = msg_send![cursor, image];
        let hotspot: NSPoint = msg_send![cursor, hotSpot];
        let tiff = image
            .TIFFRepresentation()
            .ok_or("E_CAPTURE_POINTER: cursor representation unavailable")?;
        let bitmap = NSBitmapImageRep::imageRepWithData(&tiff)
            .ok_or("E_CAPTURE_POINTER: cannot decode cursor")?;
        let png = bitmap
            .representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
            .ok_or("E_CAPTURE_POINTER: cannot encode cursor")?;
        let position = NSEvent::mouseLocation();
        let y = crate::native::desktop_top() - position.y;
        let displays = ameow_next::screen_capture::displays()?;
        let Some((mapping, (x, y))) = displays
            .iter()
            .find_map(|m| m.logical_to_physical(position.x, y).map(|p| (m, p)))
        else {
            return Ok(None);
        };
        let size = image.size();
        let width = (size.width * mapping.scale_x).round().clamp(1., 512.) as u32;
        let height = (size.height * mapping.scale_y).round().clamp(1., 512.) as u32;
        let rgba = image::load_from_memory(&png.to_vec())
            .map_err(|e| e.to_string())?
            .into_rgba8();
        let rgba =
            image::imageops::resize(&rgba, width, height, image::imageops::FilterType::Nearest);
        let mut black = vec![0; rgba.len()];
        let mut white = vec![0; rgba.len()];
        for (index, pixel) in rgba.pixels().enumerate() {
            for channel in 0..3 {
                let value = u32::from(pixel[channel]) * u32::from(pixel[3]) / 255;
                black[index * 4 + channel] = value as u8;
                white[index * 4 + channel] = (value + 255 - u32::from(pixel[3])) as u8;
            }
        }
        Ok(Some(PointerStamp {
            x: x - (hotspot.x * mapping.scale_x).round() as i32,
            y: y - (hotspot.y * mapping.scale_y).round() as i32,
            width,
            height,
            black,
            white,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_alpha_and_inverting_cursor_pixels_clip_to_source() {
        let mut source = ImageData {
            width: 2,
            height: 1,
            rgba: vec![40, 80, 120, 255, 90, 100, 110, 255],
        };
        let pointer = PointerStamp {
            x: -1,
            y: 0,
            width: 3,
            height: 1,
            black: vec![255, 0, 0, 0, 255, 255, 255, 0, 20, 20, 20, 0],
            white: vec![255, 0, 0, 0, 0, 0, 0, 0, 147, 147, 147, 0],
        };
        pointer.paint(
            &mut source,
            PixelRect {
                x: 0,
                y: 0,
                width: 2,
                height: 1,
            },
        );
        assert_eq!(&source.rgba[..4], &[215, 175, 135, 255]);
        assert_eq!(&source.rgba[4..], &[64, 69, 74, 255]);
    }
}
