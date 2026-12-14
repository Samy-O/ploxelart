//! Command-line interface: `gb-cities input.png [output.svg] [options]`.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use gb_cities::{convert, lengths, Options};

/// Turn pixel-art bitmaps into clean pen-plotter SVGs.
///
/// The darkest colour becomes centre-line ink strokes, each mid-tone gets
/// 45 degree hatching (denser for darker tones) and the lightest colour is the
/// paper. Checkerboard dithering is merged into flat hatching.
#[derive(Parser)]
#[command(name = "gb-cities", version)]
struct Args {
    /// Pixel-art bitmap (PNG, GIF, BMP, ...)
    input: PathBuf,
    /// SVG to write [default: input name + .svg]
    output: Option<PathBuf>,
    /// Size of one art pixel on paper, in mm
    #[arg(long, default_value_t = 0.6)]
    pixel_mm: f64,
    /// Hatch spacing per mid-tone, darkest first, comma separated; 0 = leave blank
    /// [default for 4 tones: 2,4]
    #[arg(long, value_delimiter = ',')]
    hatch: Vec<u32>,
    /// Image pixels per art pixel; 0 = detect
    #[arg(long, default_value_t = 0)]
    scale: u32,
    /// Don't merge checkerboard dithering
    #[arg(long)]
    keep_dither: bool,
    /// Pen width written into the SVG, in mm (display only)
    #[arg(long, default_value_t = 0.4)]
    stroke_mm: f64,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let img = match image::open(&args.input) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("error: {}: {e}", args.input.display());
            return ExitCode::FAILURE;
        }
    };
    let opts = Options {
        pixel_mm: args.pixel_mm,
        stroke_mm: args.stroke_mm,
        hatch: (!args.hatch.is_empty()).then(|| args.hatch.clone()),
        scale: args.scale,
        keep_dither: args.keep_dither,
    };
    let out = match convert(&img, &opts) {
        Ok(out) => out,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let p = args.pixel_mm;
    println!(
        "{}: {} x {} art pixels, {} tones",
        args.input.display(),
        out.width,
        out.height,
        out.tones
    );
    for layer in &out.layers {
        let (draw, up) = lengths(&layer.polylines);
        println!(
            "  {:5}: {:5} strokes, {:5.1} m drawn, {:4.1} m pen-up",
            layer.name,
            layer.polylines.len(),
            draw * p / 1000.0,
            up * p / 1000.0
        );
    }
    let output = args
        .output
        .unwrap_or_else(|| args.input.with_extension("svg"));
    if let Err(e) = std::fs::write(&output, &out.svg) {
        eprintln!("error: {}: {e}", output.display());
        return ExitCode::FAILURE;
    }
    println!(
        "-> {} ({:.0} x {:.0} mm)",
        output.display(),
        out.width as f64 * p,
        out.height as f64 * p
    );
    ExitCode::SUCCESS
}
