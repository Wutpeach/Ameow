//! Native screen pixels and accessible selection targets. Capture before opening the editor.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;
#[cfg(all(test, windows))]
mod windows_probe;

#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
use windows as platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    pub fn checked_end(self) -> Result<(i32, i32), String> {
        if self.width == 0 || self.height == 0 {
            return Err("E_CAPTURE_RECT: region must have positive dimensions".into());
        }
        let right = i64::from(self.x) + i64::from(self.width);
        let bottom = i64::from(self.y) + i64::from(self.height);
        Ok((
            i32::try_from(right).map_err(|_| "E_CAPTURE_RECT: right edge overflow")?,
            i32::try_from(bottom).map_err(|_| "E_CAPTURE_RECT: bottom edge overflow")?,
        ))
    }

    pub fn contains(self, x: i32, y: i32) -> bool {
        i64::from(x) >= i64::from(self.x)
            && i64::from(y) >= i64::from(self.y)
            && i64::from(x) < i64::from(self.x) + i64::from(self.width)
            && i64::from(y) < i64::from(self.y) + i64::from(self.height)
    }

    pub fn intersection(self, other: Self) -> Option<Self> {
        let left = i64::from(self.x.max(other.x));
        let top = i64::from(self.y.max(other.y));
        let right = (i64::from(self.x) + i64::from(self.width))
            .min(i64::from(other.x) + i64::from(other.width));
        let bottom = (i64::from(self.y) + i64::from(self.height))
            .min(i64::from(other.y) + i64::from(other.height));
        (right > left && bottom > top).then(|| Self {
            x: left as i32,
            y: top as i32,
            width: (right - left) as u32,
            height: (bottom - top) as u32,
        })
    }

    pub fn union(self, other: Self) -> Result<Self, String> {
        let (right, bottom) = self.checked_end()?;
        let (other_right, other_bottom) = other.checked_end()?;
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let rect = Self {
            x,
            y,
            width: u32::try_from(i64::from(right.max(other_right)) - i64::from(x))
                .map_err(|_| "E_CAPTURE_RECT: union width overflow")?,
            height: u32::try_from(i64::from(bottom.max(other_bottom)) - i64::from(y))
                .map_err(|_| "E_CAPTURE_RECT: union height overflow")?,
        };
        rect.checked_end()?;
        Ok(rect)
    }
}

#[derive(Clone, Debug)]
pub struct PixelImage {
    pub width: u32,
    pub height: u32,
    /// Top-down, tightly packed straight-alpha RGBA8 in sRGB.
    pub rgba: Vec<u8>,
}

impl PixelImage {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, String> {
        let image = Self {
            width,
            height,
            rgba,
        };
        image.validate()?;
        Ok(image)
    }

    pub fn byte_len(width: u32, height: u32) -> Result<usize, String> {
        if width == 0 || height == 0 {
            return Err("E_CAPTURE_IMAGE: image must have positive dimensions".into());
        }
        usize::try_from(width)
            .ok()
            .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
            .and_then(|pixels| pixels.checked_mul(4))
            .filter(|bytes| *bytes <= isize::MAX as usize)
            .ok_or_else(|| "E_CAPTURE_IMAGE: pixel buffer size overflow".into())
    }

    pub fn validate(&self) -> Result<(), String> {
        if Self::byte_len(self.width, self.height)? != self.rgba.len() {
            return Err("E_CAPTURE_IMAGE: RGBA buffer length does not match dimensions".into());
        }
        Ok(())
    }

    pub fn crop(&self, rect: PixelRect) -> Result<Self, String> {
        self.validate()?;
        rect.checked_end()?;
        if rect.x < 0
            || rect.y < 0
            || i64::from(rect.x) + i64::from(rect.width) > i64::from(self.width)
            || i64::from(rect.y) + i64::from(rect.height) > i64::from(self.height)
        {
            return Err("E_CAPTURE_CROP: region lies outside the image".into());
        }
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(Self::byte_len(rect.width, rect.height)?)
            .map_err(|e| format!("E_CAPTURE_MEMORY: {e}"))?;
        let stride = self.width as usize * 4;
        let row_len = rect.width as usize * 4;
        for y in rect.y as usize..rect.y as usize + rect.height as usize {
            let start = y * stride + rect.x as usize * 4;
            rgba.extend_from_slice(&self.rgba[start..start + row_len]);
        }
        Self::new(rect.width, rect.height, rgba)
    }
}

#[derive(Clone, Debug)]
pub struct DesktopSnapshot {
    pub bounds: PixelRect,
    pub image: PixelImage,
}

impl DesktopSnapshot {
    /// Crop the frozen desktop in global physical pixels, without capturing the editor.
    pub fn crop(&self, rect: PixelRect) -> Result<PixelImage, String> {
        let x = i32::try_from(i64::from(rect.x) - i64::from(self.bounds.x))
            .map_err(|_| "E_CAPTURE_CROP: x offset overflow")?;
        let y = i32::try_from(i64::from(rect.y) - i64::from(self.bounds.y))
            .map_err(|_| "E_CAPTURE_CROP: y offset overflow")?;
        self.image.crop(PixelRect { x, y, ..rect })
    }
}

#[cfg(any(target_os = "macos", test))]
fn capture_displays(
    mappings: &[DisplayMapping],
    mut capture: impl FnMut(&DisplayMapping) -> Result<PixelImage, String>,
) -> Result<DesktopSnapshot, String> {
    let (first, rest) = mappings
        .split_first()
        .ok_or("E_CAPTURE_DISPLAY: no active display")?;
    let mut bounds = first.physical;
    for m in rest {
        bounds = bounds.union(m.physical)?;
    }
    let len = PixelImage::byte_len(bounds.width, bounds.height)?;
    if rest.is_empty() {
        return Ok(DesktopSnapshot {
            bounds,
            image: capture(first)?,
        });
    }
    let mut image = PixelImage::new(bounds.width, bounds.height, vec![0; len])?;
    for m in mappings {
        let pixels = capture(m)?;
        let offset_x = (i64::from(m.physical.x) - i64::from(bounds.x)) as usize;
        let offset_y = (i64::from(m.physical.y) - i64::from(bounds.y)) as usize;
        for y in 0..pixels.height as usize {
            let dst = ((offset_y + y) * image.width as usize + offset_x) * 4;
            let src = y * pixels.width as usize * 4;
            image.rgba[dst..dst + pixels.width as usize * 4]
                .copy_from_slice(&pixels.rgba[src..src + pixels.width as usize * 4]);
        }
    }
    Ok(DesktopSnapshot { bounds, image })
}

#[derive(Clone, Debug)]
pub struct CaptureCandidate {
    pub bounds: PixelRect,
    pub label: String,
    pub window_id: Option<isize>,
    pub is_element: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct LogicalRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A display's native pixels and the corresponding desktop coordinate space.
/// macOS uses a non-overlapping pixel atlas because mixed Retina displays have no
/// single system-wide physical coordinate scale. Always map through this metadata.
#[derive(Clone, Debug)]
pub struct DisplayMapping {
    pub id: u64,
    pub physical: PixelRect,
    pub logical: LogicalRect,
    pub scale_x: f64,
    pub scale_y: f64,
}

impl DisplayMapping {
    pub fn logical_to_physical(&self, x: f64, y: f64) -> Option<(i32, i32)> {
        if !x.is_finite()
            || !y.is_finite()
            || x < self.logical.x
            || y < self.logical.y
            || x >= self.logical.x + self.logical.width
            || y >= self.logical.y + self.logical.height
        {
            return None;
        }
        let px = f64::from(self.physical.x) + (x - self.logical.x) * self.scale_x;
        let py = f64::from(self.physical.y) + (y - self.logical.y) * self.scale_y;
        Some((px.floor() as i32, py.floor() as i32))
    }

    pub fn physical_to_logical(&self, x: i32, y: i32) -> Option<(f64, f64)> {
        self.physical.contains(x, y).then(|| {
            (
                self.logical.x + (f64::from(x) - f64::from(self.physical.x)) / self.scale_x,
                self.logical.y + (f64::from(y) - f64::from(self.physical.y)) / self.scale_y,
            )
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct CandidateSnapshot {
    /// Front to back windows fixed before overlays, then children of those roots.
    pub candidates: Vec<CaptureCandidate>,
    /// A provider can hide its internals or time out. The editor should surface this.
    pub warnings: Vec<String>,
}

impl CandidateSnapshot {
    pub fn candidates_at(&self, x: i32, y: i32) -> Vec<CaptureCandidate> {
        let front_window = self
            .candidates
            .iter()
            .find(|c| !c.is_element && c.bounds.contains(x, y))
            .and_then(|c| c.window_id);
        let mut matches: Vec<_> = self
            .candidates
            .iter()
            .filter(|c| {
                c.bounds.contains(x, y) && (front_window.is_none() || c.window_id == front_window)
            })
            .cloned()
            .collect();
        matches.sort_by_key(|c| {
            (
                u64::from(c.bounds.width) * u64::from(c.bounds.height),
                !c.is_element,
            )
        });
        matches.dedup_by(|a, b| a.bounds == b.bounds && a.window_id == b.window_id);
        matches
    }
}

/// One capture's window roots and its optional, independently owned provider query.
pub struct CandidatePreparation {
    pub initial: CandidateSnapshot,
    #[cfg(windows)]
    pending: Option<windows::PendingCandidates>,
}

impl CandidatePreparation {
    /// May wait on providers. Call only on a background thread after opening the editor.
    pub fn finish(self) -> CandidateSnapshot {
        #[cfg(windows)]
        if let Some(pending) = self.pending {
            return pending.finish();
        }
        self.initial
    }

    /// Wait for the next cumulative root batch on a background thread.
    /// Windows keeps only the latest unread batch; None means settled or timed out.
    pub fn next_update(&mut self) -> Option<CandidateSnapshot> {
        #[cfg(windows)]
        {
            self.pending.as_mut()?.next_update()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
pub fn prepare_candidates() -> Result<CandidatePreparation, String> {
    #[cfg(windows)]
    {
        windows::prepare_candidates()
    }
    // macOS retains its synchronous AX path; this does not establish a Mac speedup.
    #[cfg(target_os = "macos")]
    {
        Ok(CandidatePreparation {
            initial: macos::freeze_candidates()?,
        })
    }
}

#[cfg(any(windows, target_os = "macos"))]
pub use platform::{
    candidates_at, capture_desktop, capture_region, capture_window, copy_image, displays,
    freeze_candidates, list_windows, window_bounds,
};

#[cfg(target_os = "macos")]
pub use macos::{permissions, request_screen_permission};

#[cfg(windows)]
pub(crate) use self::windows::ensure_capture_mta;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_reuses_single_display_and_captures_each_tile_once() {
        let display = |x| DisplayMapping {
            id: (x + 2) as u64,
            physical: PixelRect {
                x,
                y: 0,
                width: 1,
                height: 1,
            },
            logical: LogicalRect {
                x: x as f64,
                y: 0.,
                width: 1.,
                height: 1.,
            },
            scale_x: 1.,
            scale_y: 1.,
        };
        let mut pixels = Some(PixelImage::new(1, 1, vec![1; 4]).unwrap());
        let original = pixels.as_ref().unwrap().rgba.as_ptr();
        let single = capture_displays(&[display(-1)], |_| Ok(pixels.take().unwrap())).unwrap();
        assert_eq!(single.bounds.x, -1);
        assert_eq!(single.image.rgba.as_ptr(), original);
        let screens = [display(-1), display(0)];
        let mut calls = Vec::new();
        let both = capture_displays(&screens, |m| {
            calls.push(m.id);
            PixelImage::new(1, 1, vec![m.id as u8; 4])
        })
        .unwrap();
        assert_eq!(calls, [1, 2]);
        assert_eq!(both.image.rgba, [1, 1, 1, 1, 2, 2, 2, 2]);
        calls.clear();
        let error = capture_displays(&screens, |m| {
            calls.push(m.id);
            Err("capture failed".into())
        })
        .unwrap_err();
        assert_eq!(error, "capture failed");
        assert_eq!(calls, [1]);
    }

    #[test]
    fn frozen_crop_preserves_exact_pixels_across_negative_origin() {
        let rgba: Vec<u8> = (0..24).collect();
        let snapshot = DesktopSnapshot {
            bounds: PixelRect {
                x: -2,
                y: -1,
                width: 3,
                height: 2,
            },
            image: PixelImage::new(3, 2, rgba).unwrap(),
        };
        let region = PixelRect {
            x: -1,
            y: 0,
            width: 2,
            height: 1,
        };
        assert_eq!(
            snapshot.crop(region).unwrap().rgba,
            (16..24).collect::<Vec<_>>()
        );
        assert!(snapshot.crop(PixelRect { width: 3, ..region }).is_err());
        assert!(
            PixelRect {
                x: i32::MAX,
                y: 0,
                width: 1,
                height: 1
            }
            .checked_end()
            .is_err()
        );
    }

    #[test]
    fn frozen_candidates_keep_front_window_and_internal_hierarchy() {
        let window = PixelRect {
            x: -100,
            y: 0,
            width: 200,
            height: 100,
        };
        let button = PixelRect {
            x: -10,
            y: 20,
            width: 30,
            height: 20,
        };
        let snapshot = CandidateSnapshot {
            candidates: vec![
                CaptureCandidate {
                    bounds: window,
                    label: "front".into(),
                    window_id: Some(1),
                    is_element: false,
                },
                CaptureCandidate {
                    bounds: button,
                    label: "button".into(),
                    window_id: Some(1),
                    is_element: true,
                },
                CaptureCandidate {
                    bounds: window,
                    label: "behind".into(),
                    window_id: Some(2),
                    is_element: false,
                },
            ],
            warnings: vec![],
        };
        let hits = snapshot.candidates_at(0, 25);
        assert_eq!(hits.len(), 2);
        assert!(hits[0].is_element);
        assert_eq!(hits[1].window_id, Some(1));
    }

    #[test]
    fn retina_mapping_round_trips_without_using_one_global_scale() {
        let display = DisplayMapping {
            id: 1,
            physical: PixelRect {
                x: -3840,
                y: 0,
                width: 3840,
                height: 2160,
            },
            logical: LogicalRect {
                x: -1920.,
                y: 0.,
                width: 1920.,
                height: 1080.,
            },
            scale_x: 2.,
            scale_y: 2.,
        };
        assert_eq!(display.logical_to_physical(-1800., 50.), Some((-3600, 100)));
        assert_eq!(display.physical_to_logical(-3600, 100), Some((-1800., 50.)));
        assert_eq!(display.logical_to_physical(0., 50.), None);
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn visible_notes_window_ids() -> Result<Vec<u64>, String> {
    macos::visible_notes_window_ids()
}
#[cfg(target_os = "macos")]
pub(crate) fn window_logical_bounds(id: u64) -> Result<LogicalRect, String> {
    macos::window_logical_bounds(id)
}
