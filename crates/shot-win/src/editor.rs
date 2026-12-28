//! Smooth-grade GPU Direct2D + DirectWrite + Windows 11 Live Acrylic Frameless Quick-Editor.
//! - Zero clunky Win32 titlebar: native Win11 rounded Acrylic glass + custom minimal drag header
//! - Effortless Direct Manipulation in EVERY tool: grab & drag any Text Note / Arrow / Frame,
//!   drag Arrow midpoint handle to bend curves freely, drag 4 corner handles to resize, click × to delete
//! - Real Frosted Glass translucent Text Notes (`Glass` / `Plain` / `Solid`) with live inline editing
//! - Smooth Settings Drawer with segmented pill controls & toggle switches persisted to settings.ini

use std::ffi::c_void;

use shot_core::{
    Annotation, AppSettings, ArrowStyle, BackdropCache, CloudArcSize, CloudMode, Document,
    HandleKind, ImageBuf, PointF, RectI, Rgba, SensitiveKind, ShapeStyle, TextNoteStyle, ToolKind,
    default_arrow_ctrl, render_final_cached, save_png, smooth_polyline, snap_angle_45, snap_square,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SYSTEMTIME, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint, ScreenToClient, UpdateWindow, ValidateRect,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, VK_BACK, VK_CONTROL, VK_DELETE, VK_ESCAPE, VK_RETURN,
    VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetClientRect, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, HICON, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION,
    HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, ICON_BIG, ICON_SMALL, IDC_ARROW,
    IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE,
    IDC_SIZEWE, IsWindow, IsZoomed, LoadCursorW, MSG, PostMessageW, RegisterClassW, SC_MAXIMIZE,
    SC_MINIMIZE, SC_RESTORE, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SendMessageW, SetCursor,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowTextW, ShowWindow, TranslateMessage, WM_APP,
    WM_CHAR, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCCREATE, WM_NCDESTROY, WM_NCHITTEST, WM_PAINT,
    WM_RBUTTONUP, WM_SETCURSOR, WM_SETICON, WM_SIZE, WM_SYSCOMMAND, WNDCLASSW, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_THICKFRAME,
};

use crate::capture::ScreenCapture;
use crate::clipboard::{copy_image_to_clipboard, copy_text_to_clipboard, read_text_from_clipboard};
use crate::d2d::{
    D2dColor, D2dRenderer, TextAlign, enable_win11_glass_backdrop, set_window_cloaked,
};
use crate::icon::{load_app_icon, render_text_pill_rgba, wide};
use crate::ocr::{extract_text_native, scan_sensitive};
use crate::overlay::HeldOverlay;
use crate::settings_win::{
    WM_APP_SETTINGS_CHANGED, open_settings_window, open_settings_window_topmost,
};
use crate::shell_dialogs::{cleanup_old_captures, pick_custom_color, pick_save_png_path};

const WM_APP_OCR_DONE: u32 = WM_APP + 10;
const WM_APP_REDACT_DONE: u32 = WM_APP + 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExportKind {
    Copy,
    Pin,
    Save,
    SaveAs,
}

struct RedactDone {
    scanned: ImageBuf,
    res: Result<Vec<(SensitiveKind, RectI)>, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PopupKind {
    Arrow,
    Shape,
    Cloud,
    Privacy,
}

#[derive(Clone, Copy, Debug)]
struct PopupState {
    kind: PopupKind,
    anchor_x: f32,
    anchor_y: f32,
}

#[derive(Clone, Copy, Debug)]
enum BtnAction {
    Tool(ToolKind),
    Color(usize),
    Undo,
    ToggleCrop,
    Pin,
    Save,
    OpenSettings,
    Copy,
    WinMin,
    WinMax,
    WinClose,
    // Floating style popover actions
    SetArrowStyle(ArrowStyle),
    SetShapeStyle(ShapeStyle),
    SetCloudMode(CloudMode),
    SetCloudArc(CloudArcSize),
    AutoRedact,
    RunOcr,
}

#[derive(Clone, Copy, Debug)]
struct HitBtn {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: BtnAction,
    tooltip: &'static str,
}

#[derive(Clone, Debug)]
struct TypingState {
    pos: PointF,
    text: String,
    font_px: i32,
    color: Rgba,
    style: TextNoteStyle,
    original_ann: Option<(usize, Annotation)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RegionHandle {
    TL,
    T,
    TR,
    R,
    BR,
    B,
    BL,
    L,
}

impl RegionHandle {
    fn cursor_id(self) -> *const u16 {
        match self {
            Self::TL | Self::BR => IDC_SIZENWSE,
            Self::TR | Self::BL => IDC_SIZENESW,
            Self::L | Self::R => IDC_SIZEWE,
            Self::T | Self::B => IDC_SIZENS,
        }
    }
}

struct InlineContext {
    full_image: ImageBuf,
    origin_x: i32,
    origin_y: i32,
    region: RectI,
    preview_region: Option<RectI>,
    resizing_edge: Option<RegionHandle>,
    resize_anchor: RectI,
    resize_start: PointF,
    hover_region_handle: Option<RegionHandle>,
    dock_rect: (f32, f32, f32, f32),
    mon_bounds: (f32, f32, f32, f32),
}

struct EditorState {
    d2d: D2dRenderer,
    settings: AppSettings,
    doc: Document,
    inline: Option<InlineContext>,
    tool: ToolKind,
    color_idx: usize,
    /// Selected annotation index for direct drag / handle resize / bend / delete
    selected_idx: Option<usize>,
    /// Active dragged handle on selected_idx
    active_handle: Option<HandleKind>,
    /// True while dragging selected annotation body to reposition
    moving_selected: bool,
    move_last_src: PointF,
    edit_snapshot_taken: bool,
    /// True while creating a brand-new annotation on empty canvas
    drawing: bool,
    drag_start: PointF,
    drag_cur: PointF,
    pen_points: Vec<PointF>,
    pen_smoothed: bool,
    pen_smooth_pos: PointF,
    typing: Option<TypingState>,
    default_font_px: i32,
    backdrop_cache: Option<BackdropCache>,
    cached_final: Option<ImageBuf>,
    bitmap_dirty: bool,
    canvas_rect: (f32, f32, f32, f32),
    canvas_ratio: f32,
    top_band_h: f32,
    status_h: f32,
    buttons: Vec<HitBtn>,
    hover_btn: Option<usize>,
    crop_mode: bool,
    popup: Option<PopupState>,
    popup_buttons: Vec<HitBtn>,
    popup_rect: (f32, f32, f32, f32),
    hover_popup_btn: Option<usize>,
    hover_handle: Option<HandleKind>,
    hover_on_canvas: bool,
    hover_on_note: bool,
    scale: f32,
    busy_task: Option<&'static str>,
    /// Auto-Redact is scanning; exporting now would leak what it is about to hide.
    redact_running: bool,
    pending_export: Option<ExportKind>,
    status_msg: Option<String>,
    pending_pin: Option<ImageBuf>,
    pending_pin_pos: Option<(i32, i32)>,
    closed: bool,
}

fn is_shift_down() -> bool {
    unsafe { (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 }
}

impl EditorState {
    fn new(image: ImageBuf) -> Result<Self, String> {
        let d2d = D2dRenderer::new()?;
        let settings = AppSettings::load();
        let mut doc = Document::new(image);
        let long_edge = doc.source.width.max(doc.source.height) as f32;
        doc.beautify.padding = (long_edge * 0.055).round().clamp(36.0, 110.0) as u32;
        doc.beautify.preset = settings.default_frame;
        doc.beautify.enabled = settings.frame_enabled;
        doc.beautify.radius = settings.corner_radius;
        doc.annotation_shadow = settings.annotation_shadow;
        let default_font_px = (long_edge * 0.020).clamp(18.0, 38.0).round() as i32;

        Ok(Self {
            d2d,
            settings,
            doc,
            inline: None,
            tool: ToolKind::Arrow,
            color_idx: 0,
            selected_idx: None,
            active_handle: None,
            moving_selected: false,
            move_last_src: PointF::new(0.0, 0.0),
            edit_snapshot_taken: false,
            drawing: false,
            drag_start: PointF::new(0.0, 0.0),
            drag_cur: PointF::new(0.0, 0.0),
            pen_points: Vec::new(),
            pen_smoothed: false,
            pen_smooth_pos: PointF::new(0.0, 0.0),
            typing: None,
            default_font_px,
            backdrop_cache: None,
            cached_final: None,
            bitmap_dirty: true,
            canvas_rect: (0.0, 0.0, 1.0, 1.0),
            canvas_ratio: 1.0,
            top_band_h: 64.0,
            status_h: 28.0,
            buttons: Vec::new(),
            hover_btn: None,
            crop_mode: false,
            popup: None,
            popup_buttons: Vec::new(),
            popup_rect: (0.0, 0.0, 0.0, 0.0),
            hover_popup_btn: None,
            hover_handle: None,
            hover_on_canvas: false,
            hover_on_note: false,
            scale: 1.0,
            busy_task: None,
            redact_running: false,
            pending_export: None,
            status_msg: None,
            pending_pin: None,
            pending_pin_pos: None,
            closed: false,
        })
    }

    fn new_inline(cap: &ScreenCapture, region: RectI) -> Result<Self, String> {
        let cropped = cap.image.crop(region);
        let mut st = Self::new(cropped)?;
        // Keep pixels 1:1 on the frozen screen during inline editing (beautify applies on export if opted in)
        st.doc.beautify.enabled = false;
        let full_w = cap.image.width as f32;
        let full_h = cap.image.height as f32;
        st.inline = Some(InlineContext {
            full_image: cap.image.clone(),
            origin_x: cap.origin_x,
            origin_y: cap.origin_y,
            region,
            preview_region: None,
            resizing_edge: None,
            resize_anchor: region,
            resize_start: PointF::new(0.0, 0.0),
            hover_region_handle: None,
            dock_rect: (0.0, 0.0, 0.0, 0.0),
            mon_bounds: (0.0, 0.0, full_w, full_h),
        });
        Ok(st)
    }

    fn is_inline(&self) -> bool {
        self.inline.is_some()
    }

    fn is_over_dock(&self, mx: f32, my: f32) -> bool {
        if let Some(ref inl) = self.inline {
            let (dx, dy, dw, dh) = inl.dock_rect;
            mx >= dx - 4.0 && mx <= dx + dw + 4.0 && my >= dy - 4.0 && my <= dy + dh + 4.0
        } else {
            my <= self.top_band_h
        }
    }

    fn hit_test_region_handle(&self, mx: f32, my: f32) -> Option<RegionHandle> {
        let inl = self.inline.as_ref()?;
        let r = inl.preview_region.unwrap_or(inl.region);
        let x1 = r.x as f32;
        let y1 = r.y as f32;
        let x2 = (r.x + r.w) as f32;
        let y2 = (r.y + r.h) as f32;
        let cx = (x1 + x2) * 0.5;
        let cy = (y1 + y2) * 0.5;
        let hr = (9.0 * self.scale).max(8.0);
        let edge_band = (6.0 * self.scale).max(5.0);

        for (h, px, py) in [
            (RegionHandle::TL, x1, y1),
            (RegionHandle::TR, x2, y1),
            (RegionHandle::BL, x1, y2),
            (RegionHandle::BR, x2, y2),
            (RegionHandle::T, cx, y1),
            (RegionHandle::B, cx, y2),
            (RegionHandle::L, x1, cy),
            (RegionHandle::R, x2, cy),
        ] {
            if (mx - px).abs() <= hr && (my - py).abs() <= hr {
                return Some(h);
            }
        }
        // Thin grab strips along the 4 edges (biased slightly outward so interior clicks stay free for drawing!)
        if mx >= x1 + hr && mx <= x2 - hr {
            if my >= y1 - edge_band && my <= y1 + edge_band * 0.5 {
                return Some(RegionHandle::T);
            }
            if my >= y2 - edge_band * 0.5 && my <= y2 + edge_band {
                return Some(RegionHandle::B);
            }
        }
        if my >= y1 + hr && my <= y2 - hr {
            if mx >= x1 - edge_band && mx <= x1 + edge_band * 0.5 {
                return Some(RegionHandle::L);
            }
            if mx >= x2 - edge_band * 0.5 && mx <= x2 + edge_band {
                return Some(RegionHandle::R);
            }
        }
        None
    }

    fn compute_resized_region(
        anchor: RectI,
        edge: RegionHandle,
        dx: i32,
        dy: i32,
        max_w: i32,
        max_h: i32,
    ) -> RectI {
        const MIN_SZ: i32 = 24;
        let mut l = anchor.x;
        let mut t = anchor.y;
        let mut r = anchor.x + anchor.w;
        let mut b = anchor.y + anchor.h;

        match edge {
            RegionHandle::TL => {
                l = (l + dx).clamp(0, r - MIN_SZ);
                t = (t + dy).clamp(0, b - MIN_SZ);
            }
            RegionHandle::T => {
                t = (t + dy).clamp(0, b - MIN_SZ);
            }
            RegionHandle::TR => {
                r = (r + dx).clamp(l + MIN_SZ, max_w);
                t = (t + dy).clamp(0, b - MIN_SZ);
            }
            RegionHandle::R => {
                r = (r + dx).clamp(l + MIN_SZ, max_w);
            }
            RegionHandle::BR => {
                r = (r + dx).clamp(l + MIN_SZ, max_w);
                b = (b + dy).clamp(t + MIN_SZ, max_h);
            }
            RegionHandle::B => {
                b = (b + dy).clamp(t + MIN_SZ, max_h);
            }
            RegionHandle::BL => {
                l = (l + dx).clamp(0, r - MIN_SZ);
                b = (b + dy).clamp(t + MIN_SZ, max_h);
            }
            RegionHandle::L => {
                l = (l + dx).clamp(0, r - MIN_SZ);
            }
        }
        RectI {
            x: l,
            y: t,
            w: (r - l).max(MIN_SZ),
            h: (b - t).max(MIN_SZ),
        }
    }

    fn commit_inline_resize(&mut self, hwnd: HWND) {
        let Some(ref mut inl) = self.inline else {
            return;
        };
        inl.resizing_edge = None;
        let Some(new_r) = inl.preview_region.take() else {
            return;
        };
        let old_r = inl.region;
        if new_r == old_r {
            self.request_repaint(hwnd);
            return;
        }
        let dx = (new_r.x - old_r.x) as f32;
        let dy = (new_r.y - old_r.y) as f32;
        let cropped = inl.full_image.crop(new_r);
        inl.region = new_r;
        self.doc.rebase(cropped, -dx, -dy);
        self.backdrop_cache = None;
        self.invalidate_doc();
        self.set_status(hwnd, format!("{} × {} px", new_r.w, new_r.h));
    }

    fn render_export_image(&mut self) -> ImageBuf {
        if self.is_inline() && self.settings.frame_enabled {
            let prev = self.doc.beautify.enabled;
            self.doc.beautify.enabled = true;
            let mut tmp_cache = None;
            let out = render_final_cached(&self.doc, &mut tmp_cache);
            self.doc.beautify.enabled = prev;
            return out;
        }
        if self.cached_final.is_none() {
            self.cached_final = Some(render_final_cached(&self.doc, &mut self.backdrop_cache));
        }
        self.cached_final.clone().unwrap()
    }

    fn current_color(&self) -> Rgba {
        self.settings.palette[self.color_idx % self.settings.palette.len()]
    }

    fn base_stroke_px(&self) -> f32 {
        let base =
            ((self.doc.source.width.max(self.doc.source.height) as f32) * 0.0046).clamp(3.0, 7.2);
        (base * self.settings.stroke_size.multiplier()).clamp(2.2, 11.0)
    }

    fn hit_pad_src(&self) -> f32 {
        (16.0 / self.canvas_ratio.max(0.2)).clamp(12.0, 36.0)
    }

    fn handle_rad_src(&self) -> f32 {
        (12.0 * self.scale / self.canvas_ratio.max(0.2)).clamp(10.0, 34.0)
    }

    fn invalidate_doc(&mut self) {
        self.cached_final = None;
        self.bitmap_dirty = true;
    }

    fn request_repaint(&self, hwnd: HWND) {
        unsafe {
            InvalidateRect(hwnd, std::ptr::null(), 0);
        }
    }

    fn set_status(&mut self, hwnd: HWND, msg: impl Into<String>) {
        self.status_msg = Some(msg.into());
        self.request_repaint(hwnd);
    }

    fn apply_snapped_endpoint(&self, pt: PointF, shift: bool) -> PointF {
        if !shift {
            return pt;
        }
        let snapped = match self.tool {
            ToolKind::Arrow => snap_angle_45(self.drag_start, pt),
            ToolKind::Rect | ToolKind::Cloud => snap_square(self.drag_start, pt),
            ToolKind::Highlight => {
                let h = ((self.doc.source.height as f32) * 0.026).clamp(18.0, 42.0);
                let dy = if pt.y >= self.drag_start.y { h } else { -h };
                PointF::new(pt.x, self.drag_start.y + dy)
            }
            _ => pt,
        };
        PointF::new(
            snapped.x.clamp(0.0, self.doc.source.width as f32),
            snapped.y.clamp(0.0, self.doc.source.height as f32),
        )
    }

    fn commit_typing(&mut self, hwnd: HWND) {
        if let Some(ts) = self.typing.take() {
            let trimmed = ts.text.trim();
            if !trimmed.is_empty() {
                let (pw, ph, rgba) = render_text_pill_rgba(trimmed, ts.color, ts.font_px, ts.style);
                let ann = Annotation::Text {
                    pos: ts.pos,
                    text: trimmed.to_string(),
                    color: ts.color,
                    font_px: ts.font_px,
                    style: ts.style,
                    pill_w: pw,
                    pill_h: ph,
                    pill_rgba: rgba,
                };
                if let Some((idx, _)) = ts.original_ann {
                    let insert_at = idx.min(self.doc.annotations.len());
                    self.doc.annotations.insert(insert_at, ann);
                    self.selected_idx = Some(insert_at);
                } else {
                    self.doc.push(ann);
                    self.selected_idx = Some(self.doc.annotations.len().saturating_sub(1));
                }
                self.invalidate_doc();
                let placed = self.settings.language.strings().status_note_placed;
                self.set_status(hwnd, placed);
            } else {
                self.invalidate_doc();
                self.request_repaint(hwnd);
            }
        }
    }

    fn cancel_typing(&mut self, hwnd: HWND) {
        if let Some(ts) = self.typing.take() {
            if let Some((idx, old_ann)) = ts.original_ann {
                let insert_at = idx.min(self.doc.annotations.len());
                self.doc.annotations.insert(insert_at, old_ann);
                self.selected_idx = Some(insert_at);
                self.invalidate_doc();
            }
            self.request_repaint(hwnd);
        }
    }

    fn open_text_for_edit(&mut self, hwnd: HWND, idx: usize) -> bool {
        if let Some(Annotation::Text {
            pos,
            text,
            color,
            font_px,
            style,
            ..
        }) = self.doc.annotations.get(idx).cloned()
        {
            self.doc.snapshot();
            let old_ann = self.doc.annotations.remove(idx);
            self.typing = Some(TypingState {
                pos,
                text,
                font_px,
                color,
                style,
                original_ann: Some((idx, old_ann)),
            });
            self.selected_idx = None;
            self.invalidate_doc();
            self.request_repaint(hwnd);
            true
        } else {
            false
        }
    }

    fn recolor_selected(&mut self, hwnd: HWND, new_col: Rgba) {
        let Some(idx) = self.selected_idx else {
            return;
        };
        if idx >= self.doc.annotations.len() {
            self.selected_idx = None;
            return;
        }
        self.doc.snapshot();
        if let Some(ann) = self.doc.annotations.get_mut(idx) {
            if let Annotation::Text {
                text,
                color,
                font_px,
                style,
                pill_w,
                pill_h,
                pill_rgba,
                ..
            } = ann
            {
                *color = new_col;
                let (pw, ph, rgba) = render_text_pill_rgba(text, new_col, *font_px, *style);
                *pill_w = pw;
                *pill_h = ph;
                *pill_rgba = rgba;
            } else {
                ann.set_color(new_col);
            }
            self.invalidate_doc();
            self.request_repaint(hwnd);
        }
    }

    fn restyle_selected_text(&mut self, hwnd: HWND, new_style: TextNoteStyle) {
        if let Some(ref mut ts) = self.typing {
            ts.style = new_style;
            self.request_repaint(hwnd);
            return;
        }
        let Some(idx) = self.selected_idx else {
            return;
        };
        if let Some(Annotation::Text {
            text,
            color,
            font_px,
            style,
            pill_w,
            pill_h,
            pill_rgba,
            ..
        }) = self.doc.annotations.get_mut(idx)
        {
            *style = new_style;
            let (pw, ph, rgba) = render_text_pill_rgba(text, *color, *font_px, new_style);
            *pill_w = pw;
            *pill_h = ph;
            *pill_rgba = rgba;
            self.invalidate_doc();
            self.request_repaint(hwnd);
        }
    }

    fn apply_arrow_style(&mut self, hwnd: HWND, new_style: ArrowStyle) {
        self.settings.arrow_style = new_style;
        self.settings.save();
        if let Some(idx) = self.selected_idx
            && let Some(Annotation::Arrow {
                start,
                end,
                ctrl,
                style,
                ..
            }) = self.doc.annotations.get_mut(idx)
        {
            *style = new_style;
            if new_style == ArrowStyle::Curved && ctrl.is_none() {
                *ctrl = Some(default_arrow_ctrl(*start, *end));
            } else if new_style != ArrowStyle::Curved {
                *ctrl = None;
            }
            self.invalidate_doc();
        }
        let tr = self.settings.language.strings();
        self.set_status(
            hwnd,
            format!("{}: {}", tr.row_arrow_style, tr.arrow_label(new_style)),
        );
    }

    fn apply_shape_style(&mut self, hwnd: HWND, new_style: ShapeStyle) {
        self.settings.shape_style = new_style;
        self.settings.save();
        if let Some(idx) = self.selected_idx
            && let Some(Annotation::Rect { style, .. }) = self.doc.annotations.get_mut(idx)
        {
            *style = new_style;
            self.invalidate_doc();
        }
        let tr = self.settings.language.strings();
        self.set_status(
            hwnd,
            format!("{}: {}", tr.row_shape_style, tr.shape_label(new_style)),
        );
    }

    fn apply_cloud_mode(&mut self, hwnd: HWND, mode: CloudMode) {
        self.settings.cloud_mode = mode;
        self.settings.save();
        let tr = self.settings.language.strings();
        let lbl = match mode {
            CloudMode::Freehand => tr.mode_freehand,
            CloudMode::Box => tr.mode_box,
        };
        self.set_status(hwnd, format!("{}: {lbl}", tr.row_cloud_mode));
    }

    fn apply_cloud_arc(&mut self, hwnd: HWND, arc: CloudArcSize) {
        self.settings.cloud_arc = arc;
        self.settings.save();
        if let Some(idx) = self.selected_idx {
            match self.doc.annotations.get_mut(idx) {
                Some(Annotation::Cloud { arc_size, .. })
                | Some(Annotation::CloudFreehand { arc_size, .. }) => {
                    *arc_size = arc;
                    self.invalidate_doc();
                }
                _ => {}
            }
        }
        let tr = self.settings.language.strings();
        let lbl = match arc {
            CloudArcSize::Small => tr.puff_small,
            CloudArcSize::Medium => tr.puff_medium,
            CloudArcSize::Large => tr.puff_large,
        };
        self.set_status(hwnd, format!("{}: {lbl}", tr.row_cloud_puff));
    }

    fn reload_settings_live(&mut self, hwnd: HWND) {
        let next = AppSettings::load();
        let text_changed = next.text_style != self.settings.text_style;
        let arrow_changed = next.arrow_style != self.settings.arrow_style;
        let shape_changed = next.shape_style != self.settings.shape_style;
        let cloud_changed = next.cloud_arc != self.settings.cloud_arc;
        self.settings = next;

        self.doc.beautify.enabled = if self.is_inline() {
            false
        } else {
            self.settings.frame_enabled
        };
        self.doc.beautify.preset = self.settings.default_frame;
        self.doc.beautify.radius = self.settings.corner_radius;
        self.doc.annotation_shadow = self.settings.annotation_shadow;

        if text_changed {
            self.restyle_selected_text(hwnd, self.settings.text_style);
        }
        if arrow_changed
            && let Some(idx) = self.selected_idx
            && let Some(Annotation::Arrow {
                start,
                end,
                ctrl,
                style,
                ..
            }) = self.doc.annotations.get_mut(idx)
        {
            *style = self.settings.arrow_style;
            if *style == ArrowStyle::Curved && ctrl.is_none() {
                *ctrl = Some(default_arrow_ctrl(*start, *end));
            } else if *style != ArrowStyle::Curved {
                *ctrl = None;
            }
        }
        if shape_changed
            && let Some(idx) = self.selected_idx
            && let Some(Annotation::Rect { style, .. }) = self.doc.annotations.get_mut(idx)
        {
            *style = self.settings.shape_style;
        }
        if cloud_changed && let Some(idx) = self.selected_idx {
            match self.doc.annotations.get_mut(idx) {
                Some(Annotation::Cloud { arc_size, .. })
                | Some(Annotation::CloudFreehand { arc_size, .. }) => {
                    *arc_size = self.settings.cloud_arc;
                }
                _ => {}
            }
        }
        self.invalidate_doc();
        self.request_repaint(hwnd);
    }

    fn resize_selected_text(&mut self, hwnd: HWND, delta_px: i32) {
        let Some(idx) = self.selected_idx else {
            return;
        };
        if let Some(Annotation::Text {
            text,
            color,
            font_px,
            style,
            pill_w,
            pill_h,
            pill_rgba,
            ..
        }) = self.doc.annotations.get_mut(idx)
        {
            let next = (*font_px + delta_px).clamp(14, 58);
            if next != *font_px {
                *font_px = next;
                self.default_font_px = next;
                let (pw, ph, rgba) = render_text_pill_rgba(text, *color, next, *style);
                *pill_w = pw;
                *pill_h = ph;
                *pill_rgba = rgba;
                self.invalidate_doc();
                self.request_repaint(hwnd);
            }
        }
    }

    fn build_preview(&self) -> Option<Annotation> {
        if !self.drawing {
            return None;
        }
        let thick = self.base_stroke_px();
        match self.tool {
            ToolKind::Arrow => {
                let ctrl = if self.settings.arrow_style == ArrowStyle::Curved {
                    Some(default_arrow_ctrl(self.drag_start, self.drag_cur))
                } else {
                    None
                };
                Some(Annotation::Arrow {
                    start: self.drag_start,
                    end: self.drag_cur,
                    ctrl,
                    color: self.current_color(),
                    thickness: thick,
                    style: self.settings.arrow_style,
                })
            }
            ToolKind::Rect => Some(Annotation::Rect {
                rect: RectI::from_points(
                    self.drag_start.x as i32,
                    self.drag_start.y as i32,
                    self.drag_cur.x as i32,
                    self.drag_cur.y as i32,
                ),
                color: self.current_color(),
                thickness: (thick * 0.78).max(2.4),
                style: self.settings.shape_style,
            }),
            ToolKind::Cloud => {
                if self.settings.cloud_mode == CloudMode::Freehand {
                    if self.pen_points.len() < 3 {
                        return None;
                    }
                    Some(Annotation::CloudFreehand {
                        points: self.pen_points.clone(),
                        color: self.current_color(),
                        thickness: (thick * 0.78).max(2.4),
                        arc_size: self.settings.cloud_arc,
                    })
                } else {
                    Some(Annotation::Cloud {
                        rect: RectI::from_points(
                            self.drag_start.x as i32,
                            self.drag_start.y as i32,
                            self.drag_cur.x as i32,
                            self.drag_cur.y as i32,
                        ),
                        color: self.current_color(),
                        thickness: (thick * 0.78).max(2.4),
                        arc_size: self.settings.cloud_arc,
                    })
                }
            }
            ToolKind::Pen => {
                if self.pen_points.len() < 2 {
                    return None;
                }
                let pts = if self.pen_smoothed && self.pen_points.len() >= 3 {
                    smooth_polyline(&self.pen_points, 3)
                } else {
                    self.pen_points.clone()
                };
                Some(Annotation::Pen {
                    points: pts,
                    color: self.current_color(),
                    thickness: (thick * 0.88).max(2.8),
                })
            }
            ToolKind::Blur => Some(Annotation::Blur {
                rect: RectI::from_points(
                    self.drag_start.x as i32,
                    self.drag_start.y as i32,
                    self.drag_cur.x as i32,
                    self.drag_cur.y as i32,
                ),
                block_size: 16,
            }),
            ToolKind::Highlight => Some(Annotation::Highlight {
                rect: RectI::from_points(
                    self.drag_start.x as i32,
                    self.drag_start.y as i32,
                    self.drag_cur.x as i32,
                    self.drag_cur.y as i32,
                ),
                color: self.current_color(),
            }),
            ToolKind::Step | ToolKind::Text => None,
        }
    }

    fn window_to_source(&self, wx: f32, wy: f32) -> Option<PointF> {
        let (cx, cy, cw, ch) = self.canvas_rect;
        if cw <= 1.0 || ch <= 1.0 {
            return None;
        }
        let (out_w, out_h, ox, oy) = self
            .doc
            .beautify
            .compute_layout(self.doc.source.width, self.doc.source.height);
        let u = (wx - cx) / cw;
        let v = (wy - cy) / ch;
        let fx = u * out_w as f32 - ox as f32;
        let fy = v * out_h as f32 - oy as f32;

        // In Inline Mode, idle clicks outside the selection stay outside; active drags clamp cleanly!
        let active_interact = self.drawing || self.moving_selected || self.active_handle.is_some();
        let pad = if self.is_inline() && !active_interact {
            0.0
        } else if self.is_inline() {
            10000.0
        } else {
            24.0
        };

        if fx < -pad
            || fy < -pad
            || fx > self.doc.source.width as f32 + pad
            || fy > self.doc.source.height as f32 + pad
        {
            return None;
        }
        Some(PointF::new(
            fx.clamp(0.0, self.doc.source.width as f32),
            fy.clamp(0.0, self.doc.source.height as f32),
        ))
    }

    fn source_to_window(&self, pt: PointF) -> PointF {
        let (cx, cy, _, _) = self.canvas_rect;
        let (_, _, ox, oy) = self
            .doc
            .beautify
            .compute_layout(self.doc.source.width, self.doc.source.height);
        PointF::new(
            cx + (pt.x + ox as f32) * self.canvas_ratio,
            cy + (pt.y + oy as f32) * self.canvas_ratio,
        )
    }

    fn render_frame(&mut self, hwnd: HWND, cw: i32, ch: i32) {
        if self.is_inline() {
            self.render_inline_frame(hwnd, cw, ch);
            return;
        }
        let s = self.scale;
        self.top_band_h = 62.0 * s;
        self.status_h = 28.0 * s;

        if self.d2d.ensure_target(hwnd, cw as u32, ch as u32).is_err() {
            return;
        }

        if self.cached_final.is_none() || self.bitmap_dirty {
            let final_img = render_final_cached(&self.doc, &mut self.backdrop_cache);
            self.d2d.upload_canvas(&final_img);
            self.cached_final = Some(final_img);
            self.bitmap_dirty = false;
        }

        let (img_w, img_h) = self
            .cached_final
            .as_ref()
            .map(|i| (i.width as f32, i.height as f32))
            .unwrap_or((1.0, 1.0));
        let top_clear = self.top_band_h;
        let margin = 14.0 * s;
        let avail_w = (cw as f32 - margin * 2.0).max(32.0);
        let avail_h = (ch as f32 - top_clear - self.status_h - margin * 2.0).max(32.0);
        let ratio = (avail_w / img_w).min(avail_h / img_h).min(1.0);
        let disp_w = (img_w * ratio).round();
        let disp_h = (img_h * ratio).round();
        let disp_x = ((cw as f32 - disp_w) * 0.5).round();
        let disp_y = (top_clear + (ch as f32 - top_clear - self.status_h - disp_h) * 0.5).round();
        self.canvas_rect = (disp_x, disp_y, disp_w, disp_h);
        self.canvas_ratio = ratio;

        self.d2d.begin_frame();

        // 1. Committed 4K Screenshot GPU Bitmap (0 ms scaling!)
        self.d2d.draw_canvas_bitmap(disp_x, disp_y, disp_w, disp_h);

        // 2. Live GPU drag preview (crop veil or arrows, shapes, clouds, highlights, blur, pen)
        if self.drawing {
            if self.crop_mode {
                self.draw_live_crop_gpu();
            } else {
                self.draw_live_drag_gpu();
            }
        }

        // 3. Live inline typing preview (real translucent frosted pill preview)
        if self.typing.is_some() {
            self.draw_live_typing_gpu();
        }

        // 4. Interactive Direct-Manipulation Handles on selected annotation
        if !self.drawing && !self.crop_mode && self.typing.is_none() {
            self.draw_selection_handles_gpu();
        }

        // 5. Top Frameless Smooth Chrome: Mini Viewfinder Brand + Twin Full-Capsule Glass Pills + Win Controls
        self.draw_top_chrome_gpu(cw as f32);

        // 6. Minimal bottom HUD
        self.draw_bottom_hud_gpu(cw as f32, ch as f32);

        // 7. On-demand Right-Click / Click-Again Floating Style Popover (above canvas & HUD)
        self.draw_style_popup_gpu(cw as f32, ch as f32);

        self.d2d.end_frame();
    }

    fn monitor_bounds_local(&self, r: RectI) -> (f32, f32, f32, f32) {
        let Some(ref inl) = self.inline else {
            return (0.0, 0.0, 1920.0, 1080.0);
        };
        let fw = inl.full_image.width as f32;
        let fh = inl.full_image.height as f32;
        let pt = POINT {
            x: inl.origin_x + r.x + r.w / 2,
            y: inl.origin_y + r.y + r.h / 2,
        };
        unsafe {
            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            if !hmon.is_null() {
                let mut mi: MONITORINFO = std::mem::zeroed();
                mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(hmon, &mut mi) != 0 {
                    let ml = (mi.rcMonitor.left - inl.origin_x) as f32;
                    let mt = (mi.rcMonitor.top - inl.origin_y) as f32;
                    let mr = (mi.rcMonitor.right - inl.origin_x) as f32;
                    let mb = (mi.rcMonitor.bottom - inl.origin_y) as f32;
                    return (
                        ml.clamp(0.0, fw),
                        mt.clamp(0.0, fh),
                        mr.clamp(0.0, fw),
                        mb.clamp(0.0, fh),
                    );
                }
            }
        }
        (0.0, 0.0, fw, fh)
    }

    fn render_inline_frame(&mut self, hwnd: HWND, cw: i32, ch: i32) {
        let s = self.scale;
        self.top_band_h = 0.0;
        self.status_h = 0.0;

        if self.d2d.ensure_target(hwnd, cw as u32, ch as u32).is_err() {
            return;
        }
        if !self.d2d.has_backdrop()
            && let Some(ref inl) = self.inline
        {
            self.d2d.upload_backdrop(&inl.full_image);
        }
        if self.cached_final.is_none() || self.bitmap_dirty {
            let final_img = render_final_cached(&self.doc, &mut self.backdrop_cache);
            self.d2d.upload_canvas(&final_img);
            self.cached_final = Some(final_img);
            self.bitmap_dirty = false;
        }

        let (base_r, active_r, hover_rh, active_rh) = {
            let inl = self.inline.as_ref().unwrap();
            (
                inl.region,
                inl.preview_region.unwrap_or(inl.region),
                inl.hover_region_handle,
                inl.resizing_edge,
            )
        };
        let mon = self.monitor_bounds_local(active_r);
        if let Some(ref mut inl) = self.inline {
            inl.mon_bounds = mon;
        }

        let w = cw as f32;
        let h = ch as f32;
        let rx = active_r.x as f32;
        let ry = active_r.y as f32;
        let rw = active_r.w as f32;
        let rh = active_r.h as f32;
        self.canvas_rect = (
            base_r.x as f32,
            base_r.y as f32,
            base_r.w as f32,
            base_r.h as f32,
        );
        self.canvas_ratio = 1.0;

        self.d2d.begin_frame_raw();

        // 1. Frozen full desktop backdrop (1:1 pixel-for-pixel)
        self.d2d.draw_backdrop_bitmap(0.0, 0.0, w, h);

        // 2. Dimmed veil around the active selection rectangle (exact Snipaste/Zalo contrast)
        let veil = D2dColor::rgba(6, 8, 12, 0.56);
        if ry > 0.0 {
            self.d2d.fill_rounded_rect(0.0, 0.0, w, ry, 0.0, veil);
        }
        if ry + rh < h {
            self.d2d
                .fill_rounded_rect(0.0, ry + rh, w, h - (ry + rh), 0.0, veil);
        }
        if rx > 0.0 && rh > 0.0 {
            self.d2d.fill_rounded_rect(0.0, ry, rx, rh, 0.0, veil);
        }
        if rx + rw < w && rh > 0.0 {
            self.d2d
                .fill_rounded_rect(rx + rw, ry, w - (rx + rw), rh, 0.0, veil);
        }

        // 3. Annotated 1:1 canvas bitmap clipped cleanly to active_r (even during live edge resize!)
        self.d2d.push_clip(rx, ry, rw, rh);
        if active_rh.is_none() {
            self.d2d.draw_canvas_bitmap(
                base_r.x as f32,
                base_r.y as f32,
                base_r.w as f32,
                base_r.h as f32,
            );
            if self.drawing {
                self.draw_live_drag_gpu();
            }
            if self.typing.is_some() {
                self.draw_live_typing_gpu();
            }
        } else {
            // While resizing, keep existing markup anchored over the live desktop preview!
            self.d2d.draw_canvas_bitmap(
                base_r.x as f32,
                base_r.y as f32,
                base_r.w as f32,
                base_r.h as f32,
            );
        }
        self.d2d.pop_clip();

        // 4. Crisp 1.5px Accent frame + 8 live resize dots around active selection
        let accent = self.settings.accent.rgba();
        let ac = D2dColor::from_shot(accent, 0.96);
        self.d2d.stroke_rounded_rect(
            rx - 0.75,
            ry - 0.75,
            rw + 1.5,
            rh + 1.5,
            0.0,
            ac,
            1.5 * s.min(1.4),
        );
        let x2 = rx + rw;
        let y2 = ry + rh;
        let mx = rx + rw * 0.5;
        let my = ry + rh * 0.5;
        for (kind, hx, hy) in [
            (RegionHandle::TL, rx, ry),
            (RegionHandle::T, mx, ry),
            (RegionHandle::TR, x2, ry),
            (RegionHandle::R, x2, my),
            (RegionHandle::BR, x2, y2),
            (RegionHandle::B, mx, y2),
            (RegionHandle::BL, rx, y2),
            (RegionHandle::L, rx, my),
        ] {
            let hot = active_rh == Some(kind) || hover_rh == Some(kind);
            let hr = (if hot { 4.8 } else { 3.6 }) * s;
            self.d2d.fill_circle(
                hx,
                hy,
                hr,
                if hot {
                    ac
                } else {
                    D2dColor::rgba(255, 255, 255, 0.98)
                },
            );
            self.d2d.stroke_circle(
                hx,
                hy,
                hr,
                if hot {
                    D2dColor::rgba(14, 16, 20, 0.92)
                } else {
                    ac
                },
                1.3 * s.min(1.4),
            );
        }

        // 5. Interactive annotation handles (Arrow endpoints/curve midpoint, Rect corners, Delete ×)
        if active_rh.is_none() && !self.drawing && self.typing.is_none() {
            self.draw_selection_handles_gpu();
        }

        // 6. Dimension pill above top-left corner of selection (auto-tucks inside if near top edge)
        let dim_badge = format!("{} × {} px", active_r.w, active_r.h);
        let bw = 88.0 * s;
        let bh = 24.0 * s;
        let (ml, mt, mr, _mb) = mon;
        let bx = rx.clamp(ml + 8.0 * s, (mr - bw - 8.0 * s).max(ml + 8.0 * s));
        let by = if ry >= mt + bh + 8.0 * s {
            ry - bh - 6.0 * s
        } else {
            ry + 8.0 * s
        };
        self.d2d
            .fill_rounded_rect(bx, by, bw, bh, 7.0 * s, D2dColor::rgba(14, 17, 21, 0.88));
        self.d2d.stroke_rounded_rect(
            bx + 0.5,
            by + 0.5,
            bw - 1.0,
            bh - 1.0,
            7.0 * s,
            D2dColor::rgba(255, 255, 255, 0.14),
            1.0,
        );
        self.d2d.draw_text(
            &dim_badge,
            bx,
            by,
            bw,
            bh,
            11.0 * s,
            600,
            TextAlign::Center,
            D2dColor::rgba(244, 246, 250, 0.94),
        );

        // 7. Twin Floating Smoked-Glass Dock anchored cleanly to selection (hidden while resizing edge)
        if active_rh.is_none() {
            self.draw_inline_dock_gpu(active_r, mon);
            self.draw_inline_toast_gpu(mon);
            self.draw_style_popup_gpu(w, h);
        } else {
            self.buttons.clear();
            self.popup_buttons.clear();
        }

        self.d2d.end_frame();
    }

    fn draw_inline_dock_gpu(&mut self, active_r: RectI, mon: (f32, f32, f32, f32)) {
        let s = self.scale;
        self.buttons.clear();

        let pill_h = 44.0 * s;
        let pill_rad = pill_h * 0.5;
        let pad_in = 5.0 * s;
        let btn_s = pill_h - pad_in * 2.0; // 34px concentric
        let btn_rad = btn_s * 0.5;
        let gap = 3.0 * s;
        let sw_d = 14.0 * s;
        let sw_gap = 6.0 * s;
        let color_pad_r = 10.0 * s;

        let n_tools = ToolKind::ALL.len() as f32;
        let n_colors = self.settings.palette.len() as f32;
        let left_w = pad_in
            + n_tools * btn_s
            + (n_tools - 1.0) * gap
            + 14.0 * s
            + n_colors * sw_d
            + (n_colors - 1.0) * sw_gap
            + color_pad_r;

        let pin_w = 42.0 * s;
        let save_w = 46.0 * s;
        let copy_w = 64.0 * s;
        // Right pill in Inline Mode: Undo · Shield | Pin · Save · Settings · Copy · Close(×)
        let right_w = pad_in * 2.0
            + btn_s * 2.0
            + gap
            + 10.0 * s
            + pin_w
            + save_w
            + btn_s
            + copy_w
            + btn_s
            + 5.0 * gap;

        let dock_gap = 10.0 * s;
        let total_w = left_w + dock_gap + right_w;
        let (ml, mt, mr, mb) = mon;
        let margin = 10.0 * s;
        let rx = active_r.x as f32;
        let ry = active_r.y as f32;
        let rw = active_r.w as f32;
        let rh = active_r.h as f32;

        // Smart Snipaste/Zalo placement: right-aligned under selection -> flip above -> tuck inside bottom
        let start_x = (rx + rw - total_w)
            .clamp(ml + margin, (mr - total_w - margin).max(ml + margin))
            .round();
        let pill_y = if ry + rh + 10.0 * s + pill_h + margin <= mb {
            (ry + rh + 10.0 * s).round()
        } else if ry - 10.0 * s - pill_h >= mt + margin {
            (ry - 10.0 * s - pill_h).round()
        } else {
            (ry + rh - pill_h - 14.0 * s)
                .clamp(mt + margin, (mb - pill_h - margin).max(mt + margin))
                .round()
        };
        let btn_y = pill_y + pad_in;

        if let Some(ref mut inl) = self.inline {
            inl.dock_rect = (start_x, pill_y, total_w, pill_h);
        }

        let accent = self.settings.accent.rgba();
        let tr = self.settings.language.strings();

        // 1. Left Smoked-Glass Pill (8 Tools + 7 Colors)
        self.d2d.fill_rounded_rect(
            start_x - 2.0 * s,
            pill_y + 4.0 * s,
            left_w + 4.0 * s,
            pill_h + 4.0 * s,
            pill_rad + 2.0 * s,
            D2dColor::rgba(0, 0, 0, 0.42),
        );
        self.d2d.fill_rounded_rect(
            start_x,
            pill_y,
            left_w,
            pill_h,
            pill_rad,
            D2dColor::rgba(16, 19, 23, 0.94),
        );
        self.d2d.stroke_rounded_rect(
            start_x + 0.5,
            pill_y + 0.5,
            left_w - 1.0,
            pill_h - 1.0,
            pill_rad,
            D2dColor::rgba(255, 255, 255, 0.16),
            1.0 * s.min(1.4),
        );

        let mut x = start_x + pad_in;
        for tool in ToolKind::ALL {
            let active = self.tool == tool;
            let has_menu = matches!(tool, ToolKind::Arrow | ToolKind::Rect | ToolKind::Cloud);
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            self.buttons.push(HitBtn {
                x,
                y: btn_y,
                w: btn_s,
                h: btn_s,
                action: BtnAction::Tool(tool),
                tooltip: tr.tool_hint(tool),
            });
            if active {
                self.d2d.fill_rounded_rect(
                    x,
                    btn_y,
                    btn_s,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.16),
                );
            } else if hovered {
                self.d2d.fill_rounded_rect(
                    x,
                    btn_y,
                    btn_s,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.08),
                );
            }
            let fg = if active {
                D2dColor::rgba(255, 255, 255, 1.0)
            } else {
                D2dColor::rgba(202, 208, 218, 0.86)
            };
            let icon_y = if has_menu { btn_y - 1.0 * s } else { btn_y };
            self.draw_tool_icon_gpu(tool, x, icon_y, btn_s, fg);
            if has_menu {
                let dot_col = if active {
                    D2dColor::from_shot(accent, 0.96)
                } else {
                    D2dColor::rgba(196, 204, 218, 0.48)
                };
                self.d2d
                    .fill_circle(x + btn_s * 0.5, btn_y + btn_s - 4.0 * s, 1.35 * s, dot_col);
            }
            x += btn_s + gap;
        }

        // Divider
        x += 4.0 * s;
        self.d2d.fill_rounded_rect(
            x,
            btn_y + 7.0 * s,
            1.0,
            btn_s - 14.0 * s,
            0.5,
            D2dColor::rgba(255, 255, 255, 0.13),
        );
        x += 9.0 * s;

        // 7 Customizable Colors
        let sw_cy = pill_y + pill_h * 0.5;
        let palette = self.settings.palette;
        for (i, col) in palette.iter().enumerate() {
            let active = self.color_idx == i;
            let cx = x + sw_d * 0.5;
            self.buttons.push(HitBtn {
                x: x - 2.5 * s,
                y: sw_cy - sw_d * 0.5 - 3.0 * s,
                w: sw_d + 5.0 * s,
                h: sw_d + 6.0 * s,
                action: BtnAction::Color(i),
                tooltip: tr.tip_color,
            });
            self.d2d
                .fill_circle(cx, sw_cy, sw_d * 0.44, D2dColor::from_shot(*col, 1.0));
            if active {
                self.d2d.stroke_circle(
                    cx,
                    sw_cy,
                    sw_d * 0.62,
                    D2dColor::rgba(255, 255, 255, 0.94),
                    1.5 * s,
                );
            } else if col.is_very_dark() {
                self.d2d.stroke_circle(
                    cx,
                    sw_cy,
                    sw_d * 0.47,
                    D2dColor::rgba(255, 255, 255, 0.36),
                    1.0 * s,
                );
            }
            x += sw_d + sw_gap;
        }

        // 2. Right Smoked-Glass Pill
        let rx_start = start_x + left_w + dock_gap;
        self.d2d.fill_rounded_rect(
            rx_start - 2.0 * s,
            pill_y + 4.0 * s,
            right_w + 4.0 * s,
            pill_h + 4.0 * s,
            pill_rad + 2.0 * s,
            D2dColor::rgba(0, 0, 0, 0.42),
        );
        self.d2d.fill_rounded_rect(
            rx_start,
            pill_y,
            right_w,
            pill_h,
            pill_rad,
            D2dColor::rgba(16, 19, 23, 0.94),
        );
        self.d2d.stroke_rounded_rect(
            rx_start + 0.5,
            pill_y + 0.5,
            right_w - 1.0,
            pill_h - 1.0,
            pill_rad,
            D2dColor::rgba(255, 255, 255, 0.16),
            1.0 * s.min(1.4),
        );
        let mut bx = rx_start + pad_in;

        // Undo
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            let enabled = self.doc.can_undo();
            self.buttons.push(HitBtn {
                x: bx,
                y: btn_y,
                w: btn_s,
                h: btn_s,
                action: BtnAction::Undo,
                tooltip: tr.tip_undo,
            });
            if hovered && enabled {
                self.d2d.fill_rounded_rect(
                    bx,
                    btn_y,
                    btn_s,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.10),
                );
            }
            self.d2d.draw_fluent_icon(
                "\u{E7A7}",
                bx,
                btn_y,
                btn_s,
                btn_s,
                14.0 * s,
                if enabled {
                    D2dColor::rgba(232, 236, 242, 0.92)
                } else {
                    D2dColor::rgba(130, 136, 148, 0.40)
                },
            );
            bx += btn_s + gap;
        }

        // 1-Click Auto-Redact Shield
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            let busy = self.busy_task.is_some();
            self.buttons.push(HitBtn {
                x: bx,
                y: btn_y,
                w: btn_s,
                h: btn_s,
                action: BtnAction::AutoRedact,
                tooltip: tr.tip_auto_redact,
            });
            if hovered || busy {
                self.d2d.fill_rounded_rect(
                    bx,
                    btn_y,
                    btn_s,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.11),
                );
            }
            self.d2d.draw_shield_redact_icon(
                bx,
                btn_y - 1.0 * s,
                btn_s,
                if hovered || busy {
                    D2dColor::from_shot(accent, 1.0)
                } else {
                    D2dColor::rgba(222, 228, 238, 0.90)
                },
                s,
            );
            self.d2d.fill_circle(
                bx + btn_s * 0.5,
                btn_y + btn_s - 4.0 * s,
                1.35 * s,
                if hovered || busy {
                    D2dColor::from_shot(accent, 0.96)
                } else {
                    D2dColor::rgba(196, 204, 218, 0.48)
                },
            );
            bx += btn_s + 4.0 * s;
        }

        // Divider
        self.d2d.fill_rounded_rect(
            bx,
            btn_y + 7.0 * s,
            1.0,
            btn_s - 14.0 * s,
            0.5,
            D2dColor::rgba(255, 255, 255, 0.13),
        );
        bx += 6.0 * s;

        // Pin
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            self.buttons.push(HitBtn {
                x: bx,
                y: btn_y,
                w: pin_w,
                h: btn_s,
                action: BtnAction::Pin,
                tooltip: tr.tip_pin,
            });
            if hovered {
                self.d2d.fill_rounded_rect(
                    bx,
                    btn_y,
                    pin_w,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.10),
                );
            }
            self.d2d.draw_text(
                tr.dock_pin,
                bx,
                btn_y,
                pin_w,
                btn_s,
                12.5 * s,
                500,
                TextAlign::Center,
                D2dColor::rgba(228, 232, 240, 0.92),
            );
            bx += pin_w + gap;
        }

        // Save
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            self.buttons.push(HitBtn {
                x: bx,
                y: btn_y,
                w: save_w,
                h: btn_s,
                action: BtnAction::Save,
                tooltip: tr.tip_save,
            });
            if hovered {
                self.d2d.fill_rounded_rect(
                    bx,
                    btn_y,
                    save_w,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.10),
                );
            }
            self.d2d.draw_text(
                tr.dock_save,
                bx,
                btn_y,
                save_w,
                btn_s,
                12.5 * s,
                500,
                TextAlign::Center,
                D2dColor::rgba(228, 232, 240, 0.92),
            );
            bx += save_w + gap;
        }

        // Settings gear
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            self.buttons.push(HitBtn {
                x: bx,
                y: btn_y,
                w: btn_s,
                h: btn_s,
                action: BtnAction::OpenSettings,
                tooltip: tr.tip_settings,
            });
            if hovered {
                self.d2d.fill_rounded_rect(
                    bx,
                    btn_y,
                    btn_s,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.11),
                );
            }
            self.d2d.draw_fluent_icon(
                "\u{E713}",
                bx,
                btn_y,
                btn_s,
                btn_s,
                14.5 * s,
                if hovered {
                    D2dColor::from_shot(accent, 1.0)
                } else {
                    D2dColor::rgba(214, 220, 230, 0.90)
                },
            );
            bx += btn_s + gap;
        }

        // Copy CTA pill
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            self.buttons.push(HitBtn {
                x: bx,
                y: btn_y,
                w: copy_w,
                h: btn_s,
                action: BtnAction::Copy,
                tooltip: tr.tip_copy,
            });
            self.d2d.fill_rounded_rect(
                bx,
                btn_y,
                copy_w,
                btn_s,
                btn_rad,
                D2dColor::from_shot(accent, if hovered { 0.88 } else { 1.0 }),
            );
            let on_accent = if accent.is_bright() {
                D2dColor::rgba(14, 16, 20, 1.0)
            } else {
                D2dColor::rgba(255, 255, 255, 1.0)
            };
            self.d2d.draw_text(
                tr.dock_copy,
                bx,
                btn_y,
                copy_w,
                btn_s,
                12.5 * s,
                600,
                TextAlign::Center,
                on_accent,
            );
            bx += copy_w + gap;
        }

        // Cancel / Close × button (familiar Zalo/Snipaste quick-dismiss right on the pill)
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            self.buttons.push(HitBtn {
                x: bx,
                y: btn_y,
                w: btn_s,
                h: btn_s,
                action: BtnAction::WinClose,
                tooltip: tr.tip_win_close,
            });
            if hovered {
                self.d2d.fill_rounded_rect(
                    bx,
                    btn_y,
                    btn_s,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(232, 68, 60, 0.88),
                );
            }
            self.d2d.draw_fluent_icon(
                "\u{E8BB}",
                bx,
                btn_y,
                btn_s,
                btn_s,
                11.0 * s,
                if hovered {
                    D2dColor::rgba(255, 255, 255, 1.0)
                } else {
                    D2dColor::rgba(196, 202, 212, 0.84)
                },
            );
        }
    }

    fn draw_inline_toast_gpu(&mut self, mon: (f32, f32, f32, f32)) {
        let Some(ref inl) = self.inline else {
            return;
        };
        let tr = self.settings.language.strings();
        let pen_smooth_live = self.drawing && self.tool == ToolKind::Pen && self.pen_smoothed;
        let msg = if let Some(ref ts) = self.typing {
            Some(format!("{}px  ·  {}", ts.font_px, tr.hud_typing_hint))
        } else if let Some(busy) = self.busy_task {
            Some(busy.to_string())
        } else if pen_smooth_live {
            Some(tr.hud_pen_smooth.to_string())
        } else {
            self.status_msg.clone()
        };
        let Some(text) = msg else {
            return;
        };
        let s = self.scale;
        let (dx, dy, dw, dh) = inl.dock_rect;
        let (ml, mt, mr, mb) = mon;
        let tw = ((text.chars().count() as f32 * 6.8 + 26.0) * s).clamp(130.0 * s, 460.0 * s);
        let th = 26.0 * s;
        let tx =
            (dx + (dw - tw) * 0.5).clamp(ml + 10.0 * s, (mr - tw - 10.0 * s).max(ml + 10.0 * s));
        let ty = if dy + dh + 8.0 * s + th <= mb - 8.0 * s && self.popup.is_none() {
            dy + dh + 8.0 * s
        } else {
            (dy - th - 8.0 * s).max(mt + 8.0 * s)
        };
        self.d2d
            .fill_rounded_rect(tx, ty, tw, th, th * 0.5, D2dColor::rgba(14, 17, 21, 0.92));
        self.d2d.stroke_rounded_rect(
            tx + 0.5,
            ty + 0.5,
            tw - 1.0,
            th - 1.0,
            th * 0.5,
            D2dColor::from_shot(self.settings.accent.rgba(), 0.72),
            1.0,
        );
        self.d2d.draw_text(
            &text,
            tx + 10.0 * s,
            ty,
            tw - 20.0 * s,
            th,
            11.2 * s,
            500,
            TextAlign::Center,
            D2dColor::rgba(244, 246, 250, 0.96),
        );
    }

    fn draw_live_crop_gpu(&mut self) {
        let s = self.scale;
        let (cx, cy, cw, ch) = self.canvas_rect;
        let p0 = self.source_to_window(self.drag_start);
        let p1 = self.source_to_window(self.drag_cur);
        let rx = p0.x.min(p1.x).clamp(cx, cx + cw);
        let ry = p0.y.min(p1.y).clamp(cy, cy + ch);
        let rx2 = p0.x.max(p1.x).clamp(cx, cx + cw);
        let ry2 = p0.y.max(p1.y).clamp(cy, cy + ch);
        let rw = (rx2 - rx).max(0.0);
        let rh = (ry2 - ry).max(0.0);

        let veil = D2dColor::rgba(0, 0, 0, 0.58);
        if ry > cy {
            self.d2d.fill_rounded_rect(cx, cy, cw, ry - cy, 0.0, veil);
        }
        if ry2 < cy + ch {
            self.d2d
                .fill_rounded_rect(cx, ry2, cw, (cy + ch) - ry2, 0.0, veil);
        }
        if rx > cx && rh > 0.0 {
            self.d2d.fill_rounded_rect(cx, ry, rx - cx, rh, 0.0, veil);
        }
        if rx2 < cx + cw && rh > 0.0 {
            self.d2d
                .fill_rounded_rect(rx2, ry, (cx + cw) - rx2, rh, 0.0, veil);
        }

        if rw < 2.0 || rh < 2.0 {
            return;
        }
        let accent = self.settings.accent.rgba();
        let ac = D2dColor::from_shot(accent, 1.0);
        self.d2d
            .stroke_rounded_rect(rx, ry, rw, rh, 2.0, ac, 1.6 * s);

        let tick = (12.0 * s).min(rw * 0.35).min(rh * 0.35);
        let tw = 3.0 * s;
        for (px, py, dx, dy) in [
            (rx, ry, 1.0, 1.0),
            (rx2, ry, -1.0, 1.0),
            (rx, ry2, 1.0, -1.0),
            (rx2, ry2, -1.0, -1.0),
        ] {
            self.d2d
                .draw_line(PointF::new(px, py), PointF::new(px + dx * tick, py), ac, tw);
            self.d2d
                .draw_line(PointF::new(px, py), PointF::new(px, py + dy * tick), ac, tw);
        }

        let r = RectI::from_points(
            self.drag_start.x as i32,
            self.drag_start.y as i32,
            self.drag_cur.x as i32,
            self.drag_cur.y as i32,
        );
        let badge = format!("{} × {} px", r.w, r.h);
        let bw = 88.0 * s;
        let bh = 22.0 * s;
        let bx = rx.clamp(cx, (cx + cw - bw).max(cx));
        let by = if ry >= cy + bh + 6.0 * s {
            ry - bh - 6.0 * s
        } else {
            ry + 6.0 * s
        };
        self.d2d
            .fill_rounded_rect(bx, by, bw, bh, 6.0 * s, D2dColor::rgba(14, 17, 20, 0.88));
        self.d2d.stroke_rounded_rect(
            bx + 0.5,
            by + 0.5,
            bw - 1.0,
            bh - 1.0,
            6.0 * s,
            D2dColor::from_shot(accent, 0.85),
            1.0,
        );
        self.d2d.draw_text(
            &badge,
            bx,
            by,
            bw,
            bh,
            11.0 * s,
            600,
            TextAlign::Center,
            D2dColor::rgba(245, 247, 250, 0.96),
        );
    }

    fn draw_live_drag_gpu(&self) {
        let p0 = self.source_to_window(self.drag_start);
        let p1 = self.source_to_window(self.drag_cur);
        let col = self.current_color();
        let thick = (self.base_stroke_px() * self.canvas_ratio).clamp(2.2, 11.0);

        match self.tool {
            ToolKind::Arrow => {
                let ctrl = if self.settings.arrow_style == ArrowStyle::Curved {
                    Some(default_arrow_ctrl(p0, p1))
                } else {
                    None
                };
                self.d2d.draw_live_arrow(
                    p0,
                    p1,
                    ctrl,
                    col,
                    thick,
                    self.settings.arrow_style,
                    self.settings.annotation_shadow,
                );
            }
            ToolKind::Rect => {
                let x = p0.x.min(p1.x);
                let y = p0.y.min(p1.y);
                let w = (p1.x - p0.x).abs();
                let h = (p1.y - p0.y).abs();
                let rad = 10.0 * self.canvas_ratio;
                self.d2d.draw_live_shape(
                    x,
                    y,
                    w,
                    h,
                    rad,
                    col,
                    (thick * 0.78).max(2.4),
                    self.settings.shape_style,
                    self.settings.annotation_shadow,
                );
            }
            ToolKind::Cloud => {
                let arc_w = (self.settings.cloud_arc.arc_px() * self.canvas_ratio).max(12.0);
                if self.settings.cloud_mode == CloudMode::Freehand {
                    let wpts: Vec<PointF> = self
                        .pen_points
                        .iter()
                        .map(|&p| self.source_to_window(p))
                        .collect();
                    self.d2d.draw_live_freehand_cloud(
                        &wpts,
                        arc_w,
                        col,
                        (thick * 0.78).max(2.4),
                        self.settings.annotation_shadow,
                        false,
                    );
                } else {
                    let x = p0.x.min(p1.x);
                    let y = p0.y.min(p1.y);
                    let w = (p1.x - p0.x).abs();
                    let h = (p1.y - p0.y).abs();
                    self.d2d.draw_live_cloud(
                        x,
                        y,
                        w,
                        h,
                        arc_w,
                        col,
                        (thick * 0.78).max(2.4),
                        self.settings.annotation_shadow,
                    );
                }
            }
            ToolKind::Highlight => {
                let x = p0.x.min(p1.x);
                let y = p0.y.min(p1.y);
                let w = (p1.x - p0.x).abs();
                let h = (p1.y - p0.y).abs();
                self.d2d
                    .fill_rounded_rect(x, y, w, h, 6.0, D2dColor::from_shot(col, 0.44));
                self.d2d
                    .stroke_rounded_rect(x, y, w, h, 6.0, D2dColor::from_shot(col, 0.78), 1.4);
            }
            ToolKind::Blur => {
                let x = p0.x.min(p1.x);
                let y = p0.y.min(p1.y);
                let w = (p1.x - p0.x).abs();
                let h = (p1.y - p0.y).abs();
                let accent = self.settings.accent.rgba();
                self.d2d
                    .fill_rounded_rect(x, y, w, h, 5.0, D2dColor::rgba(16, 18, 24, 0.72));
                self.d2d.stroke_rounded_rect(
                    x,
                    y,
                    w,
                    h,
                    5.0,
                    D2dColor::from_shot(accent, 0.85),
                    1.5,
                );
            }
            ToolKind::Pen => {
                let wpts: Vec<PointF> = self
                    .pen_points
                    .iter()
                    .map(|&p| self.source_to_window(p))
                    .collect();
                if self.pen_smoothed && wpts.len() >= 3 {
                    let smoothed = smooth_polyline(&wpts, 2);
                    self.d2d
                        .draw_live_pen(&smoothed, col, (thick * 0.88).max(2.6));
                } else {
                    self.d2d.draw_live_pen(&wpts, col, (thick * 0.88).max(2.6));
                }
            }
            ToolKind::Step | ToolKind::Text => {}
        }
    }

    fn draw_live_typing_gpu(&self) {
        let Some(ref ts) = self.typing else {
            return;
        };
        let preview = if ts.text.is_empty() {
            "Type note... |".to_string()
        } else {
            format!("{}|", ts.text)
        };
        let (pw, ph, rgba) = render_text_pill_rgba(&preview, ts.color, ts.font_px, ts.style);
        let wp = self.source_to_window(ts.pos);
        let dw = pw as f32 * self.canvas_ratio;
        let dh = ph as f32 * self.canvas_ratio;
        let rad = ((ts.font_px as f32) * 0.42).clamp(8.0, 14.0) * self.canvas_ratio;

        let accent = self.settings.accent.rgba();
        match ts.style {
            TextNoteStyle::Glass => {
                self.d2d.fill_rounded_rect(
                    wp.x,
                    wp.y,
                    dw,
                    dh,
                    rad,
                    D2dColor::rgba(18, 21, 28, 0.66),
                );
                self.d2d.stroke_rounded_rect(
                    wp.x,
                    wp.y,
                    dw,
                    dh,
                    rad,
                    D2dColor::from_shot(accent, 0.80),
                    1.4,
                );
                let bar_w = (dh * 0.09).clamp(3.0, 5.0);
                let bar_m = (dh * 0.22).clamp(5.0, 10.0);
                self.d2d.fill_rounded_rect(
                    wp.x + bar_w * 1.3,
                    wp.y + bar_m,
                    bar_w,
                    (dh - bar_m * 2.0).max(6.0),
                    bar_w * 0.5,
                    D2dColor::from_shot(ts.color, 1.0),
                );
            }
            TextNoteStyle::Solid => {
                self.d2d.fill_rounded_rect(
                    wp.x,
                    wp.y,
                    dw,
                    dh,
                    rad,
                    D2dColor::rgba(18, 20, 25, 0.96),
                );
                self.d2d.stroke_rounded_rect(
                    wp.x,
                    wp.y,
                    dw,
                    dh,
                    rad,
                    D2dColor::from_shot(accent, 0.80),
                    1.4,
                );
            }
            TextNoteStyle::Plain => {
                self.d2d.stroke_rounded_rect(
                    wp.x,
                    wp.y,
                    dw,
                    dh,
                    6.0,
                    D2dColor::rgba(255, 255, 255, 0.35),
                    1.0,
                );
            }
        }
        self.d2d
            .draw_rgba_overlay(wp.x, wp.y, dw, dh, pw, ph, &rgba);
    }

    fn draw_selection_handles_gpu(&mut self) {
        let Some(idx) = self.selected_idx else {
            return;
        };
        let Some(ann) = self.doc.annotations.get(idx).cloned() else {
            return;
        };
        let s = self.scale;
        let accent = self.settings.accent.rgba();

        // Subtle bounding guide for Text / Step / Pen / CloudFreehand
        if matches!(
            ann,
            Annotation::Text { .. }
                | Annotation::Step { .. }
                | Annotation::Pen { .. }
                | Annotation::CloudFreehand { .. }
        ) {
            let (bx, by, bw, bh) = ann.bounds();
            let p0 = self.source_to_window(PointF::new(bx, by));
            let p1 = self.source_to_window(PointF::new(bx + bw, by + bh));
            let pad = 5.0 * s;
            self.d2d.stroke_rounded_rect(
                p0.x - pad,
                p0.y - pad,
                (p1.x - p0.x) + pad * 2.0,
                (p1.y - p0.y) + pad * 2.0,
                9.0 * s,
                D2dColor::from_shot(accent, 0.68),
                1.3 * s,
            );
        }

        // Draw every interactive control handle (Arrow endpoints + bend midpoint, Rect corners, Delete ×)
        for (kind, src_pt) in ann.handles() {
            let wp = self.source_to_window(src_pt);
            let hovered = self.hover_handle == Some(kind) || self.active_handle == Some(kind);
            if kind == HandleKind::DeleteBtn {
                let r = (if hovered { 9.5 } else { 8.5 }) * s;
                self.d2d
                    .fill_circle(wp.x, wp.y, r, D2dColor::rgba(235, 68, 56, 0.96));
                self.d2d
                    .stroke_circle(wp.x, wp.y, r, D2dColor::rgba(14, 16, 20, 0.9), 1.4 * s);
                self.d2d.draw_fluent_icon(
                    "\u{E8BB}",
                    wp.x - r,
                    wp.y - r,
                    r * 2.0,
                    r * 2.0,
                    8.0 * s,
                    D2dColor::rgba(255, 255, 255, 0.98),
                );
            } else {
                let mid_accent = if kind == HandleKind::ArrowMid {
                    Some(accent)
                } else {
                    None
                };
                self.d2d.draw_handle(wp.x, wp.y, s, mid_accent, hovered);
            }
        }
    }

    fn draw_top_chrome_gpu(&mut self, w: f32) {
        let s = self.scale;
        self.buttons.clear();

        let pill_h = 44.0 * s;
        let pill_rad = pill_h * 0.5;
        let pill_y = ((self.top_band_h - pill_h) * 0.5).max(8.0 * s);
        let pad_in = 5.0 * s;
        let btn_s = pill_h - pad_in * 2.0; // 34px -> concentric radius 17 + 5 = 22 (matches pill_rad!)
        let btn_rad = btn_s * 0.5;
        let btn_y = pill_y + pad_in;
        let gap = 3.0 * s;
        let sw_d = 14.0 * s;
        let sw_gap = 6.0 * s;
        let color_pad_r = 10.0 * s;

        // Left Brand Mark (distinct precision viewfinder icon + "Shot" — completely separate from Dahodo `d.`)
        let brand_x = 16.0 * s;
        let brand_y = pill_y + (pill_h - 22.0 * s) * 0.5;
        let accent = self.settings.accent.rgba();
        self.d2d
            .draw_mini_viewfinder_logo(brand_x, brand_y, 22.0 * s, accent);
        self.d2d.draw_text(
            "Shot",
            brand_x + 28.0 * s,
            pill_y,
            56.0 * s,
            pill_h,
            13.5 * s,
            600,
            TextAlign::Left,
            D2dColor::rgba(244, 246, 250, 0.90),
        );

        // Twin Floating Full-Capsule Smooth Glass Pills centered in top bar
        let n_tools = ToolKind::ALL.len() as f32;
        let n_colors = self.settings.palette.len() as f32;
        let left_w = pad_in
            + n_tools * btn_s
            + (n_tools - 1.0) * gap
            + 14.0 * s
            + n_colors * sw_d
            + (n_colors - 1.0) * sw_gap
            + color_pad_r;

        let pin_w = 42.0 * s;
        let save_w = 46.0 * s;
        let copy_w = 64.0 * s;
        let right_w = pad_in * 2.0
            + btn_s * 3.0
            + gap * 2.0
            + 10.0 * s
            + pin_w
            + save_w
            + btn_s
            + copy_w
            + 4.0 * gap;

        let dock_gap = 10.0 * s;
        let total_w = left_w + dock_gap + right_w;
        let start_x = ((w - total_w) * 0.5).max(96.0 * s);

        // 1. Left Full-Capsule Glass Pill (8 Tools + 7 Customizable Color Dots)
        self.d2d
            .draw_glass_surface(start_x, pill_y, left_w, pill_h, pill_rad, s);
        let mut x = start_x + pad_in;

        let tr_bar = self.settings.language.strings();
        for tool in ToolKind::ALL {
            let active = !self.crop_mode && self.tool == tool;
            let has_menu = matches!(tool, ToolKind::Arrow | ToolKind::Rect | ToolKind::Cloud);
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            self.buttons.push(HitBtn {
                x,
                y: btn_y,
                w: btn_s,
                h: btn_s,
                action: BtnAction::Tool(tool),
                tooltip: tr_bar.tool_hint(tool),
            });
            if active {
                self.d2d.fill_rounded_rect(
                    x,
                    btn_y,
                    btn_s,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.16),
                );
            } else if hovered {
                self.d2d.fill_rounded_rect(
                    x,
                    btn_y,
                    btn_s,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.08),
                );
            }
            let fg = if active {
                D2dColor::rgba(255, 255, 255, 1.0)
            } else {
                D2dColor::rgba(202, 208, 218, 0.86)
            };
            // Subtle -1px optical lift on tools with a bottom sub-menu micro-dot so the dot sits cleanly inside the circle
            let icon_y = if has_menu { btn_y - 1.0 * s } else { btn_y };
            self.draw_tool_icon_gpu(tool, x, icon_y, btn_s, fg);
            if has_menu {
                let dot_col = if active {
                    D2dColor::from_shot(accent, 0.96)
                } else {
                    D2dColor::rgba(196, 204, 218, 0.48)
                };
                self.d2d
                    .fill_circle(x + btn_s * 0.5, btn_y + btn_s - 4.0 * s, 1.35 * s, dot_col);
            }
            x += btn_s + gap;
        }

        // Hairline vertical divider
        x += 4.0 * s;
        self.d2d.fill_rounded_rect(
            x,
            btn_y + 7.0 * s,
            1.0,
            btn_s - 14.0 * s,
            0.5,
            D2dColor::rgba(255, 255, 255, 0.13),
        );
        x += 9.0 * s;

        // 7 Customizable Color Dots (right-click any dot to pick custom 16.7M color!)
        let sw_cy = pill_y + pill_h * 0.5;
        let palette = self.settings.palette;
        for (i, col) in palette.iter().enumerate() {
            let active = self.color_idx == i;
            let cx = x + sw_d * 0.5;
            self.buttons.push(HitBtn {
                x: x - 2.5 * s,
                y: sw_cy - sw_d * 0.5 - 3.0 * s,
                w: sw_d + 5.0 * s,
                h: sw_d + 6.0 * s,
                action: BtnAction::Color(i),
                tooltip: tr_bar.tip_color,
            });
            self.d2d
                .fill_circle(cx, sw_cy, sw_d * 0.44, D2dColor::from_shot(*col, 1.0));
            if active {
                self.d2d.stroke_circle(
                    cx,
                    sw_cy,
                    sw_d * 0.62,
                    D2dColor::rgba(255, 255, 255, 0.94),
                    1.5 * s,
                );
            } else if col.is_very_dark() {
                self.d2d.stroke_circle(
                    cx,
                    sw_cy,
                    sw_d * 0.47,
                    D2dColor::rgba(255, 255, 255, 0.36),
                    1.0 * s,
                );
            }
            x += sw_d + sw_gap;
        }

        // 2. Right Full-Capsule Glass Pill (Undo | Pin | Save | Settings | Copy)
        let rx_start = start_x + left_w + dock_gap;
        self.d2d
            .draw_glass_surface(rx_start, pill_y, right_w, pill_h, pill_rad, s);
        let mut rx = rx_start + pad_in;

        // Undo
        let tr_u = self.settings.language.strings();
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            let enabled = self.doc.can_undo();
            self.buttons.push(HitBtn {
                x: rx,
                y: btn_y,
                w: btn_s,
                h: btn_s,
                action: BtnAction::Undo,
                tooltip: tr_u.tip_undo,
            });
            if hovered && enabled {
                self.d2d.fill_rounded_rect(
                    rx,
                    btn_y,
                    btn_s,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.10),
                );
            }
            self.d2d.draw_fluent_icon(
                "\u{E7A7}",
                rx,
                btn_y,
                btn_s,
                btn_s,
                14.0 * s,
                if enabled {
                    D2dColor::rgba(232, 236, 242, 0.92)
                } else {
                    D2dColor::rgba(130, 136, 148, 0.40)
                },
            );
            rx += btn_s + gap;
        }

        // Crop [K]
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            let active = self.crop_mode;
            self.buttons.push(HitBtn {
                x: rx,
                y: btn_y,
                w: btn_s,
                h: btn_s,
                action: BtnAction::ToggleCrop,
                tooltip: tr_u.tip_crop,
            });
            if active {
                self.d2d.fill_rounded_rect(
                    rx,
                    btn_y,
                    btn_s,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.08),
                );
                self.d2d.stroke_rounded_rect(
                    rx + 0.5,
                    btn_y + 0.5,
                    btn_s - 1.0,
                    btn_s - 1.0,
                    btn_rad,
                    D2dColor::from_shot(accent, 0.92),
                    1.2,
                );
            } else if hovered {
                self.d2d.fill_rounded_rect(
                    rx,
                    btn_y,
                    btn_s,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.10),
                );
            }
            self.d2d.draw_fluent_icon(
                "\u{E7A8}",
                rx,
                btn_y,
                btn_s,
                btn_s,
                14.0 * s,
                if active {
                    D2dColor::from_shot(accent, 1.0)
                } else {
                    D2dColor::rgba(222, 228, 238, 0.90)
                },
            );
            rx += btn_s + gap;
        }

        // 1-Click Auto-Redact Shield (left-click runs offline Auto-Redact immediately; right-click opens 2-icon Privacy/OCR capsule)
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            let busy = self.busy_task.is_some();
            self.buttons.push(HitBtn {
                x: rx,
                y: btn_y,
                w: btn_s,
                h: btn_s,
                action: BtnAction::AutoRedact,
                tooltip: tr_u.tip_auto_redact,
            });
            if hovered || busy {
                self.d2d.fill_rounded_rect(
                    rx,
                    btn_y,
                    btn_s,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.11),
                );
            }
            self.d2d.draw_shield_redact_icon(
                rx,
                btn_y - 1.0 * s,
                btn_s,
                if hovered || busy {
                    D2dColor::from_shot(accent, 1.0)
                } else {
                    D2dColor::rgba(222, 228, 238, 0.90)
                },
                s,
            );
            self.d2d.fill_circle(
                rx + btn_s * 0.5,
                btn_y + btn_s - 4.0 * s,
                1.35 * s,
                if hovered || busy {
                    D2dColor::from_shot(accent, 0.96)
                } else {
                    D2dColor::rgba(196, 204, 218, 0.48)
                },
            );
            rx += btn_s + 4.0 * s;
        }

        // Divider
        self.d2d.fill_rounded_rect(
            rx,
            btn_y + 7.0 * s,
            1.0,
            btn_s - 14.0 * s,
            0.5,
            D2dColor::rgba(255, 255, 255, 0.13),
        );
        rx += 6.0 * s;

        // Pin
        let tr = self.settings.language.strings();
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            self.buttons.push(HitBtn {
                x: rx,
                y: btn_y,
                w: pin_w,
                h: btn_s,
                action: BtnAction::Pin,
                tooltip: tr.tip_pin,
            });
            if hovered {
                self.d2d.fill_rounded_rect(
                    rx,
                    btn_y,
                    pin_w,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.10),
                );
            }
            self.d2d.draw_text(
                tr.dock_pin,
                rx,
                btn_y,
                pin_w,
                btn_s,
                12.5 * s,
                500,
                TextAlign::Center,
                D2dColor::rgba(228, 232, 240, 0.92),
            );
            rx += pin_w + gap;
        }

        // Save (left-click quick save, right-click or Ctrl+Shift+S -> Save As...)
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            self.buttons.push(HitBtn {
                x: rx,
                y: btn_y,
                w: save_w,
                h: btn_s,
                action: BtnAction::Save,
                tooltip: tr.tip_save,
            });
            if hovered {
                self.d2d.fill_rounded_rect(
                    rx,
                    btn_y,
                    save_w,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.10),
                );
            }
            self.d2d.draw_text(
                tr.dock_save,
                rx,
                btn_y,
                save_w,
                btn_s,
                12.5 * s,
                500,
                TextAlign::Center,
                D2dColor::rgba(228, 232, 240, 0.92),
            );
            rx += save_w + gap;
        }

        // Settings gear (opens dedicated 2-column Smooth Glass Settings window!)
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            self.buttons.push(HitBtn {
                x: rx,
                y: btn_y,
                w: btn_s,
                h: btn_s,
                action: BtnAction::OpenSettings,
                tooltip: tr.tip_settings,
            });
            if hovered {
                self.d2d.fill_rounded_rect(
                    rx,
                    btn_y,
                    btn_s,
                    btn_s,
                    btn_rad,
                    D2dColor::rgba(255, 255, 255, 0.11),
                );
            }
            self.d2d.draw_fluent_icon(
                "\u{E713}",
                rx,
                btn_y,
                btn_s,
                btn_s,
                14.5 * s,
                if hovered {
                    D2dColor::from_shot(accent, 1.0)
                } else {
                    D2dColor::rgba(214, 220, 230, 0.90)
                },
            );
            rx += btn_s + gap;
        }

        // Copy primary full-capsule CTA pill (iOS Copy & Discard by default, tinted by live Accent!)
        {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            self.buttons.push(HitBtn {
                x: rx,
                y: btn_y,
                w: copy_w,
                h: btn_s,
                action: BtnAction::Copy,
                tooltip: tr.tip_copy,
            });
            self.d2d.fill_rounded_rect(
                rx,
                btn_y,
                copy_w,
                btn_s,
                btn_rad,
                D2dColor::from_shot(accent, if hovered { 0.88 } else { 1.0 }),
            );
            let on_accent = if accent.is_bright() {
                D2dColor::rgba(14, 16, 20, 1.0)
            } else {
                D2dColor::rgba(255, 255, 255, 1.0)
            };
            self.d2d.draw_text(
                tr.dock_copy,
                rx,
                btn_y,
                copy_w,
                btn_s,
                12.5 * s,
                600,
                TextAlign::Center,
                on_accent,
            );
        }

        // 3. Frameless Window Controls on far right (Minimize, Maximize, Close)
        let wc_w = 34.0 * s;
        let wc_h = 28.0 * s;
        let wc_y = pill_y + (pill_h - wc_h) * 0.5;
        let mut wx = w - 12.0 * s - wc_w * 3.0;
        for (glyph, act, is_close, tip) in [
            ("\u{E921}", BtnAction::WinMin, false, tr.tip_win_min),
            ("\u{E922}", BtnAction::WinMax, false, tr.tip_win_max),
            ("\u{E8BB}", BtnAction::WinClose, true, tr.tip_win_close),
        ] {
            let idx = self.buttons.len();
            let hovered = self.hover_btn == Some(idx);
            self.buttons.push(HitBtn {
                x: wx,
                y: wc_y,
                w: wc_w,
                h: wc_h,
                action: act,
                tooltip: tip,
            });
            if hovered {
                self.d2d.fill_rounded_rect(
                    wx,
                    wc_y,
                    wc_w,
                    wc_h,
                    7.0 * s,
                    if is_close {
                        D2dColor::rgba(232, 62, 56, 0.88)
                    } else {
                        D2dColor::rgba(255, 255, 255, 0.11)
                    },
                );
            }
            self.d2d.draw_fluent_icon(
                glyph,
                wx,
                wc_y,
                wc_w,
                wc_h,
                10.5 * s,
                if hovered && is_close {
                    D2dColor::rgba(255, 255, 255, 1.0)
                } else {
                    D2dColor::rgba(194, 200, 210, 0.85)
                },
            );
            wx += wc_w;
        }
    }

    /// On-demand Smooth icon-only floating glass capsules (concentric `5 + 17 = 22` pill geometry, zero text clutter!).
    fn draw_style_popup_gpu(&mut self, w: f32, h: f32) {
        self.popup_buttons.clear();
        let Some(pop) = self.popup else {
            self.popup_rect = (0.0, 0.0, 0.0, 0.0);
            self.hover_popup_btn = None;
            return;
        };
        let s = self.scale;
        let accent = self.settings.accent.rgba();
        let tr = self.settings.language.strings();
        let pad = 5.0 * s;
        let gap = 3.0 * s;
        let tw = 36.0 * s;
        let th = 34.0 * s;
        let tile_rad = th * 0.5;
        let ph = th + pad * 2.0; // 44px matching dock capsule height!
        let rad = ph * 0.5;

        let pw = match pop.kind {
            PopupKind::Arrow => pad * 2.0 + tw * 6.0 + gap * 5.0,
            PopupKind::Shape => pad * 2.0 + tw * 4.0 + gap * 3.0,
            PopupKind::Cloud => pad * 2.0 + tw * 5.0 + gap * 3.0 + 13.0 * s,
            PopupKind::Privacy => pad * 2.0 + tw * 2.0 + gap,
        };

        let (min_x, max_x, min_y, max_y, py) = if let Some(ref inl) = self.inline {
            let (ml, mt, mr, mb) = inl.mon_bounds;
            let min_x = ml + 10.0 * s;
            let max_x = (mr - pw - 10.0 * s).max(min_x);
            let min_y = mt + 8.0 * s;
            let max_y = (mb - ph - 8.0 * s).max(min_y);
            let (_, dy, _, _) = inl.dock_rect;
            let desired_y = if pop.anchor_y + ph <= mb - 8.0 * s {
                pop.anchor_y
            } else {
                dy - ph - 8.0 * s
            };
            (
                min_x,
                max_x,
                min_y,
                max_y,
                desired_y.clamp(min_y, max_y).round(),
            )
        } else {
            let min_x = 12.0 * s;
            let max_x = (w - pw - 12.0 * s).max(min_x);
            let min_y = self.top_band_h;
            let max_y = (h - self.status_h - ph - 12.0 * s).max(min_y);
            (
                min_x,
                max_x,
                min_y,
                max_y,
                pop.anchor_y.clamp(min_y, max_y).round(),
            )
        };
        let _ = (min_y, max_y);
        let px = (pop.anchor_x - pw * 0.5).clamp(min_x, max_x).round();
        self.popup_rect = (px, py, pw, ph);

        // Smooth Smoked Obsidian elevated full-capsule pill
        self.d2d.fill_rounded_rect(
            px - 2.0 * s,
            py + 4.0 * s,
            pw + 4.0 * s,
            ph + 4.0 * s,
            rad + 2.0 * s,
            D2dColor::rgba(0, 0, 0, 0.44),
        );
        self.d2d
            .fill_rounded_rect(px, py, pw, ph, rad, D2dColor::rgba(16, 19, 23, 0.95));
        self.d2d.stroke_rounded_rect(
            px + 0.5,
            py + 0.5,
            pw - 1.0,
            ph - 1.0,
            rad,
            D2dColor::rgba(255, 255, 255, 0.16),
            1.0 * s.min(1.4),
        );

        let ty = py + pad;
        let draw_tile_bg = |d2d: &D2dRenderer, tx: f32, active: bool, hovered: bool| {
            if active {
                d2d.fill_rounded_rect(
                    tx,
                    ty,
                    tw,
                    th,
                    tile_rad,
                    D2dColor::rgba(255, 255, 255, 0.07),
                );
                d2d.stroke_rounded_rect(
                    tx + 0.6,
                    ty + 0.6,
                    tw - 1.2,
                    th - 1.2,
                    tile_rad,
                    D2dColor::from_shot(accent, 0.92),
                    1.2,
                );
            } else if hovered {
                d2d.fill_rounded_rect(
                    tx,
                    ty,
                    tw,
                    th,
                    tile_rad,
                    D2dColor::rgba(255, 255, 255, 0.11),
                );
            }
        };

        match pop.kind {
            PopupKind::Arrow => {
                let cur_style = self
                    .selected_idx
                    .and_then(|i| self.doc.annotations.get(i))
                    .and_then(|a| match a {
                        Annotation::Arrow { style, .. } => Some(*style),
                        _ => None,
                    })
                    .unwrap_or(self.settings.arrow_style);
                let mut tx = px + pad;
                for style in ArrowStyle::ALL {
                    let active = cur_style == style;
                    let bidx = self.popup_buttons.len();
                    let hovered = self.hover_popup_btn == Some(bidx);
                    self.popup_buttons.push(HitBtn {
                        x: tx,
                        y: ty,
                        w: tw,
                        h: th,
                        action: BtnAction::SetArrowStyle(style),
                        tooltip: tr.arrow_label(style),
                    });
                    draw_tile_bg(&self.d2d, tx, active, hovered);
                    let fg = if active {
                        D2dColor::from_shot(accent, 1.0)
                    } else {
                        D2dColor::rgba(224, 230, 240, 0.92)
                    };
                    self.d2d.draw_arrow_style_glyph(
                        style,
                        tx + 2.0 * s,
                        ty + 2.0 * s,
                        tw - 4.0 * s,
                        th - 4.0 * s,
                        fg,
                        s,
                    );
                    tx += tw + gap;
                }
            }
            PopupKind::Shape => {
                let cur_style = self
                    .selected_idx
                    .and_then(|i| self.doc.annotations.get(i))
                    .and_then(|a| match a {
                        Annotation::Rect { style, .. } => Some(*style),
                        _ => None,
                    })
                    .unwrap_or(self.settings.shape_style);
                let mut tx = px + pad;
                for style in ShapeStyle::ALL {
                    let active = cur_style == style;
                    let bidx = self.popup_buttons.len();
                    let hovered = self.hover_popup_btn == Some(bidx);
                    self.popup_buttons.push(HitBtn {
                        x: tx,
                        y: ty,
                        w: tw,
                        h: th,
                        action: BtnAction::SetShapeStyle(style),
                        tooltip: tr.shape_label(style),
                    });
                    draw_tile_bg(&self.d2d, tx, active, hovered);
                    let fg = if active {
                        D2dColor::from_shot(accent, 1.0)
                    } else {
                        D2dColor::rgba(224, 230, 240, 0.92)
                    };
                    self.d2d.draw_shape_style_glyph(
                        style,
                        tx + 2.0 * s,
                        ty + 2.0 * s,
                        tw - 4.0 * s,
                        th - 4.0 * s,
                        fg,
                        s,
                    );
                    tx += tw + gap;
                }
            }
            PopupKind::Cloud => {
                let cur_arc = self
                    .selected_idx
                    .and_then(|i| self.doc.annotations.get(i))
                    .and_then(|a| match a {
                        Annotation::Cloud { arc_size, .. }
                        | Annotation::CloudFreehand { arc_size, .. } => Some(*arc_size),
                        _ => None,
                    })
                    .unwrap_or(self.settings.cloud_arc);
                let mut tx = px + pad;
                // 2 Mode icons: Freehand loop | Scalloped Box
                for (mode, tip) in [
                    (CloudMode::Freehand, tr.mode_freehand),
                    (CloudMode::Box, tr.mode_box),
                ] {
                    let active = self.settings.cloud_mode == mode;
                    let bidx = self.popup_buttons.len();
                    let hovered = self.hover_popup_btn == Some(bidx);
                    self.popup_buttons.push(HitBtn {
                        x: tx,
                        y: ty,
                        w: tw,
                        h: th,
                        action: BtnAction::SetCloudMode(mode),
                        tooltip: tip,
                    });
                    draw_tile_bg(&self.d2d, tx, active, hovered);
                    let fg = if active {
                        D2dColor::from_shot(accent, 1.0)
                    } else {
                        D2dColor::rgba(224, 230, 240, 0.92)
                    };
                    self.d2d.draw_cloud_mode_glyph(
                        mode,
                        tx + 2.0 * s,
                        ty + 2.0 * s,
                        tw - 4.0 * s,
                        th - 4.0 * s,
                        fg,
                        s,
                    );
                    tx += tw + gap;
                }

                // Hairline vertical divider
                tx += 3.0 * s;
                self.d2d.fill_rounded_rect(
                    tx,
                    ty + 8.0 * s,
                    1.0,
                    th - 16.0 * s,
                    0.5,
                    D2dColor::rgba(255, 255, 255, 0.14),
                );
                tx += 7.0 * s;

                // 3 Puff-size wave icons: Compact (4 bumps) | Medium (3 bumps) | Bold (2 bumps)
                for (arc, tip) in [
                    (CloudArcSize::Small, tr.puff_small),
                    (CloudArcSize::Medium, tr.puff_medium),
                    (CloudArcSize::Large, tr.puff_large),
                ] {
                    let active = cur_arc == arc;
                    let bidx = self.popup_buttons.len();
                    let hovered = self.hover_popup_btn == Some(bidx);
                    self.popup_buttons.push(HitBtn {
                        x: tx,
                        y: ty,
                        w: tw,
                        h: th,
                        action: BtnAction::SetCloudArc(arc),
                        tooltip: tip,
                    });
                    draw_tile_bg(&self.d2d, tx, active, hovered);
                    let fg = if active {
                        D2dColor::from_shot(accent, 1.0)
                    } else {
                        D2dColor::rgba(224, 230, 240, 0.92)
                    };
                    self.d2d.draw_cloud_puff_glyph(
                        arc,
                        tx + 2.0 * s,
                        ty + 2.0 * s,
                        tw - 4.0 * s,
                        th - 4.0 * s,
                        fg,
                        s,
                    );
                    tx += tw + gap;
                }
            }
            PopupKind::Privacy => {
                let mut tx = px + pad;
                // Icon 1: 1-Click Auto-Redact Shield
                {
                    let bidx = self.popup_buttons.len();
                    let hovered = self.hover_popup_btn == Some(bidx);
                    self.popup_buttons.push(HitBtn {
                        x: tx,
                        y: ty,
                        w: tw,
                        h: th,
                        action: BtnAction::AutoRedact,
                        tooltip: tr.blur_auto_redact,
                    });
                    draw_tile_bg(&self.d2d, tx, true, hovered);
                    self.d2d.draw_shield_redact_icon(
                        tx + 1.0 * s,
                        ty,
                        th,
                        D2dColor::from_shot(accent, 1.0),
                        s,
                    );
                    tx += tw + gap;
                }
                // Icon 2: Offline Copy Text OCR
                {
                    let bidx = self.popup_buttons.len();
                    let hovered = self.hover_popup_btn == Some(bidx);
                    self.popup_buttons.push(HitBtn {
                        x: tx,
                        y: ty,
                        w: tw,
                        h: th,
                        action: BtnAction::RunOcr,
                        tooltip: tr.blur_ocr_copy,
                    });
                    draw_tile_bg(&self.d2d, tx, false, hovered);
                    self.d2d.draw_ocr_text_icon(
                        tx + 1.0 * s,
                        ty,
                        th,
                        if hovered {
                            D2dColor::from_shot(accent, 1.0)
                        } else {
                            D2dColor::rgba(224, 230, 240, 0.92)
                        },
                        s,
                    );
                }
            }
        }
    }

    fn draw_tool_icon_gpu(&mut self, tool: ToolKind, x: f32, y: f32, sz: f32, fg: D2dColor) {
        let cx = x + sz * 0.5;
        let cy = y + sz * 0.5;
        let r = sz * 0.28;
        let sw = (1.65 * self.scale).max(1.5);
        match tool {
            ToolKind::Arrow => {
                self.d2d.draw_arrow_style_glyph(
                    self.settings.arrow_style,
                    x + 2.0 * self.scale,
                    y + 2.0 * self.scale,
                    sz - 4.0 * self.scale,
                    sz - 4.0 * self.scale,
                    fg,
                    self.scale,
                );
            }
            ToolKind::Rect => {
                self.d2d.draw_shape_style_glyph(
                    self.settings.shape_style,
                    x + 2.0 * self.scale,
                    y + 2.0 * self.scale,
                    sz - 4.0 * self.scale,
                    sz - 4.0 * self.scale,
                    fg,
                    self.scale,
                );
            }
            ToolKind::Cloud => {
                self.d2d.draw_cloud_icon(x, y, sz, fg, self.scale);
            }
            ToolKind::Highlight => {
                self.d2d
                    .draw_fluent_icon("\u{E7E6}", x, y, sz, sz, 14.5 * self.scale, fg);
            }
            ToolKind::Text => {
                self.d2d.draw_text(
                    "T",
                    x,
                    y,
                    sz,
                    sz,
                    15.0 * self.scale,
                    600,
                    TextAlign::Center,
                    fg,
                );
            }
            ToolKind::Step => {
                self.d2d.stroke_circle(cx, cy, r * 1.12, fg, sw);
                self.d2d.draw_text(
                    "1",
                    x,
                    y,
                    sz,
                    sz,
                    11.5 * self.scale,
                    600,
                    TextAlign::Center,
                    fg,
                );
            }
            ToolKind::Pen => {
                self.d2d
                    .draw_fluent_icon("\u{ED63}", x, y, sz, sz, 14.0 * self.scale, fg);
            }
            ToolKind::Blur => {
                self.d2d.draw_mosaic_icon(x, y, sz, fg, self.scale);
            }
        }
    }

    fn draw_bottom_hud_gpu(&mut self, w: f32, h: f32) {
        let s = self.scale;
        let y = h - self.status_h;
        let pad = 18.0 * s;

        let tr = self.settings.language.strings();
        let pen_smooth_live = self.drawing && self.tool == ToolKind::Pen && self.pen_smoothed;
        let left_txt = if let Some(ref ts) = self.typing {
            format!("{}px  ·  {}", ts.font_px, tr.hud_typing_hint)
        } else if let Some(busy) = self.busy_task {
            busy.to_string()
        } else if pen_smooth_live {
            tr.hud_pen_smooth.to_string()
        } else if let Some(idx) = self.hover_popup_btn
            && let Some(btn) = self.popup_buttons.get(idx)
        {
            btn.tooltip.to_string()
        } else if let Some(idx) = self.hover_btn
            && let Some(btn) = self.buttons.get(idx)
        {
            btn.tooltip.to_string()
        } else if self.crop_mode {
            tr.hint_crop.to_string()
        } else if self.selected_idx.is_some() {
            tr.hud_selected.to_string()
        } else {
            tr.tool_hint(self.tool).to_string()
        };

        let right_txt = if let Some(msg) = &self.status_msg {
            msg.clone()
        } else if let Some(ref img) = self.cached_final {
            let note_lbl = match self.settings.text_style {
                TextNoteStyle::Glass => tr.note_glass,
                TextNoteStyle::Plain => tr.note_plain,
                TextNoteStyle::Solid => tr.note_solid,
            };
            let frame_lbl = if !self.doc.beautify.enabled {
                tr.frame_raw
            } else {
                self.doc.frame_label()
            };
            let style_lbl = match self.tool {
                ToolKind::Rect => tr.shape_label(self.settings.shape_style),
                ToolKind::Cloud => match self.settings.cloud_mode {
                    CloudMode::Freehand => tr.mode_freehand,
                    CloudMode::Box => tr.mode_box,
                },
                _ => tr.arrow_label(self.settings.arrow_style),
            };
            format!(
                "{}×{}  ·  {}  ·  {}  ·  {}",
                img.width, img.height, frame_lbl, style_lbl, note_lbl,
            )
        } else {
            String::new()
        };

        let accent = self.settings.accent.rgba();
        self.d2d.draw_text(
            &left_txt,
            pad,
            y,
            w * 0.68,
            self.status_h,
            11.5 * s,
            400,
            TextAlign::Left,
            if self.typing.is_some()
                || self.busy_task.is_some()
                || self.crop_mode
                || pen_smooth_live
            {
                D2dColor::from_shot(accent, 0.96)
            } else {
                D2dColor::rgba(156, 162, 174, 0.85)
            },
        );
        self.d2d.draw_text(
            &right_txt,
            w * 0.55,
            y,
            w * 0.45 - pad,
            self.status_h,
            11.5 * s,
            400,
            TextAlign::Right,
            if self.status_msg.is_some() {
                D2dColor::from_shot(accent, 0.94)
            } else {
                D2dColor::rgba(128, 134, 146, 0.80)
            },
        );
    }

    /// True when the export was queued until the running Auto-Redact scan has been applied.
    fn wait_for_redact(&mut self, hwnd: HWND, kind: ExportKind) -> bool {
        if self.redact_running {
            self.pending_export = Some(kind);
            self.request_repaint(hwnd);
        }
        self.redact_running
    }

    fn run_export(&mut self, hwnd: HWND, kind: ExportKind) {
        match kind {
            ExportKind::Copy => self.do_copy(hwnd),
            ExportKind::Pin => self.do_pin(hwnd),
            ExportKind::Save => self.do_save(hwnd),
            ExportKind::SaveAs => self.do_save_as(hwnd),
        }
    }

    fn do_copy(&mut self, hwnd: HWND) {
        if self.wait_for_redact(hwnd, ExportKind::Copy) {
            return;
        }
        self.commit_typing(hwnd);
        let final_img = self.render_export_image();
        match copy_image_to_clipboard(&final_img) {
            Ok(()) => {
                // iOS Copy & Discard by default (zero disk clutter); only save if user opted in!
                if self.settings.auto_save_on_copy {
                    let dir = self.settings.resolved_save_dir();
                    let path = dir.join(format_capture_filename());
                    let _ = save_png(&final_img, &path);
                }
                unsafe {
                    DestroyWindow(hwnd);
                }
            }
            Err(e) => self.set_status(hwnd, format!("Copy error: {e}")),
        }
    }

    fn do_pin(&mut self, hwnd: HWND) {
        if self.wait_for_redact(hwnd, ExportKind::Pin) {
            return;
        }
        self.commit_typing(hwnd);
        let img = self.render_export_image();
        let _ = copy_image_to_clipboard(&img);
        self.pending_pin = Some(img);
        self.pending_pin_pos = self
            .inline
            .as_ref()
            .map(|inl| (inl.origin_x + inl.region.x, inl.origin_y + inl.region.y));
        unsafe { DestroyWindow(hwnd) };
    }

    fn do_save(&mut self, hwnd: HWND) {
        if self.wait_for_redact(hwnd, ExportKind::Save) {
            return;
        }
        self.commit_typing(hwnd);
        let final_img = self.render_export_image();
        let dir = self.settings.resolved_save_dir();
        let fname = format_capture_filename();
        let path = dir.join(&fname);
        let tr = self.settings.language.strings();
        match save_png(&final_img, &path) {
            Ok(()) => {
                let _ = copy_image_to_clipboard(&final_img);
                if self.settings.auto_clean_days > 0 {
                    let clean_dir = dir.clone();
                    let days = self.settings.auto_clean_days;
                    std::thread::spawn(move || {
                        let _ = cleanup_old_captures(&clean_dir, days);
                    });
                }
                self.set_status(hwnd, format!("{}: {fname}", tr.status_saved));
            }
            Err(e) => self.set_status(hwnd, format!("Save failed: {e}")),
        }
    }

    fn do_save_as(&mut self, hwnd: HWND) {
        if self.wait_for_redact(hwnd, ExportKind::SaveAs) {
            return;
        }
        self.commit_typing(hwnd);
        let final_img = self.render_export_image();
        let default_dir = self.settings.resolved_save_dir();
        let _ = std::fs::create_dir_all(&default_dir);
        let default_name = format_capture_filename();
        let Some(chosen) = pick_save_png_path(hwnd, &default_dir, &default_name) else {
            return;
        };
        let tr = self.settings.language.strings();
        match save_png(&final_img, &chosen) {
            Ok(()) => {
                let _ = copy_image_to_clipboard(&final_img);
                let name = chosen
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| chosen.to_string_lossy().to_string());
                self.set_status(hwnd, format!("{}: {name}", tr.status_saved));
            }
            Err(e) => self.set_status(hwnd, format!("Save failed: {e}")),
        }
    }

    fn do_ocr_async(&mut self, hwnd: HWND) {
        if self.busy_task.is_some() {
            return;
        }
        self.busy_task = Some(self.settings.language.strings().status_ocr_running);
        self.status_msg = None;
        self.request_repaint(hwnd);

        let img = self.doc.source.clone();
        let hwnd_raw = hwnd as isize;
        std::thread::spawn(move || {
            let res = extract_text_native(&img);
            let boxed = Box::into_raw(Box::new(res));
            let ok = unsafe { PostMessageW(hwnd_raw as HWND, WM_APP_OCR_DONE, 0, boxed as LPARAM) };
            if ok == 0 {
                unsafe { drop(Box::from_raw(boxed)) };
            }
        });
    }

    fn finish_auto_redact(&mut self, hwnd: HWND, done: RedactDone) {
        self.busy_task = None;
        self.redact_running = false;
        // Region resized or cropped meanwhile: these coordinates are stale, scan again.
        if done.scanned.width != self.doc.source.width || done.scanned.data != self.doc.source.data
        {
            self.do_auto_redact_async(hwnd);
            return;
        }
        // Only export when something was masked; otherwise let the user look first.
        let export = self.pending_export.take();
        let tr = self.settings.language.strings();
        match done.res {
            Ok(hits) if hits.is_empty() => self.set_status(hwnd, tr.status_redact_none),
            Ok(hits) => {
                let n = hits.len();
                let masks = hits.into_iter().map(|(_, rect)| Annotation::Blur {
                    rect,
                    block_size: 15,
                });
                self.doc.push_batch(masks.collect());
                self.invalidate_doc();
                self.set_status(hwnd, format!("Mosaic: {n}"));
                if let Some(kind) = export {
                    self.run_export(hwnd, kind);
                }
            }
            Err(_) => self.set_status(hwnd, tr.status_redact_failed),
        }
    }

    fn do_auto_redact_async(&mut self, hwnd: HWND) {
        if self.busy_task.is_some() {
            return;
        }
        self.busy_task = Some(self.settings.language.strings().status_redact_running);
        self.redact_running = true;
        self.status_msg = None;
        self.request_repaint(hwnd);

        let img = self.doc.source.clone();
        let hwnd_raw = hwnd as isize;
        std::thread::spawn(move || {
            let res = scan_sensitive(&img);
            let boxed = Box::into_raw(Box::new(RedactDone { scanned: img, res }));
            let ok =
                unsafe { PostMessageW(hwnd_raw as HWND, WM_APP_REDACT_DONE, 0, boxed as LPARAM) };
            if ok == 0 {
                unsafe { drop(Box::from_raw(boxed)) };
            }
        });
    }
}

fn format_capture_filename() -> String {
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    format!(
        "DahodoShot_{:04}-{:02}-{:02}_{:02}-{:02}-{:02}.png",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

/// Direct Zalo/Snipaste-style in-place overlay annotation right on the frozen desktop!
/// Renders GPU Frame 0 while cloaked over `held`, uncloaks cleanly, and drops `held` underneath
/// for a 0 ms flash-free handoff. Returns `Some((pinned_image, screen_pos))` if user clicks Pin.
pub fn open_inline_overlay(
    cap: &ScreenCapture,
    held: HeldOverlay,
) -> Option<(ImageBuf, (i32, i32))> {
    let Ok(mut state) = EditorState::new_inline(cap, held.region).map(Box::new) else {
        drop(held);
        return None;
    };

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("DahodoShotInlineOverlayV86");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(editor_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
        };
        RegisterClassW(&wc);

        let w = cap.image.width as i32;
        let h = cap.image.height as i32;
        let ptr = &mut *state as *mut EditorState;
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            wide("Dahodo Shot").as_ptr(),
            WS_POPUP,
            cap.origin_x,
            cap.origin_y,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            ptr as *const c_void,
        );
        if hwnd.is_null() {
            drop(held);
            return None;
        }

        set_window_cloaked(hwnd, true);
        let dpi = GetDpiForWindow(hwnd);
        state.scale = (dpi as f32 / 96.0).clamp(1.0, 3.0);
        state.render_frame(hwnd, w, h);

        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        set_window_cloaked(hwnd, false);
        SetForegroundWindow(hwnd);
        // Destroy the underlying GDI selection overlay ONLY AFTER our GPU Frame 0 is live on top!
        drop(held);

        let mut msg: MSG = std::mem::zeroed();
        while !state.closed && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
        crate::icon::forward_quit(&msg);
    }

    state.pending_pin.take().map(|img| {
        let pos = state
            .pending_pin_pos
            .unwrap_or((cap.origin_x, cap.origin_y));
        (img, pos)
    })
}

pub fn open_editor(image: ImageBuf) -> Option<ImageBuf> {
    let Ok(mut state) = EditorState::new(image).map(Box::new) else {
        return None;
    };

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("DahodoShotSmoothGlassV62");
        let icon_big: HICON = load_app_icon(32);
        let icon_small: HICON = load_app_icon(16);
        let dark_br = CreateSolidBrush(0x0010_0E0C);

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(editor_wndproc),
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

        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let win_w = ((sw as f32 * 0.72) as i32).clamp(1040, 2600);
        let win_h = ((sh as f32 * 0.78) as i32).clamp(660, 1850);
        let wx = (sw - win_w) / 2;
        let wy = (sh - win_h) / 2;

        let ptr = &mut *state as *mut EditorState;
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            wide("Dahodo Shot").as_ptr(),
            WS_POPUP | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX,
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
            return None;
        }

        SendMessageW(hwnd, WM_SETICON, ICON_BIG as WPARAM, icon_big as LPARAM);
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as WPARAM, icon_small as LPARAM);
        SetWindowTextW(hwnd, wide("Dahodo Shot").as_ptr());

        // Zero-white-flash reveal: cloak window in DWM, attach Acrylic, render GPU Frame 0
        // (including 4K bitmap upload!) BEFORE uncloaking so the Editor opens cleanly dark!
        set_window_cloaked(hwnd, true);
        enable_win11_glass_backdrop(hwnd);
        let dpi = GetDpiForWindow(hwnd);
        state.scale = (dpi as f32 / 96.0).clamp(1.0, 3.0);
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut rc);
        let cw = (rc.right - rc.left).max(1);
        let ch = (rc.bottom - rc.top).max(1);
        state.render_frame(hwnd, cw, ch);

        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        set_window_cloaked(hwnd, false);
        SetForegroundWindow(hwnd);

        let mut msg: MSG = std::mem::zeroed();
        while !state.closed && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
        crate::icon::forward_quit(&msg);

        DeleteObject(dark_br);
        if !icon_big.is_null() {
            DestroyIcon(icon_big);
        }
        if !icon_small.is_null() {
            DestroyIcon(icon_small);
        }
    }

    state.pending_pin.take()
}

unsafe extern "system" fn editor_wndproc(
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

        // Remove standard Win32 non-client titlebar completely while keeping Win11 resize & snap!
        if msg == WM_NCCALCSIZE && wparam != 0 {
            return 0;
        }

        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut EditorState;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let st = &mut *ptr;

        match msg {
            WM_ERASEBKGND => 1,
            WM_NCHITTEST => {
                if st.is_inline() {
                    return HTCLIENT as LRESULT;
                }
                let mut pt = POINT {
                    x: (lparam & 0xFFFF) as i16 as i32,
                    y: ((lparam >> 16) & 0xFFFF) as i16 as i32,
                };
                ScreenToClient(hwnd, &mut pt);
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let cw = rc.right - rc.left;
                let ch = rc.bottom - rc.top;
                let border = (6.0 * st.scale).round() as i32;

                if IsZoomed(hwnd) == 0 {
                    let left = pt.x < border;
                    let right = pt.x >= cw - border;
                    let top = pt.y < border;
                    let bottom = pt.y >= ch - border;
                    if top && left {
                        return HTTOPLEFT as LRESULT;
                    }
                    if top && right {
                        return HTTOPRIGHT as LRESULT;
                    }
                    if bottom && left {
                        return HTBOTTOMLEFT as LRESULT;
                    }
                    if bottom && right {
                        return HTBOTTOMRIGHT as LRESULT;
                    }
                    if left {
                        return HTLEFT as LRESULT;
                    }
                    if right {
                        return HTRIGHT as LRESULT;
                    }
                    if top {
                        return HTTOP as LRESULT;
                    }
                    if bottom {
                        return HTBOTTOM as LRESULT;
                    }
                }

                // Drag empty area of the top chrome bar to move the frameless window!
                if (pt.y as f32) <= st.top_band_h {
                    let fx = pt.x as f32;
                    let fy = pt.y as f32;
                    let over_btn = st
                        .buttons
                        .iter()
                        .any(|b| fx >= b.x && fx <= b.x + b.w && fy >= b.y && fy <= b.y + b.h);
                    if !over_btn {
                        return HTCAPTION as LRESULT;
                    }
                }
                HTCLIENT as LRESULT
            }
            WM_SETCURSOR => {
                if (lparam & 0xFFFF) as u32 == HTCLIENT {
                    let cur_id = if st.hover_popup_btn.is_some()
                        || st.hover_btn.is_some()
                        || st.hover_handle == Some(HandleKind::DeleteBtn)
                    {
                        IDC_HAND
                    } else if let Some(rh) = st
                        .inline
                        .as_ref()
                        .and_then(|i| i.resizing_edge.or(i.hover_region_handle))
                    {
                        rh.cursor_id()
                    } else if let Some(h) = st.hover_handle {
                        match h {
                            HandleKind::RectTL | HandleKind::RectBR => IDC_SIZENWSE,
                            _ => IDC_SIZEALL,
                        }
                    } else if st.moving_selected || (!st.crop_mode && st.hover_on_note) {
                        IDC_SIZEALL
                    } else if st.hover_on_canvas {
                        if !st.crop_mode && st.tool == ToolKind::Text {
                            IDC_IBEAM
                        } else {
                            IDC_CROSS
                        }
                    } else {
                        IDC_ARROW
                    };
                    SetCursor(LoadCursorW(std::ptr::null_mut(), cur_id));
                    return 1;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_SIZE => {
                st.request_repaint(hwnd);
                0
            }
            WM_APP_SETTINGS_CHANGED => {
                st.reload_settings_live(hwnd);
                0
            }
            WM_APP_OCR_DONE => {
                st.busy_task = None;
                let tr = st.settings.language.strings();
                let res = Box::from_raw(lparam as *mut Result<String, String>);
                match *res {
                    Ok(txt) if !txt.is_empty() => {
                        let _ = copy_text_to_clipboard(&txt);
                        st.set_status(hwnd, format!("OCR: {} chars", txt.chars().count()));
                    }
                    Ok(_) => st.set_status(hwnd, tr.status_ocr_empty),
                    Err(_) => st.set_status(hwnd, tr.status_ocr_unavailable),
                }
                0
            }
            WM_APP_REDACT_DONE => {
                let done = *Box::from_raw(lparam as *mut RedactDone);
                st.finish_auto_redact(hwnd, done);
                0
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam >> 16) & 0xFFFF) as i16;
                let step = if delta > 0 { 2 } else { -2 };
                if let Some(ref mut ts) = st.typing {
                    ts.font_px = (ts.font_px + step).clamp(14, 58);
                    st.default_font_px = ts.font_px;
                    st.request_repaint(hwnd);
                } else if st.selected_idx.is_some() {
                    st.resize_selected_text(hwnd, step);
                }
                0
            }
            WM_CHAR => {
                if let Some(ref mut ts) = st.typing {
                    let code = wparam as u32;
                    if code == 8 {
                        ts.text.pop();
                        st.request_repaint(hwnd);
                    } else if code == 22 {
                        if let Some(clip) = read_text_from_clipboard() {
                            ts.text.push_str(&clip);
                            st.request_repaint(hwnd);
                        }
                    } else if code >= 32
                        && let Some(ch) = char::from_u32(code)
                    {
                        ts.text.push(ch);
                        st.request_repaint(hwnd);
                    }
                }
                0
            }
            WM_KEYDOWN => {
                let vk = wparam as u32;
                let shift = is_shift_down();

                if st.typing.is_some() {
                    if vk == VK_ESCAPE as u32 {
                        st.cancel_typing(hwnd);
                    } else if vk == VK_RETURN as u32 {
                        if shift {
                            if let Some(ref mut ts) = st.typing {
                                ts.text.push('\n');
                            }
                            st.request_repaint(hwnd);
                        } else {
                            st.commit_typing(hwnd);
                        }
                    }
                    return 0;
                }

                let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                match vk {
                    k if k == VK_ESCAPE as u32 => {
                        if st.popup.is_some() {
                            st.popup = None;
                            st.hover_popup_btn = None;
                            st.request_repaint(hwnd);
                        } else if st.crop_mode {
                            st.crop_mode = false;
                            st.drawing = false;
                            st.request_repaint(hwnd);
                        } else if st.selected_idx.is_some() {
                            st.selected_idx = None;
                            st.request_repaint(hwnd);
                        } else {
                            DestroyWindow(hwnd);
                        }
                    }
                    k if k == VK_RETURN as u32 && st.is_inline() => st.do_copy(hwnd),
                    k if k == VK_DELETE as u32 || k == VK_BACK as u32 => {
                        if let Some(idx) = st.selected_idx.take()
                            && st.doc.remove_at(idx)
                        {
                            st.invalidate_doc();
                            let del_msg = st.settings.language.strings().status_deleted;
                            st.set_status(hwnd, del_msg);
                        }
                    }
                    0x43 if ctrl => st.do_copy(hwnd),
                    0x43 => select_tool(st, hwnd, ToolKind::Cloud),
                    0x53 if ctrl && shift => st.do_save_as(hwnd),
                    0x53 if ctrl => st.do_save(hwnd),
                    0x5A if ctrl => {
                        if st.doc.undo() {
                            st.selected_idx = None;
                            st.backdrop_cache = None;
                            st.status_msg = None;
                            st.invalidate_doc();
                            st.request_repaint(hwnd);
                        }
                    }
                    0x59 if ctrl => {
                        if st.doc.redo() {
                            st.selected_idx = None;
                            st.backdrop_cache = None;
                            st.status_msg = None;
                            st.invalidate_doc();
                            st.request_repaint(hwnd);
                        }
                    }
                    0x58 if shift => st.do_auto_redact_async(hwnd),
                    0x41 => select_tool(st, hwnd, ToolKind::Arrow),
                    0x52 => select_tool(st, hwnd, ToolKind::Rect),
                    0x48 => select_tool(st, hwnd, ToolKind::Highlight),
                    0x54 => select_tool(st, hwnd, ToolKind::Text),
                    0x4E => select_tool(st, hwnd, ToolKind::Step),
                    0x44 => select_tool(st, hwnd, ToolKind::Pen),
                    0x58 => select_tool(st, hwnd, ToolKind::Blur),
                    0x4B if !st.is_inline() => {
                        st.crop_mode = !st.crop_mode;
                        st.selected_idx = None;
                        st.popup = None;
                        st.status_msg = None;
                        st.request_repaint(hwnd);
                    }
                    0x4D => {
                        let next = st.settings.arrow_style.next();
                        st.apply_arrow_style(hwnd, next);
                    }
                    0x42 => {
                        st.doc.toggle_beautify();
                        st.settings.frame_enabled = st.doc.beautify.enabled;
                        st.settings.save();
                        st.status_msg = None;
                        st.invalidate_doc();
                        st.request_repaint(hwnd);
                    }
                    0x46 => {
                        st.doc.cycle_aspect();
                        st.status_msg = None;
                        st.invalidate_doc();
                        st.request_repaint(hwnd);
                    }
                    0xDB => {
                        st.doc.adjust_padding(-28);
                        st.invalidate_doc();
                        st.request_repaint(hwnd);
                    }
                    0xDD => {
                        st.doc.adjust_padding(28);
                        st.invalidate_doc();
                        st.request_repaint(hwnd);
                    }
                    0x4F => st.do_ocr_async(hwnd),
                    0x50 => st.do_pin(hwnd),
                    _ => {}
                }
                0
            }
            WM_MOUSEMOVE => {
                let mx = (lparam & 0xFFFF) as i16 as f32;
                let my = ((lparam >> 16) & 0xFFFF) as i16 as f32;

                // 0. Active Inline Selection Box Edge/Corner Resize
                if let Some(ref mut inl) = st.inline
                    && let Some(edge) = inl.resizing_edge
                {
                    let dx = (mx - inl.resize_start.x).round() as i32;
                    let dy = (my - inl.resize_start.y).round() as i32;
                    inl.preview_region = Some(EditorState::compute_resized_region(
                        inl.resize_anchor,
                        edge,
                        dx,
                        dy,
                        inl.full_image.width as i32,
                        inl.full_image.height as i32,
                    ));
                    st.request_repaint(hwnd);
                    return 0;
                }

                // 1. Active Handle Drag (bend arrow curve / re-aim arrow / resize frame corners)
                if let (Some(idx), Some(hkind)) = (st.selected_idx, st.active_handle) {
                    if let Some(pt) = st.window_to_source(mx, my) {
                        if !st.edit_snapshot_taken {
                            st.doc.snapshot();
                            st.edit_snapshot_taken = true;
                        }
                        if let Some(ann) = st.doc.annotations.get_mut(idx) {
                            ann.drag_handle(hkind, pt, is_shift_down());
                            st.invalidate_doc();
                            st.request_repaint(hwnd);
                        }
                    }
                    return 0;
                }

                // 2. Active Body Drag (move selected Text Note / Arrow / Frame / Step directly!)
                if st.moving_selected {
                    if let Some(idx) = st.selected_idx
                        && let Some(pt) = st.window_to_source(mx, my)
                    {
                        let dx = pt.x - st.move_last_src.x;
                        let dy = pt.y - st.move_last_src.y;
                        if dx.abs() >= 0.4 || dy.abs() >= 0.4 {
                            if !st.edit_snapshot_taken {
                                st.doc.snapshot();
                                st.edit_snapshot_taken = true;
                            }
                            if let Some(ann) = st.doc.annotations.get_mut(idx) {
                                ann.translate(dx, dy);
                                st.move_last_src = pt;
                                st.invalidate_doc();
                                st.request_repaint(hwnd);
                            }
                        }
                    }
                    return 0;
                }

                // 3. Active Creation / Crop Drag
                if st.drawing {
                    if let Some(raw_pt) = st.window_to_source(mx, my) {
                        let shift = is_shift_down();
                        if st.crop_mode {
                            st.drag_cur = if shift {
                                let sq = snap_square(st.drag_start, raw_pt);
                                PointF::new(
                                    sq.x.clamp(0.0, st.doc.source.width as f32),
                                    sq.y.clamp(0.0, st.doc.source.height as f32),
                                )
                            } else {
                                raw_pt
                            };
                        } else if st.tool == ToolKind::Pen {
                            if shift {
                                // Smooth Stabilizer (EMA lazy-rope + Chaikin smoothing — zero hand jitter!)
                                st.pen_smoothed = true;
                                st.pen_smooth_pos = st.pen_smooth_pos.lerp(raw_pt, 0.26);
                                st.drag_cur = st.pen_smooth_pos;
                                if st
                                    .pen_points
                                    .last()
                                    .is_none_or(|prev| prev.dist(st.pen_smooth_pos) >= 2.5)
                                {
                                    st.pen_points.push(st.pen_smooth_pos);
                                }
                            } else {
                                st.pen_smooth_pos = raw_pt;
                                st.drag_cur = raw_pt;
                                if st
                                    .pen_points
                                    .last()
                                    .is_none_or(|prev| prev.dist(raw_pt) >= 2.0)
                                {
                                    st.pen_points.push(raw_pt);
                                }
                            }
                        } else if st.tool == ToolKind::Cloud
                            && st.settings.cloud_mode == CloudMode::Freehand
                        {
                            st.drag_cur = raw_pt;
                            if st
                                .pen_points
                                .last()
                                .is_none_or(|prev| prev.dist(raw_pt) >= 3.0)
                            {
                                st.pen_points.push(raw_pt);
                            }
                        } else {
                            st.drag_cur = st.apply_snapped_endpoint(raw_pt, shift);
                        }
                        st.request_repaint(hwnd);
                    }
                    return 0;
                }

                // 4. Idle Hover State (floating popover, chrome dock, handles, existing notes)
                let prev_btn = st.hover_btn;
                let prev_pop = st.hover_popup_btn;
                let prev_handle = st.hover_handle;
                let prev_rh = st.inline.as_ref().and_then(|i| i.hover_region_handle);

                let (px, py, pw, ph) = st.popup_rect;
                let in_popup =
                    st.popup.is_some() && mx >= px && mx <= px + pw && my >= py && my <= py + ph;

                st.hover_popup_btn = if in_popup {
                    st.popup_buttons
                        .iter()
                        .position(|b| mx >= b.x && mx <= b.x + b.w && my >= b.y && my <= b.y + b.h)
                } else {
                    None
                };

                let over_dock = st.is_over_dock(mx, my);
                st.hover_btn = if !in_popup && over_dock {
                    st.buttons
                        .iter()
                        .position(|b| mx >= b.x && mx <= b.x + b.w && my >= b.y && my <= b.y + b.h)
                } else {
                    None
                };

                let src_pt = if !in_popup && !over_dock && st.hover_btn.is_none() {
                    st.window_to_source(mx, my)
                } else {
                    None
                };
                st.hover_on_canvas = src_pt.is_some();

                st.hover_handle = if !st.crop_mode
                    && let (Some(idx), Some(pt)) = (st.selected_idx, src_pt)
                    && let Some(ann) = st.doc.annotations.get(idx)
                {
                    ann.hit_test_handle(pt, st.handle_rad_src())
                } else {
                    None
                };

                st.hover_on_note = if !st.crop_mode
                    && let Some(pt) = src_pt
                    && st.hover_handle.is_none()
                {
                    st.doc.hit_test(pt, st.hit_pad_src()).is_some()
                } else {
                    false
                };

                let next_rh = if !in_popup
                    && !over_dock
                    && st.hover_btn.is_none()
                    && st.hover_handle.is_none()
                {
                    st.hit_test_region_handle(mx, my)
                } else {
                    None
                };
                if let Some(ref mut inl) = st.inline {
                    inl.hover_region_handle = next_rh;
                }

                if st.hover_btn != prev_btn
                    || st.hover_popup_btn != prev_pop
                    || st.hover_handle != prev_handle
                    || next_rh != prev_rh
                {
                    st.request_repaint(hwnd);
                }
                0
            }
            WM_LBUTTONDBLCLK => {
                if st.popup.is_some() || st.crop_mode {
                    return 0;
                }
                let mx = (lparam & 0xFFFF) as i16 as f32;
                let my = ((lparam >> 16) & 0xFFFF) as i16 as f32;
                if !st.is_over_dock(mx, my)
                    && let Some(pt) = st.window_to_source(mx, my)
                {
                    // Double-click ArrowMid handle -> reset arrow back to straight!
                    let hrad = st.handle_rad_src();
                    if let Some(idx) = st.selected_idx
                        && let Some(Annotation::Arrow {
                            start,
                            end,
                            ctrl,
                            style,
                            ..
                        }) = st.doc.annotations.get_mut(idx)
                    {
                        let mid = Annotation::arrow_mid_point(*start, *end, *ctrl, *style);
                        if mid.dist(pt) <= hrad {
                            *ctrl = None;
                            st.invalidate_doc();
                            st.request_repaint(hwnd);
                            return 0;
                        }
                    }
                    // Double-click any Text Note -> edit inline!
                    if let Some(idx) = st.doc.hit_test(pt, st.hit_pad_src()) {
                        let _ = st.open_text_for_edit(hwnd, idx);
                        return 0;
                    }
                    // In Inline Mode, double-clicking empty canvas -> Snipaste/Zalo quick Copy & Close!
                    if st.is_inline() && st.typing.is_none() {
                        st.do_copy(hwnd);
                        return 0;
                    }
                }
                0
            }
            WM_LBUTTONDOWN => {
                let mx = (lparam & 0xFFFF) as i16 as f32;
                let my = ((lparam >> 16) & 0xFFFF) as i16 as f32;

                // 0. Floating Style Popover hit-test first
                let mut closed_popup_kind: Option<PopupKind> = None;
                if let Some(pop) = st.popup {
                    if let Some(pbtn) = st
                        .popup_buttons
                        .iter()
                        .find(|b| mx >= b.x && mx <= b.x + b.w && my >= b.y && my <= b.y + b.h)
                        .copied()
                    {
                        match pbtn.action {
                            BtnAction::SetArrowStyle(style) => st.apply_arrow_style(hwnd, style),
                            BtnAction::SetShapeStyle(style) => st.apply_shape_style(hwnd, style),
                            BtnAction::SetCloudMode(mode) => st.apply_cloud_mode(hwnd, mode),
                            BtnAction::SetCloudArc(arc) => st.apply_cloud_arc(hwnd, arc),
                            BtnAction::Tool(t) => select_tool(st, hwnd, t),
                            BtnAction::AutoRedact => st.do_auto_redact_async(hwnd),
                            BtnAction::RunOcr => st.do_ocr_async(hwnd),
                            _ => {}
                        }
                        st.popup = None;
                        st.hover_popup_btn = None;
                        st.request_repaint(hwnd);
                        return 0;
                    }
                    let (px, py, pw, ph) = st.popup_rect;
                    if mx >= px && mx <= px + pw && my >= py && my <= py + ph {
                        return 0;
                    }
                    closed_popup_kind = Some(pop.kind);
                    st.popup = None;
                    st.hover_popup_btn = None;
                    if !st.is_over_dock(mx, my) {
                        st.request_repaint(hwnd);
                        return 0;
                    }
                }

                // 1. Top Chrome Dock & Window Controls
                if let Some(btn) = st
                    .buttons
                    .iter()
                    .find(|b| mx >= b.x && mx <= b.x + b.w && my >= b.y && my <= b.y + b.h)
                    .copied()
                {
                    st.commit_typing(hwnd);
                    match btn.action {
                        BtnAction::Tool(t) => {
                            let kind_opt = match t {
                                ToolKind::Arrow => Some(PopupKind::Arrow),
                                ToolKind::Rect => Some(PopupKind::Shape),
                                ToolKind::Cloud => Some(PopupKind::Cloud),
                                _ => None,
                            };
                            if !st.crop_mode
                                && st.tool == t
                                && let Some(kind) = kind_opt
                            {
                                if closed_popup_kind != Some(kind) {
                                    st.popup = Some(PopupState {
                                        kind,
                                        anchor_x: btn.x + btn.w * 0.5,
                                        anchor_y: btn.y + btn.h + 8.0 * st.scale,
                                    });
                                }
                                st.request_repaint(hwnd);
                            } else {
                                select_tool(st, hwnd, t);
                            }
                        }
                        BtnAction::Color(i) => {
                            st.color_idx = i;
                            let col = st.current_color();
                            if st.selected_idx.is_some() {
                                st.recolor_selected(hwnd, col);
                            }
                            st.request_repaint(hwnd);
                        }
                        BtnAction::Undo => {
                            if st.doc.undo() {
                                st.selected_idx = None;
                                st.backdrop_cache = None;
                                st.status_msg = None;
                                st.invalidate_doc();
                                st.request_repaint(hwnd);
                            }
                        }
                        BtnAction::ToggleCrop => {
                            st.crop_mode = !st.crop_mode;
                            st.selected_idx = None;
                            st.popup = None;
                            st.status_msg = None;
                            st.request_repaint(hwnd);
                        }
                        BtnAction::Pin => {
                            st.do_pin(hwnd);
                            return 0;
                        }
                        BtnAction::Save => st.do_save(hwnd),
                        BtnAction::OpenSettings => {
                            if st.is_inline() {
                                open_settings_window_topmost(Some(hwnd as isize), true);
                            } else {
                                open_settings_window(Some(hwnd as isize));
                            }
                        }
                        BtnAction::SetArrowStyle(style) => st.apply_arrow_style(hwnd, style),
                        BtnAction::SetShapeStyle(style) => st.apply_shape_style(hwnd, style),
                        BtnAction::SetCloudMode(mode) => st.apply_cloud_mode(hwnd, mode),
                        BtnAction::SetCloudArc(arc) => st.apply_cloud_arc(hwnd, arc),
                        BtnAction::AutoRedact => st.do_auto_redact_async(hwnd),
                        BtnAction::RunOcr => st.do_ocr_async(hwnd),
                        BtnAction::Copy => {
                            st.do_copy(hwnd);
                            return 0;
                        }
                        BtnAction::WinMin => {
                            SendMessageW(hwnd, WM_SYSCOMMAND, SC_MINIMIZE as WPARAM, 0);
                        }
                        BtnAction::WinMax => {
                            let cmd = if IsZoomed(hwnd) != 0 {
                                SC_RESTORE
                            } else {
                                SC_MAXIMIZE
                            };
                            SendMessageW(hwnd, WM_SYSCOMMAND, cmd as WPARAM, 0);
                        }
                        BtnAction::WinClose => {
                            DestroyWindow(hwnd);
                        }
                    }
                    return 0;
                }

                // Commit active typing if clicking outside
                if st.typing.is_some() {
                    st.commit_typing(hwnd);
                }

                // 2. Inline Selection Box 8-Handle Live Resize (before drawing so rim drags resize smoothly!)
                if let Some(rh) = st.hit_test_region_handle(mx, my) {
                    if let Some(ref mut inl) = st.inline {
                        inl.resizing_edge = Some(rh);
                        inl.resize_anchor = inl.region;
                        inl.preview_region = Some(inl.region);
                        inl.resize_start = PointF::new(mx, my);
                    }
                    st.selected_idx = None;
                    SetCapture(hwnd);
                    st.request_repaint(hwnd);
                    return 0;
                }

                // 3. Direct Manipulation / Crop on Canvas
                if let Some(pt) = st.window_to_source(mx, my) {
                    if st.crop_mode {
                        st.drawing = true;
                        st.drag_start = pt;
                        st.drag_cur = pt;
                        SetCapture(hwnd);
                        st.request_repaint(hwnd);
                        return 0;
                    }

                    // 3a. Hit-test handles of currently selected annotation first
                    if let Some(idx) = st.selected_idx
                        && let Some(ann) = st.doc.annotations.get(idx)
                        && let Some(hkind) = ann.hit_test_handle(pt, st.handle_rad_src())
                    {
                        if hkind == HandleKind::DeleteBtn {
                            st.doc.remove_at(idx);
                            st.selected_idx = None;
                            st.invalidate_doc();
                            let tr = st.settings.language.strings();
                            st.set_status(hwnd, tr.status_deleted);
                            return 0;
                        }
                        st.active_handle = Some(hkind);
                        st.edit_snapshot_taken = false;
                        SetCapture(hwnd);
                        return 0;
                    }

                    // 3b. Hit-test ANY existing annotation -> immediately select & start dragging to move!
                    if let Some(hit_idx) = st.doc.hit_test(pt, st.hit_pad_src()) {
                        st.selected_idx = Some(hit_idx);
                        st.moving_selected = true;
                        st.move_last_src = pt;
                        st.edit_snapshot_taken = false;
                        SetCapture(hwnd);
                        st.request_repaint(hwnd);
                        return 0;
                    }

                    // 3c. Clicked empty space -> create new annotation with active tool
                    st.selected_idx = None;
                    if st.tool == ToolKind::Step {
                        let num = st.doc.next_step_number();
                        let rad = ((st.doc.source.width.max(st.doc.source.height) as f32) * 0.017)
                            .clamp(15.0, 26.0);
                        st.doc.push(Annotation::Step {
                            pos: pt,
                            number: num,
                            color: st.current_color(),
                            radius: rad,
                        });
                        st.selected_idx = Some(st.doc.annotations.len().saturating_sub(1));
                        st.status_msg = None;
                        st.invalidate_doc();
                        st.request_repaint(hwnd);
                    } else if st.tool == ToolKind::Text {
                        st.typing = Some(TypingState {
                            pos: pt,
                            text: String::new(),
                            font_px: st.default_font_px,
                            color: st.current_color(),
                            style: st.settings.text_style,
                            original_ann: None,
                        });
                        st.request_repaint(hwnd);
                    } else {
                        st.drawing = true;
                        st.drag_start = pt;
                        st.drag_cur = pt;
                        st.pen_points.clear();
                        st.pen_smoothed = st.tool == ToolKind::Pen && is_shift_down();
                        st.pen_smooth_pos = pt;
                        if st.tool == ToolKind::Pen
                            || (st.tool == ToolKind::Cloud
                                && st.settings.cloud_mode == CloudMode::Freehand)
                        {
                            st.pen_points.push(pt);
                        }
                        SetCapture(hwnd);
                        st.request_repaint(hwnd);
                    }
                }
                0
            }
            WM_RBUTTONUP => {
                let mx = (lparam & 0xFFFF) as i16 as f32;
                let my = ((lparam >> 16) & 0xFFFF) as i16 as f32;
                if let Some(btn) = st
                    .buttons
                    .iter()
                    .find(|b| mx >= b.x && mx <= b.x + b.w && my >= b.y && my <= b.y + b.h)
                    .copied()
                {
                    match btn.action {
                        BtnAction::Save => st.do_save_as(hwnd),
                        BtnAction::Color(i) => {
                            if i < st.settings.palette.len()
                                && let Some(picked) =
                                    pick_custom_color(hwnd, st.settings.palette[i])
                            {
                                st.settings.palette[i] = picked;
                                st.settings.save();
                                st.color_idx = i;
                                if st.selected_idx.is_some() {
                                    st.recolor_selected(hwnd, picked);
                                }
                                st.set_status(hwnd, picked.to_hex());
                            }
                        }
                        BtnAction::AutoRedact => {
                            st.popup = Some(PopupState {
                                kind: PopupKind::Privacy,
                                anchor_x: btn.x + btn.w * 0.5,
                                anchor_y: btn.y + btn.h + 8.0 * st.scale,
                            });
                            st.request_repaint(hwnd);
                        }
                        BtnAction::Tool(
                            t @ (ToolKind::Arrow | ToolKind::Rect | ToolKind::Cloud),
                        ) => {
                            let kind = match t {
                                ToolKind::Arrow => PopupKind::Arrow,
                                ToolKind::Rect => PopupKind::Shape,
                                _ => PopupKind::Cloud,
                            };
                            st.tool = t;
                            st.crop_mode = false;
                            st.popup = Some(PopupState {
                                kind,
                                anchor_x: btn.x + btn.w * 0.5,
                                anchor_y: btn.y + btn.h + 8.0 * st.scale,
                            });
                            st.request_repaint(hwnd);
                        }
                        _ => {}
                    }
                    return 0;
                }
                // Right-click directly on an existing Arrow / Shape / Cloud on the canvas -> select & open its style popover!
                if !st.is_over_dock(mx, my)
                    && let Some(pt) = st.window_to_source(mx, my)
                    && let Some(idx) = st.doc.hit_test(pt, st.hit_pad_src())
                {
                    let kind_opt = match st.doc.annotations.get(idx) {
                        Some(Annotation::Arrow { .. }) => Some(PopupKind::Arrow),
                        Some(Annotation::Rect { .. }) => Some(PopupKind::Shape),
                        Some(Annotation::Cloud { .. } | Annotation::CloudFreehand { .. }) => {
                            Some(PopupKind::Cloud)
                        }
                        _ => None,
                    };
                    if let Some(kind) = kind_opt {
                        st.selected_idx = Some(idx);
                        st.crop_mode = false;
                        st.popup = Some(PopupState {
                            kind,
                            anchor_x: mx,
                            anchor_y: my + 10.0 * st.scale,
                        });
                        st.request_repaint(hwnd);
                        return 0;
                    }
                }
                if st.popup.is_some() {
                    st.popup = None;
                    st.hover_popup_btn = None;
                    st.request_repaint(hwnd);
                } else if st.is_inline()
                    && !st.is_over_dock(mx, my)
                    && st.window_to_source(mx, my).is_none()
                {
                    // Snipaste/Zalo quick cancel: right-click outside the selected region closes overlay!
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_LBUTTONUP => {
                if st
                    .inline
                    .as_ref()
                    .is_some_and(|i| i.resizing_edge.is_some())
                {
                    ReleaseCapture();
                    st.commit_inline_resize(hwnd);
                    return 0;
                }
                if st.active_handle.is_some() {
                    ReleaseCapture();
                    st.active_handle = None;
                    st.edit_snapshot_taken = false;
                    st.request_repaint(hwnd);
                    return 0;
                }
                if st.moving_selected {
                    ReleaseCapture();
                    st.moving_selected = false;
                    st.edit_snapshot_taken = false;
                    st.request_repaint(hwnd);
                    return 0;
                }
                if st.drawing {
                    ReleaseCapture();
                    let mx = (lparam & 0xFFFF) as i16 as f32;
                    let my = ((lparam >> 16) & 0xFFFF) as i16 as f32;
                    let shift = is_shift_down();
                    if st.crop_mode {
                        if let Some(raw_pt) = st.window_to_source(mx, my) {
                            st.drag_cur = if shift {
                                let sq = snap_square(st.drag_start, raw_pt);
                                PointF::new(
                                    sq.x.clamp(0.0, st.doc.source.width as f32),
                                    sq.y.clamp(0.0, st.doc.source.height as f32),
                                )
                            } else {
                                raw_pt
                            };
                        }
                        let r = RectI::from_points(
                            st.drag_start.x as i32,
                            st.drag_start.y as i32,
                            st.drag_cur.x as i32,
                            st.drag_cur.y as i32,
                        );
                        st.drawing = false;
                        if r.w >= 16 && r.h >= 16 && st.doc.crop(r) {
                            st.backdrop_cache = None;
                            st.selected_idx = None;
                            st.crop_mode = false;
                            st.invalidate_doc();
                            st.set_status(
                                hwnd,
                                format!("{}×{} px", st.doc.source.width, st.doc.source.height),
                            );
                        } else {
                            st.request_repaint(hwnd);
                        }
                        return 0;
                    }
                    let freehand_cloud =
                        st.tool == ToolKind::Cloud && st.settings.cloud_mode == CloudMode::Freehand;
                    if let Some(raw_pt) = st.window_to_source(mx, my) {
                        if st.tool == ToolKind::Pen {
                            let final_pt = if st.pen_smoothed {
                                st.pen_smooth_pos.lerp(raw_pt, 0.45)
                            } else {
                                raw_pt
                            };
                            st.drag_cur = final_pt;
                            if st.pen_points.last().is_none_or(|p| p.dist(final_pt) >= 1.5) {
                                st.pen_points.push(final_pt);
                            }
                        } else if freehand_cloud {
                            st.drag_cur = raw_pt;
                            if st.pen_points.last().is_none_or(|p| p.dist(raw_pt) >= 1.5) {
                                st.pen_points.push(raw_pt);
                            }
                        } else {
                            st.drag_cur = st.apply_snapped_endpoint(raw_pt, shift);
                        }
                    }
                    let committed = if freehand_cloud {
                        if st.pen_points.len() >= 3 {
                            st.build_preview()
                        } else {
                            None
                        }
                    } else if st.tool == ToolKind::Pen {
                        if st.pen_points.len() >= 2 {
                            st.build_preview()
                        } else {
                            None
                        }
                    } else if st.drag_start.dist(st.drag_cur) >= 6.0 {
                        st.build_preview()
                    } else {
                        None
                    };
                    st.drawing = false;
                    st.pen_smoothed = false;
                    st.pen_points.clear();
                    if let Some(ann) = committed {
                        st.doc.push(ann);
                        // Immediately select newly drawn Arrow/Frame/Highlight so its handles appear!
                        st.selected_idx = Some(st.doc.annotations.len().saturating_sub(1));
                        st.status_msg = None;
                        st.invalidate_doc();
                    }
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
                st.scale = (dpi as f32 / 96.0).clamp(1.0, 3.0);

                st.render_frame(hwnd, cw, ch);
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

fn select_tool(st: &mut EditorState, hwnd: HWND, tool: ToolKind) {
    st.tool = tool;
    st.crop_mode = false;
    st.popup = None;
    st.hover_popup_btn = None;
    st.status_msg = None;
    st.request_repaint(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;
    use shot_core::AspectPreset;

    #[test]
    fn export_waits_for_the_running_redact_scan() {
        let none = std::ptr::null_mut();
        let img = ImageBuf::new_solid(400, 300, Rgba::new(20, 20, 20, 255));
        let mut st = EditorState::new(img.clone()).unwrap();
        for (kind, call) in [
            (ExportKind::Copy, EditorState::do_copy as fn(&mut _, _)),
            (ExportKind::Pin, EditorState::do_pin),
            (ExportKind::Save, EditorState::do_save),
            (ExportKind::SaveAs, EditorState::do_save_as),
        ] {
            st.redact_running = true;
            call(&mut st, none);
            assert_eq!(st.pending_export, Some(kind));
            assert!(st.pending_pin.is_none() && !st.closed);
        }

        // Nothing found: the queued export is dropped so the user can look first.
        let done = RedactDone {
            scanned: img.clone(),
            res: Ok(vec![]),
        };
        st.finish_auto_redact(none, done);
        assert_eq!((st.pending_export, st.redact_running), (None, false));

        // A result for a region that has changed since is thrown away.
        let rect = RectI {
            x: 5,
            y: 5,
            w: 50,
            h: 20,
        };
        let old = ImageBuf::new_solid(300, 300, Rgba::new(20, 20, 20, 255));
        let done = |scanned| RedactDone {
            scanned,
            res: Ok(vec![(SensitiveKind::Email, rect)]),
        };
        st.finish_auto_redact(none, done(old));
        assert!(st.doc.annotations.is_empty() && st.redact_running);
        st.finish_auto_redact(none, done(img));
        assert_eq!(st.doc.annotations.len(), 1);
    }

    #[test]
    fn nested_loop_hands_quit_back_to_the_tray() {
        use windows_sys::Win32::UI::WindowsAndMessaging::PostQuitMessage;
        std::thread::spawn(|| unsafe {
            let mut msg: MSG = std::mem::zeroed();
            PostQuitMessage(0);
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
            crate::icon::forward_quit(&msg);
            // The outer loop must see it too (this would block forever otherwise).
            assert_eq!(GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0), 0);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn drag_commit_creates_all_drag_tools() {
        for tool in [
            ToolKind::Arrow,
            ToolKind::Rect,
            ToolKind::Cloud,
            ToolKind::Pen,
            ToolKind::Blur,
            ToolKind::Highlight,
        ] {
            let mut st =
                EditorState::new(ImageBuf::new_solid(400, 300, Rgba::new(20, 20, 20, 255)))
                    .unwrap();
            st.tool = tool;
            st.drawing = true;
            st.drag_start = PointF::new(20.0, 20.0);
            st.drag_cur = PointF::new(140.0, 90.0);
            st.pen_points = vec![st.drag_start, PointF::new(80.0, 50.0), st.drag_cur];
            let committed = st.build_preview();
            st.drawing = false;
            assert!(committed.is_some());
            st.doc.push(committed.unwrap());
            assert_eq!(st.doc.annotations.len(), 1);
        }
    }

    #[test]
    fn direct_note_manipulation_move_delete_undo_works() {
        let mut doc = Document::new(ImageBuf::new_solid(400, 300, Rgba::new(16, 18, 22, 255)));
        let (pw, ph, rgba) =
            render_text_pill_rgba("Line 1\nLine 2", Rgba::LIME, 22, TextNoteStyle::Glass);
        assert!(pw > 60 && ph > 40);
        doc.push(Annotation::Text {
            pos: PointF::new(50.0, 60.0),
            text: "Line 1\nLine 2".to_string(),
            color: Rgba::LIME,
            font_px: 22,
            style: TextNoteStyle::Glass,
            pill_w: pw,
            pill_h: ph,
            pill_rgba: rgba,
        });
        let hit = doc.hit_test(PointF::new(70.0, 75.0), 14.0);
        assert_eq!(hit, Some(0));

        doc.snapshot();
        doc.annotations[0].translate(40.0, 25.0);
        assert_eq!(doc.hit_test(PointF::new(110.0, 100.0), 14.0), Some(0));

        assert!(doc.remove_at(0));
        assert!(doc.annotations.is_empty());
        assert!(doc.undo());
        assert_eq!(doc.annotations.len(), 1);
    }

    #[test]
    fn coordinate_mapping_matches_under_wide_aspect() {
        let mut st =
            EditorState::new(ImageBuf::new_solid(600, 600, Rgba::new(20, 20, 20, 255))).unwrap();
        st.doc.beautify.enabled = true;
        st.doc.beautify.aspect = AspectPreset::Wide16x9;
        let (out_w, out_h, _, _) = st.doc.beautify.compute_layout(600, 600);
        st.canvas_ratio = 0.5;
        st.canvas_rect = (100.0, 80.0, out_w as f32 * 0.5, out_h as f32 * 0.5);

        let src = PointF::new(240.0, 180.0);
        let win = st.source_to_window(src);
        let back = st.window_to_source(win.x, win.y).unwrap();
        assert!((back.x - src.x).abs() < 0.5);
        assert!((back.y - src.y).abs() < 0.5);
    }

    #[test]
    fn shape_styles_and_crop_roundtrip_work() {
        let mut st =
            EditorState::new(ImageBuf::new_solid(500, 400, Rgba::new(16, 18, 22, 255))).unwrap();
        st.tool = ToolKind::Rect;
        for style in ShapeStyle::ALL {
            st.settings.shape_style = style;
            st.drawing = true;
            st.drag_start = PointF::new(50.0, 50.0);
            st.drag_cur = PointF::new(220.0, 180.0);
            let Some(Annotation::Rect { style: got, .. }) = st.build_preview() else {
                panic!("expected Rect annotation");
            };
            assert_eq!(got, style);
            st.drawing = false;
        }
        assert!(st.doc.crop(RectI {
            x: 40,
            y: 40,
            w: 300,
            h: 220,
        }));
        assert_eq!((st.doc.source.width, st.doc.source.height), (300, 220));
        assert!(st.doc.undo());
        assert_eq!((st.doc.source.width, st.doc.source.height), (500, 400));
    }

    #[test]
    fn inline_region_resize_clamps_cleanly() {
        let base = RectI {
            x: 100,
            y: 120,
            w: 400,
            h: 300,
        };
        let grown = EditorState::compute_resized_region(base, RegionHandle::BR, 80, 50, 1920, 1080);
        assert_eq!(
            grown,
            RectI {
                x: 100,
                y: 120,
                w: 480,
                h: 350
            }
        );
        let shifted =
            EditorState::compute_resized_region(base, RegionHandle::TL, -200, -200, 1920, 1080);
        assert_eq!(shifted.x, 0);
        assert_eq!(shifted.y, 0);
        assert_eq!(shifted.w, 500);
        assert_eq!(shifted.h, 420);
        let tiny = EditorState::compute_resized_region(base, RegionHandle::R, -999, 0, 1920, 1080);
        assert_eq!(tiny.w, 24);
    }
}
