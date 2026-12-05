use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use egui::{Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};

use crate::device::{self, Device, Snapshot};
use crate::i18n::Lang;
use crate::keymap::{self, ActionKind};
use crate::profile::Profile;
use crate::protocol::{self, Key, KeyFunction, LightStep};

const LAYERS: usize = 5;
const POLL: Duration = Duration::from_millis(1500);

#[derive(serde::Serialize, serde::Deserialize)]
struct Settings {
    lang: Lang,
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
}

pub struct App {
    lang: Lang,
    conn: Conn,
    tab: Tab,
    selected: u8,
    layer: usize,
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
        install_fonts(&cc.egui_ctx);
        let lang = cc
            .storage
            .and_then(|s| eframe::get_value::<Settings>(s, eframe::APP_KEY))
            .map(|s| s.lang)
            .unwrap_or_else(Lang::system);
        Self {
            lang,
            conn: Conn::Searching { next_try: Instant::now(), error: None },
            tab: Tab::Keys,
            selected: 0,
            layer: 0,
            unsaved: false,
            status: None,
            capture: None,
            text_drafts: Vec::new(),
            pwd_drafts: Vec::new(),
            show_passwords: false,
            name_draft: String::new(),
            confirm_close: false,
            allow_close: false,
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

        if ctx.input(|i| i.viewport().close_requested()) && self.unsaved && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_close = true;
        }

        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            if self.state().is_none() {
                self.waiting_screen(ui);
                return;
            }
            ui.horizontal(|ui| {
                for (tab, en, th) in [
                    (Tab::Keys, "Keys", "ปุ่ม"),
                    (Tab::Lighting, "Lighting", "ไฟ"),
                    (Tab::Texts, "Texts & passwords", "ข้อความและรหัสผ่าน"),
                    (Tab::Device, "Device", "อุปกรณ์"),
                ] {
                    ui.selectable_value(&mut self.tab, tab, RichText::new(self.lang.pick(en, th)).size(15.0));
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.tab {
                Tab::Keys => self.keys_tab(ui),
                Tab::Lighting => self.lighting_tab(ui),
                Tab::Texts => self.texts_tab(ui),
                Tab::Device => self.device_tab(ui),
            });
        });

        if self.confirm_close {
            self.close_dialog(&ctx);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &Settings { lang: self.lang });
    }
}

// ---------------------------------------------------------------- chrome --

impl App {
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.heading("KB1K Configurator");
            if let Some(s) = self.state() {
                ui.label(RichText::new(format!("· {}", s.name)).weak());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let other = match self.lang {
                    Lang::En => (Lang::Th, "ไทย"),
                    Lang::Th => (Lang::En, "English"),
                };
                if ui.button(other.1).clicked() {
                    self.lang = other.0;
                }
                let ready = self.state().is_some();
                ui.add_enabled_ui(ready, |ui| {
                    ui.separator();
                    if ui.button(self.t("Export…", "ส่งออก…")).clicked() {
                        self.export_profile();
                    }
                    if ui.button(self.t("Import…", "นำเข้า…")).clicked() {
                        self.import_profile();
                    }
                    if ui
                        .button(self.t("Reload", "โหลดใหม่"))
                        .on_hover_text(self.t("Read the current settings from the device", "อ่านค่าปัจจุบันจากอุปกรณ์"))
                        .clicked()
                    {
                        self.reload();
                    }
                    let label = self.t("Save to device", "บันทึกลงอุปกรณ์");
                    let save = if self.unsaved {
                        egui::Button::new(RichText::new(format!("● {label}")).strong().color(Color32::WHITE))
                            .fill(ui.visuals().selection.bg_fill)
                    } else {
                        egui::Button::new(label)
                    };
                    if ui
                        .add(save)
                        .on_hover_text(self.t(
                            "Changes apply instantly; saving keeps them after unplugging.",
                            "การแก้ไขมีผลทันที แต่ต้องบันทึกเพื่อให้คงอยู่หลังถอดสาย",
                        ))
                        .clicked()
                    {
                        self.save();
                    }
                });
            });
        });
        ui.add_space(4.0);
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (dot, text) = match &self.conn {
                Conn::Ready { state, .. } => (
                    Color32::from_rgb(60, 180, 90),
                    format!("{} · firmware {}", self.t("Connected", "เชื่อมต่อแล้ว"), state.meta.version),
                ),
                Conn::Loading(_) => (Color32::from_rgb(230, 170, 40), self.t("Reading device…", "กำลังอ่านอุปกรณ์…").into()),
                Conn::Searching { .. } => (Color32::GRAY, self.t("Not connected", "ยังไม่ได้เชื่อมต่อ").into()),
            };
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 5.0, dot);
            ui.label(text);
            if self.unsaved {
                ui.separator();
                ui.label(RichText::new(self.t("Unsaved changes", "มีการแก้ไขที่ยังไม่บันทึก")).color(ui.visuals().warn_fg_color));
            }
            if let Some((msg, err, at)) = &self.status {
                if at.elapsed() < Duration::from_secs(6) {
                    ui.separator();
                    let color = if *err { ui.visuals().error_fg_color } else { ui.visuals().text_color() };
                    ui.label(RichText::new(msg).color(color));
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                }
            }
        });
    }

    fn waiting_screen(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.3);
            if matches!(self.conn, Conn::Loading(_)) {
                ui.spinner();
                ui.label(self.t("Reading settings from the device…", "กำลังอ่านค่าจากอุปกรณ์…"));
                return;
            }
            ui.heading(self.t("Plug in your FiiO KB1K", "เสียบสาย FiiO KB1K"));
            ui.label(self.t(
                "Connect it with a USB cable. It will be detected automatically.",
                "เชื่อมต่อด้วยสาย USB ระบบจะตรวจพบอัตโนมัติ",
            ));
            if let Conn::Searching { error: Some(e), .. } = &self.conn {
                ui.add_space(8.0);
                ui.label(RichText::new(e).color(ui.visuals().error_fg_color));
            }
        });
    }

    fn close_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let mut choice = None;
        egui::Modal::new(egui::Id::unique("confirm_close")).show(ctx, |ui| {
            ui.set_max_width(360.0);
            ui.heading(lang.pick("Unsaved changes", "มีการแก้ไขที่ยังไม่บันทึก"));
            ui.label(lang.pick(
                "Your changes are active now but will be lost when the device is unplugged.",
                "การแก้ไขมีผลอยู่ตอนนี้ แต่จะหายไปเมื่อถอดสายอุปกรณ์",
            ));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(lang.pick("Save and close", "บันทึกแล้วปิด")).clicked() {
                    choice = Some(true);
                }
                if ui.button(lang.pick("Close without saving", "ปิดโดยไม่บันทึก")).clicked() {
                    choice = Some(false);
                }
                if ui.button(lang.pick("Cancel", "ยกเลิก")).clicked() {
                    self.confirm_close = false;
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

    fn layer_picker(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(self.t("Layer:", "เลเยอร์:"));
            for l in 0..LAYERS {
                let name = if l == 0 { self.t("Base", "หลัก").to_string() } else { format!("Fn {l}") };
                ui.selectable_value(&mut self.layer, l, name);
            }
        })
        .response
        .on_hover_text(self.t(
            "Layers 1–4 become active while a key set to “Fn layer” is held, or after “Switch layer”.",
            "เลเยอร์ 1–4 จะทำงานเมื่อกดค้างปุ่มที่ตั้งเป็น “เลเยอร์ Fn” หรือหลังกดปุ่ม “สลับเลเยอร์”",
        ));
    }
}

// ---------------------------------------------------------------- layout --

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
        let vis = ui.visuals();
        painter.rect_filled(resp.rect, 12.0, vis.extreme_bg_color);

        let knob = knob_bounds(keys).map(|r| Rect::from_min_max(to_screen(r.min), to_screen(r.max)));
        let mut hit = None;
        let pointer = resp
            .clicked()
            .then(|| ui.input(|i| i.pointer.interact_pos()))
            .flatten();
        // Draw knob halves first so the press area sits on top.
        let mut order: Vec<&Key> = keys.iter().collect();
        order.sort_by_key(|k| k.key_type == 0);

        for k in order {
            let r = Rect::from_min_max(to_screen(Pos2::new(k.x as f32, k.y as f32)), to_screen(Pos2::new((k.x + k.width as i32) as f32, (k.y + k.height as i32) as f32)));
            let selected = k.id == self.selected;
            let (mut text, led) = label(k);
            match k.key_type {
                1 => text = format!("↻\n{text}"),
                2 => text = format!("↺\n{text}"),
                _ => {}
            }
            let fill = if selected { vis.selection.bg_fill } else { vis.widgets.inactive.bg_fill };
            let stroke = Stroke::new(if selected { 2.0 } else { 1.0 }, vis.widgets.noninteractive.bg_stroke.color);
            let text_color = if selected { Color32::WHITE } else { vis.text_color() };
            let inside_knob = k.key_type == 0 && knob.is_some_and(|kr| kr.contains_rect(r));

            let mut text_pos = r.center();
            let contains;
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
                contains = pointer.is_some_and(|p| p.distance(c) <= radius && (p.x < c.x) == left);
            } else if inside_knob {
                let radius = r.width().min(r.height()) / 2.0;
                painter.circle(r.center(), radius, fill, stroke);
                contains = pointer.is_some_and(|p| p.distance(r.center()) <= radius);
            } else {
                painter.rect(r, 10.0, fill, stroke, StrokeKind::Inside);
                contains = pointer.is_some_and(|p| r.contains(p));
            }
            if let Some(c) = led {
                painter.circle_filled(Pos2::new(r.center().x, r.top() + 10.0), 4.0, c);
            }
            let wrap = match (k.key_type, knob) {
                (1 | 2, Some(kr)) => kr.width() * 0.3,
                _ => r.width() - 12.0,
            };
            let galley = painter.layout(text, FontId::proportional(13.0), text_color, wrap.max(30.0));
            painter.galley(text_pos - galley.size() / 2.0, galley, text_color);
            if resp.clicked() && contains {
                hit = Some(k.id);
            }
        }
        hit
    }
}

// ------------------------------------------------------------------ keys --

impl App {
    fn keys_tab(&mut self, ui: &mut egui::Ui) {
        self.layer_picker(ui);
        ui.add_space(6.0);
        let lang = self.lang;
        let layer = self.layer;
        if let Some(id) = self.pad_view(ui, |k| (keymap::describe(&k.functions[layer], lang), None)) {
            self.selected = id;
            self.capture = None;
        }
        ui.add_space(10.0);

        let Some(state) = self.state() else { return };
        let Some(key) = state.keys.iter().find(|k| k.id == self.selected) else { return };
        let title = key_name(&state.keys, key.id, lang);
        let current = key.functions[layer];
        let texts: Vec<String> = state.texts.iter().map(|t| t.content.clone()).collect();
        let pwd_count = state.passwords.len();

        ui.heading(format!("{title} — {}", if layer == 0 { self.t("Base layer", "เลเยอร์หลัก").to_string() } else { format!("Fn {layer}") }));
        ui.add_space(4.0);
        let mut f = current;
        self.function_editor(ui, &mut f, &texts, pwd_count);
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
                        if k == ActionKind::Advanced && kind != ActionKind::Advanced {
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
                    ui.label(self.t("Layer", "เลเยอร์"));
                    egui::ComboBox::from_id_salt("fn_layer")
                        .selected_text(layer_name(f.values[0], lang))
                        .show_ui(ui, |ui| {
                            for l in 0..LAYERS as u8 {
                                ui.selectable_value(&mut f.values[0], l, layer_name(l, lang));
                            }
                        });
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

fn layer_name(l: u8, lang: Lang) -> String {
    if l == 0 { lang.pick("Base", "หลัก").into() } else { format!("Fn {l}") }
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
        let Some(lights) = self.state().map(|s| s.lights.clone()) else { return };
        if lights.is_empty() {
            ui.label(self.t("This device has no configurable lighting.", "อุปกรณ์นี้ไม่มีไฟที่ปรับได้"));
            return;
        }
        self.layer_picker(ui);
        ui.add_space(6.0);
        let lang = self.lang;
        let layer = self.layer;
        let clicked = self.pad_view(ui, |k| match lights.iter().find(|l| l.id == k.id) {
            Some(l) => {
                let s = &l.steps[layer];
                let fixed = s.values[0] == 0 && s.action != 1;
                let color = fixed.then(|| Color32::from_rgb(s.values[3], s.values[4], s.values[5]));
                (keymap::pick_name(keymap::LIGHT_EFFECTS, s.action, lang), color)
            }
            None => (String::new(), None),
        });
        if let Some(id) = clicked {
            self.selected = id;
        }
        ui.add_space(10.0);

        let Some(state) = self.state() else { return };
        let Some(light) = state.lights.iter().find(|l| l.id == self.selected) else {
            ui.label(self.t("This key has no light. Pick another one.", "ปุ่มนี้ไม่มีไฟ เลือกปุ่มอื่น"));
            return;
        };
        let (id, current) = (light.id, light.steps[layer].clone());
        ui.heading(format!("{} — {}", self.t("Light", "ไฟ"), key_name(&state.keys, id, lang)));
        ui.add_space(4.0);
        let mut s = current.clone();
        light_editor(ui, &mut s, lang);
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

        ui.heading(self.t("Texts", "ข้อความ"));
        ui.label(RichText::new(self.t(
            "Typed by keys set to “Type text”. Up to 28 characters each; Thai and emoji are supported.",
            "ใช้กับปุ่มที่ตั้งเป็น “พิมพ์ข้อความ” ช่องละไม่เกิน 28 ตัวอักษร รองรับภาษาไทย",
        )).weak());
        ui.add_space(4.0);
        let mut text_writes = Vec::new();
        egui::Grid::new("texts").num_columns(2).striped(true).show(ui, |ui| {
            for (i, t) in texts.iter().enumerate() {
                let used = !t.content.is_empty() || i == 0 || texts.get(i - 1).is_some_and(|p| !p.content.is_empty());
                if !used && i >= 8 {
                    continue;
                }
                ui.label(format!("#{}", i + 1));
                let draft = &mut self.text_drafts[i];
                let resp = ui.add(egui::TextEdit::singleline(draft).char_limit(protocol::MAX_TEXT_LEN).desired_width(380.0));
                if resp.lost_focus() && *draft != t.content {
                    text_writes.push(protocol::Text { id: t.id, content: draft.clone() });
                }
                ui.end_row();
            }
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
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.heading(self.t("Passwords", "รหัสผ่าน"));
            ui.checkbox(&mut self.show_passwords, lang.pick("Show", "แสดง"));
        });
        ui.label(RichText::new(self.t(
            "Stored on the keypad in plain form. ASCII only. Never included in exported profiles.",
            "เก็บไว้ในอุปกรณ์แบบไม่เข้ารหัส ใช้ได้เฉพาะอักษรภาษาอังกฤษ/ตัวเลข และจะไม่ถูกส่งออกในไฟล์โปรไฟล์",
        )).weak());
        ui.add_space(4.0);
        let mut pwd_writes = Vec::new();
        egui::Grid::new("pwds").num_columns(2).striped(true).show(ui, |ui| {
            for (i, p) in pwds.iter().enumerate() {
                let used = !p.content.is_empty() || i == 0 || pwds.get(i - 1).is_some_and(|q| !q.content.is_empty());
                if !used && i >= 4 {
                    continue;
                }
                ui.label(format!("#{}", i + 1));
                let draft = &mut self.pwd_drafts[i];
                let resp = ui.add(
                    egui::TextEdit::singleline(draft)
                        .password(!self.show_passwords)
                        .char_limit(p.max)
                        .desired_width(380.0),
                );
                if resp.changed() {
                    draft.retain(|c| c.is_ascii() && !c.is_ascii_control());
                }
                if resp.lost_focus() && *draft != p.content {
                    pwd_writes.push(protocol::Password { content: draft.clone(), ..p.clone() });
                }
                ui.end_row();
            }
        });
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
        egui::Grid::new("device").num_columns(2).spacing([12.0, 10.0]).show(ui, |ui| {
            ui.label(self.t("Device name", "ชื่ออุปกรณ์"));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.name_draft).char_limit(protocol::MAX_NAME_LEN));
                let changed = self.name_draft != current_name && !self.name_draft.trim().is_empty();
                if ui.add_enabled(changed, egui::Button::new(self.t("Apply", "ใช้ชื่อนี้"))).clicked() {
                    let name = self.name_draft.trim().to_string();
                    let ok = self.with_device(|dev, state| {
                        dev.write_device_name(&name)?;
                        state.name = name.clone();
                        Ok(())
                    });
                    self.unsaved |= ok.is_some();
                }
            });
            ui.end_row();

            if let Some(mut ms) = debounce {
                ui.label(self.t("Debounce time (ms)", "เวลากันปุ่มเด้ง (ms)"));
                let resp = ui
                    .add(egui::DragValue::new(&mut ms).range(1..=50))
                    .on_hover_text(self.t("Raise it if a key sometimes registers twice.", "เพิ่มค่านี้ถ้าปุ่มบางครั้งกดติดสองครั้ง"));
                if resp.changed() {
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
                ui.end_row();
            }

            ui.label(self.t("Firmware", "เฟิร์มแวร์"));
            ui.label(version.to_string());
            ui.end_row();
            ui.label(self.t("Serial number", "หมายเลขซีเรียล"));
            ui.label(serial);
            ui.end_row();
        });
        ui.add_space(16.0);
        ui.label(RichText::new(self.t(
            "Unofficial tool. It speaks the same USB protocol as the FiiO web configurator.",
            "โปรแกรมนี้ไม่ใช่ของ FiiO อย่างเป็นทางการ แต่ใช้โปรโตคอล USB เดียวกับเว็บของ FiiO",
        )).weak());
    }
}

fn install_fonts(ctx: &egui::Context) {
    // egui's bundled fonts lack Thai and some symbols; borrow Windows' fonts.
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
    let groups: [&[&str]; 2] = [&["LeelawUI.ttf", "leelawad.ttf", "tahoma.ttf"], &["seguisym.ttf"]];
    for (n, candidates) in groups.iter().enumerate() {
        let Some(bytes) = candidates.iter().find_map(|f| std::fs::read(dir.join("Fonts").join(f)).ok()) else { continue };
        let families = [egui::FontFamily::Proportional, egui::FontFamily::Monospace]
            .map(|family| InsertFontFamily { family, priority: FontPriority::Lowest });
        ctx.add_font(FontInsert::new(&format!("system-{n}"), egui::FontData::from_owned(bytes), families.to_vec()));
    }
}
