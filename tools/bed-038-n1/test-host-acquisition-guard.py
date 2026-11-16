#!/usr/bin/env python3
"""Synthetic host transport guard tests; no network or acquisition occurs."""
import pathlib
import runpy
import unittest

module = runpy.run_path(str(pathlib.Path(__file__).with_name('host-acquisition-guard.py')))
CHECK = module['validate']
ENV = module['plan'].ENV
STATUS = 'CapEff:\t0000000000000000\nCapPrm:\t0000000000000000\nCapBnd:\t0000000000000000\nCapAmb:\t0000000000000000\nNoNewPrivs:\t1\n'
MOUNTS = '1 1 0:1 / / rw - overlay overlay rw\n2 1 0:2 / /work/bowfin ro,nosuid,nodev - tmpfs tmpfs rw\n'


class HostAcquisition(unittest.TestCase):
    def test_exact_contract(self):
        CHECK(ENV, '/work/bowfin', 0, 0, 0o022, STATUS, MOUNTS)

    def test_environment_and_identity_fail_closed(self):
        for env, cwd, uid, gid, mask in (({**ENV, 'HOME': '/root'}, '/work/bowfin', 0, 0, 0o022),
                                         ({**ENV, 'EXTRA': '1'}, '/work/bowfin', 0, 0, 0o022),
                                         (ENV, '/', 0, 0, 0o022),
                                         (ENV, '/work/bowfin', 1000, 0, 0o022),
                                         (ENV, '/work/bowfin', 0, 1000, 0o022),
                                         (ENV, '/work/bowfin', 0, 0, 0o077)):
            with self.subTest(cwd=cwd, uid=uid, gid=gid, mask=mask), self.assertRaises(ValueError):
                CHECK(env, cwd, uid, gid, mask, STATUS, MOUNTS)

    def test_mount_and_capability_fail_closed(self):
        for status, mounts in ((STATUS.replace('CapBnd:\t0000000000000000', 'CapBnd:\t0000000000200000'), MOUNTS),
                               (STATUS.replace('NoNewPrivs:\t1', 'NoNewPrivs:\t0'), MOUNTS),
                               (STATUS, MOUNTS.replace('ro,nosuid,nodev', 'rw,nosuid,nodev')),
                               (STATUS, MOUNTS + '3 2 0:3 / /work/bowfin/compiler ro - tmpfs tmpfs rw\n'),
                               (STATUS, MOUNTS + MOUNTS.splitlines()[-1] + '\n')):
            with self.subTest(status=status, mounts=mounts), self.assertRaises(ValueError):
                CHECK(ENV, '/work/bowfin', 0, 0, 0o022, status, mounts)


if __name__ == '__main__':
    unittest.main()
