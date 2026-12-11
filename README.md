# 🎉 KB1K Configurator

A native Windows configurator for the **FiiO KB1K** macro pad that replaces the web tool at [keyboard.jadeaudio.com](https://keyboard.jadeaudio.com/). It talks to the pad directly over USB, works offline, and ships as a single self-contained `.exe` with an English and Thai UI. *Unofficial — not affiliated with FiiO.*

![version](https://img.shields.io/badge/version-0.1.0-blue)
![platform](https://img.shields.io/badge/platform-windows-lightgrey)
![license](https://img.shields.io/github/license/natthasath/macropad)

### ✨ Features

- **Keys & knob** — shortcuts (up to 3 keys + modifiers, with **Record** from your keyboard), media/system keys, mouse, tap/hold, type text, type password
- **Lighting** — effect, color / color table, speed and trigger
- **Texts** (128 slots, Thai supported) and **passwords** (64 slots)
- **Device** — rename, debounce time, firmware and serial info
- **Import / export** profiles as JSON (passwords are never exported)
- **Radial menu** — press the knob for a pie menu at the mouse pointer, nested to any depth, with labels that fit their wedges (see [Usage](#-usage))
- Hot-plug detection and an unsaved-changes warning on close

### ✅ Requirements

- Windows 10 / 11 (x64)
- [Rust](https://www.rust-lang.org/tools/install) toolchain, GNU or MSVC — only needed to build from source

### 🚀 Installation

```shell
cargo build --release
```

The output `target/release/kb1k-config.exe` has no runtime dependencies beyond Windows system DLLs — copy it anywhere and run it.

### 🐳 Deployment

Releasing to [winget](https://github.com/microsoft/winget-pkgs) as a `portable` package (winget puts `kb1k-config.exe` on the PATH):

1. Bump `version` in `Cargo.toml`.
2. Build the exe and render the manifests:

   ```powershell
   ./packaging/build-release.ps1 -InstallerUrl https://github.com/<you>/<repo>/releases/download/v0.1.0/kb1k-config-0.1.0-x64.exe
   ```

   This produces `dist/kb1k-config-<ver>-x64.exe` and `dist/winget/<ver>/*.yaml`, validated with `winget validate`.
3. Upload the exe to that exact URL (e.g. a GitHub release), then submit the manifests to [microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs) under `manifests/n/Natthasath/KB1KConfigurator/<ver>/`, or use `wingetcreate submit`.

| Script parameter | Default |
| --- | --- |
| `-PackageId` | `Natthasath.KB1KConfigurator` |
| `-Publisher` | `Natthasath` |

Consider code-signing the exe so SmartScreen does not warn on first launch.

### 🏆 Usage

```shell
cargo run --release
```

Plug in the KB1K — it is detected automatically. Pick a key (or knob half) and set its action. Only the base layer is edited; the device's Fn layers are left as they are.

> [!IMPORTANT]
> Changes apply to the pad immediately but live only in its RAM. Press **Save to device** to write them to flash, otherwise they are lost when the pad is unplugged — the same model as the web configurator.

**Radial menu.** Pressing the knob opens a pie menu centred on the mouse pointer, styled after Orbital for macOS: a hub, a ring of wedges for the current level, and an outer ring that previews the children of the highlighted wedge. Submenus nest to any depth.

1. Open **Radial menu** in the sidebar and press **Use for radial menu** — the knob press is set to send **F20** (pick F13–F24 if F20 is taken). Press **Save to device** to keep it.
2. Press the knob anywhere in Windows.

| To | Do |
| --- | --- |
| Highlight | Move the mouse in a direction, turn the knob (Volume up / down), or use the arrow keys |
| Run or open a submenu | Click, press the knob again, or press Enter / Space |
| Press–drag–release | Hold the knob, move to an item, release |
| Go back | Click the centre, right-click, or press Backspace |
| Close | Esc, click outside, or press the knob with nothing highlighted |

Items can open an app, file, folder, website or `shell:` / `ms-settings:` link, send a keyboard shortcut (`Ctrl+Shift+S`, `MediaPlayPause`), type text (Thai works), or lock the PC. Edit them in the tab's live preview and the list under it (**+ Add shortcut** adds one; **Edit shortcut** records it from the keyboard or lets you pick Ctrl / Shift / Alt / Win and a key, then **Save shortcut**; **Delete** asks for a second click), or as JSON in `%APPDATA%\KB1K Configurator\data\radial-menu.json` (**Open file**, then **Reload**).

Labels are fitted to the shape of each wedge, centred under their icon:

| Step | When the name doesn't fit |
| --- | --- |
| 1 | Names with spaces wrap onto two balanced lines (Thai, which has no spaces between words, never breaks mid-word) |
| 2 | The whole ring shrinks to one shared smaller size, down to 10.5 pt, so siblings stay alike |
| 3 | In thin wedges the label moves outward, where the wedge is wider |
| 4 | Anything still too long is cut with `…`; the hub shows the full name on hover, and the item editor warns under **Name** |

The menu only works while the app runs. With the radial menu on, closing the window keeps it in the tray; use the tray icon's **Quit** to exit. The menu window never takes focus, so shortcuts and text go to the app you were using.

Developer utilities that work against a plugged-in pad:

```shell
cargo run --example roundtrip                   # write-path check; restores everything, no flash save
cargo run --example backup -- save my.json      # dump device config
cargo run --example backup -- restore my.json   # write it back (RAM only)
```

### 📝 API Reference

The KB1K (USB `8089:0008`, a SayoDevice-based board) is configured over a vendor HID collection (usage page `0xFF00`) with 64-byte reports, report ID 2.

```text
request:  [cmd, size, method(0=read,1=write), id, data…, checksum]
checksum: (sum(bytes[0 .. size+2]) + 2) mod 256, stored at index size+2
reply:    [status(0=ok, 3/255=end/unsupported), size, …]
```

| cmd | Meaning |
| --- | --- |
| `0x00` | Meta info (firmware version, supported command list) |
| `0x04` | Save to flash (`04 02 72 96 cs`) |
| `0x08` | Device name (UTF-16LE) |
| `0x0B` | Password slots (ASCII) |
| `0x0C` | Text slots (UTF-16LE, 28 units) |
| `0x10` | Lighting per key: 5 × `[effect, colorMode, speed, event, R, G, B, on, off, table]` |
| `0x16` | Key: geometry + 5 × `[mode, 0, v0, v1, v2, v3]` (one per layer) |
| `0xFC` | Option bytes (index 4 = debounce ms) |

Tables are read by sending `read(cmd, id)` for id = 0, 1, 2… until the status byte is 3 or 255. See [`src/protocol.rs`](src/protocol.rs) and [`src/keymap.rs`](src/keymap.rs) for every field.

### 🧪 Testing

```shell
cargo test --lib   # protocol, keymap and radial-menu tests, no device needed
```

### 🙏 Credits

- UI design follows the settings window of [Pictogram Screen](REA.md): its color tokens, pill controls and sidebar layout, with light/dark following Windows
- Fonts bundled under the SIL Open Font License: [Geist](assets/fonts/Geist-OFL.txt) and [IBM Plex Sans Thai](assets/fonts/IBMPlexSansThai-OFL.txt)

### 📜 License

This project is licensed under the [MIT License](LICENSE).
