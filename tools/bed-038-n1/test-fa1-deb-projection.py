#!/usr/bin/env python3
"""Mocked selected-base stream checks; no chroot or tool executes."""
import csv
import io
from pathlib import Path
import runpy
import unittest
from unittest import mock

module = runpy.run_path(str(Path(__file__).with_name('project-fa1-debs.py')))
stream = module['stream_deb']
g = stream.__globals__


class SelectedDeb(unittest.TestCase):
    def test_fixed_selected_command(self):
        rows = list(csv.DictReader(io.StringIO(Path(__file__).with_name('N1-TL1-archives.tsv').read_text()), delimiter='\t'))
        name = rows[0]['archive']
        argv = g['SUPERVISED'].fixed_argv(name)
        self.assertEqual(argv[:2], ['/usr/sbin/chroot', '/work/n1/runtime-root'])
        self.assertEqual(argv[-3:], ['/usr/bin/dpkg-deb', '--fsys-tarfile', '/work/n1/tmp/materials/ubuntu/' + name])
        with self.assertRaises(ValueError): g['SUPERVISED'].fixed_argv('unselected.deb')

    def test_stream_requires_supervised_adapter(self):
        fake = {'status': 'INCOMPLETE', 'command_observation_complete': True}
        with mock.patch.object(g['SUPERVISED'], 'observe', return_value=fake) as observe:
            projection, owners = {}, {}
            result = stream('/work/n1/tmp/materials/ubuntu/a.deb', projection, 'a.deb', owners, Path('/synthetic/00'))
        self.assertEqual(result, fake)
        observe.assert_called_once_with(0, 'a.deb', projection, owners)
        with self.assertRaises(ValueError):
            stream('/work/n1/tmp/materials/ubuntu/../a.deb', {}, 'a.deb', {}, Path('/synthetic/00'))


if __name__ == '__main__':
    unittest.main()
