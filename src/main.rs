//! keycount-overlay
//!
//! Counts left/right mouse clicks and key presses (totals only, no key names,
//! no logging, no persistence). Shows them in a small layer-shell overlay that
//! sits in the bottom-right corner above fullscreen windows. Click-through.
//!
//! Input is read from /dev/input via evdev, so the user must be able to read
//! those devices (see README.md).

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use evdev::{Device, EventType, Key};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_registry, delegate_shm,
    output::{OutputHandler, OutputState},
    reexports::calloop::EventLoop,
    reexports::calloop_wayland_source::WaylandSource,
    reexports::client::{
        globals::registry_queue_init,
        protocol::{wl_output, wl_shm, wl_surface},
        Connection, QueueHandle,
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};

const WIDTH: u32 = 200;
const HEIGHT: u32 = 72;
const MARGIN_RIGHT: i32 = 16;
const MARGIN_BOTTOM: i32 = 16;

// Totals. Written by input threads, read by the UI thread.
static LMB: AtomicU64 = AtomicU64::new(0);
static RMB: AtomicU64 = AtomicU64::new(0);
static KEYS: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------- input ----

fn spawn_input_threads() {
    let mut found = 0usize;
    for (_path, dev) in evdev::enumerate() {
        let Some(keys) = dev.supported_keys() else {
            continue;
        };
        // Mice/touchpads report BTN_LEFT; keyboards report KEY_A.
        if !(keys.contains(Key::BTN_LEFT) || keys.contains(Key::KEY_A)) {
            continue;
        }
        found += 1;
        std::thread::spawn(move || input_loop(dev));
    }
    if found == 0 {
        eprintln!("keycount-overlay: no readable input devices (see README: input group / udev)");
    }
}

fn input_loop(mut dev: Device) {
    let lmb = Key::BTN_LEFT.code();
    let rmb = Key::BTN_RIGHT.code();
    loop {
        let events = match dev.fetch_events() {
            Ok(ev) => ev,
            Err(_) => return, // device unplugged or read error: thread ends
        };
        for ev in events {
            if ev.event_type() != EventType::KEY || ev.value() != 1 {
                continue; // only key/button down edges
            }
            let code = ev.code();
            if code == lmb {
                LMB.fetch_add(1, Relaxed);
            } else if code == rmb {
                RMB.fetch_add(1, Relaxed);
            } else if code < 0x100 {
                // Keyboard keys live below 0x100. Other buttons are ignored.
                KEYS.fetch_add(1, Relaxed);
            }
        }
    }
}

// --------------------------------------------------------------- font -----
// Tiny 5x7 bitmap font: only the glyphs we draw. Each row is 5 bits, MSB = left.

fn glyph(c: char) -> [u8; 7] {
    match c {
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        ':' => [0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00],
        _ => [0; 7], // space and anything unknown
    }
}

// ------------------------------------------------------------ painting ----

const BG: u32 = 0xE00E_0E0E; // premultiplied ARGB, ~88% opaque dark
const FG: u32 = 0xFFFF_FFFF;
const SCALE: usize = 2;
const ADVANCE: usize = 6 * SCALE; // 5 px glyph + 1 px spacing

fn paint(canvas: &mut [u8], w: usize, h: usize, rows: [(&str, u64); 3]) {
    for px in canvas.chunks_exact_mut(4) {
        px.copy_from_slice(&BG.to_le_bytes());
    }
    for (i, (label, value)) in rows.iter().enumerate() {
        let y = 6 + i * 22;
        draw_text(canvas, w, h, 10, y, label);
        let text = value.to_string();
        let width = text.len() * ADVANCE;
        let x = w.saturating_sub(10 + width);
        draw_text(canvas, w, h, x, y, &text);
    }
}

fn draw_text(canvas: &mut [u8], w: usize, h: usize, x0: usize, y0: usize, text: &str) {
    for (ci, ch) in text.chars().enumerate() {
        for (ry, &bits) in glyph(ch).iter().enumerate() {
            for cx in 0..5 {
                if bits & (0x10 >> cx) == 0 {
                    continue;
                }
                let px0 = x0 + ci * ADVANCE + cx * SCALE;
                let py0 = y0 + ry * SCALE;
                for dy in 0..SCALE {
                    for dx in 0..SCALE {
                        let (x, y) = (px0 + dx, py0 + dy);
                        if x < w && y < h {
                            let i = (y * w + x) * 4;
                            canvas[i..i + 4].copy_from_slice(&FG.to_le_bytes());
                        }
                    }
                }
            }
        }
    }
}

// --------------------------------------------------------------- state ----

struct State {
    registry_state: RegistryState,
    output_state: OutputState,
    compositor_state: CompositorState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    buffer: Option<smithay_client_toolkit::shm::slot::Buffer>,
    width: u32,
    height: u32,
    configured: bool,
    last: (u64, u64, u64),
}

impl State {
    fn current() -> (u64, u64, u64) {
        (LMB.load(Relaxed), RMB.load(Relaxed), KEYS.load(Relaxed))
    }

    /// Called from the event loop about 10 times a second. Redraws only if a
    /// counter changed, so an idle overlay does almost nothing.
    fn tick(&mut self) {
        if self.configured && Self::current() != self.last {
            self.draw();
        }
    }

    fn draw(&mut self) {
        let (w, h) = (self.width as usize, self.height as usize);
        let (l, r, k) = Self::current();
        self.last = (l, r, k);

        let (buffer, canvas) = match self.pool.create_buffer(
            w as i32,
            h as i32,
            (w * 4) as i32,
            wl_shm::Format::Argb8888,
        ) {
            Ok(v) => v,
            Err(_) => return,
        };
        paint(canvas, w, h, [("LMB", l), ("RMB", r), ("KEYS", k)]);

        let surface = self.layer.wl_surface();
        let _ = buffer.attach_to(surface);
        surface.damage_buffer(0, 0, w as i32, h as i32);
        self.layer.commit();

        // Keep the buffer alive until the next frame replaces it.
        self.buffer = Some(buffer);
    }
}

// ------------------------------------------------------------ handlers ----

impl CompositorHandler for State {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for State {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        std::process::exit(0);
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        // Compositor may send 0 meaning "pick your own size".
        let (w, h) = configure.new_size;
        self.width = if w == 0 { WIDTH } else { w };
        self.height = if h == 0 { HEIGHT } else { h };
        self.configured = true;
        self.draw();
    }
}

impl ShmHandler for State {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState];
}

delegate_compositor!(State);
delegate_output!(State);
delegate_shm!(State);
delegate_layer!(State);
delegate_registry!(State);

// ---------------------------------------------------------------- main ----

fn main() -> Result<(), Box<dyn std::error::Error>> {
    spawn_input_threads();

    let conn = Connection::connect_to_env()?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh = event_queue.handle();

    let compositor_state = CompositorState::bind(&globals, &qh)?;
    let layer_shell = LayerShell::bind(&globals, &qh)?;
    let shm = Shm::bind(&globals, &qh)?;

    let surface = compositor_state.create_surface(&qh);
    let layer = layer_shell.create_layer_surface(
        &qh,
        surface,
        Layer::Overlay, // above fullscreen windows
        Some("keycount-overlay"),
        None,
    );
    layer.set_anchor(Anchor::BOTTOM | Anchor::RIGHT);
    layer.set_margin(0, MARGIN_RIGHT, MARGIN_BOTTOM, 0);
    layer.set_size(WIDTH, HEIGHT);
    layer.set_exclusive_zone(0);
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);

    // Empty input region = clicks pass through to whatever is underneath.
    let region = Region::new(&compositor_state)?;
    layer.wl_surface().set_input_region(Some(region.wl_region()));
    layer.commit();

    let pool = SlotPool::new((WIDTH * HEIGHT * 4 * 2) as usize, &shm)?;

    let mut state = State {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        compositor_state,
        shm,
        pool,
        layer,
        buffer: None,
        width: WIDTH,
        height: HEIGHT,
        configured: false,
        last: (u64::MAX, u64::MAX, u64::MAX),
    };

    let mut event_loop: EventLoop<State> = EventLoop::try_new()?;
    WaylandSource::new(conn, event_queue)
        .insert(event_loop.handle())
        .expect("insert wayland source");

    event_loop.run(Duration::from_millis(100), &mut state, |s| s.tick())?;
    Ok(())
}
