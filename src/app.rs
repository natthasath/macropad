use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use egui::{Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};

use crate::device::{self, Device, Snapshot};
use crate::i18n::Lang;
use crate::keymap::{self, ActionKind};
use crate::overlay::Overlay;
use crate::profile::Profile;
use crate::radial::{self, MenuConfig, Nav, Target};
use crate::theme;
use crate::protocol::{self, Key, KeyFunction, LightStep};
use crate::win;

const POLL: Duration = Duration::from_millis(1500);

#[derive(serde::Serialize, serde::Deserialize)]
struct Settings {
    lang: Lang,
    #[serde(default)]
    radial: RadialSettings,
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct RadialSettings {
    enabled: bool,
    /// F13–F24: keys no keyboard has, so the knob owns it alone.
    trigger: u8,
}

impl Default for RadialSettings {
    fn default() -> Self {
        Self { enabled: true, trigger: 20 }
    }
}

impl RadialSettings {
    fn vk(self) -> u16 {
        0x6F + self.trigger as u16
    }

    fn hid(self) -> u8 {
        0x68 + self.trigger - 13
    }

    /// The function a key needs to send the trigger.
    fn function(self) -> KeyFunction {
        KeyFunction { mode: keymap::mode::KEYBOARD, values: [0, self.hid(), 0, 0] }
    }

    fn is_trigger(self, f: &KeyFunction) -> bool {
        matches!(f.mode, keymap::mode::KEYBOARD | keymap::mode::DEFAULT) && f.values == [0, self.hid(), 0, 0]
    }
}

enum Conn {
    Searching { next_try: Instant, error: Option<String> },
    Loading(Receiver<anyhow::Result<(Device, Snapshot)>>),
    Ready { dev: Device, state: Snapshot, next_check: Instant },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Keys,
    Lighting,
    Texts,
    Device,
    Radial,
}

pub struct App {
    lang: Lang,
    conn: Conn,
    tab: Tab,
    selected: u8,
    /// Changes were sent to the device but not committed to flash yet.
    unsaved: bool,
    status: Option<(String, bool, Instant)>,
    capture: Option<CaptureTarget>,
    text_drafts: Vec<String>,
    pwd_drafts: Vec<String>,
    show_passwords: bool,
    name_draft: String,
    confirm_close: bool,
    allow_close: bool,
    radial: RadialSettings,
    menu: MenuConfig,
    menu_error: Option<String>,
    overlay: Overlay,
    events: Receiver<win::Event>,
    /// Navigation and selection in the editor's preview.
    preview: Nav,
    preview_selected: Option<Target>,
    confirm_reset: bool,
    /// The menu item whose shortcut is being changed.
    shortcut_edit: Option<ShortcutEdit>,
    /// Menu item waiting for a second click on Delete.
    confirm_delete: Option<Vec<usize>>,
    /// Quit was asked for (from the tray), so closing must not just hide.
    quitting: bool,
}

/// Which shortcut field the next physical key press is recorded into.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptureTarget {
    Shortcut,
    Tap,
    Hold,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Listen for the knob first; installing fonts takes a moment.
        let (tx, events) = mpsc::channel();
        win::start(cc.egui_ctx.clone(), tx);
        theme::install(&cc.egui_ctx);
        let settings = cc.storage.and_then(|s| eframe::get_value::<Settings>(s, eframe::APP_KEY));
        let lang = settings.as_ref().map(|s| s.lang).unwrap_or_else(Lang::system);
        let radial = settings.map(|s| s.radial).unwrap_or_default();
        let (menu, menu_error) = MenuConfig::load(lang);
        Self {
            lang,
            conn: Conn::Searching { next_try: Instant::now(), error: None },
            tab: Tab::Keys,
            selected: 0,
            unsaved: false,
            status: None,
            capture: None,
            text_drafts: Vec::new(),
            pwd_drafts: Vec::new(),
            show_passwords: false,
            name_draft: String::new(),
            confirm_close: false,
            allow_close: false,
            radial,
            menu,
            menu_error,
            overlay: Overlay::default(),
            events,
            preview: Nav::default(),
            preview_selected: None,
            confirm_reset: false,
            shortcut_edit: None,
            confirm_delete: None,
            quitting: false,
        }
    }

    fn t(&self, en: &'static str, th: &'static str) -> &'static str {
        self.lang.pick(en, th)
    }

    fn notify(&mut self, msg: impl Into<String>, error: bool) {
        self.status = Some((msg.into(), error, Instant::now()));
    }

    fn start_loading(&mut self) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = Device::open_first().and_then(|(dev, meta)| {
                let snap = dev.snapshot(meta)?;
                Ok((dev, snap))
            });
            let _ = tx.send(result);
        });
        self.conn = Conn::Loading(rx);
    }

    fn poll_connection(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        match &mut self.conn {
            Conn::Searching { next_try, .. } => {
                if now >= *next_try {
                    match device::list() {
                        Ok(list) if !list.is_empty() => self.start_loading(),
                        _ => *next_try = now + POLL,
                    }
                }
                ctx.request_repaint_after(POLL);
            }
            Conn::Loading(rx) => match rx.try_recv() {
                Ok(Ok((dev, state))) => {
                    self.text_drafts = state.texts.iter().map(|t| t.content.clone()).collect();
                    self.pwd_drafts = state.passwords.iter().map(|p| p.content.clone()).collect();
                    self.name_draft = state.name.clone();
                    if !state.keys.iter().any(|k| k.id == self.selected) {
                        self.selected = state.keys.first().map_or(0, |k| k.id);
                    }
                    self.conn = Conn::Ready { dev, state, next_check: now + POLL };
                }
                Ok(Err(e)) => {
                    self.conn = Conn::Searching { next_try: now + POLL, error: Some(e.to_string()) };
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(50)),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.conn = Conn::Searching { next_try: now + POLL, error: None };
                }
            },
            Conn::Ready { dev, next_check, .. } => {
                if now >= *next_check {
                    let present = device::list()
                        .map(|l| l.iter().any(|d| d.path == dev.info.path))
                        .unwrap_or(false);
                    if present {
                        *next_check = now + POLL;
                    } else {
                        self.disconnected(None);
                    }
                }
                ctx.request_repaint_after(POLL);
            }
        }
    }

    fn disconnected(&mut self, error: Option<String>) {
        self.unsaved = false;
        self.capture = None;
        self.conn = Conn::Searching { next_try: Instant::now() + POLL, error };
    }

    /// Runs a device operation, dropping the connection if the device is gone.
    fn with_device<T>(&mut self, op: impl FnOnce(&Device, &mut Snapshot) -> anyhow::Result<T>) -> Option<T> {
        let Conn::Ready { dev, state, .. } = &mut self.conn else { return None };
        match op(dev, state) {
            Ok(v) => Some(v),
            Err(e) => {
                let msg = e.to_string();
                if device::list().map(|l| l.iter().any(|d| d.path == dev.info.path)).unwrap_or(false) {
                    self.notify(msg, true);
                } else {
                    self.disconnected(Some(msg));
                }
                None
            }
        }
    }

    fn set_function(&mut self, key_id: u8, layer: usize, f: KeyFunction) {
        let ok = self.with_device(|dev, state| {
            let Some(key) = state.keys.iter_mut().find(|k| k.id == key_id) else { return Ok(()) };
            let mut updated = key.clone();
            updated.functions[layer] = f;
            dev.write_key(&updated)?;
            *key = updated;
            Ok(())
        });
        if ok.is_some() {
            self.unsaved = true;
        }
    }

    fn set_light_step(&mut self, light_id: u8, layer: usize, step: LightStep) {
        let ok = self.with_device(|dev, state| {
            let Some(light) = state.lights.iter_mut().find(|l| l.id == light_id) else { return Ok(()) };
            let mut updated = light.clone();
            updated.steps[layer] = step;
            dev.write_light(&updated)?;
            *light = updated;
            Ok(())
        });
        if ok.is_some() {
            self.unsaved = true;
        }
    }

    fn save(&mut self) {
        if self.with_device(|dev, _| dev.save()).is_some() {
            self.unsaved = false;
            let msg = self.t("Saved to device memory.", "บันทึกลงอุปกรณ์แล้ว");
            self.notify(msg, false);
        }
    }

    fn reload(&mut self) {
        self.capture = None;
        self.start_loading();
    }

    fn export_profile(&mut self) {
        let Conn::Ready { state, .. } = &self.conn else { return };
        let profile = Profile::from_snapshot(state);
        let Some(path) = rfd::FileDialog::new()
            .add_filter("KB1K profile", &["json"])
            .set_file_name("kb1k-profile.json")
            .save_file()
        else {
            return;
        };
        let result = serde_json::to_string_pretty(&profile)
            .map_err(anyhow::Error::from)
            .and_then(|json| std::fs::write(&path, json).map_err(Into::into));
        match result {
            Ok(()) => {
                let msg = format!("{} {}", self.t("Exported to", "ส่งออกไปที่"), path.display());
                self.notify(msg, false);
            }
            Err(e) => self.notify(e.to_string(), true),
        }
    }

    fn import_profile(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("KB1K profile", &["json"]).pick_file() else {
            return;
        };
        let profile: Profile = match std::fs::read_to_string(&path)
            .map_err(anyhow::Error::from)
            .and_then(|s| serde_json::from_str(&s).map_err(Into::into))
        {
            Ok(p) => p,
            Err(e) => return self.notify(e.to_string(), true),
        };
        let written = self.with_device(|dev, state| {
            let (keys, lights, texts) = profile.changes_for(state);
            let count = keys.len() + lights.len() + texts.len();
            for k in keys {
                dev.write_key(&k)?;
                if let Some(slot) = state.keys.iter_mut().find(|x| x.id == k.id) {
                    *slot = k;
                }
            }
            for l in lights {
                dev.write_light(&l)?;
                if let Some(slot) = state.lights.iter_mut().find(|x| x.id == l.id) {
                    *slot = l;
                }
            }
            for t in texts {
                dev.write_text(&t)?;
                if let Some(slot) = state.texts.iter_mut().find(|x| x.id == t.id) {
                    *slot = t;
                }
            }
            Ok(count)
        });
        if let Some(count) = written {
            if let Conn::Ready { state, .. } = &self.conn {
                self.text_drafts = state.texts.iter().map(|t| t.content.clone()).collect();
            }
            self.unsaved |= count > 0;
            let msg = format!(
                "{} ({count} {})",
                self.t("Profile applied — press Save to keep it", "นำเข้าโปรไฟล์แล้ว — กดบันทึกเพื่อเก็บถาวร"),
                self.t("changes", "รายการ")
            );
            self.notify(msg, false);
        }
    }

    fn state(&self) -> Option<&Snapshot> {
        match &self.conn {
            Conn::Ready { state, .. } => Some(state),
            _ => None,
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_connection(&ctx);
        self.radial_frame(&ctx);

        if ctx.input(|i| i.viewport().close_requested()) {
            if self.radial.enabled && !self.quitting {
                // Keep listening for the knob; the tray icon brings it back.
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else if self.unsaved && !self.allow_close {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.confirm_close = true;
            }
        }

        let p = theme::palette(ui);
        egui::Panel::left("sidebar")
            .exact_size(232.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(p.sidebar).inner_margin(egui::Margin { left: 18, right: 18, top: 30, bottom: 20 }))
            .show(ui, |ui| self.sidebar(ui));
        if self.state().is_some() {
            egui::Panel::bottom("save_bar")
                .frame(egui::Frame::new().fill(p.surface).inner_margin(egui::Margin::symmetric(40, 12)))
                .show(ui, |ui| self.save_bar(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.background))
            .show(ui, |ui| {
                if self.state().is_none() && self.tab != Tab::Radial {
                    self.waiting_screen(ui);
                    return;
                }
                // Measured outside the scroll area, which otherwise keeps the
                // previous frame's content width when the window narrows.
                let content_width = (ui.available_width() - 80.0).clamp(200.0, 720.0);
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    egui::Frame::new().inner_margin(egui::Margin { left: 40, right: 40, top: 36, bottom: 48 }).show(ui, |ui| {
                        ui.set_width(content_width);
                        match self.tab {
                            Tab::Keys => self.keys_tab(ui),
                            Tab::Lighting => self.lighting_tab(ui),
                            Tab::Texts => self.texts_tab(ui),
                            Tab::Device => self.device_tab(ui),
                            Tab::Radial => self.radial_tab(ui),
                        }
                    });
                });
            });

        if self.confirm_close {
            self.close_dialog(&ctx);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &Settings { lang: self.lang, radial: self.radial });
    }

    /// The overlay window needs a see-through background; every panel of
    /// the main window paints its own fill.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}

// ---------------------------------------------------------------- chrome --

impl App {
    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            theme::brand_glyph(ui);
            ui.add_space(2.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("KB1K").font(theme::semibold(20.0)).color(p.foreground));
                ui.label(RichText::new("Configurator").size(12.0).color(p.muted));
            });
        });
        ui.add_space(24.0);

        let ready = self.state().is_some();
        ui.spacing_mut().item_spacing.y = 4.0;
        for (tab, en, th) in [
            (Tab::Keys, "Keys", "ปุ่ม"),
            (Tab::Lighting, "Lighting", "ไฟ"),
            (Tab::Texts, "Texts & passwords", "ข้อความและรหัสผ่าน"),
            (Tab::Device, "Device", "อุปกรณ์"),
            (Tab::Radial, "Radial menu", "เมนูวงกลม"),
        ] {
            let enabled = ready || tab == Tab::Radial;
            if theme::nav_item(ui, self.tab == tab, self.lang.pick(en, th), enabled).clicked() {
                self.tab = tab;
                self.capture = None;
            }
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let mut lang = self.lang;
            if theme::segmented(ui, &mut lang, &[(Lang::En, "English".into()), (Lang::Th, "ไทย".into())]) {
                self.lang = lang;
            }
            ui.add_space(10.0);
            let (dot, title, detail) = match &self.conn {
                Conn::Ready { state, .. } => (
                    p.success,
                    state.name.clone(),
                    format!("{} · firmware {}", self.t("Connected", "เชื่อมต่อแล้ว"), state.meta.version),
                ),
                Conn::Loading(_) => (p.primary, "FiiO KB1K".into(), self.t("Reading device…", "กำลังอ่านอุปกรณ์…").into()),
                Conn::Searching { .. } => (p.input_hover, "FiiO KB1K".into(), self.t("Not connected", "ยังไม่ได้เชื่อมต่อ").into()),
            };
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(RichText::new(detail).size(12.0).color(p.muted));
            });
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.0, dot);
                ui.label(RichText::new(title).size(13.0).color(p.foreground));
            });
        });
    }

    fn save_bar(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui);
        ui.horizontal(|ui| {
            let recent = self.status.as_ref().filter(|(_, _, at)| at.elapsed() < Duration::from_secs(6));
            let (text, color, dot) = match recent {
                Some((msg, true, _)) => (msg.clone(), p.error, None),
                Some((msg, false, _)) => (msg.clone(), p.muted, None),
                None if self.unsaved => (
                    self.t("Unsaved changes — active now, lost when unplugged", "ยังไม่ได้บันทึก — มีผลแล้ว แต่จะหายเมื่อถอดสาย").into(),
                    p.muted,
                    Some(p.primary),
                ),
                None => (self.t("All changes saved to the device", "บันทึกลงอุปกรณ์ครบแล้ว").into(), p.muted, None),
            };
            if recent.is_some() {
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            }
            if let Some(dot) = dot {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                ui.painter().circle_filled(rect.center(), 3.0, dot);
            }
            ui.label(RichText::new(text).size(13.0).color(color));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::primary_button(ui, self.t("Save to device", "บันทึกลงอุปกรณ์"), self.unsaved)
                    .on_hover_text(self.t(
                        "Changes apply instantly; saving keeps them after unplugging.",
                        "การแก้ไขมีผลทันที แต่ต้องบันทึกเพื่อให้คงอยู่หลังถอดสาย",
                    ))
                    .clicked()
                {
                    self.save();
                }
                if theme::ghost_button(ui, self.t("Reload", "โหลดใหม่"))
                    .on_hover_text(self.t("Read the current settings from the device", "อ่านค่าปัจจุบันจากอุปกรณ์"))
                    .clicked()
                {
                    self.reload();
                }
                if theme::outline_button(ui, self.t("Export…", "ส่งออก…")).clicked() {
                    self.export_profile();
                }
                if theme::outline_button(ui, self.t("Import…", "นำเข้า…")).clicked() {
                    self.import_profile();
                }
            });
        });
    }

    fn waiting_screen(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui);
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.32);
            if matches!(self.conn, Conn::Loading(_)) {
                ui.spinner();
                ui.label(RichText::new(self.t("Reading settings from the device…", "กำลังอ่านค่าจากอุปกรณ์…")).color(p.muted));
                return;
            }
            ui.heading(self.t("Plug in your FiiO KB1K", "เสียบสาย FiiO KB1K"));
            theme::hint(ui, self.t(
                "Connect it with a USB cable. It will be detected automatically.",
                "เชื่อมต่อด้วยสาย USB ระบบจะตรวจพบอัตโนมัติ",
            ));
            if let Conn::Searching { error: Some(e), .. } = &self.conn {
                ui.add_space(8.0);
                ui.label(RichText::new(e).size(13.0).color(p.error));
            }
        });
    }

    fn close_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let mut choice = None;
        egui::Modal::new(egui::Id::unique("confirm_close")).show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.label(RichText::new(lang.pick("Unsaved changes", "มีการแก้ไขที่ยังไม่บันทึก")).font(theme::semibold(18.0)));
            theme::hint(ui, lang.pick(
                "Your changes are active now but will be lost when the device is unplugged.",
                "การแก้ไขมีผลอยู่ตอนนี้ แต่จะหายไปเมื่อถอดสายอุปกรณ์",
            ));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if theme::primary_button(ui, lang.pick("Save and close", "บันทึกแล้วปิด"), true).clicked() {
                    choice = Some(true);
                }
                if theme::outline_button(ui, lang.pick("Close without saving", "ปิดโดยไม่บันทึก")).clicked() {
                    choice = Some(false);
                }
                if theme::ghost_button(ui, lang.pick("Cancel", "ยกเลิก")).clicked() {
                    self.confirm_close = false;
                    self.quitting = false;
                }
            });
        });
        if let Some(save) = choice {
            if save {
                self.save();
            }
            self.confirm_close = false;
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn page_header(&self, ui: &mut egui::Ui, title: &str, hint: &str) {
        ui.heading(title);
        theme::hint(ui, hint);
        ui.add_space(16.0);
    }
}

// ---------------------------------------------------------------- layout --

/// The push switch inside the knob.
fn knob_press_id(keys: &[Key]) -> Option<u8> {
    let knob = knob_bounds(keys)?;
    keys.iter().find(|k| k.key_type == 0 && knob.contains_rect(key_rect(k))).map(|k| k.id)
}

fn knob_bounds(keys: &[Key]) -> Option<Rect> {
    keys.iter()
        .filter(|k| k.key_type != 0)
        .map(key_rect)
        .reduce(|a, b| a.union(b))
}

fn key_rect(k: &Key) -> Rect {
    Rect::from_min_size(Pos2::new(k.x as f32, k.y as f32), Vec2::new(k.width as f32, k.height as f32))
}

/// Friendly key names: buttons numbered left to right, knob parts by role.
pub fn key_name(keys: &[Key], id: u8, lang: Lang) -> String {
    let Some(key) = keys.iter().find(|k| k.id == id) else { return format!("#{id}") };
    let knob = knob_bounds(keys);
    let in_knob = |k: &Key| knob.is_some_and(|r| r.contains_rect(key_rect(k)));
    match key.key_type {
        1 => lang.pick("Knob ↻ clockwise", "ลูกบิด ↻ หมุนตามเข็ม").into(),
        2 => lang.pick("Knob ↺ counter-clockwise", "ลูกบิด ↺ หมุนทวนเข็ม").into(),
        _ if in_knob(key) => lang.pick("Knob press", "กดลูกบิด").into(),
        _ => {
            let mut buttons: Vec<&Key> = keys.iter().filter(|k| k.key_type == 0 && !in_knob(k)).collect();
            buttons.sort_by_key(|k| (k.x, k.y));
            let n = buttons.iter().position(|k| k.id == id).unwrap_or(0) + 1;
            format!("{} {n}", lang.pick("Key", "ปุ่ม"))
        }
    }
}

impl App {
    /// Draws the pad from the geometry the device reports and returns the
    /// clicked key id.
    fn pad_view(&self, ui: &mut egui::Ui, label: impl Fn(&Key) -> (String, Option<Color32>)) -> Option<u8> {
        let keys = &self.state()?.keys;
        let bounds = keys.iter().map(key_rect).reduce(|a, b| a.union(b))?.expand(250.0);
        let width = ui.available_width().min(640.0);
        let scale = width / bounds.width();
        let (resp, painter) = ui.allocate_painter(Vec2::new(width, bounds.height() * scale), Sense::click());
        let to_screen = |p: Pos2| resp.rect.min + (p - bounds.min) * scale;
        let pal = theme::palette(ui);
        painter.rect_filled(resp.rect, theme::KEY_RADIUS, pal.surface_subtle);

        let knob = knob_bounds(keys).map(|r| Rect::from_min_max(to_screen(r.min), to_screen(r.max)));
        let pointer = resp
            .clicked()
            .then(|| ui.input(|i| i.pointer.interact_pos()))
            .flatten();
        // Draw knob halves first so the press area sits on top.
        let mut order: Vec<&Key> = keys.iter().collect();
        order.sort_by_key(|k| k.key_type == 0);
        let screen_rect = |k: &Key| {
            Rect::from_min_max(
                to_screen(Pos2::new(k.x as f32, k.y as f32)),
                to_screen(Pos2::new((k.x + k.width as i32) as f32, (k.y + k.height as i32) as f32)),
            )
        };
        let hits = |k: &Key, pt: Pos2| {
            let r = screen_rect(k);
            match knob {
                Some(kr) if k.key_type != 0 => {
                    let c = kr.center();
                    pt.distance(c) <= kr.width().min(kr.height()) / 2.0 && (pt.x < c.x) == (r.center().x < c.x)
                }
                Some(kr) if kr.contains_rect(r) => pt.distance(r.center()) <= r.width().min(r.height()) / 2.0,
                _ => r.contains(pt),
            }
        };
        let hovered_id = resp
            .hover_pos()
            .and_then(|pt| order.iter().rev().find(|k| hits(k, pt)).map(|k| k.id));
        if hovered_id.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        for k in order.iter().copied() {
            let r = screen_rect(k);
            let selected = k.id == self.selected;
            let (mut text, led) = label(k);
            match k.key_type {
                1 => text = format!("↻\n{text}"),
                2 => text = format!("↺\n{text}"),
                _ => {}
            }
            let inside_knob = k.key_type == 0 && knob.is_some_and(|kr| kr.contains_rect(r));
            let hovered = hovered_id == Some(k.id);
            let fill = if selected {
                pal.accent_soft
            } else if hovered && ui.visuals().dark_mode {
                pal.hover
            } else {
                pal.surface
            };
            let stroke = if selected {
                Stroke::new(1.5, pal.accent_border)
            } else if hovered {
                Stroke::new(1.0, pal.input_hover)
            } else {
                Stroke::new(1.0, pal.border)
            };
            let text_color = if selected { pal.accent } else { pal.text_secondary };
            if !inside_knob && k.key_type == 0 {
                ui.painter().add(egui::Shadow { offset: [0, 1], blur: 3, spread: 0, color: pal.shadow }.as_shape(r, theme::KEY_RADIUS));
            }

            let mut text_pos = r.center();
            if k.key_type != 0 {
                let kr = knob.unwrap();
                let c = kr.center();
                let radius = kr.width().min(kr.height()) / 2.0;
                let left = r.center().x < c.x;
                let pts: Vec<Pos2> = (0..=32)
                    .map(|i| {
                        let a = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 32.0;
                        let a = if left { a } else { a + std::f32::consts::PI };
                        c + Vec2::angled(a) * radius
                    })
                    .collect();
                painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
                text_pos = c + Vec2::new(if left { -radius * 0.6 } else { radius * 0.6 }, 0.0);
            } else if inside_knob {
                let radius = r.width().min(r.height()) / 2.0;
                painter.circle(r.center(), radius, fill, stroke);
            } else {
                painter.rect(r, theme::KEY_RADIUS, fill, stroke, StrokeKind::Inside);
            }
            if let Some(c) = led {
                painter.circle_filled(Pos2::new(r.center().x, r.top() + 12.0), 4.5, c);
            }
            let wrap = match (k.key_type, knob) {
                (1 | 2, Some(kr)) => kr.width() * 0.3,
                _ => r.width() - 16.0,
            };
            let font = if selected { theme::semibold(13.0) } else { FontId::proportional(13.0) };
            let galley = painter.layout(text, font, text_color, wrap.max(30.0));
            painter.galley(text_pos - galley.size() / 2.0, galley, text_color);
        }
        pointer.and_then(|pt| order.iter().rev().find(|k| hits(k, pt)).map(|k| k.id))
    }
}

// ------------------------------------------------------------------ keys --

impl App {
    fn keys_tab(&mut self, ui: &mut egui::Ui) {
        self.page_header(
            ui,
            self.t("Keys", "ปุ่ม"),
            self.t("Pick a key or a knob half, then choose what it does.", "เลือกปุ่มหรือด้านของลูกบิด แล้วกำหนดการทำงาน"),
        );
        let lang = self.lang;
        // Only the base layer is used; Fn layers are left untouched on the device.
        let layer = 0;
        let radial = self.radial;
        let clicked = theme::card(ui, |ui| {
            self.pad_view(ui, |k| {
                let f = &k.functions[layer];
                let text = if radial.enabled && radial.is_trigger(f) {
                    lang.pick("◎ Radial menu", "◎ เมนูวงกลม").to_string()
                } else {
                    keymap::describe(f, lang)
                };
                (text, None)
            })
        });
        if let Some(id) = clicked {
            self.selected = id;
            self.capture = None;
        }
        ui.add_space(16.0);

        let Some(state) = self.state() else { return };
        let Some(key) = state.keys.iter().find(|k| k.id == self.selected) else { return };
        let title = key_name(&state.keys, key.id, lang);
        let current = key.functions[layer];
        let texts: Vec<String> = state.texts.iter().map(|t| t.content.clone()).collect();
        let pwd_count = state.passwords.len();

        let mut f = current;
        theme::card(ui, |ui| {
            editor_title(ui, &title, "");
            self.function_editor(ui, &mut f, &texts, pwd_count);
        });
        if f != current {
            self.set_function(self.selected, layer, f);
        }
    }

    fn function_editor(&mut self, ui: &mut egui::Ui, f: &mut KeyFunction, texts: &[String], pwd_count: usize) {
        let lang = self.lang;
        let kind = ActionKind::of(f);
        egui::Grid::new("fn_editor").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label(self.t("Action", "การทำงาน"));
            egui::ComboBox::from_id_salt("action_kind")
                .width(240.0)
                .selected_text(kind.label(lang))
                .show_ui(ui, |ui| {
                    for k in ActionKind::ALL {
                        let hidden = matches!(k, ActionKind::Advanced | ActionKind::FnHold | ActionKind::FnSwitch);
                        if hidden && k != kind {
                            continue;
                        }
                        if ui.selectable_label(k == kind, k.label(lang)).clicked() && k != kind {
                            *f = k.default_function();
                            self.capture = None;
                        }
                    }
                });
            ui.end_row();

            match kind {
                ActionKind::None => {}
                ActionKind::Keys => {
                    if f.mode == keymap::mode::DEFAULT {
                        f.mode = keymap::mode::KEYBOARD;
                    }
                    ui.label(self.t("Modifiers", "ปุ่มกำกับ"));
                    modifier_checkboxes(ui, &mut f.values[0]);
                    ui.end_row();
                    for i in 1..4 {
                        ui.label(format!("{} {i}", self.t("Key", "ปุ่ม")));
                        hid_key_combo(ui, ("key", i), &mut f.values[i], lang);
                        ui.end_row();
                    }
                    ui.label("");
                    self.capture_button(ui, CaptureTarget::Shortcut, f);
                    ui.end_row();
                }
                ActionKind::TapHold => {
                    for (target, idx, en, th) in [
                        (CaptureTarget::Tap, 0, "Tap", "กดสั้น"),
                        (CaptureTarget::Hold, 2, "Hold", "กดค้าง"),
                    ] {
                        ui.label(lang.pick(en, th));
                        ui.vertical(|ui| {
                            modifier_checkboxes(ui, &mut f.values[idx]);
                            ui.horizontal(|ui| {
                                hid_key_combo(ui, ("th", idx), &mut f.values[idx + 1], lang);
                                self.capture_button(ui, target, f);
                            });
                        });
                        ui.end_row();
                    }
                }
                ActionKind::Media => {
                    ui.label(self.t("Function", "ฟังก์ชัน"));
                    egui::ComboBox::from_id_salt("media")
                        .width(240.0)
                        .selected_text(keymap::media_name(f.values[0], lang))
                        .show_ui(ui, |ui| {
                            for (code, en, th) in keymap::MEDIA {
                                ui.selectable_value(&mut f.values[0], *code, lang.pick(en, th));
                            }
                        });
                    ui.end_row();
                }
                ActionKind::Mouse => {
                    ui.label(self.t("Buttons", "ปุ่มเมาส์"));
                    ui.horizontal_wrapped(|ui| {
                        for (bit, en, th) in keymap::MOUSE_BUTTONS {
                            bit_checkbox(ui, &mut f.values[0], *bit, lang.pick(en, th));
                        }
                    });
                    ui.end_row();
                    for (i, en, th) in [(1, "Move X", "เลื่อนแกน X"), (2, "Move Y", "เลื่อนแกน Y"), (3, "Scroll", "ล้อเลื่อน")] {
                        ui.label(lang.pick(en, th));
                        let mut v = f.values[i] as i8 as i32;
                        if ui.add(egui::DragValue::new(&mut v).range(-127..=127)).changed() {
                            f.values[i] = v as i8 as u8;
                        }
                        ui.end_row();
                    }
                }
                ActionKind::Text => {
                    ui.label(self.t("Text slot", "ช่องข้อความ"));
                    slot_combo(ui, "text_slot", &mut f.values[0], texts.len(), |i| {
                        let t = texts.get(i).map(String::as_str).unwrap_or("");
                        let preview = if t.is_empty() { lang.pick("(empty)", "(ว่าง)").to_string() } else { t.to_string() };
                        format!("#{} {preview}", i + 1)
                    });
                    ui.end_row();
                    ui.label("");
                    let mut enter = f.values[1] != 0;
                    if ui.checkbox(&mut enter, self.t("Press Enter afterwards", "กด Enter ต่อท้าย")).changed() {
                        f.values[1] = enter as u8;
                    }
                    ui.end_row();
                    ui.label("");
                    if ui.link(self.t("Edit texts…", "แก้ไขข้อความ…")).clicked() {
                        self.tab = Tab::Texts;
                    }
                    ui.end_row();
                }
                ActionKind::Password => {
                    ui.label(self.t("Password slot", "ช่องรหัสผ่าน"));
                    slot_combo(ui, "pwd_slot", &mut f.values[0], pwd_count, |i| format!("#{}", i + 1));
                    ui.end_row();
                    ui.label(self.t("Then press", "จากนั้นกด"));
                    egui::ComboBox::from_id_salt("pwd_after")
                        .selected_text(if f.values[1] == 0 { lang.pick("Nothing", "ไม่กด").to_string() } else { keymap::hid_key_name(f.values[1]) })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut f.values[1], 0, lang.pick("Nothing", "ไม่กด"));
                            ui.selectable_value(&mut f.values[1], 0x28, "Enter");
                            ui.selectable_value(&mut f.values[1], 0x2B, "Tab");
                        });
                    ui.end_row();
                    ui.label(self.t("Typing delay", "หน่วงเวลาพิมพ์"));
                    ui.add(egui::DragValue::new(&mut f.values[2]).range(0..=255));
                    ui.end_row();
                    ui.label("");
                    if ui.link(self.t("Edit passwords…", "แก้ไขรหัสผ่าน…")).clicked() {
                        self.tab = Tab::Texts;
                    }
                    ui.end_row();
                }
                ActionKind::FnHold | ActionKind::FnSwitch => {
                    ui.label("");
                    ui.label(RichText::new(self.t(
                        "Fn layers are not used any more. Pick another action for this key.",
                        "ไม่ได้ใช้เลเยอร์ Fn แล้ว เลือกการทำงานอื่นให้ปุ่มนี้",
                    )).weak());
                    ui.end_row();
                }
                ActionKind::Advanced => {
                    ui.label(self.t("Mode code", "รหัสโหมด"));
                    ui.add(egui::DragValue::new(&mut f.mode));
                    ui.end_row();
                    ui.label(self.t("Values", "ค่า"));
                    ui.horizontal(|ui| {
                        for v in &mut f.values {
                            ui.add(egui::DragValue::new(v).hexadecimal(2, false, true));
                        }
                    });
                    ui.end_row();
                }
            }
        });
        if kind == ActionKind::Advanced {
            ui.label(RichText::new(self.t(
                "This action was set with the web configurator (e.g. a script). It is kept as-is.",
                "การทำงานนี้ถูกตั้งจากเว็บ (เช่น สคริปต์) โปรแกรมจะคงค่าเดิมไว้",
            )).weak());
        }
        self.handle_capture(ui, f);
    }

    fn capture_button(&mut self, ui: &mut egui::Ui, target: CaptureTarget, _f: &KeyFunction) {
        let active = self.capture == Some(target);
        let text = if active { self.t("Press a key… (Esc to cancel)", "กดปุ่มที่ต้องการ… (Esc ยกเลิก)") } else { self.t("⌨ Record", "⌨ บันทึกจากคีย์บอร์ด") };
        if ui.selectable_label(active, text).clicked() {
            self.capture = if active { None } else { Some(target) };
        }
    }

    fn handle_capture(&mut self, ui: &mut egui::Ui, f: &mut KeyFunction) {
        let Some(target) = self.capture else { return };
        let pressed = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, mods)) = pressed else { return };
        if key == egui::Key::Escape && mods.is_none() {
            self.capture = None;
            return;
        }
        let Some(code) = keymap::egui_key_to_hid(key) else { return };
        let bits = keymap::modifiers_to_bits(mods);
        match target {
            CaptureTarget::Shortcut => {
                f.mode = keymap::mode::KEYBOARD;
                f.values = [bits, code, 0, 0];
            }
            CaptureTarget::Tap => f.values[..2].copy_from_slice(&[bits, code]),
            CaptureTarget::Hold => f.values[2..].copy_from_slice(&[bits, code]),
        }
        self.capture = None;
    }
}

/// Card heading: item name plus a muted context label on the right.
fn editor_title(ui: &mut egui::Ui, title: &str, context: &str) {
    let p = theme::palette(ui);
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(theme::semibold(17.0)).color(p.foreground));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(context).size(12.5).color(p.muted));
        });
    });
    ui.add_space(8.0);
}

fn bit_checkbox(ui: &mut egui::Ui, bits: &mut u8, bit: u8, label: &str) {
    let mut on = *bits & bit != 0;
    if ui.checkbox(&mut on, label).changed() {
        *bits ^= bit;
    }
}

fn modifier_checkboxes(ui: &mut egui::Ui, bits: &mut u8) {
    ui.horizontal_wrapped(|ui| {
        for (bit, name) in &keymap::MODIFIERS[..4] {
            bit_checkbox(ui, bits, *bit, name);
        }
        ui.menu_button("…", |ui| {
            for (bit, name) in &keymap::MODIFIERS[4..] {
                bit_checkbox(ui, bits, *bit, name);
            }
        });
    });
}

fn hid_key_combo(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, code: &mut u8, lang: Lang) {
    let text = if *code == 0 { lang.pick("None", "ไม่มี").to_string() } else { keymap::hid_key_name(*code) };
    egui::ComboBox::from_id_salt(id).width(160.0).selected_text(text).height(320.0).show_ui(ui, |ui| {
        ui.selectable_value(code, 0, lang.pick("None", "ไม่มี"));
        for (c, name) in keymap::HID_KEYS {
            ui.selectable_value(code, *c, *name);
        }
    });
}

fn slot_combo(ui: &mut egui::Ui, id: &str, value: &mut u8, count: usize, name: impl Fn(usize) -> String) {
    egui::ComboBox::from_id_salt(id).width(240.0).selected_text(name(*value as usize)).height(320.0).show_ui(ui, |ui| {
        for i in 0..count.min(256) {
            ui.selectable_value(value, i as u8, name(i));
        }
    });
}

// -------------------------------------------------------------- lighting --

impl App {
    fn lighting_tab(&mut self, ui: &mut egui::Ui) {
        self.page_header(
            ui,
            self.t("Lighting", "ไฟ"),
            self.t("Each key has its own light.", "แต่ละปุ่มมีไฟของตัวเอง"),
        );
        let Some(lights) = self.state().map(|s| s.lights.clone()) else { return };
        if lights.is_empty() {
            theme::hint(ui, self.t("This device has no configurable lighting.", "อุปกรณ์นี้ไม่มีไฟที่ปรับได้"));
            return;
        }
        let lang = self.lang;
        let layer = 0;
        let clicked = theme::card(ui, |ui| {
            self.pad_view(ui, |k| match lights.iter().find(|l| l.id == k.id) {
                Some(l) => {
                    let s = &l.steps[layer];
                    let fixed = s.values[0] == 0 && s.action != 1;
                    let color = fixed.then(|| Color32::from_rgb(s.values[3], s.values[4], s.values[5]));
                    (keymap::pick_name(keymap::LIGHT_EFFECTS, s.action, lang), color)
                }
                None => (String::new(), None),
            })
        });
        if let Some(id) = clicked {
            self.selected = id;
        }
        ui.add_space(16.0);

        let Some(state) = self.state() else { return };
        let Some(light) = state.lights.iter().find(|l| l.id == self.selected) else {
            theme::hint(ui, self.t("This key has no light. Pick another one.", "ปุ่มนี้ไม่มีไฟ เลือกปุ่มอื่น"));
            return;
        };
        let (id, current) = (light.id, light.steps[layer].clone());
        let title = format!("{} — {}", self.t("Light", "ไฟ"), key_name(&state.keys, id, lang));
        let mut s = current.clone();
        theme::card(ui, |ui| {
            editor_title(ui, &title, "");
            light_editor(ui, &mut s, lang);
        });
        if s != current {
            self.set_light_step(id, layer, s);
        }
    }
}

fn table_combo(ui: &mut egui::Ui, id: &str, value: &mut u8, table: &[(u8, &'static str, &'static str)], lang: Lang) {
    egui::ComboBox::from_id_salt(id)
        .width(220.0)
        .selected_text(keymap::pick_name(table, *value, lang))
        .show_ui(ui, |ui| {
            for (code, en, th) in table {
                ui.selectable_value(value, *code, lang.pick(en, th));
            }
        });
}

fn light_editor(ui: &mut egui::Ui, s: &mut LightStep, lang: Lang) {
    // values: [color mode, speed, event | lock, r, g, b, keep on, keep off, color table]
    let indicator = s.action == 1;
    let animated = !matches!(s.action, 0 | 1);
    egui::Grid::new("light_editor").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label(lang.pick("Effect", "เอฟเฟกต์"));
        table_combo(ui, "effect", &mut s.action, keymap::LIGHT_EFFECTS, lang);
        ui.end_row();

        if indicator {
            ui.label(lang.pick("Shows", "แสดงสถานะ"));
            egui::ComboBox::from_id_salt("lock")
                .selected_text(keymap::LOCK_INDICATORS.iter().find(|l| l.0 == s.values[2]).map_or("—", |l| l.1))
                .show_ui(ui, |ui| {
                    for (code, name) in keymap::LOCK_INDICATORS {
                        ui.selectable_value(&mut s.values[2], *code, *name);
                    }
                });
            ui.end_row();
        }

        ui.label(lang.pick("Color", "สี"));
        table_combo(ui, "color_mode", &mut s.values[0], keymap::LIGHT_COLOR_MODES, lang);
        ui.end_row();

        match s.values[0] {
            0 => {
                ui.label("");
                let mut rgb = [s.values[3], s.values[4], s.values[5]];
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    s.values[3..6].copy_from_slice(&rgb);
                }
                ui.end_row();
            }
            16 | 32 => {
                ui.label(lang.pick("Color table", "ตารางสี"));
                ui.add(egui::DragValue::new(&mut s.values[8]).range(0..=5));
                ui.end_row();
            }
            _ => {}
        }

        if animated {
            ui.label(lang.pick("Speed", "ความเร็ว"));
            table_combo(ui, "speed", &mut s.values[1], keymap::LIGHT_SPEEDS, lang);
            ui.end_row();
            ui.label(lang.pick("Stay on", "ค้างไว้ (สว่าง)"));
            ui.add(egui::DragValue::new(&mut s.values[6]).range(0..=255));
            ui.end_row();
            if matches!(s.action, 2 | 8) {
                ui.label(lang.pick("Stay off", "ค้างไว้ (ดับ)"));
                ui.add(egui::DragValue::new(&mut s.values[7]).range(0..=255));
                ui.end_row();
            }
        }
        if !indicator {
            ui.label(lang.pick("When", "ทำงานเมื่อ"));
            table_combo(ui, "event", &mut s.values[2], keymap::LIGHT_EVENTS, lang);
            ui.end_row();
        }
    });
}

// ----------------------------------------------------------------- texts --

impl App {
    fn texts_tab(&mut self, ui: &mut egui::Ui) {
        let Some(state) = self.state() else { return };
        let (texts, pwds) = (state.texts.clone(), state.passwords.clone());
        let lang = self.lang;

        self.page_header(
            ui,
            self.t("Texts & passwords", "ข้อความและรหัสผ่าน"),
            self.t("Changes are sent when you leave a field.", "ระบบจะส่งค่าลงอุปกรณ์เมื่อออกจากช่องที่แก้ไข"),
        );
        let mut text_writes = Vec::new();
        theme::card(ui, |ui| {
            editor_title(ui, self.t("Texts", "ข้อความ"), self.t("“Type text” action", "ใช้กับ “พิมพ์ข้อความ”"));
            theme::hint(ui, self.t(
                "Up to 28 characters each. Thai and emoji are supported.",
                "ช่องละไม่เกิน 28 ตัวอักษร รองรับภาษาไทย",
            ));
            ui.add_space(8.0);
            slot_grid(ui, "texts", texts.len(), 8, |i| !texts[i].content.is_empty(), |ui, i| {
                let draft = &mut self.text_drafts[i];
                let resp = ui.add(text_input(draft).char_limit(protocol::MAX_TEXT_LEN));
                if resp.lost_focus() && *draft != texts[i].content {
                    text_writes.push(protocol::Text { id: texts[i].id, content: draft.clone() });
                }
            });
        });
        for t in text_writes {
            let ok = self.with_device(|dev, state| {
                dev.write_text(&t)?;
                if let Some(slot) = state.texts.iter_mut().find(|x| x.id == t.id) {
                    *slot = t.clone();
                }
                Ok(())
            });
            self.unsaved |= ok.is_some();
        }

        if pwds.is_empty() {
            return;
        }
        ui.add_space(16.0);
        let mut pwd_writes = Vec::new();
        let show = self.show_passwords;
        let mut toggle = false;
        theme::card(ui, |ui| {
            let p = theme::palette(ui);
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.t("Passwords", "รหัสผ่าน")).font(theme::semibold(17.0)).color(p.foreground));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if show { lang.pick("Hide", "ซ่อน") } else { lang.pick("Show", "แสดง") };
                    toggle = theme::ghost_button(ui, label).clicked();
                });
            });
            theme::hint(ui, self.t(
                "Stored on the keypad in plain form. ASCII only. Never included in exported profiles.",
                "เก็บไว้ในอุปกรณ์แบบไม่เข้ารหัส ใช้ได้เฉพาะอักษรภาษาอังกฤษ/ตัวเลข และจะไม่ถูกส่งออกในไฟล์โปรไฟล์",
            ));
            ui.add_space(8.0);
            slot_grid(ui, "pwds", pwds.len(), 4, |i| !pwds[i].content.is_empty(), |ui, i| {
                let draft = &mut self.pwd_drafts[i];
                let resp = ui.add(text_input(draft).password(!show).char_limit(pwds[i].max));
                if resp.changed() {
                    draft.retain(|c| c.is_ascii() && !c.is_ascii_control());
                }
                if resp.lost_focus() && *draft != pwds[i].content {
                    pwd_writes.push(protocol::Password { content: draft.clone(), ..pwds[i].clone() });
                }
            });
        });
        self.show_passwords ^= toggle;
        for p in pwd_writes {
            let ok = self.with_device(|dev, state| {
                dev.write_password(&p)?;
                if let Some(slot) = state.passwords.iter_mut().find(|x| x.id == p.id) {
                    *slot = p.clone();
                }
                Ok(())
            });
            self.unsaved |= ok.is_some();
        }
    }

    // -------------------------------------------------------------- device --

    fn device_tab(&mut self, ui: &mut egui::Ui) {
        let Some(state) = self.state() else { return };
        let (version, serial, debounce) = (
            state.meta.version,
            match &self.conn {
                Conn::Ready { dev, .. } => dev.info.serial.clone(),
                _ => String::new(),
            },
            state.options.as_ref().and_then(|o| o.get(4).copied()),
        );
        let current_name = state.name.clone();
        self.page_header(
            ui,
            self.t("Device", "อุปกรณ์"),
            self.t("Name and behaviour of the keypad itself.", "ชื่อและการทำงานของตัวอุปกรณ์"),
        );
        theme::card(ui, |ui| {
            setting_row(ui, self.t("Device name", "ชื่ออุปกรณ์"), self.t("Up to 15 characters.", "ไม่เกิน 15 ตัวอักษร"), |ui| {
                let changed = self.name_draft != current_name && !self.name_draft.trim().is_empty();
                if theme::primary_button(ui, self.t("Apply", "ใช้ชื่อนี้"), changed).clicked() {
                    let name = self.name_draft.trim().to_string();
                    let ok = self.with_device(|dev, state| {
                        dev.write_device_name(&name)?;
                        state.name = name.clone();
                        Ok(())
                    });
                    self.unsaved |= ok.is_some();
                }
                ui.add(text_input(&mut self.name_draft).char_limit(protocol::MAX_NAME_LEN).desired_width(200.0));
            });

            if let Some(mut ms) = debounce {
                row_divider(ui);
                setting_row(
                    ui,
                    self.t("Debounce time", "เวลากันปุ่มเด้ง"),
                    self.t("Raise it if a key sometimes registers twice.", "เพิ่มค่านี้ถ้าปุ่มบางครั้งกดติดสองครั้ง"),
                    |ui| {
                        if ui.add(egui::DragValue::new(&mut ms).range(1..=50).suffix(" ms")).changed() {
                            let ok = self.with_device(|dev, state| {
                                let Some(opts) = state.options.as_mut() else { return Ok(()) };
                                let mut updated = opts.clone();
                                updated[4] = ms;
                                dev.write_options(&updated)?;
                                *opts = updated;
                                Ok(())
                            });
                            self.unsaved |= ok.is_some();
                        }
                    },
                );
            }

            row_divider(ui);
            setting_row(ui, self.t("Firmware", "เฟิร์มแวร์"), "", |ui| {
                ui.label(RichText::new(version.to_string()).monospace());
            });
            row_divider(ui);
            setting_row(ui, self.t("Serial number", "หมายเลขซีเรียล"), "", |ui| {
                ui.label(RichText::new(serial).monospace());
            });
        });
        ui.add_space(16.0);
        theme::hint(ui, self.t(
            "Unofficial tool. It speaks the same USB protocol as the FiiO web configurator.",
            "โปรแกรมนี้ไม่ใช่ของ FiiO อย่างเป็นทางการ แต่ใช้โปรโตคอล USB เดียวกับเว็บของ FiiO",
        ));
    }
}

/// Single-line input in the bordered style of `.input`.
fn text_input(text: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(14, 8))
}

/// Numbered slot rows. Shows `min` rows, every filled slot, and one empty
/// slot after the last filled one.
fn slot_grid(
    ui: &mut egui::Ui,
    id: &str,
    count: usize,
    min: usize,
    filled: impl Fn(usize) -> bool,
    mut row: impl FnMut(&mut egui::Ui, usize),
) {
    let p = theme::palette(ui);
    egui::Grid::new(id).num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        for i in 0..count {
            if i >= min && !filled(i) && !filled(i - 1) {
                continue;
            }
            ui.label(RichText::new(format!("{:>2}", i + 1)).monospace().color(p.muted));
            row(ui, i);
            ui.end_row();
        }
    });
}

/// Title and hint on the left, control on the right (`.setting-row`).
fn setting_row(ui: &mut egui::Ui, title: &str, hint: &str, control: impl FnOnce(&mut egui::Ui)) {
    let p = theme::palette(ui);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(title).size(15.0).color(p.foreground));
            if !hint.is_empty() {
                ui.label(RichText::new(hint).size(13.0).color(p.muted));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
    });
}

fn row_divider(ui: &mut egui::Ui) {
    let p = theme::palette(ui);
    ui.add_space(8.0);
    let y = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, p.border));
    ui.add_space(8.0);
}

// ---------------------------------------------------------------- radial --

const ACTION_KINDS: [(&str, &str); 5] = [
    ("Submenu", "เมนูย่อย"),
    ("Open app, file or link", "เปิดแอป ไฟล์ หรือลิงก์"),
    ("Keyboard shortcut", "คีย์ลัด"),
    ("Type text", "พิมพ์ข้อความ"),
    ("Lock computer", "ล็อกเครื่อง"),
];

const NEW_SHORTCUT: (&str, &str) = ("New shortcut", "คีย์ลัดใหม่");

/// A shortcut being changed: edits go to `draft` until Save.
struct ShortcutEdit {
    path: Vec<usize>,
    draft: String,
    /// The next key press in the window becomes the shortcut.
    listening: bool,
}

impl ShortcutEdit {
    fn start(path: Vec<usize>, draft: String) -> Self {
        Self { path, draft, listening: true }
    }
}

/// A shortcut drawn as key caps, e.g. [Ctrl] + [Shift] + [C].
fn keycaps(ui: &mut egui::Ui, keys: &str, lang: Lang) {
    let p = theme::palette(ui);
    let vks = match radial::parse_keys(keys) {
        Ok(vks) => vks,
        Err(_) if keys.trim().is_empty() => {
            ui.label(RichText::new(lang.pick("Not set", "ยังไม่ได้ตั้ง")).size(13.0).color(p.muted));
            return;
        }
        Err(_) => {
            ui.label(RichText::new(keys).size(13.0).color(p.error));
            return;
        }
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (i, &vk) in vks.iter().enumerate() {
            if i > 0 {
                ui.label(RichText::new("+").size(12.0).color(p.muted));
            }
            egui::Frame::new()
                .fill(p.surface_subtle)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(8, 2))
                .show(ui, |ui| ui.label(RichText::new(radial::keys_label(&[vk])).size(13.0).color(p.foreground)));
        }
    });
}

/// The shortcut being edited: key caps, listening for a key press, or
/// picking modifiers and a key by hand.
fn shortcut_draft_editor(ui: &mut egui::Ui, e: &mut ShortcutEdit, lang: Lang) {
    let p = theme::palette(ui);
    let border = if e.listening { p.accent } else { p.border };
    egui::Frame::new()
        .fill(p.input_background)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                keycaps(ui, &e.draft, lang);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if e.listening {
                        ui.label(RichText::new(lang.pick("Press the shortcut now… (Esc to stop)", "กดคีย์ลัดบนคีย์บอร์ดได้เลย… (Esc หยุด)")).size(13.0).color(p.accent));
                    }
                });
            });
        });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let text = if e.listening { lang.pick("Stop recording", "หยุดบันทึก") } else { lang.pick("⌨ Record from keyboard", "⌨ บันทึกจากคีย์บอร์ด") };
        if ui.add(egui::Button::selectable(e.listening, text).corner_radius(theme::PILL)).clicked() {
            e.listening = !e.listening;
        }
    });
    if e.listening {
        return;
    }
    // Point-and-click for the usual "modifiers + one key".
    if let Some((mut mods, mut key)) = radial::split_keys(&e.draft) {
        ui.horizontal(|ui| {
            for (i, name) in radial::MODIFIERS.iter().enumerate() {
                if ui.add(egui::Button::selectable(mods[i], *name).corner_radius(theme::PILL)).clicked() {
                    mods[i] = !mods[i];
                }
            }
            ui.label("+");
            let text = key.map_or(lang.pick_owned("Key…", "ปุ่ม…"), |vk| radial::keys_label(&[vk]));
            egui::ComboBox::from_id_salt("radial_key").width(120.0).height(320.0).selected_text(text).show_ui(ui, |ui| {
                ui.selectable_value(&mut key, None, lang.pick("None", "ไม่มี"));
                for (vk, name) in radial::key_choices() {
                    ui.selectable_value(&mut key, Some(vk), name);
                }
            });
        });
        if radial::split_keys(&e.draft) != Some((mods, key)) {
            e.draft = radial::join_keys(mods, key);
        }
    }
    ui.add(text_input(&mut e.draft).hint_text("Ctrl+Shift+S"));
    match radial::parse_keys(&e.draft) {
        Err(err) if !e.draft.trim().is_empty() => {
            ui.label(RichText::new(err).size(13.0).color(p.error));
        }
        _ => theme::hint(ui, lang.pick(
            "Or type it joined with +: Ctrl, Shift, Alt, Win, A–Z, 0–9, F1–F24, Left, Enter, Tab, MediaPlayPause, VolumeUp…",
            "หรือพิมพ์เชื่อมด้วย + เช่น Ctrl, Shift, Alt, Win, A–Z, 0–9, F1–F24, Left, Enter, Tab, MediaPlayPause, VolumeUp…",
        )),
    }
}

/// The shortcut pressed in the app window this frame: `Some(None)` when Esc
/// cancels, `None` while nothing usable was pressed.
fn recorded_keys(ui: &egui::Ui) -> Option<Option<String>> {
    let (key, mods) = ui.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
            _ => None,
        })
    })?;
    if key == egui::Key::Escape && mods.is_none() {
        return Some(None);
    }
    let vk = radial::egui_key_code(key)?;
    // egui doesn't report the Windows key, so ask the system.
    let win = win::key_down(0x5B) || win::key_down(0x5C);
    Some(Some(radial::join_keys([mods.ctrl, mods.shift, mods.alt, win], Some(vk))))
}

fn action_kind(a: &radial::Action) -> usize {
    match a {
        radial::Action::Menu { .. } => 0,
        radial::Action::Open { .. } => 1,
        radial::Action::Keys { .. } => 2,
        radial::Action::Text { .. } => 3,
        radial::Action::Lock => 4,
    }
}

fn default_action(kind: usize) -> radial::Action {
    match kind {
        0 => radial::Action::Menu { items: Vec::new() },
        1 => radial::Action::Open { target: String::new(), args: String::new() },
        2 => radial::Action::Keys { keys: String::new() },
        3 => radial::Action::Text { text: String::new() },
        _ => radial::Action::Lock,
    }
}

impl App {
    /// Hook events, the overlay window and the tray, every frame.
    fn radial_frame(&mut self, ctx: &egui::Context) {
        let enabled = self.radial.enabled;
        win::set_trigger(if enabled { self.radial.vk() } else { 0 });
        win::set_tray(enabled, self.t("Open KB1K Configurator", "เปิด KB1K Configurator"), self.t("Quit", "ออก"));

        let now = ctx.input(|i| i.time);
        let mut run = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            match event {
                win::Event::ShowWindow => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                win::Event::Quit => {
                    self.quitting = true;
                    if self.unsaved {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        self.confirm_close = true;
                    } else {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                e if enabled => run.extend(self.overlay.handle(e, &self.menu, now)),
                _ => {}
            }
        }
        // Hotkeys report only the press; the release ends a press-hold-release.
        if self.overlay.trigger_held() && !win::key_down(self.radial.vk()) {
            run.extend(self.overlay.handle(win::Event::TriggerUp, &self.menu, now));
        }
        run.extend(self.overlay.show(ctx, &self.menu, self.lang));
        for node in run {
            if let Err(e) = node.action.run() {
                self.notify(format!("{}: {e}", node.label), true);
            }
        }
    }

    fn menu_changed(&mut self) {
        self.confirm_reset = false;
        if let Err(e) = self.menu.save() {
            self.notify(e.to_string(), true);
        }
    }

    fn radial_tab(&mut self, ui: &mut egui::Ui) {
        self.page_header(
            ui,
            self.t("Radial menu", "เมนูวงกลม"),
            self.t(
                "Press the knob to open a pie menu at the mouse pointer. Turn the knob or move the mouse to pick, press again to run it.",
                "กดลูกบิดเพื่อเปิดเมนูวงกลมที่ตำแหน่งเมาส์ หมุนลูกบิดหรือขยับเมาส์เพื่อเลือก แล้วกดอีกครั้งเพื่อสั่งงาน",
            ),
        );
        self.radial_settings_card(ui);
        ui.add_space(16.0);
        self.radial_editor_card(ui);
    }

    fn radial_settings_card(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        theme::card(ui, |ui| {
            setting_row(
                ui,
                self.t("Radial menu", "เมนูวงกลม"),
                self.t(
                    "Closing the window keeps it running in the tray so the knob still works.",
                    "เมื่อปิดหน้าต่าง โปรแกรมจะยังทำงานอยู่ที่ถาด (tray) เพื่อให้ลูกบิดใช้งานได้",
                ),
                |ui| {
                    let mut on = self.radial.enabled;
                    let options = [(true, lang.pick("On", "เปิด").to_string()), (false, lang.pick("Off", "ปิด").to_string())];
                    if theme::segmented(ui, &mut on, &options) {
                        self.radial.enabled = on;
                    }
                },
            );
            row_divider(ui);
            setting_row(
                ui,
                self.t("Trigger key", "ปุ่มเรียกเมนู"),
                self.t("The knob sends this key. No regular keyboard has it.", "ลูกบิดจะส่งปุ่มนี้ ซึ่งคีย์บอร์ดทั่วไปไม่มี"),
                |ui| {
                    egui::ComboBox::from_id_salt("trigger").width(90.0).selected_text(format!("F{}", self.radial.trigger)).show_ui(ui, |ui| {
                        for n in 13..=24u8 {
                            ui.selectable_value(&mut self.radial.trigger, n, format!("F{n}"));
                        }
                    });
                },
            );
            row_divider(ui);

            let knob = self.state().and_then(|s| Some((knob_press_id(&s.keys)?, s.keys.clone())));
            let (hint, action) = match &knob {
                None => (
                    self.t(
                        "Connect the KB1K to set up its knob. Any keyboard that can send the trigger key opens the menu too.",
                        "เสียบ KB1K เพื่อตั้งค่าลูกบิด หรือใช้คีย์บอร์ดที่ส่งปุ่มเรียกเมนูได้ก็เปิดเมนูได้เช่นกัน",
                    )
                    .to_string(),
                    None,
                ),
                Some((id, keys)) => {
                    let f = keys.iter().find(|k| k.id == *id).map(|k| k.functions[0]).unwrap_or_default();
                    if self.radial.is_trigger(&f) {
                        let msg = self.t(
                            "✓ Pressing the knob opens the menu (base layer). Turning it moves between items while it sends Volume up / down.",
                            "✓ กดลูกบิดแล้วเปิดเมนู (เลเยอร์หลัก) หมุนลูกบิดเพื่อเลื่อนรายการได้เมื่อลูกบิดตั้งเป็นเพิ่ม/ลดเสียง",
                        );
                        (msg.to_string(), None)
                    } else {
                        let now = keymap::describe(&f, lang);
                        (format!("{} {now}", self.t("Now it sends:", "ตอนนี้ส่ง:")), Some(*id))
                    }
                }
            };
            let mut assign = None;
            setting_row(ui, self.t("Knob press", "กดลูกบิด"), &hint, |ui| {
                if let Some(id) = action {
                    if theme::primary_button(ui, self.t("Use for radial menu", "ใช้เปิดเมนูวงกลม"), self.radial.enabled).clicked() {
                        assign = Some(id);
                    }
                }
            });
            if let Some(id) = assign {
                self.set_function(id, 0, self.radial.function());
                if self.unsaved {
                    let msg = self.t("Knob press set — press Save to device to keep it", "ตั้งค่าลูกบิดแล้ว — กดบันทึกลงอุปกรณ์เพื่อเก็บถาวร");
                    self.notify(msg, false);
                }
            }
        });
    }

    fn radial_editor_card(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        if let Some(e) = &self.menu_error {
            let p = theme::palette(ui);
            let msg = format!("{} {e}", self.t("Could not read the menu file, showing the default:", "อ่านไฟล์เมนูไม่ได้ จึงแสดงเมนูเริ่มต้น:"));
            ui.label(RichText::new(msg).size(13.0).color(p.error));
            ui.add_space(8.0);
        }
        theme::card(ui, |ui| {
            let crumbs = self.breadcrumb(&self.preview.path);
            editor_title(ui, self.t("Menu", "เมนู"), &crumbs);
            theme::hint(ui, self.t(
                "Click an item to edit it, double-click a submenu to open it, click the centre to go back.",
                "คลิกรายการเพื่อแก้ไข ดับเบิลคลิกเมนูย่อยเพื่อเปิด คลิกตรงกลางเพื่อย้อนกลับ",
            ));
            ui.add_space(8.0);
            self.menu_preview(ui);
            ui.add_space(8.0);

            let count = self.menu.level(&self.preview.path).len();
            let mut added = None;
            ui.horizontal(|ui| {
                let room = count < radial::MAX_ITEMS;
                if ui.add_enabled(room, egui::Button::new(self.t("+ Add item", "+ เพิ่มรายการ")).corner_radius(theme::PILL)).clicked() {
                    added = Some(radial::Node { label: lang.pick_owned("New item", "รายการใหม่"), icon: "star".into(), action: default_action(1) });
                }
                if ui.add_enabled(room, egui::Button::new(self.t("+ Add shortcut", "+ เพิ่มคีย์ลัด")).corner_radius(theme::PILL)).clicked() {
                    added = Some(radial::Node { label: lang.pick_owned(NEW_SHORTCUT.0, NEW_SHORTCUT.1), icon: "keyboard".into(), action: default_action(2) });
                }
                if ui.add_enabled(room, egui::Button::new(self.t("+ Add submenu", "+ เพิ่มเมนูย่อย")).corner_radius(theme::PILL)).clicked() {
                    added = Some(radial::Node { label: lang.pick_owned("New menu", "เมนูใหม่"), icon: "apps".into(), action: default_action(0) });
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let reset = if self.confirm_reset { self.t("Click again to reset", "คลิกอีกครั้งเพื่อรีเซ็ต") } else { self.t("Reset to default", "คืนค่าเริ่มต้น") };
                    if theme::ghost_button(ui, reset).clicked() {
                        if self.confirm_reset {
                            self.menu = MenuConfig::default_for(lang);
                            self.menu_error = None;
                            self.preview = Nav::default();
                            self.preview_selected = None;
                            self.menu_changed();
                        } else {
                            self.confirm_reset = true;
                        }
                    }
                    if theme::ghost_button(ui, self.t("Open file", "เปิดไฟล์"))
                        .on_hover_text(self.t("Edit the menu as JSON, then press Reload.", "แก้ไขเมนูเป็น JSON แล้วกดโหลดใหม่"))
                        .clicked()
                    {
                        if let Some(path) = MenuConfig::path() {
                            win::shell_open("notepad.exe", &format!("\"{}\"", path.display()));
                        }
                    }
                    if theme::ghost_button(ui, self.t("Reload", "โหลดใหม่")).clicked() {
                        (self.menu, self.menu_error) = MenuConfig::load(lang);
                        self.preview = Nav::default();
                        self.preview_selected = None;
                    }
                });
            });
            if let Some(node) = added {
                let path = self.preview.path.clone();
                if let Some(level) = self.menu.level_mut(&path) {
                    let at = match self.preview_selected {
                        Some(Target::Inner(i)) => i + 1,
                        _ => level.len(),
                    };
                    let record = matches!(node.action, radial::Action::Keys { .. });
                    level.insert(at, node);
                    self.preview_selected = Some(Target::Inner(at));
                    // A new shortcut starts out listening for its keys.
                    if record {
                        self.shortcut_edit = Some(ShortcutEdit::start([path.as_slice(), &[at]].concat(), String::new()));
                    }
                    self.menu_changed();
                }
            }
        });

        ui.add_space(16.0);
        self.menu_items_card(ui);

        if let Some(Target::Inner(i)) = self.preview_selected {
            let mut path = self.preview.path.clone();
            path.push(i);
            if self.menu.node(&path).is_some() {
                ui.add_space(16.0);
                self.item_editor(ui, &path);
            }
        }
    }

    /// The open menu level as a list, with edit and delete on every row.
    fn menu_items_card(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let level = self.preview.path.clone();
        let items = self.menu.level(&level).to_vec();
        let (mut select, mut edit_keys, mut open, mut delete) = (None, None, None, None);
        theme::card(ui, |ui| {
            let p = theme::palette(ui);
            editor_title(ui, self.t("Items in this menu", "รายการในเมนูนี้"), &self.breadcrumb(&level));
            if items.is_empty() {
                theme::hint(ui, self.t("Nothing here yet. Use + Add shortcut above.", "ยังไม่มีรายการ กด + เพิ่มคีย์ลัด ด้านบน"));
            }
            for (i, n) in items.iter().enumerate() {
                let path = [level.as_slice(), &[i]].concat();
                let selected = self.preview_selected == Some(Target::Inner(i));
                let fill = if selected { p.accent_soft } else { Color32::TRANSPARENT };
                egui::Frame::new().fill(fill).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let glyph = radial::icon_glyph(&n.icon).map(String::from).unwrap_or_default();
                        let icon = RichText::new(glyph).font(radial::icon_font(16.0)).color(p.text_secondary);
                        ui.add_sized([22.0, 22.0], egui::Label::new(icon));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let confirm = self.confirm_delete.as_deref() == Some(path.as_slice());
                            let text = RichText::new(if confirm { self.t("Confirm delete", "ยืนยันลบ") } else { self.t("Delete", "ลบ") }).color(p.error);
                            if ui.add(egui::Button::new(text).frame_when_inactive(false).corner_radius(theme::PILL)).clicked() {
                                delete = Some(i);
                            }
                            match &n.action {
                                radial::Action::Keys { .. } => {
                                    if theme::outline_button(ui, self.t("Edit shortcut", "แก้ไขคีย์ลัด")).clicked() {
                                        edit_keys = Some(i);
                                    }
                                }
                                radial::Action::Menu { .. } => {
                                    if theme::outline_button(ui, self.t("Open", "เปิด")).clicked() {
                                        open = Some(i);
                                    }
                                }
                                _ => {}
                            }
                            if theme::ghost_button(ui, self.t("Edit", "แก้ไข")).clicked() {
                                select = Some(i);
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                let name = egui::Label::new(RichText::new(&n.label).color(p.foreground)).sense(Sense::click()).truncate();
                                if ui.add(name).clicked() {
                                    select = Some(i);
                                }
                                ui.add_space(8.0);
                                match &n.action {
                                    radial::Action::Keys { keys } => keycaps(ui, keys, lang),
                                    other => {
                                        ui.add(egui::Label::new(RichText::new(other.detail(lang)).size(12.5).color(p.muted)).truncate());
                                    }
                                }
                            });
                        });
                    });
                });
            }
        });

        if let Some(i) = delete {
            let path = [level.as_slice(), &[i]].concat();
            if self.confirm_delete.as_deref() == Some(path.as_slice()) {
                if let Some(items) = self.menu.level_mut(&level) {
                    items.remove(i);
                }
                self.confirm_delete = None;
                self.preview_selected = None;
                self.shortcut_edit = None;
                self.menu_changed();
            } else {
                self.confirm_delete = Some(path);
            }
        } else if select.or(edit_keys).or(open).is_some() {
            self.confirm_delete = None;
        }
        if let Some(i) = select.or(edit_keys) {
            self.preview_selected = Some(Target::Inner(i));
        }
        if let Some(i) = edit_keys {
            if let Some(radial::Action::Keys { keys }) = items.get(i).map(|n| &n.action) {
                self.shortcut_edit = Some(ShortcutEdit::start([level.as_slice(), &[i]].concat(), keys.clone()));
            }
        }
        if let Some(i) = open {
            self.preview.path.push(i);
            self.preview.level_changed = Some((ui.input(|i| i.time), true));
            self.preview_selected = None;
        }
    }

    fn breadcrumb(&self, path: &[usize]) -> String {
        let mut parts = vec![self.t("Top", "หน้าแรก").to_string()];
        for depth in 1..=path.len() {
            if let Some(n) = self.menu.node(&path[..depth]) {
                parts.push(n.label.clone());
            }
        }
        parts.join(" › ")
    }

    fn menu_preview(&mut self, ui: &mut egui::Ui) {
        let g = radial::Geometry::default();
        let width = ui.available_width();
        let scale = (width / (2.0 * (g.extent() + 16.0))).min(1.0);
        let height = 2.0 * (g.extent() + 16.0) * scale;
        let (resp, painter) = ui.allocate_painter(Vec2::new(width, height), Sense::click());
        painter.rect_filled(resp.rect, theme::KEY_RADIUS, radial::colors::BACKDROP);
        let center = resp.rect.center();
        let items = self.menu.level(&self.preview.path);
        // Unlike the overlay, nothing is hovered outside the rings here.
        let hover = resp
            .hover_pos()
            .filter(|p| (*p - center).length() / scale <= g.extent())
            .and_then(|p| radial::hit_test(&g, items, (p - center) / scale, self.preview.highlight));
        self.preview.highlight = hover.or(self.preview_selected);
        if hover.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        let now = ui.input(|i| i.time);
        let view = radial::View {
            menu: &self.menu,
            nav: &self.preview,
            center,
            scale,
            open: 1.0,
            time: now,
            animate: win::animations_enabled(),
            lang: self.lang,
            selected: self.preview_selected,
            id: egui::Id::unique("preview"),
        };
        radial::paint(ui.ctx(), &painter, &view);

        let Some(target) = hover else { return };
        if resp.double_clicked() && matches!(target, Target::Inner(_)) {
            if self.preview.activate(&self.menu, Some(target), now) == radial::Outcome::Entered {
                self.preview_selected = None;
            }
        } else if resp.clicked() {
            match target {
                Target::Hub => {
                    self.preview.back(now);
                    self.preview_selected = self.preview.highlight;
                }
                Target::Inner(_) => self.preview_selected = Some(target),
                // A child in the outer ring: step into its menu and select it.
                Target::Outer(p, j) => {
                    self.preview.path.push(p);
                    self.preview.level_changed = Some((now, true));
                    self.preview_selected = Some(Target::Inner(j));
                }
            }
        }
    }

    fn item_editor(&mut self, ui: &mut egui::Ui, path: &[usize]) {
        let lang = self.lang;
        let Some(original) = self.menu.node(path).cloned() else { return };
        let mut node = original.clone();
        let (index, parent) = path.split_last().unwrap();
        let siblings = self.menu.level(parent).len();
        // -1 / 1 move, 0 delete.
        let mut op: Option<i32> = None;
        let mut test = false;
        // Editing another item's shortcut is dropped when this one is shown.
        let mut edit = self.shortcut_edit.take().filter(|e| e.path == path);
        let (mut start_edit, mut finish_edit) = (false, false);

        theme::card(ui, |ui| {
            let p = theme::palette(ui);
            editor_title(ui, self.t("Item", "รายการ"), &self.breadcrumb(path));
            egui::Grid::new("radial_item").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label(self.t("Name", "ชื่อ"));
                ui.vertical(|ui| {
                    ui.add(text_input(&mut node.label).char_limit(40));
                    if radial::label_truncated(ui.painter(), &self.menu, path, &node.label) {
                        theme::hint(ui, lang.pick(
                            "Too long for its wedge, so it's cut with “…”. The centre shows it in full on hover.",
                            "ชื่อยาวเกินช่อง จะถูกตัดเป็น “…” ชื่อเต็มจะแสดงที่วงกลางตรงกลางเมื่อชี้",
                        ));
                    }
                });
                ui.end_row();

                ui.label(self.t("Icon", "ไอคอน"));
                icon_picker(ui, &mut node.icon, lang);
                ui.end_row();

                ui.label(self.t("Action", "การทำงาน"));
                let kind = action_kind(&node.action);
                // A submenu with items can't change type without losing them.
                let locked = !node.action.children().is_empty();
                let (en, th) = ACTION_KINDS[kind];
                egui::ComboBox::from_id_salt("radial_kind").width(240.0).selected_text(lang.pick(en, th)).show_ui(ui, |ui| {
                    for (k, (en, th)) in ACTION_KINDS.iter().enumerate() {
                        let enabled = !locked || k == kind;
                        if ui.add_enabled(enabled, egui::Button::selectable(k == kind, lang.pick(en, th))).clicked() && k != kind {
                            node.action = default_action(k);
                        }
                    }
                });
                ui.end_row();

                match &mut node.action {
                    radial::Action::Menu { items } => {
                        ui.label("");
                        let msg = format!(
                            "{} {}",
                            items.len(),
                            lang.pick("items. Double-click it in the preview to edit them.", "รายการ ดับเบิลคลิกในภาพตัวอย่างเพื่อแก้ไขรายการข้างใน")
                        );
                        theme::hint(ui, &msg);
                        ui.end_row();
                    }
                    radial::Action::Open { target, args } => {
                        ui.label(self.t("Target", "เป้าหมาย"));
                        ui.vertical(|ui| {
                            ui.add(text_input(target).hint_text("app.exe  ·  https://…  ·  shell:Downloads"));
                            ui.horizontal(|ui| {
                                if theme::outline_button(ui, self.t("Choose file…", "เลือกไฟล์…")).clicked() {
                                    if let Some(f) = rfd::FileDialog::new().pick_file() {
                                        *target = f.display().to_string();
                                    }
                                }
                                if theme::outline_button(ui, self.t("Choose folder…", "เลือกโฟลเดอร์…")).clicked() {
                                    if let Some(f) = rfd::FileDialog::new().pick_folder() {
                                        *target = f.display().to_string();
                                    }
                                }
                                if theme::ghost_button(ui, self.t("Test", "ทดสอบ")).clicked() {
                                    test = true;
                                }
                            });
                        });
                        ui.end_row();
                        ui.label(self.t("Arguments", "อาร์กิวเมนต์"));
                        ui.add(text_input(args).hint_text(lang.pick("Optional", "ไม่บังคับ")));
                        ui.end_row();
                    }
                    radial::Action::Keys { keys } => {
                        ui.label(self.t("Shortcut", "คีย์ลัด"));
                        ui.vertical(|ui| match &mut edit {
                            Some(e) => {
                                shortcut_draft_editor(ui, e, lang);
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    let valid = radial::parse_keys(&e.draft).is_ok();
                                    if theme::primary_button(ui, lang.pick("Save shortcut", "บันทึกคีย์ลัด"), valid).clicked() {
                                        *keys = e.draft.trim().to_string();
                                        finish_edit = true;
                                    }
                                    if theme::ghost_button(ui, lang.pick("Cancel", "ยกเลิก")).clicked() {
                                        finish_edit = true;
                                    }
                                });
                            }
                            None => {
                                ui.horizontal(|ui| {
                                    keycaps(ui, keys, lang);
                                    ui.add_space(8.0);
                                    if theme::outline_button(ui, lang.pick("Edit shortcut", "แก้ไขคีย์ลัด")).clicked() {
                                        start_edit = true;
                                    }
                                });
                            }
                        });
                        ui.end_row();
                    }
                    radial::Action::Text { text } => {
                        ui.label(self.t("Text", "ข้อความ"));
                        ui.vertical(|ui| {
                            let edit = egui::TextEdit::multiline(text).desired_rows(3).desired_width(f32::INFINITY);
                            ui.add(edit.margin(egui::Margin::symmetric(14, 8)));
                            theme::hint(ui, lang.pick("Typed into the app you are using. Thai and emoji work.", "พิมพ์ลงในแอปที่ใช้งานอยู่ รองรับภาษาไทยและอีโมจิ"));
                        });
                        ui.end_row();
                    }
                    radial::Action::Lock => {}
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(*index > 0, egui::Button::new(self.t("◀ Move", "◀ ย้าย")).corner_radius(theme::PILL)).clicked() {
                    op = Some(-1);
                }
                if ui.add_enabled(index + 1 < siblings, egui::Button::new(self.t("Move ▶", "ย้าย ▶")).corner_radius(theme::PILL)).clicked() {
                    op = Some(1);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = RichText::new(self.t("Delete", "ลบ")).color(p.error);
                    if ui.add(egui::Button::new(label).frame_when_inactive(false).corner_radius(theme::PILL)).clicked() {
                        op = Some(0);
                    }
                });
            });
        });

        if let Some(e) = &mut edit {
            if e.listening {
                match recorded_keys(ui) {
                    Some(Some(k)) => {
                        e.draft = k;
                        e.listening = false;
                    }
                    Some(None) => e.listening = false,
                    None => {}
                }
            }
        }
        if start_edit {
            if let radial::Action::Keys { keys } = &node.action {
                edit = Some(ShortcutEdit::start(path.to_vec(), keys.clone()));
            }
        }
        if !finish_edit {
            self.shortcut_edit = edit;
        }
        if test {
            if let Err(e) = node.action.run() {
                self.notify(e, true);
            }
        }
        if node != original {
            if let Some(slot) = self.menu.node_mut(path) {
                *slot = node;
            }
            self.menu_changed();
        }
        if let Some(op) = op {
            let Some(level) = self.menu.level_mut(parent) else { return };
            let i = *index;
            if op == 0 {
                level.remove(i);
                self.preview_selected = None;
            } else {
                let j = (i as i32 + op) as usize;
                level.swap(i, j);
                self.preview_selected = Some(Target::Inner(j));
            }
            self.menu_changed();
        }
    }
}

/// Drop-down with a grid of icons; shows the current icon and its name.
fn icon_picker(ui: &mut egui::Ui, icon: &mut String, lang: Lang) {
    let p = theme::palette(ui);
    let none = lang.pick("None (label only)", "ไม่มี (แสดงชื่ออย่างเดียว)");
    let format = |font: FontId| egui::TextFormat { font_id: font, color: p.foreground, valign: egui::Align::Center, ..Default::default() };
    let mut job = egui::text::LayoutJob::default();
    match radial::icon_glyph(icon) {
        Some(g) => {
            job.append(&g.to_string(), 0.0, format(radial::icon_font(15.0)));
            job.append(icon, 8.0, format(FontId::proportional(14.0)));
        }
        None => job.append(none, 0.0, format(FontId::proportional(14.0))),
    }
    egui::ComboBox::from_id_salt("radial_icon").width(240.0).selected_text(job).show_ui(ui, |ui| {
        ui.set_width(300.0);
        if ui.selectable_label(icon.is_empty(), none).clicked() {
            icon.clear();
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
            for (name, glyph) in radial::ICONS {
                let text = RichText::new(glyph.to_string()).font(radial::icon_font(17.0));
                let button = egui::Button::selectable(*icon == *name, text).min_size(Vec2::splat(34.0));
                if ui.add(button).on_hover_text(*name).clicked() {
                    *icon = name.to_string();
                }
            }
        });
    });
}
