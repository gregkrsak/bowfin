#!/usr/bin/env python3
"""Synthetic FA1 observation-parser cases, with no mounts or chroot."""
from pathlib import Path
import copy
import runpy
import unittest

check = runpy.run_path(str(Path(__file__).with_name('check-fa1-runtime.py')))['check']
setup = {'schema': 'n1-fa1-checkout-setup-v1', 'status': 'CHECKOUT_SETUP_ONLY',
         'candidate': 'a' * 40, 'candidate_tree': 'b' * 40, 'manifest_sha256': 'c' * 64,
         'source_dev': 42, 'source_ino': 73,
         'mount': {'id': '20', 'device': '0:42', 'root': '/', 'filesystem': 'tmpfs', 'mount_source': 'tmpfs'}}
status = ('Uid:\t0\t0\t0\t0\nGid:\t0\t0\t0\t0\nCapInh:\t0\nCapPrm:\t0\nCapEff:\t0\n'
          'CapBnd:\t0\nCapAmb:\t0\nNoNewPrivs:\t1\n')
mounts = '20 10 0:42 / /work/bowfin ro,nosuid,nodev - tmpfs tmpfs rw\n'


class Runtime(unittest.TestCase):
    def test_match_is_still_incomplete(self):
        self.assertEqual(check(setup, status, mounts, '42:73\n', '/work/bowfin\n')['status'], 'INCOMPLETE')

    def test_identity_and_readonly_drift(self):
        for value in (mounts.replace('20 10', '21 10'), mounts.replace('0:42', '0:43'),
                      mounts.replace('ro,nosuid,nodev', 'rw,nosuid,nodev'), mounts + mounts,
                      mounts + '21 20 0:43 / /work/bowfin/hidden ro - tmpfs tmpfs rw\n',
                      mounts + '22 20 0:44 / /work/\\777bad ro - tmpfs tmpfs rw\n'):
            with self.subTest(value=value), self.assertRaises(ValueError):
                check(setup, status, value, '42:73\n', '/work/bowfin\n')
        for stat_line, cwd in (('42:74\n', '/work/bowfin\n'), ('42:73\n', '/\n')):
            with self.assertRaises(ValueError): check(setup, status, mounts, stat_line, cwd)

    def test_mount_privilege_and_identity_reject(self):
        for value in (status.replace('CapEff:\t0', 'CapEff:\t200000'),
                      status.replace('CapBnd:\t0', 'CapBnd:\t200000'),
                      status.replace('NoNewPrivs:\t1', 'NoNewPrivs:\t0'),
                      status.replace('Uid:\t0\t0\t0\t0', 'Uid:\t1\t0\t0\t0')):
            with self.assertRaises(ValueError): check(setup, value, mounts, '42:73\n', '/work/bowfin\n')
        altered = copy.deepcopy(setup)
        altered['candidate_tree'] = 'not-a-tree'
        with self.assertRaises(ValueError): check(altered, status, mounts, '42:73\n', '/work/bowfin\n')


if __name__ == '__main__':
    unittest.main()
