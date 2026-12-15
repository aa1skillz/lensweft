#!/usr/bin/env python3
"""Run with the extracted R3.1 master root as the only argument."""

import argparse
import json
import subprocess
import sys
import unicodedata
import unittest
from pathlib import Path

from r3_lookup import Catalog, TAXONOMY_PATH


class TitleTests(unittest.TestCase):
    def test_nonblank_localized_titles(self):
        taxonomy = json.loads((self.kit_root / TAXONOMY_PATH).read_text(encoding='utf-8'))
        for section in ('groups', 'entries'):
            for item in taxonomy[section]:
                for locale in ('en-US', 'vi-VN'):
                    with self.subTest(section=section, item_id=item['id'], locale=locale):
                        titles = item.get('title')
                        self.assertIsInstance(titles, dict)
                        title = titles.get(locale)
                        self.assertIsInstance(title, str)
                        self.assertTrue(title.strip(), 'blank localized title')


class LookupTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.catalog = Catalog(cls.kit_root)

    def test_every_original_id_resolves_by_id_and_search(self):
        definitions_path = self.kit_root / 'baseline-reference/action-definitions/definitions.json'
        definitions = json.loads(definitions_path.read_text(encoding='utf-8'))
        actions = {action['id']: 'action' for action in definitions['actions']}
        controls = {f"control.{item['kind']}": item['kind'] for item in definitions['structural_items']}
        self.assertEqual(len(actions), 152)
        self.assertEqual(len(controls), 10)

        taxonomy = json.loads((self.kit_root / TAXONOMY_PATH).read_text(encoding='utf-8'))
        expected = actions | controls
        self.assertCountEqual((item['id'] for item in taxonomy['entries']), expected.keys())
        for item in taxonomy['entries']:
            item_id = item['id']
            for locale in ('en-US', 'vi-VN'):
                with self.subTest(item_id=item_id, locale=locale):
                    result = self.catalog.lookup(item_id, locale)
                    self.assertEqual(result['id'], item_id)
                    self.assertEqual(result['kind'], expected[item_id])
                    self.assertEqual(result['title'], item['title'][locale])
                    self.assertEqual(self.catalog.search(item_id, locale)[0], result)

    def test_excel_shared_alias_survives_vietnamese_normalization(self):
        for locale in ('en-US', 'vi-VN'):
            expected = self.catalog.search('doc excel', locale)
            for query in ('ĐỌC EXCEL', '  DOC   Excel ', unicodedata.normalize('NFD', 'đọc excel')):
                with self.subTest(locale=locale, query=query):
                    self.assertEqual(self.catalog.search(query, locale), expected)
            self.assertEqual({entry['id'] for entry in expected[:2]}, {
                'excel.read_file', 'excel.read_range',
            })
            self.assertEqual({entry['subgroup'] for entry in expected[:2]}, {
                'excel_file', 'excel_office',
            })

    def test_wait_shared_alias_keeps_both_adapter_domains(self):
        for locale in ('en-US', 'vi-VN'):
            matches = self.catalog.search('wait for element', locale)
            self.assertCountEqual([(entry['id'], entry['group']) for entry in matches], [
                ('desktop.wait', 'desktop'),
                ('browser.wait', 'browser'),
            ])
        self.assertEqual(self.catalog.search('cho doi tuong web')[0]['id'], 'browser.wait')

    def test_r3_search_examples_in_both_display_locales(self):
        examples = {
            'ImageClick': 'image.click',
            'read spreadsheet': 'excel.read_file',
            'doc vung excel': 'excel.read_range',
            'click button': 'desktop.click',
            'click website': 'browser.click',
            'VLOOKUP': 'data.join',
            'Python': 'script.python',
            'nhap hang doi': 'queue.enqueue_many',
        }
        for query, item_id in examples.items():
            for locale in ('en-US', 'vi-VN'):
                with self.subTest(query=query, locale=locale):
                    self.assertEqual(self.catalog.search(query, locale)[0]['id'], item_id)

    def test_category_search_and_empty_results(self):
        matches = self.catalog.search('dieu khien luong')
        self.assertEqual(len(matches), 10)
        self.assertTrue(all(entry['group'] == 'flow' for entry in matches))
        self.assertEqual(self.catalog.search('   '), [])
        self.assertEqual(self.catalog.search('no-such-catalog-entry'), [])

    def test_cli_search_lookup_and_unknown_id(self):
        cli = [sys.executable, str(Path(__file__).with_name('r3_lookup.py')),
               '--kit-root', str(self.kit_root), '--locale', 'vi-VN']
        result = subprocess.run([*cli, '--id', 'control.if'], capture_output=True, text=True, check=True)
        self.assertEqual(json.loads(result.stdout)['title'], 'Nếu / Nếu không')
        result = subprocess.run([*cli, '--search', 'doc excel'], capture_output=True, text=True, check=True)
        self.assertEqual(json.loads(result.stdout), self.catalog.search('doc excel', 'vi-VN'))
        result = subprocess.run([*cli, '--id', 'CONTROL.IF'], capture_output=True, text=True)
        self.assertEqual(result.returncode, 2)
        self.assertIn('unknown catalog ID', result.stderr)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('kit_root', type=Path)
    LookupTests.kit_root = TitleTests.kit_root = parser.parse_args().kit_root
    unittest.main(argv=[sys.argv[0]], verbosity=2)
