# PloxelArt

A small pixel art to plot art web app. It turns pixel-art bitmaps into clean SVGs for pen plotters, with the landscapes and towns of retro handheld games in mind (Game Boy style: 4 shades, 8×8 tiles, checkerboard dithering).

| Bitmap | Plotter SVG |
|---|---|
| ![sample bitmap](examples/sample_town.png) | ![plotter preview](examples/sample_town_preview.png) |

Tracing pixel art the usual way, with outline or centreline tracing, or a hatch for every pixel, gives either blobby shapes or tens of thousands of tiny strokes. PloxelArt instead draws the art the way a pen would:

- **Ink layer:** the darkest colour, usually the outlines, becomes single centre-line strokes. A 1-pixel outline is one line, not a row of boxes.
- **Shade layer:** each mid-tone gets hatching clipped to its pixels, denser for darker tones, drawn by default in the tone's own colour. Each tone has its own angle (0°, 45°, 90° or 135°, which follow the pixel grid) and can be crosshatched.
- **Dither merging:** checkerboard dithering between the lightest mid-tone and the paper is merged into a flat area first, so it plots as even hatching instead of thousands of dots.
- **Fewer pen lifts:** strokes are ordered nearest-first, and neighbouring hatch lines are joined without lifting the pen when the join stays inside the same tone.
- **Simplify:** hatch lines run straight across tiny gaps, and under the contour that covers them. This about halves the number of strokes on detailed maps and looks almost the same. Higher levels go further, for large maps.
- **Accent layer (optional):** an extra hatching pass over chosen tones, in a layer of its own. Plot it with the same pen to darken dense areas, or with a second colour.
- **Cleanup:** tiny isolated specks can be absorbed into their surroundings, and very short hatch strokes dropped.
- **Paper:** the lightest colour is not drawn.

The sample above (320 × 288 pixels) plots as about 1,600 strokes, 17 m of line, at 192 × 173 mm.

PloxelArt comes as a web app and as a command-line tool.

## Web app

**[samy-o.github.io/ploxelart](https://samy-o.github.io/ploxelart/)**

Open an image, drop it on the page or paste a screenshot with Ctrl+V, choose how colours become tones, then set up the contour and each tone in its own card: turn it on or off, pick the pen colour, hatch spacing and angle, crosshatch, or add an accent pass with its own pen. **Merge with** draws a tone as part of another one, so similar colours are hatched together as one area with that tone's shading, or as part of the contour. **Colours** switches between two schemes: *Gen 1* (Game Boy) ranks a few shades by brightness, and *Gen 2* (Game Boy Color) keeps every colour as a tone of its own, hatched with its own pen, while near-black greys stay the contour. **Simplify** trades detail for fewer strokes: *Light* is the default, *Medium* suits large maps, *Strong* loses small patterns, and *Off* keeps every pixel. Each is a preset: you can adjust its settings one by one, such as **Join hatching across gaps**, the widest gap a hatch line runs straight across. The plotter preview and stroke counts update as you go. Save the result as an SVG.

To draw part of a larger map, turn on **Game Boy frame** and choose its size, from 1 to 4 screens of 160 × 144 pixels each way (2 × 2 screens are 320 × 288). Drag the frame over the image, or move it with the arrow keys. It snaps to the game's 8 × 8 tiles. You can also save the framed part as a clean PNG, with one pixel per art pixel.

The converter runs in your browser (compiled to WebAssembly), so images are never uploaded.

## Command line

Requires [Rust](https://rustup.rs).

```bash
cargo install --git https://github.com/Samy-O/ploxelart ploxelart
ploxelart examples/sample_town.png
```

This writes `examples/sample_town.svg`. Run it from a clone without installing:

```bash
cargo run --release -p ploxelart -- examples/sample_town.png
```

| Option | Default | |
|---|---|---|
| `output` | input name + `.svg` | SVG file to write |
| `--pixel-mm` | `0.6` | size of one art pixel on paper. A 160×144 screen at 0.6 mm is 96 × 86 mm |
| `--palette` | `gen1` | how colours become tones: `gen1` keeps up to 8 colours and groups more into 4 brightness levels; `gen2` (Game Boy Color) keeps up to 32, each one its own tone and pen. Near-black greys are the contour together, and the lightest colour is the paper |
| `--simplify` | `light` | preset that trades detail for fewer strokes: `off`, `light`, `medium` or `strong`. It sets the defaults of the options marked * below, which you can still give yourself |
| `--bridge` * | `2` | widest gap, in pixels, that hatch lines run straight across. `0` stops at every gap. `off`: 0, `strong`: 3 |
| `--under-ink` * | `yes` | let hatching run on under the ink lines, which cover it. `off`: `no` |
| `--dither-all` * | `no` | merge checkerboards between any tones, not only the lightest and the paper. `medium` and `strong`: `yes` |
| `--hatch` | `2,4` for 4 tones | hatch spacing per mid-tone, darkest first, in pixels (1 = densest). `0` leaves a tone blank, e.g. `--hatch 2,0`. One value applies to every tone |
| `--angle` | `135` | hatch angle per mid-tone, in degrees: `0`, `45`, `90` or `135`, e.g. `--angle 135,45`. One value applies to every tone |
| `--cross` | none | mid-tones to crosshatch, numbered from 1 (darkest), e.g. `--cross 1` |
| `--merge` | none | draw a mid-tone as part of another, with its shading: `TONE:INTO`, e.g. `--merge 3:1,5:1` hatches tones 3 and 5 together with tone 1. `INTO` `0` is the contour |
| `--pen` | the tone's colour | pen colour per mid-tone (by default each tone's own colour in the image), e.g. `--pen '#3f9aa5,#7c3aed'`. One value applies to every tone |
| `--dither-merge` | `2` | how strongly checkerboard dithering is merged into flat areas: `0` off, `1` gentle, `2` normal, `3` strong |
| `--accent` | off | turn on the accent layer for these mid-tones, e.g. `--accent 1` |
| `--accent-hatch` | `2` | accent hatch spacing per accent tone, in pixels. One value applies to all |
| `--accent-angle` | across | accent angle per accent tone, in degrees. By default it crosses each tone's own angle |
| `--accent-pen` | `#c2410c` | accent pen colour per accent tone |
| `--ink-pen` | `#000000` | contour pen colour |
| `--ink-stroke-mm` | `--stroke-mm` | contour pen width written into the SVG (display only) |
| `--lone-pixels` * | `dash` | isolated ink pixels and corner-touching pixels: `dash` (short stroke), `diagonal` (join corner-touching pixels with diagonal lines) or `drop`. `medium` and `strong`: `diagonal` |
| `--min-speck` * | `0` | areas smaller than this many pixels take the colour around them. `0` keeps everything. `strong`: 6. The ink is not changed, unless you add `--speck-ink` |
| `--min-stroke-mm` * | `0` | drop hatch strokes shorter than this. Ink is never dropped. `medium`: 2, `strong`: 3 |
| `--join` * | `1` | how far the pen may travel down between strokes, as a multiple of the hatch spacing. `0` lifts the pen between every stroke. `medium` and `strong`: 2 |
| `--no-ink`, `--no-shade` | | leave out a layer |
| `--scale` | auto | image pixels per art pixel. Upscaled screenshots (2×, 3×, …) are detected and reduced to 1:1, and resized images are recovered. `1` uses the image as it is |
| `--crop` | everything | draw only this part, in art pixels: `X,Y,WIDTH,HEIGHT`, e.g. `--crop 16,8,160,144` |
| `--save-art` | | also save the art (cropped) as a PNG with one pixel per art pixel |
| `--stroke-mm` | `0.4` | pen width written into the SVG (display only) |

The SVG is in millimetres, with one Inkscape layer per pen, in plotting order: shading, then accent passes, then `ink` on top. Each layer has its pen's colour. Shading or accent passes that use different pens get one layer per pen, named like `shade-3f9aa5`.

## Input tips

- **Pixel-exact images are best.** Whole-number upscales (2×, 3×) are fine too.
- **Screenshots and resized images are recovered.** Zoomed web pages blur the art and give its pixels a fractional size, such as 3.61 image pixels. PloxelArt measures that size, reads the middle of each art pixel and restores the original colours. Zoom in until an art pixel covers at least 3 screen pixels: below about 2.5 it cannot be recovered, and small thumbnails cannot either. It needs art of up to 8 colours (32 with Gen 2), and at least 32 × 32 art pixels.
- **Colours are ranked by brightness.** The darkest colour is ink, the lightest is paper, and the ones in between are mid-tones. With Gen 1 colours, images with up to 8 distinct colours are used as they are, and anything with more colours is reduced to 4 brightness levels. Game Boy Color art (Pokémon Gold, Silver and Crystal maps, for example) has more: choose Gen 2 (`--palette gen2`) to keep up to 32 colours, each its own tone.
- **Transparent pixels** count as paper.

PNG, GIF, BMP, JPEG and WebP files are supported.

## Building from source

| Folder | |
|---|---|
| `crates/ploxelart` | the converter library and the `ploxelart` command |
| `crates/ploxelart-web` | the converter for the browser (WebAssembly) |
| `web` | the web app: HTML and JavaScript with [Web Awesome](https://webawesome.com) components, no JavaScript build step |
| `examples` | the sample town and the script that draws it |
| `tools` | the script that draws the icon |

Run the tests with `cargo test --workspace`.

The web app needs the WebAssembly target and [wasm-pack](https://github.com/drager/wasm-pack):

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-pack --locked
wasm-pack build crates/ploxelart-web --target web --out-dir ../../web/pkg --no-typescript --no-pack --release
python3 -m http.server -d web 8000    # then open http://localhost:8000
```

It must be served over HTTP: opening `web/index.html` as a file does not load the WebAssembly module. Pushing to `main` publishes the site on GitHub Pages.

`examples/make_sample.py` and `tools/make_icons.py` use Python with Pillow (`pip install -r requirements.txt`). They are only needed to redraw the sample image or the icon.

## Sample image

`examples/sample_town.png` is original art drawn by [`examples/make_sample.py`](examples/make_sample.py).

When you plot art from existing games, check the rights to it before sharing or selling the results.

## Licence

MIT. See [LICENSE](LICENSE).

The web app bundles [Web Awesome](https://webawesome.com) (MIT, `web/vendor/webawesome`) and a few [Font Awesome Free](https://fontawesome.com) icons (CC BY 4.0, `web/vendor/fontawesome`).
