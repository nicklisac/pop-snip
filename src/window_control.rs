use anyhow::{anyhow, Context, Result};
use cosmic_protocols::{
    toplevel_info::v1::client::{zcosmic_toplevel_handle_v1, zcosmic_toplevel_info_v1},
    toplevel_management::v1::client::zcosmic_toplevel_manager_v1,
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_backend::sys::client::{Backend, ObjectId};
use wayland_client::{
    event_created_child,
    protocol::{wl_compositor, wl_region, wl_registry, wl_seat, wl_surface},
    Connection, Dispatch, Proxy, QueueHandle,
};
use wayland_protocols::ext::{
    background_effect::v1::client::{
        ext_background_effect_manager_v1, ext_background_effect_surface_v1,
    },
    foreign_toplevel_list::v1::client::{
        ext_foreign_toplevel_handle_v1, ext_foreign_toplevel_list_v1,
    },
};

#[derive(Clone, Copy)]
enum Action {
    Minimize,
    RestoreAndFocus,
}

struct ForeignEntry {
    handle: ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
    app_id: String,
}

struct WindowCtrlState {
    seat: Option<wl_seat::WlSeat>,
    foreign_list: Option<ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1>,
    toplevel_info: Option<zcosmic_toplevel_info_v1::ZcosmicToplevelInfoV1>,
    toplevel_mgr: Option<zcosmic_toplevel_manager_v1::ZcosmicToplevelManagerV1>,
    foreigns: Vec<ForeignEntry>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for WindowCtrlState {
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
                "wl_seat" => {
                    if state.seat.is_none() {
                        state.seat = Some(registry.bind(name, version.min(5), qh, ()));
                    }
                }
                "ext_foreign_toplevel_list_v1" => {
                    state.foreign_list = Some(registry.bind(name, version.min(1), qh, ()));
                }
                "zcosmic_toplevel_info_v1" => {
                    // get_cosmic_toplevel() needs v2+; on an older advertisement leave it
                    // unbound so callers fail gracefully instead of hitting a protocol error.
                    if version >= 2 {
                        state.toplevel_info = Some(registry.bind(name, version.min(3), qh, ()));
                    }
                }
                "zcosmic_toplevel_manager_v1" => {
                    state.toplevel_mgr = Some(registry.bind(name, version.min(4), qh, ()));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for WindowCtrlState {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1, ()> for WindowCtrlState {
    fn event(
        state: &mut Self,
        _: &ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1,
        event: ext_foreign_toplevel_list_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = event {
            state.foreigns.push(ForeignEntry {
                handle: toplevel,
                app_id: String::new(),
            });
        }
    }

    event_created_child!(WindowCtrlState, ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1, ())
    ]);
}

impl Dispatch<ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1, ()> for WindowCtrlState {
    fn event(
        state: &mut Self,
        proxy: &ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
        event: ext_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_handle_v1::Event::AppId { app_id } = event {
            if let Some(entry) = state.foreigns.iter_mut().find(|e| e.handle == *proxy) {
                entry.app_id = app_id;
            }
        }
    }
}

impl Dispatch<zcosmic_toplevel_info_v1::ZcosmicToplevelInfoV1, ()> for WindowCtrlState {
    fn event(
        _: &mut Self,
        _: &zcosmic_toplevel_info_v1::ZcosmicToplevelInfoV1,
        _: zcosmic_toplevel_info_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(WindowCtrlState, zcosmic_toplevel_info_v1::ZcosmicToplevelInfoV1, [
        zcosmic_toplevel_info_v1::EVT_TOPLEVEL_OPCODE => (zcosmic_toplevel_handle_v1::ZcosmicToplevelHandleV1, ())
    ]);
}

impl Dispatch<zcosmic_toplevel_handle_v1::ZcosmicToplevelHandleV1, ()> for WindowCtrlState {
    fn event(
        _: &mut Self,
        _: &zcosmic_toplevel_handle_v1::ZcosmicToplevelHandleV1,
        _: zcosmic_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zcosmic_toplevel_manager_v1::ZcosmicToplevelManagerV1, ()> for WindowCtrlState {
    fn event(
        _: &mut Self,
        _: &zcosmic_toplevel_manager_v1::ZcosmicToplevelManagerV1,
        _: zcosmic_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

fn run_action(app_id: &str, action: Action) -> Result<()> {
    let conn = Connection::connect_to_env().context("failed to connect to Wayland")?;
    let display = conn.display();
    let mut queue = conn.new_event_queue::<WindowCtrlState>();
    let qh = queue.handle();

    let _registry = display.get_registry(&qh, ());
    let mut state = WindowCtrlState {
        seat: None,
        foreign_list: None,
        toplevel_info: None,
        toplevel_mgr: None,
        foreigns: Vec::new(),
    };

    // Roundtrip 1: bind globals
    queue.roundtrip(&mut state)?;
    // Roundtrip 2: receive initial foreign toplevel list + app_ids
    queue.roundtrip(&mut state)?;
    queue.roundtrip(&mut state)?;

    let info = state
        .toplevel_info
        .clone()
        .ok_or_else(|| anyhow!("compositor missing zcosmic_toplevel_info_v1"))?;
    let mgr = state
        .toplevel_mgr
        .clone()
        .ok_or_else(|| anyhow!("compositor missing zcosmic_toplevel_manager_v1"))?;
    let seat = state
        .seat
        .clone()
        .ok_or_else(|| anyhow!("compositor missing wl_seat"))?;

    let matching: Vec<_> = state
        .foreigns
        .iter()
        .filter(|e| e.app_id == app_id)
        .map(|e| e.handle.clone())
        .collect();

    if matching.is_empty() {
        return Err(anyhow!("no COSMIC toplevel found for app_id={app_id}"));
    }

    let mut cosmic_handles = Vec::new();
    for foreign in &matching {
        let ch = info.get_cosmic_toplevel(foreign, &qh, ());
        cosmic_handles.push(ch);
    }
    queue.roundtrip(&mut state)?;

    for ch in &cosmic_handles {
        match action {
            Action::Minimize => {
                mgr.set_minimized(ch);
            }
            Action::RestoreAndFocus => {
                mgr.unset_minimized(ch);
                mgr.activate(ch, &seat);
            }
        }
    }
    queue.roundtrip(&mut state)?;

    for ch in cosmic_handles {
        ch.destroy();
    }
    if let Some(fl) = state.foreign_list.take() {
        fl.stop();
    }
    let _ = queue.roundtrip(&mut state);
    Ok(())
}

/// Minimize the `pop-snip` window via COSMIC's native toplevel manager,
/// preserving its exact floating/tiled state and screen geometry.
pub fn minimize_pop_snip() -> Result<()> {
    run_action("pop-snip", Action::Minimize)
}

/// Unminimize and focus the `pop-snip` window right back where the user left it.
pub fn restore_pop_snip() -> Result<()> {
    run_action("pop-snip", Action::RestoreAndFocus)
}

/// Keeps the Wayland `ext_background_effect_surface_v1` blur object alive for the window lifetime.
pub struct FrostedHandle {
    _conn: Connection,
    _effect_surface: ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
}

struct BlurState {
    compositor: Option<wl_compositor::WlCompositor>,
    effect_mgr: Option<ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for BlurState {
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
                "ext_background_effect_manager_v1" => {
                    state.effect_mgr = Some(registry.bind(name, version.min(1), qh, ()));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_compositor::WlCompositor, ()> for BlurState {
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

impl Dispatch<wl_region::WlRegion, ()> for BlurState {
    fn event(
        _: &mut Self,
        _: &wl_region::WlRegion,
        _: wl_region::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1, ()> for BlurState {
    fn event(
        _: &mut Self,
        _: &ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1,
        _: ext_background_effect_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1, ()> for BlurState {
    fn event(
        _: &mut Self,
        _: &ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
        _: ext_background_effect_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// Enable COSMIC's native compositor-level frosted glass backdrop blur on the `eframe` window
/// using the standard `ext_background_effect_manager_v1` Wayland protocol.
pub fn enable_frosted_glass(cc: &eframe::CreationContext<'_>) -> Result<FrostedHandle> {
    let display_ptr = match cc.display_handle()?.as_raw() {
        RawDisplayHandle::Wayland(w) => w.display,
        _ => return Err(anyhow!("not running on Wayland")),
    };
    let surface_ptr = match cc.window_handle()?.as_raw() {
        RawWindowHandle::Wayland(w) => w.surface,
        _ => return Err(anyhow!("not a Wayland window")),
    };

    let backend = unsafe { Backend::from_foreign_display(display_ptr.as_ptr() as *mut _) };
    let conn = Connection::from_backend(backend);

    let surface_id = unsafe {
        ObjectId::from_ptr(
            wl_surface::WlSurface::interface(),
            surface_ptr.as_ptr() as *mut _,
        )
    }
    .context("failed to wrap eframe wl_surface")?;
    let wl_surface = wl_surface::WlSurface::from_id(&conn, surface_id)?;

    let mut queue = conn.new_event_queue::<BlurState>();
    let qh = queue.handle();
    let _registry = conn.display().get_registry(&qh, ());

    let mut state = BlurState {
        compositor: None,
        effect_mgr: None,
    };
    queue.roundtrip(&mut state)?;

    let compositor = state
        .compositor
        .ok_or_else(|| anyhow!("compositor missing wl_compositor"))?;
    let effect_mgr = state
        .effect_mgr
        .ok_or_else(|| anyhow!("compositor missing ext_background_effect_manager_v1"))?;

    let region = compositor.create_region(&qh, ());
    region.add(0, 0, i32::MAX, i32::MAX);

    let effect_surface = effect_mgr.get_background_effect(&wl_surface, &qh, ());
    effect_surface.set_blur_region(Some(&region));
    region.destroy();
    wl_surface.commit();
    conn.flush()?;

    Ok(FrostedHandle {
        _conn: conn,
        _effect_surface: effect_surface,
    })
}
