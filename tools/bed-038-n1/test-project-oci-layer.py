#!/usr/bin/env python3
"""Synthetic projection-only checks; no archive is extracted."""
from pathlib import Path
import runpy
import unittest

check = runpy.run_path(str(Path(__file__).with_name('project-oci-layer.py')))['check_projection']


class OciLayer(unittest.TestCase):
    def test_unrelated_regular_and_directory(self):
        check({'work': {'type': 'directory'}, 'usr': {'type': 'directory'},
               'usr/bin': {'type': 'directory'}, 'usr/bin/tool': {'type': 'regular'}})

    def test_checkout_and_ancestor_rejected(self):
        for value in ({'work/bowfin': {'type': 'directory'}},
                      {'work/bowfin/a': {'type': 'regular'}},
                      {'work': {'type': 'symlink', 'target': '/tmp'}},
                      {'x': {'type': 'regular', 'hardlink_target': 'work/bowfin/a'}}):
            with self.subTest(value=value), self.assertRaises(ValueError): check(value)

    def test_symlink_ancestor_rejected(self):
        with self.assertRaises(ValueError):
            check({'x': {'type': 'symlink', 'target': '/work/bowfin'}, 'x/a': {'type': 'regular'}})


if __name__ == '__main__':
    unittest.main()
