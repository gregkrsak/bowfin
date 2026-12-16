#!/usr/bin/env python3
"""Synthetic data-only checks for the exported-source identity guard."""
import hashlib
import importlib.util
import os
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location('source_export', Path(__file__).with_name('verify-source-export.py'))
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)


class SourceExport(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.base = Path(self.tmp.name)
        self.root = self.base / 'checkout'
        self.root.mkdir()
        (self.root / 'dir').mkdir()
        (self.root / 'dir' / 'file').write_bytes(b'example\n')
        os.chmod(self.root / 'dir' / 'file', 0o644)
        self.candidate, self.tree = 'a' * 40, 'b' * 40
        data = b'example\n'
        blob = hashlib.sha1(b'blob ' + str(len(data)).encode() + b'\0' + data).hexdigest()
        self.raw = (f'N1-SOURCE-MANIFEST-V1\t{self.candidate}\t{self.tree}\n'
                    f'D\tdir\nF\tdir/file\t644\t{len(data)}\t{hashlib.sha256(data).hexdigest()}\t{blob}\n').encode()
        self.manifest = self.base / 'manifest'
        self.manifest.write_bytes(self.raw)
        self.sha = hashlib.sha256(self.raw).hexdigest()

    def tearDown(self):
        self.tmp.cleanup()

    def check(self):
        return mod.verify(self.root, self.manifest, self.sha, self.candidate, self.tree)

    def test_valid(self):
        result = self.check()
        self.assertEqual(result['status'], 'PASS')
        self.assertIs(result['readonly_proven'], False)

    def test_extra_git_rejected(self):
        (self.root / '.git').mkdir()
        with self.assertRaises(ValueError): self.check()

    def test_extra_missing_and_mutated(self):
        path = self.root / 'dir' / 'file'
        (self.root / 'extra').write_text('x')
        with self.assertRaises(ValueError): self.check()
        (self.root / 'extra').unlink()
        path.unlink()
        with self.assertRaises(ValueError): self.check()
        path.write_bytes(b'Example\n')
        with self.assertRaises(ValueError): self.check()

    def test_symlink_and_hardlink(self):
        path = self.root / 'dir' / 'file'
        path.unlink()
        path.symlink_to(self.manifest)
        with self.assertRaises(OSError): self.check()
        path.unlink()
        external = self.base / 'outside'
        external.write_bytes(b'example\n')
        os.chmod(external, 0o644)
        os.link(external, path)
        with self.assertRaises(ValueError): self.check()

    def test_symlink_directory_rejected(self):
        (self.root / 'dir').rename(self.base / 'real-dir')
        (self.root / 'dir').symlink_to(self.base / 'real-dir', target_is_directory=True)
        with self.assertRaises(OSError): self.check()

    def test_manifest_tamper_and_duplicate(self):
        self.manifest.write_bytes(self.raw + b'D\tdir\n')
        with self.assertRaises(ValueError): self.check()
        self.sha = hashlib.sha256(self.manifest.read_bytes()).hexdigest()
        with self.assertRaises(ValueError): self.check()

    def test_mode_and_candidate(self):
        os.chmod(self.root / 'dir' / 'file', 0o755)
        with self.assertRaises(ValueError): self.check()
        os.chmod(self.root / 'dir' / 'file', 0o644)
        self.candidate = 'c' * 40
        with self.assertRaises(ValueError): self.check()


if __name__ == '__main__':
    unittest.main()
