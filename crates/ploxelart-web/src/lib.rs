//! PloxelArt in the browser: the converter compiled to WebAssembly.
//!
//! JavaScript opens an image file's bytes as a [`Picture`], which finds its art
//! pixels once, then calls [`Picture::convert`] with the options from the page
//! and gets the SVG and its stats back.

use ploxelart::{
    convert_art, has_many_colours, hex, lengths, parse_colour, read_art, tile_offset, Accent,
    Angle, Art, Colour, Crop, LonePixels, Options, Palette, ACCENT_PEN, INK_PEN, SHADE_PEN,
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
    /// Mid-tone (from 1) to draw this one as part of; None to draw it itself.
    #[serde(default)]
    merge: Option<usize>,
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

/// Part of the art, in art pixels.
#[derive(Deserialize)]
struct UiCrop {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiOptions {
    pixel_mm: f64,
    stroke_mm: f64,
    /// One entry per mid-tone, darkest first; None for the defaults.
    tones: Option<Vec<UiTone>>,
    /// Widest gap that hatch lines run across, in pixels.
    bridge: usize,
    under_ink: bool,
    dither_merge: u8,
    dither_all: bool,
    min_speck: usize,
    speck_ink: bool,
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
    crop: Option<UiCrop>,
    /// "gen1" or "gen2".
    #[serde(default)]
    palette: String,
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
    /// Size of the drawing in art pixels.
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

fn pen(c: Option<&str>, default: Colour) -> Result<Colour, String> {
    match c {
        Some(s) => parse_colour(s).ok_or_else(|| format!("colour {s}: use #rrggbb")),
        None => Ok(default),
    }
}

/// The palette mode named by the page: "gen2", or anything else for Gen 1.
fn palette(name: &str) -> Palette {
    match name {
        "gen2" => Palette::Gen2,
        _ => Palette::Gen1,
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
    let merge = o
        .tones
        .iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, t)| Some((i + 1, t.merge?)))
        .collect();
    Ok(Options {
        pixel_mm: o.pixel_mm,
        stroke_mm: o.stroke_mm,
        scale: 0,
        bridge: o.bridge.min(32),
        under_ink: o.under_ink,
        hatch,
        angles,
        cross,
        merge,
        pens,
        dither_merge: o.dither_merge.min(3),
        dither_all: o.dither_all,
        min_speck: o.min_speck,
        speck_ink: o.speck_ink,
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
        crop: o.crop.map(|c| Crop {
            x: c.x,
            y: c.y,
            width: c.width,
            height: c.height,
        }),
        palette: palette(&o.palette),
    })
}

/// An open image: the file as decoded, and its art pixels.
#[wasm_bindgen]
pub struct Picture {
    image: image::DynamicImage,
    art: Art,
    /// Image pixels per art pixel asked for; 0 = detect.
    scale: u32,
    palette: Palette,
}

impl Picture {
    /// Decode an image file (PNG, GIF, BMP, JPEG or WebP).
    /// `palette`: "gen1" or "gen2".
    pub fn from_bytes(bytes: &[u8], scale: u32, palette_name: &str) -> Result<Picture, String> {
        let image = image::load_from_memory(bytes)
            .map_err(|e| format!("This file could not be read as an image: {e}"))?;
        let palette = palette(palette_name);
        let art = read_art(&image, scale, palette);
        Ok(Picture {
            image,
            art,
            scale,
            palette,
        })
    }
}

#[wasm_bindgen]
impl Picture {
    /// `scale`: image pixels per art pixel; 0 detects it. `palette`: "gen1"
    /// or "gen2", how many colours resized images may be recovered with.
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: &[u8], scale: u32, palette: &str) -> Result<Picture, JsError> {
        Picture::from_bytes(bytes, scale, palette).map_err(|e| JsError::new(&e))
    }

    /// Read the art pixels again at another scale.
    #[wasm_bindgen(js_name = setScale)]
    pub fn set_scale(&mut self, scale: u32) {
        self.scale = scale;
        self.art = read_art(&self.image, scale, self.palette);
    }

    /// Read the art pixels again for another palette mode: "gen1" or "gen2".
    #[wasm_bindgen(js_name = setPalette)]
    pub fn set_palette(&mut self, name: &str) {
        self.palette = palette(name);
        self.art = read_art(&self.image, self.scale, self.palette);
    }

    /// Size of the image file.
    #[wasm_bindgen(getter, js_name = imageWidth)]
    pub fn image_width(&self) -> u32 {
        self.image.width()
    }

    #[wasm_bindgen(getter, js_name = imageHeight)]
    pub fn image_height(&self) -> u32 {
        self.image.height()
    }

    /// Size in art pixels.
    #[wasm_bindgen(getter)]
    pub fn width(&self) -> u32 {
        self.art.image.width()
    }

    #[wasm_bindgen(getter)]
    pub fn height(&self) -> u32 {
        self.art.image.height()
    }

    /// Image pixels per art pixel.
    #[wasm_bindgen(getter)]
    pub fn scale(&self) -> f64 {
        self.art.scale
    }

    /// The image was resized, and its pixels had to be recovered.
    #[wasm_bindgen(getter)]
    pub fn recovered(&self) -> bool {
        self.art.recovered
    }

    /// The art has too many colours to keep, as blurred images do.
    #[wasm_bindgen(getter, js_name = manyColours)]
    pub fn many_colours(&self) -> bool {
        has_many_colours(&self.art.image, self.palette)
    }

    /// The art has too many colours for Gen 1, but Gen 2 keeps them all.
    #[wasm_bindgen(getter, js_name = looksGen2)]
    pub fn looks_gen2(&self) -> bool {
        has_many_colours(&self.art.image, Palette::Gen1)
            && !has_many_colours(&self.art.image, Palette::Gen2)
    }

    /// The art pixels as RGBA bytes, for a canvas.
    pub fn rgba(&self) -> Vec<u8> {
        let pixels = self.art.image.pixels();
        pixels.flat_map(|p| [p.0[0], p.0[1], p.0[2], 255]).collect()
    }

    /// Where the game's 8 x 8 tiles start: [x, y], below 8.
    #[wasm_bindgen(js_name = tileOffset)]
    pub fn tile_offset(&self) -> Vec<u32> {
        let (x, y) = tile_offset(&self.art.image);
        vec![x as u32, y as u32]
    }

    /// Draw the art with the page's options.
    pub fn convert(&self, options: JsValue) -> Result<JsValue, JsError> {
        let options: UiOptions =
            serde_wasm_bindgen::from_value(options).map_err(|e| JsError::new(&e.to_string()))?;
        let out = convert_picture(&self.art, options).map_err(|e| JsError::new(&e))?;
        out.serialize(&serde_wasm_bindgen::Serializer::json_compatible())
            .map_err(|e| JsError::new(&e.to_string()))
    }
}

fn convert_picture(art: &Art, options: UiOptions) -> Result<Converted, String> {
    let opts = to_options(options)?;
    let out = convert_art(art, &opts)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> UiOptions {
        UiOptions {
            pixel_mm: 0.6,
            stroke_mm: 0.4,
            tones: None,
            bridge: 2,
            under_ink: true,
            dither_merge: 2,
            dither_all: false,
            min_speck: 0,
            speck_ink: false,
            lone_pixels: "dash".into(),
            min_stroke_mm: 0.0,
            join: 1.0,
            ink: true,
            ink_pen: None,
            ink_stroke_mm: None,
            shade: true,
            accent: Vec::new(),
            crop: None,
            palette: "gen1".into(),
        }
    }

    #[test]
    fn converts_the_sample_like_the_cli() {
        let bytes = include_bytes!("../../../examples/sample_town.png");
        let picture = Picture::from_bytes(bytes, 0, "gen1").unwrap();
        let out = convert_picture(&picture.art, defaults()).unwrap();
        assert_eq!(out.svg, include_str!("../../../examples/sample_town.svg"));
        assert_eq!(out.mid_tones.len(), 2);
        // the sample is drawn at full size, not upscaled
        assert_eq!(
            (picture.image_width(), picture.scale(), picture.width()),
            (320, 1.0, 320)
        );
        assert_eq!(picture.rgba().len(), 320 * 288 * 4);
        assert_eq!(picture.tile_offset(), vec![0, 0]);
    }

    #[test]
    fn rejects_non_images() {
        assert!(Picture::from_bytes(b"not an image", 0, "gen1").is_err());
    }

    #[test]
    fn gen2_keeps_every_colour() {
        let mut png = Vec::new();
        let img = image::RgbImage::from_fn(51, 16, |x, _| {
            let i = (x / 3) as u8;
            image::Rgb([i * 15, i * 15, 240 - i * 13])
        });
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut picture = Picture::from_bytes(&png, 0, "gen1").unwrap();
        assert!(picture.many_colours() && picture.looks_gen2());
        picture.set_palette("gen2");
        assert!(!picture.many_colours());
        let out = convert_picture(
            &picture.art,
            UiOptions {
                palette: "gen2".into(),
                ..defaults()
            },
        )
        .unwrap();
        assert_eq!((out.tones, out.mid_tones.len()), (17, 15));
    }

    #[test]
    fn merges_tones() {
        let bytes = include_bytes!("../../../examples/sample_town.png");
        let picture = Picture::from_bytes(bytes, 0, "gen1").unwrap();
        let tone = |merge| UiTone {
            spacing: 2,
            angle: 135,
            cross: false,
            pen: Some("#3f9aa5".into()),
            merge,
        };
        let out = |tones| {
            convert_picture(
                &picture.art,
                UiOptions {
                    tones: Some(tones),
                    ..defaults()
                },
            )
            .unwrap()
        };
        let apart = out(vec![tone(None), tone(None)]);
        let merged = out(vec![tone(None), tone(Some(1))]);
        assert_ne!(apart.svg, merged.svg);
        assert_eq!(merged.mid_tones.len(), 2);
        assert!(convert_picture(
            &picture.art,
            UiOptions {
                tones: Some(vec![tone(Some(2)), tone(Some(1))]),
                ..defaults()
            }
        )
        .is_err());
    }
}
