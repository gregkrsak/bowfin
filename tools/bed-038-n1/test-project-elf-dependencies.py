#!/usr/bin/env python3
"""Synthetic file-read controls; not toolchain or loader evidence."""
import hashlib
import os
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest import mock


module = runpy.run_path(str(Path(__file__).with_name('project-elf-dependencies.py')))


class ProjectedElfRead(unittest.TestCase):
    def test_projected_read_is_bounded_when_input_grows(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / 'input'
            path.write_bytes(b'abcd')
            os.chmod(path, 0o644)
            projection = {'input': {'type': 'regular', 'mode': 0o644, 'size': 4,
                                    'sha256': hashlib.sha256(b'abcd').hexdigest()}}
            self.assertEqual(module['read_projected'](root, 'input', projection), ('input', b'abcd'))
            with mock.patch.object(os, 'read', return_value=b''):
                with self.assertRaisesRegex(ValueError, 'short projected ELF file'):
                    module['read_projected'](root, 'input', projection)
            actual_read = os.read
            requests = []

            def grow_after_first_read(fd, size):
                result = actual_read(fd, size)
                requests.append(size)
                if len(requests) == 1:
                    with path.open('ab') as stream:
                        stream.write(b'efgh')
                return result

            with mock.patch.object(os, 'read', side_effect=grow_after_first_read):
                with self.assertRaisesRegex(ValueError, 'grew while reading'):
                    module['read_projected'](root, 'input', projection)
            self.assertEqual(requests, [4, 1])


if __name__ == '__main__':
    unittest.main()
