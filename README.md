<div align="center">

<img src="assets/shot.ico" alt="" width="64" height="64" />

<h1>Dahodo Shot</h1>

<p><strong>Send the quote, not the prices.</strong><br/>
A Windows screenshot tool that hides prices, API keys, emails and phone numbers before you paste.<br/>
Free and open source. Works offline.</p>

<p>
  <a href="https://github.com/danghoangdong79/dahodo-shot/releases/latest"><img src="https://img.shields.io/github/v/release/danghoangdong79/dahodo-shot?style=flat-square&color=4ade80&label=Release" alt="Latest release" /></a>
  <a href="https://github.com/danghoangdong79/dahodo-shot/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/danghoangdong79/dahodo-shot/ci.yml?style=flat-square&label=CI" alt="CI status" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/danghoangdong79/dahodo-shot?style=flat-square&color=38bdf8" alt="MIT license" /></a>
</p>

<p>
  <a href="https://apps.microsoft.com/detail/9N8WVXL34Z4K"><strong>Get it from Microsoft Store</strong></a> &nbsp;·&nbsp;
  <a href="#install">Portable exe</a> &nbsp;·&nbsp;
  <a href="https://www.dahodo.com/en/dahodo-shot/guide/">Guide</a> &nbsp;·&nbsp;
  <a href="#shortcuts">Shortcuts</a> &nbsp;·&nbsp;
  <a href="docs/ACCURACY.md">How accurate is it?</a> &nbsp;·&nbsp;
  <a href="PRIVACY.md">Privacy</a> &nbsp;·&nbsp;
  <a href="CODE_SIGNING_POLICY.md">Code signing policy</a>
</p>

<img src="docs/images/demo.gif" alt="A quotation is captured. One click masks the Amount column, a second masks Unit price. A row is circled with a note, then the image is pasted into a chat" width="94%" />

<sub>The masks, cloud, note and toolbar come from the app itself. All data shown is made up.</sub>

</div>

## How it works

1. **`PrtSc`**, then click a window or drag a region. You edit right where you captured.
2. **`X`**, then click a price to hide its column. **`Shift+X`** finds keys, emails, IPs and phone numbers for you.
3. **`C`** to circle something and type a note.
4. **`Enter`** copies and closes. No file is left on your desktop unless you save one.

## Hide prices

<div align="center">
  <img src="docs/images/prices.png" alt="A sample quotation before and after: unit prices, amounts and the total are masked, item names and quantities stay readable" width="94%" />
  <br/><sub>Two clicks: Amount, then Unit price.</sub>
</div>

- **In a table, the whole column goes**, totals included. Names and quantities stay.
- **In a sentence, only that amount goes**, together with the amount written out in words next to it (English and Vietnamese).
- **Masks in a column are equally wide**, so nobody can count the digits.
- **You choose what to hide.** `Shift+X` leaves prices alone. If it notices some, it says so and hands you the mask tool. An amount repeated elsewhere on the page needs its own click.

## Auto-Redact

<div align="center">
  <img src="docs/images/hero-editor.png" alt="Editor with a masked API key, host and email, a revision cloud around an error, and a note pointing at it" width="88%" />
</div>

`Shift+X`, or the shield button, looks for API keys and tokens (`sk-`, `ghp_`, `AKIA`, JWT and other long random strings), IPv4 addresses, emails, phone numbers, and values next to names like `PASSWORD` or `TOKEN`.

- **Offline.** It uses the text recognition built into Windows. No upload, no temporary image on disk.
- **It re-reads what OCR skips.** Windows OCR often drops long random strings, which is what a key looks like. The app finds the text from the pixels, then reads it in short pieces.
- **The mosaic is noise, not an average of your text**, so it cannot be averaged back into letters.
- **Copy waits for the scan.** Pressing `Enter` early does not export an unmasked image.
- **Masked something you need?** Click that mask and press `Del`.

> [!IMPORTANT]
> It is a helper, not a guarantee. On a synthetic set it masked 216 of 224 secrets. **Always look at the image before you send it**, and cover anything it missed with the mosaic tool (`X`). [Full results and how to run them](docs/ACCURACY.md).

## Clouds and notes

<div align="center">
  <img src="docs/images/cloud-note.gif" alt="A cloud is drawn around a door on a floor plan, a note is typed straight away, then the note is dragged and its arrow follows" width="80%" />
</div>

- **Drag across for a box, go round for a loop.** The app tells which one you meant and smooths a shaky hand.
- **Type as soon as you let go.** The note looks for a quiet spot nearby, and its arrow stays attached when you move either one.
- **Readable on any screen.** Text and lines follow the display scale. Marks on white pages get a thin white edge and a white note card.

## Also in the box

- Arrows (straight, bendable, zigzag), rotatable shapes, step numbers, highlighter, pen, crop
- `4×` magnifier with `#HEX` colour picker during capture
- Pin a capture (`P`) or a clipboard image (`Alt+Shift+P`) on top of other windows
- Copy text out of an image (`O`)
- English, Tiếng Việt, 中文, 日本語
- No account, no telemetry. Settings are a text file in `%APPDATA%\DahodoShot\settings.ini`
- Rust, Direct2D and Win32. No Electron, no .NET

## Install

For 64-bit Windows 11, and Windows 10 version 1809 or later. Windows 11 22H2 and later show a glass background; older versions show a solid dark one.

**[Get it from Microsoft Store](https://apps.microsoft.com/detail/9N8WVXL34Z4K)** (recommended). Free, signed by Microsoft, and the Store keeps it up to date.

**Or use the portable exe.** Download [`dahodo-shot-windows-x64.exe`](https://github.com/danghoangdong79/dahodo-shot/releases/latest) (1.6 MB) and run it. There is no installer. New versions are not installed for you.

Either way, turn on **Settings → General → Start with Windows** if you want it ready after every restart. Run one of the two, not both, or they will compete for the same shortcut.

> [!NOTE]
> **Windows SmartScreen will probably warn you about the portable exe**, because that file is not code-signed yet. Releases are built by [GitHub Actions](.github/workflows/release.yml) from this source, with checksums in `SHA256SUMS.txt`. See our [Code signing policy](CODE_SIGNING_POLICY.md) and [third-party licenses](THIRD-PARTY-LICENSES.txt). You can also [build it yourself](#build).

**Uninstall:** For the Store app, right-click it in Start and choose **Uninstall**. For the portable exe, turn off **Settings → General → Start with Windows**, quit from the system tray, and delete `dahodo-shot.exe` and `%APPDATA%\DahodoShot`.

<details>
<summary>Get the portable exe from PowerShell</summary>

```powershell
$dir = "$env:LOCALAPPDATA\Programs\DahodoShot"; New-Item -ItemType Directory -Force $dir | Out-Null
Invoke-WebRequest "https://github.com/danghoangdong79/dahodo-shot/releases/latest/download/dahodo-shot-windows-x64.exe" -OutFile "$dir\dahodo-shot.exe"
Start-Process "$dir\dahodo-shot.exe"
```

</details>

## How it compares

| | Snipping Tool | ShareX | Snipaste | **Dahodo Shot** |
|---|---|---|---|---|
| Auto-mask emails and phone numbers | Yes | No | No | **Yes** |
| Auto-mask API keys, tokens, IPs | No | No | No | **Yes** |
| Screen recording, uploads, workflows | Recording | **Yes, all of them** | No | No |
| License | Part of Windows | GPL-3.0 | Free for personal use | **MIT** |

Checked in December 2026 against the [Snipping Tool](https://support.microsoft.com/en-us/windows/use-snipping-tool-to-capture-screenshots-00246869-1843-655f-f220-97299b865f6b), [ShareX](https://github.com/ShareX/ShareX) and [Snipaste](https://www.snipaste.com/) pages. "No" means those pages do not mention it. Corrections are welcome. If you need recording or uploads, use ShareX.

## Shortcuts

The [guide](https://www.dahodo.com/en/dahodo-shot/guide/) shows these in use, with short clips ([tiếng Việt](https://www.dahodo.com/dahodo-shot/huong-dan/)).

| Key | Action |
|---|---|
| `PrtSc` or `Alt+Shift+S` | Capture: click a window or drag a region |
| `Shift+X` | Auto-Redact |
| `X`, then click a price | Mask that amount or its whole column |
| `A` `R` `C` `H` | Arrow, shape, revision cloud, highlighter |
| `T` `N` `D` `X` | Note, step number, pen, mosaic |
| `Enter` or `Ctrl+C` | Copy and close |
| `Ctrl+S`, `Ctrl+Shift+S` | Save, save as |
| `Ctrl+Z`, `Ctrl+Y`, `Del` | Undo, redo, delete selected |

**`PrtSc` opens the Windows Snipping Tool instead?** Recent versions of Windows 11 keep that key for themselves. Turn off the **Print screen key** option in Windows **Settings → Accessibility → Keyboard**, and `PrtSc` opens Dahodo Shot. If it does not, restart the app. `Alt+Shift+S` does not need this setting.

<details>
<summary>More shortcuts</summary>

| Key | Action |
|---|---|
| Right-click a tool or a placed shape | Change its style |
| Right-click a colour | Pick any colour for that slot |
| Drag the rotate knob on any shape | Rotate freely (hold `Shift` for 15° snap; double-click to reset box shapes to 0°) |
| Path arrow / Triangle | Click vertices (`Shift` for 45°, `Backspace` to undo vertex, double-click / right-click / `Enter` to finish) |
| Hold `Shift` while drawing | 45° arrows, squares and circles, smoother pen |
| Draw a cloud, then just type | Note with an arrow that follows the cloud (`Esc` to skip) |
| `T` with a cloud selected | Note for that cloud |
| Mouse wheel on a note | Text size, remembered for next time |
| `K` | Crop (window mode) |
| `B`, `F` | Background frame, aspect ratio |
| `P` | Pin on top (drag corners to resize, wheel or `+`/`-`/`0` to zoom, `Ctrl`+wheel for opacity) |
| `Alt+Shift+P` | Pin an image from the clipboard (customizable in Settings → Shortcuts) |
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
