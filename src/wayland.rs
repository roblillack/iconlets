//! The window, its icon and the update loop.

use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_output, delegate_registry, delegate_shm, delegate_xdg_shell,
    delegate_xdg_window,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{
            EventLoop, LoopHandle,
            timer::{TimeoutAction, Timer},
        },
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, Dispatch, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_output, wl_shm, wl_surface},
        },
        protocols::xdg::toplevel_icon::v1::client::{
            xdg_toplevel_icon_manager_v1::{self, XdgToplevelIconManagerV1},
            xdg_toplevel_icon_v1::{self, XdgToplevelIconV1},
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        WaylandSurface,
        xdg::{
            XdgShell,
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
        },
    },
    shm::{
        Shm, ShmHandler,
        slot::{Buffer, SlotPool},
    },
};
use wayland_protocols_plasma::plasma_shell::client::{
    org_kde_plasma_shell::{self, OrgKdePlasmaShell},
    org_kde_plasma_surface::{self, OrgKdePlasmaSurface},
};

use crate::protocol::{xx_iconic_toplevel_v1, xx_iconlet_manager_v1};
use crate::{ActivateHandler, Iconlet, Image, Status};

const WINDOW_WIDTH: u32 = 200;
const WINDOW_HEIGHT: u32 = 100;
const WHITE: u32 = 0xFFFF_FFFF;

/// Writes premultiplied ARGB pixels into a `wl_shm` buffer.
fn write_argb(canvas: &mut [u8], pixels: &[u32]) {
    for (dst, &px) in canvas.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
        *dst = px.to_le_bytes();
    }
}

/// Time until just after the wall clock reaches the next multiple of `interval`.
fn until_next_tick(interval: Duration) -> Duration {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let interval = interval.as_nanos();
    let left = interval - now % interval;
    Duration::from_nanos(left.try_into().unwrap_or(u64::MAX)) + Duration::from_millis(5)
}

struct App {
    registry_state: RegistryState,
    output_state: OutputState,
    shm: Shm,
    qh: QueueHandle<App>,
    loop_handle: LoopHandle<'static, App>,

    window: Window,
    pool: SlotPool,
    buffer: Option<Buffer>,
    width: u32,
    height: u32,
    scale: i32,
    configured: bool,
    /// Ask to be minimized after mapping and whenever activated: the
    /// fallback for compositors without xx-iconlet-v1.
    stay_minimized: bool,
    activated: bool,
    /// The window was declared an iconlet; never destroyed, since that would
    /// undo it.
    iconic: Option<xx_iconic_toplevel_v1::XxIconicToplevelV1>,
    on_activate: Option<ActivateHandler>,

    icon_manager: Option<XdgToplevelIconManagerV1>,
    icon_sizes: Vec<i32>,
    pending_icon_sizes: Vec<i32>,
    /// Icon buffers must never change once handed to the compositor, so each
    /// pixel size of the current icon gets its own buffer. They're only
    /// released once a changed icon has replaced them.
    icon_pool: SlotPool,
    icon_buffers: HashMap<i32, Buffer>,
    icon_buffers_stale: bool,

    status_fn: Box<dyn FnMut() -> Status>,
    title: Option<String>,
    icon: Image,
    tooltip: String,
    exit: bool,
}

impl App {
    /// Fetches the status and shows whatever changed.
    fn update(&mut self) {
        let Status {
            title,
            icon,
            tooltip,
        } = (self.status_fn)();
        if self.title.as_ref() != Some(&title) {
            self.window.set_title(title.clone());
            self.title = Some(title);
        }
        if tooltip != self.tooltip {
            // Takes effect right away, without a commit.
            if let Some(iconic) = &self.iconic {
                iconic.set_tooltip(tooltip.clone());
            }
            self.tooltip = tooltip;
        }
        if icon != self.icon {
            self.icon = icon;
            self.icon_buffers_stale = true;
            if self.configured {
                self.set_icon();
                self.draw();
            }
        }
    }

    /// The user activated the icon: let the iconlet respond and show it.
    fn activate(&mut self) {
        let Some(handler) = self.on_activate.clone() else {
            return;
        };
        let again = (handler.borrow_mut())();
        self.update();
        if let Some(delay) = again {
            // Just after, like the regular updates.
            let timer = Timer::from_duration(delay + Duration::from_millis(5));
            let _ = self.loop_handle.insert_source(timer, |_, _, app| {
                app.update();
                TimeoutAction::Drop
            });
        }
    }

    fn set_icon(&mut self) {
        let Some(manager) = &self.icon_manager else {
            return;
        };
        if self.icon.pixels.is_empty() {
            return;
        }
        let old_buffers = if self.icon_buffers_stale {
            self.icon_buffers_stale = false;
            std::mem::take(&mut self.icon_buffers)
        } else {
            HashMap::new()
        };

        let icon = manager.create_icon(&self.qh, ());
        // Offer the native pixmap plus every preferred size at every output
        // scale (a minimized window may never enter an output, so the
        // surface's own scale isn't enough); the compositor picks.
        let mut scales: Vec<i32> = self
            .output_state
            .outputs()
            .filter_map(|o| self.output_state.info(&o).map(|i| i.scale_factor))
            .chain([1, self.scale])
            .filter(|&s| s > 0)
            .collect();
        scales.sort_unstable();
        scales.dedup();
        let square = self.icon.squared();
        let mut targets = vec![(square.width as i32, 1)];
        for &size in &self.icon_sizes {
            targets.extend(scales.iter().map(|&s| (size * s, s)));
        }
        targets.sort_unstable();
        targets.dedup();
        for (px, scale) in targets {
            let buffer = self.icon_buffers.entry(px).or_insert_with(|| {
                let (buffer, canvas) = self
                    .icon_pool
                    .create_buffer(px, px, px * 4, wl_shm::Format::Argb8888)
                    .expect("failed to create icon buffer");
                write_argb(canvas, &square.premultiplied(px as usize, px as usize));
                buffer
            });
            icon.add_buffer(buffer.wl_buffer(), scale);
        }
        // Takes effect on the next commit, which callers do.
        manager.set_icon(self.window.xdg_toplevel(), Some(&icon));
        icon.destroy();
        // Only now, so the new buffers can't have reused their memory.
        drop(old_buffers);
    }

    /// Re-sends the icon after the set of preferred sizes/scales changed.
    fn refresh_icon(&mut self) {
        if self.configured {
            self.set_icon();
            self.window.commit();
        }
    }

    fn draw(&mut self) {
        let scale = self.scale.max(1);
        let (w, h) = ((self.width as i32) * scale, (self.height as i32) * scale);
        let stride = w * 4;

        let mut frame = Image::new(w as usize, h as usize);
        frame.pixels.fill(WHITE);
        let (iw, ih) = (
            self.icon.width * scale as usize,
            self.icon.height * scale as usize,
        );
        frame.blit(
            &self.icon.scaled(iw, ih),
            (w as isize - iw as isize) / 2,
            (h as isize - ih as isize) / 2,
        );

        let pool = &mut self.pool;
        let new_buffer = |pool: &mut SlotPool| {
            pool.create_buffer(w, h, stride, wl_shm::Format::Argb8888)
                .expect("failed to create buffer")
                .0
        };
        let buffer = match self.buffer.take() {
            Some(b) if b.height() == h && b.stride() == stride => b,
            _ => new_buffer(pool),
        };
        // The previous buffer may still be held by the compositor.
        let buffer = if buffer.canvas(pool).is_some() {
            buffer
        } else {
            new_buffer(pool)
        };
        // Opaque throughout, so already premultiplied.
        write_argb(buffer.canvas(pool).unwrap(), &frame.pixels);

        let surface = self.window.wl_surface();
        surface.set_buffer_scale(scale);
        surface.damage_buffer(0, 0, w, h);
        buffer.attach_to(surface).expect("buffer attach");
        self.buffer = Some(buffer);
        self.window.commit();
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        if new_factor != self.scale {
            self.scale = new_factor;
            if self.configured {
                self.set_icon();
                self.draw();
            }
        }
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.refresh_icon();
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.refresh_icon();
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        self.width = configure.new_size.0.map_or(WINDOW_WIDTH, |v| v.get());
        self.height = configure.new_size.1.map_or(WINDOW_HEIGHT, |v| v.get());
        let first = !self.configured;
        self.configured = true;
        if first {
            self.set_icon();
        }
        self.draw();

        // Wayland has no initial iconic state, so ask right after mapping.
        // Clients also can't refuse being restored or even see that they're
        // minimized, but restoring a window activates it, so whenever we gain
        // activation we ask to be minimized again.
        let activated = configure.is_activated();
        let gained_activation = activated && !self.activated;
        self.activated = activated;
        if self.stay_minimized && (first || gained_activation) {
            self.window.set_minimized();
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState];
}

impl Dispatch<XdgToplevelIconManagerV1, ()> for App {
    fn event(
        app: &mut Self,
        _: &XdgToplevelIconManagerV1,
        event: xdg_toplevel_icon_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel_icon_manager_v1::Event::IconSize { size } if size > 0 => {
                app.pending_icon_sizes.push(size)
            }
            xdg_toplevel_icon_manager_v1::Event::Done => {
                app.icon_sizes = std::mem::take(&mut app.pending_icon_sizes);
                app.refresh_icon();
            }
            _ => {}
        }
    }
}

impl Dispatch<xx_iconlet_manager_v1::XxIconletManagerV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &xx_iconlet_manager_v1::XxIconletManagerV1,
        _: xx_iconlet_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xx_iconic_toplevel_v1::XxIconicToplevelV1, ()> for App {
    fn event(
        app: &mut Self,
        _: &xx_iconic_toplevel_v1::XxIconicToplevelV1,
        event: xx_iconic_toplevel_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Where the icon is doesn't matter. The activation token would let a
        // window take focus, but iconlets have none to open.
        if let xx_iconic_toplevel_v1::Event::Activate { .. } = event {
            app.activate();
        }
    }
}

impl Dispatch<OrgKdePlasmaShell, ()> for App {
    fn event(
        _: &mut Self,
        _: &OrgKdePlasmaShell,
        _: org_kde_plasma_shell::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<OrgKdePlasmaSurface, ()> for App {
    fn event(
        _: &mut Self,
        _: &OrgKdePlasmaSurface,
        _: org_kde_plasma_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgToplevelIconV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &XdgToplevelIconV1,
        _: xdg_toplevel_icon_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_xdg_shell!(App);
delegate_xdg_window!(App);
delegate_registry!(App);

pub(crate) fn run(cfg: Iconlet, status_fn: Box<dyn FnMut() -> Status>) {
    let die = |msg: String| -> ! { cfg.die(msg) };

    let conn = match &cfg.display {
        // Like Connection::connect_to_env(), but for this display.
        Some(display) => {
            let path = std::path::Path::new(display);
            let path = if path.is_absolute() {
                path.to_owned()
            } else {
                let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
                    .unwrap_or_else(|| die("XDG_RUNTIME_DIR is not set".into()));
                std::path::Path::new(&runtime_dir).join(path)
            };
            std::os::unix::net::UnixStream::connect(&path)
                .map_err(|e| e.to_string())
                .and_then(|s| Connection::from_socket(s).map_err(|e| e.to_string()))
                .unwrap_or_else(|e| die(format!("can't connect to Wayland display {display}: {e}")))
        }
        None => Connection::connect_to_env()
            .unwrap_or_else(|e| die(format!("can't connect to Wayland display: {e}"))),
    };
    let (globals, event_queue) =
        registry_queue_init::<App>(&conn).unwrap_or_else(|e| die(e.to_string()));
    let qh = event_queue.handle();

    let compositor = CompositorState::bind(&globals, &qh)
        .unwrap_or_else(|_| die("wl_compositor not available".into()));
    let xdg_shell =
        XdgShell::bind(&globals, &qh).unwrap_or_else(|_| die("xdg_wm_base not available".into()));
    let shm = Shm::bind(&globals, &qh).unwrap_or_else(|_| die("wl_shm not available".into()));
    let icon_manager = globals
        .bind::<XdgToplevelIconManagerV1, _, _>(&qh, 1..=1, ())
        .ok();
    if icon_manager.is_none() {
        eprintln!(
            "{}: compositor lacks xdg_toplevel_icon_manager_v1; \
             only the window title will show the status",
            cfg.app_id
        );
    }

    let surface = compositor.create_surface(&qh);
    let window = xdg_shell.create_window(surface, WindowDecorations::RequestServer, &qh);
    window.set_app_id(&cfg.app_id);

    // Declare the window an iconlet before its first commit, so that the
    // compositor keeps it minimized from the start, never shows it and
    // leaves it out of window lists and switchers.
    let iconic = globals
        .bind::<xx_iconlet_manager_v1::XxIconletManagerV1, _, _>(&qh, 1..=1, ())
        .ok()
        .filter(|_| cfg.minimized)
        .map(|manager| {
            let iconic = manager.get_iconic_toplevel(window.xdg_toplevel(), &qh, ());
            iconic.set_iconlet();
            iconic
        });

    // Otherwise keep the always-minimized window out of window switchers
    // where the compositor supports KDE's hint for that (set_skip_switcher
    // is v5+). The plasma surface is never destroyed, since that would drop
    // the hint; dropping the proxy doesn't destroy it.
    if cfg.minimized
        && iconic.is_none()
        && let Ok(plasma_shell) = globals.bind::<OrgKdePlasmaShell, _, _>(&qh, 5..=8, ())
    {
        plasma_shell
            .get_surface(window.wl_surface(), &qh, ())
            .set_skip_switcher(1);
    }

    let pool = SlotPool::new((WINDOW_WIDTH * WINDOW_HEIGHT * 4) as usize, &shm)
        .unwrap_or_else(|e| die(format!("failed to create shm pool: {e}")));
    let icon_pool = SlotPool::new(64 * 64 * 4, &shm)
        .unwrap_or_else(|e| die(format!("failed to create shm pool: {e}")));

    let mut event_loop: EventLoop<App> =
        EventLoop::try_new().unwrap_or_else(|e| die(format!("event loop: {e}")));
    let handle = event_loop.handle();

    let mut app = App {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        shm,
        qh: qh.clone(),
        loop_handle: handle.clone(),
        window,
        pool,
        buffer: None,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        scale: 1,
        configured: false,
        stay_minimized: cfg.minimized && iconic.is_none(),
        activated: false,
        iconic,
        on_activate: cfg.on_activate.clone(),
        icon_manager,
        icon_sizes: Vec::new(),
        pending_icon_sizes: Vec::new(),
        icon_pool,
        icon_buffers: HashMap::new(),
        icon_buffers_stale: false,
        status_fn,
        title: None,
        icon: Image::new(0, 0),
        tooltip: String::new(),
        exit: false,
    };
    app.update();
    // Initial commit without a buffer; the compositor answers with a configure.
    app.window.commit();

    WaylandSource::new(conn, event_queue)
        .insert(handle.clone())
        .unwrap_or_else(|e| die(format!("event loop: {e}")));
    let interval = cfg.interval;
    handle
        .insert_source(
            Timer::from_duration(until_next_tick(interval)),
            move |_, _, app| {
                app.update();
                TimeoutAction::ToDuration(until_next_tick(interval))
            },
        )
        .unwrap_or_else(|e| die(format!("timer: {e}")));

    while !app.exit {
        event_loop
            .dispatch(None, &mut app)
            .unwrap_or_else(|e| die(format!("event loop: {e}")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_align_to_the_wall_clock() {
        for secs in [1, 10, 60] {
            let interval = Duration::from_secs(secs);
            let wait = until_next_tick(interval);
            assert!(wait > Duration::ZERO && wait <= interval + Duration::from_millis(5));
            let at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap() + wait;
            let past = at.as_nanos() % interval.as_nanos();
            // Just past a multiple (allowing for the time spent in between).
            assert!((4_000_000..100_000_000).contains(&past), "{secs}: {past}");
        }
    }
}
