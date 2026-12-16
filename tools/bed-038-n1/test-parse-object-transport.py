#!/usr/bin/env python3
"""Synthetic retained-record tests; never invoke Docker or selected tools."""
import hashlib
import json
import os
from pathlib import Path
import runpy
import tempfile
from types import SimpleNamespace
import unittest

M = runpy.run_path(str(Path(__file__).with_name('parse-object-transport.py')))
INSPECT, TRANSPORT = M['inspection'], M['TRANSPORT']
SHA = lambda b: hashlib.sha256(b).hexdigest()


class TransportRecords(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path = Path(self.tmp.name)
        self.original_identity = TRANSPORT.identity
        TRANSPORT.identity = lambda value, container, image: {'pid': 7}
        self.addCleanup(setattr, TRANSPORT, 'identity', self.original_identity)
        obj, tool, stdout, stderr = b'object', b'tool', b'header\n', b''
        self.args = SimpleNamespace(profile='dev', root='short', route='c',
            candidate='a' * 40, tree='b' * 40, container='c' * 64,
            image='sha256:' + 'd' * 64, object_sha256=SHA(obj),
            readelf_sha256=SHA(tool), objdump_sha256=SHA(tool))
        for name, data in (('input-before', obj), ('input-after', obj),
                           ('tool-before', tool), ('tool-after', tool),
                           ('stdout.bin', stdout), ('stderr.bin', stderr)):
            (self.path / name).write_bytes(data)
            os.chmod(self.path / name, 0o600)
        for name in ('inspect-before.json', 'inspect-after.json'):
            (self.path / name).write_text('[{}]', encoding='utf-8')
        target = '/work/n1/dev/short.c.o'
        executable = TRANSPORT.TOOLS['readelf']
        self.meta = {'schema': 'n1-inspection-transport-v1', 'status': 'INCOMPLETE',
            'candidate': self.args.candidate, 'tree': self.args.tree,
            'container': self.args.container, 'image': self.args.image,
            'configuration': {'profile': 'dev', 'kind': 'object', 'root': 'short',
                'route': 'c', 'crt': None, 'provider': None, 'inspection': 'header'},
            'input_path': target, 'tool_path': executable, 'container_identity': {'pid': 7},
            'input': {'sha256': SHA(obj), 'size': len(obj), 'mode': 0o600},
            'tool': {'sha256': SHA(tool), 'size': len(tool), 'mode': 0o600},
            'command': {'argv': [TRANSPORT.DOCKER, 'exec', '--workdir=/work/bowfin',
                self.args.container, '/usr/bin/env', '-i', 'LC_ALL=C', 'LANG=C', 'TZ=UTC',
                executable, '-hW', target], 'exit_status': 0, 'started_unix_ns': 1,
                'finished_unix_ns': 2, 'stdout': {'sha256': SHA(stdout), 'size': len(stdout)},
                'stderr': {'sha256': SHA(stderr), 'size': len(stderr)}}}
        self.write_meta()

    def write_meta(self):
        (self.path / 'transport.json').write_text(json.dumps(self.meta), encoding='utf-8')

    def test_matching_retained_record(self):
        self.assertEqual(INSPECT(self.path, self.args, 'header'), 'header\n')

    def test_wrong_association_or_command(self):
        self.meta['candidate'] = 'e' * 40
        self.write_meta()
        with self.assertRaises(ValueError): INSPECT(self.path, self.args, 'header')
        self.meta['candidate'] = self.args.candidate
        self.meta['command']['argv'][-1] += '.other'
        self.write_meta()
        with self.assertRaises(ValueError): INSPECT(self.path, self.args, 'header')

    def test_modified_bytes_mode_or_output(self):
        for name, mutate in (('input-after', lambda p: p.write_bytes(b'other')),
                             ('tool-before', lambda p: os.chmod(p, 0o644)),
                             ('stdout.bin', lambda p: p.write_bytes(b'altered'))):
            p = self.path / name
            before, mode = p.read_bytes(), p.stat().st_mode & 0o7777
            mutate(p)
            with self.subTest(name=name), self.assertRaises(ValueError): INSPECT(self.path, self.args, 'header')
            p.write_bytes(before)
            os.chmod(p, mode)


if __name__ == '__main__':
    unittest.main()
