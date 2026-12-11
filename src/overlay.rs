//! The radial menu as a floating, transparent window centred on the mouse.
//!
//! The window never takes focus, so the app the user was working in keeps
//! it and receives the shortcuts and text the menu sends. Input therefore
//! does not come through egui: the pointer is read globally every frame and
//! keys arrive from the keyboard hook in [`crate::win`].

use egui::{Pos2, ViewportBuilder, ViewportId, vec2};

use crate::i18n::Lang;
use crate::radial::{self, Geometry, MenuConfig, Nav, Node, Outcome, Target};
use crate::win;

const TITLE: &str = "KB1K Radial Menu";
/// Logical size of the overlay window; fits the outer ring and its halo.
const SIZE: f32 = 2.0 * 272.0;
const OPEN_SECS: f64 = 0.18;
const CLOSE_SECS: f64 = 0.15;
/// Holding the trigger at least this long, then releasing over an item,
/// selects it (press–drag–release, like Orbital's hold mode).
const HOLD_SECS: f64 = 0.35;
/// Physical pixels the pointer must move before it takes over the highlight
/// from knob and keyboard navigation.
const MOVE_THRESHOLD: i32 = 3;

enum Phase {
    Closed,
    Open,
    Closing(f64),
}

pub struct Overlay {
    phase: Phase,
    nav: Nav,
    /// Menu centre in physical screen pixels.
    anchor: [i32; 2],
    scale: f32,
    opened_at: f64,
    hwnd: Option<isize>,
    /// Window width the circular clip was made for.
    clipped: i32,
    shown: bool,
    last_cursor: [i32; 2],
    buttons: [bool; 2],
    trigger_down_at: Option<f64>,
    moved_while_held: bool,
}

impl Default for Overlay {
    fn default() -> Self {
        Self {
            phase: Phase::Closed,
            nav: Nav::default(),
            anchor: [0, 0],
            scale: 1.0,
            opened_at: 0.0,
            hwnd: None,
            clipped: 0,
            shown: false,
            last_cursor: [0, 0],
            buttons: [false; 2],
            trigger_down_at: None,
            moved_while_held: false,
        }
    }
}

impl Overlay {
    pub fn is_open(&self) -> bool {
        matches!(self.phase, Phase::Open)
    }

    /// The trigger that opened or last acted on the menu is still held.
    pub fn trigger_held(&self) -> bool {
        self.trigger_down_at.is_some()
    }

    fn open(&mut self, now: f64) {
        let cursor = win::cursor_pos();
        let (area, scale) = win::work_area(cursor);
        // Keep the whole outer ring on screen; near an edge the menu shifts
        // and selection still follows direction from its centre.
        let margin = ((Geometry::default().extent() + 8.0) * scale) as i32;
        let clamp = |v: i32, lo: i32, hi: i32| if hi - lo < 2 * margin { (lo + hi) / 2 } else { v.clamp(lo + margin, hi - margin) };
        self.anchor = [clamp(cursor[0], area[0], area[2]), clamp(cursor[1], area[1], area[3])];
        self.scale = scale;
        self.nav = Nav::default();
        self.opened_at = now;
        self.last_cursor = cursor;
        self.buttons = [win::mouse_down(false), win::mouse_down(true)];
        self.hwnd = None;
        self.clipped = 0;
        self.shown = false;
        self.moved_while_held = false;
        self.phase = Phase::Open;
        win::set_menu_open(true);
    }

    fn close(&mut self, now: f64) {
        if self.is_open() {
            self.phase = Phase::Closing(now);
            self.trigger_down_at = None;
            win::set_menu_open(false);
        }
    }

    /// Applies one hook event. Returns an item to run.
    pub fn handle(&mut self, event: win::Event, menu: &MenuConfig, now: f64) -> Option<Node> {
        use win::Event::*;
        if !self.is_open() {
            if event == TriggerDown {
                self.open(now);
                self.trigger_down_at = Some(now);
            }
            return None;
        }
        let outcome = match event {
            TriggerDown => {
                self.trigger_down_at = Some(now);
                self.moved_while_held = false;
                // A second press picks the highlighted item; with nothing
                // highlighted it closes, like Esc.
                match self.nav.highlight {
                    None => Outcome::Close,
                    target => self.nav.activate(menu, target, now),
                }
            }
            TriggerUp => {
                let held = self.trigger_down_at.take().is_some_and(|t| now - t >= HOLD_SECS);
                if held && self.moved_while_held && !matches!(self.nav.highlight, None | Some(Target::Hub)) {
                    self.nav.activate(menu, self.nav.highlight, now)
                } else {
                    Outcome::Nothing
                }
            }
            Next | Prev => {
                self.nav.step(menu, if event == Next { 1 } else { -1 });
                Outcome::Nothing
            }
            Enter => self.nav.activate(menu, self.nav.highlight, now),
            Back => self.nav.back(now),
            Escape => Outcome::Close,
            ShowWindow | Quit => Outcome::Nothing,
        };
        self.finish(outcome, now)
    }

    fn finish(&mut self, outcome: Outcome, now: f64) -> Option<Node> {
        match outcome {
            Outcome::Run(node) => {
                self.close(now);
                Some(node)
            }
            Outcome::Close => {
                self.close(now);
                None
            }
            _ => None,
        }
    }

    /// Shows the window while open or closing. Call every frame of the root
    /// viewport; returns an item the pointer picked.
    pub fn show(&mut self, ctx: &egui::Context, menu: &MenuConfig, lang: Lang) -> Option<Node> {
        let now = ctx.input(|i| i.time);
        let animate = win::animations_enabled();
        let open = match self.phase {
            Phase::Closed => return None,
            Phase::Open if animate => ((now - self.opened_at) / OPEN_SECS).min(1.0) as f32,
            Phase::Open => 1.0,
            Phase::Closing(at) => {
                let t = if animate { (now - at) / CLOSE_SECS } else { 1.0 };
                if t >= 1.0 {
                    self.phase = Phase::Closed;
                    return None;
                }
                1.0 - t as f32
            }
        };
        let picked = if self.is_open() { self.pointer(menu, now) } else { None };

        // Positioned before it is first shown so it never flashes elsewhere.
        let side = SIZE * self.scale;
        let top_left = [self.anchor[0] - (side / 2.0) as i32, self.anchor[1] - (side / 2.0) as i32];
        let builder = ViewportBuilder::default()
            .with_title(TITLE)
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_active(false)
            .with_visible(self.shown)
            .with_inner_size([SIZE, SIZE])
            .with_position([top_left[0] as f32 / self.scale, top_left[1] as f32 / self.scale]);
        let id = ViewportId::from_hash_of("radial-overlay");
        let nav = &self.nav;
        let hwnd = &mut self.hwnd;
        let clipped = &mut self.clipped;
        let mut placed = false;
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            let ctx = ui.ctx().clone();
            if hwnd.is_none() {
                *hwnd = win::find_window(TITLE);
            }
            if let Some(h) = *hwnd {
                win::prepare_overlay(h);
                let r = win::window_rect(h);
                let width = r[2] - r[0];
                if *clipped != width {
                    win::clip_to_circle(h, width);
                    *clipped = width;
                }
                if (r[0] - top_left[0]).abs() > 1 || (r[1] - top_left[1]).abs() > 1 {
                    win::move_window(h, top_left[0], top_left[1]);
                }
                placed = true;
            }
            let ppp = ctx.pixels_per_point();
            let center = Pos2::new(
                (self.anchor[0] - top_left[0]) as f32 / ppp,
                (self.anchor[1] - top_left[1]) as f32 / ppp,
            );
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                let view = radial::View {
                    menu,
                    nav,
                    center,
                    scale: 1.0,
                    open,
                    time: now,
                    animate,
                    lang,
                    selected: None,
                    id: egui::Id::unique("overlay"),
                };
                radial::paint(&ctx, ui.painter(), &view);
            });
            ctx.request_repaint();
        });
        self.shown |= placed;
        picked
    }

    /// Reads the global pointer: direction sets the highlight, a click (on
    /// release) activates, a right click goes back.
    fn pointer(&mut self, menu: &MenuConfig, now: f64) -> Option<Node> {
        let cursor = win::cursor_pos();
        let moved = (cursor[0] - self.last_cursor[0]).abs() + (cursor[1] - self.last_cursor[1]).abs() >= MOVE_THRESHOLD;
        let v = vec2((cursor[0] - self.anchor[0]) as f32, (cursor[1] - self.anchor[1]) as f32) / self.scale;
        let g = Geometry::default();
        let items = menu.level(&self.nav.path);
        let over = radial::hit_test(&g, items, v, self.nav.highlight);
        if moved {
            self.last_cursor = cursor;
            self.nav.highlight = over;
            self.moved_while_held |= self.trigger_down_at.is_some();
        }
        let outside = v.length() > g.extent() + 40.0;

        let down = [win::mouse_down(false), win::mouse_down(true)];
        let pressed = |b: usize| down[b] && !self.buttons[b];
        let released = |b: usize| !down[b] && self.buttons[b];
        let outcome = if pressed(0) && outside {
            Outcome::Close
        } else if released(0) && !outside {
            self.nav.highlight = over;
            self.nav.activate(menu, over, now)
        } else if released(1) {
            self.nav.back(now)
        } else {
            Outcome::Nothing
        };
        self.buttons = down;
        self.finish(outcome, now)
    }
}
