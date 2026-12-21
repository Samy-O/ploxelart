//! Get clean art pixels back from a resized image, such as a screenshot of a
//! zoomed web page.
//!
//! In such an image an art pixel covers a fractional number of image pixels,
//! its edges are blurred, and the few original colours have become thousands.
//! The edges still repeat at a regular distance, so:
//!
//! 1. the size and position of the pixel grid come from the strongest period
//!    in the image's edges;
//! 2. each art pixel takes the colour at its middle, away from the blur;
//! 3. the colours that fill flat areas become the palette, and every art pixel
//!    takes the nearest one.

use std::collections::HashMap;
use std::f64::consts::TAU;

use image::{Rgb, RgbImage};

use crate::Colour;

/// Art pixels smaller than this (in image pixels) cannot be told apart reliably:
/// 1.75 image pixels per art pixel, for one, looks much like 2.33.
const MIN_PITCH: f64 = 2.4;
const MAX_PITCH: f64 = 40.0;
/// Edge differences up to this (sum over the channels) are compression noise.
const EDGE_NOISE: i32 = 24;
/// Least share of the edges that must follow the grid.
const MIN_STRENGTH: f64 = 0.12;
/// Most colour variation allowed inside art pixels, relative to the whole image.
const MAX_RESIDUAL: f64 = 0.26;
/// Fewer art pixels than this per side is more likely a chance pattern.
const MIN_CELLS: usize = 32;

/// Where art pixels lie along one axis, in image pixels.
#[derive(Clone, Copy, Debug)]
struct Axis {
    pitch: f64,
    /// Position of an edge between two art pixels.
    origin: f64,
}

impl Axis {
    /// Centres of the art pixels that are at least half visible.
    fn centres(&self, len: u32) -> Vec<f64> {
        let margin = self.pitch * 0.25;
        (0..)
            .map(|k| self.origin + (k as f64 - 0.5) * self.pitch)
            .skip_while(|c| c - margin < -1e-6)
            .take_while(|c| c + margin <= len as f64 + 1e-6)
            .collect()
    }
}

/// Art pixels recovered from a resized image.
#[derive(Clone, Debug)]
pub struct Recovered {
    /// One pixel per art pixel, in the art's own few colours.
    pub image: RgbImage,
    /// Image pixels per art pixel.
    pub pitch: f64,
}

/// Recover the art pixels of a resized image. `None` when no regular pixel grid
/// is found, or when the art has more than `max_colours` colours.
pub fn recover(img: &RgbImage, max_colours: usize) -> Option<Recovered> {
    if img.width().min(img.height()) < 16 {
        return None;
    }
    // Most resizing leaves a steep step between two art pixels. Bilinear
    // resizing spreads the step evenly instead, and bends at pixel centres.
    // Try both, and keep the one that lands closest to a few clean colours.
    let by_steps = find_grid(&steps(img, true), &steps(img, false), 0.0);
    let by_bends = find_grid(&bends(img, true), &bends(img, false), 0.5);
    [by_steps, by_bends]
        .into_iter()
        .flatten()
        .filter_map(|grid| sample(img, grid, max_colours))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, r)| r)
}

/// Read the art pixels on a grid: (mean distance to the palette, result).
fn sample(img: &RgbImage, (x, y): (Axis, Axis), max_colours: usize) -> Option<(f64, Recovered)> {
    let (cx, cy) = (x.centres(img.width()), y.centres(img.height()));
    if cx.len().min(cy.len()) < MIN_CELLS {
        return None;
    }
    let mut image = RgbImage::from_fn(cx.len() as u32, cy.len() as u32, |i, j| {
        colour_at(img, cx[i as usize], cy[j as usize])
    });
    if residual(img, &image, (&cx, &cy), (x.pitch, y.pitch)) > MAX_RESIDUAL {
        return None;
    }
    let palette = palette(&image, max_colours)?;
    let mut off = 0.0;
    for p in image.pixels_mut() {
        let (c, d) = nearest(&palette, p.0);
        p.0 = c;
        off += d;
    }
    let count = (cx.len() * cy.len()) as f64;
    let pitch = (x.pitch + y.pitch) / 2.0;
    Some((off / count, Recovered { image, pitch }))
}

// ------------------------------------------------------------------------- //
// Pixel grid
// ------------------------------------------------------------------------- //

/// Edge strength along one axis: (position of the first entry, entries).
type Profile = (f64, Vec<f64>);

/// The common period of both profiles. `shift` is the distance from a profile's
/// peaks to the edges between art pixels, in art pixels.
fn find_grid(px: &Profile, py: &Profile, shift: f64) -> Option<(Axis, Axis)> {
    let (sx, sy): (f64, f64) = (px.1.iter().sum(), py.1.iter().sum());
    if sx <= 0.0 || sy <= 0.0 {
        return None;
    }
    let longest = px.1.len().max(py.1.len()) as f64;
    let strength = |f: f64| (wave(px, f).0 / sx).min(wave(py, f).0 / sy);
    let step = 0.2 / longest;
    let mut f = 1.0 / MAX_PITCH;
    let mut best = (0.0, 0.0);
    while f <= 1.0 / MIN_PITCH {
        let s = strength(f);
        // On a near tie the larger pitch wins: half the pitch also fits.
        if s > best.0 * 1.03 {
            best = (s, f);
        }
        f += step;
    }
    if best.0 < MIN_STRENGTH {
        return None;
    }
    let axis = |p: &Profile| {
        let fine = 0.04 / p.1.len() as f64;
        let (_, f) = (-25..=25)
            .map(|k| best.1 + k as f64 * fine)
            .map(|f| (wave(p, f).0, f))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        let pitch = 1.0 / f;
        let origin = (wave(p, f).1 + shift * pitch).rem_euclid(pitch);
        Axis { pitch, origin }
    };
    let (x, y) = (axis(px), axis(py));
    ((x.pitch / y.pitch - 1.0).abs() < 0.03).then_some((x, y))
}

/// Strength of frequency `f` in a profile, and the position of its first peak.
fn wave((start, values): &Profile, f: f64) -> (f64, f64) {
    let (sin, cos) = (TAU * f).sin_cos();
    let (mut s, mut c) = (TAU * f * start).sin_cos();
    let (mut re, mut im) = (0.0, 0.0);
    for v in values {
        re += v * c;
        im += v * s;
        (c, s) = (c * cos - s * sin, s * cos + c * sin);
    }
    (re.hypot(im), im.atan2(re) / (TAU * f))
}

/// Colour differences between neighbouring pixels, summed over each line
/// between two columns (`horizontal`) or rows.
fn steps(img: &RgbImage, horizontal: bool) -> Profile {
    let (len, across) = sizes(img, horizontal);
    let at = |i, j| {
        if horizontal {
            img.get_pixel(i, j)
        } else {
            img.get_pixel(j, i)
        }
    };
    let sum = |i| {
        (0..across)
            .map(|j| {
                let (a, b) = (at(i - 1, j).0, at(i, j).0);
                above_noise((0..3).map(|c| (b[c] as i32 - a[c] as i32).abs()).sum())
            })
            .sum()
    };
    centred(1.0, (1..len).map(sum).collect())
}

/// Like [`steps`], for changes of slope at each column or row of pixels.
fn bends(img: &RgbImage, horizontal: bool) -> Profile {
    let (len, across) = sizes(img, horizontal);
    let at = |i, j| {
        if horizontal {
            img.get_pixel(i, j)
        } else {
            img.get_pixel(j, i)
        }
    };
    let sum = |i| {
        (0..across)
            .map(|j| {
                let (a, b, c) = (at(i - 1, j).0, at(i, j).0, at(i + 1, j).0);
                above_noise(
                    (0..3)
                        .map(|k| (a[k] as i32 - 2 * b[k] as i32 + c[k] as i32).abs())
                        .sum(),
                )
            })
            .sum()
    };
    centred(1.5, (1..len - 1).map(sum).collect())
}

fn sizes(img: &RgbImage, horizontal: bool) -> (u32, u32) {
    let (w, h) = img.dimensions();
    if horizontal {
        (w, h)
    } else {
        (h, w)
    }
}

fn above_noise(d: i32) -> f64 {
    (d - EDGE_NOISE).max(0) as f64
}

/// Cut very strong lines down, so a few long edges do not outweigh the rest.
fn centred(start: f64, mut v: Vec<f64>) -> Profile {
    let mean = v.iter().sum::<f64>() / v.len().max(1) as f64;
    for x in &mut v {
        *x = x.min(mean * 4.0);
    }
    (start, v)
}

// ------------------------------------------------------------------------- //
// Colours
// ------------------------------------------------------------------------- //

/// Image pixels whose middle is within `reach` of `c`; always at least one.
fn span(c: f64, reach: f64, len: u32) -> std::ops::RangeInclusive<u32> {
    let last = len as f64 - 1.0;
    let lo = (c - reach - 0.5).ceil().clamp(0.0, last);
    let hi = (c + reach - 0.5).floor().clamp(0.0, last);
    if lo > hi {
        let only = c.floor().clamp(0.0, last) as u32;
        only..=only
    } else {
        lo as u32..=hi as u32
    }
}

/// Colour at a point, interpolated between the four pixels around it.
fn colour_at(img: &RgbImage, x: f64, y: f64) -> Rgb<u8> {
    let split = |v: f64, len: u32| {
        let v = (v - 0.5).clamp(0.0, len as f64 - 1.0);
        (v as u32, (v as u32 + 1).min(len - 1), v.fract())
    };
    let (x0, x1, fx) = split(x, img.width());
    let (y0, y1, fy) = split(y, img.height());
    let at = |x, y, k: usize| img.get_pixel(x, y).0[k] as f64;
    Rgb([0, 1, 2].map(|k| {
        let top = at(x0, y0, k) * (1.0 - fx) + at(x1, y0, k) * fx;
        let bottom = at(x0, y1, k) * (1.0 - fx) + at(x1, y1, k) * fx;
        (top * (1.0 - fy) + bottom * fy).round() as u8
    }))
}

/// How much colours vary inside art pixels, relative to the whole image: near
/// 0 when the grid is right, around 1 when there is no such grid.
fn residual(
    img: &RgbImage,
    cells: &RgbImage,
    (cx, cy): (&[f64], &[f64]),
    pitch: (f64, f64),
) -> f64 {
    let (w, h) = img.dimensions();
    let mut mean = [0.0; 3];
    for p in cells.pixels() {
        (0..3).for_each(|k| mean[k] += p.0[k] as f64);
    }
    let count = (cells.width() * cells.height()) as f64;
    let mean = mean.map(|m| m / count);
    let (mut inside, mut overall) = (0.0, 0.0);
    for (i, j, cell) in cells.enumerate_pixels() {
        for y in span(cy[j as usize], pitch.1 * 0.5, h) {
            for x in span(cx[i as usize], pitch.0 * 0.5, w) {
                let p = img.get_pixel(x, y).0;
                for k in 0..3 {
                    inside += (p[k] as f64 - cell.0[k] as f64).abs();
                    overall += (p[k] as f64 - mean[k]).abs();
                }
            }
        }
    }
    if overall > 0.0 {
        inside / overall
    } else {
        1.0
    }
}

fn distance(a: Colour, b: Colour) -> f64 {
    (0..3)
        .map(|k| (a[k] as f64 - b[k] as f64).powi(2))
        .sum::<f64>()
        .sqrt()
}

fn nearest(palette: &[Colour], c: Colour) -> (Colour, f64) {
    palette
        .iter()
        .map(|&p| (p, distance(p, c)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .expect("palette is never empty")
}

/// The art's own colours: the most common ones, without the in-between colours
/// that blurring adds. `None` when a few colours do not cover the image.
fn palette(cells: &RgbImage, max_colours: usize) -> Option<Vec<Colour>> {
    const SAME: f64 = 14.0;
    // Blurred colours appear between different art pixels, true ones also next
    // to their own kind: count those more.
    let mut counts: HashMap<Colour, f64> = HashMap::new();
    for (x, y, p) in cells.enumerate_pixels() {
        *counts.entry(p.0).or_default() += 0.25 + alike(cells, x, y, SAME);
    }
    let total: f64 = counts.values().sum();
    let mut left: Vec<(Colour, f64)> = counts.into_iter().collect();
    left.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let all = left.clone();

    let mut palette: Vec<Colour> = Vec::new();
    while palette.len() < max_colours * 2 {
        // The colour with the most cells close to it, among the common ones.
        let around = |c: Colour| {
            left.iter()
                .filter(|(o, _)| distance(*o, c) <= SAME)
                .map(|(_, n)| n)
                .sum::<f64>()
        };
        let Some((peak, n)) = left
            .iter()
            .take(400)
            .map(|&(c, _)| (c, around(c)))
            .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        else {
            break;
        };
        if n < total * 0.005 {
            break;
        }
        let mean = mean_near(&left, peak, SAME);
        left.retain(|(c, _)| distance(*c, peak) > SAME * 1.4);
        // A blend of two colours already found needs far more cells.
        if n >= total * 0.03 || !is_blend(&palette, mean) {
            palette.push(mean);
        }
    }
    merge_bleed(cells, &mut palette);
    if !(2..=max_colours).contains(&palette.len()) {
        return None;
    }
    let covered: f64 = all
        .iter()
        .filter(|(c, _)| nearest(&palette, *c).1 < 64.0)
        .map(|(_, n)| n)
        .sum();
    (covered >= total * 0.85).then_some(palette)
}

/// How many of the four neighbours of an art pixel have its colour.
fn alike(cells: &RgbImage, x: u32, y: u32, same: f64) -> f64 {
    let (w, h) = cells.dimensions();
    let c = cells.get_pixel(x, y).0;
    [
        (x.wrapping_sub(1), y),
        (x + 1, y),
        (x, y.wrapping_sub(1)),
        (x, y + 1),
    ]
    .iter()
    .filter(|(i, j)| *i < w && *j < h && distance(cells.get_pixel(*i, *j).0, c) <= same)
    .count() as f64
}

/// Art pixels that touch another colour keep a little of its blur, which can
/// show up as a slightly off version of their own colour. Of two close colours,
/// drop the one that (almost) never appears away from other colours.
fn merge_bleed(cells: &RgbImage, palette: &mut Vec<Colour>) {
    const CLOSE: f64 = 50.0;
    let (w, h) = cells.dimensions();
    let label = |x: u32, y: u32| nearest(palette, cells.get_pixel(x, y).0).0;
    let labels = RgbImage::from_fn(w, h, |x, y| Rgb(label(x, y)));
    let mut inner: HashMap<Colour, f64> = HashMap::new();
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let c = labels.get_pixel(x, y).0;
            let around = [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)];
            if around
                .iter()
                .all(|&(i, j)| distance(labels.get_pixel(i, j).0, c) < CLOSE)
            {
                *inner.entry(c).or_default() += 1.0;
            }
        }
    }
    let inside = |c: &Colour| inner.get(c).copied().unwrap_or(0.0);
    palette.sort_by(|a, b| inside(b).total_cmp(&inside(a)).then(a.cmp(b)));
    let mut kept: Vec<Colour> = Vec::new();
    for c in palette.iter() {
        let bleed = |k: &Colour| distance(*k, *c) < CLOSE && inside(c) <= inside(k) * 0.1;
        if !kept.iter().any(bleed) {
            kept.push(*c);
        }
    }
    *palette = kept;
}

fn mean_near(cells: &[(Colour, f64)], c: Colour, reach: f64) -> Colour {
    let (mut sum, mut n) = ([0.0; 3], 0.0);
    for (o, count) in cells.iter().filter(|(o, _)| distance(*o, c) <= reach) {
        (0..3).for_each(|k| sum[k] += o[k] as f64 * count);
        n += count;
    }
    sum.map(|s| (s / n).round() as u8)
}

/// Whether `c` lies close to the straight line between two palette colours.
fn is_blend(palette: &[Colour], c: Colour) -> bool {
    let v = |a: Colour, b: Colour| [0, 1, 2].map(|k| b[k] as f64 - a[k] as f64);
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    palette.iter().enumerate().any(|(i, &a)| {
        palette[i + 1..].iter().any(|&b| {
            let (ab, ac) = (v(a, b), v(a, c));
            let t = (dot(ab, ac) / dot(ab, ab).max(1.0)).clamp(0.0, 1.0);
            let off = [0, 1, 2].map(|k| ac[k] - t * ab[k]);
            dot(off, off).sqrt() < 30.0
        })
    })
}
