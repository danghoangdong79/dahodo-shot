//! Dahodo Shot — Lightweight native Rust screenshot studio for Windows 11.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod clipboard;
mod d2d;
mod editor;
mod icon;
mod ocr;
mod overlay;
mod pin;
mod settings_win;
mod shell_dialogs;
mod tray;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use shot_core::{
    Annotation, AppSettings, Document, load_png, make_demo_document, render_final, save_png,
};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

static CAPTURE_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn run_capture_flow_mode(detach_pin: bool) {
    if CAPTURE_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    struct ResetGuard;
    impl Drop for ResetGuard {
        fn drop(&mut self) {
            CAPTURE_ACTIVE.store(false, Ordering::SeqCst);
        }
    }
    let _guard = ResetGuard;

    if let Ok(cap) = capture::capture_virtual_screen() {
        let settings = AppSettings::load();
        if settings.inline_overlay {
            if let Some(held) = overlay::select_region_hold(&cap)
                && let Some((pinned_img, pos)) = editor::open_inline_overlay(cap, held)
            {
                if detach_pin {
                    std::thread::spawn(move || pin::open_pinned_at(pinned_img, Some(pos)));
                } else {
                    pin::open_pinned_at(pinned_img, Some(pos));
                }
            }
        } else if let Some(region) = overlay::select_region(&cap) {
            let cropped = cap.crop_rgba(region);
            if let Some(pinned_img) = editor::open_editor(cropped) {
                if detach_pin {
                    std::thread::spawn(move || pin::open_pinned(pinned_img));
                } else {
                    pin::open_pinned(pinned_img);
                }
            }
        }
    }
}

pub fn run_capture_flow() {
    run_capture_flow_mode(true);
}

pub fn pin_clipboard_flow() {
    if let Some(img) = clipboard::read_image_from_clipboard() {
        std::thread::spawn(move || pin::open_pinned(img));
    }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") | Some("-V") => {
            println!("Dahodo Shot {}", env!("CARGO_PKG_VERSION"));
        }
        Some("--demo") => {
            let out = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("dahodo-shot-demo.png"));
            let doc = make_demo_document();
            let img = render_final(&doc, None);
            if let Err(e) = save_png(&img, &out) {
                eprintln!("Demo render error: {e}");
                std::process::exit(1);
            }
            println!(
                "Rendered demo ({}x{}) -> {}",
                img.width,
                img.height,
                out.display()
            );
        }
        Some("--test-redact") => {
            let Some(inp) = args.get(1).map(PathBuf::from) else {
                eprintln!("Usage: dahodo-shot --test-redact <in.png> <out.png> [x y]");
                std::process::exit(2);
            };
            let out = args
                .get(2)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("redacted.png"));
            let img = match load_png(&inp) {
                Ok(i) => i,
                Err(e) => {
                    eprintln!("Load error: {e}");
                    std::process::exit(1);
                }
            };
            // With `x y`, mask the column of figures at that point instead.
            let at = |i: usize| args.get(i).and_then(|v| v.parse::<i32>().ok());
            let found = match (at(3), at(4)) {
                (Some(x), Some(y)) => ocr::scan_column(&img, (x, y)).map(|h| (h, false)),
                _ => ocr::scan_sensitive(&img),
            };
            let (hits, prices) = match found {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("OCR error: {e}");
                    std::process::exit(1);
                }
            };
            let mut doc = Document::new(img);
            doc.beautify.enabled = false;
            let anns: Vec<Annotation> = hits
                .iter()
                .map(|(_, rect)| Annotation::Blur {
                    rect: *rect,
                    angle: 0.0,
                    block_size: 14,
                })
                .collect();
            doc.push_batch(anns);
            let rendered = render_final(&doc, None);
            if let Err(e) = save_png(&rendered, &out) {
                eprintln!("Save error: {e}");
                std::process::exit(1);
            }
            println!(
                "Redacted sensitive regions: {} -> {}",
                hits.len(),
                out.display()
            );
            if prices {
                println!("Prices left: click one to mask it");
            }
        }
        Some("--open") => {
            let Some(inp) = args.get(1).map(PathBuf::from) else {
                eprintln!("Usage: dahodo-shot --open <image.png>");
                std::process::exit(2);
            };
            match load_png(&inp) {
                Ok(img) => {
                    if let Some(pinned) = editor::open_editor(img) {
                        pin::open_pinned(pinned);
                    }
                }
                Err(e) => {
                    eprintln!("Load error: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("--settings") => {
            settings_win::open_settings_window(false);
            // Keep process alive until settings window closes
            std::thread::sleep(std::time::Duration::from_millis(120));
            while settings_win::is_settings_open() {
                std::thread::sleep(std::time::Duration::from_millis(80));
            }
        }
        // Used by the Store package test: `--autostart [on|off]`.
        Some("--autostart") => {
            if let Some(v) = args.get(1)
                && let Err(e) = shell_dialogs::set_autostart_enabled(v == "on")
            {
                eprintln!("Autostart error: {e}");
                std::process::exit(1);
            }
            println!(
                "store={} autostart={}",
                shell_dialogs::is_packaged(),
                shell_dialogs::is_autostart_enabled()
            );
        }
        Some("--pin-clipboard") => {
            if let Some(img) = clipboard::read_image_from_clipboard() {
                pin::open_pinned(img);
            }
        }
        Some("--try") | Some("--capture") => {
            run_capture_flow_mode(false);
        }
        _ => {
            tray::run_tray_loop();
        }
    }
    d2d::release_shared();
}
