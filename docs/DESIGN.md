# Dahodo Shot — Architecture & Design Rules

A fast, zero-bloat, 100% native Rust screenshot capture, annotation, privacy redaction, and studio beautifier for Windows 10 (1809 or later) and Windows 11.

## Rules

1. **Zero bloat:** Pure native Rust + Win32 + `tiny-skia`. No Electron, no WebView2, no .NET, no background telemetry, no account required.
2. **4K DPI-native from line 1:** Runs in `PerMonitorV2` DPI awareness; captures 1:1 physical pixels without Windows bitmap scaling blur.
3. **Zero CPU at idle:** Sleeps in the Win32 message loop (`GetMessageW`) while waiting in the system tray.
4. **Core logic stays platform-free:** Document state, undo/redo, pixel redaction, vector annotation rendering, and studio backdrop compositing live in `crates/shot-core` with deterministic unit tests.
5. **Safe to try:** `--try` runs a single capture-and-edit flow without modifying startup or hijacking `PrtSc`. In normal mode the app listens for `PrtSc` (can be turned off in Settings) and `Alt+Shift+S`.
6. **Windows 11 extras are optional:** When Windows refuses the live blur, windows paint a solid dark background. When `Segoe UI Variable` or `Segoe Fluent Icons` is missing, `Segoe UI` and `Segoe MDL2 Assets` take over. Set `DAHODO_SHOT_WIN10_LOOK=1` to see that look on Windows 11. A new icon must exist in both icon fonts or get a stand-in; a test checks this.

## Crates

- `crates/shot-core`: Image buffer, pixelate/blur redaction, anti-aliased vector annotations (Arrow, Rect, Step Badge, Highlight), Quiet Graphite studio beautifier (rounded card, soft drop shadow, glass rim, curated backdrops), undo/redo state, and unit tests.
- `crates/shot-win`: Win32 `BitBlt` full virtual-screen capture, frozen region selection overlay, interactive Quiet Graphite Quick-Editor window, Windows `CF_DIB` clipboard copy, PNG saver, Windows native OCR, and system tray + global hotkey.

## Mark sizes and looks (0.8.8)

- Every size is in logical pixels times `Document::mark_scale`, the scale of the screen the capture came from. Never use raw pixel constants for marks.
- Notes: long edge x 0.020, 16 to 26 logical px, times `text_scale` (S 80, M 100, L 140, XL 190 percent). The wheel changes and remembers it.
- Marks on light areas get a white halo, on dark areas a soft shadow (`Document::edge_for`). Notes and frames left on Auto choose light or dark the same way.
- Clouds: `read_cloud_gesture` decides between a box (drag across), a closed smooth loop (go round) and a band around a thin swipe. `Shift` forces a box.
- A note belongs to its cloud through `link`; the arrow is computed on every draw, never stored. An offered note that stays empty leaves no trace and does not swallow shortcuts.
