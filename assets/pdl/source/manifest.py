"""Write src/assets/embedded.rs and assets/manifest.tsv.

    python3 assets/pdl/source/manifest.py

Run it after adding or removing a pack file. The tests read the manifest.
"""
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
CLASSIC, PDL = ROOT / 'assets/classic', ROOT / 'assets/pdl'
FOLDERS = ('icons control cursors vga groups help fonts clock calendar '
           'commdlg paint write media print prompt').split()
FONT = 'src/gdi/text.rs'
# Where each file is loaded, most specific prefix first.
LOADED = {
    'icons/bitmap.bmp': 'src/files/draw.rs', 'icons/': 'src/icons.rs',
    'control/wallpaper/': 'src/control/desktop/wallpaper.rs', 'control/PATTERNS.INI': 'src/control/desktop/pattern.rs',
    'control/SCHEMES.INI': 'src/control/color.rs', 'control/COLORTAB.BIN': 'src/control/color.rs',
    'control/COMBO.BMP': 'src/control/widgets.rs', 'control/CONFIG.BIN': 'src/control.rs (test only)',
    'control/': 'src/control/panel.rs', 'cursors/': 'src/pointer.rs', 'vga/BANG': 'src/icons.rs', 'vga/NOTE': 'src/icons.rs',
    'vga/': 'src/chrome.rs', 'groups/': 'src/manager/grp.rs', 'help/': 'src/help/topics.rs',
    'fonts/HELVE12.FNT': 'src/help/layout.rs', 'fonts/oem7x13.bin': 'src/organizer/terminal.rs', 'fonts/': FONT, 'clock/': 'src/accessories/clock.rs',
    'calendar/': 'src/accessories/calendar/layout.rs', 'commdlg/': 'src/commdlg/view.rs', 'paint/': 'src/paint/view.rs',
    'write/strikes.bin': 'src/write/layout.rs', 'write/FONT.BMP': 'src/write/dialogs.rs', 'write/': 'src/write/ruler.rs',
    'media/QUES.ICO': 'src/media/confirm.rs', 'media/': 'src/media/controls.rs', 'print/': 'src/mainapps/print.rs',
    'prompt/': 'src/mainapps/prompt.rs',
}
LIBERATION = 'fonts.py, Liberation 2.1.5, OFL-1.1'
ADOBE = 'fonts.py, Adobe X11 bitmap fonts, X11 licence'
MADE = {
    'icons/janus.ico': 'PDL art, unchanged', 'icons/pi.ico': 'PDL art, unchanged', 'help/': 'guide.txt and guide.py, original text',
    'fonts/oem7x13.bin': 'oem.py, misc-fixed, public domain',
    'fonts/fixed.bin': 'fonts.py, Terminus 4.49.1, OFL-1.1', 'prompt/': 'fonts.py, misc-fixed, public domain, and Terminus',
    'fonts/wingding.bin': 'fonts.py, Noto Symbols and DejaVu Sans', 'clock/': LIBERATION, 'write/strikes.bin': LIBERATION,
    **{f'fonts/{n}': ADOBE for n in ('HELVE12', 'normal', 'sans10', 'serif', 'courier-vga', 'symbol', 'system')},
    'fonts/': LIBERATION, 'groups/': 'parts.py, group names and program names only', 'icons/bitmap.bmp': 'parts.py, original art',
    'icons/': 'icons.py, original art', 'vga/BANG': 'icons.py, original art', 'vga/NOTE': 'icons.py, original art',
    'media/QUES': 'icons.py, original art',
}


def lookup(table, name, default=None):
    return next((v for k, v in table.items() if name.startswith(k)), default)


def digest(data):
    h = 0xcbf29ce484222325
    for b in data:
        h = (h ^ b) * 0x100000001b3 & 0xffffffffffffffff
    return f'{h:016x}'


def names(root):
    return {str(p.relative_to(root)) for f in FOLDERS for p in (root / f).rglob('*') if p.is_file() and p.name[0] != '.'}


def main():
    pdl, table = names(PDL), ROOT / 'assets/manifest.tsv'
    classic = {n: ((CLASSIC / n).stat().st_size, digest((CLASSIC / n).read_bytes())) for n in names(CLASSIC)}
    if not classic:
        # The originals may live outside the repository. Keep their digests.
        rows = [line.split('\t') for line in table.read_text().splitlines()[1:]]
        classic = {r[0]: (r[1], r[2]) for r in rows if r[2] != '-'}
    lines = ['path\tclassic_bytes\tclassic_fnv1a64\tloaded_by\treplacement\treplacement_source']
    for name in sorted(pdl | set(classic)):
        size, h = classic.get(name, ('-', '-'))
        if name in pdl:
            icon = name.lower().endswith('.ico')
            made = lookup(MADE, name, f'{"icons" if icon else "parts"}.py, original art')
            new = f'assets/pdl/{name}'
        elif name.startswith('control/wallpaper/'):
            new, made = 'none', 'the PDL pack has its own wallpaper list'
        else:
            new, made = 'none', 'values written as constants, checked against this file'
        lines.append(f'{name}\t{size}\t{h}\t{lookup(LOADED, name)}\t{new}\t{made}')
    table.write_text('\n'.join(lines) + '\n')
    embedded = ''.join(f'    "{n}",\n' for n in sorted(pdl))
    (ROOT / 'src/assets/embedded.rs').write_text(f'embed![\n{embedded}]\n')
    print(len(pdl), 'embedded,', len(classic), 'classic')


if __name__ == '__main__':
    main()
