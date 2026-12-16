#!/usr/bin/env python3
"""Mocked source-only guard checks; no acquisition or system probe."""
import contextlib
import io
import json
from pathlib import Path
import runpy
import unittest
from unittest import mock

module = runpy.run_path(str(Path(__file__).with_name('fa1-host-acquisition-guard.py')))
check = module['check']
g = check.__globals__


class HostGuard(unittest.TestCase):
    def test_fixed_source_and_environment(self):
        setup = {'status': 'CHECKOUT_SETUP_ONLY', 'candidate': 'a' * 40, 'candidate_tree': 'b' * 40,
                 'manifest_sha256': 'c' * 64, 'mount': {'id': '20'}}
        source_result = {'status': 'PASS', 'readonly_proven': False}
        with mock.patch.dict('os.environ', g['PLAN'].ENV, clear=True), \
             mock.patch.object(g['os'], 'getcwd', return_value=str(g['SOURCE'])), \
             mock.patch.object(g['os'], 'umask', return_value=0o022), \
             mock.patch.object(g['HELPERS'], 'require_no_mount_capability'), \
             mock.patch.object(g['HELPERS'], 'source_mount') as mount, \
             mock.patch.object(g['HELPERS'], 'bounded', return_value=json.dumps(setup).encode()), \
             mock.patch.object(g['SOURCE_CHECK'], 'verify', return_value=source_result) as verify, \
             contextlib.redirect_stdout(io.StringIO()) as output:
            check()
        self.assertEqual(json.loads(output.getvalue())['status'], 'OBSERVATION_ONLY')
        mount.assert_called_once_with(setup)
        verify.assert_called_once()

    def test_unexpected_environment_rejected(self):
        with mock.patch.dict('os.environ', {'LC_ALL': 'C'}, clear=True), self.assertRaises(ValueError):
            check()


if __name__ == '__main__':
    unittest.main()
