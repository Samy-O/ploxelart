//! PloxelArt in the browser: the converter compiled to WebAssembly.
//!
//! JavaScript calls [`convert_image`] with the image file's bytes and the
//! options from the page, and gets the SVG and its stats back.

use ploxelart::{
    convert, hex, lengths, parse_colour, Accent, Angle, Colour, LonePixels, Options, ACCENT_PEN,
    INK_PEN, SHADE_PEN,
};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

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
pub struct UiOptions {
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
pub struct Converted {
    svg: String,
    /// Size in art pixels (after undoing an upscale).
    width: usize,
    height: usize,
    /// Size of the image file, and image pixels per art pixel.
    image_width: u32,
    image_height: u32,
    scale: u32,
    /// Number of tones, including ink and paper.
    tones: usize,
    /// Ink colour, mid-tones, paper colour, as #rrggbb.
    palette: Vec<String>,
    mid_tones: Vec<ToneInfo>,
    width_mm: f64,
    height_mm: f64,
    layers: Vec<LayerStats>,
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

/// Decode an image file (PNG, GIF, BMP, JPEG or WebP) and convert it.
pub fn convert_bytes(bytes: &[u8], options: UiOptions) -> Result<Converted, String> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| format!("This file could not be read as an image: {e}"))?;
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
        image_width: img.width(),
        image_height: img.height(),
        scale: img.width() / out.width.max(1) as u32,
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

/// Convert an image file's bytes with the page's options.
#[wasm_bindgen(js_name = convertImage)]
pub fn convert_image(bytes: &[u8], options: JsValue) -> Result<JsValue, JsError> {
    let options: UiOptions =
        serde_wasm_bindgen::from_value(options).map_err(|e| JsError::new(&e.to_string()))?;
    let out = convert_bytes(bytes, options).map_err(|e| JsError::new(&e))?;
    out.serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|e| JsError::new(&e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> UiOptions {
        UiOptions {
            pixel_mm: 0.6,
            stroke_mm: 0.4,
            scale: 0,
            tones: None,
            dither_merge: 2,
            min_speck: 0,
            lone_pixels: "dash".into(),
            min_stroke_mm: 0.0,
            join: 1.0,
            ink: true,
            ink_pen: None,
            ink_stroke_mm: None,
            shade: true,
            accent: Vec::new(),
        }
    }

    #[test]
    fn converts_the_sample_like_the_cli() {
        let bytes = include_bytes!("../../../examples/sample_town.png");
        let out = convert_bytes(bytes, defaults()).unwrap();
        assert_eq!(out.svg, include_str!("../../../examples/sample_town.svg"));
        assert_eq!(out.mid_tones.len(), 2);
        // the sample is drawn at full size, not upscaled
        assert_eq!((out.image_width, out.scale, out.width), (320, 1, 320));
    }

    #[test]
    fn rejects_non_images() {
        assert!(convert_bytes(b"not an image", defaults()).is_err());
    }
}
