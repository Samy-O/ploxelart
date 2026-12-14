// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};

use base64::Engine as _;
use gb_cities::{convert, lengths, Options};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

const IMAGE_EXTENSIONS: &[&str] = &["png", "gif", "bmp", "jpg", "jpeg", "webp"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UiOptions {
    pixel_mm: f64,
    stroke_mm: f64,
    /// Comma-separated spacings, empty for the default.
    hatch: String,
    scale: u32,
    keep_dither: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LayerStats {
    name: String,
    strokes: usize,
    drawn_mm: f64,
    pen_up_mm: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Converted {
    svg: String,
    width: usize,
    height: usize,
    tones: usize,
    hatch: Vec<u32>,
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

fn parse_hatch(text: &str) -> Result<Option<Vec<u32>>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.split(',')
        .map(|v| {
            v.trim()
                .parse::<u32>()
                .map_err(|_| format!("hatch: '{}' is not a whole number", v.trim()))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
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
    let opts = Options {
        pixel_mm: options.pixel_mm,
        stroke_mm: options.stroke_mm,
        hatch: parse_hatch(&options.hatch)?,
        scale: options.scale,
        keep_dither: options.keep_dither,
    };
    let out = convert(&img, &opts)?;
    let p = opts.pixel_mm;
    let layers = out
        .layers
        .iter()
        .map(|l| {
            let (draw, up) = lengths(&l.polylines);
            LayerStats {
                name: l.name.to_string(),
                strokes: l.polylines.len(),
                drawn_mm: draw * p,
                pen_up_mm: up * p,
            }
        })
        .collect();
    Ok(Converted {
        width_mm: out.width as f64 * p,
        height_mm: out.height as f64 * p,
        svg: out.svg,
        width: out.width,
        height: out.height,
        tones: out.tones,
        hatch: out.hatch,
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
