pub mod column;
pub mod config;
pub mod glyphs;
pub mod i18n;
pub mod model;
pub mod redact;
pub mod render;
pub mod textseg;

pub use column::{find_column, has_prices};
pub use config::{
    AppSettings, DEFAULT_HOTKEY_MODS, DEFAULT_HOTKEY_VK, DEFAULT_PIN_HOTKEY_MODS,
    DEFAULT_PIN_HOTKEY_VK, format_hotkey,
};
pub use i18n::{Language, Strings};
pub use model::{
    AccentColor, Annotation, ArrowStyle, AspectPreset, BackdropPreset, BeautifyConfig,
    CloudArcSize, CloudMode, CloudShape, Document, Edge, HandleKind, HandleSpace, ImageBuf, Leader,
    PointF, RectI, Rgba, ShapeStyle, StrokeSize, TextNoteStyle, ToolKind, ctrl_from_curve_mid,
    default_arrow_ctrl, elbow_mid_handle, elbow_polyline, quad_bezier, read_cloud_gesture,
    rect_center, rect_corners_rotated, rotate_point, smooth_polyline, snap_angle_45,
    snap_rotation_angle, snap_square,
};
pub use redact::{SensitiveKind, classify_sensitive, find_sensitive};
pub use render::{
    BackdropCache, build_cloud_scallops, build_freehand_cloud_scallops, draw_arrow_styled,
    draw_shape_styled, load_png, make_demo_document, note_radius, render_annotated, render_final,
    render_final_cached, render_redacted, save_png, save_png_new,
};
pub use textseg::{TextRun, normalized_crop, segment_text};
