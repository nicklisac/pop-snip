pub mod image;
pub mod video;

/// Capture mode selector (Image now, Video wired in for future PipeWire + ScreenCast support).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    Image,
    Video,
}

/// A raw RGBA8 screenshot captured from a single Wayland output (`wl_output`).
#[derive(Debug, Clone)]
pub struct CapturedOutput {
    /// Global Wayland registry name of the `wl_output` (used to match the overlay surface).
    pub registry_name: u32,
    #[allow(dead_code)]
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// Straight RGBA8 pixels, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

/// The final cropped snip image in straight RGBA8 format.
#[derive(Debug, Clone)]
pub struct SnipImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl SnipImage {
    /// Crop a sub-rectangle `(x, y, w, h)` from a `CapturedOutput`.
    pub fn crop_from(output: &CapturedOutput, x: u32, y: u32, w: u32, h: u32) -> Self {
        let x = x.min(output.width.saturating_sub(1));
        let y = y.min(output.height.saturating_sub(1));
        let w = w.min(output.width - x).max(1);
        let h = h.min(output.height - y).max(1);

        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        let src_stride = (output.width * 4) as usize;
        let row_bytes = (w * 4) as usize;
        let x_off = (x * 4) as usize;

        for row in y..(y + h) {
            let start = row as usize * src_stride + x_off;
            rgba.extend_from_slice(&output.rgba[start..start + row_bytes]);
        }

        Self {
            width: w,
            height: h,
            rgba,
        }
    }
}

/// Capture all active Wayland outputs simultaneously.
pub fn capture_all_outputs() -> anyhow::Result<Vec<CapturedOutput>> {
    image::capture_all_outputs()
}
