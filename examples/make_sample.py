"""Draw the original 4-tone sample town used in the README (examples/sample_town.png).

Every sprite here is original art, drawn as text: '#' black, 'o' blue,
'.' lavender, ' ' white, '_' transparent.
"""
from pathlib import Path

from PIL import Image

W, H = 160, 144  # one Game Boy screen
# black ink, blue (#75c0c9), lavender (#c0aec7), white paper: dark -> light
PALETTE = [(0, 0, 0), (117, 192, 201), (192, 174, 199), (248, 248, 248)]
CHARS = {"#": 0, "o": 1, ".": 2, " ": 3}

TREE = """
_____######_____
___##      ##___
__#   o  o   #__
_#  o      o  #_
_#      o     #_
#  o   o    o  #
#      o  o    #
#o  o       o o#
_#o    o  o  o#_
_#oo o     o oo#
__##oooooooo##__
____########____
______#oo#______
______#oo#______
_____##oo##_____
____..####..____
"""

HOUSE = """
____############################____
___#oooooooooooooooooooooooooooo#___
__#oooooooooooooooooooooooooooooo#__
__#                              #__
_#oooooooooooooooooooooooooooooooo#_
_#                                #_
#oooooooooooooooooooooooooooooooooo#
#                                  #
####################################
_#                                #_
_#  ######      ######   ######   #_
_#  #oo  #      #oo  #   #oo  #   #_
_#  #o   #      #o   #   #o   #   #_
_#  ######      ######   ######   #_
_#                                #_
_#..........######................#_
_#..........#    #................#_
_#  ######  #  o #   ######       #_
_#  #oo  #  #    #   #oo  #       #_
_#  #o   #  #    #   #o   #       #_
_#  ######  #    #   ######       #_
_#oooooooooo#    #oooooooooooooooo#_
_####################################
"""

FLOWER = """
__o_o___
_o o o__
__o#o___
_o o o__
__o_o___
___#____
________
________
"""

POST = """
_####___
#    #__
#.  .#__
#.  .#__
#.  .#__
#.  .#__
#oooo#__
_####___
"""

GRASS = """
.__.__.
_.._.._
"""

SIGN = """
################
#              #
# ## ### # ##  #
#              #
# ### ## ###   #
#              #
################
______#oo#______
______#oo#______
_____######_____
"""


def sprite(text):
    rows = [r for r in text.strip("\n").split("\n")]
    width = max(len(r) for r in rows)
    return [r.ljust(width, "_") for r in rows]


def main():
    g = [[3] * W for _ in range(H)]

    def put(text, x0, y0):
        for y, row in enumerate(sprite(text)):
            for x, ch in enumerate(row):
                if ch in CHARS and 0 <= x0 + x < W and 0 <= y0 + y < H:
                    g[y0 + y][x0 + x] = CHARS[ch]

    def dither(x0, y0, x1, y1):  # checkerboard of light + white: tall grass
        for y in range(y0, y1):
            for x in range(x0, x1):
                g[y][x] = 2 if (x + y) % 2 == 0 else 3

    # tall grass outside the town, plain ground inside
    dither(0, 0, W, H)
    for y in range(16, H - 16):
        for x in range(16, W - 16):
            g[y][x] = 3

    # tree border with a gap for the road going north
    for x in range(0, W, 16):
        if x not in (64, 80):
            put(TREE, x, 0)
        put(TREE, x, H - 16)
    for y in range(16, H - 16, 16):
        put(TREE, 0, y)
        put(TREE, W - 16, y)

    put(HOUSE, 22, 22)
    put(SIGN, 60, 48)
    put(HOUSE, 100, 22)

    # a lake: blue water with white wave marks and a black shoreline
    cx, cy, rx, ry = 48.5, 104.5, 27, 20

    def water(x, y):
        return ((x - cx) / rx) ** 2 + ((y - cy) / ry) ** 2 <= 1

    for y in range(H):
        for x in range(W):
            if not water(x, y):
                continue
            around = ((1, 0), (-1, 0), (0, 1), (0, -1))
            shore = not all(water(x + dx, y + dy) for dx, dy in around)
            deep = ((x - cx) / (rx - 4)) ** 2 + ((y - cy) / (ry - 4)) ** 2 <= 1
            wave = deep and y % 5 == 0 and (x + (y // 5) * 4) % 9 < 3
            g[y][x] = 0 if shore else 3 if wave else 1

    # fenced garden of flowers
    for x in range(88, 140, 8):
        put(POST, x, 80)
    dither(88, 90, 142, 122)
    for i, x in enumerate(range(90, 140, 12)):
        put(FLOWER, x, 94 + (i % 2) * 12)

    # a few grass tufts on the open ground, only where it is still bare
    tuft = sprite(GRASS)
    th, tw = len(tuft), len(tuft[0])

    def bare(x0, y0):  # the tuft and a 1-pixel margin are all white
        return all(
            g[y][x] == 3
            for y in range(y0 - 1, y0 + th + 1)
            for x in range(x0 - 1, x0 + tw + 1)
        )

    for row, y in enumerate(range(19, H - 20, 10)):
        for x in range(19 + (row % 2) * 9, W - 20 - tw, 18):
            if (x * 7 + y * 3) % 5 < 3 and bare(x, y):
                put(GRASS, x, y)

    img = Image.new("RGB", (W, H))
    img.putdata([PALETTE[v] for row in g for v in row])
    # saved at 2x (320 x 288, like an emulator screenshot); the converter
    # detects the scale and works on the 160 x 144 art pixels
    img = img.resize((W * 2, H * 2), Image.NEAREST)
    out = Path(__file__).with_name("sample_town.png")
    img.save(out)
    # the web app's "Try the sample town" button opens this copy
    img.save(Path(__file__).resolve().parent.parent / "web" / "sample_town.png")
    print(f"-> {out}")


if __name__ == "__main__":
    main()
