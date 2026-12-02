//! Future video recording backend placeholder.
//!
//! Planned architecture for v0.2:
//! - Reuse `overlay::select_region` to choose a crop rectangle on an output.
//! - Request a PipeWire stream via `ashpd::desktop::screencast` (XDG Desktop Portal).
//! - Encode the cropped PipeWire stream to MP4/WebM via GStreamer or FFmpeg.

use anyhow::{bail, Result};

#[allow(dead_code)]
pub struct VideoRegion {
    pub output_name: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[allow(dead_code)]
pub fn start_recording(_region: VideoRegion) -> Result<()> {
    bail!("Video capture is not yet implemented (planned for v0.2 via PipeWire ScreenCast)")
}
