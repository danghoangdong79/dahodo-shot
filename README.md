<div align="center">

<img src="assets/shot.ico" alt="" width="64" height="64" />

<h1>Dahodo Shot</h1>

<p><strong>Hide API keys, emails, phone numbers and prices before you paste a screenshot.</strong><br/>
A native Windows screenshot tool in one small file, under 2 MB. Everything runs on your PC.</p>

<p>
  <a href="https://github.com/danghoangdong79/dahodo-shot/releases/latest"><img src="https://img.shields.io/github/v/release/danghoangdong79/dahodo-shot?style=flat-square&color=4ade80&label=Release" alt="Latest release" /></a>
  <a href="https://github.com/danghoangdong79/dahodo-shot/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/danghoangdong79/dahodo-shot/ci.yml?style=flat-square&label=CI" alt="CI status" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/danghoangdong79/dahodo-shot?style=flat-square&color=38bdf8" alt="MIT license" /></a>
</p>

<p>
  <a href="https://github.com/danghoangdong79/dahodo-shot/releases/latest"><strong>Download for Windows x64</strong></a> &nbsp;·&nbsp;
  <a href="#install">Install</a> &nbsp;·&nbsp;
  <a href="#auto-redact">Auto-Redact</a> &nbsp;·&nbsp;
  <a href="#hide-prices">Hide prices</a> &nbsp;·&nbsp;
  <a href="#clouds-and-notes">Clouds and notes</a> &nbsp;·&nbsp;
  <a href="#shortcuts">Shortcuts</a>
</p>

<img src="docs/images/demo.gif" alt="A screenshot with a visible API key is captured, redacted with Shift+X, marked up and pasted into a chat" width="94%" />

</div>

## What it does

1. **`PrtSc`** to capture a window or drag a region. You edit right where you captured, or in a window if you prefer.
2. **`Shift+X`** to find and mask phone numbers, emails and keys. For [prices](#hide-prices), press `X` and click one.
3. Mark it up: [revision clouds with notes](#clouds-and-notes), bendable & zigzag path arrows, rotatable shapes, 3-point triangles, step numbers, highlighter, crop. The app remembers the last tool and colour you picked.
4. **`Enter`** copies and closes. No file is left on your desktop unless you ask for one.

<div align="center">
  <img src="docs/images/hero-editor.png" alt="Editor with three masked secrets, a revision cloud around an error, and a note pointing at it" width="94%" />
  <br/><sub>Real app window: one click on the shield masked the key, the host and the email. All data shown is made up.</sub>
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

## Hide prices

Send a quotation or a contract page without the numbers. Press `X`, then click a price.

<div align="center">
  <img src="docs/images/prices.png" alt="A sample quotation before and after: unit prices, amounts, the total and the amount in words are masked, quantities stay readable" width="94%" />
  <br/><sub>Three clicks: Amount, Unit price, and the figure in the sentence. All data shown is made up.</sub>
</div>

- **In a table, the whole column goes**, totals included. Quantities and names stay. Clicking the column heading works too.
- **In a sentence, only that amount goes**, together with the amount written out in words next to it (English and Vietnamese).
- **All masks in a column are equally wide**, so the number of digits does not show.
- **Not automatic.** `Shift+X` leaves prices alone. If it notices some, it says so and switches to the mask tool, so your next click on a price hides it. An amount repeated elsewhere on the page needs its own click. `Ctrl+Z` takes back one click.

On made-up samples, 156 clicks in tables hid all 1,092 figures, and 144 clicks on contract pages, half of them blurred and tilted like a scan, hid every amount. Masks sometimes cover the word next to the amount, as they do with "is" in the picture. The tests are [`column_bench.py`](tests/column_bench.py) and [`contract_bench.py`](tests/contract_bench.py).

## Auto-Redact

It looks for API keys and tokens (`sk-`, `ghp_`, `AKIA`, JWT and other long random strings), IPv4 addresses, emails, phone numbers, and values next to names like `PASSWORD`, `SECRET` or `TOKEN`.

- **Offline.** It uses the text recognition built into Windows, in-process. No upload, no temporary image on disk.
- **It re-reads what OCR skips.** Windows OCR often drops long random strings, which is what a key looks like. The app finds text from the pixels first, then reads each unspaced string in short pieces.
- **The mosaic cannot be averaged back into text.** On a plain background, blocks use only the background colour and fixed noise. Elsewhere they borrow the rough colours of a larger area, never the average of the characters under them.
- **Copy waits for the scan.** Pressing `Enter` early does not export an unmasked image.
- **Sizes and material codes normally stay readable.** `L3100*W600*H850mm` or `MFC-AC-4041-ST9-18mm` looks a lot like a key, so the app checks for that shape first.
- **Masked something you need?** Click that mask and press `Del`. The others stay. `Ctrl+Z` right after the scan removes all of them.

> [!IMPORTANT]
> Auto-Redact is a helper, not a guarantee. **Always look at the image before you send it**, and cover anything it missed with the mosaic tool (`X`).

How often does it miss? On a synthetic set (7 kinds of secret, 4 fonts, 4 sizes, light and dark, 224 lines) it masked 216. All 8 misses were AWS secret keys set in bold Courier. It also masked 1 of 256 harmless lines by mistake. On a second set, with Vietnamese phone numbers, amounts and dates, it missed 4 of 352 and masked 4 of 384 by mistake. On 960 made-up lines of sizes and material codes, as in a bill of quantities, it masked 13 by mistake. Your screens will differ. Run it yourself with [`redact_bench.py`](tests/redact_bench.py) and [`size_bench.py`](tests/size_bench.py), and please [open an issue](https://github.com/danghoangdong79/dahodo-shot/issues) with a made-up sample if something slips through.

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
- Pin a capture (`P`) or any clipboard image (`Alt+Shift+P`, customizable in **Settings → Shortcuts**) on top — drag corners to resize, wheel or `+`/`-`/`0` to zoom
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
| `X`, then click a price | Mask that amount or its whole column |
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
| Drag the rotate knob above any shape | Rotate freely (hold `Shift` for 15° snap; double-click to reset box shapes to 0°) |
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
