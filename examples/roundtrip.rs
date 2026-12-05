//! Verifies every write path without changing the saved configuration:
//! each table is rewritten with its current value and read back, and an
//! unused Fn4 slot is flipped and restored. Nothing is committed to flash.
use kb1k_config::device::Device;
use kb1k_config::protocol::{KeyFunction, Text};

fn main() -> anyhow::Result<()> {
    let (dev, meta) = Device::open_first()?;
    let before = dev.snapshot(meta.clone())?;

    let key = before.keys[3].clone();
    dev.write_key(&key)?;
    let mut probe = key.clone();
    probe.functions[4] = KeyFunction { mode: 3, values: [10, 0, 0, 0] };
    dev.write_key(&probe)?;
    assert_eq!(dev.keys()?[3].functions, probe.functions);
    dev.write_key(&key)?;
    println!("key: ok");

    for l in &before.lights {
        dev.write_light(l)?;
    }
    assert_eq!(dev.lights()?, before.lights);
    println!("lights: ok");

    let t = before.texts[127].clone();
    dev.write_text(&Text { id: 127, content: "ทดสอบ test".into() })?;
    assert_eq!(dev.texts()?[127].content, "ทดสอบ test");
    dev.write_text(&t)?;
    assert_eq!(dev.texts()?[127], t);
    println!("text: ok");

    dev.write_device_name(&before.name)?;
    assert_eq!(dev.device_name()?, before.name);
    println!("name: ok");

    if let Some(opts) = &before.options {
        dev.write_options(opts)?;
        assert_eq!(&dev.options()?[..32], &opts[..32]);
        println!("options: ok");
    }

    let after = dev.snapshot(meta)?;
    assert_eq!(after.keys, before.keys);
    assert_eq!(after.texts, before.texts);
    println!("device state unchanged");
    Ok(())
}
