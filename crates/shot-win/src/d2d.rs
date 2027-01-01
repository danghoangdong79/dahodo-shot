//! GPU-native Direct2D + DirectWrite + Windows 11 Live Acrylic/Mica Glass rendering layer
//! modeled directly after Smooth's visual craft (`Segoe UI Variable Text`, `Segoe Fluent Icons`,
//! hardware-accelerated rounded glass pills, smooth toggle switches, segmented controls, and handles).

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use shot_core::{
    ArrowStyle, CloudArcSize, CloudMode, Edge, ImageBuf, PointF, Rgba, ShapeStyle,
    build_cloud_scallops, build_freehand_cloud_scallops, default_arrow_ctrl, elbow_polyline,
};
use windows::Win32::Foundation::{BOOL, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT,
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_PROPERTIES, D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_CUSTOM, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINE_JOIN_ROUND,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PRESENT_OPTIONS_IMMEDIATELY,
    D2D1_QUADRATIC_BEZIER_SEGMENT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES, D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory,
    ID2D1HwndRenderTarget, ID2D1PathGeometry, ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteFont,
    IDWriteTextFormat,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CLOAK, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::Controls::MARGINS;
use windows::core::HSTRING;

#[derive(Clone, Copy, Debug)]
pub struct D2dColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl D2dColor {
    pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a,
        }
    }

    pub fn from_shot(c: Rgba, a: f32) -> Self {
        Self::rgba(c.r, c.g, c.b, a)
    }

    fn raw(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// Cloak/uncloak a window in DWM so we can finish GPU Direct2D Frame 0 BEFORE revealing it
/// (eliminates 100% of Win32 white-flash frames when opening Editor or Settings!).
pub fn set_window_cloaked(hwnd_raw: *mut c_void, cloaked: bool) {
    let hwnd = HWND(hwnd_raw);
    let val: i32 = if cloaked { 1 } else { 0 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &val as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

/// Set once Windows accepts the live blur (Windows 11 22H2 and later). Until then every window is
/// painted opaque: without the blur the see-through pixels show the bare desktop.
static LIVE_BLUR: AtomicBool = AtomicBool::new(false);
/// Set once Windows rounds the window corners itself (Windows 11).
static ROUND_CORNERS: AtomicBool = AtomicBool::new(false);

/// Try the Windows 10 look on a newer Windows: set `DAHODO_SHOT_WIN10_LOOK`.
fn force_win10_look() -> bool {
    std::env::var_os("DAHODO_SHOT_WIN10_LOOK").is_some()
}

/// Apply Windows 11 Smooth-grade frameless rounded Acrylic/Mica glass to an HWND.
pub fn enable_win11_glass_backdrop(hwnd_raw: *mut c_void) {
    let hwnd = HWND(hwnd_raw);
    let win10 = force_win10_look();
    unsafe {
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );

        // DWMWCP_ROUND = 2 (native crisp Win11 rounded corners)
        let round: u32 = if win10 { 1 } else { 2 };
        let rounded = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &round as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok();
        ROUND_CORNERS.store(rounded && !win10, Ordering::Relaxed);

        // Subtle dark obsidian glass border (lets our own 1px Smooth specular rim shine cleanly)
        let border: u32 = 0x0024_2220;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );

        // Extend DWM glass sheet over entire client area so alpha=0 pixels show live Acrylic!
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

        // DWMSBT_TRANSIENTWINDOW = 3 (True live Acrylic frosted blur behind the entire app!)
        // Older Windows refuses the attribute, which is how we know to paint opaque.
        let acrylic: u32 = if win10 { 1 } else { 3 };
        let blurred = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &acrylic as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok();
        LIVE_BLUR.store(blurred && !win10, Ordering::Relaxed);
    }
}

/// Apply crisp Windows 11 slightly rounded corners (`DWMWCP_ROUNDSMALL`) and a thin border
/// matching the user's selected `accent_color` to a pinned screenshot window.
/// Returns `true` when DWM handles the rounded corner & border chrome (Windows 11).
pub fn apply_win11_pin_chrome(hwnd_raw: *mut c_void, accent: Rgba) -> bool {
    let hwnd = HWND(hwnd_raw);
    unsafe {
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );

        // DWMWCP_ROUNDSMALL = 3 (modern subtle 4px rounded corners without clipping content)
        let round_small: u32 = 3;
        let corner_ok = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &round_small as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok();

        let colorref: u32 =
            ((accent.b as u32) << 16) | ((accent.g as u32) << 8) | (accent.r as u32);
        let border_ok = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &colorref as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok();

        corner_ok && border_ok
    }
}

pub struct D2dRenderer {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    fonts: Fonts,
    rt: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    round_stroke: ID2D1StrokeStyle,
    dashed_stroke: ID2D1StrokeStyle,
    formats: HashMap<(u32, u16, TextAlign, bool), IDWriteTextFormat>,
    canvas_bmp: Option<ID2D1Bitmap>,
    bg_bmp: Option<ID2D1Bitmap>,
    bmp_size: (u32, u32),
    rt_size: (u32, u32),
}

/// (vertical offset, extra width, colour) of the layer under a live mark.
fn underlay_of(edge: Edge) -> Option<(f32, f32, D2dColor)> {
    match edge {
        Edge::None => None,
        Edge::Shadow(k) => Some((2.4 * k, 3.0 * k, D2dColor::rgba(0, 0, 0, 0.35))),
        Edge::Halo(k) => Some((0.0, 2.5 * k, D2dColor::rgba(255, 255, 255, 0.92))),
    }
}

/// The Windows 11 fonts, or what Windows 10 has in their place. The icon codes are the same in both
/// icon fonts; an early Windows 10 may lack the newest ones, which get a close stand-in.
#[derive(Clone, Copy)]
struct Fonts {
    text: &'static str,
    icon: &'static str,
    stand_ins: &'static [(&'static str, &'static str)],
}

const WIN11_TEXT: &str = "Segoe UI Variable Text";
const WIN11_ICONS: &str = "Segoe Fluent Icons";
const WIN10_TEXT: &str = "Segoe UI";
const WIN10_ICONS: &str = "Segoe MDL2 Assets";
/// Region clip -> crop, pen stroke -> pencil.
const STAND_INS: &[(&str, &str)] = &[("\u{F407}", "\u{E7A8}"), ("\u{ED63}", "\u{E70F}")];

/// A regular font of the family, or `None` when it is not installed.
fn installed_font(dwrite: &IDWriteFactory, family: &str) -> Option<IDWriteFont> {
    unsafe {
        let mut fonts = None;
        dwrite.GetSystemFontCollection(&mut fonts, false).ok()?;
        let fonts = fonts?;
        let (mut index, mut exists) = (0u32, BOOL(0));
        fonts
            .FindFamilyName(&HSTRING::from(family), &mut index, &mut exists)
            .ok()?;
        if !exists.as_bool() {
            return None;
        }
        fonts
            .GetFontFamily(index)
            .ok()?
            .GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT(400),
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )
            .ok()
    }
}

fn pick_fonts(dwrite: &IDWriteFactory, win10: bool) -> Fonts {
    let has = |family| !win10 && installed_font(dwrite, family).is_some();
    let text = if has(WIN11_TEXT) {
        WIN11_TEXT
    } else {
        WIN10_TEXT
    };
    if has(WIN11_ICONS) {
        return Fonts {
            text,
            icon: WIN11_ICONS,
            stand_ins: &[],
        };
    }
    let complete = installed_font(dwrite, WIN10_ICONS).is_some_and(|f| {
        STAND_INS
            .iter()
            .flat_map(|(glyph, _)| glyph.chars())
            .all(|c| unsafe { f.HasCharacter(c as u32) }.is_ok_and(|b| b.as_bool()))
    });
    Fonts {
        text,
        icon: WIN10_ICONS,
        stand_ins: if complete { &[] } else { STAND_INS },
    }
}

struct SharedFactories {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    fonts: Fonts,
    round_stroke: ID2D1StrokeStyle,
    dashed_stroke: ID2D1StrokeStyle,
}

thread_local! {
    static SHARED_FACTORIES: std::cell::RefCell<Option<SharedFactories>> =
        const { std::cell::RefCell::new(None) };
}

fn get_or_init_factories() -> Result<SharedFactories, String> {
    SHARED_FACTORIES.with(|cell| {
        if let Some(ref f) = *cell.borrow() {
            return Ok(SharedFactories {
                factory: f.factory.clone(),
                dwrite: f.dwrite.clone(),
                fonts: f.fonts,
                round_stroke: f.round_stroke.clone(),
                dashed_stroke: f.dashed_stroke.clone(),
            });
        }
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;
            let fonts = pick_fonts(&dwrite, force_win10_look());
            let props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 1.0,
                ..Default::default()
            };
            let round_stroke = factory
                .CreateStrokeStyle(&props, None)
                .map_err(|e| format!("CreateStrokeStyle failed: {e}"))?;
            let dash_props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 1.0,
                dashStyle: D2D1_DASH_STYLE_CUSTOM,
                dashOffset: 0.0,
            };
            let dashes = [2.6f32, 2.0f32];
            let dashed_stroke = factory
                .CreateStrokeStyle(&dash_props, Some(&dashes))
                .map_err(|e| format!("CreateStrokeStyle(dashed) failed: {e}"))?;
            let created = SharedFactories {
                factory: factory.clone(),
                dwrite: dwrite.clone(),
                fonts,
                round_stroke: round_stroke.clone(),
                dashed_stroke: dashed_stroke.clone(),
            };
            *cell.borrow_mut() = Some(created);
            Ok(SharedFactories {
                factory,
                dwrite,
                fonts,
                round_stroke,
                dashed_stroke,
            })
        }
    })
}

/// Pre-initialize Direct2D and DirectWrite factories on the tray thread so the first
/// capture-to-editor transition does not pay cold COM initialization cost.
pub fn warm_up() {
    let _ = get_or_init_factories();
}

/// Name of the interface font this Windows has.
pub fn ui_font() -> &'static str {
    get_or_init_factories().map_or(WIN10_TEXT, |f| f.fonts.text)
}

/// Let go of the shared factories while Direct2D is still loaded. Left to the end of the process
/// they are released after its libraries are gone, and the exit code comes out as a failure.
pub fn release_shared() {
    SHARED_FACTORIES.with(|cell| cell.borrow_mut().take());
}

impl D2dRenderer {
    pub fn new() -> Result<Self, String> {
        let f = get_or_init_factories()?;
        Ok(Self {
            factory: f.factory,
            dwrite: f.dwrite,
            fonts: f.fonts,
            rt: None,
            brush: None,
            round_stroke: f.round_stroke,
            dashed_stroke: f.dashed_stroke,
            formats: HashMap::new(),
            canvas_bmp: None,
            bg_bmp: None,
            bmp_size: (0, 0),
            rt_size: (0, 0),
        })
    }

    pub fn ensure_target(&mut self, hwnd_raw: *mut c_void, w: u32, h: u32) -> Result<(), String> {
        let w = w.max(1);
        let h = h.max(1);
        if let Some(ref rt) = self.rt {
            if self.rt_size != (w, h) {
                unsafe {
                    let _ = rt.Resize(&D2D_SIZE_U {
                        width: w,
                        height: h,
                    });
                }
                self.rt_size = (w, h);
            }
            return Ok(());
        }

        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: HWND(hwnd_raw),
            pixelSize: D2D_SIZE_U {
                width: w,
                height: h,
            },
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };

        unsafe {
            let rt = self
                .factory
                .CreateHwndRenderTarget(&rt_props, &hwnd_props)
                .map_err(|e| format!("CreateHwndRenderTarget failed: {e}"))?;
            let brush = rt
                .CreateSolidColorBrush(&D2dColor::rgba(255, 255, 255, 1.0).raw(), None)
                .map_err(|e| format!("CreateSolidColorBrush failed: {e}"))?;
            self.rt = Some(rt);
            self.brush = Some(brush);
            self.rt_size = (w, h);
            self.canvas_bmp = None;
            self.bg_bmp = None;
        }
        Ok(())
    }

    pub fn draw_backdrop_bitmap(&self, x: f32, y: f32, w: f32, h: f32) {
        let (Some(rt), Some(bmp)) = (&self.rt, &self.bg_bmp) else {
            return;
        };
        let dst = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        unsafe {
            rt.DrawBitmap(
                bmp,
                Some(&dst),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    /// Upload opaque pre-converted BGRA8 pixels directly to the GPU backdrop bitmap (0 alloc/swap).
    pub fn upload_backdrop_bgra(&mut self, width: u32, height: u32, bgra: &[u8]) {
        let Some(ref rt) = self.rt else {
            return;
        };
        let expected = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if bgra.len() < expected || width == 0 || height == 0 {
            return;
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let pitch = width * 4;
        unsafe {
            if let Ok(bmp) = rt.CreateBitmap(
                D2D_SIZE_U { width, height },
                Some(bgra.as_ptr() as *const c_void),
                pitch,
                &props,
            ) {
                self.bg_bmp = Some(bmp);
            }
        }
    }

    pub fn has_backdrop(&self) -> bool {
        self.bg_bmp.is_some()
    }

    pub fn begin_frame_raw(&mut self) {
        if let Some(ref rt) = self.rt {
            unsafe {
                rt.BeginDraw();
                rt.Clear(Some(&D2dColor::rgba(0, 0, 0, 1.0).raw()));
            }
        }
    }

    pub fn upload_canvas(&mut self, img: &ImageBuf) {
        let Some(ref rt) = self.rt else {
            return;
        };
        // Convert straight RGBA8 -> premultiplied BGRA8 for GPU Direct2D bitmap
        let mut bgra = vec![0u8; img.data.len()];
        for (s, d) in img
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .zip(bgra.as_chunks_mut::<4>().0.iter_mut())
        {
            let a = s[3] as u16;
            d[0] = ((s[2] as u16 * a + 127) / 255) as u8;
            d[1] = ((s[1] as u16 * a + 127) / 255) as u8;
            d[2] = ((s[0] as u16 * a + 127) / 255) as u8;
            d[3] = s[3];
        }

        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let pitch = img.width * 4;
        unsafe {
            if let Ok(bmp) = rt.CreateBitmap(
                D2D_SIZE_U {
                    width: img.width,
                    height: img.height,
                },
                Some(bgra.as_ptr() as *const c_void),
                pitch,
                &props,
            ) {
                self.canvas_bmp = Some(bmp);
                self.bmp_size = (img.width, img.height);
            }
        }
    }

    pub fn begin_frame(&mut self) {
        if let Some(ref rt) = self.rt {
            let (rw, rh) = (self.rt_size.0 as f32, self.rt_size.1 as f32);
            unsafe {
                rt.BeginDraw();
                // 1. Clear to alpha=0 so Windows 11 Live Acrylic frosted blur renders underneath
                rt.Clear(Some(&D2dColor::rgba(0, 0, 0, 0.0).raw()));

                // 2. Smooth's exact smoked-obsidian dark glass gradient wash (from fursonek/smooth
                //    Palette::new dark tint: deep cool obsidian top -> deeper velvet bottom) so the
                //    window is rich dark smoked glass instead of Windows 11's pale gray Acrylic!
                //    Without the live blur, the same glass as an opaque dark sheet.
                let (top, bottom) = if LIVE_BLUR.load(Ordering::Relaxed) {
                    (
                        D2dColor::rgba(14, 17, 19, 0.60),
                        D2dColor::rgba(8, 10, 12, 0.74),
                    )
                } else {
                    rt.Clear(Some(&D2dColor::rgba(22, 25, 28, 1.0).raw()));
                    (
                        D2dColor::rgba(22, 25, 28, 1.0),
                        D2dColor::rgba(14, 16, 19, 1.0),
                    )
                };
                let stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: top.raw(),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: bottom.raw(),
                    },
                ];
                if let Ok(sc) =
                    rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    && let Ok(grad) = rt.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: D2D_POINT_2F { x: 0.0, y: 0.0 },
                            endPoint: D2D_POINT_2F { x: 0.0, y: rh },
                        },
                        None,
                        &sc,
                    )
                {
                    let rect = D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: rw,
                        bottom: rh,
                    };
                    rt.FillRectangle(&rect, &grad);
                }

                // 3. Smooth's crisp 1px outer specular glass rim (`Palette.rim = WHITE.alpha(0.14)`)
                if let Some(ref b) = self.brush {
                    b.SetColor(&D2dColor::rgba(255, 255, 255, 0.13).raw());
                    let radius = if ROUND_CORNERS.load(Ordering::Relaxed) {
                        8.0
                    } else {
                        0.0
                    };
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 0.5,
                            top: 0.5,
                            right: (rw - 0.5).max(1.0),
                            bottom: (rh - 0.5).max(1.0),
                        },
                        radiusX: radius,
                        radiusY: radius,
                    };
                    rt.DrawRoundedRectangle(&rr, b, 1.0, Some(&self.round_stroke));
                }
            }
        }
    }

    pub fn end_frame(&mut self) {
        let recreate = if let Some(ref rt) = self.rt {
            unsafe { rt.EndDraw(None, None).is_err() }
        } else {
            false
        };
        if recreate {
            self.rt = None;
            self.brush = None;
            self.canvas_bmp = None;
            self.bg_bmp = None;
        }
    }

    pub fn push_clip(&self, x: f32, y: f32, w: f32, h: f32) {
        if let Some(ref rt) = self.rt {
            let rect = D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            unsafe {
                rt.PushAxisAlignedClip(&rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            }
        }
    }

    pub fn pop_clip(&self) {
        if let Some(ref rt) = self.rt {
            unsafe {
                rt.PopAxisAlignedClip();
            }
        }
    }

    pub fn draw_canvas_bitmap(&self, x: f32, y: f32, w: f32, h: f32) {
        let (Some(rt), Some(bmp)) = (&self.rt, &self.canvas_bmp) else {
            return;
        };
        let dst = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        unsafe {
            rt.DrawBitmap(
                bmp,
                Some(&dst),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_rgba_overlay(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        img_w: u32,
        img_h: u32,
        rgba: &[u8],
    ) {
        let Some(ref rt) = self.rt else {
            return;
        };
        let mut bgra = vec![0u8; rgba.len()];
        for (s, d) in rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(bgra.as_chunks_mut::<4>().0.iter_mut())
        {
            let a = s[3] as u16;
            d[0] = ((s[2] as u16 * a + 127) / 255) as u8;
            d[1] = ((s[1] as u16 * a + 127) / 255) as u8;
            d[2] = ((s[0] as u16 * a + 127) / 255) as u8;
            d[3] = s[3];
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        unsafe {
            if let Ok(bmp) = rt.CreateBitmap(
                D2D_SIZE_U {
                    width: img_w,
                    height: img_h,
                },
                Some(bgra.as_ptr() as *const c_void),
                img_w * 4,
                &props,
            ) {
                let dst = D2D_RECT_F {
                    left: x,
                    top: y,
                    right: x + w,
                    bottom: y + h,
                };
                rt.DrawBitmap(
                    &bmp,
                    Some(&dst),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        }
    }

    fn set_color(&self, col: D2dColor) -> Option<&ID2D1SolidColorBrush> {
        let b = self.brush.as_ref()?;
        unsafe { b.SetColor(&col.raw()) };
        Some(b)
    }

    pub fn fill_rounded_rect(&self, x: f32, y: f32, w: f32, h: f32, rad: f32, col: D2dColor) {
        let (Some(rt), Some(b)) = (&self.rt, self.set_color(col)) else {
            return;
        };
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            },
            radiusX: rad,
            radiusY: rad,
        };
        unsafe { rt.FillRoundedRectangle(&rr, b) };
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stroke_rounded_rect(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rad: f32,
        col: D2dColor,
        stroke_w: f32,
    ) {
        let (Some(rt), Some(b)) = (&self.rt, self.set_color(col)) else {
            return;
        };
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            },
            radiusX: rad,
            radiusY: rad,
        };
        unsafe { rt.DrawRoundedRectangle(&rr, b, stroke_w, Some(&self.round_stroke)) };
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, col: D2dColor) {
        let (Some(rt), Some(b)) = (&self.rt, self.set_color(col)) else {
            return;
        };
        let el = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe { rt.FillEllipse(&el, b) };
    }

    pub fn stroke_circle(&self, cx: f32, cy: f32, r: f32, col: D2dColor, stroke_w: f32) {
        let (Some(rt), Some(b)) = (&self.rt, self.set_color(col)) else {
            return;
        };
        let el = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe { rt.DrawEllipse(&el, b, stroke_w, Some(&self.round_stroke)) };
    }

    pub fn draw_line(&self, p0: PointF, p1: PointF, col: D2dColor, stroke_w: f32) {
        let (Some(rt), Some(b)) = (&self.rt, self.set_color(col)) else {
            return;
        };
        unsafe {
            rt.DrawLine(
                D2D_POINT_2F { x: p0.x, y: p0.y },
                D2D_POINT_2F { x: p1.x, y: p1.y },
                b,
                stroke_w,
                Some(&self.round_stroke),
            );
        }
    }

    /// Draw a Smooth-style elevated floating glass pill/card with 2-layer ambient shadow & specular rim.
    pub fn draw_glass_surface(&self, x: f32, y: f32, w: f32, h: f32, rad: f32, scale: f32) {
        // Soft ambient + tight contact shadow (Smooth style)
        self.fill_rounded_rect(
            x - 2.0 * scale,
            y + 5.0 * scale,
            w + 4.0 * scale,
            h + 2.0 * scale,
            rad + 2.0 * scale,
            D2dColor::rgba(0, 0, 0, 0.34),
        );
        self.fill_rounded_rect(x, y + 2.0 * scale, w, h, rad, D2dColor::rgba(0, 0, 0, 0.42));
        // Deep smoked obsidian capsule body matching Smooth's floating islands
        self.fill_rounded_rect(x, y, w, h, rad, D2dColor::rgba(14, 17, 20, 0.78));
        // Crisp 1px Smooth specular rim (`Palette.rim = WHITE.alpha(0.16)`)
        self.stroke_rounded_rect(
            x + 0.5,
            y + 0.5,
            w - 1.0,
            h - 1.0,
            rad,
            D2dColor::rgba(255, 255, 255, 0.16),
            1.0 * scale.min(1.4),
        );
    }

    /// Draw a subtle Smooth-style inner grouped card (`card = WHITE.alpha(0.065)`, `line = WHITE.alpha(0.09)`).
    #[allow(dead_code)]
    pub fn draw_grouped_card(&self, x: f32, y: f32, w: f32, h: f32, rad: f32, scale: f32) {
        self.fill_rounded_rect(x, y, w, h, rad, D2dColor::rgba(255, 255, 255, 0.065));
        self.stroke_rounded_rect(
            x + 0.5,
            y + 0.5,
            w - 1.0,
            h - 1.0,
            rad,
            D2dColor::rgba(255, 255, 255, 0.09),
            1.0 * scale.min(1.3),
        );
    }

    /// Draw the distinct Dahodo Shot precision viewfinder badge (separate from Dahodo `d.`).
    pub fn draw_mini_viewfinder_logo(&self, x: f32, y: f32, sz: f32, accent: Rgba) {
        let rad = sz * 0.26;
        self.fill_rounded_rect(x, y, sz, sz, rad, D2dColor::rgba(20, 23, 30, 0.88));
        self.stroke_rounded_rect(
            x + 0.5,
            y + 0.5,
            sz - 1.0,
            sz - 1.0,
            rad,
            D2dColor::rgba(255, 255, 255, 0.18),
            1.0,
        );
        let m = sz * 0.25;
        let arm = sz * 0.19;
        let sw = (sz * 0.082).max(1.4);
        let c = D2dColor::rgba(244, 246, 250, 0.96);
        self.draw_line(
            PointF::new(x + m, y + m + arm),
            PointF::new(x + m, y + m),
            c,
            sw,
        );
        self.draw_line(
            PointF::new(x + m, y + m),
            PointF::new(x + m + arm, y + m),
            c,
            sw,
        );
        self.draw_line(
            PointF::new(x + sz - m - arm, y + m),
            PointF::new(x + sz - m, y + m),
            c,
            sw,
        );
        self.draw_line(
            PointF::new(x + sz - m, y + m),
            PointF::new(x + sz - m, y + m + arm),
            c,
            sw,
        );
        self.draw_line(
            PointF::new(x + m, y + sz - m - arm),
            PointF::new(x + m, y + sz - m),
            c,
            sw,
        );
        self.draw_line(
            PointF::new(x + m, y + sz - m),
            PointF::new(x + m + arm, y + sz - m),
            c,
            sw,
        );
        self.draw_line(
            PointF::new(x + sz - m - arm, y + sz - m),
            PointF::new(x + sz - m, y + sz - m),
            c,
            sw,
        );
        self.draw_line(
            PointF::new(x + sz - m, y + sz - m - arm),
            PointF::new(x + sz - m, y + sz - m),
            c,
            sw,
        );
        self.fill_circle(
            x + sz * 0.5,
            y + sz * 0.5,
            sz * 0.135,
            D2dColor::from_shot(accent, 1.0),
        );
    }

    /// Draw a Smooth toggle switch pill (luminous accent track + crisp high-contrast thumb).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_toggle_switch(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        on: bool,
        accent: Rgba,
        scale: f32,
    ) {
        let rad = h * 0.5;
        let track_col = if on {
            D2dColor::from_shot(accent, 0.96)
        } else {
            D2dColor::rgba(255, 255, 255, 0.14)
        };
        self.fill_rounded_rect(x, y, w, h, rad, track_col);
        if !on {
            self.stroke_rounded_rect(
                x + 0.5,
                y + 0.5,
                w - 1.0,
                h - 1.0,
                rad,
                D2dColor::rgba(255, 255, 255, 0.16),
                1.0,
            );
        }
        let thumb_r = (h * 0.5) - 3.0 * scale;
        let cx = if on { x + w - rad } else { x + rad };
        let cy = y + rad;
        let thumb_col = if on && accent.is_bright() {
            D2dColor::rgba(14, 16, 20, 0.96)
        } else {
            D2dColor::rgba(248, 250, 252, 0.96)
        };
        self.fill_circle(cx, cy, thumb_r.max(3.0), thumb_col);
    }

    /// Draw a Figma/CleanShot interactive drag handle (crisp white dot, or live Accent for midpoint).
    pub fn draw_handle(&self, cx: f32, cy: f32, scale: f32, accent: Option<Rgba>, hovered: bool) {
        let r = (if hovered { 6.2 } else { 5.0 }) * scale;
        self.fill_circle(
            cx,
            cy + 1.2 * scale,
            r + 1.5 * scale,
            D2dColor::rgba(0, 0, 0, 0.45),
        );
        let fill = match accent {
            Some(c) => D2dColor::from_shot(c, 1.0),
            None => D2dColor::rgba(248, 250, 252, 1.0),
        };
        self.fill_circle(cx, cy, r, fill);
        self.stroke_circle(cx, cy, r, D2dColor::rgba(16, 18, 24, 0.92), 1.6 * scale);
    }

    /// Halo or shadow under a live stroke, same idea as the export renderer.
    fn underlay(&self, geo: &ID2D1PathGeometry, width: f32, style: &ID2D1StrokeStyle, edge: Edge) {
        if let (Some(rt), Some(b), Some((_, extra, tint))) =
            (&self.rt, &self.brush, underlay_of(edge))
        {
            unsafe {
                b.SetColor(&tint.raw());
                rt.DrawGeometry(geo, b, width + extra, Some(style));
            }
        }
    }

    /// GPU-accelerated live arrow preview matching all 6 `shot-core` styles (`Sleek`, `Curved`,
    /// `Classic`, `Double`, `Dashed`, `Elbow`) + custom dragged `ctrl`!
    #[allow(clippy::too_many_arguments)]
    pub fn draw_live_arrow(
        &self,
        start: PointF,
        end: PointF,
        ctrl: Option<PointF>,
        col: Rgba,
        thickness: f32,
        style: ArrowStyle,
        edge: Edge,
    ) {
        let (Some(rt), Some(b)) = (&self.rt, &self.brush) else {
            return;
        };
        let dx = end.x - start.x;
        let dy = end.y - start.y;
        let len = (dx * dx + dy * dy).sqrt();
        if len < 4.0 {
            return;
        }

        let draw_filled_head = |tip: PointF, ux: f32, uy: f32, hlen: f32, hw: f32, under: bool| unsafe {
            let px = -uy;
            let py = ux;
            if let Ok(geo) = self.factory.CreatePathGeometry()
                && let Ok(sink) = geo.Open()
            {
                sink.BeginFigure(
                    D2D_POINT_2F { x: tip.x, y: tip.y },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
                sink.AddLine(D2D_POINT_2F {
                    x: tip.x - ux * hlen + px * hw,
                    y: tip.y - uy * hlen + py * hw,
                });
                sink.AddLine(D2D_POINT_2F {
                    x: tip.x - ux * (hlen * 0.76),
                    y: tip.y - uy * (hlen * 0.76),
                });
                sink.AddLine(D2D_POINT_2F {
                    x: tip.x - ux * hlen - px * hw,
                    y: tip.y - uy * hlen - py * hw,
                });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                let _ = sink.Close();
                if under {
                    self.underlay(&geo, 0.0, &self.round_stroke, edge);
                } else {
                    b.SetColor(&D2dColor::from_shot(col, 1.0).raw());
                    rt.FillGeometry(&geo, b, None);
                }
            }
        };

        // 1. Stepped 3-segment Z-Elbow (`──┐ │ └──→`) matching `shot-core` pixel-for-pixel
        if style == ArrowStyle::Elbow && dx.abs() >= 6.0 && dy.abs() >= 6.0 {
            let [p0, p1, p2, p3] = elbow_polyline(start, end, ctrl);
            let l1 = p0.dist(p1);
            let l2 = p1.dist(p2);
            let l3 = p2.dist(p3);
            let (tip_ux, tip_uy, tip_leg) = if l3 >= 4.0 {
                ((p3.x - p2.x) / l3, (p3.y - p2.y) / l3, l3)
            } else if l2 >= 4.0 {
                ((p2.x - p1.x) / l2, (p2.y - p1.y) / l2, l2)
            } else {
                (dx / len, dy / len, len)
            };
            let head_len = (thickness * 4.2).max(14.0).min(tip_leg.max(10.0) * 0.65);
            let head_w = head_len * 0.56;
            let shaft_end = PointF::new(
                p3.x - tip_ux * (head_len * 0.72),
                p3.y - tip_uy * (head_len * 0.72),
            );
            let f1 = if l1 >= 6.0 && l2 >= 6.0 {
                10.0f32.min(l1 * 0.40).min(l2 * 0.40)
            } else {
                0.0
            };
            let (u1x, u1y) = if l1 >= 1.0 {
                ((p1.x - p0.x) / l1, (p1.y - p0.y) / l1)
            } else {
                (0.0, 0.0)
            };
            let (u2x, u2y) = if l2 >= 1.0 {
                ((p2.x - p1.x) / l2, (p2.y - p1.y) / l2)
            } else {
                (0.0, 0.0)
            };
            let rem3 = p2.dist(shaft_end);
            let f2 = if l2 >= 6.0 && rem3 >= 6.0 {
                10.0f32.min((l2 - f1).max(0.0) * 0.48).min(rem3 * 0.45)
            } else {
                0.0
            };

            unsafe {
                if let Ok(shaft_geo) = self.factory.CreatePathGeometry()
                    && let Ok(sink) = shaft_geo.Open()
                {
                    sink.BeginFigure(D2D_POINT_2F { x: p0.x, y: p0.y }, D2D1_FIGURE_BEGIN_HOLLOW);
                    if f1 >= 2.0 {
                        sink.AddLine(D2D_POINT_2F {
                            x: p1.x - u1x * f1,
                            y: p1.y - u1y * f1,
                        });
                        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                            point1: D2D_POINT_2F { x: p1.x, y: p1.y },
                            point2: D2D_POINT_2F {
                                x: p1.x + u2x * f1,
                                y: p1.y + u2y * f1,
                            },
                        });
                    } else if l1 >= 1.0 {
                        sink.AddLine(D2D_POINT_2F { x: p1.x, y: p1.y });
                    }
                    if f2 >= 2.0 {
                        let u3x = (shaft_end.x - p2.x) / rem3;
                        let u3y = (shaft_end.y - p2.y) / rem3;
                        sink.AddLine(D2D_POINT_2F {
                            x: p2.x - u2x * f2,
                            y: p2.y - u2y * f2,
                        });
                        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                            point1: D2D_POINT_2F { x: p2.x, y: p2.y },
                            point2: D2D_POINT_2F {
                                x: p2.x + u3x * f2,
                                y: p2.y + u3y * f2,
                            },
                        });
                    } else if l2 >= 1.0 {
                        sink.AddLine(D2D_POINT_2F { x: p2.x, y: p2.y });
                    }
                    sink.AddLine(D2D_POINT_2F {
                        x: shaft_end.x,
                        y: shaft_end.y,
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    self.underlay(&shaft_geo, thickness, &self.round_stroke, edge);
                    draw_filled_head(p3, tip_ux, tip_uy, head_len, head_w, true);
                    b.SetColor(&D2dColor::from_shot(col, 1.0).raw());
                    rt.DrawGeometry(&shaft_geo, b, thickness.max(2.4), Some(&self.round_stroke));
                }
            }
            draw_filled_head(p3, tip_ux, tip_uy, head_len, head_w, false);
            return;
        }

        // 1b. Clean Line (no arrowhead, straight or bent via midpoint dot)
        if style == ArrowStyle::Line {
            unsafe {
                if let Ok(geo) = self.factory.CreatePathGeometry()
                    && let Ok(sink) = geo.Open()
                {
                    sink.BeginFigure(
                        D2D_POINT_2F {
                            x: start.x,
                            y: start.y,
                        },
                        D2D1_FIGURE_BEGIN_HOLLOW,
                    );
                    if let Some(c) = ctrl {
                        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                            point1: D2D_POINT_2F { x: c.x, y: c.y },
                            point2: D2D_POINT_2F { x: end.x, y: end.y },
                        });
                    } else {
                        sink.AddLine(D2D_POINT_2F { x: end.x, y: end.y });
                    }
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    self.underlay(&geo, thickness, &self.round_stroke, edge);
                    b.SetColor(&D2dColor::from_shot(col, 1.0).raw());
                    rt.DrawGeometry(&geo, b, thickness.max(2.4), Some(&self.round_stroke));
                }
            }
            return;
        }

        let eff_ctrl = match ctrl {
            Some(c) => Some(c),
            None if style == ArrowStyle::Curved => Some(default_arrow_ctrl(start, end)),
            None => None,
        };

        let (tux, tuy, sux, suy) = if let Some(c) = eff_ctrl {
            let tdx = end.x - c.x;
            let tdy = end.y - c.y;
            let tlen = (tdx * tdx + tdy * tdy).sqrt().max(1.0);
            let sdx = start.x - c.x;
            let sdy = start.y - c.y;
            let slen = (sdx * sdx + sdy * sdy).sqrt().max(1.0);
            (tdx / tlen, tdy / tlen, sdx / slen, sdy / slen)
        } else {
            (dx / len, dy / len, -dx / len, -dy / len)
        };
        let max_head = if style == ArrowStyle::Double {
            len * 0.36
        } else {
            len * 0.48
        };
        let head_len = (thickness * 4.4).max(14.0).min(max_head.max(4.0));
        let head_w = head_len * 0.56;
        let stroke_style = if style == ArrowStyle::Dashed {
            &self.dashed_stroke
        } else {
            &self.round_stroke
        };

        unsafe {
            let Ok(shaft_geo) = self.factory.CreatePathGeometry() else {
                return;
            };
            if let Ok(sink) = shaft_geo.Open() {
                let shaft_start = if style == ArrowStyle::Double {
                    PointF::new(
                        start.x - sux * (head_len * 0.72),
                        start.y - suy * (head_len * 0.72),
                    )
                } else {
                    start
                };
                let shaft_end = PointF::new(
                    end.x - tux * (head_len * 0.72),
                    end.y - tuy * (head_len * 0.72),
                );
                sink.BeginFigure(
                    D2D_POINT_2F {
                        x: shaft_start.x,
                        y: shaft_start.y,
                    },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                if let Some(c) = eff_ctrl {
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: D2D_POINT_2F { x: c.x, y: c.y },
                        point2: D2D_POINT_2F {
                            x: shaft_end.x,
                            y: shaft_end.y,
                        },
                    });
                } else {
                    sink.AddLine(D2D_POINT_2F {
                        x: shaft_end.x,
                        y: shaft_end.y,
                    });
                }
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
            }

            self.underlay(&shaft_geo, thickness, stroke_style, edge);
            draw_filled_head(end, tux, tuy, head_len, head_w, true);
            if style == ArrowStyle::Double {
                draw_filled_head(start, sux, suy, head_len, head_w, true);
            }
            b.SetColor(&D2dColor::from_shot(col, 1.0).raw());
            rt.DrawGeometry(&shaft_geo, b, thickness.max(2.4), Some(stroke_style));

            draw_filled_head(end, tux, tuy, head_len, head_w, false);
            if style == ArrowStyle::Double {
                draw_filled_head(start, sux, suy, head_len, head_w, false);
            }
        }
    }

    /// GPU-accelerated live Shape preview matching all 4 `ShapeStyle` variants (`Rect`, `Ellipse`,
    /// `DashedRect`, `FilledBox`) pixel-for-pixel with `shot-core`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_live_shape(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rad: f32,
        col: Rgba,
        thickness: f32,
        style: ShapeStyle,
        edge: Edge,
    ) {
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        let (Some(rt), Some(b)) = (&self.rt, &self.brush) else {
            return;
        };
        let stroke_w = thickness.max(2.2);
        let stroke_style = if style == ShapeStyle::DashedRect {
            &self.dashed_stroke
        } else {
            &self.round_stroke
        };

        if style == ShapeStyle::Triangle {
            self.draw_live_triangle(
                &[
                    PointF::new(x + w * 0.5, y),
                    PointF::new(x + w, y + h),
                    PointF::new(x, y + h),
                ],
                col,
                stroke_w,
                edge,
            );
            return;
        }
        if style == ShapeStyle::Ellipse {
            let el = D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: x + w * 0.5,
                    y: y + h * 0.5,
                },
                radiusX: w * 0.5,
                radiusY: h * 0.5,
            };
            unsafe {
                if let Some((dy, extra, tint)) = underlay_of(edge) {
                    let mut under = el;
                    under.point.y += dy;
                    b.SetColor(&tint.raw());
                    rt.DrawEllipse(&under, b, stroke_w + extra, Some(&self.round_stroke));
                }
                b.SetColor(&D2dColor::from_shot(col, 1.0).raw());
                rt.DrawEllipse(&el, b, stroke_w, Some(&self.round_stroke));
            }
            return;
        }

        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            },
            radiusX: rad,
            radiusY: rad,
        };
        unsafe {
            if let Some((dy, extra, tint)) = underlay_of(edge) {
                let mut under = rr;
                under.rect.top += dy;
                under.rect.bottom += dy;
                b.SetColor(&tint.raw());
                rt.DrawRoundedRectangle(&under, b, stroke_w + extra, Some(stroke_style));
            }
            if style == ShapeStyle::FilledBox {
                b.SetColor(&D2dColor::from_shot(col, 0.22).raw());
                rt.FillRoundedRectangle(&rr, b);
            }
            b.SetColor(&D2dColor::from_shot(col, 1.0).raw());
            rt.DrawRoundedRectangle(&rr, b, stroke_w, Some(stroke_style));
        }
    }

    /// Crisp vector preview icon for each of the 4 `ShapeStyle` variants inside `(x, y, w, h)`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_shape_style_glyph(
        &self,
        style: ShapeStyle,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        col: D2dColor,
        scale: f32,
    ) {
        let (Some(rt), Some(b)) = (&self.rt, self.set_color(col)) else {
            return;
        };
        let sw = (1.6 * scale).max(1.4);
        let pad_x = w * 0.22;
        let pad_y = h * 0.22;
        let rw = (w - pad_x * 2.0).max(6.0);
        let rh = (h - pad_y * 2.0).max(6.0);
        let rx = x + pad_x;
        let ry = y + pad_y;
        match style {
            ShapeStyle::Rect => {
                self.stroke_rounded_rect(rx, ry, rw, rh, 3.5 * scale, col, sw);
            }
            ShapeStyle::Ellipse => {
                let el = D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: rx + rw * 0.5,
                        y: ry + rh * 0.5,
                    },
                    radiusX: rw * 0.5,
                    radiusY: rh * 0.5,
                };
                unsafe { rt.DrawEllipse(&el, b, sw, Some(&self.round_stroke)) };
            }
            ShapeStyle::DashedRect => {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: rx,
                        top: ry,
                        right: rx + rw,
                        bottom: ry + rh,
                    },
                    radiusX: 3.5 * scale,
                    radiusY: 3.5 * scale,
                };
                unsafe { rt.DrawRoundedRectangle(&rr, b, sw, Some(&self.dashed_stroke)) };
            }
            ShapeStyle::FilledBox => {
                self.fill_rounded_rect(
                    rx,
                    ry,
                    rw,
                    rh,
                    3.5 * scale,
                    D2dColor {
                        r: col.r,
                        g: col.g,
                        b: col.b,
                        a: col.a * 0.30,
                    },
                );
                self.stroke_rounded_rect(rx, ry, rw, rh, 3.5 * scale, col, sw);
            }
            ShapeStyle::Triangle => unsafe {
                if let Ok(geo) = self.factory.CreatePathGeometry()
                    && let Ok(sink) = geo.Open()
                {
                    sink.BeginFigure(
                        D2D_POINT_2F {
                            x: rx + rw * 0.5,
                            y: ry,
                        },
                        D2D1_FIGURE_BEGIN_FILLED,
                    );
                    sink.AddLine(D2D_POINT_2F {
                        x: rx + rw,
                        y: ry + rh,
                    });
                    sink.AddLine(D2D_POINT_2F { x: rx, y: ry + rh });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    b.SetColor(
                        &D2dColor {
                            r: col.r,
                            g: col.g,
                            b: col.b,
                            a: col.a * 0.25,
                        }
                        .raw(),
                    );
                    rt.FillGeometry(&geo, b, None);
                    b.SetColor(&col.raw());
                    rt.DrawGeometry(&geo, b, sw, Some(&self.round_stroke));
                }
            },
        }
    }

    /// GPU-accelerated live Zigzag / Path arrow preview with rubber-band tip.
    pub fn draw_live_path(&self, pts: &[PointF], col: Rgba, thickness: f32, edge: Edge) {
        if pts.len() < 2 {
            return;
        }
        let (Some(rt), Some(b)) = (&self.rt, &self.brush) else {
            return;
        };
        let sw = thickness.max(2.6);
        let end = pts[pts.len() - 1];
        let prev = pts[pts.len() - 2];
        let dx = end.x - prev.x;
        let dy = end.y - prev.y;
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        let (ux, uy) = (dx / len, dy / len);
        let head_len = (sw * 4.2).max(14.0).min(len * 0.65);
        let head_w = head_len * 0.56;
        let shaft_end = PointF::new(
            end.x - ux * (head_len * 0.72),
            end.y - uy * (head_len * 0.72),
        );

        unsafe {
            let Ok(geo) = self.factory.CreatePathGeometry() else {
                return;
            };
            if let Ok(sink) = geo.Open() {
                sink.BeginFigure(
                    D2D_POINT_2F {
                        x: pts[0].x,
                        y: pts[0].y,
                    },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                for p in &pts[1..pts.len() - 1] {
                    sink.AddLine(D2D_POINT_2F { x: p.x, y: p.y });
                }
                let tip_end = if len > 4.0 { shaft_end } else { end };
                sink.AddLine(D2D_POINT_2F {
                    x: tip_end.x,
                    y: tip_end.y,
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
            }
            if let Some((_dy, extra, tint)) = underlay_of(edge) {
                b.SetColor(&tint.raw());
                rt.DrawGeometry(&geo, b, sw + extra, Some(&self.round_stroke));
            }
            b.SetColor(&D2dColor::from_shot(col, 1.0).raw());
            rt.DrawGeometry(&geo, b, sw, Some(&self.round_stroke));

            if len >= 4.0 {
                let (px, py) = (-uy, ux);
                let wing = PointF::new(end.x - ux * head_len, end.y - uy * head_len);
                let notch = PointF::new(
                    end.x - ux * (head_len * 0.72),
                    end.y - uy * (head_len * 0.72),
                );
                if let Ok(hgeo) = self.factory.CreatePathGeometry()
                    && let Ok(hsink) = hgeo.Open()
                {
                    hsink.BeginFigure(
                        D2D_POINT_2F { x: end.x, y: end.y },
                        D2D1_FIGURE_BEGIN_FILLED,
                    );
                    hsink.AddLine(D2D_POINT_2F {
                        x: wing.x + px * head_w,
                        y: wing.y + py * head_w,
                    });
                    hsink.AddLine(D2D_POINT_2F {
                        x: notch.x,
                        y: notch.y,
                    });
                    hsink.AddLine(D2D_POINT_2F {
                        x: wing.x - px * head_w,
                        y: wing.y - py * head_w,
                    });
                    hsink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = hsink.Close();
                    b.SetColor(&D2dColor::from_shot(col, 1.0).raw());
                    rt.FillGeometry(&hgeo, b, None);
                }
            }
        }
    }

    /// GPU-accelerated live 3-point Triangle preview.
    pub fn draw_live_triangle(&self, pts: &[PointF], col: Rgba, thickness: f32, edge: Edge) {
        if pts.len() < 2 {
            return;
        }
        let (Some(rt), Some(b)) = (&self.rt, &self.brush) else {
            return;
        };
        let sw = thickness.max(2.2);
        if pts.len() == 2 {
            self.draw_line(pts[0], pts[1], D2dColor::from_shot(col, 1.0), sw);
            return;
        }
        unsafe {
            let Ok(geo) = self.factory.CreatePathGeometry() else {
                return;
            };
            if let Ok(sink) = geo.Open() {
                sink.BeginFigure(
                    D2D_POINT_2F {
                        x: pts[0].x,
                        y: pts[0].y,
                    },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
                sink.AddLine(D2D_POINT_2F {
                    x: pts[1].x,
                    y: pts[1].y,
                });
                sink.AddLine(D2D_POINT_2F {
                    x: pts[2].x,
                    y: pts[2].y,
                });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                let _ = sink.Close();
            }
            if let Some((_dy, extra, tint)) = underlay_of(edge) {
                b.SetColor(&tint.raw());
                rt.DrawGeometry(&geo, b, sw + extra, Some(&self.round_stroke));
            }
            b.SetColor(&D2dColor::from_shot(col, 0.17).raw());
            rt.FillGeometry(&geo, b, None);
            b.SetColor(&D2dColor::from_shot(col, 1.0).raw());
            rt.DrawGeometry(&geo, b, sw, Some(&self.round_stroke));
        }
    }

    /// GPU-accelerated live Revision Cloud (`Khoanh mây`) preview matching `shot-core` pixel-for-pixel.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_live_cloud(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        arc_len: f32,
        col: Rgba,
        thickness: f32,
        edge: Edge,
    ) {
        let (Some(rt), Some(b)) = (&self.rt, &self.brush) else {
            return;
        };
        let (start, segs) = build_cloud_scallops(x, y, w, h, arc_len);
        if segs.is_empty() {
            return;
        }
        unsafe {
            let Ok(geo) = self.factory.CreatePathGeometry() else {
                return;
            };
            if let Ok(sink) = geo.Open() {
                sink.BeginFigure(
                    D2D_POINT_2F {
                        x: start.x,
                        y: start.y,
                    },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                for (c1, c2, end) in segs {
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: D2D_POINT_2F { x: c1.x, y: c1.y },
                        point2: D2D_POINT_2F { x: c2.x, y: c2.y },
                        point3: D2D_POINT_2F { x: end.x, y: end.y },
                    });
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                let _ = sink.Close();
            }
            self.underlay(&geo, thickness, &self.round_stroke, edge);
            b.SetColor(&D2dColor::from_shot(col, 1.0).raw());
            rt.DrawGeometry(&geo, b, thickness.max(2.2), Some(&self.round_stroke));
        }
    }

    /// GPU-accelerated live Freehand Revision Cloud (`Khoanh mây tự do`) preview matching `shot-core`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_live_freehand_cloud(
        &self,
        pts: &[PointF],
        arc_len: f32,
        col: Rgba,
        thickness: f32,
        edge: Edge,
        closed: bool,
    ) {
        let (Some(rt), Some(b)) = (&self.rt, &self.brush) else {
            return;
        };
        let (start, segs) = build_freehand_cloud_scallops(pts, arc_len, closed);
        if segs.is_empty() {
            return;
        }
        unsafe {
            let Ok(geo) = self.factory.CreatePathGeometry() else {
                return;
            };
            if let Ok(sink) = geo.Open() {
                sink.BeginFigure(
                    D2D_POINT_2F {
                        x: start.x,
                        y: start.y,
                    },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                for (c1, c2, end) in segs {
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: D2D_POINT_2F { x: c1.x, y: c1.y },
                        point2: D2D_POINT_2F { x: c2.x, y: c2.y },
                        point3: D2D_POINT_2F { x: end.x, y: end.y },
                    });
                }
                sink.EndFigure(if closed {
                    D2D1_FIGURE_END_CLOSED
                } else {
                    D2D1_FIGURE_END_OPEN
                });
                let _ = sink.Close();
            }
            self.underlay(&geo, thickness, &self.round_stroke, edge);
            b.SetColor(&D2dColor::from_shot(col, 1.0).raw());
            rt.DrawGeometry(&geo, b, thickness.max(2.2), Some(&self.round_stroke));
        }
    }

    /// Crisp vector 3x3 Mosaic / Pixelate checkerboard icon for the `Blur [X]` tool.
    pub fn draw_mosaic_icon(&self, x: f32, y: f32, sz: f32, col: D2dColor, scale: f32) {
        let pad = sz * 0.23;
        let inner = (sz - pad * 2.0).max(8.0);
        let gap = (1.3 * scale).max(1.0);
        let cell = ((inner - gap * 2.0) / 3.0).max(2.0);
        let ox = x + pad;
        let oy = y + pad;
        let rad = (1.1 * scale).min(cell * 0.3);
        let dim = D2dColor {
            r: col.r,
            g: col.g,
            b: col.b,
            a: col.a * 0.28,
        };
        for row in 0..3 {
            for col_i in 0..3 {
                let cx = ox + col_i as f32 * (cell + gap);
                let cy = oy + row as f32 * (cell + gap);
                let c = if (row + col_i) % 2 == 0 { col } else { dim };
                self.fill_rounded_rect(cx, cy, cell, cell, rad, c);
            }
        }
    }

    /// Crisp vector Shield icon for 1-Click Auto-Redact (`Shift+X`).
    pub fn draw_shield_redact_icon(&self, x: f32, y: f32, sz: f32, col: D2dColor, scale: f32) {
        let (Some(rt), Some(b)) = (&self.rt, self.set_color(col)) else {
            return;
        };
        let cx = x + sz * 0.5;
        let top = y + sz * 0.21;
        let bot = y + sz * 0.80;
        let hw = sz * 0.27;
        let mid_y = y + sz * 0.49;
        let sw = (1.55 * scale).max(1.35);
        unsafe {
            if let Ok(geo) = self.factory.CreatePathGeometry()
                && let Ok(sink) = geo.Open()
            {
                sink.BeginFigure(D2D_POINT_2F { x: cx, y: top }, D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLine(D2D_POINT_2F {
                    x: cx + hw,
                    y: top + sz * 0.08,
                });
                sink.AddLine(D2D_POINT_2F {
                    x: cx + hw,
                    y: mid_y,
                });
                sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F {
                        x: cx + hw * 0.92,
                        y: bot - sz * 0.08,
                    },
                    point2: D2D_POINT_2F { x: cx, y: bot },
                });
                sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F {
                        x: cx - hw * 0.92,
                        y: bot - sz * 0.08,
                    },
                    point2: D2D_POINT_2F {
                        x: cx - hw,
                        y: mid_y,
                    },
                });
                sink.AddLine(D2D_POINT_2F {
                    x: cx - hw,
                    y: top + sz * 0.08,
                });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                let _ = sink.Close();
                rt.DrawGeometry(&geo, b, sw, Some(&self.round_stroke));
            }
        }
        // Subtle 2-bar redaction stripe inside shield
        let bw = sz * 0.22;
        let bh = (1.6 * scale).max(1.3);
        self.fill_rounded_rect(cx - bw * 0.5, mid_y - 2.6 * scale, bw, bh, bh * 0.5, col);
        self.fill_rounded_rect(
            cx - bw * 0.34,
            mid_y + 1.4 * scale,
            bw * 0.68,
            bh,
            bh * 0.5,
            D2dColor {
                r: col.r,
                g: col.g,
                b: col.b,
                a: col.a * 0.65,
            },
        );
    }

    /// Crisp vector Text-Scan OCR icon (`[≡]`) for the Privacy popover.
    pub fn draw_ocr_text_icon(&self, x: f32, y: f32, sz: f32, col: D2dColor, scale: f32) {
        let m = sz * 0.23;
        let arm = sz * 0.16;
        let sw = (1.5 * scale).max(1.3);
        // 4 subtle viewfinder corners
        self.draw_line(
            PointF::new(x + m, y + m + arm),
            PointF::new(x + m, y + m),
            col,
            sw,
        );
        self.draw_line(
            PointF::new(x + m, y + m),
            PointF::new(x + m + arm, y + m),
            col,
            sw,
        );
        self.draw_line(
            PointF::new(x + sz - m - arm, y + m),
            PointF::new(x + sz - m, y + m),
            col,
            sw,
        );
        self.draw_line(
            PointF::new(x + sz - m, y + m),
            PointF::new(x + sz - m, y + m + arm),
            col,
            sw,
        );
        self.draw_line(
            PointF::new(x + m, y + sz - m - arm),
            PointF::new(x + m, y + sz - m),
            col,
            sw,
        );
        self.draw_line(
            PointF::new(x + m, y + sz - m),
            PointF::new(x + m + arm, y + sz - m),
            col,
            sw,
        );
        self.draw_line(
            PointF::new(x + sz - m - arm, y + sz - m),
            PointF::new(x + sz - m, y + sz - m),
            col,
            sw,
        );
        self.draw_line(
            PointF::new(x + sz - m, y + sz - m - arm),
            PointF::new(x + sz - m, y + sz - m),
            col,
            sw,
        );
        // 2 crisp text scan lines inside
        let lx = x + sz * 0.34;
        let lw = sz * 0.32;
        let cy = y + sz * 0.5;
        self.draw_line(
            PointF::new(lx, cy - 2.4 * scale),
            PointF::new(lx + lw, cy - 2.4 * scale),
            col,
            sw,
        );
        self.draw_line(
            PointF::new(lx, cy + 2.4 * scale),
            PointF::new(lx + lw * 0.72, cy + 2.4 * scale),
            col,
            sw,
        );
    }

    /// Crisp vector icon for Cloud mode (`Freehand` organic loop vs `Box` scalloped rectangle).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_cloud_mode_glyph(
        &self,
        mode: CloudMode,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        col: D2dColor,
        scale: f32,
    ) {
        let (Some(rt), Some(b)) = (&self.rt, self.set_color(col)) else {
            return;
        };
        let sw = (1.5 * scale).max(1.3);
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        match mode {
            CloudMode::Auto | CloudMode::Freehand => {
                // Organic curved freehand loop with scallops
                let rx = w * 0.28;
                let ry = h * 0.25;
                let pts = [
                    PointF::new(cx - rx, cy + ry * 0.2),
                    PointF::new(cx - rx * 0.5, cy - ry * 0.9),
                    PointF::new(cx + rx * 0.7, cy - ry * 0.7),
                    PointF::new(cx + rx, cy + ry * 0.35),
                    PointF::new(cx + rx * 0.1, cy + ry),
                ];
                let (start, segs) = build_freehand_cloud_scallops(&pts, 7.5 * scale, true);
                if !segs.is_empty() {
                    unsafe {
                        if let Ok(geo) = self.factory.CreatePathGeometry()
                            && let Ok(sink) = geo.Open()
                        {
                            sink.BeginFigure(
                                D2D_POINT_2F {
                                    x: start.x,
                                    y: start.y,
                                },
                                D2D1_FIGURE_BEGIN_HOLLOW,
                            );
                            for (c1, c2, end) in segs {
                                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                                    point1: D2D_POINT_2F { x: c1.x, y: c1.y },
                                    point2: D2D_POINT_2F { x: c2.x, y: c2.y },
                                    point3: D2D_POINT_2F { x: end.x, y: end.y },
                                });
                            }
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            let _ = sink.Close();
                            rt.DrawGeometry(&geo, b, sw, Some(&self.round_stroke));
                        }
                    }
                }
            }
            CloudMode::Box => {
                // Crisp rectangular scalloped cloud box
                let bw = w * 0.56;
                let bh = h * 0.50;
                let (start, segs) =
                    build_cloud_scallops(cx - bw * 0.5, cy - bh * 0.5, bw, bh, 7.2 * scale);
                if !segs.is_empty() {
                    unsafe {
                        if let Ok(geo) = self.factory.CreatePathGeometry()
                            && let Ok(sink) = geo.Open()
                        {
                            sink.BeginFigure(
                                D2D_POINT_2F {
                                    x: start.x,
                                    y: start.y,
                                },
                                D2D1_FIGURE_BEGIN_HOLLOW,
                            );
                            for (c1, c2, end) in segs {
                                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                                    point1: D2D_POINT_2F { x: c1.x, y: c1.y },
                                    point2: D2D_POINT_2F { x: c2.x, y: c2.y },
                                    point3: D2D_POINT_2F { x: end.x, y: end.y },
                                });
                            }
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            let _ = sink.Close();
                            rt.DrawGeometry(&geo, b, sw, Some(&self.round_stroke));
                        }
                    }
                }
            }
        }
    }

    /// Crisp vector icon for Cloud puff size (`Small`: 4 tight waves, `Medium`: 3 waves, `Large`: 2 bold waves).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_cloud_puff_glyph(
        &self,
        arc: CloudArcSize,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        col: D2dColor,
        scale: f32,
    ) {
        let (Some(rt), Some(b)) = (&self.rt, self.set_color(col)) else {
            return;
        };
        let n = match arc {
            CloudArcSize::Small => 4,
            CloudArcSize::Medium => 3,
            CloudArcSize::Large => 2,
        };
        let pad_x = w * 0.20;
        let x0 = x + pad_x;
        let span = (w - pad_x * 2.0).max(8.0);
        let seg = span / n as f32;
        let base_y = y + h * 0.64;
        let amp = (seg * 0.85).min(h * 0.44);
        let sw = (1.55 * scale).max(1.35);
        unsafe {
            if let Ok(geo) = self.factory.CreatePathGeometry()
                && let Ok(sink) = geo.Open()
            {
                sink.BeginFigure(D2D_POINT_2F { x: x0, y: base_y }, D2D1_FIGURE_BEGIN_HOLLOW);
                for i in 0..n {
                    let sx = x0 + i as f32 * seg;
                    let ex = sx + seg;
                    let mx = (sx + ex) * 0.5;
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: D2D_POINT_2F {
                            x: mx,
                            y: base_y - amp,
                        },
                        point2: D2D_POINT_2F { x: ex, y: base_y },
                    });
                }
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
                rt.DrawGeometry(&geo, b, sw, Some(&self.round_stroke));
            }
        }
    }

    /// Crisp vector toolbar glyph for the Revision Cloud (`Khoanh mây [C]`) tool.
    pub fn draw_cloud_icon(&self, x: f32, y: f32, sz: f32, col: D2dColor, scale: f32) {
        let (Some(rt), Some(b)) = (&self.rt, self.set_color(col)) else {
            return;
        };
        let cx = x + sz * 0.5;
        let cy = y + sz * 0.52;
        let r = sz * 0.28;
        let sw = (1.6 * scale).max(1.4);
        unsafe {
            if let Ok(geo) = self.factory.CreatePathGeometry()
                && let Ok(sink) = geo.Open()
            {
                // Clean 4-puff scalloped cloud icon
                sink.BeginFigure(
                    D2D_POINT_2F {
                        x: cx - r * 0.72,
                        y: cy + r * 0.48,
                    },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                // Left puff
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F {
                        x: cx - r * 1.32,
                        y: cy + r * 0.44,
                    },
                    point2: D2D_POINT_2F {
                        x: cx - r * 1.28,
                        y: cy - r * 0.46,
                    },
                    point3: D2D_POINT_2F {
                        x: cx - r * 0.52,
                        y: cy - r * 0.42,
                    },
                });
                // Top center puff
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F {
                        x: cx - r * 0.38,
                        y: cy - r * 1.12,
                    },
                    point2: D2D_POINT_2F {
                        x: cx + r * 0.52,
                        y: cy - r * 1.08,
                    },
                    point3: D2D_POINT_2F {
                        x: cx + r * 0.62,
                        y: cy - r * 0.36,
                    },
                });
                // Right puff
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F {
                        x: cx + r * 1.32,
                        y: cy - r * 0.32,
                    },
                    point2: D2D_POINT_2F {
                        x: cx + r * 1.28,
                        y: cy + r * 0.48,
                    },
                    point3: D2D_POINT_2F {
                        x: cx + r * 0.68,
                        y: cy + r * 0.48,
                    },
                });
                // Bottom gentle scallop closing back to start
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F {
                        x: cx + r * 0.32,
                        y: cy + r * 0.76,
                    },
                    point2: D2D_POINT_2F {
                        x: cx - r * 0.36,
                        y: cy + r * 0.76,
                    },
                    point3: D2D_POINT_2F {
                        x: cx - r * 0.72,
                        y: cy + r * 0.48,
                    },
                });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                let _ = sink.Close();
                rt.DrawGeometry(&geo, b, sw, Some(&self.round_stroke));
            }
        }
    }

    /// Draw a crisp miniature visual preview of any of the 6 `ArrowStyle` variants inside `(x, y, w, h)`
    /// (used in both the Editor contextual Arrow micro-bar and the dedicated Settings window!).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_arrow_style_glyph(
        &self,
        style: ArrowStyle,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        col: D2dColor,
        scale: f32,
    ) {
        let (Some(rt), Some(b)) = (&self.rt, self.set_color(col)) else {
            return;
        };
        let sw = (1.65 * scale).max(1.4);
        let pad_x = w * 0.22;
        let pad_y = h * 0.28;
        let x0 = x + pad_x;
        let x1 = x + w - pad_x;
        let y_mid = y + h * 0.5;
        let y_top = y + pad_y;
        let y_bot = y + h - pad_y;
        let ah = (4.2 * scale).min(w * 0.20).min(h * 0.26);

        let draw_tip_right = |tip_x: f32, tip_y: f32| {
            self.draw_line(
                PointF::new(tip_x - ah, tip_y - ah * 0.75),
                PointF::new(tip_x, tip_y),
                col,
                sw,
            );
            self.draw_line(
                PointF::new(tip_x - ah, tip_y + ah * 0.75),
                PointF::new(tip_x, tip_y),
                col,
                sw,
            );
        };
        let draw_tip_left = |tip_x: f32, tip_y: f32| {
            self.draw_line(
                PointF::new(tip_x + ah, tip_y - ah * 0.75),
                PointF::new(tip_x, tip_y),
                col,
                sw,
            );
            self.draw_line(
                PointF::new(tip_x + ah, tip_y + ah * 0.75),
                PointF::new(tip_x, tip_y),
                col,
                sw,
            );
        };

        match style {
            ArrowStyle::Sleek => {
                // Diagonal bold sleek arrow
                self.draw_line(
                    PointF::new(x0, y_bot),
                    PointF::new(x1, y_top),
                    col,
                    sw * 1.15,
                );
                self.draw_line(
                    PointF::new(x1 - ah * 1.15, y_top),
                    PointF::new(x1, y_top),
                    col,
                    sw * 1.15,
                );
                self.draw_line(
                    PointF::new(x1, y_top + ah * 1.15),
                    PointF::new(x1, y_top),
                    col,
                    sw * 1.15,
                );
            }
            ArrowStyle::Curved => unsafe {
                if let Ok(geo) = self.factory.CreatePathGeometry()
                    && let Ok(sink) = geo.Open()
                {
                    sink.BeginFigure(D2D_POINT_2F { x: x0, y: y_bot }, D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: D2D_POINT_2F {
                            x: x0 + (x1 - x0) * 0.15,
                            y: y_top - ah * 0.35,
                        },
                        point2: D2D_POINT_2F { x: x1, y: y_top },
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    rt.DrawGeometry(&geo, b, sw, Some(&self.round_stroke));
                }
                draw_tip_right(x1, y_top);
            },
            ArrowStyle::Line => {
                // Clean diagonal line with zero arrowhead
                self.draw_line(PointF::new(x0, y_bot), PointF::new(x1, y_top), col, sw);
            }
            ArrowStyle::Double => {
                self.draw_line(PointF::new(x0, y_mid), PointF::new(x1, y_mid), col, sw);
                draw_tip_right(x1, y_mid);
                draw_tip_left(x0, y_mid);
            }
            ArrowStyle::Dashed => unsafe {
                if let Ok(geo) = self.factory.CreatePathGeometry()
                    && let Ok(sink) = geo.Open()
                {
                    sink.BeginFigure(D2D_POINT_2F { x: x0, y: y_mid }, D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddLine(D2D_POINT_2F {
                        x: x1 - ah * 0.4,
                        y: y_mid,
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    rt.DrawGeometry(&geo, b, sw, Some(&self.dashed_stroke));
                }
                draw_tip_right(x1, y_mid);
            },
            ArrowStyle::Elbow => {
                let cx = x0 + (x1 - x0) * 0.52;
                self.draw_line(PointF::new(x0, y_top), PointF::new(cx, y_top), col, sw);
                self.draw_line(PointF::new(cx, y_top), PointF::new(cx, y_bot), col, sw);
                self.draw_line(PointF::new(cx, y_bot), PointF::new(x1, y_bot), col, sw);
                draw_tip_right(x1, y_bot);
            }
            ArrowStyle::Path => {
                let p0 = PointF::new(x0, y_bot);
                let p1 = PointF::new(x0 + (x1 - x0) * 0.32, y_top + (y_bot - y_top) * 0.20);
                let p2 = PointF::new(x0 + (x1 - x0) * 0.62, y_top + (y_bot - y_top) * 0.78);
                let p3 = PointF::new(x1, y_top);
                self.draw_line(p0, p1, col, sw);
                self.draw_line(p1, p2, col, sw);
                self.draw_line(p2, p3, col, sw);
                self.draw_line(PointF::new(p3.x - ah * 1.1, p3.y + ah * 0.15), p3, col, sw);
                self.draw_line(PointF::new(p3.x - ah * 0.15, p3.y + ah * 1.1), p3, col, sw);
            }
        }
    }

    pub fn draw_live_pen(&self, pts: &[PointF], col: Rgba, thickness: f32) {
        if pts.len() < 2 {
            return;
        }
        let (Some(rt), Some(b)) = (&self.rt, &self.brush) else {
            return;
        };
        unsafe {
            let Ok(geo) = self.factory.CreatePathGeometry() else {
                return;
            };
            if let Ok(sink) = geo.Open() {
                sink.BeginFigure(
                    D2D_POINT_2F {
                        x: pts[0].x,
                        y: pts[0].y,
                    },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                for p in &pts[1..] {
                    sink.AddLine(D2D_POINT_2F { x: p.x, y: p.y });
                }
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
            }
            b.SetColor(&D2dColor::from_shot(col, 1.0).raw());
            rt.DrawGeometry(&geo, b, thickness.max(2.4), Some(&self.round_stroke));
        }
    }

    fn get_format(
        &mut self,
        size_px: f32,
        weight: u16,
        align: TextAlign,
        is_icon: bool,
    ) -> Option<IDWriteTextFormat> {
        let key = ((size_px * 10.0).round() as u32, weight, align, is_icon);
        if let Some(fmt) = self.formats.get(&key) {
            return Some(fmt.clone());
        }
        let family = if is_icon {
            HSTRING::from(self.fonts.icon)
        } else {
            HSTRING::from(self.fonts.text)
        };
        let locale = HSTRING::from("en-US");
        unsafe {
            let fmt = self
                .dwrite
                .CreateTextFormat(
                    &family,
                    None,
                    DWRITE_FONT_WEIGHT(weight as i32),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size_px.max(8.0),
                    &locale,
                )
                .ok()?;
            let ta: DWRITE_TEXT_ALIGNMENT = match align {
                TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            };
            let _ = fmt.SetTextAlignment(ta);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            self.formats.insert(key, fmt.clone());
            Some(fmt)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        size_px: f32,
        weight: u16,
        align: TextAlign,
        col: D2dColor,
    ) {
        let Some(fmt) = self.get_format(size_px, weight, align, false) else {
            return;
        };
        let (Some(rt), Some(b)) = (&self.rt, self.set_color(col)) else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        let rect = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        unsafe {
            rt.DrawText(
                &wide,
                &fmt,
                &rect,
                b,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Draw a `Segoe Fluent Icons` glyph (`Segoe MDL2 Assets` on Windows 10) centered in `(x, y, w, h)`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_fluent_icon(
        &mut self,
        glyph: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        size_px: f32,
        col: D2dColor,
    ) {
        let Some(fmt) = self.get_format(size_px, 400, TextAlign::Center, true) else {
            return;
        };
        let (Some(rt), Some(b)) = (&self.rt, self.set_color(col)) else {
            return;
        };
        let glyph = self
            .fonts
            .stand_ins
            .iter()
            .find(|(missing, _)| *missing == glyph)
            .map_or(glyph, |(_, close)| close);
        let wide: Vec<u16> = glyph.encode_utf16().collect();
        let rect = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        unsafe {
            rt.DrawText(
                &wide,
                &fmt,
                &rect,
                b,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shot_core::ImageBuf;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WNDCLASSW, WS_POPUP,
    };

    /// Every icon the app draws must exist in the font Windows 10 falls back to.
    #[test]
    fn windows_10_icon_font_covers_every_icon() {
        let dwrite: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.unwrap();
        let fonts = pick_fonts(&dwrite, true);
        assert_eq!((fonts.text, fonts.icon), (WIN10_TEXT, WIN10_ICONS));
        let font =
            installed_font(&dwrite, fonts.icon).expect("Segoe MDL2 Assets is part of Windows");
        let has = |c: char| unsafe { font.HasCharacter(c as u32) }.unwrap().as_bool();
        let mut seen = 0;
        for src in [
            include_str!("editor.rs"),
            include_str!("settings_win.rs"),
            include_str!("tray.rs"),
        ] {
            for part in src.split("\"\\u{").skip(1) {
                let code = part.split('}').next().unwrap();
                let c = char::from_u32(u32::from_str_radix(code, 16).unwrap()).unwrap();
                if !('\u{E000}'..='\u{F8FF}').contains(&c) {
                    continue;
                }
                seen += 1;
                let drawn = fonts
                    .stand_ins
                    .iter()
                    .find(|(missing, _)| missing.starts_with(c))
                    .map_or(c, |(_, close)| close.chars().next().unwrap());
                assert!(has(drawn), "U+{code} is missing");
            }
        }
        assert!(seen >= 15, "found only {seen} icons");
    }

    #[test]
    fn d2d_create_resize_upload_and_render_never_crashes() {
        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let cls: Vec<u16> = "DahodoShotD2dTestCls\0".encode_utf16().collect();
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(DefWindowProcW),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: cls.as_ptr(),
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                0,
                cls.as_ptr(),
                cls.as_ptr(),
                WS_POPUP,
                0,
                0,
                640,
                480,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            assert!(!hwnd.is_null());

            let mut d2d = D2dRenderer::new().expect("d2d init");
            let img = ImageBuf::new_solid(400, 300, Rgba::new(20, 24, 32, 255));

            for (w, h) in [(640, 480), (1280, 720), (3840, 2400), (800, 600)] {
                d2d.ensure_target(hwnd, w, h).expect("ensure_target");
                d2d.upload_canvas(&img);
                d2d.begin_frame();
                d2d.draw_canvas_bitmap(20.0, 20.0, 400.0, 300.0);
                d2d.draw_glass_surface(10.0, 10.0, 200.0, 44.0, 22.0, 1.0);
                d2d.draw_grouped_card(10.0, 64.0, 200.0, 120.0, 14.0, 1.0);
                d2d.draw_mini_viewfinder_logo(14.0, 14.0, 22.0, Rgba::LIME);
                d2d.draw_cloud_icon(50.0, 14.0, 28.0, D2dColor::rgba(255, 255, 255, 1.0), 1.0);
                d2d.draw_mosaic_icon(82.0, 14.0, 28.0, D2dColor::rgba(255, 255, 255, 1.0), 1.0);
                d2d.draw_shield_redact_icon(
                    114.0,
                    14.0,
                    28.0,
                    D2dColor::rgba(255, 255, 255, 1.0),
                    1.0,
                );
                d2d.draw_ocr_text_icon(146.0, 14.0, 28.0, D2dColor::rgba(255, 255, 255, 1.0), 1.0);
                d2d.draw_cloud_mode_glyph(
                    CloudMode::Freehand,
                    180.0,
                    14.0,
                    32.0,
                    24.0,
                    D2dColor::rgba(255, 255, 255, 1.0),
                    1.0,
                );
                d2d.draw_cloud_mode_glyph(
                    CloudMode::Box,
                    216.0,
                    14.0,
                    32.0,
                    24.0,
                    D2dColor::rgba(255, 255, 255, 1.0),
                    1.0,
                );
                d2d.draw_cloud_puff_glyph(
                    CloudArcSize::Small,
                    252.0,
                    14.0,
                    30.0,
                    24.0,
                    D2dColor::rgba(255, 255, 255, 1.0),
                    1.0,
                );
                d2d.draw_cloud_puff_glyph(
                    CloudArcSize::Medium,
                    286.0,
                    14.0,
                    30.0,
                    24.0,
                    D2dColor::rgba(255, 255, 255, 1.0),
                    1.0,
                );
                d2d.draw_cloud_puff_glyph(
                    CloudArcSize::Large,
                    320.0,
                    14.0,
                    30.0,
                    24.0,
                    D2dColor::rgba(255, 255, 255, 1.0),
                    1.0,
                );
                d2d.draw_live_cloud(
                    60.0,
                    80.0,
                    180.0,
                    90.0,
                    32.0,
                    Rgba::CORAL,
                    3.5,
                    Edge::Shadow(1.0),
                );
                d2d.push_clip(0.0, 0.0, w as f32, h as f32);
                d2d.draw_live_freehand_cloud(
                    &[
                        PointF::new(50.0, 50.0),
                        PointF::new(150.0, 60.0),
                        PointF::new(140.0, 140.0),
                        PointF::new(40.0, 120.0),
                    ],
                    30.0,
                    Rgba::LIME,
                    3.2,
                    Edge::Halo(1.0),
                    true,
                );
                d2d.pop_clip();
                for (i, style) in ArrowStyle::ALL.iter().enumerate() {
                    let y = 100.0 + i as f32 * 28.0;
                    d2d.draw_live_arrow(
                        PointF::new(40.0, y),
                        PointF::new(220.0, y + 18.0),
                        None,
                        Rgba::LIME,
                        4.0,
                        *style,
                        Edge::Halo(1.0),
                    );
                    d2d.draw_arrow_style_glyph(
                        *style,
                        240.0,
                        y,
                        32.0,
                        22.0,
                        D2dColor::rgba(255, 255, 255, 1.0),
                        1.0,
                    );
                }
                for (i, shape) in ShapeStyle::ALL.iter().enumerate() {
                    let y = 100.0 + i as f32 * 40.0;
                    d2d.draw_live_shape(
                        300.0,
                        y,
                        80.0,
                        30.0,
                        8.0,
                        Rgba::CORAL,
                        3.0,
                        *shape,
                        Edge::Halo(1.0),
                    );
                    d2d.draw_shape_style_glyph(
                        *shape,
                        400.0,
                        y,
                        28.0,
                        24.0,
                        D2dColor::rgba(255, 255, 255, 1.0),
                        1.0,
                    );
                }
                d2d.draw_handle(120.0, 120.0, 1.0, Some(Rgba::LIME), true);
                d2d.draw_handle(150.0, 120.0, 1.0, None, false);
                d2d.draw_text(
                    "Test",
                    10.0,
                    10.0,
                    100.0,
                    30.0,
                    13.0,
                    600,
                    TextAlign::Center,
                    D2dColor::rgba(255, 255, 255, 1.0),
                );
                d2d.end_frame();
            }

            DestroyWindow(hwnd);
        }
    }
}
