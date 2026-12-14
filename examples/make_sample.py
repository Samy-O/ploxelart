"""Draw the original 4-tone sample town used in the README (examples/sample_town.png).

Everything here is original art, drawn at full size (320 x 288, a town twice
the size of one Game Boy screen in each direction). Sprites are drawn as text:
'#' black, 'o' blue, '.' lavender, ' ' white, '_' transparent; bigger things
(trees, houses, the lake) are drawn by small functions.

Run with Pillow installed: python examples/make_sample.py
"""
from pathlib import Path

from PIL import Image

W, H = 320, 288
# black ink, blue (#75c0c9), lavender (#c0aec7), white paper: dark -> light
PALETTE = [(0, 0, 0), (117, 192, 201), (192, 174, 199), (248, 248, 248)]
INK, BLUE, LAV, WHITE = range(4)
CHARS = {"#": INK, "o": BLUE, ".": LAV, " ": WHITE}

TALL_GRASS = """
........
..o.....
.o.o....
........
......o.
.....o.o
........
........
"""

FLOWER = """
..##....
.#  #...
.# o#...
..##.o..
...o.oo.
..o.....
........
........
"""

GROUND_MARK = """
_._
._.
"""

SIGN = """
_##############_
#              #
# .. ... . ..  #
#              #
# ... .. ....  #
#              #
_##############_
______#oo#______
______#oo#______
____..#oo#..____
"""

ROCK = """
__####__
_#    #_
#  o   #
#    oo#
_#oooo#_
__####__
"""


def sprite(text):
    rows = text.strip("\n").split("\n")
    width = max(len(r) for r in rows)
    return [r.ljust(width, "_") for r in rows]


def main():
    g = [[WHITE] * W for _ in range(H)]

    def setp(x, y, v):
        if 0 <= x < W and 0 <= y < H:
            g[y][x] = v

    def put(text, x0, y0):
        for y, row in enumerate(sprite(text)):
            for x, ch in enumerate(row):
                if ch in CHARS:
                    setp(x0 + x, y0 + y, CHARS[ch])

    def tile(text, x0, y0, x1, y1):
        rows = sprite(text)
        th, tw = len(rows), len(rows[0])
        for y in range(y0, y1):
            for x in range(x0, x1):
                ch = rows[(y - y0) % th][(x - x0) % tw]
                if ch in CHARS:
                    g[y][x] = CHARS[ch]

    def outlined(inside, x0, y0, x1, y1, fill):
        """Fill a shape (inside(x, y)) with a 1-pixel black edge."""
        for y in range(y0, y1):
            for x in range(x0, x1):
                if not inside(x, y):
                    continue
                around = ((1, 0), (-1, 0), (0, 1), (0, -1))
                edge = not all(inside(x + dx, y + dy) for dx, dy in around)
                setp(x, y, INK if edge else fill(x, y))

    # ------------------------------------------------------------ pieces

    def tree(x0, y0):
        def canopy(x, y):
            return ((x - x0 - 7.5) / 7.6) ** 2 + ((y - y0 - 6.5) / 6.6) ** 2 <= 1

        def leaves(x, y):
            u, v = x - x0, y - y0
            d = (u - 7.5) + (v - 6.5)
            if d > 6 or (d > 2 and (u + v) % 2 == 0):
                return BLUE
            if (u, v) in ((4, 4), (5, 5), (3, 5), (9, 3), (10, 4), (8, 4), (6, 8), (7, 9)):
                return BLUE
            return WHITE

        outlined(canopy, x0, y0, x0 + 16, y0 + 13, leaves)
        for v in range(13, 16):
            for u in range(6, 10):
                setp(x0 + u, y0 + v, INK if u in (6, 9) or v == 15 else BLUE)
        for u in (3, 4, 5, 10, 11, 12):
            setp(x0 + u, y0 + 15, LAV)

    def window(x0, y0):
        for v in range(9):
            for u in range(12):
                frame = u in (0, 11) or v in (0, 8) or u == 6 or v == 4
                glint = (u, v) in ((2, 1), (3, 1), (2, 2), (8, 1), (9, 1), (8, 2))
                setp(x0 + u, y0 + v, INK if frame else WHITE if glint else BLUE)

    def door(x0, y0, w=10, h=15):
        for v in range(h):
            for u in range(w):
                frame = u in (0, w - 1) or v == 0
                knob = (u, v) == (w - 3, h // 2)
                panel = v in (4, 9) and 1 < u < w - 2
                setp(x0 + u, y0 + v, INK if frame or panel else WHITE if knob else BLUE)

    def building(x0, y0, w, h, windows, door_at, rh=20, awning=False):
        # shadow on the ground, to the right and below
        for y in range(y0 + rh, y0 + h + 2):
            for x in range(x0 + w, x0 + w + 3):
                setp(x, y, LAV)
        for y in range(y0 + h, y0 + h + 2):
            for x in range(x0 + 4, x0 + w + 3):
                setp(x, y, LAV)
        # chimney
        cx = x0 + w - 18
        for y in range(y0 - 6, y0 + 4):
            for x in range(cx, cx + 6):
                setp(x, y, INK if x in (cx, cx + 5) or y == y0 - 6 else LAV)
        # roof: shingle rows, sloped ends
        for r in range(rh):
            inset = max(0, (12 - r) // 2)
            for x in range(x0 + inset, x0 + w - inset):
                edge = r in (0, rh - 1) or x in (x0 + inset, x0 + w - inset - 1)
                stripe = r % 4 == 2
                notch = r % 4 == 0 and (x - x0 + (r // 4) * 4) % 8 == 0
                setp(x, y0 + r, INK if edge or notch else WHITE if stripe else BLUE)
        # walls, shaded under the eaves and on the right
        for y in range(y0 + rh, y0 + h):
            for x in range(x0 + 2, x0 + w - 2):
                edge = x in (x0 + 2, x0 + w - 3) or y == y0 + h - 1
                shade = y < y0 + rh + 2 or x >= x0 + w - 7
                setp(x, y, INK if edge else LAV if shade else WHITE)
        # a line of bricks along the bottom
        for x in range(x0 + 3, x0 + w - 3):
            if (x - x0) % 6 == 0:
                setp(x, y0 + h - 2, INK)
        if awning:
            ay = y0 + rh + 2
            for x in range(x0 + 4, x0 + w - 4):
                setp(x, ay, INK)
                for y in range(ay + 1, ay + 7):
                    setp(x, y, BLUE if ((x - x0 - 4) // 8) % 2 == 0 else WHITE)
                u = (x - x0 - 4) % 8  # scalloped edge
                setp(x, ay + 7, INK if u in (1, 2, 3, 4, 5, 6) else BLUE if ((x - x0 - 4) // 8) % 2 == 0 else WHITE)
                if u in (2, 3, 4, 5):
                    setp(x, ay + 8, INK)
        for wx, wy in windows:
            window(x0 + wx, y0 + wy)
        dx, dw = door_at
        door(x0 + dx, y0 + h - 16, dw)
        for x in range(x0 + dx - 1, x0 + dx + dw + 1):
            setp(x, y0 + h, LAV)
            setp(x, y0 + h + 1, LAV)

    def fence(x0, y0, x1):
        for x in range(x0, x1):
            for y in (y0 + 3, y0 + 7):
                setp(x, y, INK)
        for px in range(x0, x1 - 3, 8):
            for v in range(10):
                for u in range(4):
                    edge = u in (0, 3) or v in (0, 9)
                    setp(px + u, y0 + v, INK if edge else BLUE if u == 2 else WHITE)

    def bush(x0, y0, w=16, h=10):
        def inside(x, y):
            return ((x - x0 - (w - 1) / 2) / (w / 2)) ** 2 + (
                (y - y0 - (h - 1) / 2) / (h / 2)
            ) ** 2 <= 1

        def leaves(x, y):
            u, v = x - x0, y - y0
            if v > h / 2 and (u + v) % 2 == 0:
                return BLUE
            return BLUE if (u * 3 + v * 5) % 7 == 0 else WHITE

        outlined(inside, x0, y0, x0 + w, y0 + h, leaves)
        for u in range(2, w - 2):
            if g[y0 + h][x0 + u] == WHITE:
                setp(x0 + u, y0 + h, LAV)

    def lake(cx1, cy1, rx1, ry1, cx2, cy2, rx2, ry2):
        def water(x, y):
            return ((x - cx1) / rx1) ** 2 + ((y - cy1) / ry1) ** 2 <= 1 or (
                ((x - cx2) / rx2) ** 2 + ((y - cy2) / ry2) ** 2 <= 1
            )

        def deep(x, y):
            return all(water(x + dx, y + dy) for dx in (-4, 0, 4) for dy in (-4, 0, 4))

        def waves(x, y):
            if not deep(x, y):
                return BLUE
            row = y // 8
            u, v = (x + (row % 2) * 8) % 16, y % 8
            crest = (v == 2 and 5 <= u <= 8) or (v == 3 and u in (4, 9))
            return WHITE if crest else BLUE

        x0, x1 = min(cx1 - rx1, cx2 - rx2) - 1, max(cx1 + rx1, cx2 + rx2) + 2
        y0, y1 = min(cy1 - ry1, cy2 - ry2) - 1, max(cy1 + ry1, cy2 + ry2) + 2
        outlined(water, int(x0), int(y0), int(x1), int(y1), waves)

    def dock(x0, y0, w, h):
        for v in range(h):
            for u in range(w):
                edge = u in (0, w - 1) or v == h - 1
                gap = v % 4 == 3
                setp(x0 + u, y0 + v, INK if edge else BLUE if gap else WHITE)
        for u in (0, 1, w - 2, w - 1):
            setp(x0 + u, y0 + h, INK)
            setp(x0 + u, y0 + h + 1, INK)

    # ------------------------------------------------------------ the town

    # tall grass between the trees and the town, except on the road north
    tile(TALL_GRASS, 16, 16, 144, 30)
    tile(TALL_GRASS, 176, 16, 304, 30)

    # tree border, with a gap for the road going north
    for x in range(0, W, 16):
        if x not in (144, 160):
            tree(x, 0)
        tree(x, H - 16)
    for y in range(16, H - 16, 16):
        tree(0, y)
        tree(W - 16, y)
    # a second row of trees in the corners
    for x, y in ((16, 16), (288, 16), (16, 256), (288, 256), (272, 256), (32, 256)):
        tree(x, y)

    building(36, 42, 68, 56, windows=[(10, 26), (44, 26)], door_at=(28, 11))
    building(216, 42, 68, 56, windows=[(10, 26), (44, 26)], door_at=(28, 11))
    put(SIGN, 110, 82)
    put(SIGN, 194, 82)

    # market hall with a striped awning
    building(176, 124, 112, 60, awning=True,
             windows=[(10, 34), (28, 34), (72, 34), (90, 34)], door_at=(46, 20))

    # fenced flower garden
    fence(36, 120, 140)
    for y in range(130, 170):
        for x in range(38, 138):
            g[y][x] = LAV
    tile(FLOWER, 40, 132, 136, 168)
    fence(36, 170, 140)

    # lake with a wooden dock
    lake(84, 226, 48, 28, 116, 246, 30, 16)
    dock(96, 192, 10, 26)

    # tall grass patch behind a fence
    fence(196, 204, 300)
    tile(TALL_GRASS, 200, 216, 300, 254)

    bush(150, 134)
    bush(150, 152)
    bush(150, 222)
    put(ROCK, 160, 204)
    put(ROCK, 176, 258)
    put(ROCK, 120, 108)

    # speckles on the open ground, only where it is still bare
    mark = sprite(GROUND_MARK)
    mh, mw = len(mark), len(mark[0])

    def bare(x0, y0):
        return all(
            g[y][x] == WHITE
            for y in range(y0 - 2, y0 + mh + 2)
            for x in range(x0 - 2, x0 + mw + 2)
        )

    for row, y in enumerate(range(34, H - 20, 9)):
        for x in range(20 + (row % 3) * 4, W - 20, 13):
            if (x * 7 + y * 11) % 9 < 4 and bare(x, y):
                put(GROUND_MARK, x, y)

    img = Image.new("RGB", (W, H))
    img.putdata([PALETTE[v] for row in g for v in row])
    out = Path(__file__).with_name("sample_town.png")
    img.save(out)
    # the web app's "Try the sample town" button opens this copy
    img.save(Path(__file__).resolve().parent.parent / "web" / "sample_town.png")
    print(f"-> {out}")


if __name__ == "__main__":
    main()
