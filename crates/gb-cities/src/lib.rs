//! GB Cities: turn pixel-art bitmaps into clean pen-plotter SVGs.
//!
//! Made for few-colour retro game art (Game Boy style: 4 shades), but works on
//! any bitmap with a small palette. The drawing has two layers:
//!
//! * `ink`: pixels of the darkest colour, drawn as single centre-line strokes
//!   (pixel art's own outlines become clean lines, not boxes);
//! * `shade`: 45 degree hatching clipped to each mid-tone colour, denser for
//!   darker tones. Checkerboard dithering between the lightest mid-tone and the
//!   paper colour is merged into a flat area first, so it plots as even
//!   hatching instead of thousands of dots.
//!
//! The lightest colour is the paper and is not drawn.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use image::{DynamicImage, Rgb, RgbImage};

/// Tone level per art pixel, `grid[y][x]`: 0 = darkest .. tones-1 = paper.
pub type Grid = Vec<Vec<usize>>;
pub type Mask = Vec<Vec<bool>>;
pub type Pt = (f64, f64);
pub type Seg = (Pt, Pt);
pub type Polyline = Vec<Pt>;

/// Conversion settings.
#[derive(Clone, Debug)]
pub struct Options {
    /// Size of one art pixel on paper, in millimetres.
    pub pixel_mm: f64,
    /// Pen width written into the SVG (display only).
    pub stroke_mm: f64,
    /// Hatch spacing per mid-tone, darkest first; 0 leaves a tone blank.
    /// `None` picks 2 for the darkest mid-tone up to 4 for the lightest.
    pub hatch: Option<Vec<u32>>,
    /// Image pixels per art pixel; 0 = detect.
    pub scale: u32,
    /// Hatch dithered pixels as they are instead of merging them.
    pub keep_dither: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            pixel_mm: 0.6,
            stroke_mm: 0.4,
            hatch: None,
            scale: 0,
            keep_dither: false,
        }
    }
}

/// One plotter layer: its name and its strokes, in plotting order.
#[derive(Clone, Debug)]
pub struct Layer {
    pub name: &'static str,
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
    /// Hatch spacing used per mid-tone, darkest first.
    pub hatch: Vec<u32>,
    pub layers: Vec<Layer>,
    pub svg: String,
}

/// Convert a bitmap into a plotter drawing.
pub fn convert(img: &DynamicImage, opts: &Options) -> Result<Conversion, String> {
    let (grid, tones) = tone_grid(img, opts.scale, 8, 4);
    let spacings = hatch_spacings(tones, opts.hatch.as_deref())?;
    let layers = plot_layers(&grid, tones, &spacings, !opts.keep_dither);
    let (height, width) = (grid.len(), grid.first().map_or(0, |r| r.len()));
    let svg = render_svg(&layers, width, height, opts.pixel_mm, opts.stroke_mm);
    Ok(Conversion {
        width,
        height,
        tones,
        hatch: spacings.iter().map(|&(_, v)| v).collect(),
        layers,
        svg,
    })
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

/// Return (grid, tones). Images with 2..=max_colours distinct colours (after
/// merging near-identical ones) keep them, ranked by brightness; others are
/// quantized into `levels` brightness bands.
pub fn tone_grid(
    img: &DynamicImage,
    scale: u32,
    max_colours: usize,
    levels: usize,
) -> (Grid, usize) {
    let mut rgb = flatten(img);
    let s = if scale == 0 {
        detect_scale(&rgb)
    } else {
        scale
    };
    if s > 1 {
        let small = RgbImage::from_fn(rgb.width() / s, rgb.height() / s, |x, y| {
            *rgb.get_pixel(x * s + s / 2, y * s + s / 2)
        });
        rgb = small;
    }

    let mut colours: Vec<[u8; 3]> = rgb
        .pixels()
        .map(|p| p.0)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    colours.sort_by(|a, b| luminance(*a).total_cmp(&luminance(*b)).then(a.cmp(b)));
    // Cluster near-identical colours (rips often have two almost equal whites).
    let mut clusters: Vec<Vec<[u8; 3]>> = Vec::new();
    for c in colours.iter().copied() {
        let near = |o: &[u8; 3]| {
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
    let grid = (0..rgb.height())
        .map(|y| {
            (0..rgb.width())
                .map(|x| level[&rgb.get_pixel(x, y).0])
                .collect()
        })
        .collect();
    (grid, tones)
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

/// Centre-line strokes through mask pixels.
///
/// Horizontal and vertical runs of 2+ pixels become one stroke each; pixels
/// covered by neither (diagonal steps, single dots) get a short dash.
pub fn ink_strokes(mask: &Mask) -> Vec<Seg> {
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
    for y in 0..h {
        for x in 0..w {
            if mask[y][x] && !covered[y][x] {
                let (xf, yc) = (x as f64, y as f64 + 0.5);
                segs.push(((xf + 0.2, yc), (xf + 0.8, yc)));
            }
        }
    }
    segs
}

/// Segments along lines x - y = c (every `every`th diagonal), clipped to mask.
///
/// A diagonal crosses each pixel corner to corner, so a run of mask pixels
/// along it becomes one straight segment.
pub fn diagonal_hatch(mask: &Mask, every: u32) -> Vec<Seg> {
    let h = mask.len() as i64;
    let w = mask.first().map_or(0, |r| r.len()) as i64;
    let mut segs = Vec::new();
    for c in -(h - 1)..w {
        if c.rem_euclid(every as i64) != 0 {
            continue;
        }
        let (x0, x1) = (c.max(0), w.min(h + c));
        let mut start: Option<i64> = None;
        for x in x0..=x1 {
            let on = x < x1 && mask[(x - c) as usize][x as usize];
            match (on, start) {
                (true, None) => start = Some(x),
                (false, Some(s)) => {
                    segs.push(((s as f64, (s - c) as f64), (x as f64, (x - c) as f64)));
                    start = None;
                }
                _ => {}
            }
        }
    }
    segs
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
                            if best.map_or(true, |b| d < b.0) {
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

/// (drawn length, pen-up travel) in art pixels.
pub fn lengths(polylines: &[Polyline]) -> (f64, f64) {
    let (mut draw, mut up) = (0.0, 0.0);
    let mut pos = (0.0, 0.0);
    for pl in polylines {
        up += dist(pos, pl[0]);
        draw += pl.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>();
        pos = *pl.last().unwrap();
    }
    (draw, up)
}

// ------------------------------------------------------------------------- //
// Drawing
// ------------------------------------------------------------------------- //

/// (mid-tone level, hatch spacing) for levels 1 ..= tones-2; spacing 0 = not drawn.
pub fn hatch_spacings(tones: usize, spec: Option<&[u32]>) -> Result<Vec<(usize, u32)>, String> {
    let mids = tones.saturating_sub(2);
    let vals: Vec<u32> = match spec {
        Some(v) if !v.is_empty() => {
            if v.len() != mids {
                return Err(format!(
                    "hatch needs {mids} value(s) for this image, got {}",
                    v.len()
                ));
            }
            v.to_vec()
        }
        // 2 for the darkest mid-tone up to 4 for the lightest
        _ => (0..mids)
            .map(|i| (2.0 + 2.0 * i as f64 / (mids.max(2) - 1) as f64).round_ties_even() as u32)
            .collect(),
    };
    Ok((1..).zip(vals).collect())
}

/// Layers in plotting order: shade first, ink last (on top).
pub fn plot_layers(
    grid: &Grid,
    tones: usize,
    spacings: &[(usize, u32)],
    merge_dither: bool,
) -> Vec<Layer> {
    let paper = tones - 1;
    let mut shade = Vec::new();
    for &(lvl, every) in spacings {
        if every == 0 {
            continue;
        }
        let merged;
        let g = if merge_dither && lvl + 1 == paper {
            merged = undither(grid, lvl, paper, 2, 0.3);
            &merged
        } else {
            grid
        };
        let mask: Mask = g
            .iter()
            .map(|row| row.iter().map(|&v| v == lvl).collect())
            .collect();
        shade.extend(order_and_chain(
            &diagonal_hatch(&mask, every),
            &mask,
            every as f64 * 1.05,
        ));
    }
    let ink_mask: Mask = grid
        .iter()
        .map(|row| row.iter().map(|&v| v == 0).collect())
        .collect();
    let ink = order_and_chain(&ink_strokes(&ink_mask), &ink_mask, 1.5);
    vec![
        Layer {
            name: "shade",
            polylines: shade,
        },
        Layer {
            name: "ink",
            polylines: ink,
        },
    ]
}

pub fn layer_colour(name: &str) -> &'static str {
    if name == "shade" {
        "#3f9aa5"
    } else {
        "#000000"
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
pub fn render_svg(layers: &[Layer], w: usize, h: usize, pixel_mm: f64, stroke_mm: f64) -> String {
    let p = pixel_mm;
    let (wf, hf) = (w as f64, h as f64);
    let mut s = String::new();
    s.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    let _ = writeln!(
        s,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\" \
         width=\"{:.2}mm\" height=\"{:.2}mm\" viewBox=\"0 0 {:.3} {:.3}\">",
        wf * p, hf * p, wf * p, hf * p
    );
    for layer in layers {
        let _ = writeln!(
            s,
            "<g id=\"{n}\" inkscape:groupmode=\"layer\" inkscape:label=\"{n}\" fill=\"none\" stroke=\"{c}\" \
             stroke-width=\"{sw}\" stroke-linecap=\"round\" stroke-linejoin=\"round\">",
            n = layer.name,
            c = layer_colour(layer.name),
            sw = py_float(stroke_mm)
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

    #[test]
    fn runs_finds_true_spans() {
        assert_eq!(runs(&[true, true, false, true]), vec![(0, 2), (3, 4)]);
        assert!(runs(&[false, false]).is_empty());
    }

    #[test]
    fn one_pixel_outline_is_one_stroke_per_side() {
        let g = grid_from(&["00000", "03330", "00000"]);
        let mask: Mask = g
            .iter()
            .map(|r| r.iter().map(|&v| v == 0).collect())
            .collect();
        let segs = ink_strokes(&mask);
        // top row, bottom row, left column, right column
        assert_eq!(segs.len(), 4);
    }

    #[test]
    fn checkerboard_is_merged_into_flat_tone() {
        let g = grid_from(&["232323", "323232", "232323", "323232"]);
        let flat = undither(&g, 2, 3, 2, 0.3);
        assert!(flat.iter().flatten().all(|&v| v == 2));
    }

    #[test]
    fn default_hatch_spacing() {
        assert_eq!(hatch_spacings(4, None).unwrap(), vec![(1, 2), (2, 4)]);
        assert_eq!(hatch_spacings(3, None).unwrap(), vec![(1, 2)]);
        assert!(hatch_spacings(2, None).unwrap().is_empty());
        assert!(hatch_spacings(4, Some(&[1])).is_err());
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
        let (grid, tones) = tone_grid(&DynamicImage::ImageRgb8(big), 0, 8, 4);
        assert_eq!((grid.len(), grid[0].len(), tones), (3, 4, 2));
    }

    #[test]
    fn sample_town_converts() {
        let img = image::open(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/sample_town.png"
        ))
        .unwrap();
        let out = convert(&img, &Options::default()).unwrap();
        assert_eq!((out.width, out.height, out.tones), (160, 144, 4));
        assert_eq!(out.hatch, vec![2, 4]);
        assert!(out.layers.iter().all(|l| !l.polylines.is_empty()));
        assert!(out.svg.starts_with("<?xml") && out.svg.trim_end().ends_with("</svg>"));
    }
}
