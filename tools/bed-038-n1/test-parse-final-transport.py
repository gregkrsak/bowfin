#!/usr/bin/env python3
"""Synthetic routing checks for offline parsing; no tools or products run."""
import contextlib
import io
import json
from pathlib import Path
import runpy
import sys
import unittest

MODULE = runpy.run_path(str(Path(__file__).with_name('parse-final-transport.py')))
MAIN, RECORD, FINAL = MODULE['main'], MODULE['RECORD'], MODULE['FINAL']


class FinalTransportRouting(unittest.TestCase):
    def setUp(self):
        self.old_argv = sys.argv
        self.old_record = RECORD.inspect_record
        self.old_final = FINAL.inspect_text
        self.addCleanup(setattr, sys, 'argv', self.old_argv)
        self.addCleanup(setattr, RECORD, 'inspect_record', self.old_record)
        self.addCleanup(setattr, FINAL, 'inspect_text', self.old_final)
        self.calls = []
        def fake_record(directory, args, config, path, tool, flags, digest, tool_digest):
            self.calls.append((config, path, tool, flags, digest, tool_digest))
            return 'retained output'
        RECORD.inspect_record = fake_record
        FINAL.inspect_text = lambda *args: {'synthetic': True}
        self.path = '/work/target/dev/x86_64-unknown-linux-gnu/debug/deps/bed_038_n1-' + 'a' * 16
        sys.argv = ['test', '--candidate', 'a'*40, '--tree', 'b'*40, '--container', 'c'*64,
                    '--image', 'sha256:'+'d'*64, '--profile', 'dev', '--final-path', self.path,
                    '--executable-sha256', 'e'*64, '--libgcc-sha256', 'f'*64,
                    '--readelf-sha256', '1'*64, '--objdump-sha256', '2'*64, '--records', '/unused']

    def test_paths_and_digests_route_without_authorization(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out): self.assertEqual(MAIN(), 1)
        self.assertEqual(json.loads(out.getvalue())['status'], 'INCOMPLETE')
        self.assertEqual(len(self.calls), 8)
        self.assertTrue(all(c[1] == self.path and c[4] == 'e'*64 for c in self.calls[:6]))
        self.assertEqual(self.calls[6][4], FINAL.LIBC_SHA)
        self.assertEqual(self.calls[7][4], 'f'*64)
        self.assertEqual(self.calls[5][2], 'objdump')

    def test_wrong_executable_path_rejects_before_records(self):
        sys.argv[sys.argv.index('--final-path')+1] = self.path + '/other'
        with self.assertRaises(ValueError): MAIN()
        self.assertEqual(self.calls, [])

    def test_bad_digest_rejects_before_records(self):
        sys.argv[sys.argv.index('--libgcc-sha256')+1] = 'not-a-digest'
        with self.assertRaises(ValueError): MAIN()
        self.assertEqual(self.calls, [])


if __name__ == '__main__':
    unittest.main()
