//! Dedicated 2-column Smooth-style Tabbed Live Acrylic Settings Window for Dahodo Shot.
//! Directly modeled after `fursonek/smooth/crates/shell/src/views/settings.rs`:
//! - Clean pure-dark active sidebar pill with crisp `1.3px` user-chosen Accent ring (zero muddy wash)
//! - Single-line `50px` Smooth rows for self-explanatory settings + `60px` rows only when needed
//! - Strict right-column vertical alignment (`164px` / `234px` / `284px` uniform segmented pills)
//! - 1-row 6-tile localized Arrow picker (fits all 5 tabs cleanly with zero unnecessary scrollbars)
//! - Live 6-color Accent picker (`Mint`, `Lime`, `Sky`, `Amber`, `Coral`, `Ivory`) & 4 languages (`EN/VI/ZH/JA`).

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use shot_core::{
    AccentColor, AppSettings, ArrowStyle, BackdropPreset, CloudArcSize, CloudMode,
    DEFAULT_HOTKEY_MODS, DEFAULT_HOTKEY_VK, DEFAULT_PIN_HOTKEY_MODS, DEFAULT_PIN_HOTKEY_VK,
    Language, Rgba, ShapeStyle, Strings, StrokeSize, TextNoteStyle, format_hotkey,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint, MonitorFromWindow, ScreenToClient, UpdateWindow, ValidateRect,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForMonitor, GetDpiForSystem, GetDpiForWindow, MDT_EFFECTIVE_DPI,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_CONTROL, VK_ESCAPE, VK_LCONTROL, VK_LMENU,
    VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetClientRect, GetCursorPos, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, HICON, HTCAPTION, HTCLIENT, HWND_NOTOPMOST, HWND_TOPMOST,
    ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_HAND, IsWindow, LoadCursorW, MSG, PostMessageW,
    RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_RESTORE, SW_SHOW, SWP_NOMOVE, SWP_NOSIZE,
    SendMessageW, SetCursor, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, WM_APP, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCCREATE, WM_NCDESTROY, WM_NCHITTEST, WM_PAINT, WM_SETCURSOR,
    WM_SETFOCUS, WM_SETICON, WM_SIZE, WM_SYSKEYDOWN, WNDCLASSW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::d2d::{
    D2dColor, D2dRenderer, TextAlign, enable_win11_glass_backdrop, set_window_cloaked,
};
use crate::icon::{load_app_icon, wide};
use crate::shell_dialogs::{
    cleanup_old_captures, is_autostart_enabled, open_windows_settings, pick_custom_color,
    pick_folder, set_autostart_enabled,
};
use crate::tray::notify_tray_settings_changed;

pub const WM_APP_SETTINGS_CHANGED: u32 = WM_APP + 12;
pub const WM_APP_HOTKEY_STATUS: u32 = WM_APP + 15;

pub fn notify_settings_hotkey_status() {
    let existing = ACTIVE_SETTINGS_HWND.load(Ordering::SeqCst) as HWND;
    if !existing.is_null() {
        unsafe {
            if IsWindow(existing) != 0 {
                let _ = PostMessageW(existing, WM_APP_HOTKEY_STATUS, 0, 0);
            }
        }
    }
}

static ACTIVE_SETTINGS_HWND: AtomicIsize = AtomicIsize::new(0);
static ACTIVE_EDITOR_HWND: AtomicIsize = AtomicIsize::new(0);
static SETTINGS_TOPMOST: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    General,
    Annotations,
    Appearance,
    Shortcuts,
    About,
}

impl Tab {
    const ALL: [Self; 5] = [
        Self::General,
        Self::Annotations,
        Self::Appearance,
        Self::Shortcuts,
        Self::About,
    ];

    fn glyph(self) -> &'static str {
        match self {
            Self::General => "\u{E713}",
            Self::Annotations => "\u{E70F}",
            Self::Appearance => "\u{E790}",
            Self::Shortcuts => "\u{E765}",
            Self::About => "\u{E946}",
        }
    }

    fn title(self, lang: Language) -> &'static str {
        let s = lang.strings();
        match self {
            Self::General => s.tab_general,
            Self::Annotations => s.tab_annotations,
            Self::Appearance => s.tab_appearance,
            Self::Shortcuts => s.tab_shortcuts,
            Self::About => s.tab_about,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HotkeySlot {
    Capture,
    Pin,
}

#[derive(Clone, Copy, Debug)]
enum SettingAction {
    Close,
    SelectTab(Tab),
    SetLanguage(Language),
    SetInlineOverlay(bool),
    ToggleAutostart,
    SetAccent(AccentColor),
    PickPaletteColor(usize),
    ResetPalette,
    ToggleAutoSaveOnCopy,
    ChangeFolder,
    OpenFolder,
    SetAutoCleanDays(u32),
    SetArrowStyle(ArrowStyle),
    SetShapeStyle(ShapeStyle),
    SetCloudMode(CloudMode),
    SetCloudArc(CloudArcSize),
    ToggleCloudNote,
    SetTextScale(u32),
    SetTextStyle(TextNoteStyle),
    SetStrokeSize(StrokeSize),
    SetFrame(Option<BackdropPreset>),
    SetCornerRadius(f32),
    ToggleShadow,
    ToggleUsePrtSc,
    OpenPrtScSetting,
    CaptureNow,
    RecordHotkey(HotkeySlot),
    ResetHotkey(HotkeySlot),
    ResetAll,
}

#[derive(Clone, Copy, Debug)]
struct HitZone {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    in_scroll: bool,
    action: SettingAction,
}

struct SettingsState {
    d2d: D2dRenderer,
    settings: AppSettings,
    autostart_on: bool,
    /// PrtSc is on here, but Windows opens its own snipping tool on it.
    prtsc_lost: bool,
    tab: Tab,
    recording_hotkey: Option<HotkeySlot>,
    dup_warning: Option<HotkeySlot>,
    zones: Vec<HitZone>,
    hover_zone: Option<usize>,
    drag_bar_h: f32,
    body_top: f32,
    body_bot: f32,
    scroll_y: f32,
    max_scroll: f32,
    scale: f32,
    closed: bool,
}

impl SettingsState {
    fn new() -> Result<Self, String> {
        let settings = AppSettings::load();
        Ok(Self {
            d2d: D2dRenderer::new()?,
            prtsc_lost: settings.use_prtsc && crate::tray::prtsc_goes_to_windows(),
            settings,
            autostart_on: is_autostart_enabled(),
            tab: Tab::General,
            recording_hotkey: None,
            dup_warning: None,
            zones: Vec::new(),
            hover_zone: None,
            drag_bar_h: 58.0,
            body_top: 66.0,
            body_bot: 500.0,
            scroll_y: 0.0,
            max_scroll: 0.0,
            scale: 1.0,
            closed: false,
        })
    }

    fn request_repaint(&self, hwnd: HWND) {
        unsafe {
            InvalidateRect(hwnd, std::ptr::null(), 0);
        }
    }

    /// Store a change and pick up whatever the editor saved in the meantime.
    fn change(&mut self, change: impl FnOnce(&mut AppSettings)) {
        self.settings = self.settings.update(change);
    }

    fn notify_all(&self) {
        notify_tray_settings_changed();
        crate::pin::notify_pins_settings_changed();
        let target = ACTIVE_EDITOR_HWND.load(Ordering::SeqCst) as HWND;
        if !target.is_null() {
            unsafe {
                if IsWindow(target) != 0 {
                    let _ = PostMessageW(target, WM_APP_SETTINGS_CHANGED, 0, 0);
                }
            }
        }
    }

    fn hit_test(&self, mx: f32, my: f32) -> Option<usize> {
        self.zones.iter().position(|z| {
            if z.in_scroll && (my < self.body_top || my > self.body_bot) {
                return false;
            }
            mx >= z.x && mx <= z.x + z.w && my >= z.y && my <= z.y + z.h
        })
    }

    fn render(&mut self, hwnd: HWND, cw: i32, ch: i32) {
        let s = self.scale;
        if self.d2d.ensure_target(hwnd, cw as u32, ch as u32).is_err() {
            return;
        }
        self.zones.clear();

        let w = cw as f32;
        let h = ch as f32;
        let nav_w = 200.0 * s;
        let nav_px = 12.0 * s;
        let nav_py = 14.0 * s;
        let pad_x = 26.0 * s;
        let pad_y = 16.0 * s;
        let head_h = 40.0 * s;
        self.drag_bar_h = pad_y + head_h;
        self.body_top = pad_y + head_h + 10.0 * s;
        self.body_bot = h - 16.0 * s;
        let view_h = (self.body_bot - self.body_top).max(40.0);

        let lang = self.settings.language;
        let tr = lang.strings();
        let accent = self.settings.accent.rgba();

        self.d2d.begin_frame();

        // ============================================================
        // 1. LEFT SIDEBAR (Clean Smooth style: pure dark interior + crisp accent ring)
        // ============================================================
        let logo_sz = 22.0 * s;
        let brand_y = nav_py + (44.0 * s - logo_sz) * 0.5;
        self.d2d
            .draw_mini_viewfinder_logo(nav_px + 8.0 * s, brand_y, logo_sz, accent);
        self.d2d.draw_text(
            "Shot",
            nav_px + 8.0 * s + logo_sz + 10.0 * s,
            nav_py,
            110.0 * s,
            44.0 * s,
            15.0 * s,
            600,
            TextAlign::Left,
            D2dColor::rgba(246, 246, 248, 0.98),
        );

        let mut ny = nav_py + 50.0 * s;
        let item_w = nav_w - nav_px * 2.0;
        for tab in Tab::ALL {
            let active = self.tab == tab;
            let ry = ny + 1.5 * s;
            let rh = 37.0 * s;
            let idx = self.zones.len();
            let hov = self.hover_zone == Some(idx);
            self.zones.push(HitZone {
                x: nav_px,
                y: ry,
                w: item_w,
                h: rh,
                in_scroll: false,
                action: SettingAction::SelectTab(tab),
            });

            if active {
                // Smooth's clean dark interior + crisp 1.3px pure accent ring (zero muddy olive!)
                self.d2d.fill_rounded_rect(
                    nav_px,
                    ry,
                    item_w,
                    rh,
                    12.0 * s,
                    D2dColor::rgba(255, 255, 255, 0.03),
                );
                self.d2d.stroke_rounded_rect(
                    nav_px + 0.7,
                    ry + 0.7,
                    item_w - 1.4,
                    rh - 1.4,
                    12.0 * s,
                    D2dColor::from_shot(accent, 0.92),
                    1.3 * s.min(1.5),
                );
            } else if hov {
                self.d2d.fill_rounded_rect(
                    nav_px,
                    ry,
                    item_w,
                    rh,
                    12.0 * s,
                    D2dColor::rgba(255, 255, 255, 0.065),
                );
            }

            let ix = nav_px + 12.0 * s;
            self.d2d.draw_fluent_icon(
                tab.glyph(),
                ix,
                ry,
                18.0 * s,
                rh,
                14.5 * s,
                if active {
                    D2dColor::from_shot(accent, 1.0)
                } else {
                    D2dColor::rgba(255, 255, 255, 0.62)
                },
            );
            self.d2d.draw_text(
                tab.title(lang),
                ix + 28.0 * s,
                ry,
                item_w - 42.0 * s,
                rh,
                13.2 * s,
                if active { 600 } else { 400 },
                TextAlign::Left,
                D2dColor::rgba(246, 246, 248, if active { 1.0 } else { 0.86 }),
            );
            ny += 40.0 * s;
        }

        self.d2d.draw_text(
            &format!("v{}", env!("CARGO_PKG_VERSION")),
            nav_px + 12.0 * s,
            h - 30.0 * s,
            item_w,
            18.0 * s,
            11.0 * s,
            400,
            TextAlign::Left,
            D2dColor::rgba(255, 255, 255, 0.34),
        );

        // 1px vertical hairline divider
        self.d2d.fill_rounded_rect(
            nav_w,
            16.0 * s,
            1.0,
            h - 32.0 * s,
            0.5,
            D2dColor::rgba(255, 255, 255, 0.09),
        );

        // ============================================================
        // 2. RIGHT PAGE HEADER
        // ============================================================
        let rx = nav_w + pad_x;
        let rw = (w - nav_w - pad_x * 2.0).max(160.0);

        self.d2d.draw_text(
            self.tab.title(lang),
            rx,
            pad_y,
            rw - 40.0 * s,
            head_h,
            20.0 * s,
            600,
            TextAlign::Left,
            D2dColor::rgba(246, 246, 248, 0.98),
        );

        let close_sz = 32.0 * s;
        let close_x = rx + rw - close_sz;
        let close_y = pad_y + (head_h - close_sz) * 0.5;
        let close_idx = self.zones.len();
        let close_hov = self.hover_zone == Some(close_idx);
        self.zones.push(HitZone {
            x: close_x,
            y: close_y,
            w: close_sz,
            h: close_sz,
            in_scroll: false,
            action: SettingAction::Close,
        });
        if close_hov {
            self.d2d.fill_rounded_rect(
                close_x,
                close_y,
                close_sz,
                close_sz,
                8.0 * s,
                D2dColor::rgba(232, 62, 56, 0.85),
            );
        }
        self.d2d.draw_fluent_icon(
            "\u{E8BB}",
            close_x,
            close_y,
            close_sz,
            close_sz,
            11.0 * s,
            if close_hov {
                D2dColor::rgba(255, 255, 255, 1.0)
            } else {
                D2dColor::rgba(255, 255, 255, 0.72)
            },
        );

        // ============================================================
        // 3. RIGHT TAB BODY (Strictly aligned controls · 0 unnecessary scrollbars)
        // ============================================================
        let content_h = self.measure_tab_height(s);
        self.max_scroll = (content_h - view_h).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll);

        self.d2d
            .push_clip(nav_w + 1.0, self.body_top, w - nav_w, view_h);
        let cw_in = if self.max_scroll > 1.0 {
            rw - 10.0 * s
        } else {
            rw
        };
        let mut y = self.body_top - self.scroll_y;

        // Uniform right-hand segmented control widths so vertical alignment is razor-straight!
        let w_seg2 = 164.0 * s;
        let w_seg3 = 234.0 * s;
        let w_seg4 = 284.0 * s;
        let w_seg5 = 330.0 * s;

        match self.tab {
            Tab::General => {
                if let Some(keys) = crate::tray::capture_keys(&self.settings) {
                    let title = if keys.is_empty() {
                        "Dahodo Shot".to_string()
                    } else {
                        tr.row_ready.replace("{key}", &keys)
                    };
                    y = self.draw_row_button(
                        rx,
                        y,
                        cw_in,
                        &title,
                        tr.sub_ready,
                        tr.btn_capture,
                        SettingAction::CaptureNow,
                    );
                    if self.prtsc_lost {
                        y = self.draw_prtsc_lost_row(rx, y, cw_in, tr);
                    }
                    y += 10.0 * s;
                }
                y = self.draw_section(rx, y, cw_in, tr.sec_language);
                y = self.draw_row_segmented(
                    rx,
                    y,
                    cw_in,
                    tr.row_language,
                    "",
                    w_seg4,
                    &[
                        (
                            Language::En.native_label(),
                            self.settings.language == Language::En,
                            SettingAction::SetLanguage(Language::En),
                        ),
                        (
                            Language::Vi.native_label(),
                            self.settings.language == Language::Vi,
                            SettingAction::SetLanguage(Language::Vi),
                        ),
                        (
                            Language::Zh.native_label(),
                            self.settings.language == Language::Zh,
                            SettingAction::SetLanguage(Language::Zh),
                        ),
                        (
                            Language::Ja.native_label(),
                            self.settings.language == Language::Ja,
                            SettingAction::SetLanguage(Language::Ja),
                        ),
                    ],
                );
                y = self.draw_row_segmented(
                    rx,
                    y,
                    cw_in,
                    tr.row_capture_mode,
                    "",
                    w_seg2,
                    &[
                        (
                            tr.mode_inline,
                            self.settings.inline_overlay,
                            SettingAction::SetInlineOverlay(true),
                        ),
                        (
                            tr.mode_window,
                            !self.settings.inline_overlay,
                            SettingAction::SetInlineOverlay(false),
                        ),
                    ],
                );
                y = self.draw_row_toggle(
                    rx,
                    y,
                    cw_in,
                    tr.row_autostart,
                    "",
                    self.autostart_on,
                    SettingAction::ToggleAutostart,
                );

                y += 10.0 * s;
                y = self.draw_section(rx, y, cw_in, tr.sec_storage);
                y = self.draw_row_toggle(
                    rx,
                    y,
                    cw_in,
                    tr.row_auto_save,
                    tr.sub_auto_save,
                    self.settings.auto_save_on_copy,
                    SettingAction::ToggleAutoSaveOnCopy,
                );

                let folder_disp = self.settings.display_save_dir();
                y = self.draw_row_two_buttons(
                    rx,
                    y,
                    cw_in,
                    tr.row_save_folder,
                    &folder_disp,
                    (tr.btn_change, SettingAction::ChangeFolder),
                    (tr.btn_open, SettingAction::OpenFolder),
                );

                let _ = self.draw_row_segmented(
                    rx,
                    y,
                    cw_in,
                    tr.row_auto_clean,
                    tr.sub_auto_clean,
                    w_seg3,
                    &[
                        (
                            tr.clean_off,
                            self.settings.auto_clean_days == 0,
                            SettingAction::SetAutoCleanDays(0),
                        ),
                        (
                            tr.clean_7d,
                            self.settings.auto_clean_days == 7,
                            SettingAction::SetAutoCleanDays(7),
                        ),
                        (
                            tr.clean_30d,
                            self.settings.auto_clean_days == 30,
                            SettingAction::SetAutoCleanDays(30),
                        ),
                    ],
                );
            }
            Tab::Annotations => {
                // Compact 1-row 6-tile Arrow selector + 4 crisp single-line Smooth rows = 0 scrollbar!
                y = self.draw_arrow_strip_card(rx, y, cw_in, tr.row_arrow_style);

                y += 10.0 * s;
                y = self.draw_section(rx, y, cw_in, tr.sec_cloud_notes);
                y = self.draw_row_segmented(
                    rx,
                    y,
                    cw_in,
                    tr.row_shape_style,
                    "",
                    w_seg5,
                    &[
                        (
                            tr.shape_rect,
                            self.settings.shape_style == ShapeStyle::Rect,
                            SettingAction::SetShapeStyle(ShapeStyle::Rect),
                        ),
                        (
                            tr.shape_ellipse,
                            self.settings.shape_style == ShapeStyle::Ellipse,
                            SettingAction::SetShapeStyle(ShapeStyle::Ellipse),
                        ),
                        (
                            tr.shape_dashed,
                            self.settings.shape_style == ShapeStyle::DashedRect,
                            SettingAction::SetShapeStyle(ShapeStyle::DashedRect),
                        ),
                        (
                            tr.shape_filled,
                            self.settings.shape_style == ShapeStyle::FilledBox,
                            SettingAction::SetShapeStyle(ShapeStyle::FilledBox),
                        ),
                        (
                            tr.shape_triangle,
                            self.settings.shape_style == ShapeStyle::Triangle,
                            SettingAction::SetShapeStyle(ShapeStyle::Triangle),
                        ),
                    ],
                );
                y = self.draw_row_segmented(
                    rx,
                    y,
                    cw_in,
                    tr.row_cloud_mode,
                    "",
                    w_seg3,
                    &[
                        (
                            tr.opt_auto,
                            self.settings.cloud_mode == CloudMode::Auto,
                            SettingAction::SetCloudMode(CloudMode::Auto),
                        ),
                        (
                            tr.mode_freehand,
                            self.settings.cloud_mode == CloudMode::Freehand,
                            SettingAction::SetCloudMode(CloudMode::Freehand),
                        ),
                        (
                            tr.mode_box,
                            self.settings.cloud_mode == CloudMode::Box,
                            SettingAction::SetCloudMode(CloudMode::Box),
                        ),
                    ],
                );
                y = self.draw_row_segmented(
                    rx,
                    y,
                    cw_in,
                    tr.row_cloud_puff,
                    "",
                    w_seg3,
                    &[
                        (
                            tr.puff_small,
                            self.settings.cloud_arc == CloudArcSize::Small,
                            SettingAction::SetCloudArc(CloudArcSize::Small),
                        ),
                        (
                            tr.puff_medium,
                            self.settings.cloud_arc == CloudArcSize::Medium,
                            SettingAction::SetCloudArc(CloudArcSize::Medium),
                        ),
                        (
                            tr.puff_large,
                            self.settings.cloud_arc == CloudArcSize::Large,
                            SettingAction::SetCloudArc(CloudArcSize::Large),
                        ),
                    ],
                );
                y = self.draw_row_toggle(
                    rx,
                    y,
                    cw_in,
                    tr.row_cloud_note,
                    "",
                    self.settings.cloud_note,
                    SettingAction::ToggleCloudNote,
                );
                let size = |pct: u32, label: &'static str| {
                    (
                        label,
                        self.settings.text_scale.abs_diff(pct) <= 9,
                        SettingAction::SetTextScale(pct),
                    )
                };
                let sizes = [
                    size(80, "S"),
                    size(100, "M"),
                    size(140, "L"),
                    size(190, "XL"),
                ];
                y = self.draw_row_segmented(rx, y, cw_in, tr.row_text_size, "", w_seg3, &sizes);
                y = self.draw_row_segmented(
                    rx,
                    y,
                    cw_in,
                    tr.row_note_bg,
                    "",
                    w_seg5,
                    &[
                        (
                            tr.opt_auto,
                            self.settings.text_style == TextNoteStyle::Auto,
                            SettingAction::SetTextStyle(TextNoteStyle::Auto),
                        ),
                        (
                            tr.note_light,
                            self.settings.text_style == TextNoteStyle::Light,
                            SettingAction::SetTextStyle(TextNoteStyle::Light),
                        ),
                        (
                            tr.note_glass,
                            self.settings.text_style == TextNoteStyle::Glass,
                            SettingAction::SetTextStyle(TextNoteStyle::Glass),
                        ),
                        (
                            tr.note_plain,
                            self.settings.text_style == TextNoteStyle::Plain,
                            SettingAction::SetTextStyle(TextNoteStyle::Plain),
                        ),
                        (
                            tr.note_solid,
                            self.settings.text_style == TextNoteStyle::Solid,
                            SettingAction::SetTextStyle(TextNoteStyle::Solid),
                        ),
                    ],
                );
                let _ = self.draw_row_segmented(
                    rx,
                    y,
                    cw_in,
                    tr.row_stroke,
                    "",
                    w_seg3,
                    &[
                        (
                            tr.stroke_thin,
                            self.settings.stroke_size == StrokeSize::Thin,
                            SettingAction::SetStrokeSize(StrokeSize::Thin),
                        ),
                        (
                            tr.stroke_med,
                            self.settings.stroke_size == StrokeSize::Medium,
                            SettingAction::SetStrokeSize(StrokeSize::Medium),
                        ),
                        (
                            tr.stroke_bold,
                            self.settings.stroke_size == StrokeSize::Bold,
                            SettingAction::SetStrokeSize(StrokeSize::Bold),
                        ),
                    ],
                );
            }
            Tab::Appearance => {
                y = self.draw_section(rx, y, cw_in, tr.sec_theme);
                y = self.draw_accent_picker_row(rx, y, cw_in, tr.row_accent);
                y = self.draw_palette_picker_row(
                    rx,
                    y,
                    cw_in,
                    tr.row_palette,
                    tr.sub_palette,
                    tr.btn_reset,
                );

                y += 10.0 * s;
                y = self.draw_section(rx, y, cw_in, tr.sec_framing);
                let cur_frame = if !self.settings.frame_enabled {
                    None
                } else {
                    Some(self.settings.default_frame)
                };
                y = self.draw_row_segmented(
                    rx,
                    y,
                    cw_in,
                    tr.row_frame,
                    tr.sub_frame,
                    w_seg5,
                    &[
                        (
                            tr.frame_raw,
                            cur_frame.is_none(),
                            SettingAction::SetFrame(None),
                        ),
                        (
                            tr.opt_auto,
                            cur_frame == Some(BackdropPreset::Auto),
                            SettingAction::SetFrame(Some(BackdropPreset::Auto)),
                        ),
                        (
                            "Graphite",
                            cur_frame == Some(BackdropPreset::QuietGraphite),
                            SettingAction::SetFrame(Some(BackdropPreset::QuietGraphite)),
                        ),
                        (
                            "Slate",
                            cur_frame == Some(BackdropPreset::MidnightSlate),
                            SettingAction::SetFrame(Some(BackdropPreset::MidnightSlate)),
                        ),
                        (
                            "Frost",
                            cur_frame == Some(BackdropPreset::ArcticFrost),
                            SettingAction::SetFrame(Some(BackdropPreset::ArcticFrost)),
                        ),
                    ],
                );
                y = self.draw_row_segmented(
                    rx,
                    y,
                    cw_in,
                    tr.row_corners,
                    "",
                    w_seg3,
                    &[
                        (
                            tr.corner_sharp,
                            self.settings.corner_radius <= 10.0,
                            SettingAction::SetCornerRadius(8.0),
                        ),
                        (
                            tr.corner_smooth,
                            self.settings.corner_radius > 10.0
                                && self.settings.corner_radius <= 18.0,
                            SettingAction::SetCornerRadius(16.0),
                        ),
                        (
                            tr.corner_round,
                            self.settings.corner_radius > 18.0,
                            SettingAction::SetCornerRadius(24.0),
                        ),
                    ],
                );
                let _ = self.draw_row_toggle(
                    rx,
                    y,
                    cw_in,
                    tr.row_shadow,
                    "",
                    self.settings.annotation_shadow,
                    SettingAction::ToggleShadow,
                );
            }
            Tab::Shortcuts => {
                y = self.draw_section(rx, y, cw_in, tr.sec_capture_keys);
                let prtsc_busy = crate::tray::prtsc_busy();
                y = self.draw_row_toggle_warn(
                    rx,
                    y,
                    cw_in,
                    tr.row_prtsc,
                    if prtsc_busy { tr.key_conflict_busy } else { "" },
                    prtsc_busy,
                    self.settings.use_prtsc,
                    SettingAction::ToggleUsePrtSc,
                );
                if self.prtsc_lost {
                    y = self.draw_prtsc_lost_row(rx, y, cw_in, tr);
                }

                let (cap_busy, pin_busy) = crate::tray::hotkey_busy_flags();

                let rec_cap = self.recording_hotkey == Some(HotkeySlot::Capture);
                let key_label = if rec_cap {
                    tr.key_recording.to_string()
                } else {
                    format_hotkey(self.settings.hotkey_mods, self.settings.hotkey_vk)
                };
                let (cap_sub, cap_warn) = if self.dup_warning == Some(HotkeySlot::Capture) {
                    (tr.key_conflict_dup, true)
                } else if cap_busy {
                    (tr.key_conflict_busy, true)
                } else {
                    (tr.sub_custom_key, false)
                };
                y = self.draw_hotkey_recorder_row(
                    rx,
                    y,
                    cw_in,
                    tr.row_custom_key,
                    cap_sub,
                    &key_label,
                    tr.btn_reset,
                    HotkeySlot::Capture,
                    rec_cap,
                    cap_warn,
                );

                let rec_pin = self.recording_hotkey == Some(HotkeySlot::Pin);
                let pin_label = if rec_pin {
                    tr.key_recording.to_string()
                } else {
                    format_hotkey(self.settings.pin_hotkey_mods, self.settings.pin_hotkey_vk)
                };
                let (pin_sub, pin_warn) = if self.dup_warning == Some(HotkeySlot::Pin) {
                    (tr.key_conflict_dup, true)
                } else if pin_busy {
                    (tr.key_conflict_busy, true)
                } else {
                    (tr.sub_pin_key, false)
                };
                y = self.draw_hotkey_recorder_row(
                    rx,
                    y,
                    cw_in,
                    tr.row_pin_key,
                    pin_sub,
                    &pin_label,
                    tr.btn_reset,
                    HotkeySlot::Pin,
                    rec_pin,
                    pin_warn,
                );

                y += 10.0 * s;
                y = self.draw_section(rx, y, cw_in, tr.sec_editor_keys);
                y = self.draw_info_badge_row(rx, y, cw_in, tr.row_key_copy, "Ctrl + C");
                y = self.draw_info_badge_row(rx, y, cw_in, tr.row_key_save, "Ctrl + S / Shift+S");
                let _ = self.draw_info_badge_row(rx, y, cw_in, tr.row_key_tools, "A R C H T N D X");
            }
            Tab::About => {
                let hero_h = 98.0 * s;
                self.d2d.fill_rounded_rect(
                    rx,
                    y,
                    cw_in,
                    hero_h,
                    14.0 * s,
                    D2dColor::rgba(255, 255, 255, 0.065),
                );
                let lsz = 40.0 * s;
                self.d2d.draw_mini_viewfinder_logo(
                    rx + 18.0 * s,
                    y + (hero_h - lsz) * 0.5,
                    lsz,
                    accent,
                );
                let tx = rx + 18.0 * s + lsz + 16.0 * s;
                let tw = cw_in - (tx - rx) - 16.0 * s;
                self.d2d.draw_text(
                    &format!("Dahodo Shot  v{}", env!("CARGO_PKG_VERSION")),
                    tx,
                    y + 16.0 * s,
                    tw,
                    24.0 * s,
                    16.0 * s,
                    600,
                    TextAlign::Left,
                    D2dColor::rgba(246, 246, 248, 0.98),
                );
                self.d2d.draw_text(
                    tr.about_tagline,
                    tx,
                    y + 42.0 * s,
                    tw,
                    18.0 * s,
                    12.2 * s,
                    400,
                    TextAlign::Left,
                    D2dColor::rgba(255, 255, 255, 0.70),
                );
                self.d2d.draw_text(
                    tr.about_stack,
                    tx,
                    y + 64.0 * s,
                    tw,
                    18.0 * s,
                    11.2 * s,
                    400,
                    TextAlign::Left,
                    D2dColor::rgba(255, 255, 255, 0.44),
                );
                y += hero_h + 14.0 * s;

                y = self.draw_row_button(
                    rx,
                    y,
                    cw_in,
                    tr.row_open_folder,
                    "",
                    tr.btn_open,
                    SettingAction::OpenFolder,
                );
                let _ = self.draw_row_button(
                    rx,
                    y,
                    cw_in,
                    tr.row_reset_all,
                    "",
                    tr.btn_reset,
                    SettingAction::ResetAll,
                );
            }
        }

        if self.max_scroll > 1.0 {
            let sb_w = 4.0 * s;
            let sb_x = rx + rw - sb_w;
            let track_h = (view_h - 12.0 * s).max(20.0);
            let thumb_h = ((view_h / content_h) * track_h).clamp(28.0 * s, track_h);
            let thumb_y =
                self.body_top + 6.0 * s + (self.scroll_y / self.max_scroll) * (track_h - thumb_h);
            self.d2d.fill_rounded_rect(
                sb_x,
                thumb_y,
                sb_w,
                thumb_h,
                sb_w * 0.5,
                D2dColor::rgba(255, 255, 255, 0.22),
            );
        }

        self.d2d.pop_clip();
        self.d2d.end_frame();
    }

    fn measure_tab_height(&self, s: f32) -> f32 {
        match self.tab {
            Tab::General => {
                let ready = if crate::tray::capture_keys(&self.settings).is_none() {
                    0.0
                } else if self.prtsc_lost {
                    2.0 * 66.0 * s + 10.0 * s
                } else {
                    66.0 * s + 10.0 * s
                };
                ready + 26.0 * s + 3.0 * 56.0 * s + 10.0 * s + 26.0 * s + 3.0 * 66.0 * s
            }
            Tab::Annotations => 98.0 * s + 10.0 * s + 26.0 * s + 7.0 * 56.0 * s,
            Tab::Appearance => {
                26.0 * s + 56.0 * s + 66.0 * s + 10.0 * s + 26.0 * s + 66.0 * s + 2.0 * 56.0 * s
            }
            Tab::Shortcuts => {
                let lost = if self.prtsc_lost { 66.0 * s } else { 0.0 };
                let busy = if crate::tray::prtsc_busy() {
                    10.0 * s
                } else {
                    0.0
                };
                lost + busy
                    + 26.0 * s
                    + 56.0 * s
                    + 2.0 * 66.0 * s
                    + 10.0 * s
                    + 26.0 * s
                    + 3.0 * 56.0 * s
            }
            Tab::About => 98.0 * s + 14.0 * s + 2.0 * 56.0 * s,
        }
    }

    fn draw_section(&mut self, x: f32, y: f32, w: f32, title: &str) -> f32 {
        let s = self.scale;
        self.d2d.draw_text(
            title,
            x + 4.0 * s,
            y,
            w,
            22.0 * s,
            12.2 * s,
            600,
            TextAlign::Left,
            D2dColor::rgba(255, 255, 255, 0.60),
        );
        y + 26.0 * s
    }

    /// Smooth borderless row card: `50px` when single-line, `60px` with short subtitle, `Medium (500)` title.
    fn draw_row_shell(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        sub: &str,
        right_w: f32,
    ) -> f32 {
        self.draw_row_shell_sub_color(x, y, w, title, sub, right_w, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row_shell_sub_color(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        sub: &str,
        right_w: f32,
        warn: bool,
    ) -> f32 {
        let s = self.scale;
        let has_sub = !sub.is_empty();
        let card_h = if has_sub { 60.0 * s } else { 50.0 * s };
        let pad = 16.0 * s;
        self.d2d.fill_rounded_rect(
            x,
            y,
            w,
            card_h,
            14.0 * s,
            D2dColor::rgba(255, 255, 255, 0.065),
        );
        let tw = (w - right_w - pad * 2.0 - 12.0 * s).max(80.0 * s);
        if has_sub {
            self.d2d.draw_text(
                title,
                x + pad,
                y + 10.0 * s,
                tw,
                20.0 * s,
                13.5 * s,
                500,
                TextAlign::Left,
                D2dColor::rgba(246, 246, 248, 0.96),
            );
            let sub_col = if warn {
                D2dColor::rgba(255, 168, 92, 0.96)
            } else {
                D2dColor::rgba(255, 255, 255, 0.44)
            };
            self.d2d.draw_text(
                sub,
                x + pad,
                y + 31.0 * s,
                tw,
                18.0 * s,
                11.8 * s,
                400,
                TextAlign::Left,
                sub_col,
            );
        } else {
            self.d2d.draw_text(
                title,
                x + pad,
                y,
                tw,
                card_h,
                13.5 * s,
                500,
                TextAlign::Left,
                D2dColor::rgba(246, 246, 248, 0.96),
            );
        }
        card_h
    }

    fn draw_accent_picker_row(&mut self, x: f32, y: f32, w: f32, title: &str) -> f32 {
        let s = self.scale;
        let pad = 16.0 * s;
        let dot_d = 20.0 * s;
        let dot_gap = 10.0 * s;
        let n = AccentColor::ALL.len() as f32;
        let total_w = n * dot_d + (n - 1.0) * dot_gap;
        let card_h = self.draw_row_shell(x, y, w, title, "", total_w + 8.0 * s);

        let cy = y + card_h * 0.5;
        let mut cx = x + w - pad - total_w + dot_d * 0.5;
        for col in AccentColor::ALL {
            let active = self.settings.accent == col;
            let idx = self.zones.len();
            let hov = self.hover_zone == Some(idx);
            self.zones.push(HitZone {
                x: cx - dot_d * 0.5 - 3.0 * s,
                y: cy - dot_d * 0.5 - 3.0 * s,
                w: dot_d + 6.0 * s,
                h: dot_d + 6.0 * s,
                in_scroll: true,
                action: SettingAction::SetAccent(col),
            });
            let r = if hov { dot_d * 0.46 } else { dot_d * 0.42 };
            self.d2d
                .fill_circle(cx, cy, r, D2dColor::from_shot(col.rgba(), 1.0));
            if active {
                self.d2d.stroke_circle(
                    cx,
                    cy,
                    dot_d * 0.56,
                    D2dColor::rgba(255, 255, 255, 0.94),
                    1.6 * s,
                );
            }
            cx += dot_d + dot_gap;
        }
        y + card_h + 6.0 * s
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_palette_picker_row(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        sub: &str,
        reset_label: &str,
    ) -> f32 {
        let s = self.scale;
        let pad = 16.0 * s;
        let dot_d = 18.0 * s;
        let dot_gap = 8.0 * s;
        let rst_w = 68.0 * s;
        let rst_h = 28.0 * s;
        let dots_w = 7.0 * dot_d + 6.0 * dot_gap;
        let ctrl_w = dots_w + 10.0 * s + rst_w;
        let card_h = self.draw_row_shell(x, y, w, title, sub, ctrl_w);

        let cy = y + card_h * 0.5;
        let rst_x = x + w - pad - rst_w;
        let rst_y = cy - rst_h * 0.5;
        let mut cx = rst_x - 10.0 * s - dots_w + dot_d * 0.5;

        for i in 0..7 {
            let col = self.settings.palette[i];
            let idx = self.zones.len();
            let hov = self.hover_zone == Some(idx);
            self.zones.push(HitZone {
                x: cx - dot_d * 0.65,
                y: cy - dot_d * 0.65,
                w: dot_d * 1.3,
                h: dot_d * 1.3,
                in_scroll: true,
                action: SettingAction::PickPaletteColor(i),
            });
            self.d2d
                .fill_circle(cx, cy, dot_d * 0.44, D2dColor::from_shot(col, 1.0));
            if hov {
                self.d2d.stroke_circle(
                    cx,
                    cy,
                    dot_d * 0.56,
                    D2dColor::rgba(255, 255, 255, 0.85),
                    1.4 * s,
                );
            } else if col.is_very_dark() {
                self.d2d.stroke_circle(
                    cx,
                    cy,
                    dot_d * 0.46,
                    D2dColor::rgba(255, 255, 255, 0.34),
                    1.0 * s,
                );
            }
            cx += dot_d + dot_gap;
        }

        let r_idx = self.zones.len();
        let r_hov = self.hover_zone == Some(r_idx);
        self.zones.push(HitZone {
            x: rst_x,
            y: rst_y,
            w: rst_w,
            h: rst_h,
            in_scroll: true,
            action: SettingAction::ResetPalette,
        });
        self.d2d.fill_rounded_rect(
            rst_x,
            rst_y,
            rst_w,
            rst_h,
            9.0 * s,
            if r_hov {
                D2dColor::rgba(255, 255, 255, 0.16)
            } else {
                D2dColor::rgba(255, 255, 255, 0.08)
            },
        );
        self.d2d.draw_text(
            reset_label,
            rst_x,
            rst_y,
            rst_w,
            rst_h,
            11.4 * s,
            500,
            TextAlign::Center,
            D2dColor::rgba(255, 255, 255, 0.78),
        );
        y + card_h + 6.0 * s
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row_segmented(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        sub: &str,
        ctrl_w: f32,
        items: &[(&str, bool, SettingAction)],
    ) -> f32 {
        let s = self.scale;
        let pad = 16.0 * s;
        let cw = ctrl_w.min((w - pad * 2.0) * 0.64);
        let card_h = self.draw_row_shell(x, y, w, title, sub, cw);

        let track_h = 32.0 * s;
        let track_x = x + w - pad - cw;
        let track_y = y + (card_h - track_h) * 0.5;
        self.d2d.fill_rounded_rect(
            track_x,
            track_y,
            cw,
            track_h,
            10.0 * s,
            D2dColor::rgba(255, 255, 255, 0.065),
        );

        let ip = 3.0 * s;
        let seg_w = (cw - ip * 2.0) / items.len().max(1) as f32;
        let seg_h = track_h - ip * 2.0;
        for (i, (label, active, action)) in items.iter().enumerate() {
            let sx = track_x + ip + i as f32 * seg_w;
            let sy = track_y + ip;
            let idx = self.zones.len();
            let hov = self.hover_zone == Some(idx);
            self.zones.push(HitZone {
                x: sx,
                y: sy,
                w: seg_w,
                h: seg_h,
                in_scroll: true,
                action: *action,
            });
            if *active {
                self.d2d.fill_rounded_rect(
                    sx,
                    sy,
                    seg_w,
                    seg_h,
                    7.5 * s,
                    D2dColor::rgba(255, 255, 255, 0.17),
                );
            } else if hov {
                self.d2d.fill_rounded_rect(
                    sx,
                    sy,
                    seg_w,
                    seg_h,
                    7.5 * s,
                    D2dColor::rgba(255, 255, 255, 0.08),
                );
            }
            self.d2d.draw_text(
                label,
                sx,
                sy,
                seg_w,
                seg_h,
                12.0 * s,
                if *active { 600 } else { 400 },
                TextAlign::Center,
                if *active {
                    D2dColor::rgba(250, 252, 255, 1.0)
                } else {
                    D2dColor::rgba(255, 255, 255, 0.66)
                },
            );
        }
        y + card_h + 6.0 * s
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row_toggle(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        sub: &str,
        on: bool,
        action: SettingAction,
    ) -> f32 {
        self.draw_row_toggle_warn(x, y, w, title, sub, false, on, action)
    }

    /// Windows takes PrtSc: say so, and lead to the switch that gives it back.
    fn draw_prtsc_lost_row(&mut self, x: f32, y: f32, w: f32, tr: &Strings) -> f32 {
        let (label, action) = (tr.btn_open, SettingAction::OpenPrtScSetting);
        self.draw_row_button_warn(
            x,
            y,
            w,
            tr.row_prtsc_taken,
            tr.sub_prtsc_taken,
            true,
            label,
            action,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row_toggle_warn(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        sub: &str,
        warn: bool,
        on: bool,
        action: SettingAction,
    ) -> f32 {
        let s = self.scale;
        let pad = 16.0 * s;
        let sw_w = 44.0 * s;
        let sw_h = 24.0 * s;
        let card_h = self.draw_row_shell_sub_color(x, y, w, title, sub, sw_w, warn);
        self.zones.push(HitZone {
            x,
            y,
            w,
            h: card_h,
            in_scroll: true,
            action,
        });
        let sw_x = x + w - pad - sw_w;
        let sw_y = y + (card_h - sw_h) * 0.5;
        self.d2d
            .draw_toggle_switch(sw_x, sw_y, sw_w, sw_h, on, self.settings.accent.rgba(), s);
        y + card_h + 6.0 * s
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row_button(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        sub: &str,
        label: &str,
        action: SettingAction,
    ) -> f32 {
        self.draw_row_button_warn(x, y, w, title, sub, false, label, action)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row_button_warn(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        sub: &str,
        warn: bool,
        label: &str,
        action: SettingAction,
    ) -> f32 {
        let s = self.scale;
        let pad = 16.0 * s;
        let bw = 96.0 * s;
        let bh = 32.0 * s;
        let card_h = self.draw_row_shell_sub_color(x, y, w, title, sub, bw, warn);
        let bx = x + w - pad - bw;
        let by = y + (card_h - bh) * 0.5;
        let idx = self.zones.len();
        let hov = self.hover_zone == Some(idx);
        self.zones.push(HitZone {
            x: bx,
            y: by,
            w: bw,
            h: bh,
            in_scroll: true,
            action,
        });
        self.d2d.fill_rounded_rect(
            bx,
            by,
            bw,
            bh,
            10.0 * s,
            if hov {
                D2dColor::rgba(255, 255, 255, 0.18)
            } else {
                D2dColor::rgba(255, 255, 255, 0.11)
            },
        );
        self.d2d.draw_text(
            label,
            bx,
            by,
            bw,
            bh,
            12.2 * s,
            500,
            TextAlign::Center,
            D2dColor::rgba(246, 246, 248, 0.96),
        );
        y + card_h + 6.0 * s
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row_two_buttons(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        sub: &str,
        b1: (&str, SettingAction),
        b2: (&str, SettingAction),
    ) -> f32 {
        let s = self.scale;
        let pad = 16.0 * s;
        let b1_w = 88.0 * s;
        let b2_w = 68.0 * s;
        let gap = 7.0 * s;
        let bh = 32.0 * s;
        let card_h = self.draw_row_shell(x, y, w, title, sub, b1_w + gap + b2_w);
        let by = y + (card_h - bh) * 0.5;

        let b2_x = x + w - pad - b2_w;
        let b1_x = b2_x - gap - b1_w;
        for (bx, bw, (label, act)) in [(b1_x, b1_w, b1), (b2_x, b2_w, b2)] {
            let idx = self.zones.len();
            let hov = self.hover_zone == Some(idx);
            self.zones.push(HitZone {
                x: bx,
                y: by,
                w: bw,
                h: bh,
                in_scroll: true,
                action: act,
            });
            self.d2d.fill_rounded_rect(
                bx,
                by,
                bw,
                bh,
                10.0 * s,
                if hov {
                    D2dColor::rgba(255, 255, 255, 0.18)
                } else {
                    D2dColor::rgba(255, 255, 255, 0.11)
                },
            );
            self.d2d.draw_text(
                label,
                bx,
                by,
                bw,
                bh,
                12.0 * s,
                500,
                TextAlign::Center,
                D2dColor::rgba(246, 246, 248, 0.96),
            );
        }
        y + card_h + 6.0 * s
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_hotkey_recorder_row(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        sub: &str,
        key_text: &str,
        reset_label: &str,
        slot: HotkeySlot,
        is_recording: bool,
        is_warn: bool,
    ) -> f32 {
        let s = self.scale;
        let pad = 16.0 * s;
        let accent = self.settings.accent.rgba();
        let rec_w = 148.0 * s;
        let rst_w = 78.0 * s;
        let gap = 8.0 * s;
        let bh = 32.0 * s;
        let card_h =
            self.draw_row_shell_sub_color(x, y, w, title, sub, rec_w + gap + rst_w, is_warn);
        let by = y + (card_h - bh) * 0.5;

        let rst_x = x + w - pad - rst_w;
        let rec_x = rst_x - gap - rec_w;

        let r_idx = self.zones.len();
        let r_hov = self.hover_zone == Some(r_idx);
        self.zones.push(HitZone {
            x: rec_x,
            y: by,
            w: rec_w,
            h: bh,
            in_scroll: true,
            action: SettingAction::RecordHotkey(slot),
        });
        let bg = if is_recording {
            D2dColor::rgba(255, 255, 255, 0.05)
        } else if r_hov {
            D2dColor::rgba(255, 255, 255, 0.16)
        } else {
            D2dColor::rgba(255, 255, 255, 0.10)
        };
        self.d2d
            .fill_rounded_rect(rec_x, by, rec_w, bh, 10.0 * s, bg);
        if is_recording {
            self.d2d.stroke_rounded_rect(
                rec_x + 0.6,
                by + 0.6,
                rec_w - 1.2,
                bh - 1.2,
                10.0 * s,
                D2dColor::from_shot(accent, 0.92),
                1.3,
            );
        } else if is_warn {
            self.d2d.stroke_rounded_rect(
                rec_x + 0.6,
                by + 0.6,
                rec_w - 1.2,
                bh - 1.2,
                10.0 * s,
                D2dColor::rgba(255, 168, 92, 0.78),
                1.2,
            );
        }
        self.d2d.draw_text(
            key_text,
            rec_x,
            by,
            rec_w,
            bh,
            12.0 * s,
            600,
            TextAlign::Center,
            if is_recording {
                D2dColor::from_shot(accent, 1.0)
            } else {
                D2dColor::rgba(246, 246, 248, 0.96)
            },
        );

        let rs_idx = self.zones.len();
        let rs_hov = self.hover_zone == Some(rs_idx);
        self.zones.push(HitZone {
            x: rst_x,
            y: by,
            w: rst_w,
            h: bh,
            in_scroll: true,
            action: SettingAction::ResetHotkey(slot),
        });
        self.d2d.fill_rounded_rect(
            rst_x,
            by,
            rst_w,
            bh,
            10.0 * s,
            if rs_hov {
                D2dColor::rgba(255, 255, 255, 0.16)
            } else {
                D2dColor::rgba(255, 255, 255, 0.08)
            },
        );
        self.d2d.draw_text(
            reset_label,
            rst_x,
            by,
            rst_w,
            bh,
            11.8 * s,
            500,
            TextAlign::Center,
            D2dColor::rgba(255, 255, 255, 0.76),
        );

        y + card_h + 6.0 * s
    }

    fn draw_info_badge_row(&mut self, x: f32, y: f32, w: f32, title: &str, badge: &str) -> f32 {
        let s = self.scale;
        let pad = 16.0 * s;
        let bw = 152.0 * s;
        let bh = 28.0 * s;
        let card_h = self.draw_row_shell(x, y, w, title, "", bw);
        let bx = x + w - pad - bw;
        let by = y + (card_h - bh) * 0.5;
        self.d2d.fill_rounded_rect(
            bx,
            by,
            bw,
            bh,
            8.0 * s,
            D2dColor::rgba(255, 255, 255, 0.065),
        );
        self.d2d.draw_text(
            badge,
            bx,
            by,
            bw,
            bh,
            11.4 * s,
            500,
            TextAlign::Center,
            D2dColor::rgba(255, 255, 255, 0.76),
        );
        y + card_h + 6.0 * s
    }

    /// Sleek 1-row 6-tile Arrow selector (`98px` total height -> entire Annotations tab fits with 0 scroll!)
    fn draw_arrow_strip_card(&mut self, x: f32, y: f32, w: f32, title: &str) -> f32 {
        let s = self.scale;
        let card_h = 98.0 * s;
        let pad = 16.0 * s;
        let accent = self.settings.accent.rgba();
        let tr = self.settings.language.strings();

        self.d2d.fill_rounded_rect(
            x,
            y,
            w,
            card_h,
            14.0 * s,
            D2dColor::rgba(255, 255, 255, 0.065),
        );
        let iw = w - pad * 2.0;
        self.d2d.draw_text(
            title,
            x + pad,
            y + 10.0 * s,
            iw,
            18.0 * s,
            13.5 * s,
            500,
            TextAlign::Left,
            D2dColor::rgba(246, 246, 248, 0.96),
        );

        let cols = ArrowStyle::ALL.len();
        let gap = 6.0 * s;
        let tw = (iw - gap * (cols as f32 - 1.0)) / cols as f32;
        let th = 50.0 * s;
        let ty = y + 36.0 * s;
        for (i, style) in ArrowStyle::ALL.iter().enumerate() {
            let tx = x + pad + i as f32 * (tw + gap);
            let active = self.settings.arrow_style == *style;
            let idx = self.zones.len();
            let hov = self.hover_zone == Some(idx);
            self.zones.push(HitZone {
                x: tx,
                y: ty,
                w: tw,
                h: th,
                in_scroll: true,
                action: SettingAction::SetArrowStyle(*style),
            });
            // Clean dark neutral tile + crisp accent ring when active (no muddy olive tint!)
            self.d2d.fill_rounded_rect(
                tx,
                ty,
                tw,
                th,
                10.0 * s,
                if active {
                    D2dColor::rgba(255, 255, 255, 0.08)
                } else if hov {
                    D2dColor::rgba(255, 255, 255, 0.09)
                } else {
                    D2dColor::rgba(255, 255, 255, 0.04)
                },
            );
            if active {
                self.d2d.stroke_rounded_rect(
                    tx + 0.6,
                    ty + 0.6,
                    tw - 1.2,
                    th - 1.2,
                    10.0 * s,
                    D2dColor::from_shot(accent, 0.92),
                    1.2 * s.min(1.4),
                );
            }
            self.d2d.draw_arrow_style_glyph(
                *style,
                tx + tw * 0.14,
                ty + 4.0 * s,
                tw * 0.72,
                22.0 * s,
                if active {
                    D2dColor::from_shot(accent, 1.0)
                } else {
                    D2dColor::rgba(232, 236, 244, 0.88)
                },
                s,
            );
            let lbl_sz = if cols >= 7 { 9.8 * s } else { 10.8 * s };
            self.d2d.draw_text(
                tr.arrow_label(*style),
                tx,
                ty + 27.0 * s,
                tw,
                18.0 * s,
                lbl_sz,
                if active { 600 } else { 400 },
                TextAlign::Center,
                if active {
                    D2dColor::rgba(250, 252, 255, 1.0)
                } else {
                    D2dColor::rgba(255, 255, 255, 0.64)
                },
            );
        }
        y + card_h + 6.0 * s
    }
}

fn is_modifier_vk(vk: u32) -> bool {
    matches!(
        vk as u16,
        VK_SHIFT
            | VK_CONTROL
            | VK_MENU
            | VK_LSHIFT
            | VK_RSHIFT
            | VK_LCONTROL
            | VK_RCONTROL
            | VK_LMENU
            | VK_RMENU
            | VK_LWIN
            | VK_RWIN
    )
}

fn current_hotkey_mods() -> u32 {
    unsafe {
        let mut m = 0u32;
        if (GetKeyState(VK_MENU as i32) as u16 & 0x8000) != 0 {
            m |= MOD_ALT;
        }
        if (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0 {
            m |= MOD_CONTROL;
        }
        if (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 {
            m |= MOD_SHIFT;
        }
        m
    }
}

pub fn is_settings_open() -> bool {
    let existing = ACTIVE_SETTINGS_HWND.load(Ordering::SeqCst) as HWND;
    if existing.is_null() {
        return false;
    }
    unsafe { IsWindow(existing) != 0 }
}

/// Window height in logical pixels; the Annotations tab needs all of it.
const WIN_H: f32 = 622.0;

/// Display scale, reduced when a short screen (1080p at 175%) could not hold the whole window.
fn settings_scale(dpi: u32, mon_h: i32) -> f32 {
    let room = (mon_h - 80).max(400);
    (dpi as f32 / 96.0).min(room as f32 / WIN_H).clamp(1.0, 3.0)
}

fn monitor_work_rect_and_dpi(pt: POINT) -> (RECT, u32) {
    unsafe {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN).max(800),
            bottom: GetSystemMetrics(SM_CYSCREEN).max(600),
        };
        let mut dpi = GetDpiForSystem();
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        if !hmon.is_null() {
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(hmon, &mut mi) != 0 {
                rect = mi.rcWork;
            }
            let (mut dx, mut dy) = (dpi, dpi);
            if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) == 0 && dx > 0 {
                dpi = dx;
            }
        }
        (rect, dpi)
    }
}

fn monitor_work_height_for_hwnd(hwnd: HWND) -> i32 {
    unsafe {
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if !hmon.is_null() {
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(hmon, &mut mi) != 0 {
                return (mi.rcWork.bottom - mi.rcWork.top).max(600);
            }
        }
        GetSystemMetrics(SM_CYSCREEN).max(600)
    }
}

/// The open editor hears about every settings change, no matter where Settings was opened from.
pub fn editor_opened(hwnd: HWND) {
    ACTIVE_EDITOR_HWND.store(hwnd as isize, Ordering::SeqCst);
}

pub fn editor_closed(hwnd: HWND) {
    let _ =
        ACTIVE_EDITOR_HWND.compare_exchange(hwnd as isize, 0, Ordering::SeqCst, Ordering::SeqCst);
}

pub fn open_settings_window(topmost: bool) {
    SETTINGS_TOPMOST.store(topmost, Ordering::SeqCst);

    let existing = ACTIVE_SETTINGS_HWND.load(Ordering::SeqCst) as HWND;
    if !existing.is_null() {
        unsafe {
            if IsWindow(existing) != 0 {
                let z = if topmost {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                SetWindowPos(existing, z, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
                ShowWindow(existing, SW_RESTORE);
                SetForegroundWindow(existing);
                return;
            }
        }
        ACTIVE_SETTINGS_HWND.store(0, Ordering::SeqCst);
    }

    std::thread::spawn(run_settings_window_thread);
}

fn run_settings_window_thread() {
    let Ok(mut state) = SettingsState::new().map(Box::new) else {
        return;
    };

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("DahodoShotSmoothSettingsV71");
        let icon_big: HICON = load_app_icon(32);
        let icon_small: HICON = load_app_icon(16);
        let dark_br = CreateSolidBrush(0x0010_0E0C);

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(settings_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: icon_big,
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: dark_br,
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
        };
        RegisterClassW(&wc);

        let mut cur: POINT = std::mem::zeroed();
        GetCursorPos(&mut cur);
        let (work, mon_dpi) = monitor_work_rect_and_dpi(cur);
        let sw = (work.right - work.left).max(800);
        let sh = (work.bottom - work.top).max(600);
        let sys_scale = settings_scale(mon_dpi, sh);
        let win_w = ((780.0 * sys_scale).round() as i32).min(sw - 60);
        let win_h = ((WIN_H * sys_scale).round() as i32).min(sh - 80);
        let wx = work.left + (sw - win_w) / 2;
        let wy = work.top + (sh - win_h) / 2;

        let ex_style = if SETTINGS_TOPMOST.load(Ordering::SeqCst) {
            WS_EX_TOPMOST
        } else {
            0
        };
        let ptr = &mut *state as *mut SettingsState;
        let hwnd = CreateWindowExW(
            ex_style,
            cls.as_ptr(),
            wide("Dahodo Shot — Settings").as_ptr(),
            WS_POPUP,
            wx,
            wy,
            win_w,
            win_h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            ptr as *const c_void,
        );
        if hwnd.is_null() {
            DeleteObject(dark_br);
            return;
        }

        ACTIVE_SETTINGS_HWND.store(hwnd as isize, Ordering::SeqCst);
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as WPARAM, icon_big as LPARAM);
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as WPARAM, icon_small as LPARAM);

        set_window_cloaked(hwnd, true);
        enable_win11_glass_backdrop(hwnd);
        let dpi = GetDpiForWindow(hwnd);
        state.scale = settings_scale(dpi, sh);
        state.render(hwnd, win_w, win_h);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        set_window_cloaked(hwnd, false);
        SetForegroundWindow(hwnd);

        let mut msg: MSG = std::mem::zeroed();
        while !state.closed && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        crate::icon::forward_quit(&msg);
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
        ACTIVE_SETTINGS_HWND.store(0, Ordering::SeqCst);

        DeleteObject(dark_br);
        if !icon_big.is_null() {
            DestroyIcon(icon_big);
        }
        if !icon_small.is_null() {
            DestroyIcon(icon_small);
        }
    }
}

unsafe extern "system" fn settings_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let cs = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        if msg == WM_NCCALCSIZE && wparam != 0 {
            return 0;
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsState;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let st = &mut *ptr;

        match msg {
            WM_ERASEBKGND => 1,
            WM_NCHITTEST => {
                let mut pt = POINT {
                    x: (lparam & 0xFFFF) as i16 as i32,
                    y: ((lparam >> 16) & 0xFFFF) as i16 as i32,
                };
                ScreenToClient(hwnd, &mut pt);
                if (pt.y as f32) <= st.drag_bar_h {
                    let fx = pt.x as f32;
                    let fy = pt.y as f32;
                    let over_zone = st.zones.iter().any(|z| {
                        !z.in_scroll && fx >= z.x && fx <= z.x + z.w && fy >= z.y && fy <= z.y + z.h
                    });
                    if !over_zone {
                        return HTCAPTION as LRESULT;
                    }
                }
                HTCLIENT as LRESULT
            }
            WM_SETCURSOR => {
                if (lparam & 0xFFFF) as u32 == HTCLIENT {
                    let cur = if st.hover_zone.is_some() {
                        IDC_HAND
                    } else {
                        IDC_ARROW
                    };
                    SetCursor(LoadCursorW(std::ptr::null_mut(), cur));
                    return 1;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam >> 16) & 0xFFFF) as i16 as f32;
                let step = -(delta / 120.0) * 44.0 * st.scale;
                let next = (st.scroll_y + step).clamp(0.0, st.max_scroll);
                if (next - st.scroll_y).abs() > 0.2 {
                    st.scroll_y = next;
                    st.hover_zone = None;
                    st.request_repaint(hwnd);
                }
                0
            }
            WM_SETFOCUS => {
                // The editor may have saved a tool, colour or style while this window was behind.
                st.settings = AppSettings::load();
                // Start with Windows may have been changed in Windows Settings.
                st.autostart_on = is_autostart_enabled();
                // So may the PrtSc setting; the tray tip names the keys that work.
                let lost = st.settings.use_prtsc && crate::tray::prtsc_goes_to_windows();
                if lost != st.prtsc_lost {
                    st.prtsc_lost = lost;
                    crate::tray::notify_tray_settings_changed();
                }
                st.request_repaint(hwnd);
                0
            }
            WM_APP_HOTKEY_STATUS => {
                st.prtsc_lost = st.settings.use_prtsc && crate::tray::prtsc_goes_to_windows();
                st.request_repaint(hwnd);
                0
            }
            WM_SIZE => {
                st.request_repaint(hwnd);
                0
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = wparam as u32;
                if let Some(slot) = st.recording_hotkey {
                    if vk == VK_ESCAPE as u32 {
                        st.recording_hotkey = None;
                        st.request_repaint(hwnd);
                        return 0;
                    }
                    if is_modifier_vk(vk) {
                        return 0;
                    }
                    let mods = current_hotkey_mods();
                    let is_fn_key = (0x70..=0x7B).contains(&vk);
                    if mods != 0 || is_fn_key {
                        let (other_mods, other_vk) = match slot {
                            HotkeySlot::Capture => {
                                (st.settings.pin_hotkey_mods, st.settings.pin_hotkey_vk)
                            }
                            HotkeySlot::Pin => (st.settings.hotkey_mods, st.settings.hotkey_vk),
                        };
                        if other_vk != 0 && other_mods == mods && other_vk == vk {
                            st.dup_warning = Some(slot);
                            st.recording_hotkey = None;
                            st.request_repaint(hwnd);
                            return 0;
                        }
                        st.dup_warning = None;
                        st.change(|s| match slot {
                            HotkeySlot::Capture => {
                                s.hotkey_mods = mods;
                                s.hotkey_vk = vk;
                            }
                            HotkeySlot::Pin => {
                                s.pin_hotkey_mods = mods;
                                s.pin_hotkey_vk = vk;
                            }
                        });
                        st.recording_hotkey = None;
                        st.notify_all();
                        st.request_repaint(hwnd);
                    }
                    return 0;
                }
                if vk == VK_ESCAPE as u32 {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_MOUSEMOVE => {
                let mx = (lparam & 0xFFFF) as i16 as f32;
                let my = ((lparam >> 16) & 0xFFFF) as i16 as f32;
                let next = st.hit_test(mx, my);
                if next != st.hover_zone {
                    st.hover_zone = next;
                    st.request_repaint(hwnd);
                }
                0
            }
            WM_LBUTTONDOWN => {
                let mx = (lparam & 0xFFFF) as i16 as f32;
                let my = ((lparam >> 16) & 0xFFFF) as i16 as f32;
                if let Some(idx) = st.hit_test(mx, my) {
                    let zone = st.zones[idx];
                    if !matches!(zone.action, SettingAction::RecordHotkey(_)) {
                        st.recording_hotkey = None;
                    }
                    match zone.action {
                        SettingAction::Close => {
                            DestroyWindow(hwnd);
                            return 0;
                        }
                        SettingAction::SelectTab(tab) => {
                            if st.tab != tab {
                                st.tab = tab;
                                st.scroll_y = 0.0;
                                st.hover_zone = None;
                                st.dup_warning = None;
                                st.request_repaint(hwnd);
                            }
                            return 0;
                        }
                        SettingAction::OpenFolder => {
                            let dir = st.settings.resolved_save_dir();
                            let _ = std::fs::create_dir_all(&dir);
                            ShellExecuteW(
                                std::ptr::null_mut(),
                                wide("open").as_ptr(),
                                wide(&dir.to_string_lossy()).as_ptr(),
                                std::ptr::null(),
                                std::ptr::null(),
                                1,
                            );
                            return 0;
                        }
                        SettingAction::ChangeFolder => {
                            let title = st.settings.language.strings().row_save_folder;
                            if let Some(picked) = pick_folder(hwnd, title) {
                                st.change(|s| s.save_dir = picked.to_string_lossy().to_string());
                                st.notify_all();
                                st.request_repaint(hwnd);
                            }
                            return 0;
                        }
                        SettingAction::RecordHotkey(slot) => {
                            st.dup_warning = None;
                            st.recording_hotkey = if st.recording_hotkey == Some(slot) {
                                None
                            } else {
                                Some(slot)
                            };
                            st.request_repaint(hwnd);
                            return 0;
                        }
                        SettingAction::ResetHotkey(HotkeySlot::Capture) => {
                            if st.settings.pin_hotkey_vk != 0
                                && st.settings.pin_hotkey_mods == DEFAULT_HOTKEY_MODS
                                && st.settings.pin_hotkey_vk == DEFAULT_HOTKEY_VK
                            {
                                st.dup_warning = Some(HotkeySlot::Capture);
                                st.request_repaint(hwnd);
                                return 0;
                            }
                            st.dup_warning = None;
                            st.change(|s| {
                                s.hotkey_mods = DEFAULT_HOTKEY_MODS;
                                s.hotkey_vk = DEFAULT_HOTKEY_VK;
                            });
                        }
                        SettingAction::ResetHotkey(HotkeySlot::Pin) => {
                            if st.settings.hotkey_vk != 0
                                && st.settings.hotkey_mods == DEFAULT_PIN_HOTKEY_MODS
                                && st.settings.hotkey_vk == DEFAULT_PIN_HOTKEY_VK
                            {
                                st.dup_warning = Some(HotkeySlot::Pin);
                                st.request_repaint(hwnd);
                                return 0;
                            }
                            st.dup_warning = None;
                            st.change(|s| {
                                s.pin_hotkey_mods = DEFAULT_PIN_HOTKEY_MODS;
                                s.pin_hotkey_vk = DEFAULT_PIN_HOTKEY_VK;
                            });
                        }
                        SettingAction::SetLanguage(l) => st.change(|s| s.language = l),
                        SettingAction::SetInlineOverlay(v) => st.change(|s| s.inline_overlay = v),
                        SettingAction::ToggleAutostart => {
                            let next = !st.autostart_on;
                            if set_autostart_enabled(next).is_ok() {
                                st.autostart_on = is_autostart_enabled();
                            }
                            st.request_repaint(hwnd);
                            return 0;
                        }
                        SettingAction::SetAccent(a) => st.change(|s| s.accent = a),
                        SettingAction::PickPaletteColor(i) => {
                            // Copied: the settings are read again when this window gets focus back.
                            let palette = st.settings.palette;
                            if i < palette.len()
                                && let Some(picked) = pick_custom_color(hwnd, palette[i], &palette)
                            {
                                st.change(|s| s.palette[i] = picked);
                                st.notify_all();
                                st.request_repaint(hwnd);
                            }
                            return 0;
                        }
                        SettingAction::ResetPalette => {
                            st.change(|s| s.palette = Rgba::PALETTE);
                        }
                        SettingAction::ToggleAutoSaveOnCopy => {
                            let on = !st.settings.auto_save_on_copy;
                            st.change(|s| s.auto_save_on_copy = on);
                        }
                        SettingAction::SetAutoCleanDays(days) => {
                            st.change(|s| s.auto_clean_days = days);
                            if days > 0 {
                                let dir = st.settings.resolved_save_dir();
                                std::thread::spawn(move || {
                                    let _ = cleanup_old_captures(&dir, days);
                                });
                            }
                        }
                        SettingAction::SetArrowStyle(a) => st.change(|s| s.arrow_style = a),
                        SettingAction::SetShapeStyle(sh) => st.change(|s| s.shape_style = sh),
                        SettingAction::SetTextStyle(t) => st.change(|s| s.text_style = t),
                        SettingAction::SetStrokeSize(sz) => st.change(|s| s.stroke_size = sz),
                        SettingAction::SetCloudMode(m) => st.change(|s| s.cloud_mode = m),
                        SettingAction::SetCloudArc(c) => st.change(|s| s.cloud_arc = c),
                        SettingAction::ToggleCloudNote => {
                            let on = !st.settings.cloud_note;
                            st.change(|s| s.cloud_note = on);
                        }
                        SettingAction::SetTextScale(p) => st.change(|s| s.text_scale = p),
                        SettingAction::SetCornerRadius(r) => st.change(|s| s.corner_radius = r),
                        SettingAction::ToggleShadow => {
                            let on = !st.settings.annotation_shadow;
                            st.change(|s| s.annotation_shadow = on);
                        }
                        SettingAction::CaptureNow => {
                            // Out of the picture first.
                            DestroyWindow(hwnd);
                            std::thread::sleep(std::time::Duration::from_millis(150));
                            crate::tray::request_capture();
                            return 0;
                        }
                        SettingAction::OpenPrtScSetting => {
                            open_windows_settings("ms-settings:easeofaccess-keyboard");
                            return 0;
                        }
                        SettingAction::ToggleUsePrtSc => {
                            let on = !st.settings.use_prtsc;
                            st.change(|s| s.use_prtsc = on);
                            st.prtsc_lost = on && crate::tray::prtsc_goes_to_windows();
                        }
                        SettingAction::SetFrame(opt) => match opt {
                            Some(p) => st.change(|s| {
                                s.frame_enabled = true;
                                s.default_frame = p;
                            }),
                            None => st.change(|s| s.frame_enabled = false),
                        },
                        SettingAction::ResetAll => {
                            st.change(|s| *s = AppSettings::default());
                        }
                    }
                    st.notify_all();
                    st.request_repaint(hwnd);
                } else if st.recording_hotkey.is_some() {
                    st.recording_hotkey = None;
                    st.request_repaint(hwnd);
                }
                0
            }
            WM_PAINT => {
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let cw = (rc.right - rc.left).max(1);
                let ch = (rc.bottom - rc.top).max(1);
                let dpi = GetDpiForWindow(hwnd);
                st.scale = settings_scale(dpi, monitor_work_height_for_hwnd(hwnd));
                st.render(hwnd, cw, ch);
                ValidateRect(hwnd, std::ptr::null());
                0
            }
            WM_NCDESTROY => {
                st.closed = true;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
