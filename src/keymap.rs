//! Human-readable meaning of key functions and lighting values, taken from
//! the parameter files the web configurator ships (`assets/param/*.json`).

use crate::i18n::Lang;
use crate::protocol::KeyFunction;

pub mod mode {
    pub const DEFAULT: u8 = 0;
    pub const KEYBOARD: u8 = 1;
    pub const MOUSE: u8 = 2;
    pub const MEDIA: u8 = 3;
    pub const PASSWORD: u8 = 8;
    pub const TAP_HOLD: u8 = 34;
    pub const TEXT: u8 = 48;
    pub const FN_HOLD: u8 = 128;
    pub const FN_SWITCH: u8 = 129;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    None,
    Keys,
    Mouse,
    Media,
    TapHold,
    Text,
    Password,
    FnHold,
    FnSwitch,
    Advanced,
}

impl ActionKind {
    pub const ALL: [ActionKind; 10] = [
        ActionKind::None,
        ActionKind::Keys,
        ActionKind::Media,
        ActionKind::Mouse,
        ActionKind::TapHold,
        ActionKind::Text,
        ActionKind::Password,
        ActionKind::FnHold,
        ActionKind::FnSwitch,
        ActionKind::Advanced,
    ];

    pub fn of(f: &KeyFunction) -> Self {
        match f.mode {
            mode::DEFAULT | mode::MEDIA if f.values == [0; 4] => ActionKind::None,
            mode::DEFAULT | mode::KEYBOARD => ActionKind::Keys,
            mode::MOUSE => ActionKind::Mouse,
            mode::MEDIA => ActionKind::Media,
            mode::TAP_HOLD => ActionKind::TapHold,
            mode::TEXT => ActionKind::Text,
            mode::PASSWORD => ActionKind::Password,
            mode::FN_HOLD => ActionKind::FnHold,
            mode::FN_SWITCH => ActionKind::FnSwitch,
            _ => ActionKind::Advanced,
        }
    }

    pub fn default_function(self) -> KeyFunction {
        let (mode, values) = match self {
            ActionKind::None | ActionKind::Advanced => (mode::DEFAULT, [0; 4]),
            ActionKind::Keys => (mode::KEYBOARD, [0; 4]),
            ActionKind::Mouse => (mode::MOUSE, [1, 0, 0, 0]),
            ActionKind::Media => (mode::MEDIA, [12, 0, 0, 0]),
            ActionKind::TapHold => (mode::TAP_HOLD, [0; 4]),
            ActionKind::Text => (mode::TEXT, [0; 4]),
            ActionKind::Password => (mode::PASSWORD, [0, 0, 2, 0]),
            ActionKind::FnHold => (mode::FN_HOLD, [1, 0, 0, 0]),
            ActionKind::FnSwitch => (mode::FN_SWITCH, [1, 0, 0, 0]),
        };
        KeyFunction { mode, values }
    }

    pub fn label(self, lang: Lang) -> &'static str {
        let (en, th) = match self {
            ActionKind::None => ("None", "ไม่มี"),
            ActionKind::Keys => ("Keyboard shortcut", "ปุ่มคีย์บอร์ด / คีย์ลัด"),
            ActionKind::Mouse => ("Mouse", "เมาส์"),
            ActionKind::Media => ("Media / system", "มัลติมีเดีย / ระบบ"),
            ActionKind::TapHold => ("Tap / hold", "กดสั้น / กดค้าง"),
            ActionKind::Text => ("Type text", "พิมพ์ข้อความ"),
            ActionKind::Password => ("Type password", "พิมพ์รหัสผ่าน"),
            ActionKind::FnHold => ("Fn layer (hold)", "เลเยอร์ Fn (กดค้าง)"),
            ActionKind::FnSwitch => ("Switch layer", "สลับเลเยอร์"),
            ActionKind::Advanced => ("Advanced (raw)", "ขั้นสูง (ค่าดิบ)"),
        };
        lang.pick(en, th)
    }
}

pub const MEDIA: &[(u8, &str, &str)] = &[
    (10, "Volume up", "เพิ่มเสียง"),
    (11, "Volume down", "ลดเสียง"),
    (8, "Mute", "ปิดเสียง"),
    (12, "Play / Pause", "เล่น / หยุดชั่วคราว"),
    (13, "Stop", "หยุด"),
    (14, "Previous track", "เพลงก่อนหน้า"),
    (15, "Next track", "เพลงถัดไป"),
    (9, "Bass boost", "เบสบูสต์"),
    (16, "Bass +", "เบส +"),
    (17, "Bass -", "เบส -"),
    (18, "Treble +", "แหลม +"),
    (19, "Treble -", "แหลม -"),
    (1, "Brightness +", "ความสว่าง +"),
    (2, "Brightness -", "ความสว่าง -"),
    (3, "Toggle camera", "เปิด/ปิดกล้อง"),
    (4, "Record screen", "อัดหน้าจอ"),
    (5, "Game Bar", "Game Bar"),
    (6, "Screenshot", "จับภาพหน้าจอ"),
    (7, "Start broadcast", "เริ่มไลฟ์"),
    (20, "Media player", "โปรแกรมเล่นสื่อ"),
    (21, "Email", "อีเมล"),
    (22, "Calculator", "เครื่องคิดเลข"),
    (23, "This PC", "This PC"),
    (24, "Web search", "ค้นหาเว็บ"),
    (25, "Browser home", "หน้าแรกเบราว์เซอร์"),
    (26, "Browser back", "เบราว์เซอร์ย้อนกลับ"),
    (27, "Browser forward", "เบราว์เซอร์ไปข้างหน้า"),
    (28, "Browser stop", "เบราว์เซอร์หยุด"),
    (29, "Browser refresh", "เบราว์เซอร์รีเฟรช"),
    (30, "Browser favorites", "รายการโปรด"),
];

pub fn media_name(code: u8, lang: Lang) -> String {
    MEDIA
        .iter()
        .find(|m| m.0 == code)
        .map(|m| lang.pick(m.1, m.2).to_string())
        .unwrap_or_else(|| format!("Media #{code}"))
}

pub const MODIFIERS: &[(u8, &str)] = &[
    (0x01, "Ctrl"),
    (0x02, "Shift"),
    (0x04, "Alt"),
    (0x08, "Win"),
    (0x10, "R-Ctrl"),
    (0x20, "R-Shift"),
    (0x40, "R-Alt"),
    (0x80, "R-Win"),
];

pub const MOUSE_BUTTONS: &[(u8, &str, &str)] = &[
    (0x01, "Left", "ซ้าย"),
    (0x02, "Right", "ขวา"),
    (0x04, "Middle", "กลาง"),
    (0x08, "Back", "ย้อนกลับ"),
    (0x10, "Forward", "ไปข้างหน้า"),
];

/// USB HID keyboard usage IDs (page 0x07).
pub const HID_KEYS: &[(u8, &str)] = &[
    (0x04, "A"), (0x05, "B"), (0x06, "C"), (0x07, "D"), (0x08, "E"), (0x09, "F"),
    (0x0A, "G"), (0x0B, "H"), (0x0C, "I"), (0x0D, "J"), (0x0E, "K"), (0x0F, "L"),
    (0x10, "M"), (0x11, "N"), (0x12, "O"), (0x13, "P"), (0x14, "Q"), (0x15, "R"),
    (0x16, "S"), (0x17, "T"), (0x18, "U"), (0x19, "V"), (0x1A, "W"), (0x1B, "X"),
    (0x1C, "Y"), (0x1D, "Z"),
    (0x1E, "1"), (0x1F, "2"), (0x20, "3"), (0x21, "4"), (0x22, "5"),
    (0x23, "6"), (0x24, "7"), (0x25, "8"), (0x26, "9"), (0x27, "0"),
    (0x28, "Enter"), (0x29, "Esc"), (0x2A, "Backspace"), (0x2B, "Tab"), (0x2C, "Space"),
    (0x2D, "-"), (0x2E, "="), (0x2F, "["), (0x30, "]"), (0x31, "\\"),
    (0x33, ";"), (0x34, "'"), (0x35, "` (Thai/Eng)"), (0x36, ","), (0x37, "."), (0x38, "/"),
    (0x39, "Caps Lock"),
    (0x3A, "F1"), (0x3B, "F2"), (0x3C, "F3"), (0x3D, "F4"), (0x3E, "F5"), (0x3F, "F6"),
    (0x40, "F7"), (0x41, "F8"), (0x42, "F9"), (0x43, "F10"), (0x44, "F11"), (0x45, "F12"),
    (0x68, "F13"), (0x69, "F14"), (0x6A, "F15"), (0x6B, "F16"), (0x6C, "F17"), (0x6D, "F18"),
    (0x6E, "F19"), (0x6F, "F20"), (0x70, "F21"), (0x71, "F22"), (0x72, "F23"), (0x73, "F24"),
    (0x46, "Print Screen"), (0x47, "Scroll Lock"), (0x48, "Pause"),
    (0x49, "Insert"), (0x4A, "Home"), (0x4B, "Page Up"),
    (0x4C, "Delete"), (0x4D, "End"), (0x4E, "Page Down"),
    (0x4F, "Right"), (0x50, "Left"), (0x51, "Down"), (0x52, "Up"),
    (0x53, "Num Lock"), (0x54, "Num /"), (0x55, "Num *"), (0x56, "Num -"), (0x57, "Num +"),
    (0x58, "Num Enter"), (0x59, "Num 1"), (0x5A, "Num 2"), (0x5B, "Num 3"), (0x5C, "Num 4"),
    (0x5D, "Num 5"), (0x5E, "Num 6"), (0x5F, "Num 7"), (0x60, "Num 8"), (0x61, "Num 9"),
    (0x62, "Num 0"), (0x63, "Num ."),
    (0x65, "Menu"),
];

pub fn hid_key_name(code: u8) -> String {
    HID_KEYS
        .iter()
        .find(|k| k.0 == code)
        .map(|k| k.1.to_string())
        .unwrap_or_else(|| format!("0x{code:02X}"))
}

pub fn egui_key_to_hid(key: egui::Key) -> Option<u8> {
    use egui::Key::*;
    let code = match key {
        A => 0x04, B => 0x05, C => 0x06, D => 0x07, E => 0x08, F => 0x09, G => 0x0A,
        H => 0x0B, I => 0x0C, J => 0x0D, K => 0x0E, L => 0x0F, M => 0x10, N => 0x11,
        O => 0x12, P => 0x13, Q => 0x14, R => 0x15, S => 0x16, T => 0x17, U => 0x18,
        V => 0x19, W => 0x1A, X => 0x1B, Y => 0x1C, Z => 0x1D,
        Num1 => 0x1E, Num2 => 0x1F, Num3 => 0x20, Num4 => 0x21, Num5 => 0x22,
        Num6 => 0x23, Num7 => 0x24, Num8 => 0x25, Num9 => 0x26, Num0 => 0x27,
        Enter => 0x28, Escape => 0x29, Backspace => 0x2A, Tab => 0x2B, Space => 0x2C,
        Minus => 0x2D, Equals => 0x2E, OpenBracket => 0x2F, CloseBracket => 0x30,
        Backslash => 0x31, Semicolon => 0x33, Quote => 0x34, Backtick => 0x35,
        Comma => 0x36, Period => 0x37, Slash => 0x38,
        F1 => 0x3A, F2 => 0x3B, F3 => 0x3C, F4 => 0x3D, F5 => 0x3E, F6 => 0x3F,
        F7 => 0x40, F8 => 0x41, F9 => 0x42, F10 => 0x43, F11 => 0x44, F12 => 0x45,
        F13 => 0x68, F14 => 0x69, F15 => 0x6A, F16 => 0x6B, F17 => 0x6C, F18 => 0x6D,
        F19 => 0x6E, F20 => 0x6F, F21 => 0x70, F22 => 0x71, F23 => 0x72, F24 => 0x73,
        Insert => 0x49, Home => 0x4A, PageUp => 0x4B, Delete => 0x4C, End => 0x4D,
        PageDown => 0x4E, ArrowRight => 0x4F, ArrowLeft => 0x50, ArrowDown => 0x51,
        ArrowUp => 0x52,
        _ => return None,
    };
    Some(code)
}

pub fn modifiers_to_bits(m: egui::Modifiers) -> u8 {
    let mut bits = 0;
    if m.ctrl {
        bits |= 0x01;
    }
    if m.shift {
        bits |= 0x02;
    }
    if m.alt {
        bits |= 0x04;
    }
    bits
}

fn combo_label(mods: u8, keys: &[u8]) -> String {
    let mut parts: Vec<String> = MODIFIERS
        .iter()
        .filter(|(bit, _)| mods & bit != 0)
        .map(|(_, n)| n.to_string())
        .collect();
    parts.extend(keys.iter().filter(|&&k| k != 0).map(|&k| hid_key_name(k)));
    if parts.is_empty() {
        return "—".into();
    }
    parts.join(" + ")
}

/// Short text shown on a key cap.
pub fn describe(f: &KeyFunction, lang: Lang) -> String {
    let v = f.values;
    match ActionKind::of(f) {
        ActionKind::None => "—".into(),
        ActionKind::Keys if f.mode == mode::DEFAULT => combo_label(v[0], &v[1..2]),
        ActionKind::Keys => combo_label(v[0], &v[1..4]),
        ActionKind::Media => media_name(v[0], lang),
        ActionKind::Mouse => {
            let buttons: Vec<&str> = MOUSE_BUTTONS
                .iter()
                .filter(|b| v[0] & b.0 != 0)
                .map(|b| lang.pick(b.1, b.2))
                .collect();
            let mut s = format!("{} {}", lang.pick("Mouse", "เมาส์"), buttons.join("+"));
            if v[3] != 0 {
                s += &format!(" {}{}", lang.pick("scroll ", "เลื่อน "), v[3] as i8);
            }
            s
        }
        ActionKind::TapHold => format!("{} / {}", combo_label(v[0], &v[1..2]), combo_label(v[2], &v[3..4])),
        ActionKind::Text => format!("{} #{}", lang.pick("Text", "ข้อความ"), v[0] + 1),
        ActionKind::Password => format!("{} #{}", lang.pick("Password", "รหัสผ่าน"), v[0] + 1),
        ActionKind::FnHold => format!("Fn {}", v[0]),
        ActionKind::FnSwitch => format!("{} {}", lang.pick("Layer", "เลเยอร์"), v[0]),
        ActionKind::Advanced => format!("mode {}", f.mode),
    }
}

pub const LIGHT_EFFECTS: &[(u8, &str, &str)] = &[
    (0, "Static", "สีคงที่"),
    (2, "Breathing", "หายใจ"),
    (3, "Breathe once", "หายใจครั้งเดียว"),
    (4, "Gradient", "ไล่สี"),
    (6, "Switch", "สลับสี"),
    (7, "Switch once", "สลับสีครั้งเดียว"),
    (8, "Flash", "กะพริบ"),
    (9, "Flash once", "กะพริบครั้งเดียว"),
    (14, "Fade", "จางหาย"),
    (15, "Fade in", "ค่อยๆ สว่าง"),
    (1, "Lock indicator", "ไฟแสดงสถานะ Lock"),
];

pub const LIGHT_COLOR_MODES: &[(u8, &str, &str)] = &[
    (0, "Fixed color", "สีที่เลือก"),
    (16, "Cycle color table", "วนตามตารางสี"),
    (32, "Random from table", "สุ่มจากตารางสี"),
    (48, "Random color", "สุ่มสี"),
];

pub const LIGHT_SPEEDS: &[(u8, &str, &str)] = &[
    (0, "8×", "8×"),
    (64, "4×", "4×"),
    (128, "2×", "2×"),
    (192, "1×", "1×"),
];

pub const LIGHT_EVENTS: &[(u8, &str, &str)] = &[
    (0, "Always", "ตลอดเวลา"),
    (1, "On while pressed", "ติดขณะกด"),
    (2, "Off while pressed", "ดับขณะกด"),
    (3, "Fade out on press", "กดแล้วจางลง"),
    (4, "Fade in on press", "กดแล้วสว่างขึ้น"),
    (5, "Run on press", "ทำงานเมื่อกด"),
    (6, "Run on release", "ทำงานเมื่อปล่อย"),
];

pub const LOCK_INDICATORS: &[(u8, &str)] = &[
    (1, "Num Lock"),
    (2, "Caps Lock"),
    (4, "Scroll Lock"),
    (8, "Compose"),
    (16, "Kana"),
];

pub fn pick_name(table: &[(u8, &'static str, &'static str)], code: u8, lang: Lang) -> String {
    table
        .iter()
        .find(|t| t.0 == code)
        .map(|t| lang.pick(t.1, t.2).to_string())
        .unwrap_or_else(|| format!("#{code}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory_kb1k_keys_are_media() {
        let f = KeyFunction { mode: 3, values: [12, 0, 0, 0] };
        assert_eq!(ActionKind::of(&f), ActionKind::Media);
        assert_eq!(describe(&f, Lang::En), "Play / Pause");
        let empty = KeyFunction { mode: 3, values: [0; 4] };
        assert_eq!(ActionKind::of(&empty), ActionKind::None);
    }

    #[test]
    fn shortcut_label() {
        let f = KeyFunction { mode: 1, values: [0x01 | 0x02, 0x16, 0, 0] };
        assert_eq!(describe(&f, Lang::En), "Ctrl + Shift + S");
    }
}
