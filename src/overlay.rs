use std::fs::File;
use std::os::fd::AsFd;

use anyhow::{anyhow, Context, Result};
use memmap2::MmapMut;
use wayland_client::{
    protocol::{
        wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_registry,
        wl_seat, wl_shm, wl_shm_pool, wl_surface,
    },
    Connection, Dispatch, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

use crate::capture::{image::create_shm_file, CapturedOutput, SnipImage};

const BTN_LEFT: u32 = 272;
const BTN_RIGHT: u32 = 273;
const KEY_ESC: u32 = 1;

struct OverlaySurface {
    captured_idx: usize,
    surface: wl_surface::WlSurface,
    layer_surface: zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
    viewport: Option<wp_viewport::WpViewport>,
    /// Logical surface size reported by Wayland configure.
    logical_width: u32,
    logical_height: u32,
    /// Native physical buffer size (matches `CapturedOutput` 1:1 for razor-sharp HiDPI).
    buf_width: u32,
    buf_height: u32,
    configured: bool,
    /// Native 1:1 original image in ARGB8888 (little-endian BGRA) at `(buf_width, buf_height)`.
    orig_bgra: Vec<u8>,
    /// Native 1:1 dimmed image (~52% brightness) in BGRA at `(buf_width, buf_height)`.
    dim_bgra: Vec<u8>,
    /// Double-buffered shared-memory canvases so we never mutate a buffer while the compositor
    /// is still reading it (eliminates flashing/tearing during drag).
    buffers: Option<[ShmCanvas; 2]>,
    /// True while waiting for a `wl_surface.frame` callback from the compositor.
    frame_pending: bool,
    /// True if pointer/selection state changed while a frame was in flight.
    dirty: bool,
}

struct ShmCanvas {
    _file: File,
    mmap: MmapMut,
    pool: wl_shm_pool::WlShmPool,
    buffer: wl_buffer::WlBuffer,
    busy: bool,
}

impl Drop for ShmCanvas {
    fn drop(&mut self) {
        self.buffer.destroy();
        self.pool.destroy();
    }
}

struct OverlayState {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    viewporter: Option<wp_viewporter::WpViewporter>,
    layer_shell: Option<zwlr_layer_shell_v1::ZwlrLayerShellV1>,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    outputs: Vec<(u32, wl_output::WlOutput)>,
    captured: Vec<CapturedOutput>,
    surfaces: Vec<OverlaySurface>,

    active_surface_idx: Option<usize>,
    pointer_pos: (f64, f64),
    dragging: bool,
    drag_start: (f64, f64),
    drag_current: (f64, f64),

    done: bool,
    result: Option<SnipImage>,
    accent_bgra: [u8; 4],
}

impl OverlayState {
    fn request_redraw(&mut self, idx: usize, qh: &QueueHandle<Self>) {
        let Some(surf) = self.surfaces.get_mut(idx) else {
            return;
        };
        if !surf.configured {
            return;
        }
        if surf.frame_pending {
            surf.dirty = true;
            return;
        }
        self.redraw_surface(idx, qh);
    }

    fn redraw_surface(&mut self, idx: usize, qh: &QueueHandle<Self>) {
        let Some(surf) = self.surfaces.get_mut(idx) else {
            return;
        };
        if !surf.configured
            || surf.logical_width == 0
            || surf.logical_height == 0
            || surf.buf_width == 0
            || surf.buf_height == 0
        {
            return;
        }
        let Some(buffers) = surf.buffers.as_mut() else {
            return;
        };
        let Some(canvas) = buffers.iter_mut().find(|b| !b.busy) else {
            // Both buffers are still held by the compositor; redraw as soon as one is released.
            surf.dirty = true;
            return;
        };

        let w = surf.buf_width as usize;
        let h = surf.buf_height as usize;
        let sx = surf.buf_width as f64 / surf.logical_width as f64;
        let sy = surf.buf_height as f64 / surf.logical_height as f64;
        let dst = &mut canvas.mmap[..w * h * 4];

        // Start with the pre-dimmed native 1:1 background.
        dst.copy_from_slice(&surf.dim_bgra);

        let is_active = self.active_surface_idx == Some(idx);

        if is_active && self.dragging {
            let x0 = ((self.drag_start.0.min(self.drag_current.0).max(0.0) * sx).round() as usize)
                .min(w);
            let y0 = ((self.drag_start.1.min(self.drag_current.1).max(0.0) * sy).round() as usize)
                .min(h);
            let x1 = ((self.drag_start.0.max(self.drag_current.0).max(0.0) * sx).round() as usize)
                .min(w);
            let y1 = ((self.drag_start.1.max(self.drag_current.1).max(0.0) * sy).round() as usize)
                .min(h);

            // Blit crisp un-dimmed original pixels inside the selection rectangle.
            if x1 > x0 && y1 > y0 {
                let row_bytes = (x1 - x0) * 4;
                for y in y0..y1 {
                    let off = (y * w + x0) * 4;
                    dst[off..off + row_bytes]
                        .copy_from_slice(&surf.orig_bgra[off..off + row_bytes]);
                }

                // Draw crisp border scaled to physical DPI using the active COSMIC accent color.
                let border: [u8; 4] = self.accent_bgra;
                let thickness = (2.0 * sx).round().max(2.0) as usize;
                for t in 0..thickness {
                    // Top & bottom edges
                    for x in x0..x1 {
                        if y0 + t < h {
                            let off = ((y0 + t) * w + x) * 4;
                            dst[off..off + 4].copy_from_slice(&border);
                        }
                        if y1 > t && y1 - 1 - t < h {
                            let off = ((y1 - 1 - t) * w + x) * 4;
                            dst[off..off + 4].copy_from_slice(&border);
                        }
                    }
                    // Left & right edges
                    for y in y0..y1 {
                        if x0 + t < w {
                            let off = (y * w + x0 + t) * 4;
                            dst[off..off + 4].copy_from_slice(&border);
                        }
                        if x1 > t && x1 - 1 - t < w {
                            let off = (y * w + x1 - 1 - t) * 4;
                            dst[off..off + 4].copy_from_slice(&border);
                        }
                    }
                }
            }
        } else if is_active {
            // Subtle full-screen crosshair guide lines before dragging.
            let cx = ((self.pointer_pos.0.max(0.0) * sx).round() as usize).min(w.saturating_sub(1));
            let cy = ((self.pointer_pos.1.max(0.0) * sy).round() as usize).min(h.saturating_sub(1));
            let guide: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF];
            for x in 0..w {
                let off = (cy * w + x) * 4;
                blend_pixel(&mut dst[off..off + 4], guide, 90);
            }
            for y in 0..h {
                let off = (y * w + cx) * 4;
                blend_pixel(&mut dst[off..off + 4], guide, 90);
            }
        }

        canvas.busy = true;
        surf.dirty = false;
        surf.frame_pending = true;
        surf.surface.frame(qh, idx);
        surf.surface.attach(Some(&canvas.buffer), 0, 0);
        surf.surface
            .damage_buffer(0, 0, surf.buf_width as i32, surf.buf_height as i32);
        surf.surface.commit();
    }

    fn finish_selection(&mut self, qh: &QueueHandle<Self>) {
        let Some(idx) = self.active_surface_idx else {
            self.done = true;
            return;
        };
        let Some(surf) = self.surfaces.get(idx) else {
            self.done = true;
            return;
        };
        if surf.logical_width == 0 || surf.logical_height == 0 {
            self.done = true;
            return;
        }

        let lx0 = self.drag_start.0.min(self.drag_current.0).max(0.0);
        let ly0 = self.drag_start.1.min(self.drag_current.1).max(0.0);
        let lx1 = self
            .drag_start
            .0
            .max(self.drag_current.0)
            .min(surf.logical_width as f64);
        let ly1 = self
            .drag_start
            .1
            .max(self.drag_current.1)
            .min(surf.logical_height as f64);

        if (lx1 - lx0) < 4.0 || (ly1 - ly0) < 4.0 {
            // Ignore accidental tiny clicks; let the user drag again.
            self.dragging = false;
            self.request_redraw(idx, qh);
            return;
        }

        // Map logical surface coordinates -> native physical screenshot pixels.
        let cap = &self.captured[surf.captured_idx];
        let sx = cap.width as f64 / surf.logical_width as f64;
        let sy = cap.height as f64 / surf.logical_height as f64;

        let px0 = (lx0 * sx).round() as u32;
        let py0 = (ly0 * sy).round() as u32;
        let px1 = (lx1 * sx).round() as u32;
        let py1 = (ly1 * sy).round() as u32;
        let pw = px1.saturating_sub(px0).max(1);
        let ph = py1.saturating_sub(py0).max(1);

        self.result = Some(SnipImage::crop_from(cap, px0, py0, pw, ph));
        self.done = true;
    }
}

#[inline]
fn blend_pixel(dst: &mut [u8], src: [u8; 4], alpha: u16) {
    let inv = 255 - alpha;
    dst[0] = ((dst[0] as u16 * inv + src[0] as u16 * alpha) / 255) as u8;
    dst[1] = ((dst[1] as u16 * inv + src[1] as u16 * alpha) / 255) as u8;
    dst[2] = ((dst[2] as u16 * inv + src[2] as u16 * alpha) / 255) as u8;
    dst[3] = 255;
}

/// Convert native RGBA8 screenshot directly into 1:1 original and dimmed BGRA8 buffers
/// (zero scaling/resampling — preserves razor-sharp HiDPI text while aiming).
fn build_native_bgra(cap: &CapturedOutput) -> (Vec<u8>, Vec<u8>) {
    let n = cap.rgba.len();
    let mut orig = vec![0u8; n];
    let mut dim = vec![0u8; n];

    for ((src, dst_orig), dst_dim) in cap
        .rgba
        .chunks_exact(4)
        .zip(orig.chunks_exact_mut(4))
        .zip(dim.chunks_exact_mut(4))
    {
        let r = src[0];
        let g = src[1];
        let b = src[2];

        // Wayland ARGB8888 little-endian = [B, G, R, A]
        dst_orig[0] = b;
        dst_orig[1] = g;
        dst_orig[2] = r;
        dst_orig[3] = 255;

        // Dimmed ~52% brightness
        dst_dim[0] = ((b as u16 * 133) >> 8) as u8;
        dst_dim[1] = ((g as u16 * 133) >> 8) as u8;
        dst_dim[2] = ((r as u16 * 133) >> 8) as u8;
        dst_dim[3] = 255;
    }

    (orig, dim)
}

impl Dispatch<wl_registry::WlRegistry, ()> for OverlayState {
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
                "wl_compositor" => {
                    state.compositor = Some(registry.bind(name, version.min(4), qh, ()));
                }
                "wl_shm" => {
                    state.shm = Some(registry.bind(name, version.min(1), qh, ()));
                }
                "wp_viewporter" => {
                    state.viewporter = Some(registry.bind(name, version.min(1), qh, ()));
                }
                "zwlr_layer_shell_v1" => {
                    state.layer_shell = Some(registry.bind(name, version.min(4), qh, ()));
                }
                "wl_seat" => {
                    state.seat = Some(registry.bind(name, version.min(5), qh, ()));
                }
                "wl_output" => {
                    let out = registry.bind(name, version.min(4), qh, ());
                    state.outputs.push((name, out));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_compositor::WlCompositor, ()> for OverlayState {
    fn event(
        _: &mut Self,
        _: &wl_compositor::WlCompositor,
        _: wl_compositor::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm::WlShm, ()> for OverlayState {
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

impl Dispatch<wl_shm_pool::WlShmPool, ()> for OverlayState {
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

impl Dispatch<wl_buffer::WlBuffer, (usize, usize)> for OverlayState {
    fn event(
        state: &mut Self,
        _: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        &(surf_idx, buf_idx): &(usize, usize),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            let should_redraw = if let Some(surf) = state.surfaces.get_mut(surf_idx) {
                if let Some(buffers) = surf.buffers.as_mut() {
                    buffers[buf_idx].busy = false;
                }
                surf.dirty && !surf.frame_pending && !state.done
            } else {
                false
            };
            if should_redraw {
                state.redraw_surface(surf_idx, qh);
            }
        }
    }
}

impl Dispatch<wl_callback::WlCallback, usize> for OverlayState {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        &idx: &usize,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            let should_redraw = if let Some(surf) = state.surfaces.get_mut(idx) {
                surf.frame_pending = false;
                surf.dirty && !state.done
            } else {
                false
            };
            if should_redraw {
                state.redraw_surface(idx, qh);
            }
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for OverlayState {
    fn event(
        _: &mut Self,
        _: &wl_output::WlOutput,
        _: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_surface::WlSurface, usize> for OverlayState {
    fn event(
        _: &mut Self,
        _: &wl_surface::WlSurface,
        _: wl_surface::Event,
        _: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wp_viewporter::WpViewporter, ()> for OverlayState {
    fn event(
        _: &mut Self,
        _: &wp_viewporter::WpViewporter,
        _: wp_viewporter::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wp_viewport::WpViewport, ()> for OverlayState {
    fn event(
        _: &mut Self,
        _: &wp_viewport::WpViewport,
        _: wp_viewport::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_layer_shell_v1::ZwlrLayerShellV1, ()> for OverlayState {
    fn event(
        _: &mut Self,
        _: &zwlr_layer_shell_v1::ZwlrLayerShellV1,
        _: zwlr_layer_shell_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, usize> for OverlayState {
    fn event(
        state: &mut Self,
        layer_surface: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        &idx: &usize,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                layer_surface.ack_configure(serial);
                let Some(shm) = state.shm.clone() else {
                    return;
                };
                if width == 0 || height == 0 {
                    return;
                }
                let cap_idx = state.surfaces[idx].captured_idx;
                let cap_w = state.captured[cap_idx].width;
                let cap_h = state.captured[cap_idx].height;

                // Use wp_viewporter so our native 1:1 physical buffer maps crisply onto
                // the logical surface size (fixes blurry/wonky HiDPI fractional scaling).
                if let Some(vp) = &state.surfaces[idx].viewport {
                    vp.set_destination(width as i32, height as i32);
                } else if let Some(viewporter) = &state.viewporter {
                    let vp = viewporter.get_viewport(&state.surfaces[idx].surface, qh, ());
                    vp.set_destination(width as i32, height as i32);
                    state.surfaces[idx].viewport = Some(vp);
                }

                // Allocate double-buffered native-resolution canvases once (or if dimensions changed).
                let need_alloc = state.surfaces[idx].buffers.is_none()
                    || state.surfaces[idx].buf_width != cap_w
                    || state.surfaces[idx].buf_height != cap_h;

                if need_alloc {
                    let (orig, dim) = build_native_bgra(&state.captured[cap_idx]);
                    let stride = (cap_w * 4) as i32;
                    let size = (cap_w * cap_h * 4) as usize;
                    let make_canvas = |buf_idx: usize| -> Result<ShmCanvas> {
                        let (file, mmap) = create_shm_file(size)?;
                        let pool = shm.create_pool(file.as_fd(), size as i32, qh, ());
                        let buffer = pool.create_buffer(
                            0,
                            cap_w as i32,
                            cap_h as i32,
                            stride,
                            wl_shm::Format::Argb8888,
                            qh,
                            (idx, buf_idx),
                        );
                        Ok(ShmCanvas {
                            _file: file,
                            mmap,
                            pool,
                            buffer,
                            busy: false,
                        })
                    };
                    if let (Ok(c0), Ok(c1)) = (make_canvas(0), make_canvas(1)) {
                        let surf = &mut state.surfaces[idx];
                        surf.buf_width = cap_w;
                        surf.buf_height = cap_h;
                        surf.orig_bgra = orig;
                        surf.dim_bgra = dim;
                        surf.buffers = Some([c0, c1]);
                    }
                }

                let surf = &mut state.surfaces[idx];
                surf.logical_width = width;
                surf.logical_height = height;
                surf.configured = true;
                state.request_redraw(idx, qh);
            }
            zwlr_layer_surface_v1::Event::Closed => {
                state.done = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for OverlayState {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for OverlayState {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface,
                surface_x,
                surface_y,
                ..
            } => {
                let target_id = surface.id();
                if let Some(idx) = state
                    .surfaces
                    .iter()
                    .position(|s| s.surface.id() == target_id)
                {
                    let prev = state.active_surface_idx;
                    state.active_surface_idx = Some(idx);
                    state.pointer_pos = (surface_x, surface_y);
                    if let Some(p) = prev {
                        if p != idx {
                            state.request_redraw(p, qh);
                        }
                    }
                    state.request_redraw(idx, qh);
                }
            }
            wl_pointer::Event::Leave { .. } => {
                if !state.dragging {
                    if let Some(prev) = state.active_surface_idx.take() {
                        state.request_redraw(prev, qh);
                    }
                }
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                state.pointer_pos = (surface_x, surface_y);
                if state.dragging {
                    state.drag_current = (surface_x, surface_y);
                }
                if let Some(idx) = state.active_surface_idx {
                    state.request_redraw(idx, qh);
                }
            }
            wl_pointer::Event::Button {
                button,
                state: WEnum::Value(btn_state),
                ..
            } => match (button, btn_state) {
                (BTN_LEFT, wl_pointer::ButtonState::Pressed) => {
                    if let Some(idx) = state.active_surface_idx {
                        state.dragging = true;
                        state.drag_start = state.pointer_pos;
                        state.drag_current = state.pointer_pos;
                        state.request_redraw(idx, qh);
                    }
                }
                (BTN_LEFT, wl_pointer::ButtonState::Released) => {
                    if state.dragging {
                        state.finish_selection(qh);
                    }
                }
                (BTN_RIGHT, wl_pointer::ButtonState::Pressed) => {
                    state.result = None;
                    state.done = true;
                }
                _ => {}
            },
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for OverlayState {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Key {
            key,
            state: WEnum::Value(wl_keyboard::KeyState::Pressed),
            ..
        } = event
        {
            if key == KEY_ESC {
                state.result = None;
                state.done = true;
            }
        }
    }
}

/// Show a fullscreen Wayland layer-shell freeze-frame overlay across all captured monitors.
/// Returns `Ok(Some(SnipImage))` when the user drags a selection, or `Ok(None)` if cancelled.
pub fn select_region(
    captured: Vec<CapturedOutput>,
    accent_bgra: [u8; 4],
) -> Result<Option<SnipImage>> {
    if captured.is_empty() {
        return Ok(None);
    }

    let conn = Connection::connect_to_env().context("failed to connect to Wayland display")?;
    let display = conn.display();
    let mut queue = conn.new_event_queue::<OverlayState>();
    let qh = queue.handle();

    let _registry = display.get_registry(&qh, ());
    let mut state = OverlayState {
        compositor: None,
        shm: None,
        viewporter: None,
        layer_shell: None,
        seat: None,
        pointer: None,
        keyboard: None,
        outputs: Vec::new(),
        captured,
        surfaces: Vec::new(),
        active_surface_idx: None,
        pointer_pos: (0.0, 0.0),
        dragging: false,
        drag_start: (0.0, 0.0),
        drag_current: (0.0, 0.0),
        done: false,
        result: None,
        accent_bgra,
    };

    // Roundtrip 1: discover globals
    queue.roundtrip(&mut state)?;
    // Roundtrip 2: receive wl_seat capabilities
    queue.roundtrip(&mut state)?;

    let compositor = state
        .compositor
        .clone()
        .ok_or_else(|| anyhow!("compositor missing wl_compositor"))?;
    let layer_shell = state
        .layer_shell
        .clone()
        .ok_or_else(|| anyhow!("compositor missing zwlr_layer_shell_v1"))?;

    // Create one fullscreen layer-shell surface per captured output.
    for (cap_idx, cap) in state.captured.iter().enumerate() {
        let wl_out = state
            .outputs
            .iter()
            .find(|(reg, _)| *reg == cap.registry_name)
            .or_else(|| state.outputs.get(cap_idx))
            .map(|(_, o)| o.clone());

        let surf_idx = state.surfaces.len();
        let surface = compositor.create_surface(&qh, surf_idx);
        let layer_surface = layer_shell.get_layer_surface(
            &surface,
            wl_out.as_ref(),
            zwlr_layer_shell_v1::Layer::Overlay,
            "pop-snip-overlay".to_string(),
            &qh,
            surf_idx,
        );
        layer_surface.set_anchor(
            zwlr_layer_surface_v1::Anchor::Top
                | zwlr_layer_surface_v1::Anchor::Bottom
                | zwlr_layer_surface_v1::Anchor::Left
                | zwlr_layer_surface_v1::Anchor::Right,
        );
        layer_surface.set_exclusive_zone(-1);
        layer_surface
            .set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive);
        surface.commit();

        state.surfaces.push(OverlaySurface {
            captured_idx: cap_idx,
            surface,
            layer_surface,
            viewport: None,
            logical_width: 0,
            logical_height: 0,
            buf_width: 0,
            buf_height: 0,
            configured: false,
            orig_bgra: Vec::new(),
            dim_bgra: Vec::new(),
            buffers: None,
            frame_pending: false,
            dirty: false,
        });
    }

    while !state.done {
        queue.blocking_dispatch(&mut state)?;
    }

    // Cleanly tear down layer surfaces before returning so the compositor unmaps them immediately.
    for surf in state.surfaces.drain(..) {
        if let Some(vp) = surf.viewport {
            vp.destroy();
        }
        surf.layer_surface.destroy();
        surf.surface.destroy();
    }
    let _ = queue.roundtrip(&mut state);

    Ok(state.result)
}
