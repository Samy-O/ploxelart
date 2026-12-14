"""Draw the GB Cities icon (a 16x16 pixel house) into web/: logo.png and favicon.png.

Run with Pillow installed: python tools/make_icons.py
"""
from pathlib import Path

from PIL import Image

PALETTE = {"#": (15, 56, 15, 255), "o": (48, 98, 48, 255), ".": (139, 172, 15, 255),
           " ": (224, 248, 208, 255), "_": (0, 0, 0, 0)}

ICON = """
________________
_______##_______
_____##oo##_____
___##oooooo##___
_##oooooooooo##_
#oooooooooooooo#
################
_#            #_
_# ##  ## ### #_
_# #o  #o # # #_
_# ##  ## # # #_
_#        # # #_
_#....... #o# #_
_##############_
................
________________
"""

OUT = Path(__file__).resolve().parent.parent / "web"


def main():
    rows = [r.ljust(16, "_") for r in ICON.strip("\n").split("\n")]
    small = Image.new("RGBA", (16, 16))
    small.putdata([PALETTE[ch] for row in rows for ch in row])
    big = small.resize((128, 128), Image.NEAREST)
    for name, size in {"logo.png": 128, "favicon.png": 32}.items():
        big.resize((size, size), Image.NEAREST).save(OUT / name)
    print(f"-> {OUT}")


if __name__ == "__main__":
    main()
