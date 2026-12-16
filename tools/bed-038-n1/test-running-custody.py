#!/usr/bin/env python3
"""Synthetic source-custody parser cases; no container or native program runs."""
import contextlib
import io
import json
from pathlib import Path
import runpy
from unittest import mock
import unittest

CHECK = runpy.run_path(str(Path(__file__).with_name('check-running-custody.py')))['main']
VOLUMES = ('/usr', '/etc', '/var', '/opt', '/work/n1', '/work/target')
STATUS = ('Uid:\t0\t0\t0\t0\nGid:\t0\t0\t0\t0\nCapInh:\t0\nCapPrm:\t0\n'
          'CapEff:\t0\nCapBnd:\t0\nCapAmb:\t0\nNoNewPrivs:\t1\n')


def mount(mid, target, mode):
    return f'{mid} 1 0:{mid} / {target} {mode} - overlay overlay {mode}\n'


def inventory(phase):
    return mount(1, '/', 'ro') + ''.join(
        mount(i + 2, path, 'rw' if phase == 'provision' or path.startswith('/work/') else 'ro')
        for i, path in enumerate(VOLUMES))


def check(mounts, status=STATUS, phase='build'):
    inputs = {'mountinfo': mounts, 'status': status}
    def fake_open(path, *args, **kwargs):
        return io.StringIO(inputs[path])
    output = io.StringIO()
    with mock.patch('builtins.open', side_effect=fake_open), \
         mock.patch('sys.argv', ['check-running-custody.py', 'mountinfo', 'status', phase]), \
         contextlib.redirect_stdout(output):
        result = CHECK()
    return result, json.loads(output.getvalue())


class PartialCustody(unittest.TestCase):
    def test_valid_observations_remain_incomplete(self):
        for phase in ('provision', 'build'):
            with self.subTest(phase=phase):
                result, record = check(inventory(phase), phase=phase)
                self.assertEqual(result, 1)
                self.assertEqual(record['status'], 'INCOMPLETE')
                self.assertEqual(record['phase'], phase)

    def test_rejects_writable_or_overlayed_source(self):
        valid = inventory('build')
        cases = [valid.replace(mount(1, '/', 'ro'), mount(1, '/', 'rw')),
                 valid + mount(20, '/work', 'rw'),
                 valid + mount(20, '/work/bowfin', 'ro'),
                 valid + mount(20, '/work/bowfin/compiler', 'ro'),
                 valid + mount(20, '/work/n1/unexpected', 'rw'),
                 valid + mount(20, '/work/target/unexpected', 'rw'),
                 valid + mount(20, '/usr/bin', 'ro'),
                 valid + mount(20, '/opt/n1-rust', 'ro'),
                 valid + mount(20, '/var/lib', 'ro'),
                 valid + mount(20, '/etc/ld.so.conf.d', 'ro'),
                 valid.replace(mount(2, '/usr', 'ro'), mount(2, '/usr', 'rw')),
                 valid.replace(mount(6, '/work/n1', 'rw'), mount(6, '/work/n1', 'ro')),
                 valid + mount(1, '/different', 'ro'),
                 valid + mount(20, '/usr', 'ro')]
        for data in cases:
            with self.subTest(mounts=data), self.assertRaises(ValueError):
                check(data)

    def test_rejects_privilege_and_identity_mismatch(self):
        cases = [STATUS.replace('Uid:\t0\t0\t0\t0', 'Uid:\t0\t1\t0\t0'),
                 STATUS.replace('Gid:\t0\t0\t0\t0', 'Gid:\t0\t0\t1\t0'),
                 STATUS.replace('CapEff:\t0', 'CapEff:\t1'),
                 STATUS.replace('CapPrm:\t0', 'CapPrm:\t1'),
                 STATUS.replace('CapBnd:\t0', 'CapBnd:\t1'),
                 STATUS.replace('NoNewPrivs:\t1', 'NoNewPrivs:\t0'),
                 STATUS + 'NoNewPrivs:\t1\n']
        for status in cases:
            with self.subTest(status=status), self.assertRaises(ValueError):
                check(inventory('build'), status=status)

    def test_rejects_ambiguous_mount_encoding(self):
        valid = inventory('build')
        for altered in (valid.replace('1 1 0:1 / / ro', '1 x 0:1 / / ro'),
                        valid.replace('1 1 0:1 / / ro', '1 1 bad / / ro'),
                        valid.replace('1 1 0:1 / / ro', '1 1 0:1 / / ro,rw'),
                        valid + mount(21, '/work/../work/bowfin', 'ro'),
                        valid + mount(22, '/work/\\777bowfin', 'ro')):
            with self.subTest(data=altered), self.assertRaises(ValueError):
                check(altered)


if __name__ == '__main__':
    unittest.main()
