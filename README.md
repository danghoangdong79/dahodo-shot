<div align="center">

<img src="assets/shot.ico" alt="" width="64" height="64" />

<h1>Dahodo Shot</h1>

<p><strong>Hide API keys, IPs, emails and phone numbers before you paste a screenshot.</strong><br/>
A native Windows screenshot tool in one 1.3 MB file. Everything runs on your PC.</p>

<p>
  <a href="https://github.com/danghoangdong79/dahodo-shot/releases/latest"><img src="https://img.shields.io/github/v/release/danghoangdong79/dahodo-shot?style=flat-square&color=4ade80&label=Release" alt="Latest release" /></a>
  <a href="https://github.com/danghoangdong79/dahodo-shot/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/danghoangdong79/dahodo-shot/ci.yml?style=flat-square&label=CI" alt="CI status" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/danghoangdong79/dahodo-shot?style=flat-square&color=38bdf8" alt="MIT license" /></a>
</p>

<p>
  <a href="https://github.com/danghoangdong79/dahodo-shot/releases/latest"><strong>Download for Windows x64</strong></a> &nbsp;·&nbsp;
  <a href="#install">Install</a> &nbsp;·&nbsp;
  <a href="#auto-redact">Auto-Redact</a> &nbsp;·&nbsp;
  <a href="#clouds-and-notes">Clouds and notes</a> &nbsp;·&nbsp;
  <a href="#shortcuts">Shortcuts</a>
</p>

<img src="docs/images/demo.gif" alt="A screenshot with a visible API key is captured, redacted with Shift+X, marked up and pasted into a chat" width="94%" />

</div>

## What it does

1. **`PrtSc`** to capture a window or drag a region. You edit right where you captured, or in a window if you prefer.
2. **`Shift+X`** to find and mask secrets.
3. Mark it up: [revision clouds with notes](#clouds-and-notes), arrows you can bend, step numbers, highlighter, crop.
4. **`Enter`** copies and closes. No file is left on your desktop unless you ask for one.

<div align="center">
  <img src="docs/images/hero-editor.png" alt="Editor with three masked secrets, a revision cloud around an error, and a note pointing at it" width="94%" />
  <br/><sub>Real window of v0.8.8: one click on the shield masked the key, the host and the email. All data shown is made up.</sub>
</div>

## Clouds and notes

Made for marking up drawings, orders and error logs.

<div align="center">
  <img src="docs/images/cloud-note.gif" alt="A cloud is drawn around a door on a floor plan, a note is typed straight away, then the note is dragged and its arrow follows" width="88%" />
</div>

- **Drag across for a box, go round for a loop.** The app tells which one you meant, closes the loop and smooths a shaky hand. Corner handles resize it afterwards.
- **Type as soon as you let go.** The note looks for a quiet spot nearby and its arrow stays attached when you move either one. `Esc` skips the note.
- **Readable on any screen.** Text, lines and cloud puffs follow the display scale of the screen you captured. Four text sizes, or use the mouse wheel; the app remembers.
- **Light on light, dark on dark.** White pages get a white note card and a thin white edge around each line, so marks stand out without a heavy shadow.

## Auto-Redact

It looks for API keys and tokens (`sk-`, `ghp_`, `AKIA`, JWT and other long random strings), IPv4 addresses, emails, phone numbers, and values next to names like `PASSWORD`, `SECRET` or `TOKEN`.

- **Offline.** It uses the text recognition built into Windows, in-process. No upload, no temporary image on disk.
- **It re-reads what OCR skips.** Windows OCR often drops long random strings, which is what a key looks like. The app finds text from the pixels first, then reads each unspaced string in short pieces.
- **The mosaic cannot be averaged back into text.** Blocks are filled with fixed noise in the surrounding colours instead of the average of the characters under them.
- **Copy waits for the scan.** Pressing `Enter` early does not export an unmasked image.

> [!IMPORTANT]
> Auto-Redact is a helper, not a guarantee. **Always look at the image before you send it**, and cover anything it missed with the mosaic tool (`X`).

How often does it miss? On a synthetic set (7 kinds of secret, 4 fonts, 4 sizes, light and dark, 224 lines) it masked 216. All 8 misses were AWS secret keys set in bold Courier. It also masked 1 of 256 harmless lines by mistake. Your screens will differ. Run it yourself with [`tests/redact_bench.py`](tests/redact_bench.py), and please [open an issue](https://github.com/danghoangdong79/dahodo-shot/issues) with a made-up sample if something slips through.

## Install

Download [`dahodo-shot-windows-x64.exe`](https://github.com/danghoangdong79/dahodo-shot/releases/latest) and run it. There is no installer. To start it with Windows, turn on **Settings → General → Start with Windows**.

Or from PowerShell:

```powershell
$dir = "$env:LOCALAPPDATA\Programs\DahodoShot"; New-Item -ItemType Directory -Force $dir | Out-Null
Invoke-WebRequest "https://github.com/danghoangdong79/dahodo-shot/releases/latest/download/dahodo-shot-windows-x64.exe" -OutFile "$dir\dahodo-shot.exe"
Start-Process "$dir\dahodo-shot.exe"
```

**SmartScreen will probably warn you.** The file is not code-signed yet. Releases are built by [GitHub Actions](.github/workflows/release.yml) from this source, with checksums in `SHA256SUMS.txt`. You can also [build it yourself](#build).

## Also in the box

- `4×` magnifier with `#HEX` colour picker during capture (`C` copies the colour)
- Pin a capture on top of other windows (`P`)
- Copy text out of an image (right-click the shield, or `O`)
- English, Tiếng Việt, 中文, 日本語
- No account, no telemetry. Settings are a text file in `%APPDATA%\DahodoShot\settings.ini`
- Rust, Direct2D and Win32. No Electron, no .NET

<div align="center"><img src="docs/images/settings.png" alt="Settings window, Annotations page: arrow and shape style, cloud mode, note after cloud, text size, note background, stroke width" width="70%" /></div>

## How it compares

| | Snipping Tool | ShareX | Snipaste | **Dahodo Shot** |
|---|---|---|---|---|
| Auto-mask emails and phone numbers | Yes | No | No | **Yes** |
| Auto-mask API keys, tokens, IPs | No | No | No | **Yes** |
| Screen recording, uploads, workflows | Recording | **Yes, all of them** | No | No |
| License | Part of Windows | GPL-3.0 | Free for personal use | **MIT** |

Checked in December 2026 against the [Snipping Tool](https://support.microsoft.com/en-us/windows/use-snipping-tool-to-capture-screenshots-00246869-1843-655f-f220-97299b865f6b), [ShareX](https://github.com/ShareX/ShareX) and [Snipaste](https://www.snipaste.com/) pages. "No" means those pages do not mention it. Corrections are welcome. If you need recording or uploads, use ShareX.

## Shortcuts

| Key | Action |
|---|---|
| `PrtSc` | Capture: click a window or drag a region |
| `Shift+X` | Auto-Redact |
| `A` `R` `C` `H` | Arrow, shape, revision cloud, highlighter |
| `T` `N` `D` `X` | Note, step number, pen, mosaic |
| `Enter` or `Ctrl+C` | Copy and close |
| `Ctrl+S`, `Ctrl+Shift+S` | Save, save as |
| `Ctrl+Z`, `Ctrl+Y`, `Del` | Undo, redo, delete selected |

<details>
<summary>More shortcuts</summary>

| Key | Action |
|---|---|
| Right-click a tool or a placed shape | Change its style |
| Right-click a colour | Pick any colour for that slot |
| Hold `Shift` while drawing | 45° arrows, squares and circles, smoother pen |
| Draw a cloud, then just type | Note with an arrow that follows the cloud (`Esc` to skip) |
| `T` with a cloud selected | Note for that cloud |
| Mouse wheel on a note | Text size, remembered for next time |
| `K` | Crop (window mode) |
| `B`, `F` | Background frame, aspect ratio |
| `P` | Pin on top (wheel to zoom, `Ctrl`+wheel for opacity) |
| `C` during capture | Copy the colour under the cursor |

</details>

## Build

Needs a recent stable Rust (edition 2024) on Windows 10 or 11:

```powershell
git clone https://github.com/danghoangdong79/dahodo-shot.git
cd dahodo-shot
cargo test --workspace
cargo build --release -p shot-win
.\target\release\dahodo-shot.exe --try
```

Bug reports, translations and patches are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md).

MIT © 2026 [Dong.DH (Dahodo)](https://dahodo.com)
