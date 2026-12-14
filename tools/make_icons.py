"""Draw the GB Cities app icon (a 16x16 pixel house) into app/src-tauri/icons/.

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

OUT = Path(__file__).resolve().parent.parent / "app" / "src-tauri" / "icons"


def main():
    rows = [r.ljust(16, "_") for r in ICON.strip("\n").split("\n")]
    small = Image.new("RGBA", (16, 16))
    small.putdata([PALETTE[ch] for row in rows for ch in row])
    big = small.resize((1024, 1024), Image.NEAREST)
    OUT.mkdir(parents=True, exist_ok=True)
    for name, size in {"32x32.png": 32, "128x128.png": 128, "128x128@2x.png": 256, "icon.png": 512}.items():
        big.resize((size, size), Image.NEAREST).save(OUT / name)
    big.save(OUT / "icon.ico", sizes=[(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    big.save(OUT / "icon.icns")
    print(f"-> {OUT}")


if __name__ == "__main__":
    main()
