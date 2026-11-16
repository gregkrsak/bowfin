#!/usr/bin/env python3
"""Synthetic tree-comparison cases only; no mount, tar process or chroot."""
import hashlib
import os
from pathlib import Path
import runpy
import tempfile
from unittest import mock
import unittest

helpers = runpy.run_path(str(Path(__file__).with_name('fa1-oci-helpers.py')))
host_helpers = runpy.run_path(str(Path(__file__).with_name('extract-fa1-oci.py')))


class ExtractedProjection(unittest.TestCase):
    compare = staticmethod(helpers['compare'])
    hash_observed_file = staticmethod(helpers['_hash_observed_file'])

    def test_exact_then_extra_and_digest(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / 'work' / 'bowfin').mkdir(parents=True)
            (root / 'usr').mkdir()
            item = root / 'usr' / 'item'
            item.write_bytes(b'abc')
            item.chmod(0o644)
            (root / 'alias').symlink_to('usr/item')
            projection = {'usr': {'type': 'directory', 'mode': 0o755},
                          'usr/item': {'type': 'regular', 'mode': 0o644, 'size': 3,
                                       'sha256': hashlib.sha256(b'abc').hexdigest()},
                          'alias': {'type': 'symlink', 'target': 'usr/item'}}
            self.assertEqual(self.compare(root, projection), 4)
            (root / 'extra').write_text('x')
            with self.assertRaises(ValueError): self.compare(root, projection)
            (root / 'extra').unlink()
            item.write_bytes(b'xyz')
            with self.assertRaises(ValueError): self.compare(root, projection)

    def test_checkout_required(self):
        with tempfile.TemporaryDirectory() as temporary:
            with self.assertRaises(ValueError): self.compare(Path(temporary), {})

    def test_replaced_path_cannot_supply_matching_bytes(self):
        with tempfile.TemporaryDirectory() as temporary:
            parent = Path(temporary)
            root = parent / 'root'
            (root / 'work' / 'bowfin').mkdir(parents=True)
            item = root / 'item'
            replacement = parent / 'replacement'
            item.write_bytes(b'abc')
            replacement.write_bytes(b'abc')
            item.chmod(0o644)
            replacement.chmod(0o644)
            digest = hashlib.sha256(b'abc').hexdigest()
            projection = {'item': {'type': 'regular', 'mode': 0o644,
                                   'size': 3, 'sha256': digest}}
            real_open = os.open
            def replace_then_open(path, flags, *args, **kwargs):
                if Path(path) == item:
                    os.replace(replacement, item)
                return real_open(path, flags, *args, **kwargs)
            with mock.patch('os.open', side_effect=replace_then_open):
                with self.assertRaisesRegex(ValueError, 'changed before open'):
                    self.compare(root, projection)

    def test_change_during_hash_is_rejected_even_if_bytes_match(self):
        with tempfile.TemporaryDirectory() as temporary:
            item = Path(temporary) / 'item'
            item.write_bytes(b'abc')
            before = item.lstat()
            digest = hashlib.sha256(b'abc').hexdigest()
            real_read = os.read
            changed = False
            def read_then_change(fd, count):
                nonlocal changed
                data = real_read(fd, count)
                if data and not changed:
                    changed = True
                    os.utime(item, ns=(1, 1))
                return data
            with mock.patch('os.read', side_effect=read_then_change):
                with self.assertRaisesRegex(ValueError, 'changed while reading'):
                    self.hash_observed_file(item, before, digest)

    def test_replaced_path_after_hash_is_rejected(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            item = root / 'item'
            replacement = root / 'replacement'
            item.write_bytes(b'abc')
            replacement.write_bytes(b'abc')
            before = item.lstat()
            digest = hashlib.sha256(b'abc').hexdigest()
            real_read = os.read
            def replace_after_content(fd, count):
                data = real_read(fd, count)
                if not data and replacement.exists():
                    os.replace(replacement, item)
                return data
            with mock.patch('os.read', side_effect=replace_after_content):
                with self.assertRaisesRegex(ValueError, 'changed while reading'):
                    self.hash_observed_file(item, before, digest)

    def test_directory_walk_errors_are_not_silently_ignored(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / 'work' / 'bowfin').mkdir(parents=True)
            def denied_walk(path, *, topdown, followlinks, onerror=None):
                yield str(root), ['work'], []
                if onerror is not None:
                    onerror(PermissionError('simulated denied directory'))
            with mock.patch('os.walk', side_effect=denied_walk):
                with self.assertRaises(PermissionError):
                    self.compare(root, {})

    def test_unknown_projected_type_is_rejected(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / 'work' / 'bowfin').mkdir(parents=True)
            (root / 'item').write_bytes(b'abc')
            (root / 'item').chmod(0o644)
            projection = {'item': {'type': 'unknown', 'mode': 0o644, 'size': 3,
                                   'sha256': hashlib.sha256(b'abc').hexdigest()}}
            with self.assertRaisesRegex(ValueError, 'unsupported projected file type'):
                self.compare(root, projection)

    def test_stable_projected_hardlinks_remain_supported(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / 'work' / 'bowfin').mkdir(parents=True)
            (root / 'first').write_bytes(b'abc')
            (root / 'first').chmod(0o644)
            os.link(root / 'first', root / 'second')
            entry = {'type': 'regular', 'mode': 0o644, 'size': 3,
                     'sha256': hashlib.sha256(b'abc').hexdigest()}
            self.assertEqual(self.compare(root, {'first': entry, 'second': entry}), 3)


class HostExtractedProjection(ExtractedProjection):
    # Exercise the separately loaded host-bootstrap route without launching it.
    compare = staticmethod(host_helpers['compare'])
    hash_observed_file = staticmethod(host_helpers['_hash_observed_file'])


if __name__ == '__main__':
    unittest.main()
