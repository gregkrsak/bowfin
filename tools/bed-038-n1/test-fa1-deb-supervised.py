#!/usr/bin/env python3
"""Synthetic spool custody tests; no supervisor, fork or decoder runs."""
import hashlib
from pathlib import Path
import runpy
import tempfile
import unittest

verify = runpy.run_path(str(Path(__file__).with_name('fa1-deb-supervised.py')))['verify_stream']


class DebSpool(unittest.TestCase):
    def test_content_and_drift(self):
        with tempfile.NamedTemporaryFile() as stream:
            stream.write(b'payload'); stream.flush()
            expected = {'bytes': 7, 'sha256': hashlib.sha256(b'payload').hexdigest()}
            identity = verify(stream.fileno(), expected)
            self.assertEqual(identity[2], 7)
            stream.seek(0); stream.write(b'PAYLOAD'); stream.flush()
            with self.assertRaises(ValueError): verify(stream.fileno(), expected)


if __name__ == '__main__':
    unittest.main()
