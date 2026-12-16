#!/usr/bin/env python3
"""Synthetic source-data checks; this test never performs acquisition."""
import copy
import csv
import pathlib
import runpy
import unittest

HERE = pathlib.Path(__file__).parent
CHECK = runpy.run_path(str(HERE / 'acquire-materials.py'))['validate_locations']
with (HERE / 'N1-TL1-archives.tsv').open(encoding='ascii') as f:
    ROWS = list(csv.DictReader(f, delimiter='\t'))
with (HERE / 'N1-TL1-locations.tsv').open(encoding='ascii') as f:
    LOCATIONS = list(csv.DictReader(f, delimiter='\t'))


class FixedLocations(unittest.TestCase):
    def test_complete_table(self):
        CHECK(ROWS, LOCATIONS)

    def test_missing_duplicate_reordered(self):
        for locations in (LOCATIONS[:-1], [LOCATIONS[0]] + LOCATIONS[:-1],
                          list(reversed(LOCATIONS))):
            with self.subTest(count=len(locations)), self.assertRaises(ValueError):
                CHECK(ROWS, locations)

    def test_path_substitution_and_traversal(self):
        for value in ('pool/main/b/binutils/../different.deb',
                      '/pool/main/b/binutils/binutils-common.deb',
                      'pool/main/b/binutils/other.deb',
                      'https://other.example/object.deb'):
            locations = copy.deepcopy(LOCATIONS)
            locations[0]['snapshot_path'] = value
            with self.subTest(value=value), self.assertRaises(ValueError):
                CHECK(ROWS, locations)


if __name__ == '__main__':
    unittest.main()
