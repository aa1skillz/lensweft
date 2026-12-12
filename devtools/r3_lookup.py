#!/usr/bin/env python3
"""Offline lookup over the R3 presentation taxonomy in an external R3.1 kit."""

import argparse
import json
import unicodedata
from dataclasses import dataclass
from pathlib import Path


TAXONOMY_PATH = Path('baseline-reference/ux-r3/contracts/action-taxonomy.json')


def normalize(text):
    folded = unicodedata.normalize('NFD', text.casefold()).replace('đ', 'd')
    return ' '.join(''.join(c for c in folded if unicodedata.category(c) != 'Mn').split())


@dataclass(frozen=True)
class SearchEntry:
    item: dict
    titles: tuple[str, ...]
    aliases: frozenset[str]
    searchable: str
    hint: str

    def rank(self, query, terms):
        if query in self.titles:
            return 0
        if any(title.startswith(query) for title in self.titles):
            return 1
        if query in self.aliases:
            return 2
        if all(term in self.searchable for term in terms):
            return 3
        if all(term in self.searchable or term in self.hint for term in terms):
            return 4
        return None


class Catalog:
    def __init__(self, kit_root):
        taxonomy = json.loads((kit_root / TAXONOMY_PATH).read_text(encoding='utf-8'))
        if taxonomy['version'] != 3:
            raise ValueError('expected R3 action taxonomy (version 3)')
        self.groups = {group['id']: group for group in taxonomy['groups']}
        self.subgroups = taxonomy['subgroups']
        self._by_id = {}
        for item in taxonomy['entries']:
            item_id = item['id']
            if item_id in self._by_id:
                raise ValueError(f'duplicate taxonomy ID: {item_id}')
            group = self.groups[item['group']]
            titles = tuple(normalize(title) for title in item['title'].values())
            aliases = frozenset(normalize(alias) for alias in item['aliases'])
            path = normalize(' '.join([
                group['section'], group['id'], *group['title'].values(),
                item['subgroup'], self.subgroups.get(item['subgroup'], ''),
            ]))
            self._by_id[item_id] = SearchEntry(
                item, titles, aliases,
                ' '.join((normalize(item_id), *titles, path, *sorted(aliases))),
                normalize(item['hint']),
            )

    def lookup(self, item_id, locale='en-US'):
        return self._result(self._by_id[item_id].item, locale)

    def search(self, text, locale='en-US'):
        query = normalize(text)
        if not query:
            return []
        terms = query.split()
        matches = []
        for entry in self._by_id.values():
            rank = entry.rank(query, terms)
            if rank is not None:
                matches.append((rank, self._result(entry.item, locale)))
        matches.sort(key=lambda match: (
            match[0], normalize(match[1]['title']), match[1]['id'],
        ))
        return [result for _, result in matches]

    def _result(self, item, locale):
        group = self.groups[item['group']]
        subgroup = item['subgroup']
        return {
            'id': item['id'],
            'kind': item['kind'],
            'title': item['title'][locale],
            'group': group['id'],
            'group_title': group['title'][locale],
            'subgroup': subgroup,
            'subgroup_title': self.subgroups.get(subgroup, group['title'][locale]),
        }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--kit-root', required=True, type=Path, help='extracted R3.1 master root')
    parser.add_argument('--locale', choices=('en-US', 'vi-VN'), default='en-US')
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument('--id', help='look up a case-sensitive stable ID')
    mode.add_argument('--search', help='search titles, aliases and categories in EN/VI')
    args = parser.parse_args()
    try:
        catalog = Catalog(args.kit_root)
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.error(f'cannot load R3 taxonomy: {error}')

    if args.id is not None:
        try:
            result = catalog.lookup(args.id, args.locale)
        except KeyError:
            parser.error(f'unknown catalog ID: {args.id}')
    else:
        result = catalog.search(args.search, args.locale)
    print(json.dumps(result, ensure_ascii=False, indent=2))


if __name__ == '__main__':
    main()
