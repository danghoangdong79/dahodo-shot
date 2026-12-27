//! Offline Windows native OCR (Windows.Media.Ocr) — zero bundled models, supports VN + EN.
//! Provides both plain text extraction and per-word bounding boxes for 1-click Smart Auto-Redact.

use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use shot_core::{ImageBuf, RectI, save_png};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
static OCR_SEQ: AtomicU64 = AtomicU64::new(1);

/// Enhance Dark-Mode screenshots (invert max-channel brightness + contrast stretch to crisp black
/// text on white) so Windows.Media.Ocr reads syntax-highlighted dark IDEs accurately while keeping
/// exact pixel coordinates untouched.
fn prepare_ocr_image(img: &ImageBuf) -> ImageBuf {
    let px = &img.data;
    if px.len() < 4 {
        return img.clone();
    }
    let total_px = px.len() / 4;
    let step = (total_px / 4096).max(1);
    let mut sum = 0u64;
    let mut cnt = 0u64;
    let mut i = 0usize;
    while i < total_px {
        let o = i * 4;
        let luma = (px[o] as u64 * 299 + px[o + 1] as u64 * 587 + px[o + 2] as u64 * 114) / 1000;
        sum += luma;
        cnt += 1;
        i += step;
    }
    let avg_luma = sum.checked_div(cnt).unwrap_or(255);
    if avg_luma >= 115 {
        return img.clone();
    }

    let mut out = Vec::with_capacity(px.len());
    for chunk in px.as_chunks::<4>().0 {
        // Max channel preserves full brightness of colored code tokens (red, green, cyan, violet)
        let peak = chunk[0].max(chunk[1]).max(chunk[2]) as f32;
        let norm = ((peak - 26.0) / 184.0).clamp(0.0, 1.0);
        let inv = ((1.0_f32 - norm) * 255.0).round() as u8;
        out.extend_from_slice(&[inv, inv, inv, 255]);
    }
    ImageBuf::from_rgba(img.width, img.height, out)
}

fn run_ocr_script(img: &ImageBuf, body: &str) -> Result<String, String> {
    let seq = OCR_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp =
        std::env::temp_dir().join(format!("dahodo-shot-ocr-{}-{seq}.png", std::process::id()));
    let prepared = prepare_ocr_image(img);
    save_png(&prepared, &tmp)?;

    let ps = format!(
        r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$ImgPath = $env:DAHODO_OCR_IMG
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }})[0]
function Await($op, $type) {{
    $t = $asTaskGeneric.MakeGenericMethod($type).Invoke($null, @($op))
    $t.Wait() | Out-Null
    return $t.Result
}}
[Windows.Storage.StorageFile,Windows.Storage,ContentType=WindowsRuntime] | Out-Null
[Windows.Graphics.Imaging.BitmapDecoder,Windows.Graphics.Imaging,ContentType=WindowsRuntime] | Out-Null
[Windows.Media.Ocr.OcrEngine,Windows.Media.Ocr,ContentType=WindowsRuntime] | Out-Null
$file = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync($ImgPath)) ([Windows.Storage.StorageFile])
$stream = Await ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
$dec = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
$bmp = Await ($dec.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
$engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages()
if (-not $engine) {{ throw 'Windows OCR language pack unavailable' }}
$res = Await ($engine.RecognizeAsync($bmp)) ([Windows.Media.Ocr.OcrResult])
{body}
"#
    );

    let out = Command::new("powershell.exe")
        .env("DAHODO_OCR_IMG", &tmp)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &ps,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let _ = std::fs::remove_file(&tmp);

    let out = out.map_err(|e| format!("OCR launch failed: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("OCR failed: {}", err.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

pub fn extract_text_native(img: &ImageBuf) -> Result<String, String> {
    let raw = run_ocr_script(
        img,
        r#"($res.Lines | ForEach-Object { $_.Text }) -join "`n""#,
    )?;
    Ok(raw.trim().to_string())
}

/// Extract every OCR word along with its pixel bounding box in source image coordinates.
pub fn extract_word_boxes_native(img: &ImageBuf) -> Result<Vec<(String, RectI)>, String> {
    let body = r#"
foreach ($line in $res.Lines) {
    foreach ($w in $line.Words) {
        $r = $w.BoundingRect
        $x = [int][Math]::Floor($r.X)
        $y = [int][Math]::Floor($r.Y)
        $rw = [int][Math]::Ceiling($r.Width)
        $rh = [int][Math]::Ceiling($r.Height)
        $txt = ($w.Text -replace "[\r\n\t]+", " ")
        Write-Output "$x`t$y`t$rw`t$rh`t$txt"
    }
}
"#;
    let raw = run_ocr_script(img, body)?;
    let mut boxes = Vec::new();
    for line in raw.lines() {
        let mut parts = line.splitn(5, '\t');
        let (Some(xs), Some(ys), Some(ws), Some(hs), Some(txt)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            continue;
        };
        if let (Ok(x), Ok(y), Ok(w), Ok(h)) = (
            xs.trim().parse::<i32>(),
            ys.trim().parse::<i32>(),
            ws.trim().parse::<i32>(),
            hs.trim().parse::<i32>(),
        ) {
            boxes.push((txt.trim().to_string(), RectI { x, y, w, h }));
        }
    }
    Ok(boxes)
}
