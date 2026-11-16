#!/usr/bin/env python3
"""Synthetic root projection and mount graph, without mounts or chroot."""
import hashlib
from pathlib import Path
import runpy
import tempfile
import unittest

m = runpy.run_path(str(Path(__file__).with_name('compare-fa1-root.py')))
base = '/work/n1/runtime-root'
setup = {'mount': {'id': '20', 'device': '0:20', 'root': '/'}}


def mount(mid, suffix, fs, flags):
    return f'{mid} 1 0:{mid} / {base + suffix} {flags} - {fs} {fs} {flags}\n'


def graph():
    return (mount(10, '', 'tmpfs', 'ro,nodev,nosuid') +
            mount(20, '/work/bowfin', 'tmpfs', 'ro,nodev,nosuid') +
            mount(21, '/work/n1', 'tmpfs', 'rw,nodev,nosuid') +
            mount(22, '/work/target', 'tmpfs', 'rw,nodev,nosuid') +
            mount(23, '/dev', 'tmpfs', 'rw,nosuid') +
            mount(24, '/dev/shm', 'tmpfs', 'rw,nodev,nosuid') +
            mount(25, '/proc', 'proc', 'rw,nodev,nosuid,noexec'))


class RootComparison(unittest.TestCase):
    def test_exact_mount_graph_and_unexpected_submount(self):
        self.assertEqual(len(m['mount_policy'](graph(), setup)), 7)
        with self.assertRaises(ValueError): m['mount_policy'](graph() + mount(26, '/usr/bin', 'tmpfs', 'rw'), setup)
        with self.assertRaises(ValueError): m['mount_policy'](graph().replace('20 1 0:20', '29 1 0:29'), setup)
        with self.assertRaises(ValueError): m['mount_policy'](graph().replace('ro,nodev,nosuid', 'rw,nodev,nosuid', 1), setup)

    def test_projection_and_overlay_paths(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for directory in ('work/bowfin', 'work/n1', 'work/target', 'dev/shm', 'proc', 'usr'):
                (root / directory).mkdir(parents=True, exist_ok=True)
            item = root / 'usr/a'; item.write_bytes(b'a'); item.chmod(0o644)
            projection = {'work': {'type': 'directory', 'mode': 0o755},
                          'usr': {'type': 'directory', 'mode': 0o755},
                          'usr/a': {'type': 'regular', 'mode': 0o644, 'size': 1,
                                    'sha256': hashlib.sha256(b'a').hexdigest()}}
            self.assertEqual(m['compare'](root, projection), 3)
            (root / 'usr/extra').write_bytes(b'x')
            with self.assertRaises(ValueError): m['compare'](root, projection)

    def test_overlay_placeholder_must_be_selected_parent(self):
        deb = {'schema': 'n1-fa1-parent-deb-projection-v1', 'status': 'INCOMPLETE',
               'paths': {'dev': {'type': 'directory', 'origin': 'oci-layer'},
                         'proc': {'type': 'directory', 'origin': 'oci-layer'}}}
        rust = {'schema': 'n1-rust-payload-projection-v1', 'status': 'INCOMPLETE', 'paths': {}}
        self.assertIn('opt/n1-rust', m['merged_projection'](deb, rust))
        deb['paths']['dev']['origin'] = 'a.deb'
        with self.assertRaises(ValueError): m['merged_projection'](deb, rust)


if __name__ == '__main__':
    unittest.main()
