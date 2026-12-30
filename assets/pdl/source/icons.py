"""Program, Control Panel and message icons. One function per picture."""
from pixels import Art

ICONS = {}


def icon(path):
    def add(draw):
        a = Art()
        draw(a)
        ICONS[path] = a
        return draw
    return add


def bar(a, x, y, w, h=2):
    a.rect(x, y, w, h, 'k')


# Small capitals and digits shared by several pictures, 3 by 5.
TINY = {
    '0': ['kkk', 'k k', 'k k', 'k k', 'kkk'], '3': ['kkk', '  k', ' kk', '  k', 'kkk'],
    '6': ['kkk', 'k  ', 'kkk', 'k k', 'kkk'], '8': ['kkk', 'k k', 'kkk', 'k k', 'kkk'],
}


@icon('icons/progman.ico')
def program_manager(a):
    # A board of program tiles. One of them is nobody's business.
    a.box(1, 2, 30, 28, 'g')
    a.rect(2, 3, 28, 1, 'w')
    a.rect(2, 3, 1, 26, 'w')
    a.rect(29, 4, 1, 25, 'K')
    a.rect(3, 28, 27, 1, 'K')
    for x, y, c, d in ((4, 5, 'R', 'r'), (17, 5, 'E', 'e'), (4, 17, 'B', 'b')):
        a.box(x, y, 11, 10, c)
        a.tone(x + 1, y + 1, 9, 8, d, lambda i, j, y=y: (j - y) / 11)
        a.rect(x + 1, y + 1, 9, 1, 'w')
    a.box(17, 17, 11, 10, 'w')
    bar(a, 19, 19, 7)
    bar(a, 19, 22, 7)
    bar(a, 19, 25, 4, 1)


@icon('icons/pmgroup.ico')
def group(a):
    # An accordion file with colored tabs.
    a.poly([(3, 12), (29, 12), (31, 29), (1, 29)], 'y')
    for i, c in enumerate('RYEC'):
        x = 4 + i * 6
        a.box(x, 4 + i % 2, 7, 10, c)
        a.rect(x + 2, 6 + i % 2, 3, 1, 'w')
    a.box(1, 12, 30, 18, 'Y')
    a.tone(2, 13, 28, 16, 'y', lambda x, y: (y - 12) / 34)
    a.rect(2, 13, 28, 1, 'w')
    a.box(9, 17, 14, 7, 'w')
    bar(a, 11, 19, 10, 3)


@icon('icons/notepad.ico')
def notepad(a):
    # A memo, declassified in the usual way.
    a.poly([(5, 1), (22, 1), (28, 7), (28, 28), (5, 28)], 'w')
    for x in range(5, 28, 4):
        a.stamp(x, 28, ['www ', ' w  '])
    a.outline()
    a.poly([(22, 1), (28, 7), (22, 7)], 'g')
    a.line(22, 1, 22, 7, 'k')
    a.line(22, 7, 28, 7, 'k')
    a.rect(8, 5, 10, 1, 'b')
    bar(a, 8, 9, 6, 3)
    a.rect(15, 10, 9, 1, 'b')
    a.rect(8, 14, 4, 1, 'b')
    bar(a, 13, 13, 12, 3)
    bar(a, 8, 17, 17, 3)
    a.rect(8, 22, 7, 1, 'b')
    a.frame(17, 21, 9, 5, 'R')
    a.rect(19, 23, 5, 1, 'R')


@icon('icons/pbrush.ico')
def paintbrush(a):
    # A fat marker. The ink leaves as a solid and lands as halftone.
    for i, c in enumerate('RYEB'):
        a.rect(1, 17 + i * 3, 13, 3, c)
        a.tone(14, 17 + i * 3, 17, 3, c, lambda x, y: (31 - x) / 17)
    a.poly([(8, 15), (13, 20), (6, 24), (4, 22)], 'k')
    a.poly([(10, 12), (15, 17), (12, 21), (7, 16)], 'g')
    a.poly([(23, 0), (30, 7), (17, 20), (10, 13)], 'm')
    a.line(24, 2, 13, 13, 'M', 2)
    a.line(29, 8, 18, 19, 'k')
    a.poly([(19, 4), (26, 11), (24, 13), (17, 6)], 'w')
    a.line(22, 1, 10, 13, 'k')
    a.line(23, 0, 30, 7, 'k')
    a.line(30, 7, 17, 20, 'k')
    a.line(10, 13, 7, 16, 'k')
    a.line(17, 20, 12, 22, 'k')


@icon('icons/calc.ico')
def calculator(a):
    # An abacus. Older than the other one and never needs a battery.
    a.box(2, 2, 28, 28, 'y')
    a.rect(3, 3, 26, 1, 'Y')
    a.rect(3, 3, 1, 26, 'Y')
    a.box(5, 5, 22, 22, 'w')
    a.rect(6, 12, 20, 2, 'y')
    a.rect(6, 14, 20, 1, 'k')
    for i, (top, low, c) in enumerate(((6, (18, 21, 24), 'R'), (9, (15, 21, 24), 'B'),
                                       (6, (15, 18, 24), 'E'), (9, (15, 18, 21), 'R'))):
        x = 6 + i * 5
        a.rect(x + 2, 6, 1, 20, 'K')
        for y in (top, *low):
            a.stamp(x, y, [' ccc ', 'cwccd', ' ddd '], c=c, d={'R': 'r', 'B': 'b', 'E': 'e'}[c])
    a.rect(6, 12, 20, 2, 'y')
    a.rect(6, 14, 20, 1, 'k')


@icon('icons/clock.ico')
def clock(a):
    # A flip clock. The minutes are withheld.
    a.box(0, 5, 32, 21, 'c')
    a.rect(1, 6, 30, 1, 'C')
    a.rect(4, 26, 6, 2, 'k')
    a.rect(22, 26, 6, 2, 'k')
    for x in (3, 17):
        a.box(x, 8, 12, 15, 'w')
    a.stamp(6, 10, ['kkkkk ', 'kkkkkk', '    kk', '    kk', '  kkkk', '  kkkk', '    kk',
                    '    kk', '    kk', 'kkkkkk', 'kkkkk '])
    a.rect(17, 13, 12, 5, 'k')
    a.rect(4, 15, 10, 1, 'g')
    for x in (3, 17):
        a.rect(x - 1, 14, 1, 3, 'k')
        a.rect(x + 12, 14, 1, 3, 'k')


@icon('icons/winfile.ico')
def file_manager(a):
    # A folder, open, with a picture nobody can confirm.
    a.poly([(2, 7), (11, 7), (13, 10), (27, 10), (27, 28), (2, 28)], 'y')
    a.outline()
    a.box(7, 2, 18, 20, 'w')
    tiles = ['gggggg', 'gYYYKg', 'YRYKKg', 'YYrYKg', 'gYYKgg', 'bbBbbb']
    for j, row in enumerate(tiles):
        for i, c in enumerate(row):
            a.rect(10 + i * 2, 5 + j * 2, 2, 2, c)
    a.poly([(6, 14), (31, 14), (27, 29), (2, 29)], 'Y')
    a.tone(3, 15, 28, 14, 'y', lambda x, y: (y - 14) / 30)
    for p in ((6, 14, 31, 14), (31, 14, 27, 29), (27, 29, 2, 29), (2, 29, 6, 14)):
        a.line(*p, 'k')
    a.line(7, 15, 29, 15, 'w')
    a.stamp(12, 19, ['kkkkkkkkkk', 'kkkkkkkkkk', 'kkkkkkkkkk'])


@icon('icons/cpl.ico')
def control_panel(a):
    # Three faders on a desk, which is all control ever was.
    a.box(1, 3, 30, 26, 'K')
    a.rect(2, 4, 28, 1, 'g')
    a.rect(2, 4, 1, 24, 'g')
    for x, y, c, d in ((4, 8, 'R', 'r'), (13, 16, 'Y', 'y'), (22, 11, 'C', 'c')):
        a.rect(x + 2, 6, 2, 20, 'k')
        for t in range(7, 26, 3):
            a.dot(x - 1, t, 'w')
            a.dot(x + 6, t, 'w')
        a.box(x, y, 6, 7, c)
        a.rect(x + 1, y + 1, 4, 1, 'w')
        a.rect(x + 1, y + 3, 4, 1, 'k')
        a.rect(x + 1, y + 5, 4, 1, d)


@icon('icons/clipbrd.ico')
def clipboard(a):
    # A binder clip with whatever was cut last.
    a.poly([(5, 14), (27, 12), (29, 30), (7, 31)], 'g')
    a.poly([(3, 13), (28, 13), (28, 30), (3, 30)], 'w')
    a.outline()
    for y in (22, 27):
        a.rect(6, y, 19, 1, 'b')
    bar(a, 6, 24, 12)
    bar(a, 20, 24, 5)
    for x in (9, 18):
        a.frame(x, 1, 5, 9, 'k')
        a.frame(x + 1, 2, 3, 7, 'g')
    a.poly([(8, 8), (24, 8), (29, 19), (3, 19)], 'k')
    a.line(9, 9, 5, 17, 'K')
    a.rect(10, 9, 12, 1, 'K')
    a.rect(6, 17, 20, 1, 'K')


@icon('icons/charmap.ico')
def character_map(a):
    # Four sorts from a type case, one of them set backward.
    tiles = ((1, 1, 'w', 'k'), (17, 1, 'Y', 'k'), (1, 17, 'C', 'k'), (17, 17, 'k', 'w'))
    signs = (
        ['  kk   ', ' k  k  ', ' k  k  ', '  kk   ', ' k k k ', 'k   kk ', 'k   k  ', ' kkk kk'],
        [' kkkk ', 'k    k', 'k kk k', 'kk  kk', 'kk  kk', 'k kk k', 'k    k', ' kkkk '],
        [' kkkkk', 'kkk k ', 'kkk k ', ' kk k ', '  k k ', '  k k ', '  k k ', '  k k '],
        ['  kk  ', '  kk  ', '      ', '  kk  ', ' kk   ', 'kk    ', 'kk  kk', ' kkkk '],
    )
    for (x, y, face, ink), sign in zip(tiles, signs):
        a.box(x, y, 14, 14, face)
        a.rect(x + 1, y + 1, 12, 1, 'w' if face != 'k' else 'K')
        a.rect(x + 1, y + 12, 12, 1, 'K')
        a.rect(x + 12, y + 2, 1, 11, 'K')
        a.stamp(x + 3, y + 3, sign, k=ink)


@icon('icons/write.ico')
def write(a):
    # A typewriter, mid-redaction.
    a.box(6, 1, 20, 15, 'w')
    a.rect(9, 4, 12, 1, 'b')
    bar(a, 9, 6, 14)
    a.rect(9, 10, 6, 1, 'b')
    a.rect(1, 12, 30, 4, 'k')
    a.rect(2, 13, 28, 2, 'g')
    a.rect(2, 13, 28, 1, 'w')
    a.rect(0, 11, 3, 6, 'k')
    a.rect(29, 11, 3, 6, 'k')
    a.poly([(4, 16), (28, 16), (31, 30), (1, 30)], 'c')
    a.line(4, 16, 1, 29, 'k')
    a.line(27, 16, 30, 29, 'k')
    a.rect(1, 29, 30, 2, 'k')
    a.rect(5, 16, 22, 1, 'k')
    a.rect(5, 17, 22, 1, 'C')
    for j, (x, n) in enumerate(((6, 7), (5, 8), (4, 8))):
        for i in range(n):
            a.rect(x + i * 3, 19 + j * 3, 2, 2, 'w')
            a.dot(x + i * 3 + 1, 20 + j * 3, 'g')
    a.rect(9, 27, 14, 1, 'w')


@icon('icons/calendar.ico')
def calendar(a):
    # A month on the wall. Two days did not happen.
    a.box(2, 4, 28, 26, 'w')
    a.rect(3, 5, 26, 6, 'R')
    a.tone(3, 5, 26, 6, 'r', lambda x, y: (y - 4) / 9)
    a.rect(2, 11, 28, 1, 'k')
    for x in (8, 22):
        a.box(x, 1, 3, 7, 'g')
    for j in range(4):
        for i in range(6):
            x, y = 5 + i * 4, 14 + j * 4
            a.rect(x, y, 2, 2, 'K')
    a.rect(12, 17, 8, 4, 'k')
    a.frame(20, 21, 6, 4, 'B')
    a.rect(5, 26, 2, 2, 'g')
    a.rect(25, 26, 2, 2, 'g')


@icon('icons/cardfile.ico')
def cardfile(a):
    # An ID badge with the face taken care of.
    a.line(9, 0, 14, 6, 'r', 2)
    a.line(21, 0, 16, 6, 'R', 2)
    a.box(2, 8, 28, 22, 'w')
    a.rect(3, 9, 26, 3, 'B')
    a.box(13, 5, 6, 5, 'g')
    a.rect(15, 7, 2, 1, 'k')
    face = ['cCcCc', 'yYYyc', 'kYkkC', 'YyYYc', 'cYyCc', 'bBBbb']
    for j, row in enumerate(face):
        for i, c in enumerate(row):
            a.rect(5 + i * 2, 15 + j * 2, 2, 2, c)
    a.frame(4, 14, 12, 14, 'k')
    bar(a, 18, 15, 10)
    a.rect(18, 19, 8, 1, 'K')
    a.rect(18, 21, 10, 1, 'K')
    for i, w in enumerate((1, 2, 1, 1, 2)):
        a.rect(18 + i * 2, 24, w, 4, 'k')


@icon('icons/printman.ico')
def print_manager(a):
    # Fan-fold paper, still warm, still sprocketed.
    a.poly([(6, 1), (30, 1), (26, 9), (2, 9)], 'w')
    a.poly([(2, 9), (26, 9), (30, 17), (6, 17)], 'g')
    a.poly([(6, 17), (30, 17), (26, 25), (2, 25)], 'w')
    a.poly([(2, 25), (26, 25), (29, 30), (5, 30)], 'g')
    a.outline()
    for y in (9, 17, 25):
        a.rect(2 if y != 17 else 6, y, 25, 1, 'k')
    for y, d in ((3, -1), (6, -2.5), (11, .5), (14, 2), (19, 3), (22, 1.5)):
        x = int(6 + d)
        a.dot(x + 1, y, 'k')
        a.dot(x + 22, y, 'k')
    a.rect(10, 3, 14, 2, 'E')
    a.rect(9, 6, 9, 1, 'k')
    a.rect(9, 11, 14, 2, 'e')
    a.rect(10, 14, 11, 1, 'k')
    bar(a, 11, 19, 14)
    a.rect(9, 22, 9, 1, 'k')
    a.rect(8, 27, 13, 1, 'k')


@icon('icons/msdos.ico')
def prompt(a):
    # Glass, phosphor and a prompt.
    a.box(1, 2, 30, 24, 'g')
    a.rect(2, 3, 28, 1, 'w')
    a.rect(2, 3, 1, 22, 'w')
    a.rect(4, 5, 24, 18, 'k')
    for x, y in ((4, 5), (27, 5), (4, 22), (27, 22)):
        a.dot(x, y, 'g')
    a.stamp(7, 8, ['EE     ', ' EE    ', '  EE   ', '   EE  ', '   EE  ', '  EE   ', ' EE    ', 'EE     '])
    a.rect(15, 16, 9, 3, 'E')
    for y in range(6, 23, 2):
        for x in range(5, 27):
            if a.get(x, y) == 'k' and (x + y // 2) % 2:
                a.dot(x, y, 'e' if y > 17 else 'k')
    a.rect(24, 24, 3, 1, 'R')
    a.poly([(10, 26), (22, 26), (25, 30), (7, 30)], 'K')
    a.rect(7, 29, 18, 1, 'k')
    a.line(10, 26, 7, 29, 'k')
    a.line(21, 26, 24, 29, 'k')


@icon('icons/setup.ico')
def setup(a):
    # Disk one of one, and something to lever it in with.
    a.poly([(1, 4), (20, 4), (23, 7), (23, 27), (1, 27)], 'b')
    a.outline()
    a.rect(2, 5, 1, 21, 'B')
    a.rect(6, 4, 12, 8, 'g')
    a.rect(6, 4, 12, 1, 'w')
    a.rect(13, 5, 3, 6, 'k')
    a.box(4, 15, 16, 12, 'w')
    a.rect(6, 17, 12, 1, 'R')
    bar(a, 6, 20, 12, 3)
    a.poly([(24, 1), (30, 1), (30, 13), (24, 13)], 'Y')
    a.rect(26, 2, 1, 11, 'w')
    a.rect(28, 2, 1, 11, 'y')
    a.rect(26, 13, 3, 13, 'g')
    a.rect(26, 13, 1, 13, 'w')
    a.rect(25, 26, 5, 3, 'g')
    for r in ((24, 0, 6, 1), (23, 1, 1, 13), (30, 1, 1, 13), (24, 14, 2, 1), (29, 14, 1, 1),
              (25, 14, 1, 12), (29, 14, 1, 12), (24, 26, 1, 3), (30, 26, 1, 3), (25, 29, 5, 1)):
        a.rect(*r, 'k')


@icon('icons/pifedit.ico')
def pif_editor(a):
    # DIP switches. Set them, forget why.
    for x in range(4, 29, 6):
        a.rect(x, 3, 3, 3, 'g')
        a.rect(x, 26, 3, 3, 'g')
    a.outline()
    a.box(1, 6, 30, 20, 'R')
    a.rect(2, 7, 28, 1, 'w')
    a.tone(2, 18, 28, 7, 'r', lambda x, y: (y - 16) / 10)
    for i, up in enumerate((1, 0, 1, 1, 0)):
        x = 3 + i * 6 - (i > 0) * (i // 4)
        a.box(x, 10, 5, 13, 'k')
        a.rect(x + 1, 11 if up else 17, 3, 5, 'w')
        a.rect(x + 1, 15 if up else 21, 3, 1, 'K')


@icon('icons/terminal.ico')
def terminal(a):
    # A dish pointed at someone else's machine.
    a.poly([(12, 21), (16, 19), (22, 30), (5, 30)], 'K')
    a.line(12, 22, 6, 29, 'k')
    a.line(16, 21, 21, 29, 'k')
    a.rect(4, 29, 20, 2, 'k')
    a.disc(13, 13, 11.6, 'k')
    a.disc(13, 13, 10.6, 'g')
    for y in range(32):
        for x in range(32):
            if (x - 13) ** 2 + (y - 13) ** 2 <= 112 and (x - 16.5) ** 2 + (y - 9.5) ** 2 > 78:
                a.dot(x, y, 'K')
            if (x - 13) ** 2 + (y - 13) ** 2 <= 112 and (x - 17) ** 2 + (y - 9) ** 2 < 26:
                a.dot(x, y, 'w')
    a.line(13, 13, 21, 5, 'k', 2)
    a.rect(20, 4, 4, 4, 'R')
    a.frame(19, 3, 6, 6, 'k')
    for r in (7, 10):
        for y in range(0, 12):
            for x in range(21, 32):
                d = ((x - 21) ** 2 + (y - 6) ** 2) ** .5
                if r - .5 <= d < r + .8 and x - 21 >= abs(y - 6) * .7:
                    a.dot(x, y, 'R')


@icon('icons/recorder.ico')
def recorder(a):
    # One key, held down for you.
    a.poly([(6, 3), (26, 3), (31, 26), (1, 26)], 'g')
    a.rect(1, 26, 30, 4, 'K')
    a.outline()
    a.poly([(8, 3), (24, 3), (27, 20), (5, 20)], 'w')
    a.line(8, 3, 5, 20, 'K')
    a.line(24, 3, 27, 20, 'K')
    a.line(5, 20, 27, 20, 'K')
    a.disc(16, 11.5, 5.7, 'k')
    a.disc(16, 11.5, 4.7, 'R')
    a.rect(14, 8, 2, 2, 'w')
    a.rect(1, 26, 30, 1, 'k')
    a.rect(2, 27, 28, 1, 'g')


@icon('icons/packager.ico')
def packager(a):
    # Brown paper, string and no return address.
    a.poly([(2, 10), (10, 3), (30, 3), (22, 10)], 'Y')
    a.poly([(22, 10), (30, 3), (30, 22), (22, 30)], 'y')
    a.rect(2, 10, 21, 20, 'Y')
    a.tone(2, 10, 21, 20, 'y', .3)
    a.outline()
    for p in ((2, 10, 22, 10), (22, 10, 22, 29), (22, 10, 30, 3)):
        a.line(*p, 'k')
    a.line(11, 10, 19, 3, 'R', 2)
    a.rect(11, 11, 2, 19, 'R')
    a.line(23, 21, 30, 14, 'R', 1)
    a.rect(2, 19, 20, 2, 'R')
    a.box(4, 13, 6, 5, 'w')
    a.box(14, 22, 8, 7, 'w')
    bar(a, 15, 24, 6)
    a.rect(16, 27, 4, 1, 'K')
    a.stamp(10, 5, ['RR  RR', 'R RR R', ' RRRR '])


@icon('icons/mplayer.ico')
def media_player(a):
    # A portable set with one channel.
    a.line(16, 7, 9, 0, 'K')
    a.line(16, 7, 24, 0, 'K')
    a.box(1, 7, 30, 22, 'y')
    a.rect(2, 8, 28, 1, 'Y')
    a.rect(4, 29, 4, 2, 'k')
    a.rect(24, 29, 4, 2, 'k')
    a.box(3, 10, 20, 16, 'b')
    a.tone(4, 11, 18, 14, 'C', lambda x, y: (26 - y) / 18)
    a.poly([(9, 12), (18, 18), (9, 24)], 'w')
    a.line(9, 12, 9, 23, 'k')
    a.line(9, 12, 18, 18, 'k')
    a.line(9, 24, 18, 18, 'k')
    a.box(25, 10, 4, 4, 'g')
    a.box(25, 15, 4, 4, 'g')
    for y in (21, 23, 25):
        a.rect(25, y, 4, 1, 'k')


@icon('icons/soundrec.ico')
def sound_recorder(a):
    # A cassette. Side B is the interesting one.
    a.box(0, 5, 32, 22, 'K')
    a.rect(1, 6, 30, 1, 'g')
    a.box(3, 8, 26, 13, 'w')
    a.rect(4, 9, 24, 3, 'R')
    a.rect(6, 10, 14, 1, 'w')
    a.box(7, 13, 18, 7, 'k')
    for x in (10.5, 20.5):
        a.disc(x, 16, 3.3, 'w')
        a.rect(int(x), 15, 2, 2, 'k')
        a.dot(int(x) - 2, 16, 'k')
        a.dot(int(x) + 3, 16, 'k')
    a.rect(14, 14, 4, 4, 'y')
    a.poly([(8, 22), (24, 22), (26, 27), (6, 27)], 'g')
    a.line(8, 22, 6, 26, 'k')
    a.line(23, 22, 25, 26, 'k')
    a.rect(8, 22, 16, 1, 'k')
    a.rect(6, 26, 20, 1, 'k')
    a.rect(11, 24, 2, 1, 'k')
    a.rect(19, 24, 2, 1, 'k')


@icon('icons/winhelp.ico')
def help_(a):
    # A life ring. Whether it floats is a separate question.
    a.disc(15.5, 15.5, 15.2, 'k')
    a.disc(15.5, 15.5, 14.2, 'w')
    for y in range(32):
        for x in range(32):
            dx, dy = x - 15.5, y - 15.5
            if dx * dx + dy * dy <= 201 and abs(abs(dx) - abs(dy)) < 5.2:
                a.dot(x, y, 'R')
            if 150 < dx * dx + dy * dy <= 201 and dx + dy > 6:
                a.dot(x, y, 'r' if a.get(x, y) == 'R' else 'g')
    a.disc(15.5, 15.5, 8.6, 'k')
    a.disc(15.5, 15.5, 7.6, 'b')
    a.stamp(12, 10, [' wwwwww ', 'wwwwwwww', 'ww    ww', '     www', '   wwww ', '   www  ', '   ww   ', '        ', '        ', '   ww   ', '   ww   '])


@icon('icons/sol.ico')
def solitaire(a):
    # The two-faced jack.
    a.box(12, 1, 19, 27, 'B')
    a.tone(13, 2, 17, 25, 'w', .35)
    a.box(3, 4, 21, 27, 'w')
    a.stamp(5, 6, ['  R  ', ' RRR ', 'RRRRR', ' RRR ', '  R  '])
    a.stamp(17, 24, ['  k  ', ' kkk ', 'kkkkk', 'k k k', ' kkk '])
    head = ['   kkkk ', '  kkkkkk', ' kkkkkkk', ' kkwkkkk', 'kkkkkkkk', ' kkkkkkk', '  wkkkkk', ' kkkkkkk', '  kkkkk ']
    a.stamp(12, 8, head)
    a.stamp(7, 18, [row[::-1] for row in reversed(head)], k='R')
    a.rect(6, 17, 15, 1, 'K')


@icon('icons/winmine.ico')
def minesweeper(a):
    # Nine squares. One is flagged and one is bad.
    a.rect(0, 0, 32, 32, 'k')
    for j in range(3):
        for i in range(3):
            x, y = 1 + i * 10, 1 + j * 10
            a.rect(x, y, 10, 10, 'g')
            a.rect(x, y, 9, 1, 'w')
            a.rect(x, y, 1, 9, 'w')
            a.rect(x + 9, y, 1, 10, 'K')
            a.rect(x, y + 9, 10, 1, 'K')
    a.rect(21, 1, 9, 9, 'R')
    a.disc(25, 5, 2.9, 'k')
    a.rect(25, 1, 1, 9, 'k')
    a.rect(21, 5, 9, 1, 'k')
    a.rect(24, 4, 1, 1, 'w')
    a.rect(13, 18, 7, 1, 'k')
    a.rect(16, 13, 1, 5, 'k')
    a.poly([(16, 12), (12, 14), (16, 17)], 'R')
    for i, j, c, sign in ((0, 1, 'B', [' cc', 'ccc', ' cc', ' cc', ' cc', 'cccc']),
                          (2, 1, 'e', ['cccc', '  cc', 'cccc', 'cc  ', 'cc  ', 'cccc']),
                          (1, 0, 'B', [' cc', 'ccc', ' cc', ' cc', ' cc', 'cccc'])):
        x, y = 1 + i * 10, 1 + j * 10
        a.rect(x, y, 10, 10, 'K')
        a.rect(x, y, 9, 9, 'g')
        a.stamp(x + 3, y + 2, sign, c=c)


# Control Panel

@icon('control/COLOR.ICO')
def color(a):
    # Three inks that will not stay in register.
    a.disc(15.5, 10, 9.6, 'k')
    a.disc(10, 20.5, 9.6, 'k')
    a.disc(21, 20.5, 9.6, 'k')
    for y in range(32):
        for x in range(32):
            r = (x - 15.5) ** 2 + (y - 10) ** 2 <= 74
            e = (x - 10) ** 2 + (y - 20.5) ** 2 <= 74
            b = (x - 21) ** 2 + (y - 20.5) ** 2 <= 74
            c = {(1, 0, 0): 'R', (0, 1, 0): 'E', (0, 0, 1): 'B', (1, 1, 0): 'Y',
                 (1, 0, 1): 'M', (0, 1, 1): 'C', (1, 1, 1): 'w'}.get((int(r), int(e), int(b)))
            a.dot(x, y, c)


@icon('control/FONT.ICO')
def fonts(a):
    # One letter set sharp, the other through the mosaic.
    a.box(0, 2, 32, 28, 'w')
    a.rect(1, 28, 30, 1, 'g')
    a.stamp(3, 6, [
        '      bb      ', '      bb      ', '     bbbb     ', '     bbbb     ', '    bbbbbb    ', '    bb  bb    ',
        '   bbb  bbb   ', '   bb    bb   ', '  bbb    bbb  ', '  bbbbbbbbbb  ', '  bbbbbbbbbb  ', ' bbb      bbb ',
        ' bb        bb ', 'bbbb      bbbb', 'bbbb      bbbb'])
    big = ['gkkK ', '  Kk ', 'Kkkk ', 'kg k ', 'kkKkg']
    for j, row in enumerate(big):
        for i, c in enumerate(row):
            if c != ' ':
                a.rect(18 + i * 2 + i // 2, 11 + j * 2, 3, 2, c)
    a.rect(3, 23, 26, 2, 'R')


@icon('control/PORTS.ICO')
def ports(a):
    # Nine pins and no questions.
    a.poly([(3, 7), (29, 7), (25, 24), (7, 24)], 'g')
    a.outline()
    a.poly([(6, 10), (26, 10), (23, 21), (9, 21)], 'b')
    a.line(3, 7, 28, 7, 'w')
    for i in range(5):
        a.rect(8 + i * 4 - (i > 3), 12, 2, 2, 'Y')
    for i in range(4):
        a.rect(10 + i * 3 + i // 2, 17, 2, 2, 'Y')
    for x in (0, 28):
        a.box(x, 13, 4, 6, 'K')
        a.dot(x + 1, 14, 'w')


@icon('control/MOUSE.ICO')
def mouse(a):
    # Where the pointer was, and where it says it is.
    arrow = ['kk        ', 'kwk       ', 'kwwk      ', 'kwwwk     ', 'kwwwwk    ', 'kwwwwwk   ', 'kwwwwwwk  ',
             'kwwwwwwwk ', 'kwwwwwkkkk', 'kwwkwwk   ', 'kwk kwwk  ', 'kk  kwwk  ', '     kwwk ', '     kkkk ']
    for x, y, c in ((0, 1, 'C'), (7, 6, 'c')):
        a.stamp(x, y, arrow, k=c, w=c)
    a.tone(0, 0, 7, 16, '.', .4)
    # The live pointer is the same shape at one and a half times the size.
    for j in range(20):
        for i in range(15):
            ch = arrow[j * 14 // 20][i * 10 // 15]
            if ch != ' ':
                a.dot(15 + i, 11 + j, 'w')
    a.outline()


@icon('control/DESKTOP.ICO')
def desktop(a):
    # A framed view. The sun is a halftone and always was.
    a.box(1, 2, 30, 28, 'y')
    a.frame(2, 3, 28, 26, 'Y')
    a.box(4, 5, 24, 22, 'b')
    for y in range(6, 26):
        for x in range(5, 27):
            d = ((x - 16) ** 2 + (y - 15) ** 2) ** .5
            if d < 6:
                a.dot(x, y, 'Y')
    a.tone(5, 6, 22, 14, 'R', lambda x, y: .62 - abs(((x - 16) ** 2 + (y - 15) ** 2) ** .5 - 6.5) / 8)
    a.poly([(5, 20), (11, 15), (16, 20), (22, 17), (27, 21), (27, 26), (5, 26)], 'k')
    a.tone(5, 19, 22, 7, 'e', lambda x, y: (y - 17) / 10)


@icon('control/KEYBD.ICO')
def keyboard(a):
    # Four keys do most of the work.
    def cap(x, y, sign):
        a.box(x, y, 10, 12, 'K')
        a.box(x, y, 10, 10, 'w')
        a.rect(x + 1, y + 8, 8, 1, 'g')
        a.rect(x + 8, y + 1, 1, 8, 'g')
        a.stamp(x + 3, y + 3, sign, k='k')
    up = [' kk ', 'kkkk', ' kk ', ' kk ']
    cap(11, 5, up)
    cap(1, 17, ['  k ', ' kkk', 'kkkk', ' kkk'][:3] + ['  k '])
    cap(11, 17, up[::-1])
    cap(21, 17, [' k  ', 'kkk ', 'kkkk', 'kkk '][:3] + [' k  '])


@icon('control/PRINTER.ICO')
def printers(a):
    # A test strip leaving a slot.
    a.box(0, 3, 32, 12, 'g')
    a.rect(1, 4, 30, 1, 'w')
    a.rect(1, 13, 30, 1, 'K')
    a.rect(26, 7, 3, 2, 'E')
    a.rect(4, 10, 24, 3, 'k')
    a.rect(6, 12, 20, 18, 'w')
    a.rect(5, 12, 1, 18, 'k')
    a.rect(26, 12, 1, 18, 'k')
    for x in range(6, 26, 4):
        a.stamp(x, 29, ['kwwk', ' kk '])
    for i, c in enumerate('CMYk'):
        a.rect(8 + i * 4, 15, 4, 5, c)
        a.tone(8 + i * 4, 21, 4, 5, c, .5)


@icon('control/INTL.ICO')
def international(a):
    # Papers, please.
    a.poly([(4, 1), (25, 1), (28, 4), (28, 30), (4, 30)], 'r')
    a.outline()
    a.rect(4, 1, 2, 29, 'R')
    a.rect(27, 4, 1, 26, 'w')
    a.disc(16.5, 12, 7.4, 'Y')
    a.disc(16.5, 12, 6.3, 'r')
    a.rect(10, 12, 13, 1, 'Y')
    a.rect(16, 6, 1, 13, 'Y')
    for y, x in ((7, 3), (8, 4), (9, 4), (10, 5), (11, 5), (13, 5), (14, 5), (15, 4), (16, 4), (17, 3)):
        a.dot(16 - x + 1, y, 'Y')
        a.dot(16 + x - 1, y, 'Y')
    a.rect(10, 22, 13, 2, 'Y')
    a.rect(12, 26, 9, 1, 'Y')


@icon('control/DATE.ICO')
def date(a):
    # Day on one side, night on the other, and no comment in between.
    for x0, y0, x1, y1 in ((15, 0, 15, 4), (8, 2, 10, 6), (2, 8, 6, 10), (0, 15, 4, 15),
                           (2, 23, 6, 21), (8, 29, 10, 25), (15, 31, 15, 27)):
        a.line(x0, y0, x1, y1, 'R', 1)
        a.line(x0, y0 + (x0 < 3), x1, y1 + (x0 < 3), 'R', 1)
    a.disc(15.5, 15.5, 10.4, 'k')
    for y in range(32):
        for x in range(32):
            if (x - 15.5) ** 2 + (y - 15.5) ** 2 <= 88:
                night = x > 15
                moon = (x - 17) ** 2 + (y - 15.5) ** 2 <= 52 and (x - 13) ** 2 + (y - 13) ** 2 > 62
                a.dot(x, y, ('w' if moon else 'b') if night else 'Y')
    a.tone(6, 14, 10, 12, 'R', lambda x, y: (y - 14) / 22 if a.get(x, y) == 'Y' else 0)
    a.rect(15, 6, 1, 20, 'k')
    for x, y in ((28, 6), (29, 24), (24, 2)):
        a.stamp(x - 1, y - 1, [' B ', 'BBB', ' B '])


@icon('control/CPWIN386.ICO')
def enhanced(a):
    # A gauge that has always read high.
    a.disc(15.5, 16, 15, 'k')
    a.disc(15.5, 16, 14, 'g')
    a.disc(15.5, 16, 12, 'k')
    a.disc(15.5, 16, 11, 'w')
    for y in range(32):
        for x in range(32):
            dx, dy = x - 15.5, y - 16
            if 64 < dx * dx + dy * dy <= 121 and dy < 4:
                a.dot(x, y, 'R' if dx > 5 else 'Y' if dx > -3 else 'E')
    a.line(15, 17, 22, 9, 'k', 2)
    a.disc(15.5, 17.5, 2.3, 'k')
    a.rect(9, 20, 14, 7, 'w')
    for i, ch in enumerate('386'):
        a.stamp(10 + i * 4, 21, TINY[ch])


@icon('control/DRIVERS.ICO')
def drivers(a):
    # An expansion card for something you will not find the manual to.
    a.box(3, 5, 28, 18, 'e')
    a.rect(4, 6, 26, 1, 'E')
    a.rect(1, 2, 3, 27, 'k')
    a.rect(2, 3, 1, 25, 'g')
    a.rect(8, 23, 20, 4, 'k')
    for x in range(9, 27, 2):
        a.rect(x, 22, 1, 4, 'Y')
    a.box(7, 9, 9, 8, 'k')
    a.rect(8, 10, 7, 1, 'K')
    a.dot(9, 14, 'w')
    for y in (8, 17):
        for x in range(8, 15, 2):
            a.dot(x, y, 'g')
    for x in (19, 24):
        a.box(x, 9, 4, 7, 'K')
        a.rect(x + 1, 10, 1, 5, 'g')
    a.rect(19, 18, 3, 2, 'R')
    a.rect(24, 18, 3, 2, 'Y')


@icon('control/SND.ICO')
def sound(a):
    # A bullhorn, for announcements that are not denials.
    a.poly([(8, 12), (20, 4), (20, 25), (8, 18)], 'w')
    a.rect(2, 11, 7, 8, 'R')
    a.poly([(5, 19), (10, 19), (12, 28), (7, 28)], 'K')
    a.outline()
    a.poly([(10, 17), (20, 20), (20, 25), (10, 19)], 'g')
    a.rect(20, 3, 3, 24, 'k')
    a.rect(21, 4, 1, 22, 'R')
    a.rect(3, 12, 5, 1, 'w')
    for x, y0, y1 in ((25, 11, 18), (28, 8, 21), (31, 5, 24)):
        a.rect(x, y0, 1, y1 - y0 + 1, 'B')
        a.dot(x - 1, y0 - 1, 'B')
        a.dot(x - 1, y1 + 1, 'B')


# Message boxes

@icon('vga/BANG.ICO')
def warning(a):
    a.poly([(16, 1), (31, 29), (1, 29)], 'Y')
    a.outline()
    a.tone(1, 20, 31, 9, 'y', lambda x, y: (y - 18) / 24)
    a.rect(14, 10, 4, 10, 'k')
    a.rect(15, 20, 2, 1, 'k')
    a.rect(14, 23, 4, 4, 'k')


@icon('vga/NOTE.ICO')
def note(a):
    a.rect(3, 2, 26, 21, 'c')
    a.rect(2, 3, 28, 19, 'c')
    a.poly([(8, 22), (16, 22), (8, 30)], 'c')
    a.outline()
    a.rect(3, 3, 26, 1, 'C')
    a.rect(14, 5, 4, 3, 'w')
    a.rect(12, 10, 6, 2, 'w')
    a.rect(14, 10, 4, 9, 'w')
    a.rect(12, 18, 8, 2, 'w')


@icon('media/QUES.ICO')
def question(a):
    a.rect(3, 2, 26, 21, 'b')
    a.rect(2, 3, 28, 19, 'b')
    a.poly([(24, 22), (16, 22), (24, 30)], 'b')
    a.outline()
    a.rect(3, 3, 26, 1, 'B')
    a.stamp(12, 5, [' wwwwww ', 'wwwwwwww', 'ww    ww', '      ww', '    wwww', '   wwww ', '   ww   ', '   ww   ', '        ', '        ', '   ww   ', '   ww   ', '   ww   '])
