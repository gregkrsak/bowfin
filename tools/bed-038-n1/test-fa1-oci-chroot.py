#!/usr/bin/env python3
"""Synthetic in-memory bootstrap projection; no chroot or extraction."""
import io
from pathlib import Path
import runpy
import tarfile
import unittest

project = runpy.run_path(str(Path(__file__).with_name('extract-fa1-oci-chroot.py')))['projection_from_bytes']


def fixture(rows):
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode='w:gz') as tar:
        for name, payload in rows:
            info = tarfile.TarInfo(name)
            info.size = len(payload)
            info.mode = 0o644
            tar.addfile(info, io.BytesIO(payload))
    return buffer.getvalue()


class BootstrapProjection(unittest.TestCase):
    def test_regular_projection(self):
        result = project(fixture([('usr/example', b'x')]))
        self.assertEqual(result['usr/example']['size'], 1)

    def test_source_and_output_exclusions(self):
        for name in ('work/bowfin/file', 'work/n1/output', 'work/target/output'):
            with self.subTest(name=name), self.assertRaises(ValueError):
                project(fixture([(name, b'x')]))


if __name__ == '__main__':
    unittest.main()
