"""GB Cities: turn pixel-art bitmaps into clean pen-plotter SVGs.

Made for few-colour retro game art (Game Boy style: 4 shades), but works on
any bitmap with a small palette. The drawing has two layers:

  ink   - pixels of the darkest colour, drawn as single centre-line strokes
          (pixel art's own outlines become clean lines, not boxes)
  shade - 45 degree hatching clipped to each mid-tone colour, denser for darker
          tones; checkerboard dithering between the lightest mid-tone and the
          paper colour is merged into a flat area first, so it plots as even
          hatching instead of thousands of dots

The lightest colour is the paper and is not drawn.

Usage: python gb_cities.py input.png [output.svg] [options]
"""
import argparse
import math
from functools import reduce

from PIL import Image, ImageDraw

__version__ = "0.1.0"


# --------------------------------------------------------------------------- #
# Bitmap -> grid of tone levels
# --------------------------------------------------------------------------- #

def luminance(c):
    return 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]


def detect_scale(img):
    """Size of one art pixel in image pixels, for upscaled screenshots."""
    w, h = img.size
    px = img.load()
    lengths = set()
    for y in range(0, h, max(1, h // 64)):
        n = 1
        for x in range(1, w + 1):
            if x < w and px[x, y] == px[x - 1, y]:
                n += 1
            else:
                lengths.add(n)
                n = 1
    for x in range(0, w, max(1, w // 64)):
        n = 1
        for y in range(1, h + 1):
            if y < h and px[x, y] == px[x, y - 1]:
                n += 1
            else:
                lengths.add(n)
                n = 1
    return max(1, reduce(math.gcd, lengths))


def tone_grid(img, scale=0, max_colours=8, levels=4):
    """Return (grid, n_levels): grid[y][x] = 0 (darkest) .. n_levels-1 (paper)."""
    img = img.convert("RGBA")
    bg = Image.new("RGBA", img.size, "white")  # transparent pixels become paper
    img = Image.alpha_composite(bg, img).convert("RGB")
    if scale == 0:
        scale = detect_scale(img)
    if scale > 1:
        img = img.resize((img.width // scale, img.height // scale), Image.NEAREST)

    colours = [c for _, c in img.getcolors(1 << 24)]
    # Cluster near-identical colours (rips often have two almost equal whites).
    clusters = []
    for c in sorted(colours, key=luminance):
        for cl in clusters:
            if sum(abs(a - b) for a, b in zip(c, cl[0])) < 24:
                cl.append(c)
                break
        else:
            clusters.append([c])

    level = {}
    if 2 <= len(clusters) <= max_colours:
        for i, cl in enumerate(clusters):  # sorted dark -> light
            for c in cl:
                level[c] = i
        n = len(clusters)
    else:  # many colours: quantize brightness into equal bands
        n = levels
        for c in colours:
            level[c] = min(n - 1, int(luminance(c) / 256 * n))
    px = img.load()
    grid = [[level[px[x, y]] for x in range(img.width)] for y in range(img.height)]
    return grid, n


def undither(grid, tone, paper, win=2, min_frac=0.3):
    """Pixels inside a checkerboard of `tone` and `paper` become `tone`."""
    h, w = len(grid), len(grid[0])
    out = [row[:] for row in grid]
    for y in range(h):
        for x in range(w):
            if grid[y][x] not in (tone, paper):
                continue
            n = t = 0
            for yy in range(max(0, y - win), min(h, y + win + 1)):
                for xx in range(max(0, x - win), min(w, x + win + 1)):
                    v = grid[yy][xx]
                    if v in (tone, paper):
                        n += 1
                        t += v == tone
            if n and min_frac <= t / n <= 1 - min_frac:
                out[y][x] = tone
    return out


# --------------------------------------------------------------------------- #
# Strokes
# --------------------------------------------------------------------------- #

def runs(cells):
    """Yield (start, end) index pairs of True runs, end exclusive."""
    start = None
    for i, v in enumerate(list(cells) + [False]):
        if v and start is None:
            start = i
        elif not v and start is not None:
            yield start, i
            start = None


def ink_strokes(mask):
    """Centre-line strokes through mask pixels.

    Horizontal and vertical runs of 2+ pixels become one stroke each; pixels
    covered by neither (diagonal steps, single dots) get a short dash.
    """
    h, w = len(mask), len(mask[0])
    covered = [[False] * w for _ in range(h)]
    segs = []
    for y in range(h):
        for a, b in runs(mask[y]):
            if b - a >= 2:
                segs.append(((a + 0.5, y + 0.5), (b - 0.5, y + 0.5)))
                for x in range(a, b):
                    covered[y][x] = True
    for x in range(w):
        for a, b in runs(mask[y][x] for y in range(h)):
            if b - a >= 2:
                segs.append(((x + 0.5, a + 0.5), (x + 0.5, b - 0.5)))
                for y in range(a, b):
                    covered[y][x] = True
    for y in range(h):
        for x in range(w):
            if mask[y][x] and not covered[y][x]:
                segs.append(((x + 0.2, y + 0.5), (x + 0.8, y + 0.5)))
    return segs


def diagonal_hatch(mask, every):
    """Segments along lines x - y = c (every `every`th diagonal), clipped to mask.

    A diagonal crosses each pixel corner to corner, so a run of mask pixels
    along it becomes one straight segment.
    """
    h, w = len(mask), len(mask[0])
    segs = []
    for c in range(-(h - 1), w):
        if c % every:
            continue
        start = None
        x0, x1 = max(0, c), min(w, h + c)
        for x in range(x0, x1 + 1):
            on = x < x1 and mask[x - c][x]
            if on and start is None:
                start = x
            elif not on and start is not None:
                segs.append(((start, start - c), (x, x - c)))
                start = None
    return segs


def _inside(mask, p, q):
    """True if the straight connector p->q stays on mask pixels."""
    h, w = len(mask), len(mask[0])

    def on(x, y):
        # a point on a pixel edge counts if any pixel touching it is in the mask
        xs = {int(x - 1e-6), int(x + 1e-6)}
        ys = {int(y - 1e-6), int(y + 1e-6)}
        return any(0 <= xi < w and 0 <= yi < h and mask[yi][xi] for xi in xs for yi in ys)

    n = max(2, int(math.dist(p, q) * 4))
    return all(on(p[0] + (q[0] - p[0]) * i / n, p[1] + (q[1] - p[1]) * i / n) for i in range(n + 1))


def order_and_chain(segs, mask, join_tol):
    """Greedy nearest-neighbour ordering into polylines.

    Segments may be reversed. When the next segment starts within join_tol of
    the pen and the connector stays inside `mask`, the pen stays down.
    """
    cell = 8.0
    key = lambda pt: (int(pt[0] // cell), int(pt[1] // cell))
    buckets = {}
    for i, (a, b) in enumerate(segs):
        for end in (a, b):
            buckets.setdefault(key(end), set()).add(i)
    alive = set(range(len(segs)))

    def nearest(pt):
        cx, cy = key(pt)
        best, r = None, 0
        while True:
            for gx in range(cx - r, cx + r + 1):
                for gy in range(cy - r, cy + r + 1):
                    if max(abs(gx - cx), abs(gy - cy)) != r:
                        continue
                    for i in buckets.get((gx, gy), ()):
                        for rev in (False, True):
                            d = math.dist(pt, segs[i][1] if rev else segs[i][0])
                            if best is None or d < best[0]:
                                best = (d, i, rev)
            # anything outside the searched ring is at least r * cell away
            if best is not None and best[0] <= r * cell:
                return best
            r += 1

    polylines = []
    pos = (0.0, 0.0)
    while alive:
        d, i, rev = nearest(pos)
        a, b = segs[i][::-1] if rev else segs[i]
        alive.discard(i)
        for end in segs[i]:
            buckets[key(end)].discard(i)
        if polylines and d <= join_tol and _inside(mask, pos, a):
            polylines[-1] += [a, b]
        else:
            polylines.append([a, b])
        pos = b
    return polylines


def lengths(polylines):
    """(drawn length, pen-up travel) in grid pixels."""
    draw = up = 0.0
    pos = (0.0, 0.0)
    for pl in polylines:
        up += math.dist(pos, pl[0])
        draw += sum(math.dist(p, q) for p, q in zip(pl, pl[1:]))
        pos = pl[-1]
    return draw, up


# --------------------------------------------------------------------------- #
# Drawing
# --------------------------------------------------------------------------- #

def hatch_spacings(n_levels, spec):
    """Spacing (in diagonals) per mid-tone level 1 .. n_levels-2; 0 = not drawn."""
    mids = n_levels - 2
    if mids <= 0:
        return {}
    if spec:
        vals = [int(v) for v in spec.split(",")]
        if len(vals) != mids:
            raise SystemExit(f"--hatch needs {mids} value(s) for this image, got {len(vals)}")
    else:  # 2 for the darkest mid-tone up to 4 for the lightest
        vals = [round(2 + 2 * i / max(1, mids - 1)) for i in range(mids)]
    return {lvl: v for lvl, v in zip(range(1, n_levels - 1), vals)}


def plot_layers(grid, n_levels, spacings, merge_dither=True):
    """Return [(layer name, polylines)] in plotting order (shade first, ink last)."""
    paper = n_levels - 1
    shade = []
    for lvl, every in spacings.items():
        if not every:
            continue
        g = grid
        if merge_dither and lvl == paper - 1:
            g = undither(grid, lvl, paper)
        mask = [[v == lvl for v in row] for row in g]
        shade += order_and_chain(diagonal_hatch(mask, every), mask, join_tol=every * 1.05)
    ink_mask = [[v == 0 for v in row] for row in grid]
    ink = order_and_chain(ink_strokes(ink_mask), ink_mask, join_tol=1.5)
    return [("shade", shade), ("ink", ink)]


LAYER_COLOURS = {"shade": "#3f9aa5", "ink": "#000000"}


def write_svg(path, layers, w, h, pixel_mm, stroke_mm):
    p = pixel_mm
    with open(path, "w") as f:
        f.write('<?xml version="1.0" encoding="utf-8"?>\n')
        f.write('<svg xmlns="http://www.w3.org/2000/svg" '
                'xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" '
                f'width="{w * p:.2f}mm" height="{h * p:.2f}mm" viewBox="0 0 {w * p:.3f} {h * p:.3f}">\n')
        for name, polys in layers:
            f.write(f'<g id="{name}" inkscape:groupmode="layer" inkscape:label="{name}" fill="none" '
                    f'stroke="{LAYER_COLOURS[name]}" stroke-width="{stroke_mm}" '
                    'stroke-linecap="round" stroke-linejoin="round">\n')
            for pl in polys:
                f.write('<path d="M' + " L".join(f"{x * p:.3f},{y * p:.3f}" for x, y in pl) + '"/>\n')
            f.write("</g>\n")
        f.write("</svg>\n")


def write_preview(path, layers, w, h, pixel_mm, stroke_mm, s=4):
    im = Image.new("RGB", (w * s, h * s), "white")
    dr = ImageDraw.Draw(im)
    lw = max(1, round(stroke_mm / pixel_mm * s))
    for name, polys in layers:
        for pl in polys:
            dr.line([(x * s, y * s) for x, y in pl], fill=LAYER_COLOURS[name], width=lw, joint="curve")
    im.save(path)


def main(argv=None):
    ap = argparse.ArgumentParser(prog="gb_cities", description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("input", help="pixel-art bitmap (PNG, GIF, ...)")
    ap.add_argument("output", nargs="?", help="SVG to write (default: input name + .svg)")
    ap.add_argument("--pixel-mm", type=float, default=0.6, help="size of one art pixel on paper (default 0.6)")
    ap.add_argument("--hatch", default="",
                    help="hatch spacing per mid-tone, darkest first, comma separated, "
                         "0 = leave blank (default for 4 tones: 2,4)")
    ap.add_argument("--scale", type=int, default=0,
                    help="image pixels per art pixel; 0 = detect (default), 1 = image is already 1:1")
    ap.add_argument("--keep-dither", action="store_true", help="don't merge checkerboard dithering")
    ap.add_argument("--stroke-mm", type=float, default=0.4, help="pen width, for display only (default 0.4)")
    ap.add_argument("--preview", nargs="?", const="", default=None, metavar="PNG",
                    help="also write a PNG preview (default name: output + _preview.png)")
    ap.add_argument("--version", action="version", version=f"%(prog)s {__version__}")
    args = ap.parse_args(argv)

    output = args.output or args.input.rsplit(".", 1)[0] + ".svg"
    grid, n = tone_grid(Image.open(args.input), scale=args.scale)
    h, w = len(grid), len(grid[0])
    p = args.pixel_mm
    print(f"{args.input}: {w} x {h} art pixels, {n} tones")

    layers = plot_layers(grid, n, hatch_spacings(n, args.hatch), merge_dither=not args.keep_dither)
    for name, polys in layers:
        draw, up = lengths(polys)
        print(f"  {name:5s}: {len(polys):5d} strokes, {draw * p / 1000:5.1f} m drawn, {up * p / 1000:4.1f} m pen-up")

    write_svg(output, layers, w, h, p, args.stroke_mm)
    print(f"-> {output} ({w * p:.0f} x {h * p:.0f} mm)")
    if args.preview is not None:
        preview = args.preview or output.rsplit(".", 1)[0] + "_preview.png"
        write_preview(preview, layers, w, h, p, args.stroke_mm)
        print(f"-> {preview}")


if __name__ == "__main__":
    main()
