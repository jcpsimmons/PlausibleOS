"""Draw the PDL pack and its contact sheets. Needs only Python 3.

    python3 assets/pdl/source/build.py

fonts.py and guide.py write the glyph and Help files.
"""
from pathlib import Path
from icons import ICONS
from parts import FILES
from pixels import ico
import sheet

PACK = Path(__file__).resolve().parents[1]
SHEETS = PACK.parents[1] / 'docs/identity'

for old in (PACK / 'control/wallpaper').glob('*.BMP'):
    old.unlink()
for path, data in {**{p: ico(a) for p, a in ICONS.items()}, **FILES}.items():
    path = PACK / path
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
SHEETS.mkdir(parents=True, exist_ok=True)
sheet.icons(list(ICONS.values()), SHEETS / 'icons.png')
sheet.parts(SHEETS / 'parts.png')
sheet.walls(SHEETS / 'wallpaper.png')
