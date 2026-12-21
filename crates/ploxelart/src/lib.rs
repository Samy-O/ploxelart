//! PloxelArt: turn pixel-art bitmaps into clean pen-plotter SVGs.
//!
//! Made for few-colour retro game art (Game Boy style: 4 shades), but works on
//! any bitmap with a small palette. The drawing has up to three layers, in
//! plotting order:
//!
//! * `shade`: hatching clipped to each mid-tone colour, denser for darker
//!   tones, at a chosen angle per tone, optionally crosshatched. Checkerboard
//!   dithering between the lightest mid-tone and the paper colour is merged
//!   into a flat area first, so it plots as even hatching instead of dots.
//! * `accent` (optional): extra hatching passes over chosen tones, in their
//!   own layer so they can be plotted with a second pen (darker or another
//!   colour).
//! * `ink`: pixels of the darkest colour, drawn as single centre-line strokes
//!   (pixel art's own outlines become clean lines, not boxes).
//!
//! The lightest colour is the paper and is not drawn.
//!
//! Images do not have to be pixel-exact: [`read_art`] undoes whole-number
//! upscales, and recovers the pixels of resized ones (see [`recover`]).

pub mod recover;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use image::{DynamicImage, Rgb, RgbImage};

/// Tone level per art pixel, `grid[y][x]`: 0 = darkest .. tones-1 = paper.
pub type Grid = Vec<Vec<usize>>;
pub type Mask = Vec<Vec<bool>>;
pub type Pt = (f64, f64);
pub type Seg = (Pt, Pt);
pub type Polyline = Vec<Pt>;

/// A pen colour, as RGB.
pub type Colour = [u8; 3];

/// Default pens: shading (when a tone's own colour is not known), accent
/// passes and the contour. Each tone's shading defaults to its colour in the
/// image.
pub const SHADE_PEN: Colour = [0x3f, 0x9a, 0xa5];
pub const ACCENT_PEN: Colour = [0xc2, 0x41, 0x0c];
pub const INK_PEN: Colour = [0, 0, 0];

/// `#rrggbb` (lower case).
pub fn hex(c: Colour) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// Parse `#rrggbb`, `rrggbb` or `#rgb`.
pub fn parse_colour(s: &str) -> Option<Colour> {
    let h = s.trim().trim_start_matches('#');
    let digit = |i: usize, n: usize| u8::from_str_radix(h.get(i..i + n)?, 16).ok();
    match h.len() {
        6 => Some([digit(0, 2)?, digit(2, 2)?, digit(4, 2)?]),
        3 => Some([digit(0, 1)? * 17, digit(1, 1)? * 17, digit(2, 1)? * 17]),
        _ => None,
    }
}

/// Hatch direction. Only pixel-aligned directions, so lines follow the art's grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Angle {
    /// 0°: ―
    Horizontal,
    /// 45°: ╱
    Up,
    /// 90°: |
    Vertical,
    /// 135°: ╲ (the default)
    Down,
}

impl Angle {
    /// 0, 45, 90 or 135 (any multiple of 180 added or removed).
    pub fn from_degrees(deg: i32) -> Option<Angle> {
        match deg.rem_euclid(180) {
            0 => Some(Angle::Horizontal),
            45 => Some(Angle::Up),
            90 => Some(Angle::Vertical),
            135 => Some(Angle::Down),
            _ => None,
        }
    }

    pub fn degrees(self) -> i32 {
        match self {
            Angle::Horizontal => 0,
            Angle::Up => 45,
            Angle::Vertical => 90,
            Angle::Down => 135,
        }
    }

    pub fn perpendicular(self) -> Angle {
        match self {
            Angle::Horizontal => Angle::Vertical,
            Angle::Vertical => Angle::Horizontal,
            Angle::Up => Angle::Down,
            Angle::Down => Angle::Up,
        }
    }
}

/// What to do with ink pixels that are not part of a horizontal or vertical run
/// (single dots and diagonal steps).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LonePixels {
    /// A short dash through each one (the default).
    Dash,
    /// Join diagonal steps with diagonal lines; dash the truly isolated ones.
    Diagonal,
    /// Leave them out.
    Drop,
}

/// Presets that trade detail for fewer pen lifts: each one sets a group of
/// [`Options`], which can be changed afterwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Simplify {
    /// Hatching stops at every pixel of another colour.
    Off,
    /// Hatch lines run on across tiny gaps and under the contour (the default).
    Light,
    /// Also merge all checkerboards and drop short strokes.
    Medium,
    /// Bridge wider gaps and absorb small spots.
    Strong,
}

impl Simplify {
    pub fn apply(self, opts: &mut Options) {
        let more = matches!(self, Simplify::Medium | Simplify::Strong);
        opts.bridge = match self {
            Simplify::Off => 0,
            Simplify::Light | Simplify::Medium => 2,
            Simplify::Strong => 3,
        };
        opts.under_ink = self != Simplify::Off;
        opts.dither_all = more;
        opts.min_speck = if self == Simplify::Strong { 6 } else { 0 };
        opts.min_stroke_mm = match self {
            Simplify::Off | Simplify::Light => 0.0,
            Simplify::Medium => 2.0,
            Simplify::Strong => 3.0,
        };
        opts.join = if more { 2.0 } else { 1.0 };
        opts.lone_pixels = if more {
            LonePixels::Diagonal
        } else {
            LonePixels::Dash
        };
    }
}

/// How the colours of the art become tones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Palette {
    /// Game Boy: a few shades. Up to 8 colours are kept, ranked by
    /// brightness; art with more is reduced to 4 brightness levels.
    #[default]
    Gen1,
    /// Game Boy Color: up to 32 colours are kept, each one its own tone. The
    /// darkest is still the contour and the lightest the paper.
    Gen2,
}

impl Palette {
    /// Most distinct colours kept as tones of their own.
    pub fn max_colours(self) -> usize {
        match self {
            Palette::Gen1 => 8,
            // 8 background palettes of 4 colours
            Palette::Gen2 => 32,
        }
    }
}

/// One pass of the optional third layer: extra hatching over one mid-tone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accent {
    /// Mid-tone to cover, from 1 = darkest mid-tone.
    pub tone: usize,
    /// Hatch spacing (every Nth line).
    pub spacing: u32,
    /// Direction; `None` crosses the tone's own shading angle.
    pub angle: Option<Angle>,
    /// Pen colour.
    pub pen: Colour,
}

impl Accent {
    /// A pass over `tone` with spacing 2, across the tone's shading.
    pub fn new(tone: usize) -> Self {
        Accent {
            tone,
            spacing: 2,
            angle: None,
            pen: ACCENT_PEN,
        }
    }
}

/// Part of the art to draw, in art pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crop {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// Conversion settings. The defaults reproduce the original PloxelArt look.
#[derive(Clone, Debug)]
pub struct Options {
    /// Size of one art pixel on paper, in millimetres.
    pub pixel_mm: f64,
    /// Pen width written into the SVG (display only).
    pub stroke_mm: f64,
    /// Image pixels per art pixel; 0 = detect.
    pub scale: u32,
    /// Widest gap, in pixels, that a hatch line runs straight across instead
    /// of stopping and starting again. 0 = stop at every gap.
    pub bridge: usize,
    /// Let hatching run on under the contour, which is drawn over it. Pixels
    /// of the contour then do not count towards a gap. Needs the ink layer.
    pub under_ink: bool,
    /// Hatch spacing per mid-tone, darkest first (every Nth line; 0 leaves the
    /// tone blank). One value applies to all tones. `None`: 2 for the darkest
    /// mid-tone up to 4 for the lightest.
    pub hatch: Option<Vec<u32>>,
    /// Hatch angle per mid-tone, darkest first. One value applies to all tones.
    /// `None`: all 135° (╲).
    pub angles: Option<Vec<Angle>>,
    /// Mid-tones (from 1 = darkest) that also get hatching at the perpendicular angle.
    pub cross: Vec<usize>,
    /// Mid-tones drawn as part of another one, as (tone, into), both from
    /// 1 = darkest: the pixels of `tone` take on `into` before any shading,
    /// so the two are hatched as one area with the shading of `into`.
    /// `into` 0 draws the tone as part of the contour.
    /// Chains are followed: (3, 2) and (2, 1) draw tone 3 as tone 1.
    pub merge: Vec<(usize, usize)>,
    /// Pen colour per mid-tone, darkest first. One value applies to all tones.
    /// `None`: each tone's own colour in the image.
    pub pens: Option<Vec<Colour>>,
    /// Dither merging: 0 = off, 1 = gentle, 2 = normal, 3 = strong.
    pub dither_merge: u8,
    /// Merge checkerboards between any mid-tones and the paper, not only
    /// between the lightest mid-tone and the paper.
    pub dither_all: bool,
    /// Areas of one tone smaller than this many pixels take the colour around
    /// them. 0 or 1 = keep everything.
    pub min_speck: usize,
    /// Let `min_speck` also change the contour: drop its specks, and fill
    /// small areas enclosed by it. Otherwise the contour is kept as it is.
    pub speck_ink: bool,
    /// Ink pixels outside horizontal and vertical runs.
    pub lone_pixels: LonePixels,
    /// Hatching strokes shorter than this (mm, after joining) are left out.
    /// Ink is kept whole; use `lone_pixels` to thin it.
    pub min_stroke_mm: f64,
    /// Scale for how far apart lines may be and still be joined without
    /// lifting the pen; 0 = always lift.
    pub join: f64,
    /// Draw the ink layer.
    pub ink: bool,
    /// Pen colour of the ink layer.
    pub ink_pen: Colour,
    /// Pen width of the ink layer in mm (display only); `None`: `stroke_mm`.
    pub ink_stroke_mm: Option<f64>,
    /// Draw the shade layer.
    pub shade: bool,
    /// Accent passes, drawn in their own layer. Empty: no accent layer.
    pub accent: Vec<Accent>,
    /// Draw only this part. Tones are still those of the whole image, so
    /// several crops of one image match. `None`: everything.
    pub crop: Option<Crop>,
    /// How colours become tones.
    pub palette: Palette,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            pixel_mm: 0.6,
            stroke_mm: 0.4,
            scale: 0,
            bridge: 2,
            under_ink: true,
            hatch: None,
            angles: None,
            cross: Vec::new(),
            merge: Vec::new(),
            pens: None,
            dither_merge: 2,
            dither_all: false,
            min_speck: 0,
            speck_ink: false,
            lone_pixels: LonePixels::Dash,
            min_stroke_mm: 0.0,
            join: 1.0,
            ink: true,
            ink_pen: INK_PEN,
            ink_stroke_mm: None,
            shade: true,
            accent: Vec::new(),
            crop: None,
            palette: Palette::Gen1,
        }
    }
}

/// Resolved shading for one mid-tone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToneStyle {
    /// Tone level in the grid (1 = darkest mid-tone).
    pub level: usize,
    pub spacing: u32,
    pub angle: Angle,
    pub cross: bool,
    pub pen: Colour,
}

/// One plotter layer: one pen. Its name, colour and strokes, in plotting order.
#[derive(Clone, Debug)]
pub struct Layer {
    /// `shade`, `accent` or `ink`; with `-rrggbb` added when that kind of
    /// layer is split over several pens.
    pub name: String,
    pub pen: Colour,
    /// Pen width in mm, written into the SVG (display only).
    pub stroke_mm: f64,
    pub polylines: Vec<Polyline>,
}

/// Result of [`convert`].
#[derive(Clone, Debug)]
pub struct Conversion {
    /// Size in art pixels.
    pub width: usize,
    pub height: usize,
    /// Number of tones found (including ink and paper).
    pub tones: usize,
    /// Most common colour of each tone, darkest first.
    pub palette: Vec<[u8; 3]>,
    /// Shading used per mid-tone, darkest first.
    pub styles: Vec<ToneStyle>,
    pub layers: Vec<Layer>,
    pub svg: String,
}

/// Convert a bitmap into a plotter drawing.
pub fn convert(img: &DynamicImage, opts: &Options) -> Result<Conversion, String> {
    convert_art(&read_art(img, opts.scale, opts.palette), opts)
}

/// Like [`convert`], for art read before; `opts.scale` is not used.
pub fn convert_art(art: &Art, opts: &Options) -> Result<Conversion, String> {
    let (mut grid, tones, palette) = tone_grid_with(
        &art.image,
        opts.palette.max_colours(),
        4,
        opts.palette == Palette::Gen2,
    );
    let styles = tone_styles(tones, &palette, opts)?;
    let mids = tones.saturating_sub(2);
    if let Some(a) = opts.accent.iter().find(|a| a.tone == 0 || a.tone > mids) {
        return Err(format!(
            "accent tone {} does not exist: this image has {mids} mid-tone(s)",
            a.tone
        ));
    }

    let merged = merge_tones(&mut grid, mids, &opts.merge)?;

    let paper = tones - 1;
    if let Some((win, frac)) = dither_strength(opts.dither_merge) {
        if tones >= 3 {
            grid = undither(&grid, paper - 1, paper, win, frac);
        }
        if opts.dither_all {
            for tone in (1..paper.saturating_sub(1)).rev() {
                for other in (tone + 1..=paper).rev() {
                    grid = undither(&grid, tone, other, win, frac);
                }
            }
        }
    }
    if opts.min_speck > 1 {
        absorb_spots(&mut grid, opts.min_speck, !opts.speck_ink);
    }
    if let Some(c) = opts.crop {
        let (h, w) = (grid.len(), grid.first().map_or(0, |r| r.len()));
        let fits = |start: usize, len: usize, max: usize| {
            len > 0 && start.checked_add(len).is_some_and(|end| end <= max)
        };
        if !fits(c.x, c.width, w) || !fits(c.y, c.height, h) {
            return Err(format!(
                "crop {},{} {} x {} does not fit: the art is {w} x {h} pixels",
                c.x, c.y, c.width, c.height
            ));
        }
        grid = grid[c.y..c.y + c.height]
            .iter()
            .map(|row| row[c.x..c.x + c.width].to_vec())
            .collect();
    }

    // Merged tones have no pixels left: leave out their (empty) layers.
    let drawn: Vec<ToneStyle> = styles
        .iter()
        .filter(|st| !merged.contains(&st.level))
        .copied()
        .collect();
    let mut layers = plot_layers(&grid, &drawn, opts);
    if opts.min_stroke_mm > 0.0 {
        let min_px = opts.min_stroke_mm / opts.pixel_mm;
        for layer in layers.iter_mut().filter(|l| l.name != "ink") {
            layer.polylines.retain(|pl| polyline_length(pl) >= min_px);
        }
    }
    let (height, width) = (grid.len(), grid.first().map_or(0, |r| r.len()));
    let svg = render_svg(&layers, width, height, opts.pixel_mm);
    Ok(Conversion {
        width,
        height,
        tones,
        palette,
        styles,
        layers,
        svg,
    })
}

/// Redraw merged mid-tones as the tone they are merged into. Tones keep their
/// numbers: a merged tone just has no pixels left. Returns the merged tones.
fn merge_tones(
    grid: &mut Grid,
    mids: usize,
    merge: &[(usize, usize)],
) -> Result<Vec<usize>, String> {
    if merge.is_empty() {
        return Ok(Vec::new());
    }
    let mut into: Vec<usize> = (0..=mids).collect();
    for &(tone, target) in merge {
        // Tones are merged into another mid-tone, or into the contour (0).
        for (t, least) in [(tone, 1), (target, 0)] {
            if t < least || t > mids {
                return Err(format!(
                    "merged tone {t} does not exist: this image has {mids} mid-tone(s)"
                ));
            }
        }
        if tone != target {
            into[tone] = target;
        }
    }
    // Follow chains to the tone that is drawn; a loop has none.
    let mut level: Vec<usize> = (0..mids + 2).collect();
    for (tone, drawn) in level.iter_mut().enumerate().take(mids + 1).skip(1) {
        let mut t = tone;
        for _ in 0..=mids {
            t = into[t];
        }
        if into[t] != t {
            return Err(format!(
                "tone {tone} is merged in a loop: one of its tones must stay unmerged"
            ));
        }
        *drawn = t;
    }
    for v in grid.iter_mut().flatten() {
        *v = level[*v];
    }
    Ok((1..=mids).filter(|&t| level[t] != t).collect())
}

/// (window radius, minimum share) for a dither merge strength; None = off.
fn dither_strength(level: u8) -> Option<(usize, f64)> {
    match level {
        0 => None,
        1 => Some((1, 0.35)),
        2 => Some((2, 0.3)),
        _ => Some((3, 0.2)),
    }
}

// ------------------------------------------------------------------------- //
// Bitmap -> grid of tone levels
// ------------------------------------------------------------------------- //

pub fn luminance(c: [u8; 3]) -> f64 {
    0.299 * c[0] as f64 + 0.587 * c[1] as f64 + 0.114 * c[2] as f64
}

/// Flatten transparency onto white paper.
fn flatten(img: &DynamicImage) -> RgbImage {
    let rgba = img.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let p = rgba.get_pixel(x, y).0;
        let a = p[3] as f64 / 255.0;
        let mix = |c: u8| (c as f64 * a + 255.0 * (1.0 - a)).round() as u8;
        Rgb([mix(p[0]), mix(p[1]), mix(p[2])])
    })
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// Size of one art pixel in image pixels, for upscaled screenshots.
pub fn detect_scale(img: &RgbImage) -> u32 {
    let (w, h) = img.dimensions();
    let mut g = 0;
    for y in (0..h).step_by((h / 64).max(1) as usize) {
        let mut n = 1;
        for x in 1..=w {
            if x < w && img.get_pixel(x, y) == img.get_pixel(x - 1, y) {
                n += 1;
            } else {
                g = gcd(g, n);
                n = 1;
            }
        }
    }
    for x in (0..w).step_by((w / 64).max(1) as usize) {
        let mut n = 1;
        for y in 1..=h {
            if y < h && img.get_pixel(x, y) == img.get_pixel(x, y - 1) {
                n += 1;
            } else {
                g = gcd(g, n);
                n = 1;
            }
        }
    }
    g.max(1)
}

/// A bitmap reduced to one pixel per art pixel.
#[derive(Clone, Debug)]
pub struct Art {
    pub image: RgbImage,
    /// Image pixels per art pixel.
    pub scale: f64,
    /// The image was resized or blurred, and its pixels had to be recovered.
    pub recovered: bool,
}

/// Find the art pixels of a bitmap. `scale` is the number of image pixels per
/// art pixel; 0 detects it, and also recovers resized images with up to
/// `palette.max_colours()` colours.
pub fn read_art(img: &DynamicImage, scale: u32, palette: Palette) -> Art {
    let rgb = flatten(img);
    let s = if scale == 0 {
        detect_scale(&rgb)
    } else {
        scale.min(rgb.width()).min(rgb.height()).max(1)
    };
    if scale == 0 && s == 1 && looks_resized(&rgb, palette) {
        if let Some(r) = recover::recover(&rgb, palette.max_colours()) {
            return Art {
                image: r.image,
                scale: r.pitch,
                recovered: true,
            };
        }
    }
    let image = if s > 1 {
        RgbImage::from_fn(rgb.width() / s, rgb.height() / s, |x, y| {
            *rgb.get_pixel(x * s + s / 2, y * s + s / 2)
        })
    } else {
        rgb
    };
    Art {
        image,
        scale: s as f64,
        recovered: false,
    }
}

/// Whether an image has more colours than `palette` keeps, so that they would
/// be grouped by brightness instead.
pub fn has_many_colours(img: &RgbImage, palette: Palette) -> bool {
    let mut colours: HashSet<Colour> = HashSet::new();
    for p in img.pixels() {
        colours.insert(p.0);
        if colours.len() > 4096 {
            return true;
        }
    }
    let mut colours: Vec<Colour> = colours.into_iter().collect();
    cluster_colours(&mut colours).len() > palette.max_colours()
}

/// Whether an image is not pixel-exact art: it has blended colours, or no
/// detail as small as one pixel.
fn looks_resized(img: &RgbImage, palette: Palette) -> bool {
    if has_many_colours(img, palette) {
        return true;
    }
    let (w, h) = img.dimensions();
    let at = |x, y| img.get_pixel(x, y);
    let single_x = |x, y| at(x, y) != at(x - 1, y) && at(x, y) != at(x + 1, y);
    let single_y = |x, y| at(x, y) != at(x, y - 1) && at(x, y) != at(x, y + 1);
    !((0..h).any(|y| (1..w.saturating_sub(1)).any(|x| single_x(x, y)))
        || (0..w).any(|x| (1..h.saturating_sub(1)).any(|y| single_y(x, y))))
}

/// Where the game's 8 x 8 tiles start, as (x, y) below 8: the offset at which
/// the art is made of the fewest different tiles.
pub fn tile_offset(art: &RgbImage) -> (usize, usize) {
    const TILE: usize = 8;
    let (w, h) = (art.width() as usize, art.height() as usize);
    if w < TILE * 3 || h < TILE * 3 || w * h > 1 << 21 {
        return (0, 0);
    }
    let pixels: Vec<u64> = art
        .pixels()
        .map(|p| u64::from_be_bytes([0, 0, 0, 0, 1, p.0[0], p.0[1], p.0[2]]))
        .collect();
    // Hash every 8 x 1 strip once, then combine strips into tiles.
    let mix = |a: u64, b: u64| (a.rotate_left(5) ^ b).wrapping_mul(0x517c_c1b7_2722_0a95);
    let strips: Vec<u64> = (0..w * h)
        .map(|i| {
            let end = (i + TILE).min(w * h);
            pixels[i..end].iter().fold(0, |a, &b| mix(a, b))
        })
        .collect();
    let mut best = (f64::INFINITY, (0, 0));
    for oy in 0..TILE {
        for ox in 0..TILE {
            let mut tiles = HashSet::new();
            let mut n = 0;
            for y in (oy..=h - TILE).step_by(TILE) {
                for x in (ox..=w - TILE).step_by(TILE) {
                    tiles.insert((0..TILE).fold(0, |a, r| mix(a, strips[(y + r) * w + x])));
                    n += 1;
                }
            }
            let share = tiles.len() as f64 / n as f64;
            if share < best.0 {
                best = (share, (ox, oy));
            }
        }
    }
    best.1
}

/// Sort colours by brightness and group near-identical ones (rips often have
/// two almost equal whites).
fn cluster_colours(colours: &mut [Colour]) -> Vec<Vec<Colour>> {
    colours.sort_by(|a, b| luminance(*a).total_cmp(&luminance(*b)).then(a.cmp(b)));
    let mut clusters: Vec<Vec<Colour>> = Vec::new();
    for c in colours.iter().copied() {
        let near = |o: &Colour| {
            c.iter()
                .zip(o)
                .map(|(a, b)| a.abs_diff(*b) as u32)
                .sum::<u32>()
                < 24
        };
        match clusters.iter_mut().find(|cl| near(&cl[0])) {
            Some(cl) => cl.push(c),
            None => clusters.push(vec![c]),
        }
    }
    clusters
}

/// Return (grid, tones, palette). Images with 2..=max_colours distinct colours
/// (after merging near-identical ones) keep them, ranked by brightness; others
/// are quantized into `levels` brightness bands. The palette holds the most
/// common colour of each tone.
pub fn tone_grid(rgb: &RgbImage, max_colours: usize, levels: usize) -> (Grid, usize, Vec<[u8; 3]>) {
    tone_grid_with(rgb, max_colours, levels, false)
}

/// Whether a colour is a near-black grey, as Game Boy Color art uses for its
/// outlines: dark, and with no clear hue.
fn near_black(c: Colour) -> bool {
    let (lo, hi) = (*c.iter().min().unwrap(), *c.iter().max().unwrap());
    hi <= 80 && hi - lo <= 40
}

/// [`tone_grid`]; with `blacks_are_ink`, all near-black greys are the ink
/// tone together, so that a darker sprite colour does not push the outlines
/// down into the mid-tones.
fn tone_grid_with(
    rgb: &RgbImage,
    max_colours: usize,
    levels: usize,
    blacks_are_ink: bool,
) -> (Grid, usize, Vec<[u8; 3]>) {
    let mut counts: HashMap<[u8; 3], usize> = HashMap::new();
    for p in rgb.pixels() {
        *counts.entry(p.0).or_default() += 1;
    }
    let mut colours: Vec<[u8; 3]> = counts.keys().copied().collect();
    let mut clusters = cluster_colours(&mut colours);
    if blacks_are_ink {
        let (blacks, rest): (Vec<_>, Vec<_>) =
            clusters.iter().cloned().partition(|cl| near_black(cl[0]));
        if blacks.len() > 1 && !rest.is_empty() {
            clusters = std::iter::once(blacks.concat()).chain(rest).collect();
        }
    }

    let mut level: HashMap<[u8; 3], usize> = HashMap::new();
    let tones;
    if (2..=max_colours).contains(&clusters.len()) {
        for (i, cl) in clusters.iter().enumerate() {
            for c in cl {
                level.insert(*c, i);
            }
        }
        tones = clusters.len();
    } else {
        tones = levels;
        for c in &colours {
            level.insert(
                *c,
                ((luminance(*c) / 256.0 * levels as f64) as usize).min(levels - 1),
            );
        }
    }

    let mut palette = vec![([255u8; 3], 0usize); tones];
    for c in &colours {
        let (best, n) = &mut palette[level[c]];
        if counts[c] > *n {
            *best = *c;
            *n = counts[c];
        }
    }
    let grid = (0..rgb.height())
        .map(|y| {
            (0..rgb.width())
                .map(|x| level[&rgb.get_pixel(x, y).0])
                .collect()
        })
        .collect();
    (grid, tones, palette.into_iter().map(|(c, _)| c).collect())
}

/// Pixels inside a checkerboard of `tone` and `paper` become `tone`.
pub fn undither(grid: &Grid, tone: usize, paper: usize, win: usize, min_frac: f64) -> Grid {
    let h = grid.len();
    let w = grid.first().map_or(0, |r| r.len());
    let mut out = grid.clone();
    for y in 0..h {
        for x in 0..w {
            if grid[y][x] != tone && grid[y][x] != paper {
                continue;
            }
            let (mut n, mut t) = (0usize, 0usize);
            for row in &grid[y.saturating_sub(win)..(y + win + 1).min(h)] {
                for &v in &row[x.saturating_sub(win)..(x + win + 1).min(w)] {
                    if v == tone || v == paper {
                        n += 1;
                        t += (v == tone) as usize;
                    }
                }
            }
            if n > 0 {
                let f = t as f64 / n as f64;
                if min_frac <= f && f <= 1.0 - min_frac {
                    out[y][x] = tone;
                }
            }
        }
    }
    out
}

/// Areas of one tone smaller than `min_px` take the most common tone bordering
/// them. Pixels touching at a corner count as one area (8-connected), so
/// diagonal steps in outlines are kept with the outline they belong to.
pub fn remove_specks(grid: &mut Grid, min_px: usize) {
    absorb_spots(grid, min_px, false);
}

/// [`remove_specks`]; with `keep_ink`, the ink neither loses nor gains pixels.
fn absorb_spots(grid: &mut Grid, min_px: usize, keep_ink: bool) {
    let h = grid.len();
    let w = grid.first().map_or(0, |r| r.len());
    let mut seen = vec![vec![false; w]; h];
    for y0 in 0..h {
        for x0 in 0..w {
            if seen[y0][x0] {
                continue;
            }
            let tone = grid[y0][x0];
            let mut comp = vec![(x0, y0)];
            let mut border: HashMap<usize, usize> = HashMap::new();
            seen[y0][x0] = true;
            let mut i = 0;
            while i < comp.len() {
                let (x, y) = comp[i];
                i += 1;
                let (l, u) = (x.wrapping_sub(1), y.wrapping_sub(1));
                let around = [
                    (l, y),
                    (x + 1, y),
                    (x, u),
                    (x, y + 1),
                    (l, u),
                    (x + 1, u),
                    (l, y + 1),
                    (x + 1, y + 1),
                ];
                for (nx, ny) in around {
                    if nx >= w || ny >= h {
                        continue;
                    }
                    if grid[ny][nx] == tone {
                        if !seen[ny][nx] {
                            seen[ny][nx] = true;
                            comp.push((nx, ny));
                        }
                    } else if !(keep_ink && grid[ny][nx] == 0) {
                        *border.entry(grid[ny][nx]).or_default() += 1;
                    }
                }
            }
            if comp.len() < min_px && !(keep_ink && tone == 0) {
                if let Some((&into, _)) = border
                    .iter()
                    .max_by_key(|&(&t, &n)| (n, std::cmp::Reverse(t)))
                {
                    for &(x, y) in &comp {
                        grid[y][x] = into;
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------------------- //
// Strokes
// ------------------------------------------------------------------------- //

/// (start, end) index pairs of true runs, end exclusive.
pub fn runs(cells: &[bool]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for i in 0..=cells.len() {
        let v = i < cells.len() && cells[i];
        match (v, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    out
}

fn is_set(mask: &Mask, x: i64, y: i64) -> bool {
    y >= 0
        && x >= 0
        && (y as usize) < mask.len()
        && (x as usize) < mask[y as usize].len()
        && mask[y as usize][x as usize]
}

/// Centre-line strokes through mask pixels.
///
/// Horizontal and vertical runs of 2+ pixels become one stroke each. Pixels
/// covered by neither (diagonal steps, single dots) are handled per `lone`.
pub fn ink_strokes(mask: &Mask, lone: LonePixels) -> Vec<Seg> {
    let h = mask.len();
    let w = mask.first().map_or(0, |r| r.len());
    let mut covered = vec![vec![false; w]; h];
    let mut segs = Vec::new();
    for y in 0..h {
        for (a, b) in runs(&mask[y]) {
            if b - a >= 2 {
                let yc = y as f64 + 0.5;
                segs.push(((a as f64 + 0.5, yc), (b as f64 - 0.5, yc)));
                covered[y][a..b].iter_mut().for_each(|c| *c = true);
            }
        }
    }
    for x in 0..w {
        let col: Vec<bool> = (0..h).map(|y| mask[y][x]).collect();
        for (a, b) in runs(&col) {
            if b - a >= 2 {
                let xc = x as f64 + 0.5;
                segs.push(((xc, a as f64 + 0.5), (xc, b as f64 - 0.5)));
                (a..b).for_each(|y| covered[y][x] = true);
            }
        }
    }
    if lone == LonePixels::Diagonal {
        // Link diagonal neighbours that touch only by a corner.
        for y in 0..h.saturating_sub(1) {
            for x in 0..w {
                if !mask[y][x] {
                    continue;
                }
                let (xi, yi) = (x as i64, y as i64);
                for dx in [-1i64, 1] {
                    if is_set(mask, xi + dx, yi + 1)
                        && !is_set(mask, xi + dx, yi)
                        && !is_set(mask, xi, yi + 1)
                    {
                        let (cx, cy) = (x as f64 + 0.5, y as f64 + 0.5);
                        segs.push(((cx, cy), (cx + dx as f64, cy + 1.0)));
                        covered[y][x] = true;
                        covered[y + 1][(xi + dx) as usize] = true;
                    }
                }
            }
        }
    }
    if lone != LonePixels::Drop {
        for y in 0..h {
            for x in 0..w {
                if mask[y][x] && !covered[y][x] {
                    let (xf, yc) = (x as f64, y as f64 + 0.5);
                    segs.push(((xf + 0.2, yc), (xf + 0.8, yc)));
                }
            }
        }
    }
    segs
}

/// Hatch segments in one direction (every `every`th line of the pixel grid),
/// clipped to mask pixels.
///
/// Horizontal and vertical lines run through pixel centres; diagonal lines
/// cross each pixel corner to corner. A run of mask pixels along a line
/// becomes one straight segment.
pub fn hatch(mask: &Mask, every: u32, angle: Angle) -> Vec<Seg> {
    let h = mask.len() as i64;
    let w = mask.first().map_or(0, |r| r.len()) as i64;
    let every = every.max(1) as i64;
    let mut segs = Vec::new();
    match angle {
        Angle::Horizontal => {
            for y in (0..h).filter(|y| y % every == 0) {
                for (a, b) in runs(&mask[y as usize]) {
                    let yc = y as f64 + 0.5;
                    segs.push(((a as f64, yc), (b as f64, yc)));
                }
            }
        }
        Angle::Vertical => {
            for x in (0..w).filter(|x| x % every == 0) {
                let col: Vec<bool> = (0..h).map(|y| mask[y as usize][x as usize]).collect();
                for (a, b) in runs(&col) {
                    let xc = x as f64 + 0.5;
                    segs.push(((xc, a as f64), (xc, b as f64)));
                }
            }
        }
        Angle::Down => {
            // lines x - y = c; pixel (x, x - c) is crossed from (x, x-c) to (x+1, x-c+1)
            for c in (-(h - 1)..w).filter(|c| c.rem_euclid(every) == 0) {
                let (x0, x1) = (c.max(0), w.min(h + c));
                let cells: Vec<bool> = (x0..x1)
                    .map(|x| mask[(x - c) as usize][x as usize])
                    .collect();
                for (a, b) in runs(&cells) {
                    let (s, e) = (x0 + a as i64, x0 + b as i64);
                    segs.push(((s as f64, (s - c) as f64), (e as f64, (e - c) as f64)));
                }
            }
        }
        Angle::Up => {
            // lines x + y = c; pixel (x, c-1-x) is crossed from (x, c-x) to (x+1, c-1-x)
            for c in (1..w + h).filter(|c| c.rem_euclid(every) == 0) {
                let (x0, x1) = ((c - h).max(0), w.min(c));
                let cells: Vec<bool> = (x0..x1)
                    .map(|x| mask[(c - 1 - x) as usize][x as usize])
                    .collect();
                for (a, b) in runs(&cells) {
                    let (s, e) = (x0 + a as i64, x0 + b as i64);
                    segs.push(((s as f64, (c - s) as f64), (e as f64, (c - e) as f64)));
                }
            }
        }
    }
    segs
}

/// A tone's mask with its gaps of up to `gap` pixels along `angle` closed, so
/// that hatch lines run on across them. Pixels set in `hidden` (under the
/// contour) do not count towards a gap.
fn bridge(mask: &Mask, angle: Angle, gap: usize, hidden: Option<&Mask>) -> Mask {
    let mut out = mask.clone();
    if gap == 0 && hidden.is_none() {
        return out;
    }
    // hidden pixels included
    let longest = gap as i64 + 10;
    let (dx, dy) = match angle {
        Angle::Horizontal => (1, 0),
        Angle::Vertical => (0, 1),
        Angle::Down => (1, 1),
        Angle::Up => (1, -1),
    };
    for y in 0..mask.len() as i64 {
        for x in 0..mask[0].len() as i64 {
            if !is_set(mask, x, y) || is_set(mask, x + dx, y + dy) {
                continue;
            }
            let mut visible = 0;
            for k in 1..=longest {
                let (u, v) = (x + dx * k, y + dy * k);
                if is_set(mask, u, v) {
                    for j in 1..k {
                        out[(y + dy * j) as usize][(x + dx * j) as usize] = true;
                    }
                    break;
                }
                if !hidden.is_some_and(|h| is_set(h, u, v)) {
                    visible += 1;
                }
                if visible > gap {
                    break;
                }
            }
        }
    }
    out
}

fn add_mask(mask: &mut Mask, other: &Mask) {
    for (row, more) in mask.iter_mut().zip(other) {
        for (a, b) in row.iter_mut().zip(more) {
            *a |= b;
        }
    }
}

/// Hatch a tone in one or more directions and join the lines up, as far as
/// `opts.bridge` and `opts.under_ink` let them leave the tone.
fn shade_tone(
    grid: &Grid,
    level: usize,
    spacing: u32,
    angles: &[Angle],
    opts: &Options,
) -> Vec<Polyline> {
    let own = tone_mask(grid, level);
    let hidden = (opts.ink && opts.under_ink).then(|| tone_mask(grid, 0));
    let mut reach = own.clone();
    let mut segs = Vec::new();
    for &angle in angles {
        let mask = bridge(&own, angle, opts.bridge, hidden.as_ref());
        segs.extend(hatch(&mask, spacing, angle));
        add_mask(&mut reach, &mask);
    }
    if let Some(hidden) = &hidden {
        add_mask(&mut reach, hidden);
    }
    order_and_chain(&segs, &reach, spacing as f64 * 1.05 * opts.join)
}

/// The original 45° hatching (lines x - y = c); kept for compatibility.
pub fn diagonal_hatch(mask: &Mask, every: u32) -> Vec<Seg> {
    hatch(mask, every, Angle::Down)
}

fn dist(p: Pt, q: Pt) -> f64 {
    (p.0 - q.0).hypot(p.1 - q.1)
}

/// True if the straight connector p->q stays on mask pixels.
fn inside(mask: &Mask, p: Pt, q: Pt) -> bool {
    let h = mask.len() as i64;
    let w = mask.first().map_or(0, |r| r.len()) as i64;
    // a point on a pixel edge counts if any pixel touching it is in the mask
    let on = |x: f64, y: f64| {
        let xs = [(x - 1e-6) as i64, (x + 1e-6) as i64];
        let ys = [(y - 1e-6) as i64, (y + 1e-6) as i64];
        xs.iter().any(|&xi| {
            ys.iter().any(|&yi| {
                (0..w).contains(&xi) && (0..h).contains(&yi) && mask[yi as usize][xi as usize]
            })
        })
    };
    let n = ((dist(p, q) * 4.0) as usize).max(2);
    (0..=n).all(|i| {
        let t = i as f64 / n as f64;
        on(p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t)
    })
}

/// Greedy nearest-neighbour ordering into polylines.
///
/// Segments may be reversed. When the next segment starts within `join_tol`
/// of the pen and the connector stays inside `mask`, the pen stays down.
pub fn order_and_chain(segs: &[Seg], mask: &Mask, join_tol: f64) -> Vec<Polyline> {
    const CELL: f64 = 8.0;
    let key = |p: Pt| ((p.0 / CELL).floor() as i64, (p.1 / CELL).floor() as i64);
    let mut buckets: HashMap<(i64, i64), BTreeSet<usize>> = HashMap::new();
    for (i, &(a, b)) in segs.iter().enumerate() {
        buckets.entry(key(a)).or_default().insert(i);
        buckets.entry(key(b)).or_default().insert(i);
    }

    let nearest = |buckets: &HashMap<(i64, i64), BTreeSet<usize>>, pt: Pt| -> (f64, usize, bool) {
        let (cx, cy) = key(pt);
        let mut best: Option<(f64, usize, bool)> = None;
        let mut r: i64 = 0;
        loop {
            for gx in cx - r..=cx + r {
                for gy in cy - r..=cy + r {
                    if (gx - cx).abs().max((gy - cy).abs()) != r {
                        continue;
                    }
                    let Some(set) = buckets.get(&(gx, gy)) else {
                        continue;
                    };
                    for &i in set {
                        for rev in [false, true] {
                            let d = dist(pt, if rev { segs[i].1 } else { segs[i].0 });
                            if best.is_none_or(|b| d < b.0) {
                                best = Some((d, i, rev));
                            }
                        }
                    }
                }
            }
            // anything outside the searched ring is at least r * CELL away
            if let Some(b) = best {
                if b.0 <= r as f64 * CELL {
                    return b;
                }
            }
            r += 1;
        }
    };

    let mut polylines: Vec<Polyline> = Vec::new();
    let mut pos: Pt = (0.0, 0.0);
    for _ in 0..segs.len() {
        let (d, i, rev) = nearest(&buckets, pos);
        let (a, b) = if rev { (segs[i].1, segs[i].0) } else { segs[i] };
        for end in [segs[i].0, segs[i].1] {
            if let Some(set) = buckets.get_mut(&key(end)) {
                set.remove(&i);
            }
        }
        if !polylines.is_empty() && d <= join_tol && inside(mask, pos, a) {
            polylines.last_mut().unwrap().extend([a, b]); // pen stays down
        } else {
            polylines.push(vec![a, b]);
        }
        pos = b;
    }
    polylines
}

fn polyline_length(pl: &Polyline) -> f64 {
    pl.windows(2).map(|w| dist(w[0], w[1])).sum()
}

/// (drawn length, pen-up travel) in art pixels.
pub fn lengths(polylines: &[Polyline]) -> (f64, f64) {
    let (mut draw, mut up) = (0.0, 0.0);
    let mut pos = (0.0, 0.0);
    for pl in polylines {
        up += dist(pos, pl[0]);
        draw += polyline_length(pl);
        pos = *pl.last().unwrap();
    }
    (draw, up)
}

// ------------------------------------------------------------------------- //
// Drawing
// ------------------------------------------------------------------------- //

/// One value for every tone, or one value per tone.
fn per_tone<T: Clone>(name: &str, values: &[T], mids: usize) -> Result<Vec<T>, String> {
    match values.len() {
        1 => Ok(vec![values[0].clone(); mids]),
        n if n == mids => Ok(values.to_vec()),
        n => Err(format!(
            "{name} needs 1 or {mids} value(s) for this image, got {n}"
        )),
    }
}

/// Resolve the shading of each mid-tone from the options. `palette` holds
/// each tone's colour in the image (darkest first), for the default pens.
pub fn tone_styles(
    tones: usize,
    palette: &[Colour],
    opts: &Options,
) -> Result<Vec<ToneStyle>, String> {
    let mids = tones.saturating_sub(2);
    if mids == 0 {
        return Ok(Vec::new());
    }
    let spacing = match opts.hatch.as_deref() {
        Some(v) if !v.is_empty() => per_tone("hatch", v, mids)?,
        // 2 for the darkest mid-tone up to 4 for the lightest
        _ => (0..mids)
            .map(|i| (2.0 + 2.0 * i as f64 / (mids.max(2) - 1) as f64).round_ties_even() as u32)
            .collect(),
    };
    let angles = match opts.angles.as_deref() {
        Some(v) if !v.is_empty() => per_tone("angle", v, mids)?,
        _ => vec![Angle::Down; mids],
    };
    let pens = match opts.pens.as_deref() {
        Some(v) if !v.is_empty() => per_tone("pen", v, mids)?,
        _ => (1..=mids)
            .map(|level| palette.get(level).copied().unwrap_or(SHADE_PEN))
            .collect(),
    };
    if let Some(&t) = opts.cross.iter().find(|&&t| t == 0 || t > mids) {
        return Err(format!(
            "crosshatch tone {t} does not exist: this image has {mids} mid-tone(s)"
        ));
    }
    Ok((0..mids)
        .map(|i| ToneStyle {
            level: i + 1,
            spacing: spacing[i],
            angle: angles[i],
            cross: opts.cross.contains(&(i + 1)),
            pen: pens[i],
        })
        .collect())
}

fn tone_mask(grid: &Grid, level: usize) -> Mask {
    grid.iter()
        .map(|row| row.iter().map(|&v| v == level).collect())
        .collect()
}

/// Layers in plotting order: shade, accent, ink (on top). Disabled layers are
/// left out. Passes of one kind that share a pen are merged into one layer.
pub fn plot_layers(grid: &Grid, styles: &[ToneStyle], opts: &Options) -> Vec<Layer> {
    let mut layers = Vec::new();
    if opts.shade {
        let mut passes = Vec::new();
        for st in styles.iter().filter(|st| st.spacing > 0) {
            let both = [st.angle, st.angle.perpendicular()];
            let angles = if st.cross { &both[..] } else { &both[..1] };
            let lines = shade_tone(grid, st.level, st.spacing, angles, opts);
            passes.push((st.pen, lines));
        }
        push_by_pen(&mut layers, "shade", SHADE_PEN, opts.stroke_mm, passes);
    }
    if !opts.accent.is_empty() {
        let mut passes = Vec::new();
        for a in &opts.accent {
            let Some(st) = styles.iter().find(|st| st.level == a.tone) else {
                continue;
            };
            let spacing = a.spacing.max(1);
            let angle = a.angle.unwrap_or(st.angle.perpendicular());
            let lines = shade_tone(grid, st.level, spacing, &[angle], opts);
            passes.push((a.pen, lines));
        }
        push_by_pen(&mut layers, "accent", ACCENT_PEN, opts.stroke_mm, passes);
    }
    if opts.ink {
        let mask = tone_mask(grid, 0);
        let ink = order_and_chain(
            &ink_strokes(&mask, opts.lone_pixels),
            &mask,
            1.5 * opts.join,
        );
        layers.push(Layer {
            name: "ink".into(),
            pen: opts.ink_pen,
            stroke_mm: opts.ink_stroke_mm.unwrap_or(opts.stroke_mm),
            polylines: ink,
        });
    }
    layers
}

/// Add one layer per pen used by `passes` (in order of first use), named
/// `kind`, or `kind-rrggbb` when there are several.
fn push_by_pen(
    layers: &mut Vec<Layer>,
    kind: &str,
    default_pen: Colour,
    stroke_mm: f64,
    passes: Vec<(Colour, Vec<Polyline>)>,
) {
    let mut groups: Vec<(Colour, Vec<Polyline>)> = Vec::new();
    for (pen, lines) in passes {
        match groups.iter_mut().find(|(p, _)| *p == pen) {
            Some((_, all)) => all.extend(lines),
            None => groups.push((pen, lines)),
        }
    }
    if groups.is_empty() {
        groups.push((default_pen, Vec::new()));
    }
    let several = groups.len() > 1;
    for (pen, polylines) in groups {
        let name = if several {
            format!("{kind}-{}", &hex(pen)[1..])
        } else {
            kind.to_string()
        };
        layers.push(Layer {
            name,
            pen,
            stroke_mm,
            polylines,
        });
    }
}

/// Float printed like Python's str(): always with a decimal point.
fn py_float(v: f64) -> String {
    let s = format!("{v}");
    if s.contains('.') || s.contains('e') {
        s
    } else {
        format!("{s}.0")
    }
}

/// SVG in millimetres, one Inkscape layer per plotter layer.
pub fn render_svg(layers: &[Layer], w: usize, h: usize, pixel_mm: f64) -> String {
    let p = pixel_mm;
    let (wf, hf) = (w as f64, h as f64);
    let mut s = String::new();
    s.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    let _ = writeln!(
        s,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\" \
         width=\"{:.2}mm\" height=\"{:.2}mm\" viewBox=\"0 0 {:.3} {:.3}\">",
        wf * p,
        hf * p,
        wf * p,
        hf * p
    );
    for layer in layers {
        let _ = writeln!(
            s,
            "<g id=\"{n}\" inkscape:groupmode=\"layer\" inkscape:label=\"{n}\" fill=\"none\" stroke=\"{c}\" \
             stroke-width=\"{sw}\" stroke-linecap=\"round\" stroke-linejoin=\"round\">",
            n = layer.name,
            c = hex(layer.pen),
            sw = py_float(layer.stroke_mm)
        );
        for pl in &layer.polylines {
            s.push_str("<path d=\"M");
            for (i, (x, y)) in pl.iter().enumerate() {
                if i > 0 {
                    s.push_str(" L");
                }
                let _ = write!(s, "{:.3},{:.3}", x * p, y * p);
            }
            s.push_str("\"/>\n");
        }
        s.push_str("</g>\n");
    }
    s.push_str("</svg>\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid_from(rows: &[&str]) -> Grid {
        rows.iter()
            .map(|r| r.bytes().map(|b| (b - b'0') as usize).collect())
            .collect()
    }

    fn mask_from(rows: &[&str]) -> Mask {
        rows.iter()
            .map(|r| r.bytes().map(|b| b == b'#').collect())
            .collect()
    }

    fn sample() -> DynamicImage {
        image::open(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/sample_town.png"
        ))
        .unwrap()
    }

    #[test]
    fn runs_finds_true_spans() {
        assert_eq!(runs(&[true, true, false, true]), vec![(0, 2), (3, 4)]);
        assert!(runs(&[false, false]).is_empty());
    }

    #[test]
    fn one_pixel_outline_is_one_stroke_per_side() {
        let g = grid_from(&["00000", "03330", "00000"]);
        let segs = ink_strokes(&tone_mask(&g, 0), LonePixels::Dash);
        // top row, bottom row, left column, right column
        assert_eq!(segs.len(), 4);
    }

    #[test]
    fn lone_pixel_modes() {
        // a diagonal staircase of single pixels and one isolated dot
        let m = mask_from(&["#.....", ".#....", "..#..#"]);
        let dash = ink_strokes(&m, LonePixels::Dash);
        let diag = ink_strokes(&m, LonePixels::Diagonal);
        let drop = ink_strokes(&m, LonePixels::Drop);
        assert_eq!(dash.len(), 4); // four dashes
        assert_eq!(diag.len(), 3); // two diagonal links + the isolated dot
        assert!(drop.is_empty());
    }

    #[test]
    fn checkerboard_is_merged_into_flat_tone() {
        let g = grid_from(&["232323", "323232", "232323", "323232"]);
        let flat = undither(&g, 2, 3, 2, 0.3);
        assert!(flat.iter().flatten().all(|&v| v == 2));
    }

    #[test]
    fn specks_take_the_surrounding_tone() {
        let mut g = grid_from(&["3333", "3033", "3311", "3311"]);
        remove_specks(&mut g, 2);
        assert_eq!(g, grid_from(&["3333", "3333", "3311", "3311"]));
    }

    #[test]
    fn specks_keep_diagonal_outlines() {
        // a staircase outline: each step only touches the next at a corner
        let stairs = ["03333", "30333", "33033", "33303", "33330"];
        let mut g = grid_from(&stairs);
        remove_specks(&mut g, 3);
        assert_eq!(g, grid_from(&stairs));
        // a lone dot still goes
        let mut g = grid_from(&["333", "303", "333"]);
        remove_specks(&mut g, 2);
        assert_eq!(g, grid_from(&["333", "333", "333"]));
    }

    #[test]
    fn hatching_bridges_small_gaps() {
        let m = mask_from(&["##..##...##"]);
        let rows = |m: &Mask| runs(&m[0]);
        assert_eq!(bridge(&m, Angle::Horizontal, 0, None), m);
        assert_eq!(
            rows(&bridge(&m, Angle::Horizontal, 2, None)),
            [(0, 6), (9, 11)]
        );
        // one pixel of the wide gap is under the contour
        let ink = mask_from(&[".......#..."]);
        assert_eq!(
            rows(&bridge(&m, Angle::Horizontal, 2, Some(&ink))),
            [(0, 11)]
        );
        // gaps are only closed along the hatching
        let dots = mask_from(&["#..", "...", "..#"]);
        assert_eq!(bridge(&dots, Angle::Vertical, 2, None), dots);
        assert!(bridge(&dots, Angle::Down, 2, None)[1][1]);
    }

    #[test]
    fn absorbing_spots_keeps_the_contour() {
        let rows = ["33333", "30033", "31133", "33333"];
        let mut g = grid_from(&rows);
        absorb_spots(&mut g, 6, true);
        assert_eq!(g, grid_from(&["33333", "30033", "33333", "33333"]));
        // a spot closed in by ink stays too
        let closed = ["000", "010", "000"];
        let mut g = grid_from(&closed);
        absorb_spots(&mut g, 6, true);
        assert_eq!(g, grid_from(&closed));
    }

    #[test]
    fn simplifying_saves_strokes() {
        let strokes = |simplify: Simplify| {
            let mut opts = Options::default();
            simplify.apply(&mut opts);
            let out = convert(&sample(), &opts).unwrap();
            out.layers.iter().map(|l| l.polylines.len()).sum::<usize>()
        };
        let counts = [
            Simplify::Off,
            Simplify::Light,
            Simplify::Medium,
            Simplify::Strong,
        ]
        .map(strokes);
        assert!(counts.windows(2).all(|w| w[1] < w[0]), "{counts:?}");

        // the default options are the light preset
        let mut light = Options::default();
        Simplify::Light.apply(&mut light);
        assert_eq!(format!("{light:?}"), format!("{:?}", Options::default()));
    }

    #[test]
    fn hatch_directions_cover_a_square() {
        let m = mask_from(&["###", "###", "###"]);
        assert_eq!(hatch(&m, 1, Angle::Horizontal).len(), 3);
        assert_eq!(hatch(&m, 1, Angle::Vertical).len(), 3);
        assert_eq!(hatch(&m, 1, Angle::Down).len(), 5);
        assert_eq!(hatch(&m, 1, Angle::Up).len(), 5);
        // every segment of an "up" hatch rises to the right inside the square
        for ((x0, y0), (x1, y1)) in hatch(&m, 1, Angle::Up) {
            assert!(x1 > x0 && y1 < y0);
            assert!([x0, y0, x1, y1].iter().all(|v| (0.0..=3.0).contains(v)));
        }
    }

    #[test]
    fn default_tone_styles() {
        let o = Options::default();
        let s = tone_styles(4, &[], &o).unwrap();
        assert_eq!(s.iter().map(|t| t.spacing).collect::<Vec<_>>(), vec![2, 4]);
        assert!(s.iter().all(|t| t.angle == Angle::Down && !t.cross));
        assert!(tone_styles(2, &[], &o).unwrap().is_empty());
        let bad = Options {
            hatch: Some(vec![1, 2, 3]),
            ..Options::default()
        };
        assert!(tone_styles(4, &[], &bad).is_err());
        let one = Options {
            hatch: Some(vec![3]),
            angles: Some(vec![Angle::Up]),
            ..Options::default()
        };
        assert!(tone_styles(4, &[], &one)
            .unwrap()
            .iter()
            .all(|t| t.spacing == 3 && t.angle == Angle::Up));
    }

    #[test]
    fn detects_integer_upscale() {
        let small = RgbImage::from_fn(4, 3, |x, y| {
            if (x + y) % 2 == 0 {
                Rgb([0, 0, 0])
            } else {
                Rgb([255, 255, 255])
            }
        });
        let big = RgbImage::from_fn(12, 9, |x, y| *small.get_pixel(x / 3, y / 3));
        assert_eq!(detect_scale(&big), 3);
        let art = read_art(&DynamicImage::ImageRgb8(big), 0, Palette::Gen1);
        assert_eq!((art.scale, art.recovered), (3.0, false));
        let (grid, tones, palette) = tone_grid(&art.image, 8, 4);
        assert_eq!((grid.len(), grid[0].len(), tones), (3, 4, 2));
        assert_eq!(palette, vec![[0, 0, 0], [255, 255, 255]]);
    }

    #[test]
    fn sample_town_converts() {
        let out = convert(&sample(), &Options::default()).unwrap();
        assert_eq!((out.width, out.height, out.tones), (320, 288, 4));
        assert_eq!(
            out.styles.iter().map(|s| s.spacing).collect::<Vec<_>>(),
            vec![2, 4]
        );
        assert_eq!(
            out.layers
                .iter()
                .map(|l| l.name.as_str())
                .collect::<Vec<_>>(),
            vec!["shade-75c0c9", "shade-c0aec7", "ink"]
        );
        assert!(out.layers.iter().all(|l| !l.polylines.is_empty()));
        assert!(out.svg.starts_with("<?xml") && out.svg.trim_end().ends_with("</svg>"));
    }

    #[test]
    fn pens_split_layers() {
        let opts = Options {
            pens: Some(vec![[255, 0, 0], SHADE_PEN]),
            ink_pen: [0, 0, 255],
            ink_stroke_mm: Some(0.8),
            ..Options::default()
        };
        let out = convert(&sample(), &opts).unwrap();
        assert_eq!(
            out.layers
                .iter()
                .map(|l| l.name.as_str())
                .collect::<Vec<_>>(),
            vec!["shade-ff0000", "shade-3f9aa5", "ink"]
        );
        assert!(out.svg.contains("stroke=\"#0000ff\" stroke-width=\"0.8\""));
        assert_eq!(parse_colour("#F00"), Some([255, 0, 0]));
        assert_eq!(parse_colour("3f9aa5"), Some(SHADE_PEN));
        assert_eq!(parse_colour("#12345"), None);
    }

    #[test]
    fn layers_can_be_switched() {
        let opts = Options {
            ink: false,
            accent: vec![Accent::new(1)],
            ..Options::default()
        };
        let out = convert(&sample(), &opts).unwrap();
        assert_eq!(
            out.layers
                .iter()
                .map(|l| l.name.as_str())
                .collect::<Vec<_>>(),
            vec!["shade-75c0c9", "shade-c0aec7", "accent"]
        );
        assert!(!out.layers[2].polylines.is_empty());
        let bad = Options {
            accent: vec![Accent::new(3)],
            ..Options::default()
        };
        assert!(convert(&sample(), &bad).is_err());
    }

    #[test]
    fn min_stroke_length_drops_short_strokes() {
        let all = convert(&sample(), &Options::default()).unwrap();
        let some = convert(
            &sample(),
            &Options {
                min_stroke_mm: 1.0,
                ..Options::default()
            },
        )
        .unwrap();
        let count = |c: &Conversion| c.layers.iter().map(|l| l.polylines.len()).sum::<usize>();
        assert!(count(&some) < count(&all));
        for l in some.layers.iter().filter(|l| l.name != "ink") {
            assert!(l
                .polylines
                .iter()
                .all(|pl| polyline_length(pl) * 0.6 >= 1.0));
        }
    }

    /// A 160 x 144 piece of the sample, resized as a browser or a screenshot
    /// would, saved as JPEG, and cut off mid-pixel.
    fn resized(zoom: f64, filter: image::imageops::FilterType) -> (RgbImage, DynamicImage) {
        use image::imageops::{crop_imm, resize};
        let art = crop_imm(&sample().to_rgb8(), 40, 56, 160, 144).to_image();
        let size = |n: f64| (n * zoom).round() as u32;
        let big = resize(&art, size(160.0), size(144.0), filter);
        let mut jpeg = std::io::Cursor::new(Vec::new());
        big.write_to(&mut jpeg, image::ImageFormat::Jpeg).unwrap();
        let big = image::load_from_memory(jpeg.get_ref()).unwrap();
        (art, big.crop_imm(5, 7, big.width() - 9, big.height() - 12))
    }

    #[test]
    fn recovers_resized_images() {
        use image::imageops::FilterType::{CatmullRom, Lanczos3, Nearest};
        for zoom in [2.8, 3.61, 4.0, 5.4] {
            for filter in [Nearest, CatmullRom, Lanczos3] {
                let (art, big) = resized(zoom, filter);
                let got = read_art(&big, 0, Palette::Gen1);
                assert!(got.recovered, "{zoom} {filter:?}");
                assert!((got.scale - zoom).abs() < 0.02, "{zoom}: {}", got.scale);
                let (grid, tones, _) = tone_grid(&got.image, 8, 4);
                assert_eq!(tones, 4);
                // the same tones as the original, up to the pixels cut off
                let (want, _, _) = tone_grid(&art, 8, 4);
                let (w, h) = (grid[0].len(), grid.len());
                let wrong = (0..4)
                    .flat_map(|dy| (0..4).map(move |dx| (dx, dy)))
                    .filter(|(dx, dy)| dx + w <= 160 && dy + h <= 144)
                    .map(|(dx, dy)| {
                        (0..h)
                            .flat_map(|y| (0..w).map(move |x| (x, y)))
                            .filter(|&(x, y)| grid[y][x] != want[y + dy][x + dx])
                            .count()
                    })
                    .min()
                    .unwrap();
                assert!(wrong * 100 < w * h, "{zoom} {filter:?}: {wrong} wrong");
            }
        }
    }

    #[test]
    fn leaves_other_images_alone() {
        assert!(!read_art(&sample(), 0, Palette::Gen1).recovered);
        assert!(!has_many_colours(&sample().to_rgb8(), Palette::Gen1));
        let photo = RgbImage::from_fn(300, 200, |x, y| {
            let v =
                |k: f64| (127.0 + 120.0 * ((x as f64 / k).sin() * (y as f64 / 17.0).cos())) as u8;
            Rgb([v(23.0), v(31.0), v(11.0)])
        });
        let art = read_art(&DynamicImage::ImageRgb8(photo), 0, Palette::Gen1);
        assert_eq!((art.image.dimensions(), art.recovered), ((300, 200), false));
        assert!(has_many_colours(&art.image, Palette::Gen1));
    }

    #[test]
    fn tiles_are_found() {
        let town = sample().to_rgb8();
        assert_eq!(tile_offset(&town), (0, 0));
        let cut = image::imageops::crop_imm(&town, 3, 6, 300, 270).to_image();
        assert_eq!(tile_offset(&cut), (5, 2));
    }

    #[test]
    fn crop_draws_one_part() {
        let crop = |x, y, width, height| Options {
            crop: Some(Crop {
                x,
                y,
                width,
                height,
            }),
            ..Options::default()
        };
        let out = convert(&sample(), &crop(16, 8, 160, 144)).unwrap();
        assert_eq!((out.width, out.height, out.tones), (160, 144, 4));
        let whole = convert(&sample(), &crop(0, 0, 320, 288)).unwrap();
        assert_eq!(
            whole.svg,
            convert(&sample(), &Options::default()).unwrap().svg
        );
        assert!(convert(&sample(), &crop(200, 0, 160, 144)).is_err());
        assert!(convert(&sample(), &crop(0, 0, 0, 1)).is_err());
    }

    /// 17 colours in vertical bands, 3 or 4 pixels wide, darkest first.
    fn many_colour_bands() -> RgbImage {
        let widths: Vec<u32> = (0..17).map(|i| 3 + i % 2).collect();
        let starts: Vec<u32> = widths
            .iter()
            .scan(0, |x, w| Some(std::mem::replace(x, *x + w)))
            .collect();
        let total = starts[16] + widths[16];
        RgbImage::from_fn(total, 16, |x, _| {
            let i = starts.iter().rposition(|&s| s <= x).unwrap() as u8;
            // brightness rises with i, hue changes too
            Rgb([i * 15, i * 15, 240 - i * 13])
        })
    }

    #[test]
    fn gen2_keeps_every_colour() {
        let rgb = many_colour_bands();
        assert!(has_many_colours(&rgb, Palette::Gen1));
        assert!(!has_many_colours(&rgb, Palette::Gen2));
        let img = DynamicImage::ImageRgb8(rgb);

        let gen1 = convert(&img, &Options::default()).unwrap();
        assert_eq!(gen1.tones, 4);

        let opts = Options {
            palette: Palette::Gen2,
            ..Options::default()
        };
        let gen2 = convert(&img, &opts).unwrap();
        assert_eq!(gen2.tones, 17);
        // the darkest colour is the contour, the lightest the paper
        let ink = gen2.layers.iter().find(|l| l.name == "ink").unwrap();
        assert!(!ink.polylines.is_empty());
        assert_eq!(gen2.styles.len(), 15);
        for (st, colour) in gen2.styles.iter().zip(&gen2.palette[1..16]) {
            assert_eq!(st.pen, *colour);
        }
        // one shade layer per mid-tone colour
        let shades: Vec<&Layer> = gen2
            .layers
            .iter()
            .filter(|l| l.name.starts_with("shade-"))
            .collect();
        assert_eq!(shades.len(), 15);
        assert!(shades.iter().all(|l| !l.polylines.is_empty()));

        // one pen for every tone gives one shade layer again
        let one_pen = Options {
            pens: Some(vec![SHADE_PEN]),
            ..opts
        };
        let out = convert(&img, &one_pen).unwrap();
        assert_eq!(
            out.layers
                .iter()
                .filter(|l| l.name.starts_with("shade"))
                .count(),
            1
        );
    }

    #[test]
    fn merged_tones_are_drawn_as_one() {
        let img = DynamicImage::ImageRgb8(many_colour_bands());
        let opts = Options {
            palette: Palette::Gen2,
            ..Options::default()
        };
        let shade_layers = |out: &Conversion| {
            out.layers
                .iter()
                .filter(|l| l.name.starts_with("shade"))
                .map(|l| l.pen)
                .collect::<Vec<_>>()
        };
        // every mid-tone into tone 1, through a chain for the last one
        let mut merge: Vec<(usize, usize)> = (2..15).map(|t| (t, 1)).collect();
        merge.push((15, 14));
        let out = convert(
            &img,
            &Options {
                merge,
                ..opts.clone()
            },
        )
        .unwrap();
        assert_eq!(out.tones, 17);
        assert_eq!(shade_layers(&out), vec![out.palette[1]]);
        // the merged area is hatched as one: fewer strokes than band by band
        let apart = convert(
            &img,
            &Options {
                pens: Some(vec![SHADE_PEN]),
                hatch: Some(vec![2]),
                ..opts.clone()
            },
        )
        .unwrap();
        let joined = convert(
            &img,
            &Options {
                pens: Some(vec![SHADE_PEN]),
                hatch: Some(vec![2]),
                merge: (2..=15).map(|t| (t, 1)).collect(),
                ..opts.clone()
            },
        )
        .unwrap();
        let strokes = |out: &Conversion| out.layers[0].polylines.len();
        assert!(strokes(&joined) < strokes(&apart));

        let bad = |merge| {
            convert(
                &img,
                &Options {
                    merge,
                    ..opts.clone()
                },
            )
            .is_err()
        };
        assert!(bad(vec![(1, 2), (2, 1)]));
        assert!(bad(vec![(1, 16)]));
        assert!(bad(vec![(0, 1)]));
        // into the contour: drawn as ink, no shade layer left
        let to_ink: Vec<(usize, usize)> = (1..=15).map(|t| (t, 0)).collect();
        let out = convert(
            &img,
            &Options {
                merge: to_ink,
                ..opts.clone()
            },
        )
        .unwrap();
        assert!(out
            .layers
            .iter()
            .filter(|l| l.name.starts_with("shade"))
            .all(|l| l.polylines.is_empty()));
        assert!(out
            .layers
            .iter()
            .any(|l| l.name == "ink" && !l.polylines.is_empty()));
        // merging a tone into itself does nothing
        let same = convert(
            &img,
            &Options {
                merge: vec![(3, 3)],
                ..opts.clone()
            },
        )
        .unwrap();
        assert_eq!(same.svg, convert(&img, &opts).unwrap().svg);
    }

    #[test]
    fn gen2_contour_takes_every_near_black() {
        // outlines in #383838, a sprite in black, a dark green and a navy
        let colours: [Colour; 6] = [
            [0, 0, 0],
            [56, 56, 56],
            [40, 112, 0],
            [40, 40, 104],
            [192, 144, 56],
            [216, 248, 216],
        ];
        let img = RgbImage::from_fn(18, 8, |x, y| {
            let i = (x / 3) as usize;
            // the outline colour is the most common of the blacks
            Rgb(if i == 0 && y > 1 {
                colours[1]
            } else {
                colours[i]
            })
        });
        let (grid, tones, palette) = tone_grid_with(&img, 32, 4, true);
        assert_eq!(tones, 5);
        assert_eq!(palette[0], [56, 56, 56]);
        // the blacks are the contour; the navy and the dark green stay tones
        assert_eq!(
            (grid[0][0], grid[0][3], grid[0][6], grid[0][9]),
            (0, 0, 2, 1)
        );
        // Gen 1 keeps them apart
        assert_eq!(tone_grid(&img, 8, 4).1, 6);
    }
}
