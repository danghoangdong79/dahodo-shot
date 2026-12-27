<div align="center">

<h1>Dahodo Shot</h1>

<p><strong>A ~1.2 MB native Rust screenshot &amp; annotation studio for Windows 11.</strong><br/>
GPU Direct2D · Windows 11 Live Acrylic · 100% Offline · Zero Telemetry · MIT License</p>

<p>
  <a href="https://github.com/danghoangdong79/dahodo-shot/releases/latest"><strong>Download Latest (.exe)</strong></a> ·
  <a href="#features">Features</a> ·
  <a href="#shortcuts">Shortcuts</a> ·
  <a href="CONTRIBUTING.md">Contributing</a> ·
  <a href="https://dahodo.com">Dahodo</a>
</p>

![Dahodo Shot Editor — Win11 Live Acrylic + Direct2D](docs/images/hero-editor.png)

</div>

---

## Why Dahodo Shot?

Most Windows screenshot tools are either heavy `.NET`/Electron apps, cluttered with decades-old dialogs, or paid closed-source clones. **Dahodo Shot** compiles down to a **single `~1.2 MB` portable `.exe`** (~`13 MB` RAM idle) with native Windows 11 Live Acrylic glass and GPU-accelerated `Direct2D` + `DirectWrite` rendering built specifically for crisp `4K` / high-DPI monitors.

| Feature | Snipping Tool | ShareX | Snipaste | **Dahodo Shot** |
|---|:---:|:---:|:---:|:---:|
| Binary & Runtime | OS bundle | ~45 MB (.NET) | ~20 MB (Qt) | **`~1.2 MB` (1 `.exe`, Rust)** |
| Idle RAM | ~50–90 MB | ~60–120 MB | ~35 MB | **`~13 MB`** |
| Native Win11 Live Acrylic + Direct2D | Basic | WinForms | Custom | **Yes (Smoked Obsidian Glass)** |
| Auto Window Detection + `4×` `#HEX` Pixel Loupe | Region only | Yes | Yes | **Yes (1-click window + `C` copies `#HEX`)** |
| **6 Arrow Styles** + Bendable Bezier Midpoint | Basic | Basic | Basic | **Yes (`Arrow · Curved · Line · Double · Dashed · Elbow`)** |
| **Freehand CAD Revision Cloud** (`REVCLOUD`) | — | — | — | **Yes (Freehand & Box + 3 puff sizes)** |
| **4 Shape Styles** + **7 Customizable Colors** | Basic | Yes | Basic | **Yes (Right-click popovers + 16.7M color picker)** |
| **1-Click Offline Auto-Redact** (`Shift+X`) | — | — | — | **Yes (API keys, emails, IPs, phones — 0 cloud)** |
| **Copy & Discard** default (iOS style) | Saves clutter | Saves clutter | Optional | **Yes + `Save As...` + Recycle Bin auto-clean** |
| Multilingual UI | OS | Community | Yes | **Built-in (`English · Tiếng Việt · 中文 · 日本語`)** |
| License & Privacy | Closed | GPL | Closed | **MIT Open Source · 100% Offline** |

---

## Features

- **Snipaste-Grade Capture Overlay (`PrtSc` or custom hotkey):**
  - Automatic top-level window detection (`DwmGetWindowAttribute`) — hover to highlight, **single-click** to capture the entire window, or **drag** for any custom region.
  - Real-time **`4×` hardware pixel loupe** with crosshair and live `#RRGGBB` readout — press **`C`** to copy the `#HEX` color straight to clipboard.
- **Clutter-Free Direct Manipulation Editor:**
  - Every placed annotation can be **grabbed, moved, resized, recolored, or deleted** directly without switching modes.
  - **Right-click** (or click twice) on `Arrow`, `Shape`, or `Cloud` — or right-click directly on any drawn item on the canvas — to open a sleek icon-only floating glass capsule (plus a dedicated **1-click Auto-Redact Shield** button on the dock; right-click it for **Offline OCR**).
  - **6 Arrow styles:** `Arrow`, `Curved` (drag midpoint dot freely, double-click to straighten), `Line`, `Double`, `Dashed`, and 3-segment stepped `Elbow`.
  - **4 Shape styles:** `Rect`, `Oval` (`Shift` for perfect circle), `Dashed`, and translucent `Filled`.
  - **CAD Revision Cloud (`C`):** Freehand loop (`REVCLOUD`) or Box mode with outward-facing scallops and 3 puff sizes.
  - **Smooth Pen Stabilizer (`D` + `Shift`):** Hold `Shift` while drawing freehand for lazy-rope EMA + Chaikin smoothing.
  - **Frosted Glass Multi-line Notes (`T`):** Real background-blur glass cards (`Glass / Plain / Solid`), `Shift+Enter` for new lines, mouse wheel to resize live, double-click to edit in place.
  - **In-Editor Crop (`K`):** Drag a new frame with dark outer veil and full `Ctrl+Z` / `Ctrl+Y` undo.
  - **7 Customizable Palette Colors:** Includes dark ink `#181A20` for white PDFs/spreadsheets; right-click any color dot (or click in Settings) to pick any 16.7M custom color.
- **Offline Privacy Tools:**
  - **`Shift+X` Auto-Redact:** Uses Windows' built-in offline `Windows.Media.Ocr` + a pure-Rust secret/PII classifier to pixelate API keys (`sk-`, `gho_`, AWS, JWT), emails, IPv4 addresses, and phone numbers in under 1 second.
  - **`O` Offline OCR:** Copies recognized text straight to clipboard — zero network requests, zero bundled AI models.
- **Always-On-Top Floating Pin (`P`):** Turn any capture into a sticky frameless reference window (scroll to zoom `20%–220%`, `Ctrl+Scroll` for opacity, `Ctrl+C` to copy, right-click or `Esc` to close).
- **2-Column Smooth Settings (`⚙` or Tray → Settings):**
  - 4 instant languages (`English`, `Tiếng Việt`, `中文`, `日本語`), 6 theme accent colors (`Mint`, `Lime`, `Sky`, `Amber`, `Coral`, `Ivory`), live click-to-record global shortcut, `Start with Windows` toggle, custom save folder, and safe Recycle Bin auto-clean (`Off / 7d / 30d`).

<p align="center">
  <img src="docs/images/settings.png" alt="Dahodo Shot 2-Column Smooth Acrylic Settings" width="84%" />
</p>

---

## Installation

1. Download **`dahodo-shot-windows-x64.exe`** from the [Latest Release](https://github.com/danghoangdong79/dahodo-shot/releases/latest) (verify with `SHA256SUMS.txt` if desired).
2. Double-click to run in the system tray — no installer, no admin rights required.
3. Open **Settings → General → Start with Windows** if you want it to launch automatically on sign-in.
4. Prefer to test once without staying in the tray? Run:

```powershell
.\dahodo-shot-windows-x64.exe --try
```

> **Note on Windows SmartScreen:** Because Dahodo Shot is an independent MIT open-source project without a paid EV code-signing certificate yet, Windows Defender SmartScreen may show a warning on first run. Every release binary is compiled transparently on GitHub Actions from public source (`release.yml`) with published SHA-256 checksums — or you can build from source in ~20 seconds below.

---

## Shortcuts

| Shortcut | Action |
|---|---|
| `PrtSc` / Custom Hotkey | Start capture overlay (hover window to 1-click capture, drag for region) |
| `C` (in overlay) | Copy pixel color `#RRGGBB` under cursor |
| `Enter` (in overlay) | Capture full screen immediately |
| `A` / `R` / `C` / `H` / `T` / `N` / `D` / `X` | Arrow · Shape · Cloud · Highlight · Text · Step ① · Pen · Mosaic Blur |
| **Right-click** tool or drawn shape | Open floating style popover (6 Arrows · 4 Shapes · Cloud mode/puff) |
| **Right-click** color dot | Pick custom 16.7M color for that palette slot |
| Hold `Shift` | `45°` Arrow · `1:1` Square/Circle · **Smooth Pen Stabilizer** |
| `K` | Crop frame inside Editor (`Ctrl+Z` restores full image) |
| `O` / `Shift + X` | Offline Windows OCR · 1-Click Offline Auto-Redact secrets |
| `B` / `F` | Toggle Studio Backdrop Frame (`Raw` default) · Cycle aspect ratio |
| `P` | Pin as floating Always-On-Top window |
| `Ctrl + C` | Copy to clipboard & discard (no disk clutter by default) |
| `Ctrl + S` / `Ctrl + Shift + S` | Save PNG & copy · `Save As...` (or right-click `Save`) |
| `Ctrl + Z` / `Ctrl + Y` / `Del` | Undo · Redo · Delete selected item |

---

## Build from Source

Requires Rust (`1.85+`, Edition `2024`) on Windows 10/11:

```powershell
git clone https://github.com/danghoangdong79/dahodo-shot.git
cd dahodo-shot
cargo test --workspace
cargo build --release -p shot-win
.\target\release\dahodo-shot.exe --try
```

---

## Privacy & Security

- **100% Offline:** Zero network calls, zero analytics, zero crash telemetry, zero background update checks without consent.
- **Portable Config:** All preferences live in a plain-text `%APPDATA%\DahodoShot\settings.ini` file.

## Contributing

Contributions, bug reports, and translations are warmly welcome! Please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a Pull Request.

## License

MIT © 2026 [Dong.DH (Dahodo)](https://dahodo.com)
