"""Window glyphs, toolbars, cursors, wallpapers and the text tables."""
import random
import struct
from pixels import Art, SCREEN, bmp, cur, mono

FILES = {}


def put(path, data):
    FILES[path] = data


# Window buttons. Minimize is a bar at the floor, maximize is an empty
# frame, restore is one frame behind another.

def button(down):
    a = Art(19, 18, 'g')
    a.rect(0, 0, 1, 18, 'k')
    if down:
        a.rect(1, 0, 18, 1, 'K')
        a.rect(1, 0, 1, 18, 'K')
    else:
        a.rect(1, 0, 18, 1, 'w')
        a.rect(1, 0, 1, 17, 'w')
        a.rect(1, 17, 18, 1, 'K')
        a.rect(2, 16, 17, 1, 'K')
        a.rect(18, 0, 1, 18, 'K')
        a.rect(17, 1, 1, 17, 'K')
    return a


def minimize(a, d):
    a.rect(6 + d, 11 + d, 8, 3, 'k')


def maximize(a, d):
    a.rect(5 + d, 4 + d, 10, 2, 'k')
    a.frame(5 + d, 4 + d, 10, 10, 'k')


def restore(a, d):
    a.rect(7 + d, 3 + d, 8, 2, 'k')
    a.frame(7 + d, 3 + d, 8, 7, 'k')
    a.rect(4 + d, 7 + d, 8, 7, 'g')
    a.rect(4 + d, 7 + d, 8, 2, 'k')
    a.frame(4 + d, 7 + d, 8, 7, 'k')


for name, sign in (('MIN', minimize), ('MAX', maximize), ('RESTORE', restore)):
    for down in (0, 1):
        a = button(down)
        sign(a, down)
        put(f'vga/{name}{"D" if down else ""}.BMP', bmp(a, core=not down))

# The system menu is a redaction bar, a short one on group windows.
a = Art(36, 18, 'g')
a.rect(3, 6, 12, 5, 'k')
a.rect(4, 11, 12, 1, 'K')
a.rect(23, 7, 8, 4, 'k')
a.rect(24, 11, 8, 1, 'K')
put('vga/SYSMENU.BMP', bmp(a, core=True))

a = Art(7, 9, 'w')
a.stamp(0, 0, ['       ', 'kkkkkkk', 'kkkkkkk', ' kkkkk ', ' kkkkk ', '  kkk  ', '  kkk  ', '   k   ', '       '])
put('control/COMBO.BMP', mono(a))

# File Manager and the file dialogs


def folder(back, sign=None, opened=False):
    a = Art(16, 16)
    if opened:
        a.rect(1, 3, 6, 2, 'y')
        a.rect(1, 4, 12, 9, 'y')
        a.rect(3, 2, 8, 6, 'w')
        a.rect(5, 4, 4, 1, 'k')
        a.poly([(3, 7), (15, 7), (13, 14), (1, 14)], back)
    else:
        a.rect(1, 3, 6, 3, back)
        a.rect(1, 5, 13, 9, back)
        a.rect(1, 6, 13, 1, 'w')
    a.outline()
    if opened:
        a.line(3, 7, 14, 7, 'k')
    if sign:
        a.stamp(5, 9, sign)
    return a


PLUS = ['  k  ', '  k  ', 'kkkkk', '  k  ', '  k  ']
MINUS = ['     ', '     ', 'kkkkk', '     ', '     ']
SHARE = [' kk  ', ' kk  ', 'kkkkk', 'k   k', 'k   k']


def page(rows=()):
    a = Art(16, 16)
    a.poly([(2, 1), (10, 1), (13, 4), (13, 15), (2, 15)], 'w')
    a.outline()
    a.stamp(9, 1, ['kg  ', 'kkk '])
    for y, x, w, c in rows:
        a.rect(x, y, w, 1 + (c == 'k'), c)
    return a


program = Art(16, 16)
program.box(0, 2, 16, 13, 'w')
program.rect(1, 3, 14, 3, 'c')
program.rect(1, 6, 14, 1, 'k')
program.rect(3, 9, 6, 1, 'K')
program.rect(3, 11, 9, 2, 'k')
up = Art(16, 16)
up.stamp(1, 2, ['   c   ', '  ccc  ', ' ccccc ', 'ccccccc', '  ccc  ', '  ccc  ', '  cccccccccc', '  cccccccccc', '            '])
up.outline()
system = page()
system.rect(5, 5, 5, 6, 'R')
system.rect(5, 12, 5, 2, 'R')
TILES = [
    program, page([(4, 4, 5, 'b'), (6, 4, 8, 'b'), (8, 4, 7, 'k'), (11, 4, 8, 'b'), (13, 4, 5, 'b')]), page(), system, up,
    folder('Y'), folder('Y', PLUS), folder('Y', opened=True), folder('Y', PLUS, True), folder('Y', MINUS, True),
    folder('Y', MINUS), folder('Y', SHARE), folder('Y', SHARE, True),
]


def drive(kind, w=27, h=14):
    a = Art(w, h, 'g')
    a.frame(0, 0, w, h, 'k')
    a.rect(1, 1, w - 2, 1, 'w')
    a.rect(1, 1, 1, h - 2, 'w')
    a.rect(1, h - 2, w - 2, 1, 'K')
    a.rect(w - 2, 1, 1, h - 2, 'K')
    m, y = w // 2, h // 2
    if kind == 'cd':
        a.disc(m, y, h / 2 - 3, 'k')
        a.disc(m, y, h / 2 - 4, 'w')
        a.dot(m, y, 'k')
        a.rect(w - 5, h - 4, 2, 1, 'R')
    elif kind == 'floppy':
        a.rect(3, y - 1, w - 6, 2, 'k')
        a.rect(m - 2, y - 2, 5, 4, 'k')
        a.rect(w - 6, h - 4, 3, 1, 'E')
    elif kind == 'hard':
        for i in range(h // 3 - 1):
            a.rect(3, 3 + i * 3, w - 9, 2, 'k')
        a.rect(w - 5, 3, 2, 2, 'R')
    elif kind == 'ram':
        a.rect(m - 6, y - 2, 12, 4, 'k')
        for x in range(m - 6, m + 6, 2):
            a.dot(x, y - 3, 'k')
            a.dot(x, y + 2, 'k')
    else:
        ink = 'K' if kind == 'gone' else 'k'
        a.rect(3, y, w - 6, 1, ink)
        for x in (4, m - 1, w - 7):
            a.rect(x, y - 2 if x == m - 1 else y + 1, 3, 2, ink)
    return a


a = Art(208, 46, 'M')
a.rect(0, 0, 208, 16, 'B')
for i, t in enumerate(TILES):
    a.paste(i * 16, 0, t)
    a.paste(i * 16, 16, t)
for i, kind in enumerate(('cd', 'floppy', 'hard', 'ram', 'net', 'gone')):
    a.paste(i * 27, 32, drive(kind))
put('icons/bitmap.bmp', bmp(a))
SHEET = a

a = Art(128, 16, 'B')
current = folder('Y', opened=True)
current.tone(0, 8, 16, 6, 'y', lambda x, y: .5 if current.get(x, y) == 'Y' else 0)
for i, t in enumerate((folder('Y', opened=True), current, folder('Y'))):
    a.paste(i * 16, 0, t)
for i, kind in enumerate(('floppy', 'hard', 'cd', 'net', 'ram')):
    a.paste(48 + i * 16, 3, drive(kind, 16, 10))
put('commdlg/FILEBMPS.BMP', bmp(a))
DIALOG = a

# Outline and device font marks: a letter on a grid, a letter on paper
a = Art(40, 24, 'B')
a.rect(0, 12, 40, 12, 'M')
for y in (0, 12):
    for x in range(2, 17, 3):
        for j in range(1, 12, 3):
            a.dot(x, y + j, 'K')
    a.stamp(5, y + 1, ['    kk    ', '    kk    ', '   kkkk   ', '   k  k   ', '  kk  kk  ', '  kkkkkk  ', ' kk    kk ', ' kk    kk ', 'kkkk  kkkk'])
    a.box(24, y, 12, 9, 'w')
    a.rect(26, y + 2, 8, 1, 'k')
    a.rect(26, y + 4, 5, 2, 'k')
    a.box(21, y + 7, 18, 5, 'K')
    a.rect(35, y + 9, 2, 1, 'R')
put('write/FONT.BMP', bmp(a))

# Write ruler: tabs, line spacing, alignment


def lines(rows):
    out = Art(22, 15, 'w')
    for y, x, w in rows:
        out.rect(x, y, w, 1, 'k')
    return out


tab = Art(22, 15, 'w')
tab.stamp(6, 3, ['k         ', 'k      k  ', 'k      kk ', 'kkkkkkkkkk', 'k      kk ', 'k      k  ', 'k         ', '          '])
point = Art(22, 15, 'w')
point.stamp(6, 3, ['  k       ', '  kk      ', 'kkkkk     ', '  kk      ', '  k       ', '          ', '       kk ', '       kk '])
RULER = [
    tab, point,
    lines([(5, 5, 12), (7, 5, 12), (9, 5, 12)]), lines([(4, 5, 12), (7, 5, 12), (10, 5, 12)]), lines([(3, 5, 12), (7, 5, 12), (11, 5, 12)]),
    lines([(3, 4, 14), (5, 4, 8), (7, 4, 12), (9, 4, 7), (11, 4, 11)]),
    lines([(3, 4, 14), (5, 7, 8), (7, 5, 12), (9, 8, 6), (11, 6, 10)]),
    lines([(3, 4, 14), (5, 10, 8), (7, 6, 12), (9, 11, 7), (11, 7, 11)]),
    lines([(3, 4, 14), (5, 4, 14), (7, 4, 14), (9, 4, 14), (11, 4, 14)]),
]
a = Art(396, 15, 'w')
for i, t in enumerate(RULER):
    t.frame(0, 0, 22, 15, 'k')
    for x, y in ((0, 0), (21, 0), (0, 14), (21, 14)):
        t.dot(x, y, 'w')
    a.paste(i * 22, 0, t)
    for y in range(15):
        for x in range(22):
            corner = x in (0, 21) and y in (0, 14)
            edge = x in (0, 21) or y in (0, 14)
            ink = t.get(x, y) == 'k'
            a.dot((i + 9) * 22 + x, y, 'w' if corner or (ink and not edge) else 'k')
put('write/VGABTNS.BMP', mono(a))
BUTTONS = a

a = Art(60, 11, 'w')
a.rect(5, 3, 3, 5, 'k')
a.stamp(12, 0, ['      k', '      kk', '      kkk', '      kkkk', '      kkkkk', '      kkkkkk', '      kkkkk', '      kkkk', '      kkk', '      kk', '      k'])
a.stamp(24, 0, ['      k', '     kk', '    kkk', '   kkkk', '  kkkkk', ' kkkkkk', '  kkkkk', '   kkkk', '    kkk', '     kk', '      k'])
a.stamp(36, 0, ['      k   ', '      k   ', '      kk  ', '      kkk ', '      kkkk', '      kkk ', '      kk  ', '      k   ', '      k   ', '      k   ', '      k   '])
a.stamp(48, 0, ['      k   ', '      k   ', '      kk  ', '      kkk ', '      kkkk', '      kkk ', '      kk  ', '      k   ', '      k     ', '      k  kk ', '      k  kk '])
put('write/VGAMARKS.BMP', mono(a))
MARKS = a

# Paintbrush toolbox. Two columns of nine, 29 by 31 each.
TOOLBOX = Art(58, 279, 'w')


def tool(i):
    def add(draw):
        t = Art(29, 31)
        draw(t)
        TOOLBOX.paste(i % 2 * 29, i // 2 * 31, t)
        return draw
    return add


@tool(0)
def lasso(t):
    pts = [(6, 9), (12, 5), (21, 6), (24, 12), (20, 18), (11, 19), (5, 15), (6, 9)]
    for p, q in zip(pts, pts[1:]):
        t.line(*p, *q, 'k')
    t.tone(7, 8, 15, 10, 'c', lambda x, y: .4)
    t.line(9, 19, 7, 23, 'r', 2)
    t.line(7, 23, 11, 27, 'r', 2)


@tool(1)
def pick(t):
    for x in range(5, 25, 4):
        t.rect(x, 7, 2, 1, 'k')
        t.rect(x, 24, 2, 1, 'k')
    for y in range(7, 25, 4):
        t.rect(5, y, 1, 2, 'k')
        t.rect(24, y, 1, 2, 'k')
    t.tone(9, 11, 12, 10, 'c', .5)


@tool(2)
def spray(t):
    t.box(5, 12, 9, 15, 'C')
    t.rect(6, 16, 7, 6, 'k')
    t.box(7, 8, 5, 5, 'g')
    t.rect(8, 6, 4, 2, 'k')
    for y in range(2, 15):
        for x in range(13, 28):
            if abs(y - 8) < (x - 11) * .5 and SCREEN[y % 8][x % 8] < 30 - x * .5:
                t.dot(x, y, 'm')


@tool(3)
def text(t):
    t.stamp(5, 8, ['     kk     ', '     kk     ', '    kkkk    ', '    k  k    ', '   kk  kk   ', '   kk  kk   ', '  kkkkkkkk  ', '  kk    kk  ', ' kk      kk ', 'kkkk    kkkk'])
    t.rect(20, 6, 1, 15, 'B')
    t.rect(19, 5, 3, 1, 'B')
    t.rect(19, 21, 3, 1, 'B')


def rubber(t, stripes):
    for k, c in enumerate(stripes):
        t.rect(3, 13 + k * 12 // len(stripes), 23, 12 // len(stripes), c)
    t.rect(3, 15, 10, 8, 'w')
    t.poly([(12, 5), (24, 5), (24, 9), (20, 21), (8, 21)], 'w')
    t.poly([(12, 5), (24, 5), (24, 9), (21, 18), (9, 18)], 'M')
    for p in ((12, 5, 24, 5), (12, 5, 8, 20), (24, 5, 24, 10), (24, 10, 20, 21), (8, 21, 20, 21)):
        t.line(*p, 'k')


@tool(4)
def color_eraser(t):
    rubber(t, 'REB')


@tool(5)
def eraser(t):
    rubber(t, 'k')


@tool(6)
def roller(t):
    t.poly([(4, 13), (15, 6), (22, 17), (11, 25)], 'g')
    for p in ((4, 13, 15, 6), (15, 6, 22, 17), (22, 17, 11, 25), (11, 25, 4, 13)):
        t.line(*p, 'k')
    t.line(8, 4, 14, 14, 'K')
    t.poly([(2, 14), (6, 13), (9, 18), (6, 28), (2, 28)], 'c')
    t.line(4, 13, 13, 8, 'c', 2)


@tool(7)
def brush(t):
    t.poly([(20, 3), (25, 7), (15, 18), (11, 14)], 'y')
    t.poly([(11, 14), (15, 18), (13, 20), (9, 16)], 'g')
    t.poly([(9, 16), (13, 20), (9, 25), (4, 26), (5, 21)], 'k')
    t.line(4, 27, 20, 27, 'c', 2)
    for p in ((20, 3, 9, 15), (20, 3, 25, 7), (25, 7, 13, 20)):
        t.line(*p, 'k')


@tool(8)
def curve(t):
    for x in range(5, 24):
        import math
        y0, y1 = (int(15.5 - 9 * math.sin((v - 5) * math.pi / 9)) for v in (x, x + 1))
        t.line(x, y0, x + 1, y1, 'k', 2)


@tool(9)
def line(t):
    t.line(5, 25, 22, 6, 'k', 2)
    t.box(3, 23, 5, 5, 'w')
    t.box(21, 4, 5, 5, 'w')


def shape(i, draw):
    for filled in (0, 1):
        t = Art(29, 31)
        draw(t, 'k')
        inner = Art(29, 31)
        for y in range(31):
            for x in range(29):
                if t.get(x, y) == 'k' and all(t.get(x + a, y + b) == 'k' for a in (-2, -1, 0, 1, 2) for b in (-2, -1, 0, 1, 2) if abs(a) + abs(b) < 3):
                    inner.dot(x, y, 'w')
        if filled:
            inner.swap('w', 'g')
            inner.tone(0, 0, 29, 31, 'c', lambda x, y: .5 if inner.get(x, y) == 'g' else 0)
            inner.swap('g', 'c')
        t.paste(0, 0, inner)
        TOOLBOX.paste(filled * 29, i * 31, t)


def rounded(t, c):
    t.rect(5, 9, 19, 13, c)
    t.rect(8, 6, 13, 19, c)
    for x in (8.5, 19.5):
        for y in (9.5, 20.5):
            t.disc(x, y, 3.6, c)


shape(5, lambda t, c: t.rect(5, 7, 19, 17, c))
shape(6, rounded)
shape(7, lambda t, c: t.disc(14, 15, 10.2, c))
shape(8, lambda t, c: t.poly([(5, 25), (4, 10), (13, 15), (18, 5), (25, 14), (21, 26)], c))
TOOLBOX.rect(57, 0, 1, 279, 'k')
put('paint/ctools.bmp', bmp(TOOLBOX))

a = Art(12, 13, 'w')
a.poly([(2, 1), (11, 6.5), (2, 12)], 'R')
a.line(2, 1, 2, 11, 'k')
a.line(2, 1, 10, 6, 'k')
a.line(2, 11, 10, 6, 'k')
put('paint/arrow.bmp', bmp(a))
ARROW = a


def glyph(path, w, h, draw, core=False):
    a = Art(w, h, 'w')
    draw(a)
    put(path, mono(a, core))
    GLYPHS.append(a)


GLYPHS = []


def wedge(a, x, w, h, flip=False):
    m = a.h // 2
    for i in range(w):
        r = (h // 2) * (w - i) // w
        a.rect(x + (w - 1 - i if flip else i), m - r, 1, 2 * r + 1, 'k')


glyph('media/PLAY.DIB', 22, 17, lambda a: wedge(a, 5, 12, 13))
glyph('media/PAUSE.DIB', 16, 17, lambda a: (a.rect(3, 3, 4, 11, 'k'), a.rect(9, 3, 4, 11, 'k')))
glyph('media/STOP.DIB', 18, 15, lambda a: a.rect(4, 2, 10, 10, 'k'))
glyph('media/EJECT.DIB', 22, 17, lambda a: (a.poly([(11, 2), (19, 10), (3, 10)], 'k'), a.rect(3, 12, 16, 3, 'k')))
glyph('media/SDRECPLY.BMP', 25, 13, lambda a: wedge(a, 8, 10, 11))
glyph('media/SDRECST.BMP', 25, 13, lambda a: a.rect(8, 2, 9, 9, 'k'))
glyph('media/SDRECFOR.BMP', 25, 13, lambda a: (wedge(a, 4, 8, 11), wedge(a, 12, 8, 11), a.rect(20, 1, 2, 11, 'k')))
glyph('media/SDRECREW.BMP', 25, 13, lambda a: (wedge(a, 5, 8, 11, True), wedge(a, 13, 8, 11, True), a.rect(3, 1, 2, 11, 'k')))
glyph('media/SDRECMIC.BMP', 17, 17, lambda a: a.disc(8, 8, 5.7, 'k'))


def bell(a):
    a.stamp(0, 1, ['k   kkkkkkk   k ', ' k k       k k  ', '  k    k    k   ', ' k     k     k  ', ' k     k     k  ', ' k     kkkk  k  ',
                   ' k           k  ', ' k           k  ', '  k         k   ', '   k       k    ', '    kkkkkkk     ', '   kk     kk    '])


glyph('calendar/alarm.bmp', 16, 16, bell, True)
glyph('print/VGAPRTR.BMP', 12, 12, lambda a: a.stamp(0, 0, [
    ' kkkkkkkkk  ', ' k       k  ', ' k kkkkk k  ', '  k       k ', '  k kkkk  k ', ' k       k  ',
    ' k kkkkk k  ', '  k       k ', '  k kkk   k ', ' k       k  ', ' kkkkkkkkk  ', '            ']), True)
glyph('print/VGAHAND.BMP', 12, 12, lambda a: (a.disc(5.5, 5.5, 5.6, 'k'), a.rect(3, 3, 2, 6, 'w'), a.rect(7, 3, 2, 6, 'w')), True)

# Pointers. The arrow has a light face and a dark one.
CURSORS = {}


def pointer(name, hot, x, y, rows):
    a = Art()
    a.stamp(x, y, rows)
    CURSORS[name] = (a, hot)
    put(f'cursors/{name}.CUR', cur(a, hot))


def around(a):
    a.outline('w')
    return a


pointer('NORMAL', (0, 0), 0, 0, [
    'k', 'kk', 'kwk', 'kwkk', 'kwwkk', 'kwwkkk', 'kwwwkkk', 'kwwwkkkk', 'kwwwwkkkk', 'kwwwwkkkkk', 'kwwwwwkkkkk',
    'kwwwwwkkkkkk', 'kwwwwkkk', 'kwwkkkkk', 'kwk kwkkk', 'kk  kwkkk', 'k    kwkkk', '     kwkkk', '      kkk'])
pointer('IBEAM', (15, 16), 12, 8, ['xx   xx', '  x x  '] + ['   x   '] * 6 + ['  xxx  '] + ['   x   '] * 5 + ['  x x  ', 'xx   xx'])
cross = Art()
for d in range(-11, 12):
    if abs(d) > 2:
        cross.dot(15 + d, 16, 'x')
        cross.dot(15, 16 + d, 'x')
cross.dot(15, 16, 'x')
CURSORS['CROSS'] = (cross, (15, 16))
# Waiting is a page being blacked out from the top.
wait = Art()
wait.box(7, 3, 18, 26, 'w')
for i, w in enumerate((14, 14, 14, 9, 0, 0)):
    y = 6 + i * 4
    wait.rect(9, y, w, 3, 'k')
    if w < 14:
        for x in range(9 + w + (w > 0), 23, 2):
            wait.dot(x, y + 1, 'k')
CURSORS['WAIT'] = (wait, (16, 16))


def arrows(points):
    a = Art()
    for (x0, y0, x1, y1) in points:
        a.line(x0, y0, x1, y1, 'k', 1)
    return a


def head(a, x, y, dx, dy, n=5):
    """A solid arrowhead with its tip at x, y."""
    for i in range(n):
        if dx and dy:
            for j in range(n - i + 1):
                a.dot(x - dx * i, y - dy * j, 'k')
                a.dot(x - dx * j, y - dy * i, 'k')
        elif dx:
            a.rect(x - dx * i, y - i, 1, 2 * i + 1, 'k')
        else:
            a.rect(x - i, y - dy * i, 2 * i + 1, 1, 'k')


def sizing(name, ends):
    a = Art()
    for x, y, dx, dy in ends:
        a.line(15, 15, x, y, 'k')
        if not (dx and dy):
            a.line(15 + (dy != 0), 15 + (dx != 0), x + (dy != 0) - dx * 3, y + (dx != 0) - dy * 3, 'k')
        head(a, x, y, dx, dy)
    a.rect(14, 14, 3, 3, 'k')
    a.dot(15, 15, 'w')
    CURSORS[name] = (around(a), (15, 15))


sizing('SIZENS', [(15, 4, 0, -1), (15, 26, 0, 1)])
sizing('SIZEWE', [(4, 15, -1, 0), (26, 15, 1, 0)])
sizing('SIZENWSE', [(7, 7, -1, -1), (23, 23, 1, 1)])
sizing('SIZENESW', [(23, 7, 1, -1), (7, 23, -1, 1)])
sizing('SIZEALL', [(15, 3, 0, -1), (15, 27, 0, 1), (3, 15, -1, 0), (27, 15, 1, 0)])
flood = Art()
flood.paste(2, 1, TOOLBOX.crop(0, 93, 29, 30))
for y in range(32):
    for x in range(32):
        c = flood.get(x, y)
        flood.px[y][x] = '.' if c == 'w' else 'k' if c in 'kc' else 'w' if c in 'gK' else c
CURSORS['FLOOD'] = (around(flood), (4, 28))
frame = Art()
for x, y, dx, dy in ((8, 9, 1, 1), (22, 9, -1, 1), (8, 23, 1, -1), (22, 23, -1, -1)):
    for i in range(5):
        frame.dot(x + dx * i, y, 'x')
        if i:
            frame.dot(x, y + dy * i, 'x')
for i in range(-3, 4):
    frame.dot(15 + i, 16, 'x')
    if i:
        frame.dot(15, 16 + i, 'x')
CURSORS['PICK'] = (frame, (15, 16))
hand = Art()
hand.stamp(1, 0, [
    '    kk         ', '   kwwk        ', '   kwwk        ', '   kwwk        ', '   kwwk        ', '   kwwkkk      ', '   kwwkwwkkk   ',
    ' kkkwwkwwkwwkk ', 'kwwkwwkwwkwwkwk', 'kwwkwwwwwwwwkwk', ' kwwwwwwwwwwwwk', ' kwwwwwwwwwwwwk', '  kwwwwwwwwwwwk', '  kwwwwwwwwwwk ',
    '   kwwwwwwwwwk ', '   kwwwwwwwwk  ', '   kkkkkkkkkk  ', '   kkkkkkkkkk  ', '   kwwwwwwwwk  ', '   kkkkkkkkkk  '])
CURSORS['BRHAND'] = (hand, (6, 0))
for name, (a, hot) in CURSORS.items():
    put(f'cursors/{name}.CUR', cur(a, hot))

# Wallpaper. Every tile meets itself at the edges.
WALLS = {}


def wall(name, w, h, fill):
    def add(draw):
        a = Art(w, h, fill)
        draw(a, random.Random(name))
        WALLS[name] = a
        put(f'control/wallpaper/{name}.BMP', bmp(a))
        return draw
    return add


def wrap(a, x, y, w, h, c):
    for j in range(h):
        for i in range(w):
            a.dot((x + i) % a.w, (y + j) % a.h, c)


# Half the width of a two-faced bust, row by row from the crown down.
PROFILE = [
    7, 10, 12, 13, 14, 15, 15, 16, 16, 16, 16, 16, 17, 17, 16, 15, 15, 16, 17, 18, 19, 20, 21, 20, 17, 16,
    16, 18, 18, 16, 18, 18, 16, 15, 16, 17, 17, 16, 14, 11, 8, 7, 7, 7, 8, 10, 13, 17, 20, 22, 23, 23]


@wall('BLINDS', 32, 32, 'k')
def blinds(a, rng):
    for y in range(32):
        a.tone(0, y, 32, 1, 'c', lambda x, y: (y % 16) / 18)
        a.tone(0, y, 32, 1, 'C', lambda x, y: (y % 16 - 11) / 10)


@wall('BARCODE', 96, 64, 'w')
def barcode(a, rng):
    x = 0
    while x < 94:
        w = rng.choice((1, 1, 2, 3, 5))
        a.rect(x, 0, min(w, 94 - x), 64, 'k')
        x += w + rng.choice((1, 2, 2, 4))
    a.rect(0, 26, 96, 12, 'R')


@wall('EYES', 64, 48, 'c')
def eyes(a, rng):
    for ox, oy in ((0, 0), (32, 24)):
        for y in range(24):
            for x in range(32):
                dx, dy = x - 15.5, y - 11.5
                if dx * dx / 180 + dy * dy / 56 <= 1:
                    d = (dx * dx + dy * dy) ** .5
                    a.dot(ox + x, oy + y, 'k' if d < 3 else 'b' if d < 6.4 else 'w')
                elif dx * dx / 225 + dy * dy / 84 <= 1:
                    a.dot(ox + x, oy + y, 'k')
    a.rect(34, 32, 28, 8, 'k')


@wall('HALFTONE', 128, 64, 'k')
def halftone(a, rng):
    import math
    level = lambda x, y: .5 + .42 * math.sin(x * math.pi / 64) * math.cos(y * math.pi / 32)
    a.tone(0, 0, 128, 64, 'c', level, coarse=True)


@wall('MOSAIC', 64, 64, 'k')
def mosaic(a, rng):
    for y in range(0, 64, 8):
        for x in range(0, 64, 8):
            a.rect(x, y, 8, 8, rng.choice('kkbbcccKKgC'))


@wall('PROFILES', 128, 128, 'c')
def profiles(a, rng):
    # Janus, facing both exits.
    for oy, ox, back, ink in ((0, 0, 'c', 'k'), (0, 64, 'k', 'c'), (64, 0, 'k', 'c'), (64, 64, 'c', 'k')):
        a.rect(ox, oy, 64, 64, back)
        for y, n in enumerate(PROFILE):
            a.rect(ox + 32 - n, oy + 6 + y, 2 * n, 1, ink)


@wall('REDACTED', 160, 120, 'w')
def redacted(a, rng):
    for row in range(15):
        x = 4 if row % 5 else 14
        if row % 5 == 4:
            continue
        end = 154 if row % 5 != 3 else rng.randrange(60, 120)
        while x < end - 4:
            w = min(rng.randrange(5, 24), end - x)
            if rng.random() < .4:
                a.rect(x, row * 8 + 1, w, 6, 'k')
            else:
                for i in range(w):
                    if rng.random() < .8:
                        a.rect(x + i, row * 8 + 3, 1, 3, 'K' if (i + row) % 3 else 'g')
            x += w + 3


@wall('ROSETTE', 64, 64, 'w')
def rosette(a, rng):
    for ink, ox, oy in (('C', 0, 0), ('M', 5, 3), ('Y', 2, 8)):
        for j in range(4):
            for i in range(4):
                cx, cy = ox + i * 16 + (j % 2) * 8, oy + j * 16
                for y in range(-5, 6):
                    for x in range(-5, 6):
                        if x * x + y * y <= 21:
                            px, py = (cx + x) % 64, (cy + y) % 64
                            mix = {('C', 'M'): 'B', ('C', 'Y'): 'E', ('M', 'Y'): 'R', ('B', 'Y'): 'k'}
                            a.dot(px, py, mix.get((a.get(px, py), ink), ink))


@wall('SIGNAL', 128, 128, 'k')
def ribbons(a, rng):
    import math
    for band, ink in enumerate('REBY'):
        for n in range(32):
            y = 20 + band * 8 + round(14 * math.sin(n * math.pi / 16))
            size = 7 if n % 8 < 5 else 4
            for oy in (0, 64):
                wrap(a, n * 4 + (oy and 64), y + oy, min(size, 3), 6 if size == 7 else 3, ink)


@wall('SHREDDER', 48, 96, 'g')
def shredder(a, rng):
    for x in range(0, 48, 6):
        shift = rng.randrange(96)
        a.rect(x, 0, 5, 96, 'w')
        a.rect(x + 5, 0, 1, 96, 'k')
        for y in range(0, 96, 6):
            wrap(a, x + (0 if y % 12 else 1), y + shift, rng.choice((3, 4, 5, 5)) - (y % 12 == 0), 3, rng.choice('kkkbK'))


@wall('STATIC', 128, 96, 'k')
def static(a, rng):
    for y in range(96):
        for x in range(0, 128, 2):
            c = rng.choice('kkkKKgw')
            a.rect(x, y, 2, 1, c if (y // 3) % 8 else rng.choice('gww'))


# Eight-byte brush patterns, one byte a row


def bits(*rows):
    return ' '.join(str(int(''.join('1' if c == '#' else '0' for c in row), 2)) for row in rows)


PATTERNS = {
    '50% Gray': bits('# # # # ', ' # # # #', *['# # # # ', ' # # # #'] * 3),
    'Blinds': bits('########', '# # # # ', '        ', '        ', '########', '# # # # ', '        ', '        '),
    'Blocks': bits(*['####    '] * 4, *['    ####'] * 4),
    'Dot Screen': bits('  ###   ', ' #####  ', ' #####  ', ' #####  ', '  ###   ', '        ', '        ', '        '),
    'Eyes': bits('  ####  ', ' #    # ', '#  ##  #', '#  ##  #', ' #    # ', '  ####  ', '        ', '        '),
    'Mesh': bits('#   #   ', ' # # # #'[:8], '  #   # ', ' # # # #', *['#   #   ', ' # # # #', '  #   # ', ' # # # #']),
    'Profiles': bits('###  ###', '###  ###', '####  ##', '##    ##', '###  ###', '##    ##', '#      #', '        '),
    'Redacted': bits('        ', '######  ', '######  ', '        ', '        ', '## #####', '## #####', '        '),
    'Shreds': bits('## ## ##', '## #  ##', '#  ## ##', '## ## # ', ' # ## ##', '## ## ##', '##  # ##', '## ##  #'),
    'Sprockets': bits('##    ##', '##    ##', '        ', '        ', '##    ##', '##    ##', '        ', '        '),
    'Static': bits('#  # #  ', ' ##    #', '   # ## ', '# #   # ', ' #  ##  ', '  #    #', '##  # # ', '   #  # '),
}
put('control/PATTERNS.INI', ('[Patterns]\n(None)=(None)\n' + ''.join(f'{n}={v}\n' for n, v in PATTERNS.items())).encode())

# Color schemes, in the order CONTROL.INI lists the elements


def scheme(desk, space, window, ink, menu, menu_ink, title, idle, title_ink, border, idle_border, line='000000',
           scroll='C0C0C0', face='C0C0C0', shadow='808080', face_ink='000000', gray='808080', select=None,
           select_ink='FFFFFF', idle_ink='000000', shine='FFFFFF'):
    values = (desk, space, window, ink, menu, menu_ink, title, idle, title_ink, border, idle_border, line,
              scroll, face, shadow, face_ink, gray, select or title, select_ink, idle_ink, shine)
    return ','.join((v[4:] + v[2:4] + v[:2]).lstrip('0') or '0' for v in values)


SCHEMES = {
    'Carbon Copy': scheme('404040', '808080', 'FFFFFF', '000080', 'FFFFFF', '000080', '000080', 'C0C0C0', 'FFFFFF', '808080', 'C0C0C0'),
    'Evidence Room': scheme('404000', 'C0C0C0', 'FFFFE0', '000000', 'FFFFE0', '000000', 'FFFF00', 'C0C0C0', '000000', 'FFFF00', 'C0C0C0', select='000000'),
    'Halftone': scheme('00C0C0', 'FFFFFF', 'FFFFFF', '000000', 'FFFFFF', '000000', 'C000C0', 'FFFF80', 'FFFFFF', 'C000C0', 'FFFF80'),
    'Manila': scheme('806020', 'E0D0A0', 'FFFFFF', '000000', 'F0E0B0', '000000', '804000', 'E0D0A0', 'FFFFFF', 'C0A060', 'E0D0A0'),
    'Microfiche': scheme('000040', '000080', '000080', 'FFFFFF', '000080', 'FFFFFF', 'FFFFFF', '4060A0', '000080', '8080FF', '000080', 'C0C0C0', select='FFFFFF', select_ink='000080', idle_ink='FFFFFF', gray='8080C0'),
    'No Comment': scheme('C0C0C0', 'FFFFFF', 'FFFFFF', '000000', 'FFFFFF', '000000', '000000', 'FFFFFF', 'FFFFFF', '000000', 'C0C0C0'),
    'Phosphor': scheme('000000', '002000', '000000', '00FF00', '002000', '00FF00', '00FF00', '004000', '000000', '00C000', '004000', '008000', select='00FF00', select_ink='000000', idle_ink='00C000', gray='008000'),
    'Press Room': scheme('800000', 'C0C0C0', 'FFFFFF', '000000', 'FFFFFF', '000000', 'C00000', 'C0C0C0', 'FFFFFF', 'C00000', 'C0C0C0'),
    'Security Theater': scheme('204040', '408080', 'FFFFFF', '000000', 'FFFFFF', '000000', '008080', 'A0C0C0', 'FFFFFF', '80C0C0', 'A0C0C0'),
}
put('control/SCHEMES.INI', ('[color schemes]\n' + ''.join(f'{n}={v}\n' for n, v in SCHEMES.items())).encode())


def swatches():
    """Six rows of eight: five hues of depth, then a gray ramp."""
    import colorsys
    out = []
    for value, sat in ((255, .5), (255, 1), (192, 1), (128, 1), (64, 1)):
        for hue in range(8):
            r, g, b = colorsys.hsv_to_rgb(hue / 8, sat, 1)
            out.append(tuple(round(v * value) for v in (r, g, b)))
    return out + [(v, v, v) for v in (0, 32, 64, 96, 128, 160, 192, 255)]


put('control/COLORTAB.BIN', struct.pack('<H', 48) + b''.join(bytes((*rgb, 0)) for rgb in swatches()))

# Program groups. The file is a Windows 3.1 GROUPDEF without cached icons.
GROUPS = {
    'STARTUP': ('StartUp', []),
    'GAMES': ('Games', [('Solitaire', 'SOL.EXE'), ('Minesweeper', 'WINMINE.EXE')]),
    'ACCESSOR': ('Accessories', [
        ('Write', 'WRITE.EXE'), ('Paintbrush', 'PBRUSH.EXE'), ('Terminal', 'TERMINAL.EXE'), ('Notepad', 'NOTEPAD.EXE'),
        ('Recorder', 'RECORDER.EXE'), ('Cardfile', 'CARDFILE.EXE'), ('Calendar', 'CALENDAR.EXE'), ('Calculator', 'CALC.EXE'),
        ('Clock', 'CLOCK.EXE'), ('Object Packager', 'PACKAGER.EXE'), ('Character Map', 'CHARMAP.EXE'),
        ('Media Player', 'MPLAYER.EXE'), ('Sound Recorder', 'SOUNDREC.EXE')]),
    'MAIN': ('Main', [
        ('File Manager', 'WINFILE.EXE'), ('Control Panel', 'CONTROL.EXE'), ('Print Manager', 'PRINTMAN.EXE'),
        ('Clipboard Viewer', 'CLIPBRD.EXE'), ('MS-DOS Prompt', 'DOSPRMPT.PIF'), ('Windows Setup', 'SETUP.EXE'),
        ('PIF Editor', 'PIFEDIT.EXE'), ('Read Me', 'README.WRI')]),
}


def group_file(title, items):
    start = 34 + 2 * len(items)
    table, strings = bytearray(), bytearray()
    base = start + 24 * len(items)

    def string(s):
        at = base + len(strings)
        strings.extend(s.encode() + b'\0')
        return at
    name = string(title)
    for i, (label, command) in enumerate(items):
        table += struct.pack('<HH14xHHH', 21 + i % 6 * 75, i // 6 * 72, string(label), string(command), string(''))
    if (base + len(strings)) % 2:
        strings.append(0)
    size = base + len(strings)
    head = bytearray(b'PMCC' + bytes(30))
    struct.pack_into('<H', head, 6, size)
    struct.pack_into('<HHH', head, 22, name, 32, 32)
    struct.pack_into('<H', head, 32, len(items))
    slots = b''.join(struct.pack('<H', start + 24 * i) for i in range(len(items)))
    data = bytearray(bytes(head) + slots + bytes(table) + bytes(strings))
    total = sum(struct.unpack(f'<{len(data) // 2}H', data)) & 0xffff
    struct.pack_into('<H', data, 4, -total & 0xffff)
    return bytes(data)


for name, (title, items) in GROUPS.items():
    put(f'groups/{name}.GRP', group_file(title, items))
