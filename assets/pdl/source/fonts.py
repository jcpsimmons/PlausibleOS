"""Build the PDL pack's glyph files from openly licensed fonts.

    pip install freetype-py fonttools
    python3 assets/pdl/source/fonts.py FOLDER

FOLDER holds the unpacked upstream releases listed in assets/pdl/LICENSES/SOURCES.txt.
Nothing here runs in a normal build. The results are checked in.
The window faces come from the Adobe X11 bitmap fonts of 1984 to 1994, which
were drawn by hand for the same class of display. The TrueType strikes come
from the Liberation fonts, whose advances were designed to match Arial, Times
New Roman and Courier New.
"""
from io import BytesIO
from pathlib import Path
from struct import pack
import re
import sys

import freetype
from fontTools import subset
from fontTools.ttLib import TTFont

PACK = Path(__file__).resolve().parents[1]
MAPS = PACK.parents[1] / 'src/accessories/fonts'
# Windows ANSI as the 1992 fonts knew it. The TrueType faces fill 0x82 up.
CP1252 = {0x82 + i: c for i, c in enumerate('‚ƒ„…†‡ˆ‰Š‹Œ')}
CP1252 |= {0x91: '‘', 0x92: '’', 0x9f: 'Ÿ'}
CP1252 |= {0x93 + i: c for i, c in enumerate('“”•–—˜™š›œ')}


class Glyph:
    """Set pixels relative to the pen, with y up from the baseline."""
    def __init__(self, advance, ink=()):
        self.advance, self.ink = advance, set(ink)


def bdf(path):
    out = {}
    for block in path.read_text(encoding='latin1').split('STARTCHAR')[1:]:
        code = int(re.search(r'ENCODING (-?\d+)', block)[1])
        advance = int(re.search(r'DWIDTH (\d+)', block)[1])
        w, h, x0, y0 = map(int, re.search(r'BBX (\d+) (\d+) (-?\d+) (-?\d+)', block).groups())
        rows = re.search(r'BITMAP\s(.*?)ENDCHAR', block, re.S)[1].split()
        ink = [(x0 + x, y0 + h - 1 - y) for y, row in enumerate(rows)
               for x in range(w) if int(row, 16) >> (len(row) * 4 - 1 - x) & 1]
        out[code] = Glyph(advance, ink)
    return out


def outline(path, em, chars):
    """One-bit rendering with the font's own TrueType hinting."""
    face = freetype.Face(str(path))
    face.set_pixel_sizes(0, em)
    out = {}
    for code, ch in chars.items():
        index = face.get_char_index(ch)
        if not index:
            continue
        face.load_glyph(index, freetype.FT_LOAD_RENDER | freetype.FT_LOAD_TARGET_MONO)
        slot, bits = face.glyph, face.glyph.bitmap
        ink = [(slot.bitmap_left + x, slot.bitmap_top - 1 - y) for y in range(bits.rows)
               for x in range(bits.width) if bits.buffer[y * bits.pitch + x // 8] & 128 >> x % 8]
        out[code] = Glyph(round(slot.advance.x / 64), ink)
    return out


ANSI = {i: chr(i) for i in [*range(32, 127), *range(160, 256)]} | CP1252
REPORT = []


def redaction(advance, tall):
    """The missing glyph is a small redaction bar."""
    return Glyph(advance, [(x, y) for x in range(1, advance - 1) for y in range(1, tall)])


def strike(name, glyphs, height, ascent, margin, pitch, fixed=0, bold=False, nudge=0):
    default = redaction(fixed or max(glyphs[ord('n')].advance if ord('n') in glyphs else 7, 5), ascent // 2)
    out, clipped = bytearray(), 0
    for code in range(32, 256):
        g = glyphs.get(code, default)
        shift = (fixed - g.advance) // 2 if fixed else nudge
        advance = (fixed or g.advance) + bold
        rows = [0] * height
        for x, y in g.ink:
            for x in (x, x + 1) if bold else (x,):
                x, row = x + shift + margin, ascent - 1 - y
                # A left-margin-free strike draws nothing beyond its advance.
                if 0 <= row < height and 0 <= x < (advance if margin == 0 else pitch * 8):
                    rows[row] |= 1 << (pitch * 8 - 1 - x)
                else:
                    clipped += 1
        out.append(advance)
        for row in rows:
            out += row.to_bytes(pitch, 'big')
    (PACK / f'fonts/{name}.bin').write_bytes(out)
    REPORT.append((name, clipped))


def fnt(glyphs, height, ascent):
    """Windows 2.x raster font, the format of the Help viewer's 12 point face."""
    table, data = bytearray(), bytearray()
    start = 118 + 4 * 225
    default = redaction(9, 8)
    for code in [*range(32, 256), 128]:
        g = glyphs.get(code, default)
        width = g.advance
        table += pack('<HH', width, start + len(data))
        columns = (width + 7) // 8
        rows = [[0] * columns for _ in range(height)]
        for x, y in g.ink:
            row = ascent - 1 - y
            if 0 <= row < height and 0 <= x < width:
                rows[row][x // 8] |= 128 >> x % 8
        for column in range(columns):
            data += bytes(row[column] for row in rows)
    head = bytearray(118)
    head[0:6] = pack('<HI', 0x200, start + len(data))
    title = b'Adobe X11 Helvetica 12, see assets/pdl/LICENSES'
    head[6:6 + len(title)] = title
    head[88] = height
    head[95:98] = bytes((32, 255, 96))
    return bytes(head + table + data)


# Ascent, descent and external leading at 11, 13, 15, 16, 19, 24 and 32 pixels,
# by family and style. Write files store page breaks measured in these line
# heights, so the numbers stay what they were or old documents repaginate.
LINES = """
11/3/0 13/3/0 14/3/0 15/3/1 18/4/1 21/6/1 29/7/1
11/3/0 13/3/0 14/4/0 15/4/1 18/4/1 23/6/1 30/7/1
10/2/0 12/3/0 14/3/0 14/3/1 17/4/1 22/5/1 29/7/1
10/2/0 12/3/0 14/3/0 14/3/1 17/4/1 22/5/1 29/7/1
11/3/0 12/3/1 13/4/1 15/4/1 16/5/1 21/6/1 28/8/1
11/3/0 12/3/1 13/4/1 15/4/1 16/5/1 21/6/1 28/8/1
10/2/0 12/3/1 13/3/1 14/3/1 17/4/1 21/5/1 29/7/1
10/2/0 12/3/1 13/3/1 14/3/1 17/4/1 21/5/1 29/7/1
11/3/0 12/4/0 13/4/0 14/4/0 16/5/0 20/7/0 27/9/0
11/3/0 12/4/0 13/4/0 14/4/0 16/5/0 20/7/0 27/9/0
9/3/0 11/4/0 12/5/0 13/5/0 16/6/0 20/7/0 27/10/0
9/3/0 11/4/0 12/5/0 13/5/0 16/6/0 20/7/0 27/10/0
"""


def document(folder):
    """Every face, style and size Write can draw without scaling."""
    lines = iter(LINES.split())
    offsets, glyphs, metrics = [], bytearray(), bytearray()
    for family in ('Sans', 'Serif', 'Mono'):
        for style in ('Regular', 'Bold', 'Italic', 'BoldItalic'):
            path = folder / f'Liberation{family}-{style}.ttf'
            for em in (11, 13, 15, 16, 19, 24, 32):
                metrics += bytes(map(int, next(lines).split('/')))
                found = outline(path, em, ANSI)
                default = redaction(max(5, em // 2), em // 3)
                for code in range(32, 256):
                    g = found.get(code, default)
                    offsets.append(len(glyphs))
                    if not g.ink:
                        glyphs += pack('<BbbBB', g.advance, 0, 0, 0, 0)
                        continue
                    xs, ys = [x for x, _ in g.ink], [y for _, y in g.ink]
                    left, top = min(xs), max(ys)
                    w, h = max(xs) - left + 1, top - min(ys) + 1
                    glyphs += pack('<BbbBB', g.advance, left, top + 1, w, h)
                    stride = (w + 7) // 8
                    rows = [0] * h
                    for x, y in g.ink:
                        rows[top - y] |= 1 << (stride * 8 - 1 - x + left)
                    for row in rows:
                        glyphs += row.to_bytes(stride, 'big')
    return pack(f'<{len(offsets)}I', *offsets) + glyphs + metrics


def main(root):
    def find(name, under=''):
        return next(p for p in sorted(root.rglob(name)) if under in str(p))
    for d in ('fonts', 'write', 'prompt', 'clock'):
        (PACK / d).mkdir(exist_ok=True)

    def x11(name, dpi):
        return bdf(find(f'{name}.bdf', f'{dpi}dpi'))

    regular = x11('helvR12', 75)
    # System is Helvetica 12 struck twice, one pixel apart, which is how a
    # VGA driver made bold. It lands within two percent of the usual width.
    strike('system', regular, 16, 13, 0, 2, bold=True)
    strike('normal', x11('helvR08', 100), 13, 11, 0, 2)
    strike('normal-bold', x11('helvR08', 100), 13, 11, 0, 2, bold=True)
    strike('sans10', regular, 16, 13, 0, 2)
    strike('serif', x11('timR08', 100), 13, 11, 0, 2)
    strike('serif10', x11('timR12', 75), 16, 13, 0, 2)
    strike('serif12', x11('timR12', 100), 19, 15, 0, 2)
    strike('courier-vga', x11('courR12', 75), 13, 11, 0, 2, fixed=8)
    strike('courier-vga10', x11('courR10', 100), 16, 13, 0, 2, fixed=9)
    strike('courier-vga12', x11('courR14', 100), 20, 16, 0, 2, fixed=12)
    strike('fixed', bdf(find('ter-u14b.bdf')), 15, 12, 0, 2, fixed=8)
    symbol = x11('symb08', 100)
    strike('symbol-vga', symbol, 13, 11, 0, 2)
    strike('symbol', symbol, 13, 11, 2, 2)
    liberation = find('LiberationSans-Regular.ttf').parent
    for name, face, em, *cell in (
            ('arial', 'Sans-Regular', 11, 14, 11, 1, 2), ('arialb', 'Sans-Bold', 11, 14, 11, 1, 2),
            ('arial13', 'Sans-Regular', 13, 16, 13, 1, 2), ('arial13b', 'Sans-Bold', 13, 16, 13, 1, 2),
            ('arial15b', 'Sans-Bold', 15, 18, 14, 1, 4), ('arial16b', 'Sans-Bold', 16, 19, 15, 1, 4),
            ('arial19', 'Sans-Regular', 19, 22, 18, 1, 4), ('arial20', 'Sans-Regular', 20, 23, 19, 1, 4),
            ('arial21', 'Sans-Regular', 21, 24, 19, 1, 4), ('arial27', 'Sans-Regular', 27, 32, 26, 1, 4),
            ('arial28', 'Sans-Regular', 28, 32, 26, 1, 4), ('courier', 'Mono-Regular', 11, 14, 11, 1, 2),
            ('cour18', 'Mono-Regular', 18, 20, 15, 1, 2), ('cour25', 'Mono-Regular', 25, 29, 22, 1, 4),
            ('times', 'Serif-Regular', 11, 14, 11, 1, 2), ('times13', 'Serif-Regular', 13, 15, 12, 1, 2),
            ('times15', 'Serif-Regular', 15, 17, 13, 1, 2), ('times21', 'Serif-Regular', 21, 23, 18, 2, 4),
            ('times29', 'Serif-Regular', 29, 33, 26, 2, 4), ('times15i', 'Serif-Italic', 15, 16, 13, 2, 4)):
        strike(name, outline(liberation / f'Liberation{face}.ttf', em, ANSI), *cell)
    ornaments = (MAPS / 'wingdings.txt').read_text()
    chars = {32 + i: c for i, c in enumerate(ornaments) if c != '\ufffd'}
    dingbats = {}
    for face in ('NotoSansSymbols-Regular.ttf', 'NotoSansSymbols2-Regular.ttf', 'DejaVuSans.ttf'):
        dingbats |= outline(find(face), 12, chars)
    REPORT.append(('ornaments missing', len(chars) - len(dingbats)))
    for g in dingbats.values():
        g.advance = max(g.advance, 5)
    strike('wingding', dingbats, 14, 11, 1, 4)
    (PACK / 'fonts/HELVE12.FNT').write_bytes(fnt(x11('helvR12', 100), 20, 16))
    (PACK / 'write/strikes.bin').write_bytes(document(liberation))
    console(find('8x13.bdf'), find('ter-u14n.bdf'))
    for name, face in (('arial', 'Sans'), ('courier-new', 'Mono'), ('times', 'Serif')):
        font = TTFont(liberation / f'Liberation{face}-Regular.ttf')
        options = subset.Options(hinting=False, layout_features=[], name_IDs=[0, 1, 2, 13, 14], notdef_outline=True)
        cut = subset.Subsetter(options)
        cut.populate(text=' /0123456789:AMP')
        cut.subset(font)
        # The OFL reserves the upstream name for unmodified fonts.
        title = f'PDL Clock {face}'
        for record in font['name'].names:
            if record.nameID in (1, 2):
                record.string = title if record.nameID == 1 else 'Regular'
        font['name'].setName(title, 4, 3, 1, 0x409)
        font['name'].setName(title.replace(' ', ''), 6, 3, 1, 0x409)
        font.save(PACK / f'clock/{name}-clock.ttf')
    for line in REPORT:
        print(*line)


def console(upright, terminus):
    """Code page 437 in 8 by 12 cells for the prompt."""
    base, extra = bdf(upright), bdf(terminus)
    low = '\0☺☻♥♦♣♠•◘○◙♂♀♪♫☼►◄↕‼¶§▬↨↑↓→←∟↔▲▼'
    text = low + bytes(range(32, 127)).decode() + '⌂' + bytes(range(128, 256)).decode('cp437')
    out = bytearray()
    for ch in text:
        g = base.get(ord(ch)) or extra.get(ord(ch)) or Glyph(8)
        rows = [0] * 12
        for x, y in g.ink:
            row = 9 - y
            # Line drawing has to reach the edges of the shorter cell.
            if 0 <= x < 8 and 0 <= row < 12:
                rows[row] |= 128 >> x
        out += bytes(rows)
    assert len(out) == 3072
    (PACK / 'prompt/ega12.bin').write_bytes(out)


if __name__ == '__main__':
    main(Path(sys.argv[1]))
