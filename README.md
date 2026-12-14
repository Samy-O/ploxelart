# GB Cities

Turn pixel-art bitmaps into clean SVGs for pen plotters, with the landscapes and towns of retro handheld games in mind (Game Boy style: 4 shades, 8×8 tiles, checkerboard dithering).

| Bitmap | Plotter SVG |
|---|---|
| ![sample bitmap](examples/sample_town.png) | ![plotter preview](examples/sample_town_preview.png) |

Tracing pixel art the usual way, with outline or centreline tracing, or a hatch for every pixel, gives either blobby shapes or tens of thousands of tiny strokes. GB Cities instead draws the art the way a pen would:

- **Ink layer:** the darkest colour, usually the outlines, becomes single centre-line strokes. A 1-pixel outline is one line, not a row of boxes.
- **Shade layer:** each mid-tone gets 45° hatching clipped to its pixels, denser for darker tones.
- **Dither merging:** checkerboard dithering between the lightest mid-tone and the paper is merged into a flat area first, so it plots as even hatching instead of thousands of dots.
- **Fewer pen lifts:** strokes are ordered nearest-first, and neighbouring hatch lines are joined without lifting the pen when the join stays inside the same tone.
- **Paper:** the lightest colour is not drawn.

The sample above plots as about 1,100 strokes, 4.5 m of line, at 96 × 86 mm.

## Install

Requires Python 3.9+.

```bash
python3 -m venv venv
source venv/bin/activate
pip install -r requirements.txt
```

## Usage

```bash
python gb_cities.py examples/sample_town.png --preview
```

This writes `examples/sample_town.svg` and a PNG preview of the strokes, `examples/sample_town_preview.png`.

| Option | Default | |
|---|---|---|
| `output` | input name + `.svg` | SVG file to write |
| `--pixel-mm` | `0.6` | size of one art pixel on paper. A 160×144 screen at 0.6 mm is 96 × 86 mm |
| `--hatch` | `2,4` for 4 tones | hatch spacing per mid-tone, darkest first, in diagonals (1 = densest). `0` leaves a tone blank, e.g. `--hatch 2,0` |
| `--scale` | auto | image pixels per art pixel. Upscaled screenshots (2×, 3×, …) are detected and reduced to 1:1 |
| `--keep-dither` | off | hatch dithered pixels as they are instead of merging them |
| `--stroke-mm` | `0.4` | pen width for the SVG and the preview (display only) |
| `--preview [PNG]` | off | also write a PNG preview |

The SVG is in millimetres, with two Inkscape layers in plotting order: `shade` first, then `ink` on top. Plot them with one pen, or swap pens between layers.

## Input tips

- **Use pixel-exact images.** A resized or JPEG-compressed image has blurred edges with many in-between colours, and every one of them becomes stray strokes. Integer upscales (2×, 3×) are fine.
- **Colours are ranked by brightness.** The darkest colour is ink, the lightest is paper, and the ones in between are mid-tones. Images with up to 8 distinct colours are used as they are. Anything with more colours is reduced to 4 brightness levels.
- **Transparent pixels** count as paper.

## Sample image

`examples/sample_town.png` is original art drawn by [`examples/make_sample.py`](examples/make_sample.py). Rerun that script to recreate it.

When you plot art from existing games, check the rights to it before sharing or selling the results.

## Licence

MIT. See [LICENSE](LICENSE).
