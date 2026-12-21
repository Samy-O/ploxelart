//! Command-line interface: `ploxelart input.png [output.svg] [options]`.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, ValueEnum};
use ploxelart::{
    convert_art, lengths, parse_colour, read_art, Accent, Angle, Colour, Crop, LonePixels, Options,
    Palette, Simplify,
};

/// Turn pixel-art bitmaps into clean pen-plotter SVGs.
///
/// The darkest colour becomes centre-line ink strokes, each mid-tone gets
/// hatching (denser for darker tones) and the lightest colour is the paper.
/// Checkerboard dithering is merged into flat hatching. Mid-tones are numbered
/// from 1 = darkest; options that take one value per tone also accept a single
/// value for all of them.
#[derive(Parser)]
#[command(name = "ploxelart", version)]
struct Args {
    /// Pixel-art bitmap (PNG, GIF, BMP, ...)
    input: PathBuf,
    /// SVG to write [default: input name + .svg]
    output: Option<PathBuf>,

    /// Size of one art pixel on paper, in mm
    #[arg(long, default_value_t = 0.6, help_heading = "Paper")]
    pixel_mm: f64,
    /// Pen width written into the SVG, in mm (display only)
    #[arg(long, default_value_t = 0.4, help_heading = "Paper")]
    stroke_mm: f64,

    /// Preset that trades detail for fewer strokes. It only sets the defaults
    /// of the options that mention it
    #[arg(long, value_enum, default_value_t = Level::Light, help_heading = "Simplify")]
    simplify: Level,
    /// Widest gap, in pixels, that hatch lines run straight across
    /// [default: 2; 0 for --simplify off, 3 for strong]
    #[arg(long, help_heading = "Simplify")]
    bridge: Option<usize>,
    /// Let hatching run on under the ink lines [default: yes; no for
    /// --simplify off]
    #[arg(long, value_enum, help_heading = "Simplify")]
    under_ink: Option<Switch>,
    /// Merge checkerboards between any tones, not only the lightest and the
    /// paper [default: no; yes from --simplify medium]
    #[arg(long, value_enum, help_heading = "Simplify")]
    dither_all: Option<Switch>,

    /// Hatch spacing per mid-tone (every Nth line; 1 = densest, 0 = blank)
    /// [default for 4 tones: 2,4]
    #[arg(long, value_delimiter = ',', help_heading = "Shading")]
    hatch: Vec<u32>,
    /// Hatch angle per mid-tone in degrees: 0, 45, 90 or 135 [default: 135]
    #[arg(
        long,
        value_delimiter = ',',
        allow_hyphen_values = true,
        help_heading = "Shading"
    )]
    angle: Vec<i32>,
    /// Mid-tones to crosshatch (also hatched at the perpendicular angle), e.g. 1
    #[arg(long, value_delimiter = ',', help_heading = "Shading")]
    cross: Vec<usize>,
    /// Draw a mid-tone as part of another, with its shading: TONE:INTO, e.g.
    /// 3:1,5:1 hatches tones 3 and 5 together with tone 1. INTO 0 is the
    /// contour
    #[arg(long, value_delimiter = ',', value_parser = parse_merge, help_heading = "Shading")]
    merge: Vec<(usize, usize)>,
    /// Pen colour per mid-tone, e.g. #3f9aa5,#8b5cf6 [default: each tone's colour in the image]
    #[arg(long, value_delimiter = ',', help_heading = "Shading")]
    pen: Vec<String>,
    /// Dither merging: 0 = off, 1 = gentle, 2 = normal, 3 = strong
    #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u8).range(0..=3), help_heading = "Shading")]
    dither_merge: u8,

    /// Add the accent layer over these mid-tones, e.g. 1 (a second pass, for a darker or second pen)
    #[arg(long, value_delimiter = ',', help_heading = "Accent layer")]
    accent: Vec<usize>,
    /// Accent hatch spacing, per accent tone [default: 2]
    #[arg(long, value_delimiter = ',', help_heading = "Accent layer")]
    accent_hatch: Vec<u32>,
    /// Accent angle in degrees, per accent tone [default: across each tone's shading]
    #[arg(
        long,
        value_delimiter = ',',
        allow_hyphen_values = true,
        help_heading = "Accent layer"
    )]
    accent_angle: Vec<i32>,
    /// Accent pen colour, per accent tone [default: #c2410c]
    #[arg(long, value_delimiter = ',', help_heading = "Accent layer")]
    accent_pen: Vec<String>,

    /// Ink pixels outside horizontal and vertical runs [default: dash, or
    /// diagonal from --simplify medium]
    #[arg(long, value_enum, help_heading = "Ink")]
    lone_pixels: Option<Lone>,
    /// Ink pen colour
    #[arg(long, default_value = "#000000", help_heading = "Ink")]
    ink_pen: String,
    /// Ink pen width in mm (display only) [default: --stroke-mm]
    #[arg(long, help_heading = "Ink")]
    ink_stroke_mm: Option<f64>,

    /// Remove areas of one colour smaller than this many pixels (0 = keep all)
    /// [default: 0, or 6 for --simplify strong]
    #[arg(long, help_heading = "Cleanup")]
    min_speck: Option<usize>,
    /// Let --min-speck change the ink too
    #[arg(long, help_heading = "Cleanup")]
    speck_ink: bool,
    /// Leave out hatch strokes shorter than this, in mm [default: 0; 2 for
    /// --simplify medium, 3 for strong]
    #[arg(long, help_heading = "Cleanup")]
    min_stroke_mm: Option<f64>,
    /// Pen-down join distance, as a multiple of the normal (0 = always lift the pen)
    /// [default: 1, or 2 from --simplify medium]
    #[arg(long, help_heading = "Cleanup")]
    join: Option<f64>,

    /// Leave out the ink layer
    #[arg(long, help_heading = "Layers")]
    no_ink: bool,
    /// Leave out the shade layer
    #[arg(long, help_heading = "Layers")]
    no_shade: bool,

    /// How colours become tones. gen1: up to 8 colours, more are grouped
    /// into 4 brightness levels. gen2: up to 32 colours, each its own tone
    #[arg(long, value_enum, default_value_t = Gen::Gen1, help_heading = "Input")]
    palette: Gen,
    /// Image pixels per art pixel; 0 = detect, and recover resized images
    #[arg(long, default_value_t = 0, help_heading = "Input")]
    scale: u32,
    /// Draw only this part, in art pixels: X,Y,WIDTH,HEIGHT (e.g. 0,0,160,144)
    #[arg(long, value_delimiter = ',', value_names = ["X,Y,WIDTH,HEIGHT"], help_heading = "Input")]
    crop: Vec<usize>,
    /// Also save the art (cropped) as a PNG with one pixel per art pixel
    #[arg(long, help_heading = "Input")]
    save_art: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Switch {
    Yes,
    No,
}

#[derive(Clone, Copy, ValueEnum)]
enum Gen {
    /// Game Boy: a few shades, ranked by brightness
    Gen1,
    /// Game Boy Color: every colour its own tone and pen
    Gen2,
}

impl From<Gen> for Palette {
    fn from(g: Gen) -> Palette {
        match g {
            Gen::Gen1 => Palette::Gen1,
            Gen::Gen2 => Palette::Gen2,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Level {
    /// Hatching stops at every pixel of another colour
    Off,
    /// Hatch lines run across gaps of up to 2 pixels, and under the ink
    Light,
    /// Also merge checkerboards between any tones, and drop short strokes
    Medium,
    /// Bridge wider gaps and absorb small spots
    Strong,
}

#[derive(Clone, Copy, ValueEnum)]
enum Lone {
    /// A short dash through each one
    Dash,
    /// Join diagonal steps with diagonal lines
    Diagonal,
    /// Leave them out
    Drop,
}

fn angle(deg: i32) -> Result<Angle, String> {
    Angle::from_degrees(deg).ok_or_else(|| format!("angle {deg}: use 0, 45, 90 or 135"))
}

fn parse_merge(s: &str) -> Result<(usize, usize), String> {
    let pair = s
        .split_once(':')
        .and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?)));
    pair.ok_or_else(|| format!("{s}: use TONE:INTO, e.g. 3:1"))
}

fn colour(s: &str) -> Result<Colour, String> {
    parse_colour(s).ok_or_else(|| format!("colour {s}: use #rrggbb"))
}

fn options(args: &Args) -> Result<Options, String> {
    let angles: Vec<Angle> = args
        .angle
        .iter()
        .map(|&d| angle(d))
        .collect::<Result<_, _>>()?;
    let mut preset = Options::default();
    match args.simplify {
        Level::Off => Simplify::Off,
        Level::Light => Simplify::Light,
        Level::Medium => Simplify::Medium,
        Level::Strong => Simplify::Strong,
    }
    .apply(&mut preset);
    let switch = |s: Option<Switch>, default| s.map_or(default, |s| s == Switch::Yes);
    Ok(Options {
        pixel_mm: args.pixel_mm,
        stroke_mm: args.stroke_mm,
        scale: args.scale,
        bridge: args.bridge.unwrap_or(preset.bridge),
        under_ink: switch(args.under_ink, preset.under_ink),
        hatch: (!args.hatch.is_empty()).then(|| args.hatch.clone()),
        angles: (!angles.is_empty()).then_some(angles),
        cross: args.cross.clone(),
        merge: args.merge.clone(),
        pens: if args.pen.is_empty() {
            None
        } else {
            Some(
                args.pen
                    .iter()
                    .map(|c| colour(c))
                    .collect::<Result<_, _>>()?,
            )
        },
        dither_merge: args.dither_merge,
        dither_all: switch(args.dither_all, preset.dither_all),
        min_speck: args.min_speck.unwrap_or(preset.min_speck),
        speck_ink: args.speck_ink,
        lone_pixels: match args.lone_pixels {
            Some(Lone::Dash) => LonePixels::Dash,
            Some(Lone::Diagonal) => LonePixels::Diagonal,
            Some(Lone::Drop) => LonePixels::Drop,
            None => preset.lone_pixels,
        },
        min_stroke_mm: args.min_stroke_mm.unwrap_or(preset.min_stroke_mm),
        join: args.join.unwrap_or(preset.join).max(0.0),
        ink: !args.no_ink,
        ink_pen: colour(&args.ink_pen)?,
        ink_stroke_mm: args.ink_stroke_mm,
        shade: !args.no_shade,
        accent: args
            .accent
            .iter()
            .enumerate()
            .map(|(i, &tone)| {
                let n = args.accent.len();
                Ok(Accent {
                    tone,
                    spacing: per_accent(&args.accent_hatch, i, n, "accent-hatch")?
                        .unwrap_or(2)
                        .max(1),
                    angle: per_accent(&args.accent_angle, i, n, "accent-angle")?
                        .map(angle)
                        .transpose()?,
                    pen: match per_accent(&args.accent_pen, i, n, "accent-pen")? {
                        Some(c) => colour(&c)?,
                        None => ploxelart::ACCENT_PEN,
                    },
                })
            })
            .collect::<Result<_, String>>()?,
        crop: match args.crop[..] {
            [] => None,
            [x, y, width, height] => Some(Crop {
                x,
                y,
                width,
                height,
            }),
            _ => return Err("--crop needs X,Y,WIDTH,HEIGHT".into()),
        },
        palette: args.palette.into(),
    })
}

/// The value for accent pass `i` of `n`: one value applies to all of them.
fn per_accent<T: Clone>(v: &[T], i: usize, n: usize, flag: &str) -> Result<Option<T>, String> {
    match v.len() {
        0 => Ok(None),
        1 => Ok(Some(v[0].clone())),
        l if l == n => Ok(Some(v[i].clone())),
        l => Err(format!(
            "--{flag} has {l} values for {n} accent tone(s): give 1 or {n}"
        )),
    }
}

fn main() -> ExitCode {
    let args = Args::parse();
    let run = || -> Result<(), String> {
        let opts = options(&args)?;
        let img = image::open(&args.input).map_err(|e| format!("{}: {e}", args.input.display()))?;
        let art = read_art(&img, args.scale, opts.palette);
        let out = convert_art(&art, &opts)?;

        let p = args.pixel_mm;
        println!(
            "{}: {} x {} art pixels, {} tones",
            args.input.display(),
            out.width,
            out.height,
            out.tones
        );
        if art.recovered {
            println!(
                "  resized image: recovered at {:.2} image pixels per art pixel",
                art.scale
            );
        }
        if let Some(path) = &args.save_art {
            let c = opts.crop.unwrap_or(Crop {
                x: 0,
                y: 0,
                width: out.width,
                height: out.height,
            });
            image::imageops::crop_imm(
                &art.image,
                c.x as u32,
                c.y as u32,
                c.width as u32,
                c.height as u32,
            )
            .to_image()
            .save(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        for layer in &out.layers {
            let (draw, up) = lengths(&layer.polylines);
            println!(
                "  {:13}: {:5} strokes, {:5.1} m drawn, {:4.1} m pen-up",
                layer.name,
                layer.polylines.len(),
                draw * p / 1000.0,
                up * p / 1000.0
            );
        }
        let output = args
            .output
            .clone()
            .unwrap_or_else(|| args.input.with_extension("svg"));
        std::fs::write(&output, &out.svg).map_err(|e| format!("{}: {e}", output.display()))?;
        println!(
            "-> {} ({:.0} x {:.0} mm)",
            output.display(),
            out.width as f64 * p,
            out.height as f64 * p
        );
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
