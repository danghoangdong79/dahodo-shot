# Dahodo Shot — Architecture & Design Rules

A fast, zero-bloat, 100% native Rust screenshot capture, annotation, privacy redaction, and studio beautifier for Windows 11.

## Rules

1. **Zero bloat:** Pure native Rust + Win32 + `tiny-skia`. No Electron, no WebView2, no .NET, no background telemetry, no account required.
2. **4K DPI-native from line 1:** Runs in `PerMonitorV2` DPI awareness; captures 1:1 physical pixels without Windows bitmap scaling blur.
3. **Zero CPU at idle:** Sleeps in the Win32 message loop (`GetMessageW`) while waiting in the system tray.
4. **Core logic stays platform-free:** Document state, undo/redo, pixel redaction, vector annotation rendering, and studio backdrop compositing live in `crates/shot-core` with deterministic unit tests.
5. **Safe to try:** `--try` runs a single capture-and-edit flow without modifying startup or hijacking `PrtSc`. In normal mode the app listens for `PrtSc` (can be turned off in Settings) and `Alt+Shift+S`.

## Crates

- `crates/shot-core`: Image buffer, pixelate/blur redaction, anti-aliased vector annotations (Arrow, Rect, Step Badge, Highlight), Quiet Graphite studio beautifier (rounded card, soft drop shadow, glass rim, curated backdrops), undo/redo state, and unit tests.
- `crates/shot-win`: Win32 `BitBlt` full virtual-screen capture, frozen region selection overlay, interactive Quiet Graphite Quick-Editor window, Windows `CF_DIB` clipboard copy, PNG saver, Windows native OCR, and system tray + global hotkey.
