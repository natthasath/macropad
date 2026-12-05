//! `cargo run --example backup -- save <file>` / `-- restore <file>`
//! Restore writes the profile to device RAM only; nothing is saved to flash.
use kb1k_config::device::Device;
use kb1k_config::profile::Profile;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [action, file] = args.as_slice() else {
        anyhow::bail!("usage: backup save|restore <file>");
    };
    let (dev, meta) = Device::open_first()?;
    let snap = dev.snapshot(meta)?;
    match action.as_str() {
        "save" => {
            std::fs::write(file, serde_json::to_string_pretty(&Profile::from_snapshot(&snap))?)?;
            println!("saved {file}");
        }
        "restore" => {
            let profile: Profile = serde_json::from_str(&std::fs::read_to_string(file)?)?;
            let (keys, lights, texts) = profile.changes_for(&snap);
            println!("restoring {} keys, {} lights, {} texts", keys.len(), lights.len(), texts.len());
            keys.iter().try_for_each(|k| dev.write_key(k))?;
            lights.iter().try_for_each(|l| dev.write_light(l))?;
            texts.iter().try_for_each(|t| dev.write_text(t))?;
        }
        _ => anyhow::bail!("unknown action {action}"),
    }
    Ok(())
}
