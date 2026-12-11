//! Look of the app, taken from Pictogram Screen's settings window (`ui.css`,
//! `settings.css`): neutral surfaces, pill controls, one blue accent, and
//! light or dark following Windows.

use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Theme};

pub struct Palette {
    pub background: Color32,
    pub sidebar: Color32,
    pub surface: Color32,
    pub surface_subtle: Color32,
    pub hover: Color32,
    pub foreground: Color32,
    pub text_secondary: Color32,
    pub muted: Color32,
    pub border: Color32,
    pub input: Color32,
    pub input_hover: Color32,
    pub input_background: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_border: Color32,
    pub primary: Color32,
    pub primary_hover: Color32,
    pub primary_pressed: Color32,
    pub control: Color32,
    pub control_hover: Color32,
    pub control_active: Color32,
    pub error: Color32,
    pub success: Color32,
    pub shadow: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub const LIGHT: Palette = Palette {
    background: hex(0xfafafa),
    sidebar: hex(0xf5f5f5),
    surface: hex(0xffffff),
    surface_subtle: hex(0xf1f1f1),
    hover: hex(0xeaeaea),
    foreground: hex(0x191919),
    text_secondary: hex(0x464646),
    muted: hex(0x676767),
    border: hex(0xe0e0e0),
    input: hex(0xd6d6d6),
    input_hover: hex(0xa4a4a4),
    input_background: hex(0xffffff),
    accent: hex(0x1d5fbf),
    accent_soft: hex(0xe8f0fd),
    accent_border: hex(0xb9d3f8),
    primary: hex(0x2f80ed),
    primary_hover: hex(0x2a73d5),
    primary_pressed: hex(0x2466c0),
    control: hex(0xf1f1f1),
    control_hover: hex(0xe6e6e6),
    control_active: hex(0xdcdcdc),
    error: hex(0xa52842),
    success: hex(0x2e9e5b),
    shadow: Color32::from_black_alpha(15),
};

pub const DARK: Palette = Palette {
    background: hex(0x191919),
    sidebar: hex(0x1f1f1f),
    surface: hex(0x242424),
    surface_subtle: hex(0x242424),
    hover: hex(0x353535),
    foreground: hex(0xfafafa),
    text_secondary: hex(0xd6d6d6),
    muted: hex(0xa4a4a4),
    border: hex(0x353535),
    input: hex(0x464646),
    input_hover: hex(0x676767),
    input_background: hex(0x191919),
    accent: hex(0x8dbbf7),
    accent_soft: hex(0x15304f),
    accent_border: hex(0x24508a),
    primary: hex(0x2f80ed),
    primary_hover: hex(0x2a73d5),
    primary_pressed: hex(0x2466c0),
    control: Color32::from_rgba_premultiplied(31, 31, 31, 31),
    control_hover: Color32::from_rgba_premultiplied(51, 51, 51, 51),
    control_active: Color32::from_rgba_premultiplied(41, 41, 41, 41),
    error: hex(0xff8a9b),
    success: hex(0x5cc98a),
    shadow: Color32::from_black_alpha(38),
};

pub fn palette(ui: &egui::Ui) -> &'static Palette {
    if ui.visuals().dark_mode { &DARK } else { &LIGHT }
}

/// Fully rounded ends for controls up to 40 px tall (`--radius-full`).
pub const PILL: CornerRadius = CornerRadius::same(20);
pub const CARD_RADIUS: CornerRadius = CornerRadius::same(16);
pub const KEY_RADIUS: CornerRadius = CornerRadius::same(12);

/// Bundled semibold face, used for headings and selected items.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    for (theme, p) in [(Theme::Light, &LIGHT), (Theme::Dark, &DARK)] {
        ctx.style_mut_of(theme, |style| {
            let v = &mut style.visuals;
            v.panel_fill = p.background;
            v.window_fill = p.surface;
            v.window_stroke = Stroke::new(1.0, p.border);
            v.window_corner_radius = CornerRadius::same(12);
            v.menu_corner_radius = CornerRadius::same(12);
            v.window_shadow = Shadow { offset: [0, 6], blur: 24, spread: 0, color: p.shadow };
            v.popup_shadow = Shadow { offset: [0, 4], blur: 16, spread: 0, color: p.shadow };
            v.extreme_bg_color = p.input_background;
            v.text_edit_bg_color = Some(p.input_background);
            v.faint_bg_color = p.surface_subtle;
            v.hyperlink_color = p.accent;
            v.error_fg_color = p.error;
            v.warn_fg_color = p.primary;
            v.selection.bg_fill = p.accent_soft;
            v.selection.stroke = Stroke::new(1.0, p.accent);

            let w = &mut v.widgets;
            w.noninteractive.bg_fill = p.surface;
            w.noninteractive.weak_bg_fill = p.surface;
            w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
            w.noninteractive.fg_stroke = Stroke::new(1.0, p.foreground);
            w.noninteractive.corner_radius = CornerRadius::same(12);
            // Fields, selects and plain buttons share the bordered `.input`
            // look; the pill buttons in this module set their own fill.
            for (state, fill, stroke) in [
                (&mut w.inactive, p.control, p.input),
                (&mut w.hovered, p.control_hover, p.input_hover),
                (&mut w.active, p.control_active, p.primary),
                (&mut w.open, p.control_hover, p.primary),
            ] {
                state.bg_fill = fill;
                state.weak_bg_fill = p.input_background;
                state.bg_stroke = Stroke::new(1.0, stroke);
                state.fg_stroke = Stroke::new(1.0, p.foreground);
                state.corner_radius = CornerRadius::same(12);
                state.expansion = 0.0;
            }

            let s = &mut style.spacing;
            s.item_spacing = egui::vec2(8.0, 8.0);
            s.button_padding = egui::vec2(14.0, 6.0);
            s.interact_size.y = 32.0;
            s.menu_margin = Margin::same(6);
            s.window_margin = Margin::same(20);

            style.text_styles = [
                (TextStyle::Small, FontId::proportional(12.5)),
                (TextStyle::Body, FontId::proportional(14.0)),
                (TextStyle::Button, FontId::proportional(14.0)),
                (TextStyle::Monospace, FontId::monospace(13.0)),
                (TextStyle::Heading, semibold(24.0)),
            ]
            .into();
        });
    }
}

fn install_fonts(ctx: &egui::Context) {
    let add = |name: &str, bytes: &'static [u8], family: FontFamily, priority: FontPriority| {
        ctx.add_font(FontInsert::new(
            name,
            egui::FontData::from_static(bytes),
            vec![InsertFontFamily { family, priority }],
        ));
    };
    let geist = include_bytes!("../assets/fonts/Geist.ttf");
    let plex = include_bytes!("../assets/fonts/IBMPlexSansThai-Regular.ttf");
    let plex_semibold = include_bytes!("../assets/fonts/IBMPlexSansThai-SemiBold.ttf");

    // Pictogram's stack: Geist, then IBM Plex Sans Thai for Thai script.
    add("plex", plex, FontFamily::Proportional, FontPriority::Highest);
    add("geist", geist, FontFamily::Proportional, FontPriority::Highest);
    add("plex", plex, FontFamily::Monospace, FontPriority::Lowest);
    add("plex-semibold", plex_semibold, FontFamily::Name("semibold".into()), FontPriority::Highest);

    // Symbols such as the knob arrows come from Windows' symbol font.
    let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
    if let Ok(bytes) = std::fs::read(dir.join("Fonts").join("seguisym.ttf")) {
        let families = [FontFamily::Proportional, FontFamily::Monospace, FontFamily::Name("semibold".into())]
            .map(|family| InsertFontFamily { family, priority: FontPriority::Lowest });
        ctx.add_font(FontInsert::new("symbols", egui::FontData::from_owned(bytes), families.to_vec()));
    }
    // Radial menu icons: Segoe Fluent Icons (Windows 11), else MDL2 Assets.
    for file in ["SegoeIcons.ttf", "segmdl2.ttf"] {
        if let Ok(bytes) = std::fs::read(dir.join("Fonts").join(file)) {
            let family = InsertFontFamily { family: FontFamily::Name("icons".into()), priority: FontPriority::Highest };
            ctx.add_font(FontInsert::new("icons", egui::FontData::from_owned(bytes), vec![family]));
            break;
        }
    }
}

// ---------------------------------------------------------------- widgets --

/// Filled blue pill (`.button-primary`).
pub fn primary_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    let p = palette(ui);
    let fill = if enabled { p.primary } else { p.control };
    let color = if enabled { Color32::WHITE } else { p.muted };
    ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(text).color(color))
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(PILL)
            .min_size(egui::vec2(0.0, 36.0)),
    )
}

/// Grey pill (`.button-outline`).
pub fn outline_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let p = palette(ui);
    ui.add(
        egui::Button::new(egui::RichText::new(text).color(p.foreground))
            .fill(p.control)
            .stroke(Stroke::NONE)
            .corner_radius(PILL)
            .min_size(egui::vec2(0.0, 36.0)),
    )
}

/// Text-only pill (`.button-ghost`).
pub fn ghost_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let p = palette(ui);
    ui.add(
        egui::Button::new(egui::RichText::new(text).color(p.muted))
            .frame_when_inactive(false)
            .corner_radius(PILL)
            .min_size(egui::vec2(0.0, 36.0)),
    )
}

/// Pill group with one pressed option (`.settings-segmented`).
pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, options: &[(T, String)]) -> bool {
    let p = palette(ui);
    let mut changed = false;
    egui::Frame::new()
        .fill(p.surface_subtle)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(PILL)
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for (v, label) in options {
                    let on = *v == *value;
                    let text = if on {
                        egui::RichText::new(label).font(semibold(13.0)).color(p.foreground)
                    } else {
                        egui::RichText::new(label).size(13.0).color(p.muted)
                    };
                    let mut button = egui::Button::new(text)
                        .corner_radius(PILL)
                        .stroke(Stroke::NONE)
                        .min_size(egui::vec2(0.0, 28.0));
                    button = if on {
                        button.fill(if ui.visuals().dark_mode { p.hover } else { p.surface })
                    } else {
                        button.frame_when_inactive(false)
                    };
                    let resp = ui.add(button);
                    if on {
                        ui.painter().add(Shadow { offset: [0, 1], blur: 3, spread: 0, color: p.shadow }.as_shape(resp.rect, PILL));
                    }
                    if resp.clicked() && !on {
                        *value = *v;
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// Sidebar link (`.settings-nav-item`): accent pill when current.
pub fn nav_item(ui: &mut egui::Ui, current: bool, text: &str, enabled: bool) -> egui::Response {
    let p = palette(ui);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), egui::Sense::click());
    let resp = if enabled { resp } else { resp.on_hover_cursor(egui::CursorIcon::Default) };
    let (fill, color, font) = if current && enabled {
        (p.accent_soft, p.accent, semibold(14.0))
    } else if resp.hovered() && enabled {
        (p.hover, p.foreground, FontId::proportional(14.0))
    } else {
        (Color32::TRANSPARENT, if enabled { p.muted } else { p.input_hover }, FontId::proportional(14.0))
    };
    let painter = ui.painter();
    painter.rect_filled(rect, PILL, fill);
    painter.text(rect.left_center() + egui::vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, text, font, color);
    if enabled { resp } else { resp.with_new_rect(egui::Rect::NOTHING) }
}

/// Raised white panel (`.preview-card`).
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let p = palette(ui);
    egui::Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CARD_RADIUS)
        .shadow(Shadow { offset: [0, 6], blur: 24, spread: 0, color: p.shadow })
        .inner_margin(Margin::same(20))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Hint text under a heading (`.field-hint`).
pub fn hint(ui: &mut egui::Ui, text: &str) {
    let p = palette(ui);
    ui.label(egui::RichText::new(text).size(13.0).color(p.muted));
}

/// Dark rounded tile with the app glyph (`.brand-glyph`).
pub fn brand_glyph(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect(rect, 10.0, hex(0x111111), Stroke::new(1.0, Color32::from_rgba_premultiplied(30, 30, 30, 30)), egui::StrokeKind::Inside);
    let c = rect.center();
    for i in 0..3 {
        let x = c.x - 10.0 + i as f32 * 5.5;
        let fill = if i == 1 { hex(0x2f80ed) } else { Color32::WHITE };
        painter.rect_filled(egui::Rect::from_min_size(egui::pos2(x - 2.0, c.y - 3.0), egui::vec2(4.0, 6.0)), 1.0, fill);
    }
    painter.circle_filled(egui::pos2(c.x + 8.0, c.y), 4.5, Color32::WHITE);
    painter.circle_filled(egui::pos2(c.x + 8.0, c.y), 1.8, hex(0x111111));
}
