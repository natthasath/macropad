# REA — Pictogram Screen 1.1.0 (Windows Application)

เอกสารนี้แกะ design ของแอป Windows **Pictogram Screen** โดยอ่าน source ใน repo และใช้ REA (`rea-agents` 6.7.0, CLI) ตรวจไฟล์ที่ build ออกมาจริง (`dist/PictogramScreen.exe`) เพื่อยืนยันว่า exe ตรงกับ source

- **ข้อสังเกต (Observation)** = เห็นตรงๆ จาก source หรือจาก Evidence ของ REA
- **ข้อสันนิษฐาน (Inference)** = สรุปจากข้อสังเกต แต่ยังไม่ได้รันพิสูจน์
- **ยังไม่ทราบ (Unknown)** = ยังไม่มีหลักฐานพอ

ทุกขั้นเป็น static analysis ไม่ได้รันแอป

---

## 1. ตัวไฟล์ที่วิเคราะห์ (Artifact identity)

| รายการ | ค่า |
| --- | --- |
| ไฟล์ | `dist/PictogramScreen.exe` (2,076,160 bytes) |
| SHA-256 | `0acd22b85839feb9c8c4ec93fbeeb3261a701a9a7c247b5097a1ade6543dbad8` |
| รูปแบบ | PE32+ x86-64, CLI header, `il-only`, metadata `v4.0.30319` (.NET Framework 4.x) |
| Assembly | `PictogramScreen` 1.1.0.0, ไม่ได้ทำ strong-name, ไม่ใช่ ReadyToRun หรือ NativeAOT |
| MVID | `b1401113-f16b-44b7-b974-b83ddb600a61` |
| Installer | `dist/PictogramScreen-Setup.exe` SHA-256 `a30f9d9f…a03607c2` (Inno Setup, ไม่ได้แกะด้วย REA) |
| Source | commit `05ad751` (2026-12-01) |

**REA Evidence IDs**

| ID | Operation | เนื้อหา |
| --- | --- | --- |
| `ev_f44048043430b08a…c793d` | `inspect_managed_artifact` | CLI header, references, manifest resources 28 รายการ |
| `ev_586ccbbca15b2bc2…e2216` | `inspect_managed_members` | 23 TypeDef, 167 MethodDef, 164 Field, 1,031 call edges, 124 `ldstr` literals (coverage complete) |
| `ev_b7904bdf8e47aae2…475e0` | `inspect_managed_native_boundaries` | P/Invoke 9 รายการ จาก 3 DLL |
| `ev_a072fb001c6b10d3…737ee` | `inspect_pe_resources` | Win32 resources 11 รายการ (coverage complete) |

ผลดิบอยู่ใน scratchpad ของ session นี้ (ไม่ได้ commit)

### ยืนยันว่า exe ตรงกับ source

- **Observation:** มี manifest resource ชื่อ `web/*` ทั้งหมด 24 รายการ (รวมฟอนต์) ผมเทียบ SHA-256 ของแต่ละไฟล์กับ `app/web/*` และ `src/{styles.css,screens.js,dotmatrix.js}` แล้ว **ตรงกันทุกไฟล์ทุกไบต์**
- **Observation:** มี top-level type 9 ตัว (`Program`, `TrayApp`, `Hotkeys`, `OverlayForm`, `PopupForm`, `SettingsForm`, `AppSettings`, `ScreenPref`, `ScreenDef`) ตรงกับคลาสใน `app/src/*.cs` ส่วน compiler-generated type 13 ตัวตรงกับเมธอด `async`/iterator ใน source เช่น `<ShowScreen>d__2c`, `<Notify>d__23`, `<SaveImage>d__f`, `<FallbackHotkeys>d__1` และ `<Init>d__1` ×3
- **Observation:** P/Invoke และ string literal สำคัญ (`pictogram.local`, `Local\PictogramScreen`, Run key, `Page.captureScreenshot`) ตรงกับ source
- **Inference:** `dist/PictogramScreen.exe` ถูก build จาก source ชุดปัจจุบัน
- **Unknown:** REA ไม่ได้ decompile IL ออกมาเป็น C# จึงยังไม่ได้เทียบโค้ดทีละบรรทัด

---

## 2. ภาพรวมสถาปัตยกรรม

แอปเป็น **WinForms tray app** บน .NET Framework 4.8 ที่ใช้ **WebView2** วาด UI ทั้งหมดด้วย HTML/CSS/JS ส่วน C# ทำหน้าที่ฝั่งระบบ ได้แก่ tray icon, global hotkey, หน้าต่าง, registry, ไฟล์ settings และการล็อกเครื่อง

```mermaid
flowchart LR
  Main[Program.Main] --> Mutex[Single-instance mutex]
  Main --> Extract[ExtractRuntime]
  Main --> Tray[TrayApp]
  Tray --> HK[Hotkeys RegisterHotKey]
  Tray --> Icon[NotifyIcon]
  Tray --> Env[Shared WebView2 Environment]
  Env --> Overlay[OverlayForm per monitor]
  Env --> Flyout[PopupForm flyout.html]
  Env --> Toast[PopupForm toast.html]
  Env --> Settings[SettingsForm settings.html]
  Tray --> Cfg[AppSettings settings.json]
  Tray --> Lock[LockWorkStation]
  Overlay --> Web[web overlay.html]
```

### หลักการออกแบบที่เห็นได้ชัด

1. **ส่งเป็นไฟล์เดียว:** ฝังทุกอย่างไว้ใน exe เป็น manifest resource ได้แก่ DLL ของ WebView2 SDK, `WebView2Loader.dll` (x64), ไฟล์เว็บ, ฟอนต์ และไอคอน
2. **ใช้ข้อมูลชุดเดียวกับเวอร์ชันเว็บ:** `src/screens.js`, `src/dotmatrix.js` และ `src/styles.css` ของเวอร์ชันเว็บ (`index.html`) ถูกฝังเป็น `web/...` ฝั่ง C# อ่านรายการหน้าจอจาก `screens.js` ด้วย regex จึงมีรายการหน้าจออยู่ที่เดียว
3. **C# ดูแลระบบ ส่วน JS ดูแล UI:** สองฝั่งคุยกันผ่าน `chrome.webview.postMessage` / `PostWebMessageAsJson` เป็น JSON
4. **build ได้โดยไม่ต้องลง SDK:** `build.ps1` เรียก `csc.exe` ที่มากับ Windows (C# 5) จึงใช้ `JavaScriptSerializer` แทน JSON library และในโค้ดมีคอมเมนต์ว่าใช้ `await` ใน `finally` ไม่ได้
5. **ใช้สิทธิ์ผู้ใช้ทั่วไป:** manifest ตั้ง `asInvoker`, installer ตั้ง `PrivilegesRequired=lowest` และทุกอย่างอยู่ใน HKCU, `%APPDATA%` หรือ `%LOCALAPPDATA%`

---

## 3. Components (C#)

| Class | ไฟล์ | หน้าที่ |
| --- | --- | --- |
| `Program` | `app/src/Program.cs` | จุดเริ่มโปรแกรม, mutex `Local\PictogramScreen`, แตก resource, `AssemblyResolve` |
| `TrayApp : ApplicationContext` | `app/src/TrayApp.cs` | ตัวควบคุมหลัก: tray, hotkeys, overlays, flyout, toast, settings, lock |
| `Hotkeys : NativeWindow` | `app/src/Hotkeys.cs` | หน้าต่าง message ที่ซ่อนอยู่ รับ `WM_HOTKEY` และแปลงข้อความ `"Ctrl+Alt+Shift+M"` ไปเป็น `Keys` และกลับ |
| `OverlayForm : Form` | `app/src/OverlayForm.cs` | หน้าต่าง borderless + topmost เต็มจอ 1 จอ แสดง `overlay.html` |
| `PopupForm : Form` | `app/src/PopupForm.cs` | หน้าต่างเล็กข้าง tray ใช้ทั้ง flyout และ toast, มุมโค้ง DWM, คำนวณ DPI ต่อจอ |
| `SettingsForm : Form` | `app/src/SettingsForm.cs` | หน้าต่าง Settings, ตรวจ hotkey, บันทึกรูป PNG |
| `AppSettings` / `ScreenPref` | `app/src/AppSettings.cs` | โมเดลค่าตั้ง, override รายหน้าจอ, Start with Windows |
| `ScreenDef` | `app/src/ScreenDef.cs` | นิยามหน้าจอ อ่านจาก `screens.js` ด้วย regex |

### Native boundary (P/Invoke) — Evidence `ev_b7904bdf…`

| DLL | Function | ใช้ทำอะไร |
| --- | --- | --- |
| user32 | `RegisterHotKey` (SetLastError) / `UnregisterHotKey` | global hotkey (`MOD_NOREPEAT`) |
| user32 | `LockWorkStation` | ล็อก Windows หลังปิดหน้าจอ |
| user32 | `SetForegroundWindow` ×2 | ดึง flyout และ Settings ขึ้นมาหน้าสุด |
| user32 | `MonitorFromPoint` | หาจอที่อยู่ใต้ตำแหน่งคลิก |
| shcore | `GetDpiForMonitor` | หา scale ของ DPI ต่อจอ |
| dwmapi | `DwmSetWindowAttribute` ×2 | มุมโค้ง (attr 33) และขอบ dark mode (attr 20) |

REA ระบุว่าข้อมูลส่วนนี้มาจาก declaration ใน metadata เท่านั้น ไม่ได้ตรวจว่ามี export นั้นอยู่จริงใน DLL

---

## 4. Lifecycle และ runtime layout

### Startup (`Program.Main`)

1. ใช้ named mutex `Local\PictogramScreen` ถ้ามีตัวอื่นรันอยู่แล้ว จะแสดง MessageBox สองภาษาแล้วออก
2. `ExtractRuntime()` แตก resource ที่ขึ้นต้นด้วย `web/` และ `bin/` ไปที่
   `%LOCALAPPDATA%\PictogramScreen\runtime\<MVID>\` แล้วเขียนไฟล์ `.complete` เป็นตัวบอกว่าแตกครบแล้ว และลบโฟลเดอร์ของ build เก่าทิ้ง
   - **Inference:** ใช้ MVID เป็นชื่อโฟลเดอร์ เพราะทุกครั้งที่ build จะได้ค่าใหม่ จึงไม่ต้องตรวจ hash ของแต่ละไฟล์
3. ติด `AssemblyResolve` เพื่อโหลด `Microsoft.Web.WebView2.*.dll` จาก `runtime\<MVID>\bin` แล้วจึงเรียก `Run()` ที่มี `[MethodImpl(NoInlining)]` เพื่อไม่ให้ JIT โหลด type ของ WebView2 ก่อนที่ hook จะพร้อม
4. `TrayApp` ctor: `SetLoaderDllFolderPath(BinDir)` → โหลด `ScreenDef` จาก `screens.js` → `AppSettings.Load()` → สร้าง tray icon → ลงทะเบียน hotkeys → แสดง toast ต้อนรับหรือคำเตือน → โหลด flyout ไว้ล่วงหน้า (`EnsureFlyout(false)`)

### ไฟล์และค่าที่แอปใช้

| ตำแหน่ง | เนื้อหา | ตอน uninstall |
| --- | --- | --- |
| `%APPDATA%\PictogramScreen\settings.json` | ค่าตั้งของผู้ใช้ | **เก็บไว้** |
| `%LOCALAPPDATA%\PictogramScreen\runtime\<MVID>\` | web + bin ที่แตกออกมา | ลบ |
| `%LOCALAPPDATA%\PictogramScreen\WebView2\` | user data folder ของ WebView2 | ลบ |
| `HKCU\...\CurrentVersion\Run` → `PictogramScreen` | Start with Windows | ลบ (`uninsdeletevalue`) |
| `%LOCALAPPDATA%\Programs\Pictogram Screen\` | exe ที่ installer ติดตั้ง (`{autopf}` แบบ per-user) | ลบ |

---

## 5. Flow หลัก: แสดงหน้าจอล็อก

```mermaid
flowchart TD
  A[WM_HOTKEY or flyout tile click] --> B[TrayApp.ShowScreen]
  B --> C{settingsOpen}
  C -- yes --> X[ignore]
  C -- no --> D[activeId = id; await Env]
  D --> E{activeId still id}
  E -- no --> X
  E -- yes --> F[EnsureOverlays: one form per Screen.AllScreens]
  F --> G[Payload JSON to every overlay]
  G --> H[Focus overlay on primary monitor]
  H --> I[overlay.js: input after 700 ms grace]
  I --> J[post dismiss]
  J --> K[DismissAll: hide overlays]
  K --> L{LockOnDismiss}
  L -- yes --> M[LockWorkStation]
```

รายละเอียดที่ควรรู้

- **หลายจอ:** สร้าง `OverlayForm` หนึ่งตัวต่อหนึ่งจอ ถ้าจำนวนหรือ bounds ของจอเปลี่ยนจะสร้างใหม่ทั้งหมด ถ้าไม่เปลี่ยนก็ใช้ตัวเดิม (แค่ซ่อน/แสดง ไม่ปิดทิ้ง)
- **ปิดหน้าจอแบบ screen saver:** `overlay.js` ไม่สนใจ input ในช่วง 700 ms แรก (`GRACE_MS`) เพื่อไม่ให้ปุ่มของ hotkey ที่เพิ่งกดไปปิดหน้าจอทันที, กด modifier อย่างเดียวไม่นับ, ขยับเมาส์เกิน 24 px (`MOVE_PX`) หรือคลิก/scroll/กดปุ่มอื่นจะส่ง `'dismiss'`
- **Alt+F4:** `OnFormClosing` เปลี่ยน Alt+F4 ให้เป็นการปิดหน้าจอ (dismiss) แทนการปิดหน้าต่าง เพื่อให้ยังล็อกเครื่องตามค่าตั้ง
- **ป้องกัน race:** ระหว่างรอ `await Env()` ถ้ามี hotkey อื่นหรือ dismiss เข้ามา จะเห็นว่า `activeId` เปลี่ยนไปแล้วและหยุดทำงาน
- **ไม่ให้จอขาวแวบ:** ตั้ง `BackColor` และ `DefaultBackgroundColor` ของ WebView2 ให้ตรงกับธีมก่อนแสดง (`#0F1419` dark / `#F6F7F8` light / `#000` และ `#F2F2F2` สำหรับ Dot Matrix)
- **Payload:** `{type:"show", id, name, role, theme, design, note, accent}` โดย `accent:null` แปลว่าให้ใช้ค่าเริ่มต้นของ design นั้น

---

## 6. Hotkeys

- ค่าเริ่มต้นคือ `Ctrl+Alt+Shift+<key>` (key มาจาก `screens.js`: M V T P R L C S A B O H D K I U)
- ต้องมี Ctrl หรือ Alt อย่างน้อยหนึ่งตัว (`Hotkeys.IsValid`) เพื่อไม่ให้กินการพิมพ์ปกติ
- **Fallback อัตโนมัติ:** ถ้า**ค่าเริ่มต้น**ถูกโปรแกรมอื่นจองไว้ จะลอง `Ctrl+Alt+Shift+1…0` แล้วต่อด้วย `F1…F12` ตามลำดับ เมื่อเจอปุ่มที่ว่างก็บันทึกลง settings และแจ้งด้วย toast แต่ถ้าเป็น hotkey ที่ผู้ใช้ตั้งเอง จะไม่ย้ายให้ แค่ทำเครื่องหมายว่า unavailable
- ตอนเปิด Settings จะ `UnregisterAll()` ก่อน เพื่อให้หน้า Settings รับปุ่มที่กดได้ และลงทะเบียนใหม่เมื่อปิด
- **Probe:** เมื่อกดปุ่มใน Settings ฝั่ง C# จะสร้าง `Hotkeys` ตัวชั่วคราวลอง `RegisterHotKey` แล้ว dispose ทันที เพื่อบอกได้ก่อนบันทึกว่าปุ่มนั้นถูกจองอยู่หรือไม่ (แสดงเป็นสีแดง)
- ตรวจ hotkey ซ้ำสองชั้น คือฝั่ง JS (`duplicates()`) และฝั่ง C# (`SettingsForm.Save`)

---

## 7. Tray flyout และ Notification (`PopupForm`)

- คลิกซ้ายหรือขวาที่ tray icon จะเปิด flyout (เลียนแบบ flyout ของ Windows 11) ถ้าคลิกซ้ำภายใน 400 ms หลังจาก flyout ถูกซ่อนเพราะเสีย focus จะถือว่าเป็นการปิด
- **วัดขนาดก่อนแสดง:** หน้าเว็บส่ง `{type:'size', height}` (CSS px) มาให้ฝั่ง C# คูณด้วย DPI scale ของจอที่ anchor อยู่ ต้อง `CreateHandle()` ตั้งแต่ใน ctor เพราะ WebView2 จะไม่ init จนกว่าฟอร์มจะมี handle
- **ตำแหน่ง:** หาด้านที่ taskbar อยู่จาก `WorkingArea` เทียบกับ `Bounds` ถ้า taskbar ซ่อนอัตโนมัติจะถือว่าอยู่ด้านล่าง เว้นขอบ 12 CSS px และถ้าย้ายไปจอที่ DPI ต่างกันจะตั้ง `Bounds` ซ้ำ
- **Window styles:** `WS_EX_TOOLWINDOW` (ไม่แสดงใน Alt+Tab) และ toast ใช้ `WS_EX_NOACTIVATE` กับ `ShowWithoutActivation` เพื่อไม่แย่ง focus ส่วน flyout จะซ่อนตัวเมื่อ `OnDeactivate`
- **ธีม:** อ่าน `AppsUseLightTheme` จาก registry ทุกครั้งที่แสดง แล้วตั้ง `DWMWA_USE_IMMERSIVE_DARK_MODE` ให้ตรง
- **Toast:** ใช้แทน balloon tip (info 6 s, warning 12 s) มีแถบเวลา CSS ที่หยุดเมื่อ hover และถ้า WebView2 ใช้ไม่ได้จะกลับไปใช้ `NotifyIcon.ShowBalloonTip`
- **Fallback:** ถ้าไม่มี WebView2 Runtime จะแสดง `ContextMenuStrip` ที่มีแค่เมนู "ออก · Exit" เพื่อให้ยังปิดโปรแกรมได้

---

## 8. Settings window

- `SettingsForm` เป็นแค่ host ส่วน UI ทั้งหมดอยู่ใน `settings.html/js` ขนาด 1240×820 (ต่ำสุด 900×600) ใช้ `AutoScaleMode.Dpi`
- **Preview:** ใช้ `<iframe>` โหลด `overlay.html` ตัวเดียวกับหน้าจอจริง ตัว overlay รู้ว่ากำลังถูก embed (`window.parent !== window`) จึงไม่ฟัง input และให้หน้า Settings เรียก `show()` ตรงๆ
- **บันทึกรูป PNG:** JS `beginCapture(w,h)` ปรับ aspect ratio ของ iframe แล้วคืน clip พร้อม `scale` ที่หารด้วย `devicePixelRatio` ไว้แล้ว จากนั้น C# เรียก DevTools Protocol `Page.captureScreenshot` แล้ว `endCapture()` ได้รูปความละเอียดเต็ม (ขนาดเท่าจอนี้ / FHD / QHD / 4K)
- **เก็บเฉพาะค่าที่ต่างจากค่าเริ่มต้น:** `ScreenPref` เก็บค่าที่ผู้ใช้เปลี่ยนเท่านั้น (`null` = ใช้ค่าเริ่มต้น, `Hotkey:""` = ไม่มี hotkey) ส่วน accent ที่เท่ากับค่าเริ่มต้นของ design จะเก็บเป็น `null` เพื่อให้เปลี่ยนตามเมื่อสลับ design
- `AreBrowserAcceleratorKeysEnabled=false` เพื่อให้ปุ่มลัดของ browser ไม่ไปชนกับการบันทึก hotkey

---

## 9. Message protocol (Host ↔ Page)

| Page | Host → Page | Page → Host |
| --- | --- | --- |
| `overlay` | `{type:'show', …}` | `'ready'`, `'dismiss'` |
| `flyout` | `{type:'state', name, role, design, theme, lockOnDismiss, startWithWindows, screens}`, `{type:'opened'}` | `'ready'`, `{type:'size'}`, `{type:'show',id}`, `{type:'set',key,value}`, `'settings'`, `'exit'`, `'close'` |
| `toast` | `{type:'toast', kind, title, body, action, duration}`, `{type:'opened'}` | `'ready'`, `{type:'size'}`, `'action'`, `'close'` |
| `settings` | `{type:'init'}`, `{type:'hotkey'}`, `{type:'imageSaved'}`, `{type:'error'}` | `{type:'ready'}`, `{type:'probe'}`, `{type:'saveImage'}`, `{type:'save'}`, `{type:'cancel'}` + `ExecuteScriptAsync(beginCapture/endCapture)` |

รูปแบบที่ใช้ซ้ำ: ฝั่ง host เก็บข้อความล่าสุดไว้ใน `pending` และส่งให้อีกครั้งเมื่อหน้าเว็บส่ง `ready` มา จึงไม่ต้องรอให้หน้าโหลดเสร็จก่อนส่ง

ทุก WebView2 ตั้งค่าเหมือนกัน: ปิด context menu, DevTools, accelerator keys, status bar, zoom และ pinch zoom แล้ว map virtual host `https://pictogram.local/` ไปยัง `runtime\<MVID>\web` (`CoreWebView2HostResourceAccessKind.Deny`) ทุกหน้าใช้ `CoreWebView2Environment` ตัวเดียวกัน (`TrayApp.Env()` แคช task ไว้ และล้าง cache เมื่อ init ล้มเหลว เพื่อให้ลองใหม่ได้)

---

## 10. ฝั่งเว็บและ design ของหน้าจอ

- **16 หน้าจอ** ใน `src/screens.js` แต่ละหน้ามี `id, key, th, en, note, accent, icon` (icon เป็น SVG 240×240 วาดด้วย `currentColor`)
- **Design "Pictogram":** layout 1920×1080 ที่ปรับขนาดด้วย `--scale = min(w/1920, h/1080)` มีชื่อ/ตำแหน่ง, นาฬิกาแบบ locale `th-TH`, pictogram, หัวเรื่องไทย/อังกฤษ, note และข้อความ "หน้าจอนี้ถูกล็อก"
- **Design "Dot Matrix":** ไอคอน LED 21×21 (`#` ติด, `+` ติดเป็นสี accent, `.` ดับ, pitch 24) accent เริ่มต้น `#E5261F`, มีตัวนับ `STATUS nn/16`, นาฬิกาใหญ่ และตัวจับเวลา "AWAY FOR hh:mm:ss" ที่นับจากเวลาที่เปิดหน้าจอ
- **ฟอนต์ฝังในตัว (OFL):** IBM Plex Sans Thai (4 น้ำหนัก), Geist และ Doto จึงใช้งาน offline ได้
- เวอร์ชันเว็บ (`index.html` + `src/app.js`) ใช้ข้อมูลชุดเดียวกัน เก็บค่าตั้งใน `localStorage` และมีปุ่มลัด Ctrl+Alt+Shift+Q (settings) / F (fullscreen)

---

## 11. Build และ distribution

```mermaid
flowchart LR
  S[app/src/*.cs] --> CSC[csc.exe .NET 4.8 x64]
  W[app/web + src shared files] --> CSC
  N[NuGet WebView2 1.0.2903.40] --> CSC
  I[make-icon.ps1 app.ico] --> CSC
  CSC --> EXE[dist/PictogramScreen.exe]
  EXE --> ISS[Inno Setup 6 setup.iss]
  ISS --> SETUP[dist/PictogramScreen-Setup.exe]
  SETUP --> WG[winget manifest 1.1.0]
```

- PE Win32 resources (Evidence `ev_a072fb00…`): `RT_ICON` ×8 (16 px ขึ้นไป, 32-bit), `RT_GROUP_ICON` ×1, `RT_VERSION` ×1, `RT_MANIFEST` ×1
- `app.manifest`: `asInvoker`, ประกาศรองรับ Windows 10/11, DPI แบบ `PerMonitorV2`, Common Controls v6
- Installer: per-user, x64 เท่านั้น, Windows 10 ขึ้นไป, ภาษา en/th, `CloseApplications=force`, ตอน uninstall จะ `taskkill` ก่อน
- `Natthasath.PictogramScreen` 1.1.0 อยู่ใน `dist/manifest-out` สำหรับ winget

---

## 12. ข้อสังเกตด้าน design และความเสี่ยง

| # | ประเด็น | ประเภท |
| --- | --- | --- |
| 1 | `ScreenDef` อ่าน `screens.js` ด้วย regex ที่ต้องเรียง field ตามลำดับ `id, key, th, en, note, accent` และใช้ double quote เท่านั้น ถ้าแก้ไฟล์แล้วรูปแบบเปลี่ยน หน้าจอนั้นจะหายไปจาก tray โดยไม่มี error | Inference (จาก source) |
| 2 | ถ้า regex ไม่ match เลย `screens[0]` ใน ctor ของ `TrayApp` จะ throw และแอปจะ crash ตอนเริ่ม | Inference |
| 3 | overlay เป็นแค่หน้าต่าง topmost ไม่ได้ล็อกเครื่องจริงจนกว่าจะ dismiss (ถ้าเปิด `LockOnDismiss`) ช่วงที่แสดงอยู่ ถ้ากด Win/Ctrl+Alt+Del หรือ Alt+Tab ก็ออกไปใช้งานได้ ตรงกับที่ README อธิบายว่าเป็น "screen-saver behavior" | Inference |
| 4 | `ExtractRuntime` ไม่ได้ป้องกันกรณีเปิด 2 user session พร้อมกัน (mutex เป็น `Local\`) แต่ `%LOCALAPPDATA%` แยกตาม user อยู่แล้ว จึงไม่ชนกัน | Inference |
| 5 | ใน `SetFromFlyout` ถ้าเปลี่ยน `startWithWindows` จาก flyout จะ `return` ก่อน `settings.Save()` ซึ่งถูกต้อง เพราะค่านี้เก็บใน registry ไม่ได้เก็บใน JSON | Observation |
| 6 | `JavaScriptSerializer` อ่าน settings.json ถ้าไฟล์เสียจะใช้ค่าเริ่มต้นแทนโดยไม่แจ้ง (`catch { }`) | Observation |
| 7 | `LoadIcon` ใช้ resource `app.ico` ตัวเดียวกับ `/win32icon` | Observation |

---

## 13. Checklist ของการแกะ

| คำถาม | สถานะ | หลักฐาน |
| --- | --- | --- |
| exe ที่ส่งออกตรงกับ source ไหม | ตอบแล้ว (resource ตรงทุกไบต์, type และ P/Invoke ตรง; IL ยังไม่ได้ decompile) | `ev_f44048…`, `ev_586ccb…`, `ev_b7904b…` |
| โครงสร้าง component และ dependency | ตอบแล้ว | source + `ev_f44048…` (AssemblyRef 8 ตัว) |
| เรียก native API อะไรบ้าง | ตอบแล้ว (เฉพาะ declaration) | `ev_b7904b…` |
| Flow ของ hotkey ไปถึง overlay ไปถึง lock | ตอบแล้วจาก static | source |
| Protocol ระหว่าง host กับ page | ตอบแล้ว | source |
| เก็บข้อมูลและผลต่อระบบ (ไฟล์, registry) | ตอบแล้ว | source + `ldstr` literals |
| Installer (`Setup.exe`) | ตอบบางส่วน (อ่าน `setup.iss` แต่ไม่ได้แกะไบนารี) | — |
| พฤติกรรมตอนรันจริง (timing, หลายจอ, DPI) | ยังไม่ได้ตอบ (ไม่ได้รันแอป) | — |
