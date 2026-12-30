//! Pure data model for Dahodo Shot v0.5: direct-manipulation handles, bendable curved arrows,
//! frosted-glass multi-line text notes, and studio framing.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const RED: Self = Self::new(229, 72, 77, 255); // #E5484D (first swatch, reads on paper and on dark UIs)
    pub const BLUE: Self = Self::new(31, 143, 224, 255); // #1F8FE0
    pub const CORAL: Self = Self::new(255, 91, 61, 255); // #FF5B3D
    pub const AMBER: Self = Self::new(245, 158, 11, 255); // #F59E0B
    pub const MINT: Self = Self::new(74, 222, 128, 255); // #4ADE80
    pub const LIME: Self = Self::new(212, 245, 74, 255); // #D4F54A
    pub const CYAN: Self = Self::new(56, 189, 248, 255); // #38BDF8
    pub const VIOLET: Self = Self::new(192, 132, 252, 255); // #C084FC
    pub const IVORY: Self = Self::new(244, 245, 246, 255); // #F4F5F6
    pub const INK: Self = Self::new(24, 26, 32, 255); // #181A20 (crisp on white docs/PDFs)

    pub const PALETTE: [Self; 7] = [
        Self::RED,
        Self::AMBER,
        Self::MINT,
        Self::BLUE,
        Self::VIOLET,
        Self::IVORY,
        Self::INK,
    ];

    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    pub fn from_hex(s: &str) -> Option<Self> {
        let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
        if hex.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Self::new(r, g, b, 255))
    }

    pub fn is_bright(self) -> bool {
        let luma = 0.299 * self.r as f32 + 0.587 * self.g as f32 + 0.114 * self.b as f32;
        luma > 165.0
    }

    pub fn is_very_dark(self) -> bool {
        let luma = 0.299 * self.r as f32 + 0.587 * self.g as f32 + 0.114 * self.b as f32;
        luma < 52.0
    }
}

/// Selectable UI accent color for Dahodo Shot (tints sidebar ring, toggles, Copy CTA & viewfinder dot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccentColor {
    Mint,
    Lime,
    Sky,
    Amber,
    Coral,
    Ivory,
}

impl AccentColor {
    pub const ALL: [Self; 6] = [
        Self::Mint,
        Self::Lime,
        Self::Sky,
        Self::Amber,
        Self::Coral,
        Self::Ivory,
    ];

    pub fn rgba(self) -> Rgba {
        match self {
            Self::Mint => Rgba::new(74, 222, 128, 255), // #4ADE80 (Smooth emerald-mint)
            Self::Lime => Rgba::LIME,                   // #D4F54A
            Self::Sky => Rgba::CYAN,                    // #38BDF8
            Self::Amber => Rgba::new(251, 191, 36, 255), // #FBBF24
            Self::Coral => Rgba::CORAL,                 // #FF5B3D
            Self::Ivory => Rgba::IVORY,                 // #F4F5F6
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Mint => "mint",
            Self::Lime => "lime",
            Self::Sky => "sky",
            Self::Amber => "amber",
            Self::Coral => "coral",
            Self::Ivory => "ivory",
        }
    }

    pub fn from_code(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "lime" => Self::Lime,
            "sky" => Self::Sky,
            "amber" => Self::Amber,
            "coral" => Self::Coral,
            "ivory" | "white" => Self::Ivory,
            _ => Self::Mint,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointF {
    pub x: f32,
    pub y: f32,
}

impl PointF {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn dist(self, other: Self) -> f32 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
        }
    }
}

/// Evaluate a quadratic Bezier curve at parameter t in [0, 1].
pub fn quad_bezier(p0: PointF, ctrl: PointF, p1: PointF, t: f32) -> PointF {
    let u = 1.0 - t;
    PointF::new(
        u * u * p0.x + 2.0 * u * t * ctrl.x + t * t * p1.x,
        u * u * p0.y + 2.0 * u * t * ctrl.y + t * t * p1.y,
    )
}

/// Compute the default organic curve control point for a Curved arrow (clear, unmistakable arc).
pub fn default_arrow_ctrl(start: PointF, end: PointF) -> PointF {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let ux = dx / len;
    let uy = dy / len;
    let bend = (len * 0.24).clamp(18.0, 96.0);
    let sign = if dx >= 0.0 { -1.0 } else { 1.0 };
    PointF::new(
        (start.x + end.x) * 0.5 - uy * bend * sign,
        (start.y + end.y) * 0.5 + ux * bend * sign,
    )
}

/// Compute the 4 vertices `[start, p1, p2, end]` of a clean 3-segment stepped Z-elbow connector
/// (`──┐ │ └──→` when horizontal-dominant, or vertical-first when vertical-dominant).
pub fn elbow_polyline(start: PointF, end: PointF, ctrl: Option<PointF>) -> [PointF; 4] {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    if dx.abs() >= dy.abs() {
        let mid_x = ctrl.map(|c| c.x).unwrap_or((start.x + end.x) * 0.5);
        [
            start,
            PointF::new(mid_x, start.y),
            PointF::new(mid_x, end.y),
            end,
        ]
    } else {
        let mid_y = ctrl.map(|c| c.y).unwrap_or((start.y + end.y) * 0.5);
        [
            start,
            PointF::new(start.x, mid_y),
            PointF::new(end.x, mid_y),
            end,
        ]
    }
}

/// Visual midpoint of an elbow connector (sits directly on the middle segment so dragging slides the bend).
pub fn elbow_mid_handle(start: PointF, end: PointF, ctrl: Option<PointF>) -> PointF {
    let [_, p1, p2, _] = elbow_polyline(start, end, ctrl);
    p1.lerp(p2, 0.5)
}

/// Given start, end, and the desired visual midpoint on the curve (at t=0.5), solve for quadratic control point.
pub fn ctrl_from_curve_mid(start: PointF, end: PointF, mid: PointF) -> PointF {
    PointF::new(
        2.0 * mid.x - 0.5 * (start.x + end.x),
        2.0 * mid.y - 0.5 * (start.y + end.y),
    )
}

/// Snap an endpoint to the nearest 45-degree increment (0°, 45°, 90°, ...) when holding Shift.
pub fn snap_angle_45(start: PointF, cur: PointF) -> PointF {
    let dx = cur.x - start.x;
    let dy = cur.y - start.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 {
        return cur;
    }
    let angle = dy.atan2(dx);
    let step = std::f32::consts::FRAC_PI_4;
    let snapped = (angle / step).round() * step;
    PointF::new(start.x + snapped.cos() * len, start.y + snapped.sin() * len)
}

/// Snap a rectangle endpoint to a perfect 1:1 square when holding Shift.
pub fn snap_square(start: PointF, cur: PointF) -> PointF {
    let dx = cur.x - start.x;
    let dy = cur.y - start.y;
    let side = dx.abs().max(dy.abs());
    let sx = if dx < 0.0 { -1.0 } else { 1.0 };
    let sy = if dy < 0.0 { -1.0 } else { 1.0 };
    PointF::new(start.x + sx * side, start.y + sy * side)
}

/// Chaikin corner-cutting curve smoother — turns shaky mouse freehand drags into silky curves.
pub fn smooth_polyline(points: &[PointF], iterations: usize) -> Vec<PointF> {
    if points.len() <= 2 {
        return points.to_vec();
    }
    let mut pts = points.to_vec();
    for _ in 0..iterations {
        if pts.len() <= 2 {
            break;
        }
        let mut next = Vec::with_capacity(pts.len() * 2);
        next.push(pts[0]);
        for w in pts.windows(2) {
            let p0 = w[0];
            let p1 = w[1];
            next.push(PointF::new(
                0.75 * p0.x + 0.25 * p1.x,
                0.75 * p0.y + 0.25 * p1.y,
            ));
            next.push(PointF::new(
                0.25 * p0.x + 0.75 * p1.x,
                0.25 * p0.y + 0.75 * p1.y,
            ));
        }
        next.push(*pts.last().unwrap());
        pts = next;
    }
    pts
}

fn dist_to_segment(p: PointF, a: PointF, b: PointF) -> f32 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let l2 = dx * dx + dy * dy;
    if l2 < 1e-4 {
        return p.dist(a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0);
    p.dist(PointF::new(a.x + t * dx, a.y + t * dy))
}

/// Rotate `p` around `center` by `angle` radians (clockwise in screen coordinates).
pub fn rotate_point(p: PointF, center: PointF, angle: f32) -> PointF {
    let (s, c) = angle.sin_cos();
    let dx = p.x - center.x;
    let dy = p.y - center.y;
    PointF::new(center.x + dx * c - dy * s, center.y + dx * s + dy * c)
}

pub fn rect_center(rect: RectI) -> PointF {
    PointF::new(
        rect.x as f32 + rect.w as f32 * 0.5,
        rect.y as f32 + rect.h as f32 * 0.5,
    )
}

/// World-space `[TL, TR, BL, BR]` corners of a rectangle rotated around its center.
pub fn rect_corners_rotated(rect: RectI, angle: f32) -> [PointF; 4] {
    let x0 = rect.x as f32;
    let y0 = rect.y as f32;
    let x1 = (rect.x + rect.w) as f32;
    let y1 = (rect.y + rect.h) as f32;
    let raw = [
        PointF::new(x0, y0),
        PointF::new(x1, y0),
        PointF::new(x0, y1),
        PointF::new(x1, y1),
    ];
    if angle.abs() < 1e-4 {
        return raw;
    }
    let c = rect_center(rect);
    raw.map(|p| rotate_point(p, c, angle))
}

/// Where control handles may go: `unit` is one screen unit in picture pixels, so handles keep the
/// same distance on screen at every zoom, and `width` x `height` is the picture, outside of which
/// nothing can be clicked.
#[derive(Clone, Copy, Debug)]
pub struct HandleSpace {
    pub unit: f32,
    pub width: f32,
    pub height: f32,
}

impl HandleSpace {
    /// Edge of the shape to rotation knob. Twice the 12 unit grab radius, so the edge and a
    /// triangle's tip stay free.
    const KNOB_GAP: f32 = 24.0;
    /// Kept clear along the border, where the capture region has its own handles.
    const KNOB_MARGIN: f32 = 10.0;

    fn has_room(&self, p: PointF) -> bool {
        let m = Self::KNOB_MARGIN * self.unit;
        p.x >= m && p.y >= m && p.x <= self.width - m && p.y <= self.height - m
    }

    fn clamp(&self, p: PointF) -> PointF {
        PointF::new(
            p.x.clamp(0.0, self.width.max(0.0)),
            p.y.clamp(0.0, self.height.max(0.0)),
        )
    }
}

/// Snap a rotation angle (radians): 15° steps with Shift, gentle ~2.5° snap to 0°/90°/180°/270° otherwise.
pub fn snap_rotation_angle(raw: f32, shift: bool) -> f32 {
    if shift {
        let step = std::f32::consts::PI / 12.0; // 15° snap
        (raw / step).round() * step
    } else {
        let q = std::f32::consts::FRAC_PI_2;
        let nearest = (raw / q).round() * q;
        if (raw - nearest).abs() < 0.044 {
            nearest
        } else {
            raw
        }
    }
}

fn drag_rotated_box_corner(rect: &mut RectI, angle: f32, k: HandleKind, pt: PointF, shift: bool) {
    let (mut x0, mut y0, mut x1, mut y1) = (
        rect.x as f32,
        rect.y as f32,
        (rect.x + rect.w) as f32,
        (rect.y + rect.h) as f32,
    );
    let anchor = match k {
        HandleKind::RectTL => PointF::new(x1, y1),
        HandleKind::RectTR => PointF::new(x0, y1),
        HandleKind::RectBL => PointF::new(x1, y0),
        HandleKind::RectBR => PointF::new(x0, y0),
        _ => PointF::new(x0, y0),
    };
    if angle.abs() >= 1e-4 {
        let c = rect_center(*rect);
        let lp = rotate_point(pt, c, -angle);
        let p = if shift { snap_square(anchor, lp) } else { lp };
        match k {
            HandleKind::RectTL => {
                x0 = p.x;
                y0 = p.y;
            }
            HandleKind::RectTR => {
                x1 = p.x;
                y0 = p.y;
            }
            HandleKind::RectBL => {
                x0 = p.x;
                y1 = p.y;
            }
            HandleKind::RectBR => {
                x1 = p.x;
                y1 = p.y;
            }
            _ => {}
        }
        let nw = (x1 - x0).abs().max(8.0);
        let nh = (y1 - y0).abs().max(8.0);
        let new_c_local = PointF::new((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        let new_c_world = rotate_point(new_c_local, c, angle);
        *rect = RectI {
            x: (new_c_world.x - nw * 0.5).round() as i32,
            y: (new_c_world.y - nh * 0.5).round() as i32,
            w: nw.round() as i32,
            h: nh.round() as i32,
        };
    } else {
        let p = if shift { snap_square(anchor, pt) } else { pt };
        match k {
            HandleKind::RectTL => {
                x0 = p.x;
                y0 = p.y;
            }
            HandleKind::RectTR => {
                x1 = p.x;
                y0 = p.y;
            }
            HandleKind::RectBL => {
                x0 = p.x;
                y1 = p.y;
            }
            HandleKind::RectBR => {
                x1 = p.x;
                y1 = p.y;
            }
            _ => {}
        }
        *rect = RectI::from_points(
            x0.round() as i32,
            y0.round() as i32,
            x1.round() as i32,
            y1.round() as i32,
        );
    }
}

fn box_hit_test(rect: RectI, angle: f32, pt: PointF, pad: f32, filled: bool) -> bool {
    let lp = if angle.abs() >= 1e-4 {
        rotate_point(pt, rect_center(rect), -angle)
    } else {
        pt
    };
    if filled {
        return lp.x >= rect.x as f32 - pad * 0.4
            && lp.x <= (rect.x + rect.w) as f32 + pad * 0.4
            && lp.y >= rect.y as f32 - pad * 0.4
            && lp.y <= (rect.y + rect.h) as f32 + pad * 0.4;
    }
    let x0 = rect.x as f32;
    let y0 = rect.y as f32;
    let x1 = (rect.x + rect.w) as f32;
    let y1 = (rect.y + rect.h) as f32;
    let p = pad * 1.15;
    let inside_outer = lp.x >= x0 - p && lp.x <= x1 + p && lp.y >= y0 - p && lp.y <= y1 + p;
    let inside_inner = lp.x > x0 + p && lp.x < x1 - p && lp.y > y0 + p && lp.y < y1 - p;
    inside_outer && !inside_inner
}

fn point_in_triangle(p: PointF, a: PointF, b: PointF, c: PointF) -> bool {
    let sign = |p1: PointF, p2: PointF, p3: PointF| {
        (p1.x - p3.x) * (p2.y - p3.y) - (p2.x - p3.x) * (p1.y - p3.y)
    };
    let d1 = sign(p, a, b);
    let d2 = sign(p, b, c);
    let d3 = sign(p, c, a);
    let has_neg = (d1 < 0.0) || (d2 < 0.0) || (d3 < 0.0);
    let has_pos = (d1 > 0.0) || (d2 > 0.0) || (d3 > 0.0);
    !(has_neg && has_pos)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrokeSize {
    Thin,
    Medium,
    Bold,
}

impl StrokeSize {
    pub fn label(self) -> &'static str {
        match self {
            Self::Thin => "S",
            Self::Medium => "M",
            Self::Bold => "L",
        }
    }

    pub fn multiplier(self) -> f32 {
        match self {
            Self::Thin => 0.72,
            Self::Medium => 1.0,
            Self::Bold => 1.40,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowStyle {
    Sleek,
    Curved,
    Line,
    Double,
    Dashed,
    Elbow,
    Path,
}

impl ArrowStyle {
    pub const ALL: [Self; 7] = [
        Self::Sleek,
        Self::Curved,
        Self::Line,
        Self::Double,
        Self::Dashed,
        Self::Elbow,
        Self::Path,
    ];

    pub fn next(self) -> Self {
        match self {
            Self::Sleek => Self::Curved,
            Self::Curved => Self::Line,
            Self::Line => Self::Double,
            Self::Double => Self::Dashed,
            Self::Dashed => Self::Elbow,
            Self::Elbow => Self::Path,
            Self::Path => Self::Sleek,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sleek => "Arrow",
            Self::Curved => "Curved",
            Self::Line => "Line",
            Self::Double => "Double",
            Self::Dashed => "Dashed",
            Self::Elbow => "Elbow",
            Self::Path => "Path",
        }
    }
}

/// Distinct shape styles for the Shape `[R]` tool (selectable via right-click popover or Settings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeStyle {
    Rect,
    Ellipse,
    DashedRect,
    FilledBox,
    Triangle,
}

impl ShapeStyle {
    pub const ALL: [Self; 5] = [
        Self::Rect,
        Self::Ellipse,
        Self::DashedRect,
        Self::FilledBox,
        Self::Triangle,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Rect => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::DashedRect => "Dashed",
            Self::FilledBox => "Filled",
            Self::Triangle => "Triangle",
        }
    }
}

/// Drawing mode for Revision Cloud (`Khoanh mây`): Freehand loop (AutoCAD `REVCLOUD`) or rectangular Box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudMode {
    /// Read the gesture: a straight drag gives a box, going round gives a loop
    Auto,
    Freehand,
    Box,
}

impl CloudMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Freehand => "Freehand",
            Self::Box => "Box",
        }
    }
}

/// Arc puff size for Revision Cloud (`Khoanh mây`) annotations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudArcSize {
    Small,
    Medium,
    Large,
}

impl CloudArcSize {
    pub fn label(self) -> &'static str {
        match self {
            Self::Small => "Compact",
            Self::Medium => "Medium",
            Self::Large => "Bold",
        }
    }

    /// Puff length for a cloud of `w` x `h` image pixels on a screen scaled by `k` (1.0 = 96 DPI).
    /// Small clouds get smaller puffs so they still read as a cloud, huge ones never turn into lace.
    pub fn arc_px(self, k: f32, w: f32, h: f32) -> f32 {
        let base = match self {
            Self::Small => 16.0,
            Self::Medium => 23.0,
            Self::Large => 32.0,
        } * k;
        base.min(w.min(h) * 0.42)
            .max((w + h) * 2.0 / 90.0)
            .max(7.0 * k)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextNoteStyle {
    /// Light card over light pixels, Glass over dark ones (resolved when the note is placed)
    Auto,
    /// White card, dark text, border in the annotation colour
    Light,
    /// Translucent frosted glass blurring the real screenshot pixels behind the card
    Glass,
    /// Pure borderless crisp typography with soft drop shadow (100% see-through)
    Plain,
    /// High-contrast opaque obsidian card with accent stripe
    Solid,
}

impl TextNoteStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Light => "Light",
            Self::Glass => "Glass",
            Self::Plain => "Plain",
            Self::Solid => "Solid",
        }
    }

    pub fn resolve(self, on_light: bool) -> Self {
        match self {
            Self::Auto if on_light => Self::Light,
            Self::Auto => Self::Glass,
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RectI {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl RectI {
    pub fn from_points(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        let left = x0.min(x1);
        let top = y0.min(y1);
        Self {
            x: left,
            y: top,
            w: (x0 - x1).abs(),
            h: (y0 - y1).abs(),
        }
    }

    pub fn inflate(self, pad: i32) -> Self {
        Self {
            x: self.x - pad,
            y: self.y - pad,
            w: self.w + pad * 2,
            h: self.h + pad * 2,
        }
    }

    pub fn clamp(self, max_w: u32, max_h: u32) -> Self {
        let mw = max_w as i32;
        let mh = max_h as i32;
        let x0 = self.x.clamp(0, mw);
        let y0 = self.y.clamp(0, mh);
        let x1 = (self.x + self.w).clamp(0, mw);
        let y1 = (self.y + self.h).clamp(0, mh);
        Self {
            x: x0,
            y: y0,
            w: (x1 - x0).max(0),
            h: (y1 - y0).max(0),
        }
    }

    pub fn is_empty(self) -> bool {
        self.w <= 0 || self.h <= 0
    }
}

#[derive(Clone, Debug)]
pub struct ImageBuf {
    pub width: u32,
    pub height: u32,
    /// Straight RGBA8 pixels, length == width * height * 4
    pub data: Vec<u8>,
}

impl ImageBuf {
    pub fn new_solid(width: u32, height: u32, color: Rgba) -> Self {
        let mut data = vec![0u8; (width as usize) * (height as usize) * 4];
        for px in data.as_chunks_mut::<4>().0 {
            px[0] = color.r;
            px[1] = color.g;
            px[2] = color.b;
            px[3] = color.a;
        }
        Self {
            width,
            height,
            data,
        }
    }

    pub fn from_rgba(width: u32, height: u32, data: Vec<u8>) -> Self {
        assert_eq!(data.len(), (width as usize) * (height as usize) * 4);
        Self {
            width,
            height,
            data,
        }
    }

    pub fn crop(&self, rect: RectI) -> Self {
        let r = rect.clamp(self.width, self.height);
        if r.is_empty() {
            return Self::new_solid(1, 1, Rgba::new(0, 0, 0, 255));
        }
        let rw = r.w as usize;
        let rh = r.h as usize;
        let sw = self.width as usize;
        let mut out = vec![0u8; rw * rh * 4];
        for row in 0..rh {
            let src_off = ((r.y as usize + row) * sw + r.x as usize) * 4;
            let dst_off = row * rw * 4;
            out[dst_off..dst_off + rw * 4].copy_from_slice(&self.data[src_off..src_off + rw * 4]);
        }
        Self {
            width: r.w as u32,
            height: r.h as u32,
            data: out,
        }
    }
}

impl ImageBuf {
    /// True when the area is mostly light (paper, documents, drawings). Sampled on a coarse grid.
    pub fn is_light_area(&self, (x, y, w, h): (f32, f32, f32, f32)) -> bool {
        const N: usize = 24;
        let (iw, ih) = (self.width as usize, self.height as usize);
        if iw == 0 || ih == 0 {
            return false;
        }
        let at = |from: f32, len: f32, i: usize, max: usize| {
            ((from + len * (i as f32 + 0.5) / N as f32).max(0.0) as usize).min(max - 1)
        };
        let mut light = 0;
        for r in 0..N {
            for c in 0..N {
                let o = (at(y, h, r, ih) * iw + at(x, w, c, iw)) * 4;
                let p = &self.data[o..o + 3];
                let luma = 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
                light += (luma > 160.0) as usize;
            }
        }
        light * 2 >= N * N
    }

    /// How much is going on in an area, 0.0 (one flat colour) to about 1.0. Used to keep notes off
    /// text and drawing lines.
    pub fn busyness(&self, (x, y, w, h): (f32, f32, f32, f32)) -> f32 {
        const COLS: usize = 72;
        const ROWS: usize = 24;
        let mut shades = [0u32; 16];
        for r in 0..ROWS {
            for c in 0..COLS {
                let px = x + w * (c as f32 + 0.5) / COLS as f32;
                let py = y + h * (r as f32 + 0.5) / ROWS as f32;
                let px = (px.max(0.0) as usize).min(self.width.max(1) as usize - 1);
                let py = (py.max(0.0) as usize).min(self.height.max(1) as usize - 1);
                let o = (py * self.width as usize + px) * 4;
                let p = &self.data[o..o + 3];
                let luma = (p[0] as u32 * 77 + p[1] as u32 * 151 + p[2] as u32 * 28) >> 8;
                shades[(luma >> 4) as usize] += 1;
            }
        }
        let flat = shades.iter().max().copied().unwrap_or(0);
        1.0 - flat as f32 / (COLS * ROWS) as f32
    }

    pub fn is_light(&self) -> bool {
        self.is_light_area((0.0, 0.0, self.width as f32, self.height as f32))
    }
}

/// How a mark is lifted off the pixels behind it. The value is the screen scale (1.0 = 96 DPI).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    None,
    /// Soft dark shadow, for dark screenshots
    Shadow(f32),
    /// Thin white outline, for paper: keeps marks readable across drawing lines without dirtying them
    Halo(f32),
}

/// What a cloud gesture turned out to be.
#[derive(Clone, Debug, PartialEq)]
pub enum CloudShape {
    Box(RectI),
    Loop(Vec<PointF>),
}

/// Read a cloud drag. `path` is everything the pointer went through and `min_side` the smallest
/// useful box side, so a quick swipe along a text line still gives a cloud around that line.
pub fn read_cloud_gesture(
    path: &[PointF],
    start: PointF,
    cur: PointF,
    mode: CloudMode,
    min_side: f32,
) -> CloudShape {
    let looped = match mode {
        CloudMode::Box => false,
        CloudMode::Freehand => path.len() >= 3,
        CloudMode::Auto => goes_round(path, start, cur, min_side),
    };
    if looped {
        return CloudShape::Loop(tidy_loop(path, min_side * 0.5));
    }
    let (mut x0, mut x1) = (start.x.min(cur.x), start.x.max(cur.x));
    let (mut y0, mut y1) = (start.y.min(cur.y), start.y.max(cur.y));
    for (a, b) in [(&mut x0, &mut x1), (&mut y0, &mut y1)] {
        let missing = min_side - (*b - *a);
        if missing > 0.0 {
            *a -= missing * 0.5;
            *b += missing * 0.5;
        }
    }
    CloudShape::Box(RectI::from_points(
        x0.round() as i32,
        y0.round() as i32,
        x1.round() as i32,
        y1.round() as i32,
    ))
}

/// A loop comes back towards its start and encloses area; a box drag ends far away from it.
fn goes_round(path: &[PointF], start: PointF, cur: PointF, min_side: f32) -> bool {
    let (_, _, w, h) = points_bounds(path);
    if path.len() < 6 || w.min(h) < min_side * 0.8 {
        return false;
    }
    let mut area2 = 0.0;
    for (i, a) in path.iter().enumerate() {
        let b = path[(i + 1) % path.len()];
        area2 += a.x * b.y - b.x * a.y;
    }
    let bbox = w * h;
    let drag = (cur.x - start.x).abs() * (cur.y - start.y).abs();
    drag < bbox * 0.5 && area2.abs() * 0.5 > bbox * 0.38
}

pub(crate) fn points_bounds(points: &[PointF]) -> (f32, f32, f32, f32) {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in points {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    if points.is_empty() {
        (0.0, 0.0, 0.0, 0.0)
    } else {
        (x0, y0, x1 - x0, y1 - y0)
    }
}

/// Turn a hand-drawn loop into a calm closed shape: cut the overlap where the ends crossed, space
/// the points evenly, average the hand shake out and scale back to the size that was drawn.
pub fn tidy_loop(path: &[PointF], step: f32) -> Vec<PointF> {
    if path.len() < 3 {
        return path.to_vec();
    }
    let (bx, by, bw, bh) = points_bounds(path);
    let quarter = path.len() / 4;
    let (mut from, mut to, mut best) = (0, path.len() - 1, path[0].dist(path[path.len() - 1]));
    for i in 0..quarter {
        for j in path.len() - quarter..path.len() {
            // Prefer keeping the whole stroke when two cuts are about as good.
            let d = path[i].dist(path[j]) + (i + path.len() - 1 - j) as f32 * 0.05;
            if d < best {
                (from, to, best) = (i, j, d);
            }
        }
    }
    let ring = &path[from..=to];
    let n = ring.len();
    let total: f32 = (0..n).map(|i| ring[i].dist(ring[(i + 1) % n])).sum();
    let count = ((total / step.max(2.0)) as usize).clamp(24, 160);
    let mut pts = Vec::with_capacity(count);
    let (mut seg, mut walked) = (0, 0.0);
    for k in 0..count {
        let target = total * k as f32 / count as f32;
        loop {
            let d = ring[seg].dist(ring[(seg + 1) % n]);
            if walked + d >= target || seg == n - 1 {
                let t = if d > 1e-4 { (target - walked) / d } else { 0.0 };
                pts.push(ring[seg].lerp(ring[(seg + 1) % n], t.clamp(0.0, 1.0)));
                break;
            }
            walked += d;
            seg += 1;
        }
    }
    for _ in 0..(count / 10).clamp(3, 10) {
        pts = (0..count)
            .map(|i| {
                let (a, b, c) = (pts[(i + count - 1) % count], pts[i], pts[(i + 1) % count]);
                PointF::new((a.x + b.x * 2.0 + c.x) / 4.0, (a.y + b.y * 2.0 + c.y) / 4.0)
            })
            .collect();
    }
    let (sx, sy, sw, sh) = points_bounds(&pts);
    let (kx, ky) = (bw / sw.max(1.0), bh / sh.max(1.0));
    for p in &mut pts {
        *p = PointF::new(bx + (p.x - sx) * kx, by + (p.y - sy) * ky);
    }
    pts
}

/// Core 8 focused annotation tools (direct manipulation works in EVERY tool!).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    Arrow,
    Rect,
    Cloud,
    Highlight,
    Text,
    Step,
    Pen,
    Blur,
}

impl ToolKind {
    pub const ALL: [Self; 8] = [
        Self::Arrow,
        Self::Rect,
        Self::Cloud,
        Self::Highlight,
        Self::Text,
        Self::Step,
        Self::Pen,
        Self::Blur,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Arrow => "arrow",
            Self::Rect => "rect",
            Self::Cloud => "cloud",
            Self::Highlight => "highlight",
            Self::Text => "text",
            Self::Step => "step",
            Self::Pen => "pen",
            Self::Blur => "blur",
        }
    }

    pub fn from_code(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "rect" => Self::Rect,
            "cloud" => Self::Cloud,
            "highlight" => Self::Highlight,
            "text" => Self::Text,
            "step" => Self::Step,
            "pen" => Self::Pen,
            "blur" => Self::Blur,
            _ => Self::Arrow,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackdropPreset {
    /// Frost for light screenshots, Graphite for dark ones
    Auto,
    QuietGraphite,
    ObsidianLime,
    MidnightSlate,
    ChampagneWarm,
    ArcticFrost,
    None,
}

impl BackdropPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::QuietGraphite => "Graphite",
            Self::ObsidianLime => "Obsidian",
            Self::MidnightSlate => "Slate",
            Self::ChampagneWarm => "Warm",
            Self::ArcticFrost => "Frost",
            Self::None => "Raw",
        }
    }

    pub fn resolve(self, on_light: bool) -> Self {
        match self {
            Self::Auto if on_light => Self::ArcticFrost,
            Self::Auto => Self::QuietGraphite,
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AspectPreset {
    Auto,
    Wide16x9,
    Slide4x3,
    Square1x1,
}

impl AspectPreset {
    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Wide16x9,
            Self::Wide16x9 => Self::Slide4x3,
            Self::Slide4x3 => Self::Square1x1,
            Self::Square1x1 => Self::Auto,
        }
    }

    pub fn ratio(self) -> Option<f32> {
        match self {
            Self::Auto => None,
            Self::Wide16x9 => Some(16.0 / 9.0),
            Self::Slide4x3 => Some(4.0 / 3.0),
            Self::Square1x1 => Some(1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeautifyConfig {
    pub enabled: bool,
    pub preset: BackdropPreset,
    pub aspect: AspectPreset,
    pub padding: u32,
    pub radius: f32,
    pub shadow_blur: u32,
    pub rim_light: bool,
}

impl Default for BeautifyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: BackdropPreset::QuietGraphite,
            aspect: AspectPreset::Auto,
            padding: 56,
            radius: 16.0,
            shadow_blur: 24,
            rim_light: true,
        }
    }
}

impl BeautifyConfig {
    pub fn compute_layout(&self, src_w: u32, src_h: u32) -> (u32, u32, u32, u32) {
        if !self.enabled || self.preset == BackdropPreset::None {
            return (src_w, src_h, 0, 0);
        }
        let min_w = src_w + self.padding * 2;
        let min_h = src_h + self.padding * 2;
        let (out_w, out_h) = match self.aspect.ratio() {
            None => (min_w, min_h),
            Some(target) => {
                let cur = min_w as f32 / min_h.max(1) as f32;
                if cur < target {
                    let w = (min_h as f32 * target).ceil() as u32;
                    (w.max(min_w), min_h)
                } else {
                    let h = (min_w as f32 / target).ceil() as u32;
                    (min_w, h.max(min_h))
                }
            }
        };
        let ox = (out_w - src_w) / 2;
        let oy = (out_h - src_h) / 2;
        (out_w, out_h, ox, oy)
    }
}

/// Interactive handle on a selected annotation for direct drag-to-edit (CleanShot X / Figma style).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandleKind {
    ArrowStart,
    ArrowMid,
    ArrowEnd,
    RectTL,
    RectTR,
    RectBL,
    RectBR,
    Rotate,
    Vertex(usize),
    DeleteBtn,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Annotation {
    Arrow {
        start: PointF,
        end: PointF,
        /// Optional quadratic Bezier control point (drag the midpoint handle to curve ANY arrow!)
        ctrl: Option<PointF>,
        color: Rgba,
        thickness: f32,
        style: ArrowStyle,
    },
    /// Multi-segment Zigzag / Path arrow (click points, double-click/Enter/right-click to finish)
    Path {
        points: Vec<PointF>,
        color: Rgba,
        thickness: f32,
    },
    Rect {
        rect: RectI,
        /// Rotation angle around rect center in radians (0.0 = axis-aligned)
        angle: f32,
        color: Rgba,
        thickness: f32,
        style: ShapeStyle,
    },
    /// 3-vertex free triangle (ideal for chart wedges/triangles and angled callouts)
    Triangle {
        points: [PointF; 3],
        color: Rgba,
        thickness: f32,
    },
    /// Bluebeam / CAD-grade Revision Cloud (Khoanh mây) with crisp scalloped arcs (Box mode)
    Cloud {
        /// Lets a note point at this cloud (`Text::link`); 0 = never linked
        id: u32,
        rect: RectI,
        /// Rotation angle around rect center in radians (0.0 = axis-aligned)
        angle: f32,
        color: Rgba,
        thickness: f32,
        arc_size: CloudArcSize,
    },
    /// Freehand AutoCAD REVCLOUD-style arbitrary-shape scalloped loop
    CloudFreehand {
        id: u32,
        points: Vec<PointF>,
        color: Rgba,
        thickness: f32,
        arc_size: CloudArcSize,
    },
    Step {
        pos: PointF,
        number: u32,
        color: Rgba,
        radius: f32,
    },
    Blur {
        rect: RectI,
        /// Rotation angle around rect center in radians (0.0 = axis-aligned)
        angle: f32,
        block_size: u32,
    },
    Highlight {
        rect: RectI,
        /// Rotation angle around rect center in radians (0.0 = axis-aligned)
        angle: f32,
        color: Rgba,
    },
    Pen {
        points: Vec<PointF>,
        color: Rgba,
        thickness: f32,
    },
    /// Multi-line Note Card with translucent Frosted Glass / Plain / Solid style
    Text {
        pos: PointF,
        text: String,
        color: Rgba,
        font_px: i32,
        style: TextNoteStyle,
        /// Id of the cloud this note explains (an arrow is drawn to it); 0 = free note
        link: u32,
        /// Rendered text foreground (transparent background RGBA8) supplied by DirectWrite/GDI
        pill_w: u32,
        pill_h: u32,
        pill_rgba: Vec<u8>,
    },
}

impl Annotation {
    /// Visual midpoint of an arrow (at t=0.5 on its curve/straight line, or middle step for Elbow).
    pub fn arrow_mid_point(
        start: PointF,
        end: PointF,
        ctrl: Option<PointF>,
        style: ArrowStyle,
    ) -> PointF {
        if style == ArrowStyle::Elbow {
            return elbow_mid_handle(start, end, ctrl);
        }
        match ctrl {
            Some(c) => quad_bezier(start, c, end, 0.5),
            None => start.lerp(end, 0.5),
        }
    }

    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        match self {
            Self::Arrow {
                start,
                end,
                ctrl,
                style,
                ..
            } => {
                if *style == ArrowStyle::Elbow {
                    let pts = elbow_polyline(*start, *end, *ctrl);
                    let mut x0 = f32::MAX;
                    let mut y0 = f32::MAX;
                    let mut x1 = f32::MIN;
                    let mut y1 = f32::MIN;
                    for p in pts {
                        x0 = x0.min(p.x);
                        y0 = y0.min(p.y);
                        x1 = x1.max(p.x);
                        y1 = y1.max(p.y);
                    }
                    return (x0, y0, (x1 - x0).max(12.0), (y1 - y0).max(12.0));
                }
                let mid = Self::arrow_mid_point(*start, *end, *ctrl, *style);
                let x0 = start.x.min(end.x).min(mid.x);
                let y0 = start.y.min(end.y).min(mid.y);
                let x1 = start.x.max(end.x).max(mid.x);
                let y1 = start.y.max(end.y).max(mid.y);
                (x0, y0, (x1 - x0).max(12.0), (y1 - y0).max(12.0))
            }
            Self::Rect { rect, angle, .. }
            | Self::Cloud { rect, angle, .. }
            | Self::Blur { rect, angle, .. }
            | Self::Highlight { rect, angle, .. } => {
                if angle.abs() < 1e-4 {
                    (rect.x as f32, rect.y as f32, rect.w as f32, rect.h as f32)
                } else {
                    let (x, y, w, h) = points_bounds(&rect_corners_rotated(*rect, *angle));
                    (x, y, w.max(12.0), h.max(12.0))
                }
            }
            Self::Path { points, .. } => {
                let (x, y, w, h) = points_bounds(points);
                (x, y, w.max(12.0), h.max(12.0))
            }
            Self::Triangle { points, .. } => {
                let (x, y, w, h) = points_bounds(points);
                (x, y, w.max(12.0), h.max(12.0))
            }
            Self::Step { pos, radius, .. } => {
                (pos.x - radius, pos.y - radius, radius * 2.0, radius * 2.0)
            }
            Self::Pen { points, .. } | Self::CloudFreehand { points, .. } => {
                if points.is_empty() {
                    return (0.0, 0.0, 0.0, 0.0);
                }
                let (x, y, w, h) = points_bounds(points);
                (x, y, w.max(10.0), h.max(10.0))
            }
            Self::Text {
                pos,
                pill_w,
                pill_h,
                ..
            } => (pos.x, pos.y, *pill_w as f32, *pill_h as f32),
        }
    }

    /// List interactive control handles in source coordinates for this annotation.
    pub fn handles(&self, space: &HandleSpace) -> Vec<(HandleKind, PointF)> {
        let mut hs = self.shape_handles(space);
        if let Some((_, knob)) = self.rotate_handle_stem(space) {
            hs.push((HandleKind::Rotate, knob));
        }
        hs
    }

    fn shape_handles(&self, space: &HandleSpace) -> Vec<(HandleKind, PointF)> {
        // Delete button beside the top right corner, never outside the picture.
        let corner = |x: f32, y: f32| {
            let off = 12.0 * space.unit;
            space.clamp(PointF::new(x + off, y - off))
        };
        match self {
            Self::Arrow {
                start,
                end,
                ctrl,
                style,
                ..
            } => vec![
                (HandleKind::ArrowStart, *start),
                (
                    HandleKind::ArrowMid,
                    Self::arrow_mid_point(*start, *end, *ctrl, *style),
                ),
                (HandleKind::ArrowEnd, *end),
            ],
            Self::Rect { rect, angle, .. }
            | Self::Cloud { rect, angle, .. }
            | Self::Blur { rect, angle, .. }
            | Self::Highlight { rect, angle, .. } => {
                let [tl, tr, bl, br] = rect_corners_rotated(*rect, *angle);
                vec![
                    (HandleKind::RectTL, tl),
                    (HandleKind::RectTR, tr),
                    (HandleKind::RectBL, bl),
                    (HandleKind::RectBR, br),
                ]
            }
            Self::Path { points, .. } => {
                let (x, y, w, _) = self.bounds();
                let mut hs: Vec<(HandleKind, PointF)> = points
                    .iter()
                    .enumerate()
                    .map(|(i, p)| (HandleKind::Vertex(i), *p))
                    .collect();
                hs.push((HandleKind::DeleteBtn, corner(x + w, y)));
                hs
            }
            Self::Triangle { points, .. } => {
                let (x, y, w, _) = self.bounds();
                vec![
                    (HandleKind::Vertex(0), points[0]),
                    (HandleKind::Vertex(1), points[1]),
                    (HandleKind::Vertex(2), points[2]),
                    (HandleKind::DeleteBtn, corner(x + w, y)),
                ]
            }
            Self::Text { pos, pill_w, .. } => vec![(
                HandleKind::DeleteBtn,
                PointF::new(pos.x + *pill_w as f32, pos.y),
            )],
            Self::Step { pos, radius, .. } => {
                vec![(
                    HandleKind::DeleteBtn,
                    PointF::new(pos.x + radius * 0.9, pos.y - radius * 0.9),
                )]
            }
            Self::Pen { .. } => {
                let (x, y, w, _) = self.bounds();
                vec![(HandleKind::DeleteBtn, PointF::new(x + w, y))]
            }
            Self::CloudFreehand { .. } => {
                let (x, y, w, h) = self.bounds();
                vec![
                    (HandleKind::RectTL, PointF::new(x, y)),
                    (HandleKind::DeleteBtn, PointF::new(x + w, y)),
                    (HandleKind::RectBL, PointF::new(x, y + h)),
                    (HandleKind::RectBR, PointF::new(x + w, y + h)),
                ]
            }
        }
    }

    /// Connector stem `(base, knob)` for the rotation handle of any rotatable annotation.
    ///
    /// Above the shape when there is room, else below it, else inside its top edge.
    pub fn rotate_handle_stem(&self, space: &HandleSpace) -> Option<(PointF, PointF)> {
        let (y0, y1, angle) = match self {
            Self::Rect { rect, angle, .. }
            | Self::Cloud { rect, angle, .. }
            | Self::Blur { rect, angle, .. }
            | Self::Highlight { rect, angle, .. } => {
                (rect.y as f32, (rect.y + rect.h) as f32, *angle)
            }
            _ if self.is_point_rotatable() => {
                let (_, y, _, h) = self.bounds();
                (y, y + h, 0.0)
            }
            _ => return None,
        };
        let c = self.rotation_center();
        let gap = HandleSpace::KNOB_GAP * space.unit;
        let at = |y: f32| rotate_point(PointF::new(c.x, y), c, angle);
        for (base, knob) in [(y0, y0 - gap), (y1, y1 + gap), (y0, y0 + gap)] {
            if space.has_room(at(knob)) {
                return Some((at(base), at(knob)));
            }
        }
        Some((at(y0), space.clamp(at(y0 + gap))))
    }

    pub fn rotation_center(&self) -> PointF {
        match self {
            Self::Rect { rect, .. }
            | Self::Cloud { rect, .. }
            | Self::Blur { rect, .. }
            | Self::Highlight { rect, .. } => rect_center(*rect),
            _ => {
                let (x, y, w, h) = self.bounds();
                PointF::new(x + w * 0.5, y + h * 0.5)
            }
        }
    }

    /// Turn the shape as if it was grabbed at `from` and dragged to `to`. Call it on the shape as
    /// it was at the start of the drag; also returns the turn in radians.
    pub fn dragged_around(&self, from: PointF, to: PointF, shift: bool) -> (Self, f32) {
        let c = self.rotation_center();
        let dir = |p: PointF| (p.y - c.y).atan2(p.x - c.x);
        let start = match self {
            Self::Rect { angle, .. }
            | Self::Cloud { angle, .. }
            | Self::Blur { angle, .. }
            | Self::Highlight { angle, .. } => *angle,
            _ => 0.0,
        };
        let turn = snap_rotation_angle(start + dir(to) - dir(from), shift) - start;
        (self.rotated_by(c, turn), turn)
    }

    /// True for shapes whose rotation is applied directly to world-space vertices.
    pub fn is_point_rotatable(&self) -> bool {
        matches!(
            self,
            Self::Triangle { .. }
                | Self::Path { .. }
                | Self::CloudFreehand { .. }
                | Self::Pen { .. }
        )
    }

    /// Return a copy rotated around `center` by `delta` radians.
    pub fn rotated_by(&self, center: PointF, delta: f32) -> Self {
        let mut out = self.clone();
        match &mut out {
            Self::Rect { angle, .. }
            | Self::Cloud { angle, .. }
            | Self::Blur { angle, .. }
            | Self::Highlight { angle, .. } => {
                // Stay within half a turn, so a full circle is exactly "not rotated" again.
                use std::f32::consts::{PI, TAU};
                *angle = (*angle + delta + PI).rem_euclid(TAU) - PI;
            }
            Self::Triangle { points, .. } => {
                for p in points.iter_mut() {
                    *p = rotate_point(*p, center, delta);
                }
            }
            Self::Path { points, .. }
            | Self::CloudFreehand { points, .. }
            | Self::Pen { points, .. } => {
                for p in points.iter_mut() {
                    *p = rotate_point(*p, center, delta);
                }
            }
            _ => {}
        }
        out
    }

    /// The handle under the pointer; on a small shape, the closest of those in reach.
    pub fn hit_test_handle(&self, pt: PointF, rad: f32, space: &HandleSpace) -> Option<HandleKind> {
        self.handles(space)
            .into_iter()
            .map(|(kind, pos)| (kind, pos.dist(pt)))
            .filter(|(_, d)| *d <= rad)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(kind, _)| kind)
    }

    pub fn drag_handle(&mut self, kind: HandleKind, pt: PointF, shift: bool) {
        let (bx, by, bw, bh) = self.bounds();
        match (self, kind) {
            (
                Self::CloudFreehand { points, .. },
                k @ (HandleKind::RectTL | HandleKind::RectBL | HandleKind::RectBR),
            ) => {
                // Stretch the loop from the opposite corner; it never flips over.
                let left = k != HandleKind::RectBR;
                let top = k == HandleKind::RectTL;
                let ax = if left { bx + bw } else { bx };
                let ay = if top { by + bh } else { by };
                let w = if left { ax - pt.x } else { pt.x - ax };
                let h = if top { ay - pt.y } else { pt.y - ay };
                let (mut kx, mut ky) = (w.max(16.0) / bw, h.max(16.0) / bh);
                if shift {
                    kx = kx.max(ky);
                    ky = kx;
                }
                for p in points {
                    p.x = ax + (p.x - ax) * kx;
                    p.y = ay + (p.y - ay) * ky;
                }
            }
            (
                Self::Arrow {
                    start, end, ctrl, ..
                },
                HandleKind::ArrowStart,
            ) => {
                let old_s = *start;
                let new_s = if shift { snap_angle_45(*end, pt) } else { pt };
                if let Some(c) = ctrl {
                    c.x += (new_s.x - old_s.x) * 0.5;
                    c.y += (new_s.y - old_s.y) * 0.5;
                }
                *start = new_s;
            }
            (
                Self::Arrow {
                    start, end, ctrl, ..
                },
                HandleKind::ArrowEnd,
            ) => {
                let old_e = *end;
                let new_e = if shift { snap_angle_45(*start, pt) } else { pt };
                if let Some(c) = ctrl {
                    c.x += (new_e.x - old_e.x) * 0.5;
                    c.y += (new_e.y - old_e.y) * 0.5;
                }
                *end = new_e;
            }
            (
                Self::Arrow {
                    start,
                    end,
                    ctrl,
                    style,
                    ..
                },
                HandleKind::ArrowMid,
            ) => {
                let straight_mid = start.lerp(*end, 0.5);
                if *style == ArrowStyle::Elbow {
                    if pt.dist(straight_mid) < 6.0 {
                        *ctrl = None;
                    } else {
                        *ctrl = Some(pt);
                    }
                } else if pt.dist(straight_mid) < 6.0 {
                    *ctrl = None;
                } else {
                    *ctrl = Some(ctrl_from_curve_mid(*start, *end, pt));
                }
            }
            (Self::Path { points, .. }, HandleKind::Vertex(i)) => {
                if i < points.len() {
                    points[i] = if shift && i > 0 {
                        snap_angle_45(points[i - 1], pt)
                    } else {
                        pt
                    };
                }
            }
            (Self::Triangle { points, .. }, HandleKind::Vertex(i)) => {
                if i < 3 {
                    points[i] = if shift {
                        snap_angle_45(points[(i + 2) % 3], pt)
                    } else {
                        pt
                    };
                }
            }
            (
                Self::Rect { rect, angle, .. }
                | Self::Cloud { rect, angle, .. }
                | Self::Blur { rect, angle, .. }
                | Self::Highlight { rect, angle, .. },
                k @ (HandleKind::RectTL
                | HandleKind::RectTR
                | HandleKind::RectBL
                | HandleKind::RectBR),
            ) => {
                drag_rotated_box_corner(rect, *angle, k, pt, shift);
            }
            _ => {}
        }
    }

    pub fn hit_test(&self, pt: PointF, pad: f32) -> bool {
        match self {
            Self::Arrow {
                start,
                end,
                ctrl,
                style,
                ..
            } => {
                let tol = pad.max(14.0);
                if *style == ArrowStyle::Elbow {
                    let pts = elbow_polyline(*start, *end, *ctrl);
                    return pts
                        .windows(2)
                        .any(|w| dist_to_segment(pt, w[0], w[1]) <= tol);
                }
                if let Some(c) = ctrl {
                    let mut prev = *start;
                    for i in 1..=12 {
                        let cur = quad_bezier(*start, *c, *end, i as f32 / 12.0);
                        if dist_to_segment(pt, prev, cur) <= tol {
                            return true;
                        }
                        prev = cur;
                    }
                    false
                } else {
                    dist_to_segment(pt, *start, *end) <= tol
                }
            }
            Self::Step { pos, radius, .. } => pos.dist(pt) <= radius + pad * 0.6,
            Self::Rect {
                rect, angle, style, ..
            } => box_hit_test(*rect, *angle, pt, pad, *style == ShapeStyle::FilledBox),
            Self::Cloud { rect, angle, .. } => box_hit_test(*rect, *angle, pt, pad, false),
            Self::Path { points, .. } => {
                let tol = pad.max(14.0);
                points
                    .windows(2)
                    .any(|w| dist_to_segment(pt, w[0], w[1]) <= tol)
            }
            Self::Triangle { points, .. } => {
                let tol = pad.max(12.0);
                point_in_triangle(pt, points[0], points[1], points[2])
                    || dist_to_segment(pt, points[0], points[1]) <= tol
                    || dist_to_segment(pt, points[1], points[2]) <= tol
                    || dist_to_segment(pt, points[2], points[0]) <= tol
            }
            Self::Blur { rect, angle, .. } | Self::Highlight { rect, angle, .. } => {
                box_hit_test(*rect, *angle, pt, pad, true)
            }
            Self::CloudFreehand { points, .. } => {
                let tol = pad.max(16.0);
                if points.len() < 2 {
                    return false;
                }
                let on_edges = points
                    .windows(2)
                    .any(|w| dist_to_segment(pt, w[0], w[1]) <= tol);
                on_edges || dist_to_segment(pt, *points.last().unwrap(), points[0]) <= tol
            }
            Self::Pen { points, .. } => points
                .windows(2)
                .any(|w| dist_to_segment(pt, w[0], w[1]) <= pad.max(12.0)),
            Self::Text {
                pos,
                pill_w,
                pill_h,
                ..
            } => {
                pt.x >= pos.x - pad * 0.4
                    && pt.x <= pos.x + *pill_w as f32 + pad * 0.4
                    && pt.y >= pos.y - pad * 0.4
                    && pt.y <= pos.y + *pill_h as f32 + pad * 0.4
            }
        }
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        match self {
            Self::Arrow {
                start, end, ctrl, ..
            } => {
                start.x += dx;
                start.y += dy;
                end.x += dx;
                end.y += dy;
                if let Some(c) = ctrl {
                    c.x += dx;
                    c.y += dy;
                }
            }
            Self::Rect { rect, .. }
            | Self::Cloud { rect, .. }
            | Self::Blur { rect, .. }
            | Self::Highlight { rect, .. } => {
                rect.x = (rect.x as f32 + dx).round() as i32;
                rect.y = (rect.y as f32 + dy).round() as i32;
            }
            Self::Step { pos, .. } | Self::Text { pos, .. } => {
                pos.x += dx;
                pos.y += dy;
            }
            Self::Pen { points, .. }
            | Self::CloudFreehand { points, .. }
            | Self::Path { points, .. } => {
                for p in points {
                    p.x += dx;
                    p.y += dy;
                }
            }
            Self::Triangle { points, .. } => {
                for p in points {
                    p.x += dx;
                    p.y += dy;
                }
            }
        }
    }

    pub fn cloud_id(&self) -> Option<u32> {
        match self {
            Self::Cloud { id, .. } | Self::CloudFreehand { id, .. } => Some(*id),
            _ => None,
        }
    }

    pub fn set_color(&mut self, new_col: Rgba) -> bool {
        match self {
            Self::Arrow { color, .. }
            | Self::Path { color, .. }
            | Self::Rect { color, .. }
            | Self::Triangle { color, .. }
            | Self::Cloud { color, .. }
            | Self::CloudFreehand { color, .. }
            | Self::Step { color, .. }
            | Self::Highlight { color, .. }
            | Self::Pen { color, .. }
            | Self::Text { color, .. } => {
                *color = new_col;
                true
            }
            Self::Blur { .. } => false,
        }
    }
}

#[derive(Clone, Debug)]
struct DocSnapshot {
    source: Option<ImageBuf>,
    annotations: Vec<Annotation>,
}

#[derive(Clone, Debug)]
pub struct Document {
    pub source: ImageBuf,
    pub annotations: Vec<Annotation>,
    undo_stack: Vec<DocSnapshot>,
    redo_stack: Vec<DocSnapshot>,
    pub beautify: BeautifyConfig,
    pub annotation_shadow: bool,
    /// Scale of the screen the capture came from (1.0 = 96 DPI). Marks are sized in logical pixels.
    pub mark_scale: f32,
}

/// Arrow from a note to the cloud it explains.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leader {
    pub start: PointF,
    pub end: PointF,
    pub ctrl: PointF,
    pub color: Rgba,
    pub thickness: f32,
}

impl Document {
    /// Separation style for a mark covering `bounds`.
    pub fn edge_for(&self, bounds: (f32, f32, f32, f32)) -> Edge {
        if !self.annotation_shadow {
            Edge::None
        } else if self.source.is_light_area(bounds) {
            Edge::Halo(self.mark_scale)
        } else {
            Edge::Shadow(self.mark_scale)
        }
    }

    pub fn next_cloud_id(&self) -> u32 {
        // Undone clouds may come back with redo, so their ids stay taken.
        let past = self.undo_stack.iter().chain(&self.redo_stack);
        past.map(|s| &s.annotations)
            .chain([&self.annotations])
            .flatten()
            .filter_map(Annotation::cloud_id)
            .max()
            .unwrap_or(0)
            + 1
    }

    pub fn find_cloud(&self, id: u32) -> Option<&Annotation> {
        self.annotations
            .iter()
            .find(|a| id != 0 && a.cloud_id() == Some(id))
    }

    /// Arrow for a note occupying `note` (x, y, w, h). None when the cloud is gone or touches it.
    pub fn leader(&self, link: u32, note: (f32, f32, f32, f32)) -> Option<Leader> {
        let k = self.mark_scale;
        let cloud = self.find_cloud(link)?;
        let (cx, cy, cw, ch) = cloud.bounds();
        let (nx, ny, nw, nh) = note;
        let center = PointF::new(nx + nw * 0.5, ny + nh * 0.5);
        // Free space between the two boxes on each axis (negative = they overlap on that axis).
        let (dx, dy) = (
            (cx - (nx + nw)).max(nx - (cx + cw)),
            (cy - (ny + nh)).max(ny - (cy + ch)),
        );
        if dx <= 0.0 && dy <= 0.0 {
            return None;
        }
        let (color, thickness, arc, target) = match cloud {
            Annotation::Cloud {
                rect,
                angle,
                color,
                thickness,
                arc_size,
                ..
            } => {
                let (rx, ry, rw, rh) = (rect.x as f32, rect.y as f32, rect.w as f32, rect.h as f32);
                let rc = rect_center(*rect);
                let t = if angle.abs() < 1e-4 {
                    let t = PointF::new(
                        center.x.clamp(rx + rw * 0.2, rx + rw * 0.8),
                        center.y.clamp(ry + rh * 0.2, ry + rh * 0.8),
                    );
                    if dy >= dx {
                        PointF::new(
                            t.x,
                            if center.y > ry + rh * 0.5 {
                                ry + rh
                            } else {
                                ry
                            },
                        )
                    } else {
                        PointF::new(
                            if center.x > rx + rw * 0.5 {
                                rx + rw
                            } else {
                                rx
                            },
                            t.y,
                        )
                    }
                } else {
                    let lc = rotate_point(center, rc, -*angle);
                    let tx = lc.x.clamp(rx + rw * 0.2, rx + rw * 0.8);
                    let ty = lc.y.clamp(ry + rh * 0.2, ry + rh * 0.8);
                    let ldx = (rx - lc.x).max(lc.x - (rx + rw));
                    let ldy = (ry - lc.y).max(lc.y - (ry + rh));
                    let lt = if ldy >= ldx {
                        PointF::new(tx, if lc.y > ry + rh * 0.5 { ry + rh } else { ry })
                    } else {
                        PointF::new(if lc.x > rx + rw * 0.5 { rx + rw } else { rx }, ty)
                    };
                    rotate_point(lt, rc, *angle)
                };
                (*color, *thickness, arc_size.arc_px(k, rw, rh), t)
            }
            Annotation::CloudFreehand {
                points,
                color,
                thickness,
                arc_size,
                ..
            } => {
                let t = points
                    .iter()
                    .copied()
                    .min_by(|a, b| a.dist(center).total_cmp(&b.dist(center)))?;
                (*color, *thickness, arc_size.arc_px(k, cw, ch), t)
            }
            _ => return None,
        };
        // Edge of the note facing the cloud, kept away from the rounded corners.
        let start = if target.y < ny || target.y > ny + nh {
            PointF::new(
                target.x.clamp(nx + nw * 0.15, nx + nw * 0.85),
                if target.y < ny { ny } else { ny + nh },
            )
        } else {
            PointF::new(if target.x < nx { nx } else { nx + nw }, center.y)
        };
        let len = start.dist(target);
        let gap = arc * 0.36 + 3.0 * k;
        if len < gap + 9.0 * k {
            return None;
        }
        let end = target.lerp(start, gap / len);
        let (dx, dy) = (end.x - start.x, end.y - start.y);
        let ctrl = PointF::new(
            (start.x + end.x) * 0.5 - dy * 0.10,
            (start.y + end.y) * 0.5 + dx * 0.10,
        );
        Some(Leader {
            start,
            end,
            ctrl,
            color,
            thickness,
        })
    }

    pub fn new(source: ImageBuf) -> Self {
        Self {
            source,
            annotations: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            beautify: BeautifyConfig::default(),
            annotation_shadow: true,
            mark_scale: 1.0,
        }
    }

    pub fn snapshot(&mut self) {
        self.undo_stack.push(DocSnapshot {
            source: None,
            annotations: self.annotations.clone(),
        });
        if self.undo_stack.len() > 40 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    /// Crop the source screenshot to `rect` and shift all existing annotations cleanly (full Ctrl+Z undo!).
    pub fn crop(&mut self, rect: RectI) -> bool {
        let r = rect.clamp(self.source.width, self.source.height);
        if r.w < 16 || r.h < 16 {
            return false;
        }
        if r.x == 0
            && r.y == 0
            && r.w as u32 == self.source.width
            && r.h as u32 == self.source.height
        {
            return false;
        }
        self.undo_stack.push(DocSnapshot {
            source: Some(self.source.clone()),
            annotations: self.annotations.clone(),
        });
        if self.undo_stack.len() > 40 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();

        self.source = self.source.crop(r);
        let dx = -(r.x as f32);
        let dy = -(r.y as f32);
        for ann in &mut self.annotations {
            ann.translate(dx, dy);
        }
        true
    }

    /// Swap in a source captured from a shifted region (in-place resize). History moves along with
    /// it, so undoing never puts a mosaic back at the old coordinates and exposes what it hid.
    pub fn rebase(&mut self, source: ImageBuf, dx: f32, dy: f32) {
        self.source = source;
        // Snapshots holding their own pixels (crops) belong to the previous region.
        for stack in [&mut self.undo_stack, &mut self.redo_stack] {
            if let Some(i) = stack.iter().rposition(|s| s.source.is_some()) {
                stack.drain(..=i);
            }
        }
        let history = self.undo_stack.iter_mut().chain(&mut self.redo_stack);
        for anns in history
            .map(|s| &mut s.annotations)
            .chain([&mut self.annotations])
        {
            for ann in anns {
                ann.translate(dx, dy);
            }
        }
    }

    pub fn push(&mut self, ann: Annotation) {
        self.snapshot();
        self.annotations.push(ann);
    }

    pub fn push_batch(&mut self, anns: Vec<Annotation>) {
        if anns.is_empty() {
            return;
        }
        self.snapshot();
        self.annotations.extend(anns);
    }

    pub fn remove_at(&mut self, idx: usize) -> bool {
        if idx >= self.annotations.len() {
            return false;
        }
        self.snapshot();
        self.annotations.remove(idx);
        true
    }

    pub fn hit_test(&self, pt: PointF, pad: f32) -> Option<usize> {
        self.annotations
            .iter()
            .enumerate()
            .rev()
            .find(|(_, a)| a.hit_test(pt, pad))
            .map(|(i, _)| i)
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.undo_stack.pop() {
            let saved_src = prev
                .source
                .map(|old_src| std::mem::replace(&mut self.source, old_src));
            let saved_anns = std::mem::replace(&mut self.annotations, prev.annotations);
            self.redo_stack.push(DocSnapshot {
                source: saved_src,
                annotations: saved_anns,
            });
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(next) = self.redo_stack.pop() {
            let saved_src = next
                .source
                .map(|new_src| std::mem::replace(&mut self.source, new_src));
            let saved_anns = std::mem::replace(&mut self.annotations, next.annotations);
            self.undo_stack.push(DocSnapshot {
                source: saved_src,
                annotations: saved_anns,
            });
            true
        } else {
            false
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn next_step_number(&self) -> u32 {
        self.annotations
            .iter()
            .filter_map(|a| match a {
                Annotation::Step { number, .. } => Some(*number),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            + 1
    }

    pub fn toggle_beautify(&mut self) {
        self.beautify.enabled = !self.beautify.enabled;
    }

    pub fn frame_label(&self) -> &'static str {
        if !self.beautify.enabled {
            "Raw"
        } else {
            self.beautify.preset.label()
        }
    }

    pub fn cycle_aspect(&mut self) {
        self.beautify.enabled = true;
        self.beautify.aspect = self.beautify.aspect.next();
    }

    pub fn adjust_padding(&mut self, delta: i32) {
        let next = (self.beautify.padding as i32 + delta).clamp(24, 420) as u32;
        self.beautify.padding = next;
        self.beautify.enabled = true;
    }
}
