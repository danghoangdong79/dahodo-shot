//! Zero-dependency persistent user preferences stored at `%APPDATA%\DahodoShot\settings.ini`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use crate::i18n::Language;
use crate::model::{
    AccentColor, ArrowStyle, BackdropPreset, CloudArcSize, CloudMode, Rgba, ShapeStyle, StrokeSize,
    TextNoteStyle, ToolKind,
};

/// Default secondary global capture hotkey: `Alt + Shift + S`.
pub const DEFAULT_HOTKEY_MODS: u32 = 0x0001 | 0x0004; // MOD_ALT | MOD_SHIFT
pub const DEFAULT_HOTKEY_VK: u32 = 0x53; // 'S'
/// Default global Pin Clipboard hotkey: `Alt + Shift + P`.
pub const DEFAULT_PIN_HOTKEY_MODS: u32 = 0x0001 | 0x0004; // MOD_ALT | MOD_SHIFT
pub const DEFAULT_PIN_HOTKEY_VK: u32 = 0x50; // 'P'

#[derive(Clone, Debug, PartialEq)]
pub struct AppSettings {
    pub language: Language,
    pub accent: AccentColor,
    pub palette: [Rgba; 7],
    pub stroke_size: StrokeSize,
    pub arrow_style: ArrowStyle,
    pub shape_style: ShapeStyle,
    pub text_style: TextNoteStyle,
    pub cloud_mode: CloudMode,
    pub cloud_arc: CloudArcSize,
    /// Offer a linked note right after drawing a cloud
    pub cloud_note: bool,
    /// Note text size in percent of the automatic size
    pub text_scale: u32,
    pub last_tool: ToolKind,
    pub last_color_idx: usize,
    pub default_frame: BackdropPreset,
    pub frame_enabled: bool,
    pub corner_radius: f32,
    pub annotation_shadow: bool,
    pub use_prtsc: bool,
    pub inline_overlay: bool,
    pub hotkey_mods: u32,
    pub hotkey_vk: u32,
    pub pin_hotkey_mods: u32,
    pub pin_hotkey_vk: u32,
    pub auto_save_on_copy: bool,
    pub save_dir: String,
    pub auto_clean_days: u32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: Language::En,
            accent: AccentColor::Mint,
            palette: Rgba::PALETTE,
            stroke_size: StrokeSize::Medium,
            arrow_style: ArrowStyle::Sleek,
            shape_style: ShapeStyle::Rect,
            text_style: TextNoteStyle::Auto,
            cloud_mode: CloudMode::Auto,
            cloud_arc: CloudArcSize::Medium,
            cloud_note: true,
            text_scale: 100,
            last_tool: ToolKind::Arrow,
            last_color_idx: 0,
            default_frame: BackdropPreset::Auto,
            frame_enabled: false,
            corner_radius: 16.0,
            annotation_shadow: true,
            use_prtsc: true,
            inline_overlay: true,
            hotkey_mods: DEFAULT_HOTKEY_MODS,
            hotkey_vk: DEFAULT_HOTKEY_VK,
            pin_hotkey_mods: DEFAULT_PIN_HOTKEY_MODS,
            pin_hotkey_vk: DEFAULT_PIN_HOTKEY_VK,
            auto_save_on_copy: false,
            save_dir: String::new(),
            auto_clean_days: 0,
        }
    }
}

/// Format Win32 hotkey modifier flags (`MOD_ALT=1, MOD_CONTROL=2, MOD_SHIFT=4, MOD_WIN=8`) + VK
/// into a crisp human label such as `"Alt + Shift + S"` or `"Ctrl + Shift + A"`.
pub fn format_hotkey(mods: u32, vk: u32) -> String {
    if vk == 0 {
        return "None".to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    if (mods & 0x0002) != 0 {
        parts.push("Ctrl".to_string());
    }
    if (mods & 0x0001) != 0 {
        parts.push("Alt".to_string());
    }
    if (mods & 0x0004) != 0 {
        parts.push("Shift".to_string());
    }
    if (mods & 0x0008) != 0 {
        parts.push("Win".to_string());
    }
    let key_name = match vk {
        0x30..=0x39 | 0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x70..=0x7B => format!("F{}", vk - 0x6F),
        0x2C => "PrtSc".to_string(),
        0x2D => "Ins".to_string(),
        0x2E => "Del".to_string(),
        0x24 => "Home".to_string(),
        0x23 => "End".to_string(),
        0x20 => "Space".to_string(),
        0xC0 => "`".to_string(),
        _ => format!("Key({vk:#X})"),
    };
    parts.push(key_name);
    parts.join(" + ")
}

impl AppSettings {
    pub fn default_path() -> PathBuf {
        if let Ok(custom) = std::env::var("DAHODO_SHOT_CONFIG")
            && !custom.trim().is_empty()
        {
            return PathBuf::from(custom);
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            PathBuf::from(appdata)
                .join("DahodoShot")
                .join("settings.ini")
        } else {
            PathBuf::from("dahodo-shot-settings.ini")
        }
    }

    pub fn resolved_save_dir(&self) -> PathBuf {
        let trimmed = self.save_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
        if let Ok(home) = std::env::var("USERPROFILE") {
            PathBuf::from(home).join("Pictures").join("DahodoShot")
        } else {
            PathBuf::from("DahodoShot")
        }
    }

    pub fn display_save_dir(&self) -> String {
        let p = self.resolved_save_dir();
        let s = p.to_string_lossy().to_string();
        if let Ok(home) = std::env::var("USERPROFILE")
            && let Some(rest) = s.strip_prefix(&home)
        {
            return format!("~{rest}");
        }
        s
    }

    pub fn load() -> Self {
        let _guard = lock_file();
        Self::load_from(&Self::default_path())
    }

    /// Change some settings and store them, leaving every other setting as it is on disk.
    /// The editor and the Settings window each hold a copy: writing a whole copy back would
    /// undo what the other one just saved.
    pub fn update(&self, change: impl FnOnce(&mut Self)) -> Self {
        let _guard = lock_file();
        self.update_at(&Self::default_path(), change)
    }

    fn update_at(&self, path: &Path, change: impl FnOnce(&mut Self)) -> Self {
        // An unreadable file must not reset everything to defaults: keep the copy in memory.
        let mut next = match fs::read_to_string(path) {
            Ok(raw) if !raw.trim().is_empty() => Self::parse(&raw),
            _ => self.clone(),
        };
        change(&mut next);
        let _ = next.save_to(path);
        next
    }

    pub fn load_from(path: &Path) -> Self {
        fs::read_to_string(path).map_or_else(|_| Self::default(), |raw| Self::parse(&raw))
    }

    fn parse(raw: &str) -> Self {
        let mut s = Self::default();
        // Files written before 0.8.8 list every default. Move untouched defaults to the new ones,
        // keep everything the user picked.
        let old_file = !raw.lines().any(|l| l.starts_with("settings_version="));
        for line in raw.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim();
            match key {
                "language" => s.language = Language::from_code(val),
                "accent_color" => s.accent = AccentColor::from_code(val),
                "palette" => {
                    for (i, part) in val.split(',').take(7).enumerate() {
                        if let Some(col) = Rgba::from_hex(part) {
                            s.palette[i] = col;
                        }
                    }
                }
                "stroke_size" => {
                    s.stroke_size = match val {
                        "thin" => StrokeSize::Thin,
                        "bold" => StrokeSize::Bold,
                        _ => StrokeSize::Medium,
                    };
                }
                "arrow_style" => {
                    s.arrow_style = match val {
                        "curved" => ArrowStyle::Curved,
                        "line" | "classic" => ArrowStyle::Line,
                        "double" => ArrowStyle::Double,
                        "dashed" => ArrowStyle::Dashed,
                        "elbow" => ArrowStyle::Elbow,
                        "path" => ArrowStyle::Path,
                        _ => ArrowStyle::Sleek,
                    };
                }
                "shape_style" => {
                    s.shape_style = match val {
                        "ellipse" => ShapeStyle::Ellipse,
                        "dashed" => ShapeStyle::DashedRect,
                        "filled" => ShapeStyle::FilledBox,
                        "triangle" => ShapeStyle::Triangle,
                        _ => ShapeStyle::Rect,
                    };
                }
                "text_style" => {
                    s.text_style = match val {
                        "plain" => TextNoteStyle::Plain,
                        "solid" => TextNoteStyle::Solid,
                        "light" => TextNoteStyle::Light,
                        "glass" if !old_file => TextNoteStyle::Glass,
                        _ => TextNoteStyle::Auto,
                    };
                }
                "cloud_mode" => {
                    s.cloud_mode = match val {
                        "box" => CloudMode::Box,
                        "freehand" if !old_file => CloudMode::Freehand,
                        _ => CloudMode::Auto,
                    };
                }
                "cloud_note" => s.cloud_note = val != "false" && val != "0",
                "text_scale" => {
                    if let Ok(p) = val.parse::<u32>() {
                        s.text_scale = p.clamp(60, 300);
                    }
                }
                "last_tool" => s.last_tool = ToolKind::from_code(val),
                "last_color_idx" => {
                    if let Ok(i) = val.parse::<usize>() {
                        s.last_color_idx = i % s.palette.len();
                    }
                }
                "cloud_arc" => {
                    s.cloud_arc = match val {
                        "small" => CloudArcSize::Small,
                        "large" => CloudArcSize::Large,
                        _ => CloudArcSize::Medium,
                    };
                }
                "default_frame" => {
                    s.default_frame = match val {
                        "slate" => BackdropPreset::MidnightSlate,
                        "frost" => BackdropPreset::ArcticFrost,
                        "none" | "raw" => {
                            s.frame_enabled = false;
                            BackdropPreset::Auto
                        }
                        "graphite" if !old_file => BackdropPreset::QuietGraphite,
                        _ => BackdropPreset::Auto,
                    };
                }
                "frame_enabled" => s.frame_enabled = val != "false" && val != "0",
                "corner_radius" => {
                    if let Ok(r) = val.parse::<f32>() {
                        s.corner_radius = r.clamp(0.0, 28.0);
                    }
                }
                "annotation_shadow" => s.annotation_shadow = val != "false" && val != "0",
                "use_prtsc" => s.use_prtsc = val != "false" && val != "0",
                "inline_overlay" => s.inline_overlay = val != "false" && val != "0",
                "hotkey_mods" => {
                    if let Ok(m) = val.parse::<u32>() {
                        s.hotkey_mods = m & 0x000F;
                    }
                }
                "hotkey_vk" => {
                    if let Ok(vk) = val.parse::<u32>() {
                        s.hotkey_vk = vk;
                    }
                }
                "pin_hotkey_mods" => {
                    if let Ok(m) = val.parse::<u32>() {
                        s.pin_hotkey_mods = m & 0x000F;
                    }
                }
                "pin_hotkey_vk" => {
                    if let Ok(vk) = val.parse::<u32>() {
                        s.pin_hotkey_vk = vk;
                    }
                }
                "auto_save_on_copy" => s.auto_save_on_copy = val == "true" || val == "1",
                "save_dir" => s.save_dir = val.to_string(),
                "auto_clean_days" => {
                    if let Ok(d) = val.parse::<u32>() {
                        s.auto_clean_days = match d {
                            7 => 7,
                            30 => 30,
                            _ => 0,
                        };
                    }
                }
                _ => {}
            }
        }
        if old_file {
            for (slot, was) in [(0, Rgba::CORAL), (3, Rgba::CYAN)] {
                if s.palette[slot] == was {
                    s.palette[slot] = Rgba::PALETTE[slot];
                }
            }
        }
        s
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let stroke = match self.stroke_size {
            StrokeSize::Thin => "thin",
            StrokeSize::Medium => "medium",
            StrokeSize::Bold => "bold",
        };
        let arrow = match self.arrow_style {
            ArrowStyle::Sleek => "sleek",
            ArrowStyle::Curved => "curved",
            ArrowStyle::Line => "line",
            ArrowStyle::Double => "double",
            ArrowStyle::Dashed => "dashed",
            ArrowStyle::Elbow => "elbow",
            ArrowStyle::Path => "path",
        };
        let shape = match self.shape_style {
            ShapeStyle::Rect => "rect",
            ShapeStyle::Ellipse => "ellipse",
            ShapeStyle::DashedRect => "dashed",
            ShapeStyle::FilledBox => "filled",
            ShapeStyle::Triangle => "triangle",
        };
        let text = match self.text_style {
            TextNoteStyle::Auto => "auto",
            TextNoteStyle::Light => "light",
            TextNoteStyle::Glass => "glass",
            TextNoteStyle::Plain => "plain",
            TextNoteStyle::Solid => "solid",
        };
        let cloud_mode = match self.cloud_mode {
            CloudMode::Auto => "auto",
            CloudMode::Box => "box",
            CloudMode::Freehand => "freehand",
        };
        let cloud = match self.cloud_arc {
            CloudArcSize::Small => "small",
            CloudArcSize::Medium => "medium",
            CloudArcSize::Large => "large",
        };
        let frame = match self.default_frame {
            BackdropPreset::MidnightSlate => "slate",
            BackdropPreset::ArcticFrost => "frost",
            BackdropPreset::Auto => "auto",
            _ => "graphite",
        };
        let palette_csv = self
            .palette
            .iter()
            .map(|c| c.to_hex())
            .collect::<Vec<_>>()
            .join(",");
        let body = format!(
            "settings_version=2\nlanguage={}\naccent_color={}\npalette={palette_csv}\nstroke_size={stroke}\narrow_style={arrow}\nshape_style={shape}\ntext_style={text}\ncloud_mode={cloud_mode}\ncloud_arc={cloud}\ncloud_note={}\ntext_scale={}\nlast_tool={}\nlast_color_idx={}\ndefault_frame={frame}\nframe_enabled={}\ncorner_radius={}\nannotation_shadow={}\nuse_prtsc={}\ninline_overlay={}\nhotkey_mods={}\nhotkey_vk={}\npin_hotkey_mods={}\npin_hotkey_vk={}\nauto_save_on_copy={}\nsave_dir={}\nauto_clean_days={}\n",
            self.language.code(),
            self.accent.code(),
            self.cloud_note,
            self.text_scale,
            self.last_tool.code(),
            self.last_color_idx % self.palette.len(),
            self.frame_enabled,
            self.corner_radius as u32,
            self.annotation_shadow,
            self.use_prtsc,
            self.inline_overlay,
            self.hotkey_mods,
            self.hotkey_vk,
            self.pin_hotkey_mods,
            self.pin_hotkey_vk,
            self.auto_save_on_copy,
            self.save_dir.trim(),
            self.auto_clean_days,
        );
        fs::write(path, body).map_err(|e| e.to_string())
    }
}

static FILE_LOCK: Mutex<()> = Mutex::new(());

fn lock_file() -> MutexGuard<'static, ()> {
    FILE_LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_open_windows_do_not_undo_each_other() {
        let path = std::env::temp_dir().join(format!("shot-update-{}.ini", std::process::id()));
        AppSettings::default().save_to(&path).unwrap();
        let editor = AppSettings::load_from(&path);
        let settings_window = AppSettings::load_from(&path);

        settings_window.update_at(&path, |s| {
            s.hotkey_vk = 0x51;
            s.accent = AccentColor::Amber;
        });
        editor.update_at(&path, |s| s.last_tool = ToolKind::Rect);
        let after = settings_window.update_at(&path, |s| s.cloud_note = false);

        assert_eq!(after, AppSettings::load_from(&path));
        assert_eq!(after.hotkey_vk, 0x51);
        assert_eq!(after.accent, AccentColor::Amber);
        assert_eq!(after.last_tool, ToolKind::Rect);
        assert!(!after.cloud_note);

        // File gone or cut short: the copy in memory is the best thing left.
        fs::write(&path, "").unwrap();
        assert_eq!(after.update_at(&path, |_| {}), after);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn settings_roundtrip_persists_cleanly() {
        let tmp = std::env::temp_dir().join(format!("dahodo-shot-cfg-{}.ini", std::process::id()));
        let mut custom_pal = Rgba::PALETTE;
        custom_pal[2] = Rgba::new(12, 180, 145, 255);
        custom_pal[6] = Rgba::new(10, 12, 16, 255);
        let orig = AppSettings {
            language: Language::Vi,
            accent: AccentColor::Sky,
            palette: custom_pal,
            stroke_size: StrokeSize::Bold,
            arrow_style: ArrowStyle::Elbow,
            shape_style: ShapeStyle::Ellipse,
            text_style: TextNoteStyle::Plain,
            cloud_mode: CloudMode::Box,
            cloud_arc: CloudArcSize::Large,
            cloud_note: false,
            text_scale: 140,
            last_tool: ToolKind::Cloud,
            last_color_idx: 3,
            default_frame: BackdropPreset::MidnightSlate,
            frame_enabled: true,
            corner_radius: 24.0,
            annotation_shadow: false,
            use_prtsc: false,
            inline_overlay: false,
            hotkey_mods: 0x0002 | 0x0004,
            hotkey_vk: 0x41,
            pin_hotkey_mods: 0,
            pin_hotkey_vk: 0x72,
            auto_save_on_copy: true,
            save_dir: "C:\\Temp\\Shots".to_string(),
            auto_clean_days: 7,
        };
        orig.save_to(&tmp).unwrap();
        let loaded = AppSettings::load_from(&tmp);
        let _ = fs::remove_file(&tmp);
        assert_eq!(orig, loaded);
        assert_eq!(
            format_hotkey(loaded.hotkey_mods, loaded.hotkey_vk),
            "Ctrl + Shift + A"
        );
        assert_eq!(
            format_hotkey(loaded.pin_hotkey_mods, loaded.pin_hotkey_vk),
            "F3"
        );
        for lang in Language::ALL {
            assert!(!lang.strings().dock_copy.is_empty());
        }
    }
    #[test]
    fn settings_from_0_8_7_move_to_new_defaults_but_keep_choices() {
        let tmp = std::env::temp_dir().join(format!("dahodo-shot-old-{}.ini", std::process::id()));
        fs::write(
            &tmp,
            "palette=#FF5B3D,#F59E0B,#4ADE80,#123456,#C084FC,#F4F5F6,#181A20\ntext_style=glass\n\
             cloud_mode=freehand\ncloud_arc=small\ndefault_frame=slate\narrow_style=dashed\n",
        )
        .unwrap();
        let s = AppSettings::load_from(&tmp);
        assert_eq!(s.palette[0], Rgba::RED);
        assert_eq!(s.palette[3], Rgba::new(0x12, 0x34, 0x56, 255));
        assert_eq!(s.text_style, TextNoteStyle::Auto);
        assert_eq!(s.cloud_mode, CloudMode::Auto);
        assert_eq!(s.cloud_arc, CloudArcSize::Small);
        assert_eq!(s.default_frame, BackdropPreset::MidnightSlate);
        assert_eq!(s.arrow_style, ArrowStyle::Dashed);
        assert_eq!(s.last_tool, ToolKind::Arrow);
        assert_eq!(s.last_color_idx, 0);
        assert_eq!(s.pin_hotkey_mods, DEFAULT_PIN_HOTKEY_MODS);
        assert_eq!(s.pin_hotkey_vk, DEFAULT_PIN_HOTKEY_VK);

        // Once saved by this version, picking the old look again must stick.
        let mut picked = s.clone();
        picked.text_style = TextNoteStyle::Glass;
        picked.cloud_mode = CloudMode::Freehand;
        picked.default_frame = BackdropPreset::QuietGraphite;
        picked.palette[0] = Rgba::CORAL;
        picked.save_to(&tmp).unwrap();
        assert_eq!(AppSettings::load_from(&tmp), picked);
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn tool_kind_codes_roundtrip_all_variants() {
        for tool in ToolKind::ALL {
            assert_eq!(ToolKind::from_code(tool.code()), tool);
        }
        assert_eq!(ToolKind::from_code("unknown"), ToolKind::Arrow);
    }
}
