use std::fs::OpenOptions;
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{anyhow, Context, Result};
use memmap2::MmapMut;
use wayland_client::{
    protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool},
    Connection, Dispatch, QueueHandle, WEnum,
};
use wayland_protocols::ext::{
    image_capture_source::v1::client::{
        ext_image_capture_source_v1, ext_output_image_capture_source_manager_v1,
    },
    image_copy_capture::v1::client::{
        ext_image_copy_capture_frame_v1, ext_image_copy_capture_manager_v1,
        ext_image_copy_capture_session_v1,
    },
};

use super::CapturedOutput;

static SHM_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Create an anonymous shared-memory file backed by `/dev/shm` and map it.
pub(crate) fn create_shm_file(size: usize) -> Result<(std::fs::File, MmapMut)> {
    let pid = std::process::id();
    let seq = SHM_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = format!("/dev/shm/pop-snip-{pid}-{seq}");

    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .with_context(|| format!("failed to create shm file {path}"))?;

    // Unlink immediately so the file is automatically cleaned up when closed.
    let _ = std::fs::remove_file(&path);
    file.set_len(size as u64)?;
    let mmap = unsafe { MmapMut::map_mut(&file)? };
    Ok((file, mmap))
}

struct OutputSlot {
    registry_name: u32,
    output: wl_output::WlOutput,
    name: String,
    width: u32,
    height: u32,
    formats: Vec<wl_shm::Format>,
    session_done: bool,
    session_stopped: bool,
    frame_ready: bool,
    frame_failed: bool,
    transform: wl_output::Transform,
}

struct CaptureState {
    shm: Option<wl_shm::WlShm>,
    source_mgr:
        Option<ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1>,
    capture_mgr: Option<ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1>,
    outputs: Vec<OutputSlot>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for CaptureState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_shm" => {
                    state.shm = Some(registry.bind(name, version.min(1), qh, ()));
                }
                "ext_output_image_capture_source_manager_v1" => {
                    state.source_mgr = Some(registry.bind(name, version.min(1), qh, ()));
                }
                "ext_image_copy_capture_manager_v1" => {
                    state.capture_mgr = Some(registry.bind(name, version.min(1), qh, ()));
                }
                "wl_output" => {
                    let idx = state.outputs.len();
                    let output = registry.bind(name, version.min(4), qh, idx);
                    state.outputs.push(OutputSlot {
                        registry_name: name,
                        output,
                        name: format!("output-{idx}"),
                        width: 0,
                        height: 0,
                        formats: Vec::new(),
                        session_done: false,
                        session_stopped: false,
                        frame_ready: false,
                        frame_failed: false,
                        transform: wl_output::Transform::Normal,
                    });
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_shm::WlShm, ()> for CaptureState {
    fn event(
        _: &mut Self,
        _: &wl_shm::WlShm,
        _: wl_shm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm_pool::WlShmPool, ()> for CaptureState {
    fn event(
        _: &mut Self,
        _: &wl_shm_pool::WlShmPool,
        _: wl_shm_pool::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for CaptureState {
    fn event(
        _: &mut Self,
        _: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, usize> for CaptureState {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        &idx: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Some(slot) = state.outputs.get_mut(idx) {
            if let wl_output::Event::Name { name } = event {
                slot.name = name;
            }
        }
    }
}

impl Dispatch<ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1, ()>
    for CaptureState
{
    fn event(
        _: &mut Self,
        _: &ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
        _: ext_output_image_capture_source_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_image_capture_source_v1::ExtImageCaptureSourceV1, usize> for CaptureState {
    fn event(
        _: &mut Self,
        _: &ext_image_capture_source_v1::ExtImageCaptureSourceV1,
        _: ext_image_capture_source_v1::Event,
        _: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1, ()>
    for CaptureState
{
    fn event(
        _: &mut Self,
        _: &ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1,
        _: ext_image_copy_capture_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1, usize>
    for CaptureState
{
    fn event(
        state: &mut Self,
        _: &ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1,
        event: ext_image_copy_capture_session_v1::Event,
        &idx: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(slot) = state.outputs.get_mut(idx) else {
            return;
        };
        match event {
            ext_image_copy_capture_session_v1::Event::BufferSize { width, height } => {
                slot.width = width;
                slot.height = height;
            }
            ext_image_copy_capture_session_v1::Event::ShmFormat {
                format: WEnum::Value(fmt),
            } => {
                slot.formats.push(fmt);
            }
            ext_image_copy_capture_session_v1::Event::Done => {
                slot.session_done = true;
            }
            ext_image_copy_capture_session_v1::Event::Stopped => {
                slot.session_stopped = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<ext_image_copy_capture_frame_v1::ExtImageCopyCaptureFrameV1, usize> for CaptureState {
    fn event(
        state: &mut Self,
        _: &ext_image_copy_capture_frame_v1::ExtImageCopyCaptureFrameV1,
        event: ext_image_copy_capture_frame_v1::Event,
        &idx: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(slot) = state.outputs.get_mut(idx) else {
            return;
        };
        match event {
            ext_image_copy_capture_frame_v1::Event::Transform {
                transform: WEnum::Value(t),
            } => {
                slot.transform = t;
            }
            ext_image_copy_capture_frame_v1::Event::Ready => {
                slot.frame_ready = true;
            }
            ext_image_copy_capture_frame_v1::Event::Failed { .. } => {
                slot.frame_failed = true;
            }
            _ => {}
        }
    }
}

fn pick_shm_format(formats: &[wl_shm::Format]) -> Option<wl_shm::Format> {
    const PREFERRED: &[wl_shm::Format] = &[
        wl_shm::Format::Argb8888,
        wl_shm::Format::Xrgb8888,
        wl_shm::Format::Abgr8888,
        wl_shm::Format::Xbgr8888,
    ];
    for pref in PREFERRED {
        if formats.contains(pref) {
            return Some(*pref);
        }
    }
    None
}

fn convert_to_rgba(raw: &[u8], format: wl_shm::Format) -> Vec<u8> {
    let mut out = vec![0u8; raw.len()];
    match format {
        wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888 => {
            // Little-endian memory layout: [B, G, R, A/X] -> [R, G, B, 255]
            for (src, dst) in raw.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = 255;
            }
        }
        wl_shm::Format::Abgr8888 | wl_shm::Format::Xbgr8888 => {
            // Little-endian memory layout: [R, G, B, A/X] -> [R, G, B, 255]
            for (src, dst) in raw.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
                dst[0] = src[0];
                dst[1] = src[1];
                dst[2] = src[2];
                dst[3] = 255;
            }
        }
        _ => {
            out.copy_from_slice(raw);
        }
    }
    out
}

/// Undo the `wl_output::Transform` that the compositor applied to the captured buffer,
/// returning upright `(width, height, rgba)` matching the logical display orientation.
fn untransform_rgba(
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    transform: wl_output::Transform,
) -> (u32, u32, Vec<u8>) {
    if matches!(transform, wl_output::Transform::Normal) || width == 0 || height == 0 {
        return (width, height, rgba);
    }

    let bw = width as usize;
    let bh = height as usize;
    let mut out = vec![0u8; rgba.len()];

    let (dw, dh) = match transform {
        // Inverse of 90° CCW is 90° CW: (sx, sy) -> (bh - 1 - sy, sx)
        wl_output::Transform::_90 => {
            let (dw, dh) = (bh, bw);
            for sy in 0..bh {
                let dx = bh - 1 - sy;
                for sx in 0..bw {
                    let src_off = (sy * bw + sx) * 4;
                    let dst_off = (sx * dw + dx) * 4;
                    out[dst_off..dst_off + 4].copy_from_slice(&rgba[src_off..src_off + 4]);
                }
            }
            (dw, dh)
        }
        // Inverse of 180° is 180°: (sx, sy) -> (bw - 1 - sx, bh - 1 - sy)
        wl_output::Transform::_180 => {
            for sy in 0..bh {
                let dy = bh - 1 - sy;
                for sx in 0..bw {
                    let dx = bw - 1 - sx;
                    let src_off = (sy * bw + sx) * 4;
                    let dst_off = (dy * bw + dx) * 4;
                    out[dst_off..dst_off + 4].copy_from_slice(&rgba[src_off..src_off + 4]);
                }
            }
            (bw, bh)
        }
        // Inverse of 270° CCW (= 90° CW) is 90° CCW: (sx, sy) -> (sy, bw - 1 - sx)
        wl_output::Transform::_270 => {
            let (dw, dh) = (bh, bw);
            for sy in 0..bh {
                let dx = sy;
                for sx in 0..bw {
                    let dy = bw - 1 - sx;
                    let src_off = (sy * bw + sx) * 4;
                    let dst_off = (dy * dw + dx) * 4;
                    out[dst_off..dst_off + 4].copy_from_slice(&rgba[src_off..src_off + 4]);
                }
            }
            (dw, dh)
        }
        // Inverse of horizontal flip is horizontal flip: (sx, sy) -> (bw - 1 - sx, sy)
        wl_output::Transform::Flipped => {
            for sy in 0..bh {
                for sx in 0..bw {
                    let dx = bw - 1 - sx;
                    let src_off = (sy * bw + sx) * 4;
                    let dst_off = (sy * bw + dx) * 4;
                    out[dst_off..dst_off + 4].copy_from_slice(&rgba[src_off..src_off + 4]);
                }
            }
            (bw, bh)
        }
        // Inverse of (FlipH then 90° CCW) is transpose: (sx, sy) -> (sy, sx)
        wl_output::Transform::Flipped90 => {
            let (dw, dh) = (bh, bw);
            for sy in 0..bh {
                for sx in 0..bw {
                    let src_off = (sy * bw + sx) * 4;
                    let dst_off = (sx * dw + sy) * 4;
                    out[dst_off..dst_off + 4].copy_from_slice(&rgba[src_off..src_off + 4]);
                }
            }
            (dw, dh)
        }
        // Inverse of (FlipH then 180° CCW) is vertical flip: (sx, sy) -> (sx, bh - 1 - sy)
        wl_output::Transform::Flipped180 => {
            let row_bytes = bw * 4;
            for sy in 0..bh {
                let dy = bh - 1 - sy;
                let src_off = sy * row_bytes;
                let dst_off = dy * row_bytes;
                out[dst_off..dst_off + row_bytes]
                    .copy_from_slice(&rgba[src_off..src_off + row_bytes]);
            }
            (bw, bh)
        }
        // Inverse of (FlipH then 270° CCW) is anti-transpose: (sx, sy) -> (bh - 1 - sy, bw - 1 - sx)
        wl_output::Transform::Flipped270 => {
            let (dw, dh) = (bh, bw);
            for sy in 0..bh {
                let dx = bh - 1 - sy;
                for sx in 0..bw {
                    let dy = bw - 1 - sx;
                    let src_off = (sy * bw + sx) * 4;
                    let dst_off = (dy * dw + dx) * 4;
                    out[dst_off..dst_off + 4].copy_from_slice(&rgba[src_off..src_off + 4]);
                }
            }
            (dw, dh)
        }
        _ => return (width, height, rgba),
    };

    (dw as u32, dh as u32, out)
}

pub fn capture_all_outputs() -> Result<Vec<CapturedOutput>> {
    let conn = Connection::connect_to_env().context("failed to connect to Wayland display")?;
    let display = conn.display();
    let mut queue = conn.new_event_queue::<CaptureState>();
    let qh = queue.handle();

    let _registry = display.get_registry(&qh, ());
    let mut state = CaptureState {
        shm: None,
        source_mgr: None,
        capture_mgr: None,
        outputs: Vec::new(),
    };

    // Roundtrip 1: discover globals
    queue.roundtrip(&mut state)?;
    // Roundtrip 2: receive wl_output names
    queue.roundtrip(&mut state)?;

    let shm = state
        .shm
        .clone()
        .ok_or_else(|| anyhow!("compositor does not expose wl_shm"))?;
    let source_mgr = state.source_mgr.clone().ok_or_else(|| {
        anyhow!("compositor does not expose ext_output_image_capture_source_manager_v1")
    })?;
    let capture_mgr = state
        .capture_mgr
        .clone()
        .ok_or_else(|| anyhow!("compositor does not expose ext_image_copy_capture_manager_v1"))?;

    if state.outputs.is_empty() {
        return Err(anyhow!("no Wayland outputs found"));
    }

    // Create capture sessions for all outputs simultaneously so the freeze-frame is synchronized.
    let mut sources = Vec::with_capacity(state.outputs.len());
    let mut sessions = Vec::with_capacity(state.outputs.len());
    for (idx, slot) in state.outputs.iter().enumerate() {
        let source = source_mgr.create_source(&slot.output, &qh, idx);
        let session = capture_mgr.create_session(
            &source,
            ext_image_copy_capture_manager_v1::Options::empty(),
            &qh,
            idx,
        );
        sources.push(source);
        sessions.push(session);
    }

    // Wait for session constraints (buffer_size, shm_format, done)
    while !state
        .outputs
        .iter()
        .all(|o| o.session_done || o.session_stopped)
    {
        queue.blocking_dispatch(&mut state)?;
    }

    // Allocate SHM buffers and trigger frame capture for every active output
    let mut pending = Vec::new();
    for (idx, slot) in state.outputs.iter().enumerate() {
        if slot.session_stopped || slot.width == 0 || slot.height == 0 {
            continue;
        }
        let Some(fmt) = pick_shm_format(&slot.formats) else {
            continue;
        };
        let stride = slot.width * 4;
        let size = (stride * slot.height) as usize;
        let (file, mmap) = create_shm_file(size)?;
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        let buffer = pool.create_buffer(
            0,
            slot.width as i32,
            slot.height as i32,
            stride as i32,
            fmt,
            &qh,
            (),
        );
        let frame = sessions[idx].create_frame(&qh, idx);
        frame.attach_buffer(&buffer);
        frame.capture();
        pending.push((idx, fmt, file, mmap, pool, buffer, frame));
    }

    if pending.is_empty() {
        return Err(anyhow!("failed to start capture on any output"));
    }

    // Dispatch until every frame is ready, failed, or its session was stopped
    // (a stopped session never delivers a frame, so waiting on it would hang).
    while !pending.iter().all(|(idx, ..)| {
        let slot = &state.outputs[*idx];
        slot.frame_ready || slot.frame_failed || slot.session_stopped
    }) {
        queue.blocking_dispatch(&mut state)?;
    }

    let mut results = Vec::new();
    for (idx, fmt, _file, mmap, pool, buffer, frame) in pending {
        let slot = &state.outputs[idx];
        if slot.frame_ready {
            let rgba = convert_to_rgba(&mmap[..], fmt);
            let (width, height, rgba) =
                untransform_rgba(rgba, slot.width, slot.height, slot.transform);
            results.push(CapturedOutput {
                registry_name: slot.registry_name,
                name: slot.name.clone(),
                width,
                height,
                rgba,
            });
        }
        frame.destroy();
        buffer.destroy();
        pool.destroy();
    }

    for session in sessions {
        session.destroy();
    }
    for source in sources {
        source.destroy();
    }
    let _ = queue.roundtrip(&mut state);

    if results.is_empty() {
        return Err(anyhow!("all output captures failed"));
    }

    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper: build a 3x2 RGBA image where each pixel's R channel is its tag (1..=6):
    /// ```text
    /// 1 2 3
    /// 4 5 6
    /// ```
    fn pixels_from_tags(tags: &[u8]) -> Vec<u8> {
        let mut rgba = Vec::with_capacity(tags.len() * 4);
        for &t in tags {
            rgba.extend_from_slice(&[t, t * 10, t * 20, 255]);
        }
        rgba
    }

    fn tags_from_pixels(rgba: &[u8]) -> Vec<u8> {
        rgba.chunks_exact(4).map(|p| p[0]).collect()
    }

    #[test]
    fn untransform_all_wl_output_transforms() {
        let upright_tags = vec![1, 2, 3, 4, 5, 6];

        // Normal (3x2)
        let (w, h, out) = untransform_rgba(
            pixels_from_tags(&[1, 2, 3, 4, 5, 6]),
            3,
            2,
            wl_output::Transform::Normal,
        );
        assert_eq!((w, h), (3, 2));
        assert_eq!(tags_from_pixels(&out), upright_tags);

        // 90° CCW applied by compositor -> buffer is 2x3: [3,6 / 2,5 / 1,4]
        let (w, h, out) = untransform_rgba(
            pixels_from_tags(&[3, 6, 2, 5, 1, 4]),
            2,
            3,
            wl_output::Transform::_90,
        );
        assert_eq!((w, h), (3, 2));
        assert_eq!(tags_from_pixels(&out), upright_tags);

        // 180° applied by compositor -> buffer is 3x2: [6,5,4 / 3,2,1]
        let (w, h, out) = untransform_rgba(
            pixels_from_tags(&[6, 5, 4, 3, 2, 1]),
            3,
            2,
            wl_output::Transform::_180,
        );
        assert_eq!((w, h), (3, 2));
        assert_eq!(tags_from_pixels(&out), upright_tags);

        // 270° CCW (90° CW) applied by compositor -> buffer is 2x3: [4,1 / 5,2 / 6,3]
        let (w, h, out) = untransform_rgba(
            pixels_from_tags(&[4, 1, 5, 2, 6, 3]),
            2,
            3,
            wl_output::Transform::_270,
        );
        assert_eq!((w, h), (3, 2));
        assert_eq!(tags_from_pixels(&out), upright_tags);

        // Flipped (horizontal) -> buffer is 3x2: [3,2,1 / 6,5,4]
        let (w, h, out) = untransform_rgba(
            pixels_from_tags(&[3, 2, 1, 6, 5, 4]),
            3,
            2,
            wl_output::Transform::Flipped,
        );
        assert_eq!((w, h), (3, 2));
        assert_eq!(tags_from_pixels(&out), upright_tags);

        // Flipped90 (FlipH then 90° CCW) -> buffer is 2x3: [1,4 / 2,5 / 3,6]
        let (w, h, out) = untransform_rgba(
            pixels_from_tags(&[1, 4, 2, 5, 3, 6]),
            2,
            3,
            wl_output::Transform::Flipped90,
        );
        assert_eq!((w, h), (3, 2));
        assert_eq!(tags_from_pixels(&out), upright_tags);

        // Flipped180 (FlipH then 180° CCW = FlipV) -> buffer is 3x2: [4,5,6 / 1,2,3]
        let (w, h, out) = untransform_rgba(
            pixels_from_tags(&[4, 5, 6, 1, 2, 3]),
            3,
            2,
            wl_output::Transform::Flipped180,
        );
        assert_eq!((w, h), (3, 2));
        assert_eq!(tags_from_pixels(&out), upright_tags);

        // Flipped270 (FlipH then 270° CCW) -> buffer is 2x3: [6,3 / 5,2 / 4,1]
        let (w, h, out) = untransform_rgba(
            pixels_from_tags(&[6, 3, 5, 2, 4, 1]),
            2,
            3,
            wl_output::Transform::Flipped270,
        );
        assert_eq!((w, h), (3, 2));
        assert_eq!(tags_from_pixels(&out), upright_tags);
    }
}
