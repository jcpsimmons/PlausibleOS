#!/usr/bin/env python3
"""Build the port bounty board.

    python3 scripts/bounties.py                    write both outputs
    python3 scripts/bounties.py --check            fail if they are stale
    python3 scripts/bounties.py --import WIN31.7z  refresh the original index

Python 3.9 or newer, standard library only. Only --import reads the original
source archive, and it needs bsdtar.

Inputs
  docs/SOURCE-MAP.tsv             translated procedures, one per row
  src/                            menus and Kind entries as they are today
  community/board/files.tsv       original files with procedure counts
  community/board/menus.tsv       original menu commands
  community/board/bounties.json   hand-written work items and exclusions
Outputs
  docs/BOUNTIES.md                the board
  docs/bounties.json              the same data for the site

A bounty closes by itself. Each one names the evidence that it is still open,
such as a menu command the Rust app does not offer. The next run drops it from
the board when that evidence is gone. `open_while` names text that is still in a
file, and `open_until` names text that is not there yet.
"""

import argparse
from collections import Counter, defaultdict
import csv
import importlib.util
import json
from pathlib import Path
import re
import sys

sys.dont_write_bytecode = True  # verify-source.py is imported below
ROOT = Path(__file__).resolve().parent.parent
BOARD = Path('community/board')
OUT_MD = Path('docs/BOUNTIES.md')
OUT_JSON = Path('docs/bounties.json')

# area in SOURCE-MAP.tsv, name on the board, group, Rust files with its menus,
# original menu resource. An area without a menu resource has no command count.
A, S, C = 'Apps', 'Shell and tools', 'System'
W = 'WIN31/APPS/'
SH = 'WIN31/CORE/SHELL/'
AREAS = [
    ('Notepad', 'Notepad', A, ['notepad.rs'], W + 'NOTEPAD/MESSAGES/USA/NOTEPAD.RC'),
    ('Write', 'Write', A, ['write.rs', 'write/commands.rs'], W + 'WRITE/MESSAGES/USA/WRITE.RC'),
    ('Paint', 'Paintbrush', A, ['paint.rs', 'paint/commands.rs'], W + 'PBRUSH/MESSAGES/USA/PBRUSH.RC'),
    ('Calc', 'Calculator', A, ['calc.rs'], W + 'CALC/MESSAGES/USA/CALC.RC'),
    ('Calendar', 'Calendar', A, ['accessories/calendar.rs'], W + 'CALENDAR/MESSAGES/USA/CALENDAR.RC'),
    ('Cardfile', 'Cardfile', A, ['organizer/cardfile.rs', 'organizer.rs'], W + 'CARDFILE/MESSAGES/USA/CARDFILE.RC'),
    ('Charmap', 'Character Map', A, ['accessories/charmap.rs'], None),
    ('Clock', 'Clock', A, ['accessories/clock.rs'], W + 'CLOCK/MESSAGES/USA/CLOCK.RC'),
    ('Terminal', 'Terminal', A, ['organizer/terminal.rs', 'organizer.rs'], W + 'TERMINAL/MESSAGES/USA/DYNACOMM.RC'),
    ('Recorder', 'Recorder', A, ['organizer/recorder.rs', 'organizer.rs'], W + 'RECORDER/MESSAGES/USA/RECORDER.RC'),
    ('Packager', 'Object Packager', A, ['organizer/packager.rs', 'organizer.rs'], W + 'PACKAGER/MESSAGES/USA/PACKAGER.RC'),
    ('MediaPlayer', 'Media Player', A, ['media.rs'], 'SONIC/MPLAYER/MESSAGES/USA/MPLAYER.RC'),
    ('SoundRecorder', 'Sound Recorder', A, ['media/recorder.rs', 'media.rs'], 'SONIC/SOUNDREC/MESSAGES/USA/SOUNDREC.RC'),
    ('WinHelp', 'Windows Help', A, ['help.rs'], 'WINHELP/HELP3.1/SRC/WINAPP/WINHELP.RC'),
    ('Progman', 'Program Manager', S, ['manager.rs'], SH + 'PROGMAN/MESSAGES/USA/PROGMAN.RC'),
    ('Winfile', 'File Manager', S, ['files.rs'], SH + 'WINFILE/MESSAGES/USA/WINFILE.RC'),
    ('Control', 'Control Panel', S, ['control/panel.rs', 'control.rs'], SH + 'CPL/MESSAGES/USA/CPL.RC'),
    ('Clipboard', 'Clipboard Viewer', S, ['control/clipboard.rs', 'control.rs'], W + 'CLIPBRD/MESSAGES/USA/CLIPBRD.RC'),
    ('Print', 'Print Manager', S, ['mainapps/print.rs', 'mainapps.rs'], SH + 'PRINTMAN/MESSAGES/USA/SPOOLER.RC'),
    ('Setup', 'Windows Setup', S, ['mainapps/setup.rs', 'mainapps.rs'], W + 'SETUP/WIN/MESSAGES/USA/WS.RC'),
    ('PIF', 'PIF Editor', S, ['mainapps/pif.rs', 'mainapps.rs'], 'WIN31/WIN386R/PIFEDIT/MESSAGES/USA/PIFEDIT.RC'),
    ('Prompt', 'MS-DOS Prompt', S, ['mainapps/prompt.rs', 'mainapps.rs'], None),
    ('Taskman', 'Task List', S, [], None),
    ('Desktop', 'Desktop and window frames', C, [], None),
    ('USER', 'USER windows and controls', C, [], None),
    ('Menus', 'Menus', C, [], None),
    ('Dialogs', 'Common dialogs', C, [], None),
    ('Documents', 'Document prompts', C, [], None),
    ('GDI', 'GDI drawing and printing', C, [], None),
    ('VGA', 'VGA dithering', C, [], None),
    ('Kernel', 'KERNEL files and handles', C, [], None),
    # Original programs with no rows in the source map yet.
    ('Solitaire', 'Solitaire', A, [], W + 'GAMES/SOL/MESSAGES/USA/SOL.RC'),
    ('Minesweeper', 'Minesweeper', A, [], W + 'GAMES/WINMINE/MESSAGES/USA/WINMINE.RC'),
    ('Tutorial', 'Windows Tutorial', S, [], None),
    ('SysEdit', 'System Configuration Editor', S, [], W + 'SYSEDIT/MESSAGES/USA/SYSEDIT.RC'),
    ('ScreenSaver', 'Screen savers', S, [], None),
    ('OLE', 'OLE 1.0 client and server', C, [], None),
    ('DDE', 'DDE messages', C, [], None),
]
# Where an original program lives, for areas the source map does not cover.
HOMES = {
    'Solitaire': W + 'GAMES/SOL', 'Minesweeper': W + 'GAMES/WINMINE',
    'Tutorial': W + 'TUTOR', 'SysEdit': W + 'SYSEDIT',
    'ScreenSaver': SH + 'SCRNSAVE', 'OLE': 'WIN31/SDK/OLE', 'DDE': 'WIN31/SDK/DDEML',
}
# Parts of PlausibleOS with no original, and the guide for each. They have no
# source map rows and no command count, so they stay out of the area totals.
EXTRAS = {
    'Games': ('Original games', 'docs/GAMES.md'),
    'Browser': ('Janus Navigator and the webring', 'docs/WEBRING.md'),
    'Catalog': ('Apps and the Shareware catalog', 'docs/CATALOG.md'),
    'PDLNet': ('PDL Net', 'docs/PDLNET.md'),
}
SIZES = {'S': 'an evening', 'M': 'a weekend', 'L': 'longer than a weekend'}
LEVELS = {1: 'easy', 2: 'medium', 3: 'hard'}


def table(path, fields):
    with path.open(encoding='utf-8', newline='') as source:
        reader = csv.DictReader(source, delimiter='\t', strict=True)
        if tuple(reader.fieldnames or ()) != fields:
            raise ValueError(f'Unexpected columns in {path}')
        rows = list(reader)
    for line, row in enumerate(rows, 2):
        if None in row or None in row.values():
            raise ValueError(f'Incomplete row {line} in {path}')
    return rows


def audit():
    """Reuse the parser and validation in verify-source.py."""
    spec = importlib.util.spec_from_file_location('verify_source', ROOT / 'scripts/verify-source.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


# ---- original index -------------------------------------------------------

NOT_FUNCTIONS = {'if', 'while', 'for', 'switch', 'return', 'sizeof', 'else', 'do'}


def procedures(text, suffix):
    """Names of the procedures defined in one original file."""
    if suffix == '.ASM':
        found = re.findall(r'^[ \t]*(?:cProc(?:VDO)?[ \t]+([A-Za-z_]\w*)|([A-Za-z_]\w*)[ \t]+(?i:proc)\b)', text, re.M)
        return {a or b for a, b in found}
    pattern = (r'^[ \t]*(?:\w+[ \t*]+)*\**([A-Za-z_]\w*)[ \t\n]*\([^();{}]*\)\s*'
               r'(?:[A-Za-z_]\w*(?:[\w, \t*\[\]]|\(\*+[A-Za-z_]\w*\))*;\s*)*\{')
    return set(re.findall(pattern, text, re.M)) - NOT_FUNCTIONS


def menu_items(text):
    """Commands in a resource script as shipped. Every #ifdef counts as off."""
    text = re.sub(r'/\*.*?\*/', ' ', text, flags=re.S)
    popup, seen, out, live = '', set(), [], []
    for line in text.splitlines():
        test = re.match(r'\s*#\s*(ifdef|ifndef|if|else|endif)\b\s*(\S*)', line)
        if test:
            if test[1] == 'endif':
                live = live[:-1]
            elif test[1] == 'else':
                live = live[:-1] + [not live[-1]] if live else []
            else:
                live.append(test[1] == 'ifndef' or (test[1] == 'if' and test[2] != '0'))
        found = re.match(r'\s*(popup|menuitem)\s+"((?:""|[^"])*)"', line, re.I)
        if not found or not all(live):
            continue
        label = re.split(r'\\t|\\a|\t| {3,}', found[2])[0].strip()
        if found[1].lower() == 'popup':
            popup = plain(label)
        elif popup not in ('', 'info', 'debug') and plain(label) not in seen | {''} and label[0] != '<':
            seen.add(plain(label))
            out.append((popup, label))
    return out


def import_archive(root, archive):
    audit_ = audit()
    dirs = {str(Path(r['original_file']).parent) for r in audit_.load_map()}
    homes = tuple(sorted(HOMES.values()))
    import subprocess
    listing = subprocess.run(['bsdtar', '-tf', str(archive)], check=True, capture_output=True,
                             text=True).stdout.splitlines()
    sources = [n for n in listing if Path(n).suffix in ('.C', '.ASM')
               and (str(Path(n).parent) in dirs or n.startswith(homes)) and 'SLM.DIF' not in n]
    rcs = {a[4] for a in AREAS if a[4]}
    extra = {n for n in listing if Path(n).suffix in ('.RC', '.INC', '.RCV', '.DLG', '.MNU')
             and str(Path(n).parent) in {str(Path(r).parent) for r in rcs}}
    data = audit_.read_archive(archive, set(sources) | rcs | extra)

    def text(name):
        return data[name].decode('latin-1').replace('\r\n', '\n')

    with (root / BOARD / 'files.tsv').open('w', encoding='utf-8', newline='') as out:
        writer = csv.writer(out, delimiter='\t', lineterminator='\n')
        writer.writerow(('original_file', 'lines', 'procedures'))
        for name in sorted(sources):
            body = text(name)
            code = audit_.strip_comments(body) if name.endswith('.C') else body
            writer.writerow((name, body.count('\n'), len(procedures(code, Path(name).suffix))))
    with (root / BOARD / 'menus.tsv').open('w', encoding='utf-8', newline='') as out:
        writer = csv.writer(out, delimiter='\t', lineterminator='\n')
        writer.writerow(('area', 'popup', 'command'))
        for area, *_, rc in AREAS:
            if not rc:
                continue
            body = text(rc)
            # Some resource scripts keep the menu in an include file.
            for name in sorted(extra - {rc}):
                if Path(name).parent == Path(rc).parent and Path(name).name.lower() in body.lower():
                    body += '\n' + text(name)
            for popup, label in menu_items(body):
                writer.writerow((area, popup, label))
    print(f'Indexed {len(sources)} original files.')


# ---- today's Rust menus ---------------------------------------------------

def plain(label):
    label = re.split(r'\\t|\t', label)[0].replace('&', '').strip()
    return re.sub(r'\s+', ' ', label).rstrip('. ').lower()


def functions(text):
    """Bodies of the functions that return menus, by name."""
    out = {}
    for found in re.finditer(r'fn (\w+)\([^)]*\)\s*->\s*(?:Vec<)?(?:\w+::)*(?:Menu|Item)>?\s*\{', text):
        depth, at = 1, found.end()
        while depth and at < len(text):
            depth += {'{': 1, '}': -1}.get(text[at], 0)
            at += 1
        out[found[1]] = text[found.end():at]
    return out


def rust_menu(texts):
    """Labels a Rust app offers, mapped to True when they can be chosen."""
    found = {}
    for text in texts:
        for name, body in functions(text).items():
            found.setdefault(name, body)
    todo, used = [n for n in ('menus', 'app_menus') if n in found], []
    while todo:
        name = todo.pop()
        used.append(name)
        todo += [n for n in found if n not in used and n not in todo
                 and re.search(rf'\b{n}\(', found[name])]
    # USER turns Print on in the Mac session for an app with a print job.
    prints = any('fn print_job' in text for text in texts)
    # USER sends these three to the Help viewer from any menu titled Help, and
    # enables them whatever the app says. See open_menu in desktop/messages.rs.
    shared = {'contents', 'search for help on', 'how to use help'}
    labels = {}
    for name in used:
        body = found[name]
        for item in re.finditer(r'"((?:\\.|[^"\\])*)"(?:\s*,\s*"([^"]*)"\s*,?\s*\)\s*(\.enabled\(false\))?)?', body):
            key = plain(item[1])
            off = bool(item[3]) and key not in shared and not (item[2] == 'print' and prints)
            labels[key] = labels.get(key, False) or not off
    return labels


# ---- the board ------------------------------------------------------------

def load_curated(root):
    data = json.loads((root / BOARD / 'bounties.json').read_text(encoding='utf-8'))
    ids = [b['id'] for b in data['bounties']]
    if len(ids) != len(set(ids)):
        raise ValueError('Duplicate bounty id')
    areas = {a[0] for a in AREAS} | set(EXTRAS)
    for b in data['bounties']:
        where = f"bounty {b.get('id')}"
        if b['area'] not in areas:
            raise ValueError(f'Unknown area in {where}')
        if b['size'] not in SIZES or b['level'] not in LEVELS:
            raise ValueError(f'Unknown size or level in {where}')
        if not any(b.get(k) for k in ('commands', 'open_while', 'open_until', 'kind')):
            raise ValueError(f'No evidence that {where} is open')
        if b.get('first') and (b['size'] != 'S' or b['level'] != 1 or b['source']):
            raise ValueError(f'{where} is too big for a first port')
        for key in ('title', 'why', 'start', 'done'):
            if not b.get(key):
                raise ValueError(f'Missing {key} in {where}')
        for name in b['start']:
            if not (root / name).is_file():
                raise ValueError(f'{where} starts in {name}, which does not exist')
    return data


def build(root=ROOT):
    rows = audit().load_map() if root == ROOT else table(root / 'docs/SOURCE-MAP.tsv', audit().FIELDS)
    files = table(root / BOARD / 'files.tsv', ('original_file', 'lines', 'procedures'))
    menus = table(root / BOARD / 'menus.tsv', ('area', 'popup', 'command'))
    curated = load_curated(root)
    cache = {}

    def read(name):
        if name not in cache:
            path = root / name
            if not path.is_file():
                raise ValueError(f'{name} has moved. Update community/board/bounties.json or AREAS in scripts/bounties.py.')
            cache[name] = path.read_text(encoding='utf-8')
        return cache[name]

    kinds = re.search(r'pub enum Kind \{(.*?)\}', read('src/api.rs'), re.S)[1]
    kinds = set(re.findall(r'\w+', kinds))
    known = {a[0] for a in AREAS}
    areas = list(AREAS)
    for extra in dict.fromkeys(r['area'] for r in rows):
        if extra not in known:
            areas.append((extra, extra, C, [], None))

    # Original commands against today's menus.
    commands = {}
    for area, _, _, sources, _ in areas:
        wanted = [m for m in menus if m['area'] == area]
        if not wanted:
            continue
        have = rust_menu([read('src/' + s) for s in sources])
        for m in wanted:
            state = have.get(plain(m['command']))
            commands[area, plain(m['command'])] = dict(
                m, state='missing' if state is None else 'available' if state else 'disabled')
    unplanned = {}
    for item in curated['not_planned']:
        for name in item['commands']:
            key = item['area'], plain(name)
            if key not in commands:
                raise ValueError(f'Unknown command {key} in not_planned')
            unplanned[key] = item['reason']

    # Which bounties are still open?
    open_, closed, claimed = [], [], {}
    for b in curated['bounties']:
        evidence = []
        for name in b.get('commands', []):
            # One bounty can cover several apps: "Terminal:Contents".
            other, _, label = name.rpartition(':')
            key = other or b['area'], plain(label)
            if key not in commands:
                raise ValueError(f"Unknown command {key} in bounty {b['id']}")
            if key in claimed or key in unplanned:
                raise ValueError(f'{key} is listed twice')
            claimed[key] = b['id']
            if commands[key]['state'] != 'available':
                evidence.append(key)
        present = [w for w in b.get('open_while', []) if w['text'] in read(w['file'])]
        waiting = any(w['text'] not in read(w['file']) for w in b.get('open_until', []))
        absent = bool(b.get('kind')) and not kinds & set(b['kind']) \
            and not any(r['original_file'].startswith(HOMES[b['area']] + '/') for r in rows)
        item = {k: b[k] for k in ('id', 'area', 'title', 'why', 'start', 'done', 'size', 'level', 'source')}
        item.update(areas=list(dict.fromkeys([b['area']] + [a for a, _ in evidence])),
                    first=bool(b.get('first')), original=b.get('original', []),
                    commands=list(dict.fromkeys(commands[k]['command'].replace('&', '') for k in evidence)))
        (open_ if evidence or present or waiting or absent else closed).append(item)
    loose = [f'{a}: {commands[a, c]["command"]}' for a, c in commands
             if commands[a, c]['state'] != 'available' and (a, c) not in claimed and (a, c) not in unplanned]
    whole = {b['area'] for b in curated['bounties'] if b.get('kind')}
    loose = [x for x in loose if x.split(':')[0] not in whole]
    if loose:
        raise ValueError('Commands with no bounty and no not_planned entry:\n  ' + '\n  '.join(loose))

    # Original procedures by directory. One procedure can back several rows.
    mapped = defaultdict(set)
    for r in rows:
        mapped[r['original_file']].add(r['original_symbol'])
    index = {f['original_file']: f for f in files}
    lost = sorted(set(mapped) - set(index))
    if lost:
        raise ValueError('Original files missing from the index. Run --import: ' + ', '.join(lost))
    folders = defaultdict(Counter)
    for name, f in index.items():
        c = folders[str(Path(name).parent)]
        c['files'] += 1
        c['lines'] += int(f['lines'])
        # A mapped assembly label can be a procedure the counter cannot see.
        c['procedures'] += max(int(f['procedures']), len(mapped[name]))
        c['mapped'] += len(mapped[name])
        c['mapped_files'] += bool(mapped[name])
        c['rows'] += sum(r['original_file'] == name for r in rows)

    result = []
    for area, name, group, _, _ in areas:
        mine = [r for r in rows if r['area'] == area]
        states = Counter(c['state'] for (a, k), c in commands.items() if a == area and (a, k) not in unplanned)
        left = [b['id'] for b in open_ if area in b['areas']]
        home = HOMES.get(area)
        size = Counter()
        if home:
            for folder, c in folders.items():
                if (folder + '/').startswith(home + '/'):
                    size.update(c)
        built = bool(mine) or any(b.get('kind') and b['area'] == area and kinds & set(b['kind'])
                                  for b in curated['bounties'])
        result.append({
            'area': area, 'name': name, 'group': group,
            'status': 'not planned' if not built and not left and any(a == area for a, _ in unplanned)
                      else 'unported' if not built else 'partial' if left
                      else 'as needed' if group == C else 'ported',
            'rows': len(mine),
            'rust_files': sorted({r['rust_file'] for r in mine}),
            'original_files': sorted({r['original_file'] for r in mine}),
            'commands': {'original': sum(states.values()), **{k: states[k] for k in ('available', 'disabled', 'missing')},
                         'not_planned': sum(a == area for a, _ in unplanned)},
            'original_lines': size['lines'], 'original_procedures': size['procedures'],
            'open': left,
        })
    board = {
        'source_map_rows': len(rows),
        'original_procedures_mapped': sum(len(v) for v in mapped.values()),
        'totals': dict(Counter(a['status'] for a in result)),
        'areas': result,
        'extras': [{'area': k, 'name': name, 'guide': guide, 'open': [b['id'] for b in open_ if b['area'] == k]}
                   for k, (name, guide) in EXTRAS.items()],
        'folders': [{'folder': k, **{f: folders[k][f] for f in ('files', 'mapped_files', 'lines', 'procedures', 'mapped', 'rows')}}
                    for k in sorted(folders)],
        'bounties': open_,
        'closed': [{'id': b['id'], 'title': b['title']} for b in closed],
        'not_planned': [{'area': i['area'], 'commands': [c.replace('&', '') for c in i['commands']],
                         'reason': i['reason']} for i in curated['not_planned']],
    }
    reconcile(board, rows)
    return board


def reconcile(board, rows):
    """Refuse to write a board that disagrees with SOURCE-MAP.tsv."""
    total = len(rows)
    counts = Counter(r['area'] for r in rows)
    if sum(a['rows'] for a in board['areas']) != total:
        raise ValueError('Area rows do not add up to the source map')
    if any(a['rows'] != counts[a['area']] for a in board['areas']):
        raise ValueError('An area count disagrees with the source map')
    if sum(f['rows'] for f in board['folders']) != total:
        raise ValueError('Folder rows do not add up to the source map')
    pairs = {(r['original_file'], r['original_symbol']) for r in rows}
    if not sum(f['mapped'] for f in board['folders']) == board['original_procedures_mapped'] == len(pairs):
        raise ValueError('Mapped procedures do not add up to the source map')
    for a in board['areas']:
        c = a['commands']
        if c['original'] != c['available'] + c['disabled'] + c['missing']:
            raise ValueError(f"Menu commands do not add up for {a['name']}")


def cell(text):
    return str(text).replace('|', '\\|')


def markdown(board):
    names = {a['area']: a['name'] for a in board['areas'] + board['extras']}
    totals = board['totals']
    first = [b for b in board['bounties'] if b['first']]
    o = ['# Port bounty board', '',
         '<!-- Generated by scripts/bounties.py. Edit community/board/bounties.json and run it again. -->', '',
         f"Of {len(board['areas'])} areas, {totals.get('ported', 0)} are ported, {totals.get('partial', 0)} are partial and "
         f"nobody has started on {totals.get('unported', 0)}. We don't plan to port {totals.get('not planned', 0)}. The other {totals.get('as needed', 0)} are system code we translate as needed. "
         f"There are {len(board['bounties'])} open bounties, and {len(first)} of them make a good first port.", '',
         'A bounty is a piece of work with a known end. No money changes hands. To claim one, open a port request '
         'issue with its number so two people do not build the same dialog. '
         '[CONTRIBUTING.md](../CONTRIBUTING.md) covers the build, the tests and the pull request.', '',
         '## Good first ports', '',
         'Each of these fits in an evening and needs nothing outside this repo.', '',
         '| Bounty | App | Start in |', '|---|---|---|']
    for b in first:
        o.append(f"| [{b['id']}](#{b['id'].lower()}) {cell(b['title'])} | {', '.join(names[x] for x in b['areas'])} | {links(b['start'][:1])} |")
    o += ['', '## Where each area stands', '',
          f"The source map has {board['source_map_rows']} rows. Each row ties one Rust function to one original "
          'procedure, and the rows column below adds up to that number. Commands counts the original menu commands '
          'you can choose in the Rust app today. It leaves out the ones under [Not planned](#not-planned).', '',
          '**Ported** means no open bounty. It does not mean every branch of the original is there. '
          '**Partial** means at least one bounty is open. **Unported** means nobody has started. '
          '**As needed** covers the system layers, where we translate a procedure when an app calls for it. '
          '**Not planned** means something of ours took its place.', '']
    for group in (A, S, C):
        rows = [a for a in board['areas'] if a['group'] == group]
        o += [f'### {group}', '', '| Area | Status | Rows | Commands | Open bounties |', '|---|---|--:|--:|---|']
        for a in rows:
            c = a['commands']
            share = f"{c['available']} of {c['original']}" if c['original'] else ''
            o.append(f"| {a['name']} | {a['status']} | {a['rows']} | {share} | "
                     + ', '.join(f'[{i}](#{i.lower()})' for i in a['open']) + ' |')
        o += [f"| Total |  | {sum(a['rows'] for a in rows)} | "
              f"{sum(a['commands']['available'] for a in rows)} of {sum(a['commands']['original'] for a in rows)} |  |"
              if any(a['commands']['original'] for a in rows)
              else f"| Total |  | {sum(a['rows'] for a in rows)} |  |  |", '']
    o += ['### New for PlausibleOS', '',
          'Windows 3.1 had none of these, so they have no rows to count. You do not need a bounty to add your own '
          'page to the ring or your own app to the catalog. Follow the guide and open a pull request.', '',
          '| Area | Guide | Open bounties |', '|---|---|---|']
    for a in board['extras']:
        o.append(f"| {a['name']} | {links([a['guide']])} | " + ', '.join(f'[{i}](#{i.lower()})' for i in a['open']) + ' |')
    o += ['', '## Open bounties', '',
          'Size S is an evening, M is a weekend and L is longer. Those are guesses from the size of the original '
          'code and of similar work in this tree. "Original source" says whether you need your own copy of the '
          'Windows 3.1 source to do the job properly.', '']
    for b in board['bounties']:
        o += [f"<a id=\"{b['id'].lower()}\"></a>", '', f"### {b['id']} {b['title']}", '',
              f"{', '.join(names[x] for x in b['areas'])}. Size {b['size']}, {LEVELS[b['level']]}. "
              f"Original source {'needed' if b['source'] else 'not needed'}."
              + (' Good first port.' if b['first'] else ''), '', b['why'], '']
        if b['commands']:
            o += [f"Commands to add: {', '.join('`' + c + '`' for c in b['commands'])}.", '']
        o += [f"Start in {links(b['start'])}."
              + (f" The original is {', '.join('`' + f + '`' for f in b['original'])}." if b['original'] else ''),
              '', f"Done when {b['done']}", '']
    o += ['## Original code by folder', '',
          'The second list of gaps, for people with the source open. Procedures is a count of definitions in the '
          'original files. Mapped is how many of them have a row in the source map. An unmapped procedure is not '
          'always a missing feature. Plenty of them manage segments, DLLs and far pointers that a Rust app never '
          'needs.', '',
          '| Folder | Files | Lines | Procedures | Mapped | Rows |', '|---|--:|--:|--:|--:|--:|']
    for f in board['folders']:
        o.append(f"| `{f['folder']}` | {f['files']} | {f['lines']:,} | {f['procedures']:,} | {f['mapped']} | {f['rows']} |")
    o.append('| Total | ' + ' | '.join(f"{sum(f[k] for f in board['folders']):,}"
                                        for k in ('files', 'lines', 'procedures', 'mapped', 'rows')) + ' |')
    o += ['', '## Not planned', '',
          'These original commands have no job on a Mac, would do damage there, or belong to a program we replaced. If you disagree, open an app '
          'idea issue and make the case.', '', '| App | Commands | Why |', '|---|---|---|']
    for i in board['not_planned']:
        o.append(f"| {names[i['area']]} | {', '.join(i['commands'])} | {cell(i['reason'])} |")
    if board['closed']:
        o += ['', '## Closed', ''] + [f"* {b['id']} {b['title']}" for b in board['closed']]
    return '\n'.join(o) + '\n'


def links(paths):
    return ', '.join(f'[{p}](../{p})' for p in paths)


def outputs(root=ROOT):
    board = build(root)
    return {OUT_MD: markdown(board), OUT_JSON: json.dumps(board, indent=1, ensure_ascii=False) + '\n'}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--check', action='store_true', help='fail if the committed board is stale')
    parser.add_argument('--import', dest='archive', type=Path, metavar='WIN31.7z',
                        help='refresh the original index from a local archive')
    args = parser.parse_args()
    try:
        if args.archive:
            import_archive(ROOT, args.archive.expanduser())
            return 0
        made = outputs()
        stale = [str(p) for p, text in made.items()
                 if not (ROOT / p).is_file() or (ROOT / p).read_text(encoding='utf-8') != text]
        if args.check:
            if stale:
                raise ValueError('Run python3 scripts/bounties.py. Stale: ' + ', '.join(stale))
        else:
            for path, text in made.items():
                (ROOT / path).write_text(text, encoding='utf-8')
    except (OSError, ValueError, KeyError) as exc:
        print(f'Bounty board failed: {exc}', file=sys.stderr)
        return 1
    board = json.loads(made[OUT_JSON])
    print(f"{board['source_map_rows']} source map rows across {len(board['areas'])} areas. "
          f"{len(board['bounties'])} open bounties, {len(board['closed'])} closed.")
    return 0


if __name__ == '__main__':
    sys.exit(main())
