<div align="center">

<img src="assets/shot.ico" alt="Dahodo Shot Icon" width="64" height="64" />

<h1>Dahodo Shot</h1>

<p><strong>A <code>1.2 MB</code> native Rust screenshot &amp; annotation studio for Windows 11.</strong><br/>
GPU Direct2D · Live Acrylic · CAD Revision Clouds · 1-Click Offline Auto-Redact</p>

<p>
  <a href="https://github.com/danghoangdong79/dahodo-shot/releases/latest"><img src="https://img.shields.io/github/v/release/danghoangdong79/dahodo-shot?style=flat-square&color=4ade80&label=Release" alt="Latest Release" /></a>
  <a href="https://github.com/danghoangdong79/dahodo-shot/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/danghoangdong79/dahodo-shot/ci.yml?style=flat-square&label=Windows%20CI" alt="CI Status" /></a>
  <img src="https://img.shields.io/badge/Size-1.2%20MB%20single%20.exe-181a20?style=flat-square" alt="1.2 MB single exe" />
  <img src="https://img.shields.io/badge/Idle%20RAM-~13%20MB-181a20?style=flat-square" alt="13 MB idle RAM" />
  <img src="https://img.shields.io/badge/Offline-100%25%20Private-181a20?style=flat-square" alt="100% Offline" />
  <a href="LICENSE"><img src="https://img.shields.io/github/license/danghoangdong79/dahodo-shot?style=flat-square&color=38bdf8" alt="MIT License" /></a>
</p>

<p>
  <a href="https://github.com/danghoangdong79/dahodo-shot/releases/latest"><strong>⬇ Download Windows x64 (.exe)</strong></a> &nbsp;·&nbsp;
  <a href="#quick-install">Quick Install</a> &nbsp;·&nbsp;
  <a href="#highlights">Highlights</a> &nbsp;·&nbsp;
  <a href="#comparison">Comparison</a> &nbsp;·&nbsp;
  <a href="#shortcuts">Shortcuts</a>
</p>

<br/>

<img src="docs/images/demo.gif" alt="Dahodo Shot — Window Capture, 4x HEX Loupe, 1-Click Offline Auto-Redact, CAD Cloud & Acrylic Settings" width="94%" />

</div>

---

## Highlights

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Native Speed, Zero Bloat</h3>
      Single <code>~1.2 MB</code> portable Rust binary (~<code>13 MB</code> idle RAM). GPU-accelerated <code>Direct2D</code> + <code>DirectWrite</code> over native Windows 11 Live Acrylic — built for crisp <code>4K</code> high-DPI monitors. Zero Electron, zero WebView2, zero <code>.NET</code>.
    </td>
    <td width="50%" valign="top">
      <h3>1-Click Offline Auto-Redact</h3>
      Click the <strong>Shield</strong> icon (or <code>Shift+X</code>) to detect &amp; pixelate API keys (<code>sk-</code>, <code>gho_</code>, AWS, JWT), IPv4s, emails, and phones in under 1 second via built-in <code>Windows.Media.Ocr</code> + pure Rust rules — 100% offline.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Instant In-Place Annotation</h3>
      Press <code>PrtSc</code> to auto-detect any window or drag a region with a <code>4×</code> <code>#HEX</code> loupe (<code>C</code> copies color). Release the mouse to <strong>annotate directly on screen</strong> with 8 live resize handles &amp; floating glass dock — zero window jump, or switch to Windowed mode anytime in Settings.
    </td>
    <td width="50%" valign="top">
      <h3>Pro Annotations, Clutter-Free UI</h3>
      Direct-drag every note, bend curved arrows freely, draw <strong>CAD Revision Clouds</strong> (Freehand <code>REVCLOUD</code> or Box), pick 6 arrows / 4 shapes via right-click icon capsules, customize 7 colors (16.7M picker), and crop in-place (<code>K</code>).
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Copy &amp; Discard by Default</h3>
      <code>Ctrl+C</code> copies straight to clipboard and closes cleanly without piling up desktop clutter. Need a file? <code>Ctrl+S</code> saves to your chosen folder, <code>Ctrl+Shift+S</code> opens <em>Save As</em>, and optional Recycle Bin auto-clean keeps storage spotless.
    </td>
    <td width="50%" valign="top">
      <h3>Always-On-Top Pin &amp; 4 Languages</h3>
      Pin any capture as a floating borderless reference card (<code>P</code>, scroll to zoom, <code>Ctrl+Scroll</code> opacity). Instant UI switching across <strong>English · Tiếng Việt · 中文 · 日本語</strong> + 6 theme accents.
    </td>
  </tr>
</table>

<br/>

<div align="center">
  <img src="docs/images/hero-inline.png" alt="Dahodo Shot v0.8.6 — Instant In-Place Overlay Annotation with 8 Live Resize Handles & Floating Glass Dock" width="94%" />
  <br/>
  <sub><strong>Instant In-Place Overlay Annotation (Zero Window Jump)</strong> · 8 live resize handles, CAD revision clouds, 1-click Auto-Redact &amp; floating Smoked-Glass dock</sub>
  <br/><br/>
  <table>
    <tr>
      <td align="center" width="50%">
        <img src="docs/images/settings.png" alt="Dahodo Shot v0.8.6 General Settings — Inline or Window Mode, 4 Languages, Start with Windows" />
        <sub><strong>General Settings (Live Acrylic)</strong> · Inline or Window mode, 4 languages, autostart &amp; Copy &amp; Discard</sub>
      </td>
      <td align="center" width="50%">
        <img src="docs/images/settings-annotations.png" alt="Dahodo Shot v0.8.6 Annotations Settings — 6 Arrows, 4 Shapes, CAD Cloud & Frosted Glass Notes" />
        <sub><strong>Annotations Settings</strong> · 6 bendable arrows, 4 shapes, CAD cloud modes &amp; frosted glass notes</sub>
      </td>
    </tr>
  </table>
</div>

---

## Quick Install

**Option 1 — Direct Download (Recommended):**
Grab [`dahodo-shot-windows-x64.exe`](https://github.com/danghoangdong79/dahodo-shot/releases/latest) from Releases (SHA-256 verified in `SHA256SUMS.txt`) and double-click. Enable **Settings → General → Start with Windows** if you want it on sign-in.

**Option 2 — PowerShell One-Liner (Install to LocalAppData + Launch):**
```powershell
$dir = "$env:LOCALAPPDATA\Programs\DahodoShot"; New-Item -ItemType Directory -Force $dir | Out-Null
Invoke-WebRequest "https://github.com/danghoangdong79/dahodo-shot/releases/latest/download/dahodo-shot-windows-x64.exe" -OutFile "$dir\dahodo-shot.exe"
Start-Process "$dir\dahodo-shot.exe"
```

**Option 3 — Safe One-Shot Trial (`--try`):**
```powershell
.\dahodo-shot-windows-x64.exe --try
```

> **SmartScreen note:** As an independent MIT project without a paid EV signing certificate yet, Windows SmartScreen may prompt on first launch. Every binary is compiled transparently on GitHub Actions from public source ([`release.yml`](.github/workflows/release.yml)) with published `SHA256SUMS.txt` — or build locally in ~20 seconds below.

---

## Comparison

| | Snipping Tool | ShareX | Snipaste | **Dahodo Shot** |
|---|:---:|:---:|:---:|:---:|
| **Binary & Stack** | OS bundle | ~45 MB (.NET) | ~20 MB (Qt) | **`~1.2 MB` (1 `.exe`, Rust)** |
| **Idle RAM** | ~50–90 MB | ~60–120 MB | ~35 MB | **`~13 MB`** |
| **Win11 Live Acrylic + Direct2D** | Basic | WinForms | Custom | **Yes** |
| **Instant In-Place Markup (No Window Jump)** | — | Optional | Yes | **Yes (Default + Windowed option)** |
| **Auto Window + `4×` `#HEX` Loupe** | — | Yes | Yes | **Yes** |
| **Freehand CAD Revision Cloud** | — | — | — | **Yes (`Freehand` & `Box`)** |
| **1-Click Offline Auto-Redact** | — | — | — | **Yes (API keys, IPs, emails)** |
| **Copy & Discard + Recycle Auto-Clean** | — | Manual | Optional | **Yes (Default)** |
| **License & Privacy** | Closed | GPL | Closed | **MIT · 100% Offline** |

---

## Shortcuts

<details>
<summary><strong>Click to expand full keyboard &amp; mouse reference</strong></summary>

| Shortcut | Action |
|---|---|
| `PrtSc` / Custom Hotkey | Capture overlay (hover window + click = full window, drag = custom region) |
| `C` / `Enter` *(in overlay)* | Copy pixel `#RRGGBB` under cursor · Capture full screen |
| `A` `R` `C` `H` `T` `N` `D` `X` | Arrow · Shape · Cloud · Highlight · Text · Step ① · Pen · Mosaic Blur |
| **Right-click** tool / placed shape | Open icon-only floating style capsule (`6 Arrows · 4 Shapes · Cloud`) |
| **Right-click** color dot | Open 16.7M color picker for that palette slot |
| **Shield button** / `Shift+X` | 1-click Offline Auto-Redact secrets *(right-click Shield for Offline OCR `O`)* |
| Hold `Shift` | `45°` Arrow · `1:1` Square/Circle · **Smooth Pen Stabilizer** |
| `K` | Crop frame inside Editor (`Ctrl+Z` restores full original image) |
| `B` / `F` | Toggle Studio Backdrop Frame (`Raw` default) · Cycle aspect ratio |
| `P` | Pin as floating Always-On-Top card (wheel zoom, `Ctrl+Wheel` opacity) |
| `Enter` / Double-Click *(in-place)* | Copy &amp; discard immediately (right-click outside selection to cancel) |
| `Ctrl+C` · `Ctrl+S` · `Ctrl+Shift+S` | Copy &amp; discard · Quick Save PNG · Save As... *(or right-click `Save`)* |
| `Ctrl+Z` · `Ctrl+Y` · `Del` | Undo · Redo · Delete selected item |

</details>

---

## Build from Source

Requires Rust `1.85+` (Edition `2024`) on Windows 10/11:

```powershell
git clone https://github.com/danghoangdong79/dahodo-shot.git
cd dahodo-shot
cargo test --workspace
cargo build --release -p shot-win
.\target\release\dahodo-shot.exe --try
```

## Contributing & License

100% offline, zero telemetry, plain-text config at `%APPDATA%\DahodoShot\settings.ini`.
Contributions, bug reports, and translations are welcome — see [CONTRIBUTING.md](CONTRIBUTING.md).

MIT © 2026 [Dong.DH (Dahodo)](https://dahodo.com)
