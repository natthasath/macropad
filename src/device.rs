use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use hidapi::{HidApi, HidDevice};

use crate::protocol::{self, cmd, status, Key, Light, MetaInfo, Password, Text};

const TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub path: std::ffi::CString,
    pub product: String,
    pub product_id: u16,
    pub serial: String,
}

pub fn list() -> Result<Vec<DeviceInfo>> {
    let api = HidApi::new()?;
    Ok(api
        .device_list()
        .filter(|d| d.vendor_id() == protocol::VENDOR_ID && d.usage_page() == protocol::USAGE_PAGE)
        .map(|d| DeviceInfo {
            path: d.path().to_owned(),
            product: d.product_string().unwrap_or("Sayo device").to_string(),
            product_id: d.product_id(),
            serial: d.serial_number().unwrap_or_default().to_string(),
        })
        .collect())
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub meta: MetaInfo,
    pub name: String,
    pub keys: Vec<Key>,
    pub lights: Vec<Light>,
    pub texts: Vec<Text>,
    pub passwords: Vec<Password>,
    pub options: Option<Vec<u8>>,
}

pub struct Device {
    hid: HidDevice,
    pub info: DeviceInfo,
}

impl Device {
    pub fn open(info: &DeviceInfo) -> Result<Self> {
        let api = HidApi::new()?;
        let hid = api
            .open_path(&info.path)
            .with_context(|| format!("cannot open {}", info.product))?;
        let dev = Self { hid, info: info.clone() };
        dev.drain();
        Ok(dev)
    }

    /// Opens the first vendor collection that answers the meta-info request.
    pub fn open_first() -> Result<(Self, MetaInfo)> {
        let mut last_err = anyhow!("no KB1K / Sayo device found");
        for info in list()? {
            match Self::open(&info).and_then(|d| d.meta_info().map(|m| (d, m))) {
                Ok(found) => return Ok(found),
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    fn drain(&self) {
        let mut buf = [0u8; 65];
        while matches!(self.hid.read_timeout(&mut buf, 0), Ok(n) if n > 0) {}
    }

    /// Sends one frame and returns the reply payload (report ID stripped).
    pub fn transact(&self, frame: &[u8]) -> Result<Vec<u8>> {
        let mut out = vec![0u8; protocol::PAYLOAD_LEN + 1];
        out[0] = protocol::REPORT_ID;
        out[1..=frame.len()].copy_from_slice(frame);
        self.hid.write(&out).context("HID write failed")?;
        let mut buf = [0u8; 65];
        let deadline = std::time::Instant::now() + TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                bail!("device did not reply (cmd 0x{:02X})", frame[0]);
            }
            let n = self.hid.read_timeout(&mut buf, left.as_millis() as i32)?;
            if n > 0 && buf[0] == protocol::REPORT_ID {
                return Ok(buf[1..n].to_vec());
            }
        }
    }

    pub fn meta_info(&self) -> Result<MetaInfo> {
        let r = self.transact(&protocol::meta_info_request())?;
        Ok(protocol::parse_meta_info(&r))
    }

    pub fn device_name(&self) -> Result<String> {
        let r = self.transact(&protocol::device_name_request())?;
        Ok(protocol::parse_device_name(&r))
    }

    /// Reads entries 0, 1, 2… of a table command until the device says stop.
    fn read_all<T>(&self, command: u8, parse: impl Fn(&[u8]) -> T) -> Result<Vec<T>> {
        let mut out = Vec::new();
        for id in 0..=255u8 {
            let r = self.transact(&protocol::read_request(command, id))?;
            if r[0] == status::NOT_SUPPORT || r[0] == status::NOT_SUPPORT_DATA {
                break;
            }
            out.push(parse(&r));
        }
        Ok(out)
    }

    pub fn keys(&self) -> Result<Vec<Key>> {
        self.read_all(cmd::KEY, protocol::parse_key)
    }

    pub fn lights(&self) -> Result<Vec<Light>> {
        self.read_all(cmd::LIGHT, protocol::parse_light)
    }

    pub fn texts(&self) -> Result<Vec<Text>> {
        self.read_all(cmd::TEXT, protocol::parse_unicode_text)
    }

    pub fn passwords(&self) -> Result<Vec<Password>> {
        self.read_all(cmd::PASSWORD, protocol::parse_password)
    }

    pub fn options(&self) -> Result<Vec<u8>> {
        let r = self.transact(&protocol::read_request(cmd::OPTION, 0))?;
        if r[0] == status::NOT_SUPPORT {
            bail!("option bytes not supported");
        }
        Ok(protocol::parse_option(&r))
    }

    fn write(&self, frame: &[u8], what: &str) -> Result<()> {
        let r = self.transact(frame)?;
        if r[0] != status::DONE {
            bail!("device rejected {what} (status {})", r[0]);
        }
        Ok(())
    }

    pub fn write_key(&self, key: &Key) -> Result<()> {
        self.write(&protocol::key_write(key), "key")
    }

    pub fn write_light(&self, light: &Light) -> Result<()> {
        self.write(&protocol::light_write(light), "light")
    }

    pub fn write_text(&self, text: &Text) -> Result<()> {
        self.write(&protocol::unicode_text_write(text), "text")
    }

    pub fn write_password(&self, pwd: &Password) -> Result<()> {
        self.write(&protocol::password_write(pwd), "password")
    }

    pub fn write_options(&self, values: &[u8]) -> Result<()> {
        self.write(&protocol::option_write(values), "options")
    }

    pub fn write_device_name(&self, name: &str) -> Result<()> {
        self.write(&protocol::device_name_write(name), "device name")
    }

    /// Reads everything the configurator edits, skipping unsupported tables.
    pub fn snapshot(&self, meta: MetaInfo) -> Result<Snapshot> {
        let has = |c| meta.supports(c);
        Ok(Snapshot {
            name: if has(cmd::DEVICE_NAME) { self.device_name()? } else { self.info.product.clone() },
            keys: if has(cmd::KEY) { self.keys()? } else { Vec::new() },
            lights: if has(cmd::LIGHT) { self.lights()? } else { Vec::new() },
            texts: if has(cmd::TEXT) { self.texts()? } else { Vec::new() },
            passwords: if has(cmd::PASSWORD) { self.passwords()? } else { Vec::new() },
            options: if has(cmd::OPTION) { self.options().ok() } else { None },
            meta,
        })
    }

    /// Commits pending changes to flash so they survive unplugging.
    pub fn save(&self) -> Result<()> {
        self.write(&protocol::save_request(), "save")
    }
}
