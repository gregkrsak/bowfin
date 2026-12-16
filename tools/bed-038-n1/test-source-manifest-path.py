#!/usr/bin/env python3
"""Synthetic pathname checks; does not run N1 or touch /work."""
import pathlib
import runpy
import unittest

VALID = runpy.run_path(str(pathlib.Path(__file__).with_name('make-source-manifest.py')))['valid_output_path']


class OutputPath(unittest.TestCase):
    def test_direct_child(self):
        self.assertTrue(VALID(pathlib.Path('/work/n1/orchestration/evidence/source.tsv')))

    def test_traversal_nested_and_outside(self):
        for name in ('/work/n1/orchestration/evidence/../source',
                     '/work/n1/orchestration/evidence/subdir/source',
                     '/work/n1/orchestration/evidence2/source',
                     'work/n1/orchestration/evidence/source',
                     '/work/n1/orchestration/evidence/source\nname'):
            with self.subTest(name=name):
                self.assertFalse(VALID(pathlib.Path(name)))


if __name__ == '__main__':
    unittest.main()
