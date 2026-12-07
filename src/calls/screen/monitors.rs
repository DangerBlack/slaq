//! The machine's monitors: listing them and capturing one, over `xcap` (#28).
//!
//! The rest of slaq sees only the types here, so the capture library can
//! change without touching the share picker, the SHM fast path or the
//! encoder. `xcap` captures on X11 and, through the desktop portal and
//! PipeWire, on Wayland.

use anyhow::{Result, anyhow};

/// Where a monitor sits and how big it is, in logical pixels (`width` ×
/// `scale_factor` = physical pixels), as `screenshots` reported it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayInfo {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub is_primary: bool,
}

/// A captured picture, RGBA.
pub struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Image {
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn rgba(&self) -> &Vec<u8> {
        &self.rgba
    }
}

/// One monitor, ready to capture.
pub struct Monitor {
    pub display_info: DisplayInfo,
    inner: xcap::Monitor,
}

impl Monitor {
    /// Every monitor the system reports. One whose geometry cannot be read is
    /// left out rather than failing the whole list.
    pub fn all() -> Result<Vec<Monitor>> {
        let monitors = xcap::Monitor::all().map_err(|e| anyhow!("listing monitors: {e}"))?;
        Ok(monitors
            .into_iter()
            .filter_map(|m| {
                let display_info = DisplayInfo {
                    id: m.id().ok()?,
                    x: m.x().ok()?,
                    y: m.y().ok()?,
                    width: m.width().ok()?,
                    height: m.height().ok()?,
                    scale_factor: m.scale_factor().unwrap_or(1.0),
                    is_primary: m.is_primary().unwrap_or(false),
                };
                Some(Monitor {
                    display_info,
                    inner: m,
                })
            })
            .collect())
    }

    /// The monitor described by `info`, looked up again by id.
    pub fn from_info(info: &DisplayInfo) -> Result<Monitor> {
        Self::all()?
            .into_iter()
            .find(|m| m.display_info.id == info.id)
            .ok_or_else(|| anyhow!("monitor {} is gone", info.id))
    }

    /// A region of the monitor, in physical pixels from its top-left corner
    /// (the capture benchmark in `video.rs` uses it).
    #[cfg(test)]
    pub fn capture_area(&self, x: u32, y: u32, width: u32, height: u32) -> Result<Image> {
        let img = self
            .inner
            .capture_region(x, y, width, height)
            .map_err(|e| anyhow!("capturing a region of the monitor: {e}"))?;
        Ok(Image {
            width: img.width(),
            height: img.height(),
            rgba: img.into_raw(),
        })
    }

    /// One picture of the whole monitor, in physical pixels.
    pub fn capture(&self) -> Result<Image> {
        let img = self
            .inner
            .capture_image()
            .map_err(|e| anyhow!("capturing the monitor: {e}"))?;
        Ok(Image {
            width: img.width(),
            height: img.height(),
            rgba: img.into_raw(),
        })
    }
}
