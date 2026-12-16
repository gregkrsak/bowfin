#!/usr/bin/env python3
"""Synthetic empty-directory checks; no build or chroot."""
import os
from pathlib import Path
import runpy
import tempfile
import unittest

module = runpy.run_path(str(Path(__file__).with_name('check-profile-empty.py')))
check = module['check']


class ProfileDirectories(unittest.TestCase):
    def test_empty_and_nonempty(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            paths = module['plan'].command('dev')['pre_profile_empty_mode_0700']
            for path in paths:
                target = root / path[1:]
                target.mkdir(parents=True, exist_ok=True)
                target.chmod(0o700)
            result = check(root, 'dev', os.getuid(), os.getgid())
            self.assertEqual(result['status'], 'INCOMPLETE')
            (root / paths[0][1:] / 'unexpected').write_text('x')
            with self.assertRaises(ValueError): check(root, 'dev', os.getuid(), os.getgid())

    def test_symlink_and_mode(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            paths = module['plan'].command('dev')['pre_profile_empty_mode_0700']
            for path in paths:
                target = root / path[1:]
                target.mkdir(parents=True, exist_ok=True)
                target.chmod(0o700)
            (root / paths[0][1:]).chmod(0o755)
            with self.assertRaises(ValueError): check(root, 'dev', os.getuid(), os.getgid())
            (root / paths[0][1:]).rmdir()
            (root / paths[0][1:]).symlink_to('/tmp', target_is_directory=True)
            with self.assertRaises(OSError): check(root, 'dev', os.getuid(), os.getgid())


if __name__ == '__main__':
    unittest.main()
