"""Pixel tools for the PDL asset pack. Standard library only.

A picture is a grid of one-letter VGA colors. Everything is placed on whole
pixels, there is no scaling and no antialiasing, and each writer emits the
file layout the 1992 resource compiler used, because the app reads several
of these files in place.
"""
import math
import struct

INK = {
    'k': (0, 0, 0), 'r': (128, 0, 0), 'e': (0, 128, 0), 'y': (128, 128, 0),
    'b': (0, 0, 128), 'm': (128, 0, 128), 'c': (0, 128, 128), 'g': (192, 192, 192),
    'K': (128, 128, 128), 'R': (255, 0, 0), 'E': (0, 255, 0), 'Y': (255, 255, 0),
    'B': (0, 0, 255), 'M': (255, 0, 255), 'C': (0, 255, 255), 'w': (255, 255, 255),
}
ORDER = 'kreybmcKgREYBMCw'
CLEAR = '.'
# An 8 by 8 clustered-dot screen, the pattern in the Janus mark.
SCREEN = [
    [24, 10, 12, 26, 35, 47, 49, 37], [8, 0, 2, 14, 45, 59, 61, 51],
    [22, 6, 4, 16, 43, 57, 63, 53], [30, 20, 18, 28, 33, 41, 55, 39],
    [34, 46, 48, 36, 25, 11, 13, 27], [44, 58, 60, 50, 9, 1, 3, 15],
    [42, 56, 62, 52, 23, 7, 5, 17], [32, 40, 54, 38, 31, 21, 19, 29],
]

# A tighter 4 by 4 screen for shading inside a 32-pixel icon.
FINE = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]]


class Art:
    def __init__(self, w=32, h=32, fill=CLEAR):
        self.w, self.h = w, h
        self.px = [[fill] * w for _ in range(h)]

    def dot(self, x, y, c):
        if 0 <= x < self.w and 0 <= y < self.h and c is not None:
            self.px[y][x] = c

    def get(self, x, y):
        return self.px[y][x] if 0 <= x < self.w and 0 <= y < self.h else CLEAR

    def rect(self, x, y, w, h, c):
        for j in range(y, y + h):
            for i in range(x, x + w):
                self.dot(i, j, c)

    def frame(self, x, y, w, h, c):
        self.rect(x, y, w, 1, c)
        self.rect(x, y + h - 1, w, 1, c)
        self.rect(x, y, 1, h, c)
        self.rect(x + w - 1, y, 1, h, c)

    def box(self, x, y, w, h, fill, edge='k'):
        self.rect(x, y, w, h, fill)
        self.frame(x, y, w, h, edge)

    def line(self, x0, y0, x1, y1, c, wide=1):
        n = max(abs(x1 - x0), abs(y1 - y0), 1)
        for i in range(n + 1):
            x = math.floor(x0 + (x1 - x0) * i / n + .5)
            y = math.floor(y0 + (y1 - y0) * i / n + .5)
            self.rect(x, y, wide, wide, c)

    def disc(self, cx, cy, r, c):
        """Center may sit on a half pixel."""
        for y in range(self.h):
            for x in range(self.w):
                if (x - cx) ** 2 + (y - cy) ** 2 <= r * r:
                    self.dot(x, y, c)

    def poly(self, points, c):
        for y in range(self.h):
            cross = []
            for (x0, y0), (x1, y1) in zip(points, points[1:] + points[:1]):
                if (y0 <= y + .5) != (y1 <= y + .5):
                    cross.append(x0 + (y + .5 - y0) * (x1 - x0) / (y1 - y0))
            cross.sort()
            for a, b in zip(cross[::2], cross[1::2]):
                for x in range(math.ceil(a - .5), math.ceil(b - .5)):
                    self.dot(x, y, c)

    def outline(self, c='k'):
        edge = [(x, y) for y in range(self.h) for x in range(self.w)
                if self.px[y][x] == CLEAR and any(
                    self.get(x + i, y + j) != CLEAR
                    for i, j in ((1, 0), (-1, 0), (0, 1), (0, -1)))]
        for x, y in edge:
            self.dot(x, y, c)

    def stamp(self, x, y, rows, **colors):
        """Hand-placed pixels. A space leaves the picture alone."""
        for j, row in enumerate(rows):
            for i, ch in enumerate(row):
                if ch != ' ':
                    self.dot(x + i, y + j, colors.get(ch, ch))

    def tone(self, x, y, w, h, c, level, coarse=False):
        """Halftone a rectangle. level is a number or level(x, y), 0 to 1."""
        for j in range(y, y + h):
            for i in range(x, x + w):
                v = level(i, j) if callable(level) else level
                cut = (SCREEN[j % 8][i % 8] + .5) / 64 if coarse else (FINE[j % 4][i % 4] + .5) / 16
                if cut < v:
                    self.dot(i, j, c)

    def swap(self, a, b, x=0, y=0, w=999, h=999):
        for j in range(max(y, 0), min(y + h, self.h)):
            for i in range(max(x, 0), min(x + w, self.w)):
                if self.px[j][i] == a:
                    self.px[j][i] = b

    def paste(self, x, y, art):
        self.stamp(x, y, [''.join(r).replace(CLEAR, ' ') for r in art.px])

    def crop(self, x, y, w, h):
        out = Art(w, h)
        for j in range(h):
            for i in range(w):
                out.px[j][i] = self.get(x + i, y + j)
        return out


def _rows(art, bits, value):
    """Bottom-up packed DIB rows, padded to four bytes."""
    out = bytearray()
    for row in reversed(art.px):
        acc = n = 0
        line = bytearray()
        for ch in row:
            acc = acc << bits | value(ch)
            n += bits
            if n == 8:
                line.append(acc)
                acc = n = 0
        if n:
            line.append(acc << (8 - n))
        line += bytes(-len(line) % 4)
        out += line
    return bytes(out)


def _palette(size):
    return b''.join(bytes(reversed(INK[c])) + b'\0' * (size - 3) for c in ORDER)


def bmp(art, core=False):
    """Sixteen-color bitmap. core selects the 12-byte OS/2 header."""
    data = _rows(art, 4, ORDER.index)
    if core:
        head = struct.pack('<IHHHH', 12, art.w, art.h, 1, 4) + _palette(3)
    else:
        head = struct.pack('<IiiHHIIiiII', 40, art.w, art.h, 1, 4, 0, len(data), 0, 0, 16, 0) + _palette(4)
    start = 14 + len(head)
    return b'BM' + struct.pack('<IHHI', start + len(data), 0, 0, start) + head + data


def mono(art, core=False):
    """One-bit bitmap. Black is 0 and anything else is 1."""
    data = _rows(art, 1, lambda ch: int(ch != 'k'))
    if core:
        head = struct.pack('<IHHHH', 12, art.w, art.h, 1, 1) + b'\0\0\0\xff\xff\xff'
    else:
        head = struct.pack('<IiiHHIIiiII', 40, art.w, art.h, 1, 1, 0, len(data), 0, 0, 2, 0) + b'\0\0\0\0\xff\xff\xff\0'
    start = 14 + len(head)
    return b'BM' + struct.pack('<IHHI', start + len(data), 0, 0, start) + head + data


def ico(art):
    assert (art.w, art.h) == (32, 32)
    color = _rows(art, 4, lambda ch: 0 if ch == CLEAR else ORDER.index(ch))
    mask = _rows(art, 1, lambda ch: int(ch == CLEAR))
    image = struct.pack('<IiiHHIIiiII', 40, 32, 64, 1, 4, 0, len(color) + len(mask), 0, 0, 0, 0) + _palette(4) + color + mask
    return struct.pack('<HHHBBBBHHII', 0, 1, 1, 32, 32, 16, 0, 1, 4, len(image), 22) + image


def cur(art, hot):
    """Cursor letters: k black, w white, x inverts, dot is clear."""
    flip = _rows(art, 1, lambda ch: int(ch in 'wx'))
    keep = _rows(art, 1, lambda ch: int(ch in '.x'))
    image = struct.pack('<IiiHHIIiiII', 40, 32, 64, 1, 1, 0, 256, 0, 0, 0, 0) + b'\0\0\0\0\xff\xff\xff\0' + flip + keep
    return struct.pack('<HHHBBBBHHII', 0, 2, 1, 32, 32, 2, 0, *hot, len(image), 22) + image


def png(pixels, w, h):
    """RGB bytes to a PNG, for contact sheets."""
    import zlib
    raw = b''.join(b'\0' + bytes(pixels[y * w * 3:(y + 1) * w * 3]) for y in range(h))
    def chunk(tag, data):
        return struct.pack('>I', len(data)) + tag + data + struct.pack('>I', zlib.crc32(tag + data))
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw, 9)) + chunk(b'IEND', b'')
