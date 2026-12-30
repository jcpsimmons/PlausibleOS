"""Contact sheets at 1x and 4x on the light and dark desktops."""
import sys
from pathlib import Path
from pixels import INK, png

LIGHT, DARK = (255, 255, 255), (20, 28, 35)


class Page:
    def __init__(self, w, h, fill):
        self.w, self.h = w, h
        self.data = bytearray(bytes(fill) * (w * h))

    def rect(self, x, y, w, h, rgb):
        for j in range(y, min(y + h, self.h)):
            self.data[(j * self.w + x) * 3:(j * self.w + min(x + w, self.w)) * 3] = bytes(rgb) * (min(x + w, self.w) - x)

    def art(self, x, y, art, zoom=1):
        for j, row in enumerate(art.px):
            for i, c in enumerate(row):
                if c in INK:
                    self.rect(x + i * zoom, y + j * zoom, zoom, zoom, INK[c])

    def save(self, path):
        Path(path).write_bytes(png(self.data, self.w, self.h))


def icons(arts, path, across=8):
    """Each picture at 4x with its 1x versions on paper and on ink."""
    cw, ch, pad = 144, 184, 8
    rows = (len(arts) + across - 1) // across
    page = Page(across * cw + pad, rows * ch + pad, (195, 199, 203))
    for n, art in enumerate(arts):
        x, y = pad + n % across * cw, pad + n // across * ch
        page.rect(x, y, 136, 136, LIGHT)
        page.art(x + 4, y + 4, art, 4)
        page.rect(x, y + 136, 68, 40, LIGHT)
        page.rect(x + 68, y + 136, 68, 40, DARK)
        page.art(x + 18, y + 140, art)
        page.art(x + 86, y + 140, art)
    page.save(path)


def parts(path):
    """Window glyphs, toolbars and cursors."""
    import parts as p
    from pixels import Art
    page = Page(1180, 760, (195, 199, 203))
    page.art(8, 8, p.SHEET, 4)
    page.art(8, 200, p.DIALOG, 4)
    page.art(8, 272, p.BUTTONS, 2)
    page.art(8, 312, p.MARKS, 4)
    page.art(856, 8, p.TOOLBOX.crop(0, 0, 58, 217), 2)
    page.art(980, 8, p.TOOLBOX.crop(0, 217, 58, 62), 2)
    page.art(1110, 8, p.ARROW, 4)
    x = 8
    for down in (0, 1):
        for draw in (p.minimize, p.maximize, p.restore):
            a = p.button(down)
            draw(a, down)
            page.art(x, 370, a, 4)
            x += 84
    from struct import unpack_from
    x = 264
    for g in p.GLYPHS:
        page.art(x, 310, g, 2)
        x += g.w * 2 + 6
    names = {'k': 'k', 'w': 'w', 'x': 'M'}
    for n, (a, hot) in enumerate(p.CURSORS.values()):
        x, y = 8 + n % 6 * 192, 460 + n // 6 * 148
        page.rect(x, y, 136, 136, (128, 192, 192))
        b = Art()
        b.stamp(0, 0, [''.join(names.get(c, ' ') for c in r) for r in a.px])
        page.art(x + 4, y + 4, b, 4)
        page.art(x + 144, y + 4, b)
    page.save(path)


def walls(path):
    """Wallpaper tiled at 1x, 220 by 160 each."""
    import parts as p
    page = Page(4 * 228 + 8, 3 * 168 + 8, (195, 199, 203))
    for n, a in enumerate(p.WALLS.values()):
        ox, oy = 8 + n % 4 * 228, 8 + n // 4 * 168
        for y in range(160):
            for x in range(220):
                page.rect(ox + x, oy + y, 1, 1, INK[a.px[y % a.h][x % a.w]])
    page.save(path)


if __name__ == '__main__':
    from icons import ICONS
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    icons(list(ICONS.values()), out / 'icons.png')
    parts(out / 'parts.png')
    walls(out / 'wallpaper.png')
