//! SayoDevice HID protocol used by the FiiO KB1/KB1K.
//!
//! Every request is sent as HID output report 2 (63 payload bytes) and the
//! device answers with input report 2. A frame looks like
//! `[cmd, size, method, id, data.., checksum]` where `size` counts the bytes
//! after `size` up to (not including) the checksum, and the checksum is
//! `(sum(frame[..size + 2]) + 2) % 256`.

pub const VENDOR_ID: u16 = 0x8089;
pub const USAGE_PAGE: u16 = 0xFF00;
pub const REPORT_ID: u8 = 2;
pub const PAYLOAD_LEN: usize = 63;

pub mod cmd {
    pub const META_INFO: u8 = 0x00;
    pub const SAVE: u8 = 0x04;
    pub const SIMPLE_KEY: u8 = 0x06;
    pub const DEVICE_NAME: u8 = 0x08;
    pub const PASSWORD: u8 = 0x0B;
    pub const TEXT: u8 = 0x0C;
    pub const LIGHT: u8 = 0x10;
    pub const PALETTE: u8 = 0x11;
    pub const KEY: u8 = 0x16;
    pub const OPTION: u8 = 0xFC;
}

pub mod status {
    pub const DONE: u8 = 0;
    pub const NOT_SUPPORT_DATA: u8 = 3;
    pub const NOT_SUPPORT: u8 = 255;
}

const READ: u8 = 0;
const WRITE: u8 = 1;

pub fn checksum(bytes: &[u8]) -> u8 {
    bytes
        .iter()
        .fold(2u32, |acc, &b| acc + b as u32)
        .rem_euclid(256) as u8
}

/// Builds a frame from `[cmd, size, ...]`, appending the checksum at `size + 2`.
fn finish(mut frame: Vec<u8>) -> Vec<u8> {
    let end = frame[1] as usize + 2;
    frame.resize(end, 0);
    let sum = checksum(&frame[..end]);
    frame.push(sum);
    frame
}

pub fn read_request(cmd: u8, id: u8) -> Vec<u8> {
    finish(vec![cmd, 2, READ, id])
}

pub fn meta_info_request() -> Vec<u8> {
    // The web app sends this raw, without a checksum.
    vec![cmd::META_INFO, 0, 2]
}

pub fn device_name_request() -> Vec<u8> {
    vec![cmd::DEVICE_NAME, 1, 0, 11]
}

pub fn save_request() -> Vec<u8> {
    finish(vec![cmd::SAVE, 2, 114, 150])
}

#[derive(Debug, Clone)]
pub struct MetaInfo {
    pub version: u16,
    pub mode_code: u16,
    pub api: Vec<u8>,
}

impl MetaInfo {
    pub fn supports(&self, cmd: u8) -> bool {
        self.api.contains(&cmd)
    }
}

pub fn parse_meta_info(r: &[u8]) -> MetaInfo {
    let n = r[1] as usize;
    let d = &r[2..];
    let mut api = Vec::new();
    for &c in d.iter().skip(8).take(n) {
        if !api.contains(&c) {
            api.push(c);
        }
    }
    if api.contains(&cmd::SIMPLE_KEY) && api.contains(&cmd::KEY) {
        api.retain(|&c| c != cmd::SIMPLE_KEY);
    }
    MetaInfo {
        version: u16::from_be_bytes([d[0], d[1]]),
        mode_code: u16::from_be_bytes([d[2], d[3]]),
        api,
    }
}

pub fn parse_device_name(r: &[u8]) -> String {
    let end = (r[1] as usize).min(r.len());
    let units: Vec<u16> = r[2..end]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

pub const MAX_NAME_LEN: usize = 15;

pub fn device_name_write(name: &str) -> Vec<u8> {
    let mut f = vec![0u8; PAYLOAD_LEN];
    f[0] = cmd::DEVICE_NAME;
    f[1] = 32;
    f[2] = WRITE;
    for (i, u) in name.encode_utf16().take(MAX_NAME_LEN).enumerate() {
        f[3 + i * 2..5 + i * 2].copy_from_slice(&u.to_le_bytes());
    }
    f.truncate(34);
    finish(f)
}

/// One action bound to a key. `mode` selects the action type (see `keymap`),
/// `values` are its four parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct KeyFunction {
    pub mode: u8,
    pub values: [u8; 4],
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Key {
    pub id: u8,
    pub key_type: u8,
    /// Layout in device units (center-based on the wire, top-left here).
    pub x: i32,
    pub y: i32,
    pub width: u16,
    pub height: u16,
    /// Normally two layers: function 0 is the primary action, function 1 the
    /// alternate (FN) layer.
    pub functions: Vec<KeyFunction>,
}

pub fn parse_key(r: &[u8]) -> Key {
    let size = r[1] as usize;
    let d = &r[2..];
    let w = u16::from_le_bytes([d[10], d[11]]);
    let h = u16::from_le_bytes([d[12], d[13]]);
    let cx = u16::from_le_bytes([d[4], d[5]]) as i32;
    let cy = u16::from_le_bytes([d[6], d[7]]) as i32;
    let count = size.saturating_sub(16) / 6;
    let functions = (0..count)
        .map(|i| {
            let o = 16 + 6 * i;
            KeyFunction {
                mode: d[o],
                values: [d[o + 2], d[o + 3], d[o + 4], d[o + 5]],
            }
        })
        .collect();
    Key {
        id: d[1],
        key_type: d[3],
        x: cx - w as i32 / 2,
        y: cy - h as i32 / 2,
        width: w,
        height: h,
        functions,
    }
}

/// Mirrors the web configurator's `set_key`, which the firmware accepts.
pub fn key_write(key: &Key) -> Vec<u8> {
    let n = key.functions.len();
    let mut f = vec![0u8; 18 + 6 * n];
    f[0] = cmd::KEY;
    f[1] = (16 + 6 * n) as u8;
    f[2] = WRITE;
    f[3] = key.id;
    f[4] = 64;
    f[6 + 6 * n] = key.key_type;
    for (i, func) in key.functions.iter().enumerate() {
        let o = 18 + 6 * i;
        f[o] = func.mode;
        f[o + 2..o + 6].copy_from_slice(&func.values);
    }
    finish(f)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LightStep {
    pub action: u8,
    pub values: [u8; 9],
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Light {
    pub id: u8,
    pub steps: Vec<LightStep>,
}

pub fn parse_light(r: &[u8]) -> Light {
    let size = r[1] as usize;
    let d = &r[2..];
    let steps = (0..size.saturating_sub(2) / 10)
        .map(|i| {
            let o = 2 + 10 * i;
            let mut values = [0u8; 9];
            values.copy_from_slice(&d[o + 1..o + 10]);
            LightStep {
                action: d[o],
                values,
            }
        })
        .collect();
    Light { id: d[1], steps }
}

pub fn light_write(light: &Light) -> Vec<u8> {
    let mut body: Vec<u8> = light
        .steps
        .iter()
        .flat_map(|s| std::iter::once(s.action).chain(s.values))
        .collect();
    body.push(0);
    let mut f = vec![cmd::LIGHT, (body.len() + 2).min(57) as u8, WRITE, light.id];
    f.extend(body);
    finish(f)
}

pub fn parse_option(r: &[u8]) -> Vec<u8> {
    r[5..].to_vec()
}

pub fn option_write(values: &[u8]) -> Vec<u8> {
    let mut f = vec![cmd::OPTION, values.len() as u8, WRITE, 0, 0];
    f.extend_from_slice(values);
    finish(f)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Text {
    pub id: u8,
    pub content: String,
}

pub fn parse_unicode_text(r: &[u8]) -> Text {
    let d = &r[2..];
    let units: Vec<u16> = d[3..59]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .filter(|&u| u != 0)
        .collect();
    Text {
        id: d[1],
        content: String::from_utf16_lossy(&units),
    }
}

/// UTF-16 code units per text slot.
pub const MAX_TEXT_LEN: usize = 28;

pub fn unicode_text_write(text: &Text) -> Vec<u8> {
    let mut body: Vec<u8> = text
        .content
        .encode_utf16()
        .take(MAX_TEXT_LEN)
        .flat_map(u16::to_le_bytes)
        .collect();
    body.resize(56, 0);
    let mut f = vec![cmd::TEXT, body.len() as u8 + 3, WRITE, text.id, 0];
    f.extend(body);
    finish(f)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Password {
    pub id: u8,
    pub content: String,
    pub max: usize,
}

pub fn parse_password(r: &[u8]) -> Password {
    let len = r[1] as usize;
    let d = &r[2..];
    let content = d[2..]
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| b as char)
        .collect();
    Password {
        id: d[1],
        content,
        max: len.saturating_sub(4).max(32),
    }
}

pub fn password_write(pwd: &Password) -> Vec<u8> {
    let bytes: Vec<u8> = pwd.content.bytes().take(pwd.max).collect();
    let mut f = vec![cmd::PASSWORD, (bytes.len() + 3) as u8, WRITE, pwd.id];
    f.extend(bytes);
    finish(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_request_matches_web_app() {
        // makeReadBuffer(0x16, 3) => [22, 2, 0, 3, (22+2+0+3+2)%256]
        assert_eq!(read_request(cmd::KEY, 3), vec![22, 2, 0, 3, 29]);
    }

    #[test]
    fn save_request_matches_web_app() {
        assert_eq!(save_request(), vec![4, 2, 114, 150, ((4u32 + 2 + 114 + 150 + 2) % 256) as u8]);
    }

    #[test]
    fn key_round_trip_preserves_functions() {
        let key = Key {
            id: 2,
            key_type: 0,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            functions: vec![
                KeyFunction { mode: 1, values: [0x01, 0x06, 0, 0] },
                KeyFunction { mode: 3, values: [0xE9, 0, 0, 0] },
            ],
        };
        let frame = key_write(&key);
        assert_eq!(frame[1] as usize, 16 + 12);
        assert_eq!(frame.len(), frame[1] as usize + 3);
        assert_eq!(*frame.last().unwrap(), checksum(&frame[..frame.len() - 1]));
        // A device reply carries the same layout with a status byte in front.
        let mut reply = frame.clone();
        reply[0] = 0;
        let parsed = parse_key(&reply);
        assert_eq!(parsed.id, 2);
        assert_eq!(parsed.functions, key.functions);
    }

    #[test]
    fn unicode_text_round_trip() {
        let t = Text { id: 1, content: "Hello สวัสดี".into() };
        let frame = unicode_text_write(&t);
        assert_eq!(frame[..5], [cmd::TEXT, 59, 1, 1, 0]);
        assert_eq!(frame.len(), 62);
        // Replies carry the text at the same offset, zero padded.
        let mut reply = frame[..frame.len() - 1].to_vec();
        reply[0] = 0;
        reply.resize(64, 0);
        assert_eq!(parse_unicode_text(&reply), t);
    }

    #[test]
    fn device_name_frame_and_reply() {
        let frame = device_name_write("My KB1K");
        assert_eq!(frame[..5], [cmd::DEVICE_NAME, 32, 1, b'M', 0]);
        assert_eq!(frame.len(), 35);
        // Reply from a real KB1K: status, end offset, UTF-16LE name.
        let mut reply = vec![0, 18];
        reply.extend("FiiO KB1".encode_utf16().flat_map(u16::to_le_bytes));
        reply.resize(64, 0);
        assert_eq!(parse_device_name(&reply), "FiiO KB1");
    }
}
