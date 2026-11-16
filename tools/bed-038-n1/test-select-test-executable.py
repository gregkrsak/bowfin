#!/usr/bin/env python3
"""Synthetic tests for Cargo-JSON selection; launches no Rust/native code."""
import json
from pathlib import Path
import runpy
import unittest

SELECT = runpy.run_path(str(Path(__file__).with_name('select-test-executable.py')))['select']


def artifact(profile='dev'):
    output = 'debug' if profile == 'dev' else 'release'
    return {'reason': 'compiler-artifact', 'target': {'name': 'bed_038_n1', 'kind': ['test']},
            'profile': {'test': True}, 'executable':
            f'/work/target/{profile}/x86_64-unknown-linux-gnu/{output}/deps/bed_038_n1-0123456789abcdef'}


def encode(*records):
    return b''.join((json.dumps(record) + '\n').encode() for record in records)


class Selection(unittest.TestCase):
    def test_exact_profiles_and_unrelated_records(self):
        for profile in ('dev', 'release'):
            expected = artifact(profile)
            self.assertEqual(SELECT(encode({'reason': 'build-finished'}, expected), profile), expected['executable'])

    def test_missing_duplicate_or_invalid_target(self):
        item = artifact()
        for data in (encode({'reason': 'build-finished'}), encode(item, item),
                     encode(dict(item, target=None)),
                     encode(dict(item, target={'name': 'bed_038_n1', 'kind': ['bin']})),
                     encode(dict(item, profile={'test': False}))):
            with self.subTest(data=data), self.assertRaises(ValueError):
                SELECT(data, 'dev')

    def test_paths_and_framing(self):
        item = artifact()
        for value in (None, '', '/tmp/bed_038_n1-0123456789abcdef',
                      item['executable'].replace('debug', 'release'),
                      item['executable'] + '/..'):
            with self.subTest(value=value), self.assertRaises(ValueError):
                SELECT(encode(dict(item, executable=value)), 'dev')
        for data in (encode(item).rstrip(b'\n'), b'{"reason":"a","reason":"b"}\n',
                     b'{"reason":"build-finished","value":NaN}\n'):
            with self.subTest(data=data), self.assertRaises(ValueError):
                SELECT(data, 'dev')


if __name__ == '__main__':
    unittest.main()
