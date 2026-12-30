#!/usr/bin/env python3
"""Tests for bounties.py. Run python3 scripts/test_bounties.py.

They read the current checkout and small invented menus. They need no archive,
no network and no packages.
"""

from collections import Counter
import csv
import json
from pathlib import Path
import re
import sys
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import bounties  # noqa: E402

ROOT = bounties.ROOT


class Board(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.board = bounties.build()
        # Count the map without the code under test.
        with (ROOT / 'docs/SOURCE-MAP.tsv').open(encoding='utf-8', newline='') as source:
            cls.rows = list(csv.DictReader(source, delimiter='\t'))

    def test_every_source_map_row_is_counted_once(self):
        lines = (ROOT / 'docs/SOURCE-MAP.tsv').read_text(encoding='utf-8').splitlines()
        total = len(lines) - 1
        self.assertEqual(total, len(self.rows))
        self.assertEqual(total, self.board['source_map_rows'])
        self.assertEqual(total, sum(a['rows'] for a in self.board['areas']))
        self.assertEqual(total, sum(f['rows'] for f in self.board['folders']))
        areas = Counter(r['area'] for r in self.rows)
        self.assertEqual(areas, Counter({a['area']: a['rows'] for a in self.board['areas'] if a['rows']}))

    def test_markdown_totals_match_the_map(self):
        text = bounties.markdown(self.board)
        totals = [int(n) for n in re.findall(r'^\| Total \|  \| (\d+) \|', text, re.M)]
        self.assertEqual(3, len(totals))
        self.assertEqual(len(self.rows), sum(totals))

    def test_every_missing_command_has_an_owner(self):
        for area in self.board['areas']:
            c = area['commands']
            if c['disabled'] + c['missing']:
                self.assertTrue(area['open'], area['name'])

    def test_extras_stay_out_of_the_port_totals(self):
        areas = {a['area'] for a in self.board['areas']}
        self.assertEqual(set(), areas & set(bounties.EXTRAS))
        self.assertEqual(len(areas), sum(self.board['totals'].values()))
        listed = [i for a in self.board['areas'] + self.board['extras'] for i in a['open']]
        self.assertEqual({b['id'] for b in self.board['bounties']}, set(listed))

    def test_a_replaced_program_is_not_unported(self):
        status = {a['area']: a['status'] for a in self.board['areas']}
        self.assertEqual('not planned', status['Solitaire'])
        self.assertEqual('unported', status['SysEdit'])

    def test_links_and_anchors_resolve(self):
        text = bounties.markdown(self.board)
        anchors = set(re.findall(r'<a id="(\w+)"></a>', text))
        self.assertEqual(set(), set(re.findall(r'\]\(#(b\d+)\)', text)) - anchors)
        for link in set(re.findall(r'\]\(\.\./([^)#]+)\)', text)):
            self.assertTrue((ROOT / link).exists(), link)

    def test_first_ports_need_nothing_outside_the_repo(self):
        first = [b for b in self.board['bounties'] if b['first']]
        for b in first:
            self.assertEqual(('S', 1, False), (b['size'], b['level'], b['source']), b['id'])

    def test_output_is_repeatable_json(self):
        a, b = bounties.outputs(), bounties.outputs()
        self.assertEqual(a, b)
        self.assertEqual(self.board, json.loads(a[bounties.OUT_JSON]))

    def test_a_wrong_count_is_refused(self):
        with self.assertRaises(ValueError):
            bounties.reconcile(self.board, self.rows[1:])


class Menus(unittest.TestCase):
    def test_rust_menu_states(self):
        labels = bounties.rust_menu(['''
            fn menus(&self) -> Vec<Menu> {
                vec![("&File", vec![
                    Item::new("&Open...\\tCtrl+O", "open"),
                    Item::new("&Print...", "print").enabled(false),
                    Item::new("&Link", "link")
                        .enabled(false),
                    Item::new("&Cut", "cut").enabled(selected),
                ]), help("&About...")]
            }
            fn help(about: &'static str) -> Menu {
                ("&Help", vec![Item::new("&Search for Help on...", "find").enabled(false)])
            }
            fn unused() -> Menu { ("&Edit", vec![Item::new("&Paste", "paste")]) }
        '''])
        self.assertTrue(labels['open'])
        self.assertTrue(labels['cut'])
        self.assertFalse(labels['link'])
        self.assertFalse(labels['print'])
        self.assertTrue(labels['search for help on'])
        self.assertNotIn('paste', labels)

    def test_print_counts_when_the_app_can_print(self):
        labels = bounties.rust_menu(['''
            fn menus(&self) -> Vec<Menu> { vec![("&File", vec![
                Item::new("&Print...", "print").enabled(false)])] }
            fn print_job(&self) -> Result<PrintJob, String> { todo!() }
        '''])
        self.assertTrue(labels['print'])

    def test_resource_menus_skip_code_that_never_shipped(self):
        found = bounties.menu_items('''
            POPUP "&File"
                MENUITEM "&Open...\\tEnter", 1
                MENUITEM SEPARATOR
            #if 0
                MENUITEM "&Gone", 2
            #else
                MENUITEM "&Kept", 3
            #endif
            #ifdef DEBUG
                MENUITEM "Crash", 4
            #endif
            popup "&Edit"
                menuitem "Se&nd        Ctrl+Shift+Ins", 5
        ''')
        self.assertEqual([('file', '&Open...'), ('file', '&Kept'), ('edit', 'Se&nd')], found)

    def test_procedures(self):
        self.assertEqual({'One', 'Two'}, bounties.procedures(
            'int One(a)\nint a;\n{\n  if (a) {\n  }\n}\nvoid FAR PASCAL Two(HWND h)\n{\n}\nint Three(int);\n', '.C'))
        self.assertEqual({'alpha', 'beta'}, bounties.procedures(
            'cProc alpha,<PUBLIC,FAR>\nbeta proc near\nlabel:\n', '.ASM'))


if __name__ == '__main__':
    unittest.main()
