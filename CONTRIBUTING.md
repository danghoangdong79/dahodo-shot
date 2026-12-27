# Contributing to Dahodo Shot

Thank you for your interest in contributing to **Dahodo Shot**!

## Design Principles (Please Read Before Coding)

1. **Stay ultra-lightweight:** Single native Rust binary (`~1–2 MB`), low idle RAM, zero Electron / WebView2 / `.NET` / Qt runtime bloat.
2. **100% Offline & Private:** Never add network telemetry, analytics, or silent cloud uploads.
3. **Zero External Heavy Dependencies:** Prefer native Win32 (`windows` / `windows-sys`) and pure Rust (`shot-core` stays OS-agnostic and unit-tested).
4. **Win32 Stability Rules:**
   - Never call `PostQuitMessage(0)` outside `crates/shot-win/src/tray.rs` — child windows (`overlay`, `editor`, `pin`, `settings_win`) use a local `closed: bool` loop and clear `GWLP_USERDATA = 0` in `WM_NCDESTROY`.
   - Always avoid `.clamp(min, dynamic_max)` where `dynamic_max` could be `< min`.
5. **Multilingual Consistency:** Any new user-facing string must be added to `crates/shot-core/src/i18n.rs` across all supported languages (`EN`, `VI`, `ZH`, `JA`).

## Local Verification

Before opening a Pull Request, please ensure all checks pass cleanly:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Pull Request Workflow

1. Fork the repository and create a focused feature/fix branch from `main`.
2. Keep PRs concise and attach a screenshot or short clip for UI changes.
3. CI (`windows-latest`) automatically verifies formatting, Clippy, tests, and release build on every PR.
4. Maintainers review and merge approved PRs.
