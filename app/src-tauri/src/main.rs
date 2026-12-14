// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};

use base64::Engine as _;
use gb_cities::{
    convert, hex, lengths, parse_colour, Accent, Angle, Colour, LonePixels, Options, ACCENT_PEN,
    INK_PEN, SHADE_PEN,
};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

const IMAGE_EXTENSIONS: &[&str] = &["png", "gif", "bmp", "jpg", "jpeg", "webp"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UiTone {
    spacing: u32,
    /// Degrees: 0, 45, 90 or 135.
    angle: i32,
    cross: bool,
    /// Pen colour, #rrggbb.
    pen: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UiAccent {
    /// Mid-tone, from 1 = darkest.
    tone: usize,
    spacing: u32,
    /// Degrees, or None to cross the tone's shading.
    angle: Option<i32>,
    pen: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UiOptions {
    pixel_mm: f64,
    stroke_mm: f64,
    scale: u32,
    /// One entry per mid-tone, darkest first; None for the defaults.
    tones: Option<Vec<UiTone>>,
    dither_merge: u8,
    min_speck: usize,
    /// "dash", "diagonal" or "drop".
    lone_pixels: String,
    min_stroke_mm: f64,
    join: f64,
    ink: bool,
    ink_pen: Option<String>,
    ink_stroke_mm: Option<f64>,
    shade: bool,
    #[serde(default)]
    accent: Vec<UiAccent>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LayerStats {
    name: String,
    colour: String,
    strokes: usize,
    drawn_mm: f64,
    pen_up_mm: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToneInfo {
    /// Mid-tone number, from 1 = darkest.
    level: usize,
    /// The tone's colour in the bitmap, as #rrggbb.
    colour: String,
    spacing: u32,
    angle: i32,
    cross: bool,
    /// Pen colour, as #rrggbb.
    pen: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Converted {
    svg: String,
    width: usize,
    height: usize,
    /// Number of tones, including ink and paper.
    tones: usize,
    /// Ink colour, mid-tones, paper colour, as #rrggbb.
    palette: Vec<String>,
    mid_tones: Vec<ToneInfo>,
    width_mm: f64,
    height_mm: f64,
    layers: Vec<LayerStats>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Source {
    path: String,
    name: String,
    data_url: String,
}

fn pen(c: Option<&str>, default: Colour) -> Result<Colour, String> {
    match c {
        Some(s) => parse_colour(s).ok_or_else(|| format!("colour {s}: use #rrggbb")),
        None => Ok(default),
    }
}

fn angle(deg: i32) -> Result<Angle, String> {
    Angle::from_degrees(deg).ok_or_else(|| format!("angle {deg}: use 0, 45, 90 or 135"))
}

fn to_options(o: UiOptions) -> Result<Options, String> {
    let pens = match &o.tones {
        Some(t) if !t.is_empty() => Some(
            t.iter()
                .map(|t| pen(t.pen.as_deref(), SHADE_PEN))
                .collect::<Result<Vec<_>, _>>()?,
        ),
        _ => None,
    };
    let (hatch, angles, cross) = match &o.tones {
        Some(t) if !t.is_empty() => (
            Some(t.iter().map(|t| t.spacing).collect()),
            Some(
                t.iter()
                    .map(|t| angle(t.angle))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            t.iter()
                .enumerate()
                .filter(|(_, t)| t.cross)
                .map(|(i, _)| i + 1)
                .collect(),
        ),
        _ => (None, None, Vec::new()),
    };
    Ok(Options {
        pixel_mm: o.pixel_mm,
        stroke_mm: o.stroke_mm,
        scale: o.scale,
        hatch,
        angles,
        cross,
        pens,
        dither_merge: o.dither_merge.min(3),
        min_speck: o.min_speck,
        lone_pixels: match o.lone_pixels.as_str() {
            "diagonal" => LonePixels::Diagonal,
            "drop" => LonePixels::Drop,
            _ => LonePixels::Dash,
        },
        min_stroke_mm: o.min_stroke_mm.max(0.0),
        join: o.join.max(0.0),
        ink: o.ink,
        ink_pen: pen(o.ink_pen.as_deref(), INK_PEN)?,
        ink_stroke_mm: o.ink_stroke_mm.filter(|w| *w > 0.0),
        shade: o.shade,
        accent: o
            .accent
            .into_iter()
            .map(|a| {
                Ok(Accent {
                    tone: a.tone,
                    spacing: a.spacing.max(1),
                    angle: a.angle.map(angle).transpose()?,
                    pen: pen(a.pen.as_deref(), ACCENT_PEN)?,
                })
            })
            .collect::<Result<_, String>>()?,
    })
}

#[tauri::command]
async fn pick_image(app: AppHandle) -> Option<String> {
    app.dialog()
        .file()
        .add_filter("Images", IMAGE_EXTENSIONS)
        .blocking_pick_file()
        .and_then(|f| f.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned())
}

/// The original bitmap as a data URL, for showing it next to the result.
#[tauri::command]
async fn load_source(path: String) -> Result<Source, String> {
    let p = Path::new(&path);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        return Err(format!(
            "{} is not a supported image (png, gif, bmp, jpg, webp)",
            p.display()
        ));
    }
    let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg".to_string(),
        other => format!("image/{other}"),
    };
    Ok(Source {
        name: p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        data_url: format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ),
        path,
    })
}

#[tauri::command]
async fn convert_image(path: String, options: UiOptions) -> Result<Converted, String> {
    let img = image::ImageReader::open(&path)
        .map_err(|e| format!("{path}: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("{path}: {e}"))?
        .decode()
        .map_err(|e| format!("{path}: {e}"))?;
    let opts = to_options(options)?;
    let out = convert(&img, &opts)?;
    let p = opts.pixel_mm;
    let layers = out
        .layers
        .iter()
        .map(|l| {
            let (draw, up) = lengths(&l.polylines);
            LayerStats {
                name: l.name.clone(),
                colour: hex(l.pen),
                strokes: l.polylines.len(),
                drawn_mm: draw * p,
                pen_up_mm: up * p,
            }
        })
        .collect();
    Ok(Converted {
        width_mm: out.width as f64 * p,
        height_mm: out.height as f64 * p,
        palette: out.palette.iter().map(|&c| hex(c)).collect(),
        mid_tones: out
            .styles
            .iter()
            .map(|s| ToneInfo {
                level: s.level,
                colour: hex(out.palette[s.level]),
                spacing: s.spacing,
                angle: s.angle.degrees(),
                cross: s.cross,
                pen: hex(s.pen),
            })
            .collect(),
        svg: out.svg,
        width: out.width,
        height: out.height,
        tones: out.tones,
        layers,
    })
}

/// Ask where to save and write the SVG. Returns the path, or None if cancelled.
#[tauri::command]
async fn save_svg(
    app: AppHandle,
    svg: String,
    suggested_name: String,
) -> Result<Option<String>, String> {
    let Some(file) = app
        .dialog()
        .file()
        .add_filter("SVG", &["svg"])
        .set_file_name(&suggested_name)
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let mut path: PathBuf = file.into_path().map_err(|e| e.to_string())?;
    if path.extension().is_none() {
        path.set_extension("svg");
    }
    std::fs::write(&path, svg).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Some(path.display().to_string()))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            pick_image,
            load_source,
            convert_image,
            save_svg
        ])
        .run(tauri::generate_context!())
        .expect("error while running GB Cities");
}
