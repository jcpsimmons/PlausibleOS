"""Pack guide.txt into help/topics.bin, the format of src/help/topics/read.rs.

    python3 assets/pdl/source/guide.py
"""
from pathlib import Path
from struct import pack
import re

HERE = Path(__file__).resolve().parent
BOLD, LARGE, LINK, POPUP = 1, 4, 32, 64
INLINE = re.compile(r'\*([^*\n ][^*\n]*?)\*(?![\w.])|\[([^\]>]+)>(>?)([^\]]+)\]')


def parse(text):
    books = []
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith('#'):
            continue
        if line.startswith('== '):
            name, title, *words = [s.strip() for s in line[3:].split('|')]
            topic = {'id': name, 'title': title, 'lines': []}
            topic['words'] = [w.strip() for w in words[0].split(',')] if words else []
            books[-1]['topics'].append(topic)
        elif line.startswith('= '):
            name, title = [s.strip() for s in line[2:].split('|')]
            books.append({'id': name, 'title': title, 'topics': []})
        else:
            books[-1]['topics'][-1]['lines'].append(line)
    return books


class Packer:
    def __init__(self, books):
        self.books, self.data = books, bytearray(b'RHL1')
        self.index = {(b['id'], t['id']): i for b in books for i, t in enumerate(b['topics'])}

    def words(self, *values):
        self.data += pack(f'<{len(values)}h', *values)

    def string(self, s):
        raw = s.encode()
        self.data += pack('<H', len(raw)) + raw

    def run(self, text, flags=0, link=None):
        self.data.append(flags | (LINK if link else 0))
        self.string(text)
        if link:
            self.string(link[0])
            self.words(self.index[link])

    def paragraph(self, runs, left=8, first=0, before=0, after=6, tabs=()):
        self.words(left, 12, first, before, after)
        self.data.append(0)
        self.words(len(tabs), *tabs, len(runs))
        for run in runs:
            self.run(*run)

    def inline(self, text, book):
        runs, at = [], 0
        for m in INLINE.finditer(text):
            if m.start() > at:
                runs.append((text[at:m.start()],))
            if m[1]:
                runs.append((m[1], BOLD))
            else:
                home, _, name = m[4].rpartition('/')
                target = ('glossary', m[4]) if m[3] else (home or book, name)
                runs.append((m[2], POPUP if m[3] else 0, target))
            at = m.end()
        if at < len(text):
            runs.append((text[at:],))
        return runs

    def topic(self, book, t):
        self.string(t['id'])
        self.string(t['title'])
        self.words(len(t['words']))
        for w in t['words']:
            self.string(w)
        contents = t is book['topics'][0] and book['id'] != 'glossary'
        others = book['topics'][1:] if contents else []
        self.words(1 + len(t['lines']) + len(others) + bool(others))
        self.paragraph([(t['title'], BOLD | LARGE)], before=10, after=10)
        for i, line in enumerate(t['lines']):
            row = ' :: ' in line
            # Close up the rows of a table and open a gap below the last.
            more = row and i + 1 < len(t['lines']) and ' :: ' in t['lines'][i + 1]
            if row:
                key, action = line.split(' :: ', 1)
                runs = [(key, BOLD), ('\t',), *self.inline(action, book['id'])]
                self.paragraph(runs, left=124, first=-108, after=2 if more else 8, tabs=(124,))
            elif line.startswith('- '):
                self.paragraph(self.inline(line[2:], book['id']), left=24, after=4)
            else:
                self.paragraph(self.inline(line, book['id']))
        if others:
            self.paragraph([('Topics', BOLD)], before=6, after=4)
            for other in others:
                self.paragraph([(other['title'], 0, (book['id'], other['id']))], left=24, after=4)

    def library(self):
        self.words(len(self.books))
        for b in self.books:
            self.string(b['id'])
            self.string(b['title'])
            self.words(0, len(b['topics']))
            for t in b['topics']:
                self.topic(b, t)
        self.words(0)
        return bytes(self.data)


if __name__ == '__main__':
    books = parse((HERE / 'guide.txt').read_text())
    (HERE.parent / 'help/topics.bin').write_bytes(Packer(books).library())
    print(len(books), 'books,', sum(len(b['topics']) for b in books), 'topics')
