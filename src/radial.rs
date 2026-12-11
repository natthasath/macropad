//! Radial (pie) menu opened by the knob press: the menu tree and where it is
//! stored, donut-sector geometry, painting, and navigation.
//!
//! The look follows Orbital for macOS: a dark hub, one ring of wedges for the
//! current level, and an outer ring that previews the children of the
//! highlighted wedge. Entering a submenu swaps it into the inner ring, so
//! menus nest to any depth.

use std::f32::consts::{PI, TAU};
use std::path::PathBuf;
use std::sync::Arc;

use egui::epaint::{Mesh, PathShape, PathStroke};
use egui::text::{LayoutJob, TextWrapping};
use egui::{Align2, Color32, FontFamily, FontId, Galley, Id, Painter, Pos2, Shape, Stroke, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

use crate::i18n::Lang;

/// Most items one level can hold; more would make wedges too thin to hit.
pub const MAX_ITEMS: usize = 12;

// ------------------------------------------------------------------ model --

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub label: String,
    #[serde(default)]
    pub icon: String,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// A submenu.
    Menu { items: Vec<Node> },
    /// App, file, folder, website, `shell:` or `ms-settings:` target.
    Open {
        target: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        args: String,
    },
    /// Keyboard shortcut such as `Ctrl+Shift+S` or `MediaPlayPause`.
    Keys { keys: String },
    /// Typed into the focused app.
    Text { text: String },
    Lock,
}

impl Action {
    pub fn children(&self) -> &[Node] {
        match self {
            Action::Menu { items } => items,
            _ => &[],
        }
    }

    pub fn is_menu(&self) -> bool {
        matches!(self, Action::Menu { .. })
    }

    /// One-line summary shown in the hub while the item is highlighted.
    pub fn detail(&self, lang: Lang) -> String {
        match self {
            Action::Menu { items } => format!("{} {}", items.len(), lang.pick("items", "รายการ")),
            Action::Open { target, .. } => target.clone(),
            Action::Keys { keys } => parse_keys(keys).map(|k| keys_label(&k)).unwrap_or_else(|_| keys.clone()),
            Action::Text { text } => format!("“{}”", text.lines().next().unwrap_or("")),
            Action::Lock => lang.pick("Lock this PC", "ล็อกเครื่อง").into(),
        }
    }

    pub fn run(&self) -> Result<(), String> {
        match self {
            Action::Menu { .. } => {}
            Action::Open { target, args } => crate::win::shell_open(target, args),
            Action::Keys { keys } => crate::win::send_keys(&parse_keys(keys)?),
            Action::Text { text } => crate::win::type_text(text),
            Action::Lock => crate::win::lock_workstation(),
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuConfig {
    pub format: u32,
    pub items: Vec<Node>,
}

impl MenuConfig {
    pub fn path() -> Option<PathBuf> {
        eframe::storage_dir("KB1K Configurator").map(|d| d.join("radial-menu.json"))
    }

    /// Reads the saved menu, writing the default one on first run. A file
    /// that fails to parse is left untouched so hand edits are not lost.
    pub fn load(lang: Lang) -> (Self, Option<String>) {
        let Some(path) = Self::path() else { return (Self::default_for(lang), None) };
        match std::fs::read_to_string(&path) {
            Ok(s) => match serde_json::from_str::<MenuConfig>(&s) {
                Ok(cfg) => (cfg, None),
                Err(e) => (Self::default_for(lang), Some(format!("{}: {e}", path.display()))),
            },
            Err(_) => {
                let cfg = Self::default_for(lang);
                let _ = cfg.save();
                (cfg, None)
            }
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::path().ok_or_else(|| anyhow::anyhow!("no settings folder"))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    /// Items shown at `path` (indices from the top level down).
    pub fn level(&self, path: &[usize]) -> &[Node] {
        let mut items = &self.items[..];
        for &i in path {
            match items.get(i) {
                Some(n) => items = n.action.children(),
                None => return &[],
            }
        }
        items
    }

    pub fn level_mut(&mut self, path: &[usize]) -> Option<&mut Vec<Node>> {
        let mut items = &mut self.items;
        for &i in path {
            match items.get_mut(i).map(|n| &mut n.action) {
                Some(Action::Menu { items: next }) => items = next,
                _ => return None,
            }
        }
        Some(items)
    }

    pub fn node(&self, path: &[usize]) -> Option<&Node> {
        let (last, parent) = path.split_last()?;
        self.level(parent).get(*last)
    }

    pub fn node_mut(&mut self, path: &[usize]) -> Option<&mut Node> {
        let (last, parent) = path.split_last()?;
        self.level_mut(parent)?.get_mut(*last)
    }

    pub fn default_for(lang: Lang) -> Self {
        let l = |en: &str, th: &str| lang.pick_owned(en, th);
        let open = |target: &str| Action::Open { target: target.into(), args: String::new() };
        let keys = |k: &str| Action::Keys { keys: k.into() };
        let text = |t: &str| Action::Text { text: t.into() };
        let node = |label: String, icon: &str, action: Action| Node { label, icon: icon.into(), action };
        let menu = |label: String, icon: &str, items: Vec<Node>| node(label, icon, Action::Menu { items });

        let items = vec![
            menu(l("Apps", "แอป"), "apps", vec![
                node(l("Explorer", "Explorer"), "folder", open("explorer.exe")),
                node(l("Terminal", "Terminal"), "terminal", open("wt.exe")),
                node(l("Browser", "เบราว์เซอร์"), "globe", open("https://www.google.com")),
                node(l("Notepad", "Notepad"), "note", open("notepad.exe")),
                node(l("Calculator", "เครื่องคิดเลข"), "calculator", open("calc.exe")),
                node(l("Task Manager", "Task Manager"), "pulse", open("taskmgr.exe")),
                node(l("Settings", "การตั้งค่า"), "settings", open("ms-settings:")),
            ]),
            menu(l("Shortcuts", "คีย์ลัด"), "keyboard", vec![
                node(l("Shortcut C", "คีย์ลัด C"), "keyboard", keys("Ctrl+Shift+Alt+C")),
                node(l("Shortcut M", "คีย์ลัด M"), "keyboard", keys("Ctrl+Shift+Alt+M")),
                node(l("Shortcut R", "คีย์ลัด R"), "keyboard", keys("Ctrl+Shift+Alt+R")),
            ]),
            menu(l("Media", "สื่อ"), "music", vec![
                node(l("Play / Pause", "เล่น / หยุด"), "play", keys("MediaPlayPause")),
                node(l("Next", "ถัดไป"), "next", keys("MediaNext")),
                node(l("Volume up", "เพิ่มเสียง"), "volume", keys("VolumeUp")),
                node(l("Mute", "ปิดเสียง"), "mute", keys("VolumeMute")),
                node(l("Volume down", "ลดเสียง"), "volume-low", keys("VolumeDown")),
                node(l("Previous", "ก่อนหน้า"), "previous", keys("MediaPrev")),
            ]),
            menu(l("Actions", "คำสั่ง"), "bolt", vec![
                node(l("Screenshot", "จับภาพ"), "screenshot", keys("Win+Shift+S")),
                menu(l("Edit", "แก้ไข"), "edit", vec![
                    node(l("Copy", "คัดลอก"), "copy", keys("Ctrl+C")),
                    node(l("Cut", "ตัด"), "cut", keys("Ctrl+X")),
                    node(l("Paste", "วาง"), "paste", keys("Ctrl+V")),
                    node(l("Undo", "เลิกทำ"), "undo", keys("Ctrl+Z")),
                    node(l("Redo", "ทำซ้ำ"), "redo", keys("Ctrl+Y")),
                    node(l("Select all", "เลือกทั้งหมด"), "select-all", keys("Ctrl+A")),
                ]),
                node(l("Search", "ค้นหา"), "search", keys("Win+S")),
                node(l("Emoji", "อีโมจิ"), "emoji", keys("Win+.")),
                node(l("Run", "Run"), "run", keys("Win+R")),
                node(l("Lock", "ล็อก"), "lock", Action::Lock),
            ]),
            menu(l("Clipboard", "คลิปบอร์ด"), "clipboard", vec![
                node(l("History", "ประวัติ"), "recent", keys("Win+V")),
                node(l("Thanks", "ขอบคุณ"), "chat", text(lang.pick("Thank you!", "ขอบคุณครับ/ค่ะ"))),
                node(l("Regards", "ลงท้าย"), "mail", text(lang.pick("Best regards,\n", "ขอแสดงความนับถือ\n"))),
                menu(l("Symbols", "สัญลักษณ์"), "star", vec![
                    node("✓".into(), "", text("✓")),
                    node("→".into(), "", text("→")),
                    node("•".into(), "", text("•")),
                    node("—".into(), "", text("—")),
                    node("°".into(), "", text("°")),
                    node("฿".into(), "", text("฿")),
                ]),
            ]),
            menu(l("Files", "ไฟล์"), "folder", vec![
                node(l("Desktop", "เดสก์ท็อป"), "desktop", open("shell:Desktop")),
                node(l("Downloads", "ดาวน์โหลด"), "download", open("shell:Downloads")),
                node(l("Documents", "เอกสาร"), "document", open("shell:Personal")),
                node(l("Pictures", "รูปภาพ"), "picture", open("shell:My Pictures")),
                node(l("Recent", "ล่าสุด"), "recent", open("shell:Recent")),
                node(l("This PC", "This PC"), "pc", open("shell:MyComputerFolder")),
            ]),
        ];
        Self { format: 1, items }
    }
}

// ------------------------------------------------------------------- keys --

const NAMED_KEYS: &[(&str, u16)] = &[
    ("Enter", 0x0D), ("Esc", 0x1B), ("Tab", 0x09), ("Space", 0x20), ("Backspace", 0x08),
    ("Delete", 0x2E), ("Insert", 0x2D), ("Home", 0x24), ("End", 0x23), ("PageUp", 0x21),
    ("PageDown", 0x22), ("Left", 0x25), ("Up", 0x26), ("Right", 0x27), ("Down", 0x28),
    ("PrintScreen", 0x2C), ("CapsLock", 0x14), ("Menu", 0x5D),
    ("VolumeMute", 0xAD), ("VolumeDown", 0xAE), ("VolumeUp", 0xAF), ("MediaNext", 0xB0),
    ("MediaPrev", 0xB1), ("MediaStop", 0xB2), ("MediaPlayPause", 0xB3),
    ("BrowserBack", 0xA6), ("BrowserForward", 0xA7), ("BrowserRefresh", 0xA8),
    (";", 0xBA), ("=", 0xBB), (",", 0xBC), ("-", 0xBD), (".", 0xBE), ("/", 0xBF),
    ("`", 0xC0), ("[", 0xDB), ("\\", 0xDC), ("]", 0xDD), ("'", 0xDE),
];

const MODIFIER_KEYS: &[(&str, u16)] = &[("Ctrl", 0x11), ("Shift", 0x10), ("Alt", 0x12), ("Win", 0x5B)];

const ALIASES: &[(&str, &str)] = &[
    ("control", "Ctrl"), ("windows", "Win"), ("meta", "Win"), ("escape", "Esc"), ("return", "Enter"),
    ("del", "Delete"), ("ins", "Insert"), ("pgup", "PageUp"), ("pgdn", "PageDown"),
    ("mute", "VolumeMute"), ("playpause", "MediaPlayPause"), ("next", "MediaNext"),
    ("prev", "MediaPrev"), ("previous", "MediaPrev"), ("prtsc", "PrintScreen"),
];

/// Virtual-key code of one key name (case-insensitive).
fn key_code(name: &str) -> Option<u16> {
    let name = ALIASES.iter().find(|a| a.0.eq_ignore_ascii_case(name)).map_or(name, |a| a.1);
    let upper = name.to_ascii_uppercase();
    if upper.len() == 1 && upper.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(upper.as_bytes()[0] as u16);
    }
    if let Some(n) = upper.strip_prefix('F').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=24).contains(&n).then_some(0x6F + n);
    }
    MODIFIER_KEYS.iter().chain(NAMED_KEYS).find(|k| k.0.eq_ignore_ascii_case(name)).map(|k| k.1)
}

fn key_display(vk: u16) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => MODIFIER_KEYS.iter().chain(NAMED_KEYS).find(|k| k.1 == vk).map_or(format!("0x{vk:02X}"), |k| k.0.to_string()),
    }
}

/// Parses `Ctrl+Shift+S` into virtual-key codes, modifiers first.
pub fn parse_keys(s: &str) -> Result<Vec<u16>, String> {
    let mut mods = Vec::new();
    let mut keys = Vec::new();
    // "+" on its own is the key "=" with Shift on US layouts; allow "Ctrl++".
    let s = s.trim().replace("++", "+=");
    for part in s.split('+').map(str::trim) {
        if part.is_empty() {
            return Err("empty key name".into());
        }
        let vk = key_code(part).ok_or_else(|| format!("unknown key “{part}”"))?;
        if MODIFIER_KEYS.iter().any(|m| m.1 == vk) {
            if !mods.contains(&vk) {
                mods.push(vk);
            }
        } else {
            keys.push(vk);
        }
    }
    if keys.is_empty() && mods.is_empty() {
        return Err("no keys".into());
    }
    mods.sort_by_key(|vk| MODIFIER_KEYS.iter().position(|m| m.1 == *vk));
    mods.extend(keys);
    Ok(mods)
}

pub fn keys_label(vks: &[u16]) -> String {
    vks.iter().map(|&vk| key_display(vk)).collect::<Vec<_>>().join(" + ")
}

/// Modifier names in the order shortcuts are written.
pub const MODIFIERS: [&str; 4] = ["Ctrl", "Shift", "Alt", "Win"];

/// A shortcut as modifier flags plus at most one other key, for the
/// point-and-click editor. `None` when it doesn't parse or has more keys.
pub fn split_keys(s: &str) -> Option<([bool; 4], Option<u16>)> {
    if s.trim().is_empty() {
        return Some(([false; 4], None));
    }
    let vks = parse_keys(s).ok()?;
    let mut mods = [false; 4];
    let mut key = None;
    for vk in vks {
        match MODIFIER_KEYS.iter().position(|m| m.1 == vk) {
            Some(i) => mods[i] = true,
            None if key.is_none() => key = Some(vk),
            None => return None,
        }
    }
    Some((mods, key))
}

/// Writes a shortcut back as `Ctrl+Shift+S`.
pub fn join_keys(mods: [bool; 4], key: Option<u16>) -> String {
    let names = MODIFIERS.iter().zip(mods).filter(|(_, on)| *on).map(|(m, _)| m.to_string());
    names.chain(key.map(key_display)).collect::<Vec<_>>().join("+")
}

/// Every non-modifier key the editor offers, with its name.
pub fn key_choices() -> Vec<(u16, String)> {
    let letters = (b'A'..=b'Z').chain(b'0'..=b'9').map(|c| c as u16);
    let fkeys = 0x70..=0x87;
    let named = NAMED_KEYS.iter().map(|k| k.1);
    letters.chain(fkeys).chain(named).map(|vk| (vk, key_display(vk))).collect()
}

/// Virtual-key code of a key pressed in the app window.
pub fn egui_key_code(key: egui::Key) -> Option<u16> {
    use egui::Key::*;
    let name = match key {
        ArrowLeft => "Left",
        ArrowRight => "Right",
        ArrowUp => "Up",
        ArrowDown => "Down",
        Escape => "Esc",
        Minus => "-",
        Equals | Plus => "=",
        Comma => ",",
        Period => ".",
        Slash => "/",
        Semicolon => ";",
        Quote => "'",
        Backtick => "`",
        OpenBracket => "[",
        CloseBracket => "]",
        Backslash => "\\",
        other => other.name(),
    };
    key_code(name)
}

// ------------------------------------------------------------------ icons --

/// Glyphs from Windows' Segoe Fluent Icons / Segoe MDL2 Assets font.
pub const ICONS: &[(&str, char)] = &[
    ("apps", '\u{E71D}'), ("folder", '\u{E8B7}'), ("document", '\u{E8A5}'), ("download", '\u{E896}'),
    ("desktop", '\u{E7F4}'), ("picture", '\u{E8B9}'), ("recent", '\u{E81C}'), ("pc", '\u{E977}'),
    ("window", '\u{E737}'), ("taskview", '\u{E7C4}'), ("dock-left", '\u{E90C}'), ("dock-right", '\u{E90D}'),
    ("maximize", '\u{E922}'), ("minimize", '\u{E921}'), ("close", '\u{E8BB}'), ("music", '\u{E8D6}'),
    ("play", '\u{E768}'), ("next", '\u{E893}'), ("previous", '\u{E892}'), ("volume", '\u{E767}'),
    ("volume-low", '\u{E993}'), ("mute", '\u{E74F}'), ("bolt", '\u{E945}'), ("screenshot", '\u{E722}'),
    ("edit", '\u{E70F}'), ("copy", '\u{E8C8}'), ("cut", '\u{E8C6}'), ("paste", '\u{E77F}'),
    ("undo", '\u{E7A7}'), ("redo", '\u{E7A6}'), ("select-all", '\u{E8B3}'), ("search", '\u{E721}'),
    ("emoji", '\u{E76E}'), ("run", '\u{E7B5}'), ("lock", '\u{E72E}'), ("clipboard", '\u{F0E3}'),
    ("chat", '\u{E8BD}'), ("mail", '\u{E715}'), ("star", '\u{E734}'), ("terminal", '\u{E756}'),
    ("globe", '\u{E774}'), ("note", '\u{E70B}'), ("calculator", '\u{E8EF}'), ("pulse", '\u{E9D9}'),
    ("settings", '\u{E713}'), ("keyboard", '\u{E765}'), ("link", '\u{E71B}'), ("code", '\u{E943}'),
    ("home", '\u{E80F}'), ("camera", '\u{E714}'), ("power", '\u{E7E8}'), ("heart", '\u{EB51}'),
];

pub const ICON_BACK: char = '\u{E72B}';

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

pub fn icon_glyph(name: &str) -> Option<char> {
    ICONS.iter().find(|i| i.0 == name).map(|i| i.1)
}

// ------------------------------------------------------------------ theme --

/// Orbital's palette: charcoal wedges, a darker hub and a warm cream accent.
pub mod colors {
    use egui::Color32;
    pub const SEGMENT: Color32 = Color32::from_rgb(0x25, 0x23, 0x21);
    pub const SEGMENT_PREVIEW: Color32 = Color32::from_rgb(0x1E, 0x1C, 0x1A);
    pub const HUB: Color32 = Color32::from_rgb(0x17, 0x16, 0x14);
    pub const ACCENT: Color32 = Color32::from_rgb(0xEA, 0xD3, 0xA7);
    pub const ON_ACCENT: Color32 = Color32::from_rgb(0x1C, 0x1A, 0x17);
    pub const TEXT: Color32 = Color32::from_rgb(0xF1, 0xEE, 0xE6);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x99, 0x93, 0x8A);
    pub const BORDER: Color32 = Color32::from_rgb(0x49, 0x44, 0x3D);
    pub const BACKDROP: Color32 = Color32::from_rgb(0x0F, 0x0E, 0x0D);
}

// --------------------------------------------------------------- geometry --

/// Ring sizes in points at scale 1.
#[derive(Debug, Clone, Copy)]
pub struct Geometry {
    pub hub: f32,
    pub inner: (f32, f32),
    pub outer: (f32, f32),
    /// Straight gap between neighbouring wedges.
    pub gap: f32,
    pub corner: f32,
    /// Angle one outer-ring item takes at most.
    pub child_span: f32,
}

impl Default for Geometry {
    fn default() -> Self {
        Self { hub: 50.0, inner: (56.0, 150.0), outer: (156.0, 232.0), gap: 5.0, corner: 9.0, child_span: 34f32.to_radians() }
    }
}

impl Geometry {
    pub fn extent(&self) -> f32 {
        self.outer.1
    }

    /// Centre angle of item `i` of `n`, the first at 12 o'clock, clockwise.
    pub fn angle(&self, i: usize, n: usize) -> f32 {
        -PI / 2.0 + TAU * i as f32 / n.max(1) as f32
    }

    pub fn span(&self, n: usize) -> f32 {
        TAU / n.max(1) as f32
    }

    /// First edge angle and per-item span of the outer ring for children of
    /// item `parent` of `n`.
    pub fn outer_layout(&self, parent: usize, n: usize, children: usize) -> (f32, f32) {
        let each = self.child_span.min(TAU / children.max(1) as f32);
        (self.angle(parent, n) - each * children as f32 / 2.0, each)
    }
}

fn wrap_angle(a: f32) -> f32 {
    a.rem_euclid(TAU)
}

/// Which part of the menu a point or key press refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Hub,
    Inner(usize),
    Outer(usize, usize),
}

/// Maps a position relative to the centre (in points, unscaled) to a target.
/// Direction decides the wedge, as in a pie menu, so a flick past the ring
/// still selects; `prev` keeps the outer ring stable while moving onto it.
pub fn hit_test(g: &Geometry, items: &[Node], v: Vec2, prev: Option<Target>) -> Option<Target> {
    let n = items.len();
    let d = v.length();
    if d < g.inner.0 - g.gap / 2.0 {
        return Some(Target::Hub);
    }
    if n == 0 {
        return None;
    }
    let a = v.y.atan2(v.x);
    let step = g.span(n);
    let i = (wrap_angle(a + PI / 2.0 + step / 2.0) / step) as usize % n;
    if d > g.inner.1 + g.gap / 2.0 {
        let sticky = match prev {
            Some(Target::Inner(p) | Target::Outer(p, _)) => Some(p),
            _ => None,
        };
        for p in sticky.into_iter().chain([i]) {
            let children = items.get(p).map_or(0, |n| n.action.children().len());
            if children == 0 {
                continue;
            }
            let (start, each) = g.outer_layout(p, n, children);
            let j = (wrap_angle(a - start) / each) as usize;
            if j < children {
                return Some(Target::Outer(p, j));
            }
        }
    }
    Some(Target::Inner(i))
}

/// Outline of a rounded donut sector, as two chains from the middle of one
/// side to the middle of the other: along the outer arc and along the inner
/// arc. Both have the same length so the fill can be stitched as a strip.
fn sector_chains(c: Pos2, a0: f32, a1: f32, r_in: f32, r_out: f32, gap: f32, corner: f32) -> (Vec<Pos2>, Vec<Pos2>) {
    let g = gap / 2.0;
    let rc = corner.min((r_out - r_in) / 2.0 - 0.5).max(0.0);
    // Side lines run parallel to the edge ray, offset by half the gap, so
    // every gap has the same width from hub to rim.
    let side = |a: f32, sign: f32, rho: f32| {
        let t = (rho * rho - g * g).max(0.0).sqrt();
        c + Vec2::angled(a) * t + Vec2::angled(a + sign * PI / 2.0) * g
    };
    let arc_angle = |a: f32, sign: f32, rho: f32| a + sign * (g / rho).min(1.0).asin();
    let span_deg = (a1 - a0).to_degrees();
    let arc_n = ((span_deg / 3.0) as usize).max(6);
    const K: usize = 6;

    let chain = |rho: f32, toward: f32| {
        let rc = rc.min(rho * ((a1 - a0) / 2.0 - (g / rho).min(1.0).asin()).max(0.0));
        let (c0, c1) = (side(a0, 1.0, rho), side(a1, -1.0, rho));
        let (m0, m1) = (side(a0, 1.0, (r_in + r_out) / 2.0), side(a1, -1.0, (r_in + r_out) / 2.0));
        let (th0, th1) = (arc_angle(a0, 1.0, rho) + rc / rho, arc_angle(a1, -1.0, rho) - rc / rho);
        let arc = |t: f32| c + Vec2::angled(th0 + (th1 - th0) * t) * rho;
        // Points on each side a corner-radius away from the corner, toward
        // the middle of the side.
        let p0 = c0 + (m0 - c0).normalized() * rc * toward.abs();
        let p1 = c1 + (m1 - c1).normalized() * rc * toward.abs();
        let bez = |a: Pos2, ctrl: Pos2, b: Pos2, t: f32| {
            let u = 1.0 - t;
            pos2(
                u * u * a.x + 2.0 * u * t * ctrl.x + t * t * b.x,
                u * u * a.y + 2.0 * u * t * ctrl.y + t * t * b.y,
            )
        };
        let mut pts = Vec::with_capacity(4 * K + arc_n + 1);
        for k in 0..K {
            pts.push(m0 + (p0 - m0) * (k as f32 / K as f32));
        }
        for k in 0..K {
            pts.push(bez(p0, c0, arc(0.0), k as f32 / K as f32));
        }
        for k in 0..=arc_n {
            pts.push(arc(k as f32 / arc_n as f32));
        }
        for k in 1..=K {
            pts.push(bez(arc(1.0), c1, p1, k as f32 / K as f32));
        }
        for k in 1..=K {
            pts.push(p1 + (m1 - p1) * (k as f32 / K as f32));
        }
        pts
    };
    (chain(r_out, 1.0), chain(r_in, 1.0))
}

/// Filled rounded donut sector with an anti-aliased outline. A span of a
/// full turn draws a plain ring.
pub fn sector(painter: &Painter, c: Pos2, a0: f32, a1: f32, radii: (f32, f32), gap: f32, corner: f32, fill: Color32, stroke: Stroke) {
    let (r_in, r_out) = radii;
    let (outer, inner) = if a1 - a0 >= TAU - 1e-3 {
        let n = 96;
        let ring = |r: f32| (0..=n).map(|k| c + Vec2::angled(TAU * k as f32 / n as f32) * r).collect::<Vec<_>>();
        (ring(r_out), ring(r_in))
    } else {
        sector_chains(c, a0, a1, r_in, r_out, gap, corner)
    };
    let mut mesh = Mesh::default();
    for (o, i) in outer.iter().zip(&inner) {
        mesh.colored_vertex(*o, fill);
        mesh.colored_vertex(*i, fill);
    }
    for k in 0..outer.len() as u32 - 1 {
        let b = k * 2;
        mesh.add_triangle(b, b + 1, b + 2);
        mesh.add_triangle(b + 1, b + 3, b + 2);
    }
    painter.add(Shape::mesh(mesh));
    // The outline also anti-aliases the mesh edge; use the fill colour when
    // there is no visible border.
    let line = if stroke.width > 0.0 { stroke } else { Stroke::new(1.0, fill) };
    let mut outline = outer;
    outline.extend(inner.into_iter().rev());
    painter.add(PathShape::closed_line(outline, PathStroke::from(line)));
}

/// Soft dark halo that keeps the menu readable on any wallpaper.
fn halo(painter: &Painter, c: Pos2, r0: f32, r1: f32, alpha: f32) {
    let n = 96;
    let mut mesh = Mesh::default();
    let inner = Color32::from_black_alpha((110.0 * alpha) as u8);
    for k in 0..=n {
        let dir = Vec2::angled(TAU * k as f32 / n as f32);
        mesh.colored_vertex(c + dir * r0, inner);
        mesh.colored_vertex(c + dir * r1, Color32::TRANSPARENT);
    }
    mesh.colored_vertex(c, inner);
    let center = (2 * (n + 1)) as u32;
    for k in 0..n as u32 {
        let b = k * 2;
        mesh.add_triangle(b, b + 1, b + 2);
        mesh.add_triangle(b + 1, b + 3, b + 2);
        mesh.add_triangle(center, b, b + 2);
    }
    painter.add(Shape::mesh(mesh));
}

// ----------------------------------------------------------------- labels --

/// Ring text sizes tried in turn, as fractions of the full size. A ring
/// shares one size so siblings read alike; 0.84 keeps 12.5 pt at 10.5.
const SHRINK: [f32; 4] = [1.0, 0.94, 0.88, 0.84];
/// Outer-ring items are drawn this much smaller than inner-ring ones.
const OUTER_CONTENT: f32 = 0.86;
/// Clearance between a label and its wedge's edges, at scale 1.
const LABEL_INSET: f32 = 6.0;
const ICON_SIZE: f32 = 19.0;
const ICON_GAP: f32 = 4.0;
const DOT_GAP: f32 = 4.0;
const DOT_R: f32 = 1.8;

/// Area a label must stay in: a ring, cut to a wedge when `edges` holds its
/// edge angles and the straight gap between wedges.
#[derive(Clone, Copy)]
struct Region {
    r_in: f32,
    r_out: f32,
    edges: Option<(f32, f32, f32)>,
}

/// A wedge's region and its content centre, relative to the menu centre.
struct Slot {
    region: Region,
    at: Vec2,
}

/// Half-width of the widest level box of half-height `hh` centred on `p`
/// that stays `inset` inside `region`; 0 when not even a sliver fits.
/// Corners bound the outer arc and the straight edges; the closest point
/// bounds the inner arc, the one side that curves into the box.
fn room(region: &Region, p: Vec2, hh: f32, inset: f32) -> f32 {
    let fits = |hw: f32| {
        let corners = [vec2(-hw, -hh), vec2(hw, -hh), vec2(-hw, hh), vec2(hw, hh)].map(|d| p + d);
        if corners.iter().any(|q| q.length() > region.r_out - inset) {
            return false;
        }
        let nearest = vec2(0f32.clamp(p.x - hw, p.x + hw), 0f32.clamp(p.y - hh, p.y + hh));
        if region.r_in > 0.0 && nearest.length() < region.r_in + inset {
            return false;
        }
        region.edges.is_none_or(|(a0, a1, gap)| {
            let (n0, n1) = (Vec2::angled(a0 + PI / 2.0), Vec2::angled(a1 - PI / 2.0));
            corners.iter().all(|q| q.dot(n0) >= gap / 2.0 + inset && q.dot(n1) >= gap / 2.0 + inset)
        })
    };
    if !fits(0.0) {
        return 0.0;
    }
    let (mut lo, mut hi) = (0.0, region.r_out);
    for _ in 0..16 {
        let mid = (lo + hi) / 2.0;
        if fits(mid) { lo = mid } else { hi = mid }
    }
    lo
}

/// Distance from the centre along `slot`'s centre line where a box of
/// half-height `hh` has the most room, and that half-width. Wedges widen
/// outward, so a thin one has more room past its middle.
fn widest(slot: &Slot, hh: f32, inset: f32) -> (f32, f32) {
    let Region { r_in, r_out, .. } = slot.region;
    let mut best = (slot.at.length(), room(&slot.region, slot.at, hh, inset));
    for k in 0..=16 {
        let r = r_in + (r_out - r_in) * k as f32 / 16.0;
        let w = room(&slot.region, slot.at.normalized() * r, hh, inset);
        if w > best.1 + 0.5 {
            best = (r, w);
        }
    }
    best
}

fn inner_slots(g: &Geometry, n: usize, s: f32) -> Vec<Slot> {
    let mid = (g.inner.0 + g.inner.1) / 2.0 * s;
    let step = g.span(n);
    (0..n)
        .map(|i| {
            let a = g.angle(i, n);
            // A lone item is a whole ring; its content sits at the top.
            let edges = (n > 1).then_some((a - step / 2.0, a + step / 2.0, g.gap * s));
            let at = if n == 1 { vec2(0.0, -mid) } else { Vec2::angled(a) * mid };
            Slot { region: Region { r_in: g.inner.0 * s, r_out: g.inner.1 * s, edges }, at }
        })
        .collect()
}

fn outer_slots(g: &Geometry, parent: usize, n: usize, children: usize, s: f32) -> Vec<Slot> {
    let (start, each) = g.outer_layout(parent, n, children);
    let mid = (g.outer.0 + g.outer.1) / 2.0 * s;
    (0..children)
        .map(|j| {
            let a0 = start + each * j as f32;
            let region = Region { r_in: g.outer.0 * s, r_out: g.outer.1 * s, edges: Some((a0, a0 + each, g.gap * s)) };
            Slot { region, at: Vec2::angled(a0 + each / 2.0) * mid }
        })
        .collect()
}

/// `text` centred on x = 0, coloured when painted.
fn centred(painter: &Painter, text: String, font: FontId) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text, font, Color32::PLACEHOLDER, f32::INFINITY);
    job.halign = egui::Align::Center;
    painter.layout_job(job)
}

/// One centred line cut with an ellipsis at `width`.
fn elide(painter: &Painter, text: &str, font: FontId, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), font, Color32::PLACEHOLDER);
    job.wrap = TextWrapping { max_width: width.max(10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    job.halign = egui::Align::Center;
    painter.layout_job(job)
}

/// `text` whole at `font`, on one line or else two balanced lines, if that
/// is no wider than `width` allows for its height.
fn try_fit(painter: &Painter, text: &str, font: &FontId, width: impl Fn(f32) -> f32) -> Option<Arc<Galley>> {
    let fits = |g: &Galley| g.size().x <= width(g.size().y) + 0.5;
    let one = centred(painter, text.to_string(), font.clone());
    if fits(&one) {
        return Some(one);
    }
    // Lines break at spaces only: Thai puts none between words, and cutting
    // a word in two reads worse than a smaller size or an ellipsis.
    let two = text
        .match_indices(' ')
        .map(|(i, _)| centred(painter, format!("{}\n{}", text[..i].trim_end(), text[i + 1..].trim_start()), font.clone()))
        .min_by(|a, b| a.size().x.total_cmp(&b.size().x))?;
    fits(&two).then_some(two)
}

/// Paints `galley` (laid out by `centred` or `elide`) with its top centre at `top`.
fn paint_centred(painter: &Painter, top: Pos2, galley: Arc<Galley>, color: Color32) {
    let at = pos2(top.x - galley.rect.center().x, top.y - galley.rect.min.y);
    painter.galley(at, galley, color);
}

/// A wedge's icon and label, sized to its wedge.
struct Fitted {
    icon: Option<char>,
    label: Option<Arc<Galley>>,
    submenu: bool,
    /// Content centre relative to the menu centre: the middle of the wedge,
    /// or further out where a label needs the room.
    at: Vec2,
    /// Part of the name is cut off, or it didn't fit at all.
    truncated: bool,
    s: f32,
}

impl Fitted {
    /// Icon, label and submenu dot stacked and centred on `pos` as a block,
    /// so content of any height sits in the middle of its wedge.
    fn paint(&self, painter: &Painter, pos: Pos2, color: Color32) {
        let s = self.s;
        let label_h = self.label.as_ref().map_or(0.0, |g| g.size().y);
        let mut h = label_h;
        if self.icon.is_some() {
            h += ICON_SIZE * s + if self.label.is_some() { ICON_GAP * s } else { 0.0 };
        }
        if self.submenu {
            h += (DOT_GAP + 2.0 * DOT_R) * s;
        }
        let mut y = pos.y - h / 2.0;
        if let Some(glyph) = self.icon {
            painter.text(pos2(pos.x, y + ICON_SIZE * s / 2.0), Align2::CENTER_CENTER, glyph, icon_font(ICON_SIZE * s), color);
            y += ICON_SIZE * s + if self.label.is_some() { ICON_GAP * s } else { 0.0 };
        }
        if let Some(label) = &self.label {
            paint_centred(painter, pos2(pos.x, y), label.clone(), color);
            y += label_h;
        }
        if self.submenu {
            painter.circle_filled(pos2(pos.x, y + (DOT_GAP + DOT_R) * s), DOT_R * s, color.gamma_multiply(0.7));
        }
    }
}

/// Fits a ring's labels into their slots. Every label gets the largest
/// shared size at which all of them fit whole, one or two lines each; at
/// the smallest size, what still doesn't fit is cut with an ellipsis (the
/// hub shows the full name), or dropped beside an icon when only a
/// character or two would show.
fn fit_ring(painter: &Painter, items: &[Node], slots: &[Slot], s: f32) -> Vec<Fitted> {
    let inset = LABEL_INSET * s;
    let icon = |node: &Node| icon_glyph(&node.icon);
    let font = |node: &Node, f: f32| FontId::proportional(if icon(node).is_some() { 12.5 } else { 17.0 } * f * s);
    // Height the label shares its wedge with.
    let extra = |node: &Node| {
        let icon_h = if icon(node).is_some() { (ICON_SIZE + ICON_GAP) * s } else { 0.0 };
        icon_h + if node.action.is_menu() { (DOT_GAP + 2.0 * DOT_R) * s } else { 0.0 }
    };
    let width = |node: &Node, slot: &Slot, h: f32| 2.0 * widest(slot, (h + extra(node)) / 2.0, inset).1;
    let attempt = |f: f32| -> Vec<Option<Arc<Galley>>> {
        items
            .iter()
            .zip(slots)
            .map(|(node, slot)| match node.label.trim() {
                "" => None,
                text => try_fit(painter, text, &font(node, f), |h| width(node, slot, h)),
            })
            .collect()
    };
    let mut scale = SHRINK[0];
    let mut fitted = attempt(scale);
    for f in &SHRINK[1..] {
        if items.iter().zip(&fitted).all(|(n, g)| g.is_some() || n.label.trim().is_empty()) {
            break;
        }
        scale = *f;
        fitted = attempt(scale);
    }
    items
        .iter()
        .zip(slots)
        .zip(fitted)
        .map(|((node, slot), galley)| {
            let text = node.label.trim();
            let (label, truncated) = match galley {
                Some(g) => (Some(g), false),
                None if text.is_empty() => (None, false),
                None => {
                    let font = font(node, scale);
                    let h = centred(painter, text.to_string(), font.clone()).size().y;
                    let w = width(node, slot, h);
                    let keep = icon(node).is_none() || w >= 2.0 * font.size;
                    (keep.then(|| elide(painter, text, font, w)), true)
                }
            };
            // Labels stay in the middle of their wedges, in line with their
            // siblings, unless they only fit further out.
            let at = match &label {
                Some(g) if g.size().x > 2.0 * room(&slot.region, slot.at, (g.size().y + extra(node)) / 2.0, inset) + 0.5 => {
                    slot.at.normalized() * widest(slot, (g.size().y + extra(node)) / 2.0, inset).0
                }
                _ => slot.at,
            };
            Fitted { icon: icon(node), label, submenu: node.action.is_menu(), at, truncated, s }
        })
        .collect()
}

/// Whether the item at `path`, named `label`, would show cut short in the
/// menu: in its own ring, or previewed in its parent's outer ring.
pub fn label_truncated(painter: &Painter, menu: &MenuConfig, path: &[usize], label: &str) -> bool {
    let g = Geometry::default();
    let Some((&i, parent)) = path.split_last() else { return false };
    let mut items = menu.level(parent).to_vec();
    let Some(node) = items.get_mut(i) else { return false };
    node.label = label.to_string();
    let cut = |fitted: Vec<Fitted>| fitted.get(i).is_some_and(|f| f.truncated);
    let mut truncated = cut(fit_ring(painter, &items, &inner_slots(&g, items.len(), 1.0), 1.0));
    if let Some((&p, grand)) = parent.split_last() {
        let slots = outer_slots(&g, p, menu.level(grand).len(), items.len(), 1.0);
        truncated |= cut(fit_ring(painter, &items, &slots, OUTER_CONTENT));
    }
    truncated
}

fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

// ------------------------------------------------------------- navigation --

/// Where the user is in the menu and what is highlighted.
#[derive(Debug, Clone, Default)]
pub struct Nav {
    /// Submenu indices from the top level; empty at the top.
    pub path: Vec<usize>,
    pub highlight: Option<Target>,
    /// Time the level last changed and whether it went deeper.
    pub level_changed: Option<(f64, bool)>,
}

/// What activating a target did.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Run(Node),
    Entered,
    Back,
    Close,
    Nothing,
}

impl Nav {
    pub fn activate(&mut self, menu: &MenuConfig, target: Option<Target>, now: f64) -> Outcome {
        let items = menu.level(&self.path);
        let (node, enter): (Option<&Node>, Vec<usize>) = match target {
            None => return Outcome::Nothing,
            Some(Target::Hub) => return self.back(now),
            Some(Target::Inner(i)) => (items.get(i), vec![i]),
            Some(Target::Outer(p, j)) => (items.get(p).and_then(|n| n.action.children().get(j)), vec![p, j]),
        };
        let Some(node) = node else { return Outcome::Nothing };
        if node.action.is_menu() {
            self.path.extend(enter);
            self.highlight = None;
            self.level_changed = Some((now, true));
            Outcome::Entered
        } else {
            Outcome::Run(node.clone())
        }
    }

    pub fn back(&mut self, now: f64) -> Outcome {
        let Some(left) = self.path.pop() else { return Outcome::Close };
        self.highlight = Some(Target::Inner(left));
        self.level_changed = Some((now, false));
        Outcome::Back
    }

    /// Moves the highlight one item clockwise (`step` = 1) or back (-1),
    /// within the outer ring when that is where the highlight is.
    pub fn step(&mut self, menu: &MenuConfig, step: i32) {
        let items = menu.level(&self.path);
        let n = items.len() as i32;
        if n == 0 {
            return;
        }
        let wrap = |i: i32, n: i32| i.rem_euclid(n) as usize;
        self.highlight = Some(match self.highlight {
            Some(Target::Outer(p, j)) => {
                let m = items.get(p).map_or(1, |n| n.action.children().len().max(1)) as i32;
                Target::Outer(p, wrap(j as i32 + step, m))
            }
            Some(Target::Inner(i)) => Target::Inner(wrap(i as i32 + step, n)),
            _ => Target::Inner(if step > 0 { 0 } else { (n - 1) as usize }),
        });
    }
}

// --------------------------------------------------------------- painting --

/// Everything `paint` needs besides the painter.
pub struct View<'a> {
    pub menu: &'a MenuConfig,
    pub nav: &'a Nav,
    pub center: Pos2,
    pub scale: f32,
    /// 0 → invisible, 1 → fully open; drives the open/close animation.
    pub open: f32,
    pub time: f64,
    pub animate: bool,
    pub lang: Lang,
    /// Item shown as selected for editing, drawn with an accent outline.
    pub selected: Option<Target>,
    pub id: Id,
}

pub fn paint(ctx: &egui::Context, painter: &Painter, view: &View) {
    let g = Geometry::default();
    let items = view.menu.level(&view.nav.path);
    let n = items.len();
    let open = ease_out(view.open);
    let fade = |c: Color32| c.gamma_multiply(view.open.clamp(0.0, 1.0));

    // Level change: the new ring grows out of (or settles into) place.
    let mut level_t = 1.0;
    let mut level_from = 1.0;
    if let Some((at, deeper)) = view.nav.level_changed {
        level_t = if view.animate { ease_out(((view.time - at) / 0.2) as f32) } else { 1.0 };
        level_from = if deeper { 0.86 } else { 1.1 };
        if level_t < 1.0 {
            ctx.request_repaint();
        }
    }
    let s = view.scale * (0.88 + 0.12 * open);
    let ring_s = s * (level_from + (1.0 - level_from) * level_t);
    let ring_fade = |c: Color32| fade(c).gamma_multiply(0.25 + 0.75 * level_t);
    let c = view.center;
    let anim = |key: &str, i: usize, on: bool, secs: f32| {
        let id = view.id.with((key, view.nav.path.len(), i));
        if view.animate { ctx.animate_bool_with_time(id, on, secs) } else if on { 1.0 } else { 0.0 }
    };

    let preview_parent = match view.nav.highlight {
        Some(Target::Inner(p) | Target::Outer(p, _)) if items.get(p).is_some_and(|n| n.action.is_menu()) => Some(p),
        _ => None,
    };
    let outer_t = anim("outer", preview_parent.unwrap_or(usize::MAX), preview_parent.is_some(), 0.2);
    let extent = if preview_parent.is_some() { g.outer.1 } else { g.inner.1 };
    halo(painter, c, g.hub * s, (extent + 40.0) * s, view.open.clamp(0.0, 1.0));

    // Outer ring: children of the highlighted submenu, expanding outward.
    if let Some(p) = preview_parent {
        let children = items[p].action.children();
        let (start, each) = g.outer_layout(p, n, children.len());
        let grow = ease_out(outer_t);
        let r_out = g.outer.0 + (g.outer.1 - g.outer.0) * grow;
        // Fitted to the full-grown ring so sizes hold still while it grows.
        let fitted = fit_ring(painter, children, &outer_slots(&g, p, n, children.len(), s), s * OUTER_CONTENT);
        for (j, content) in fitted.iter().enumerate() {
            let a0 = start + each * j as f32;
            let on = view.nav.highlight == Some(Target::Outer(p, j));
            let h = anim("child", p * 100 + j, on, 0.12);
            let fill = ring_fade(blend(colors::SEGMENT, colors::ACCENT, h)).gamma_multiply(grow);
            let stroke = Stroke::new(1.0, ring_fade(blend(colors::BORDER, colors::ACCENT, h)).gamma_multiply(grow));
            let radii = (g.outer.0 * ring_s, r_out * ring_s);
            sector(painter, c, a0, a0 + each, radii, g.gap * s, g.corner * s, fill, stroke);
            if view.selected == Some(Target::Outer(p, j)) {
                sector(painter, c, a0, a0 + each, radii, g.gap * s, g.corner * s, Color32::TRANSPARENT, Stroke::new(2.0, colors::ACCENT));
            }
            let mid = (g.outer.0 + r_out) / 2.0 * ring_s;
            let fg = ring_fade(blend(colors::TEXT, colors::ON_ACCENT, h)).gamma_multiply(grow);
            // Moves out with the growing ring from where it is fitted.
            let fitted_mid = (g.outer.0 + g.outer.1) / 2.0 * s;
            content.paint(painter, c + content.at * (mid / fitted_mid), fg);
        }
    }

    // Inner ring: the current level.
    let step = g.span(n);
    let slots = inner_slots(&g, n, s);
    let fitted = fit_ring(painter, items, &slots, s);
    for (i, content) in fitted.iter().enumerate() {
        let a = g.angle(i, n);
        let a0 = a - step / 2.0;
        let on = matches!(view.nav.highlight, Some(Target::Inner(x)) if x == i);
        let parent_of_outer = matches!(view.nav.highlight, Some(Target::Outer(x, _)) if x == i);
        let h = anim("item", i, on, 0.15);
        let base = if parent_of_outer { blend(colors::SEGMENT, colors::ACCENT, 0.22) } else { colors::SEGMENT };
        let fill = ring_fade(blend(base, colors::ACCENT, h));
        let border = if parent_of_outer { blend(colors::BORDER, colors::ACCENT, 0.6) } else { colors::BORDER };
        let stroke = Stroke::new(1.0, ring_fade(blend(border, colors::ACCENT, h)));
        let radii = (g.inner.0 * ring_s, g.inner.1 * ring_s);
        sector(painter, c, a0, a0 + step, radii, g.gap * s, g.corner * s, fill, stroke);
        if view.selected == Some(Target::Inner(i)) {
            sector(painter, c, a0, a0 + step, radii, g.gap * s, g.corner * s, Color32::TRANSPARENT, Stroke::new(2.0, colors::ACCENT));
        }
        let fg = ring_fade(blend(colors::TEXT, colors::ON_ACCENT, h));
        content.paint(painter, c + content.at * (ring_s / s), fg);
    }

    hub(painter, view, items, s, fade);
}

fn hub(painter: &Painter, view: &View, items: &[Node], s: f32, fade: impl Fn(Color32) -> Color32) {
    let g = Geometry::default();
    let c = view.center;
    let at_top = view.nav.path.is_empty();
    let on_hub = view.nav.highlight == Some(Target::Hub);
    painter.circle(c, g.hub * s, fade(if on_hub { blend(colors::HUB, colors::SEGMENT, 0.8) } else { colors::HUB }), Stroke::new(1.0, fade(colors::BORDER)));
    let width = (g.hub * 2.0 - 18.0) * s;

    let highlighted = match view.nav.highlight {
        Some(Target::Inner(i)) => items.get(i),
        Some(Target::Outer(p, j)) => items.get(p).and_then(|n| n.action.children().get(j)),
        _ => None,
    };
    if let Some(node) = highlighted {
        // The full name of a wedge cut short: shrunk or on two lines before
        // it too takes an ellipsis, with the action's detail under it.
        let disc = Region { r_in: 0.0, r_out: g.hub * s, edges: None };
        let room = |h: f32| 2.0 * room(&disc, Vec2::ZERO, h / 2.0, LABEL_INSET * s);
        let detail_font = FontId::proportional(10.5 * s);
        let detail_text = node.action.detail(view.lang);
        let detail_h = centred(painter, detail_text.clone(), detail_font.clone()).size().y;
        let label = node.label.trim();
        let title = [1.0, 0.92, 0.85]
            .iter()
            .find_map(|f| try_fit(painter, label, &crate::theme::semibold(13.0 * f * s), |h| room(h + detail_h)))
            .unwrap_or_else(|| {
                let font = crate::theme::semibold(13.0 * 0.85 * s);
                let h = centred(painter, label.to_string(), font.clone()).size().y;
                elide(painter, label, font, room(h + detail_h))
            });
        let detail = elide(painter, &detail_text, detail_font, room(title.size().y + detail_h));
        let top = c.y - (title.size().y + detail.size().y) / 2.0;
        let title_h = title.size().y;
        paint_centred(painter, pos2(c.x, top), title, fade(colors::TEXT));
        paint_centred(painter, pos2(c.x, top + title_h), detail, fade(colors::TEXT_SECONDARY));
        return;
    }
    if at_top {
        // The knob itself: a ring with a pointer notch, in the accent.
        let ring = fade(colors::ACCENT);
        painter.circle_stroke(c, 15.0 * s, Stroke::new(2.0 * s, ring));
        painter.line_segment([c + vec2(0.0, -7.0 * s), c + vec2(0.0, -12.0 * s)], Stroke::new(2.0 * s, ring));
        let caption = if on_hub { view.lang.pick("Close", "ปิด") } else { "KB1K" };
        let label = elide(painter, caption, FontId::proportional(10.5 * s), width);
        paint_centred(painter, c + vec2(0.0, 22.0 * s), label, fade(colors::TEXT_SECONDARY));
    } else {
        let parent = view.menu.node(&view.nav.path).map_or("", |n| n.label.as_str());
        let color = fade(if on_hub { colors::ACCENT } else { colors::TEXT });
        painter.text(c - vec2(0.0, 9.0 * s), Align2::CENTER_CENTER, ICON_BACK, icon_font(16.0 * s), color);
        let label = elide(painter, parent.trim(), FontId::proportional(11.5 * s), width);
        paint_centred(painter, c + vec2(0.0, 6.0 * s), label, fade(colors::TEXT_SECONDARY));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_room_follows_wedge_shape() {
        let g = Geometry::default();
        let slots = inner_slots(&g, 12, 1.0);
        let width = |i: usize| 2.0 * room(&slots[i].region, slots[i].at, 15.0, LABEL_INSET);
        // A level line crosses the top wedge along its narrow chord but the
        // side wedge along its depth.
        assert!(width(0) > 10.0 && width(0) < 45.0, "{}", width(0));
        assert!((width(3) - width(9)).abs() < 0.5);
        // Further out the wedge is wider.
        let (r, hw) = widest(&slots[0], 15.0, LABEL_INSET);
        assert!(r > slots[0].at.length() && 2.0 * hw > width(0) + 10.0, "{r} {hw}");
        // Too tall for the ring: no room at all.
        assert_eq!(room(&slots[3].region, slots[3].at, 60.0, LABEL_INSET), 0.0);
        let lone = inner_slots(&g, 1, 1.0);
        assert!(room(&lone[0].region, lone[0].at, 15.0, LABEL_INSET) > 50.0);
    }

    #[test]
    fn parses_shortcuts() {
        assert_eq!(parse_keys("ctrl+shift+s").unwrap(), vec![0x11, 0x10, 0x53]);
        assert_eq!(parse_keys("Shift + Win + S").unwrap(), vec![0x10, 0x5B, 0x53]);
        assert_eq!(keys_label(&parse_keys("win+left").unwrap()), "Win + Left");
        assert_eq!(parse_keys("F20").unwrap(), vec![0x83]);
        assert_eq!(parse_keys("PlayPause").unwrap(), vec![0xB3]);
        assert_eq!(parse_keys("Win+.").unwrap(), vec![0x5B, 0xBE]);
        assert_eq!(split_keys("ctrl+alt+shift+c"), Some(([true, true, true, false], Some(0x43))));
        assert_eq!(join_keys([true, true, true, false], Some(0x43)), "Ctrl+Shift+Alt+C");
        assert_eq!(split_keys("Ctrl+K+C"), None);
        assert_eq!(egui_key_code(egui::Key::ArrowLeft), Some(0x25));
        assert_eq!(egui_key_code(egui::Key::F13), Some(0x7C));
        assert!(parse_keys("Ctrl+Nope").is_err());
        assert!(parse_keys("").is_err());
    }

    #[test]
    fn default_menu_round_trips_and_parses() {
        let cfg = MenuConfig::default_for(Lang::En);
        let json = serde_json::to_string(&cfg).unwrap();
        assert_eq!(serde_json::from_str::<MenuConfig>(&json).unwrap(), cfg);
        fn check(items: &[Node]) {
            assert!(items.len() <= MAX_ITEMS);
            for n in items {
                if let Action::Keys { keys } = &n.action {
                    parse_keys(keys).unwrap();
                }
                assert!(n.icon.is_empty() || icon_glyph(&n.icon).is_some(), "icon {}", n.icon);
                check(n.action.children());
            }
        }
        check(&cfg.items);
    }

    #[test]
    fn direction_picks_the_wedge() {
        let g = Geometry::default();
        let cfg = MenuConfig::default_for(Lang::En);
        let items = &cfg.items;
        assert_eq!(hit_test(&g, items, vec2(0.0, -100.0), None), Some(Target::Inner(0)));
        assert_eq!(hit_test(&g, items, vec2(100.0, -50.0), None), Some(Target::Inner(1)));
        assert_eq!(hit_test(&g, items, vec2(5.0, 5.0), None), Some(Target::Hub));
        // Straight up past the inner ring lands in the first item's children.
        assert!(matches!(hit_test(&g, items, vec2(0.0, -190.0), None), Some(Target::Outer(0, _))));
    }

    #[test]
    fn navigation_enters_and_backs_out() {
        let cfg = MenuConfig::default_for(Lang::En);
        let mut nav = Nav::default();
        assert_eq!(nav.activate(&cfg, Some(Target::Inner(3)), 0.0), Outcome::Entered);
        assert_eq!(nav.path, vec![3]);
        assert_eq!(nav.activate(&cfg, Some(Target::Inner(1)), 0.0), Outcome::Entered);
        assert_eq!(cfg.level(&nav.path).len(), 6);
        assert!(matches!(nav.activate(&cfg, Some(Target::Inner(0)), 0.0), Outcome::Run(_)));
        assert_eq!(nav.back(0.0), Outcome::Back);
        assert_eq!(nav.back(0.0), Outcome::Back);
        assert_eq!(nav.back(0.0), Outcome::Close);
        // Backing out highlights the submenu just left; stepping wraps.
        assert_eq!(nav.highlight, Some(Target::Inner(3)));
        nav.highlight = None;
        nav.step(&cfg, -1);
        assert_eq!(nav.highlight, Some(Target::Inner(5)));
    }
}
