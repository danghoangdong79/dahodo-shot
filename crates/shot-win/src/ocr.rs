//! Offline text recognition through the OCR engine built into Windows (`Windows.Media.Ocr`).
//! Called in-process: no helper process and no temporary image on disk.

use shot_core::{
    ImageBuf, RectI, SensitiveKind, find_column, find_sensitive, has_prices, normalized_crop,
    segment_text,
};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::{OcrEngine, OcrResult};
use windows::Security::Cryptography::CryptographicBuffer;

use crate::shell_dialogs::keep_winrt_loaded;

/// Dark screenshots are inverted and stretched to dark-on-light, which OCR reads far better.
fn prepare_ocr_image(img: &ImageBuf) -> Option<ImageBuf> {
    let px = img.data.as_chunks::<4>().0;
    if px.is_empty() {
        return None;
    }
    let step = (px.len() / 4096).max(1);
    let (mut sum, mut cnt) = (0u64, 0u64);
    for p in px.iter().step_by(step) {
        sum += (p[0] as u64 * 299 + p[1] as u64 * 587 + p[2] as u64 * 114) / 1000;
        cnt += 1;
    }
    if sum / cnt >= 115 {
        return None;
    }
    let mut out = Vec::with_capacity(img.data.len());
    for p in px {
        // The brightest channel keeps coloured code tokens as strong as white ones.
        let peak = p[0].max(p[1]).max(p[2]) as f32;
        let ink = 255 - (((peak - 26.0) / 184.0).clamp(0.0, 1.0) * 255.0).round() as u8;
        out.extend_from_slice(&[ink, ink, ink, 255]);
    }
    Some(ImageBuf::from_rgba(img.width, img.height, out))
}

struct Reader {
    engine: OcrEngine,
    max_side: u32,
}

impl Reader {
    fn new() -> Result<Self, String> {
        keep_winrt_loaded();
        let engine = OcrEngine::TryCreateFromUserProfileLanguages()
            .map_err(|e| format!("Windows OCR unavailable: {e}"))?;
        let max_side = OcrEngine::MaxImageDimension().unwrap_or(2600);
        Ok(Self { engine, max_side })
    }

    fn read(&self, img: &ImageBuf) -> windows::core::Result<OcrResult> {
        let mut bgra = img.data.clone();
        for p in bgra.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        let buf = CryptographicBuffer::CreateFromByteArray(&bgra)?;
        let bmp = SoftwareBitmap::CreateCopyFromBuffer(
            &buf,
            BitmapPixelFormat::Bgra8,
            img.width as i32,
            img.height as i32,
        )?;
        self.engine.RecognizeAsync(&bmp)?.get()
    }

    /// Tiles only when a capture is larger than the engine accepts.
    fn tiles(&self, img: &ImageBuf) -> Vec<RectI> {
        let side = self.max_side.max(400);
        let step = side - 200;
        let starts = |len: u32| {
            let mut v = vec![0u32];
            while v[v.len() - 1] + side < len {
                v.push(v[v.len() - 1] + step);
            }
            v
        };
        let mut out = Vec::new();
        for y in starts(img.height) {
            for x in starts(img.width) {
                out.push(RectI {
                    x: x as i32,
                    y: y as i32,
                    w: side.min(img.width - x) as i32,
                    h: side.min(img.height - y) as i32,
                });
            }
        }
        out
    }

    fn words(&self, img: &ImageBuf) -> Result<Vec<(String, RectI)>, String> {
        let prepared = prepare_ocr_image(img);
        let src = prepared.as_ref().unwrap_or(img);
        let tiles = self.tiles(src);
        let mut out = Vec::new();
        for t in &tiles {
            let res = if tiles.len() == 1 {
                self.read(src)
            } else {
                self.read(&src.crop(*t))
            };
            let mut collect = || -> windows::core::Result<()> {
                for line in res.clone()?.Lines()? {
                    for w in line.Words()? {
                        let r = w.BoundingRect()?;
                        let rect = RectI {
                            x: t.x + r.X.floor() as i32,
                            y: t.y + r.Y.floor() as i32,
                            w: r.Width.ceil() as i32,
                            h: r.Height.ceil() as i32,
                        };
                        out.push((w.Text()?.to_string(), rect));
                    }
                }
                Ok(())
            };
            collect().map_err(|e| format!("OCR failed: {e}"))?;
        }
        Ok(out)
    }
}

pub fn extract_text_native(img: &ImageBuf) -> Result<String, String> {
    let reader = Reader::new()?;
    let prepared = prepare_ocr_image(img);
    let src = prepared.as_ref().unwrap_or(img);
    let mut lines = Vec::new();
    for t in reader.tiles(src) {
        let mut collect = || -> windows::core::Result<()> {
            for line in reader.read(&src.crop(t))?.Lines()? {
                lines.push(line.Text()?.to_string());
            }
            Ok(())
        };
        collect().map_err(|e| format!("OCR failed: {e}"))?;
    }
    Ok(lines.join("\n").trim().to_string())
}

/// Every sensitive item in the image, as rectangles ready to be masked, and whether prices are left.
pub fn scan_sensitive(img: &ImageBuf) -> Result<(Vec<(SensitiveKind, RectI)>, bool), String> {
    let reader = Reader::new()?;
    let words = reader.words(img)?;
    let runs = segment_text(img);
    let hits = find_sensitive(&words, &runs, img.width, img.height, |rect, text_h| {
        reader
            .read(&normalized_crop(img, rect, text_h))
            .and_then(|r| r.Text())
            .map(|t| t.to_string().split_whitespace().collect())
            .unwrap_or_default()
    });
    let masked: Vec<RectI> = hits.iter().map(|(_, r)| *r).collect();
    let prices = has_prices(&words, &masked);
    Ok((hits, prices))
}

/// Every figure in the column at `at`, as equally wide rectangles.
pub fn scan_column(img: &ImageBuf, at: (i32, i32)) -> Result<Vec<(SensitiveKind, RectI)>, String> {
    let reader = Reader::new()?;
    let words = reader.words(img)?;
    let runs = segment_text(img);
    let read = |rect, text_h| {
        reader
            .read(&normalized_crop(img, rect, text_h))
            .and_then(|r| r.Text())
            .map(|t| t.to_string())
            .unwrap_or_default()
    };
    Ok(find_column(&words, &runs, at, img.width, img.height, read)
        .into_iter()
        .map(|r| (SensitiveKind::Figure, r))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every Auto-Redact runs on a new thread, so Windows must not unload between two of them.
    #[test]
    fn ocr_works_again_on_a_new_thread() {
        for _ in 0..3 {
            std::thread::spawn(|| {
                let img = ImageBuf::from_rgba(200, 80, vec![255; 200 * 80 * 4]);
                // Some Windows editions have no OCR language installed.
                if let Ok(reader) = Reader::new() {
                    reader.read(&img).expect("OCR result");
                }
            })
            .join()
            .expect("OCR thread");
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
}
