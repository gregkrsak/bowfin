#!/usr/bin/env python3
"""Synthetic in-memory archive projection tests; no material is provisioned."""
import importlib.util
import io
import hashlib
import json
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest import mock

spec = importlib.util.spec_from_file_location('projection', Path(__file__).with_name('project-archive-paths.py'))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


def archive(rows):
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode='w') as tar:
        for name, content in rows:
            info = tarfile.TarInfo(name)
            info.size = len(content)
            info.mode = 0o644
            tar.addfile(info, io.BytesIO(content))
    buffer.seek(0)
    return tarfile.open(fileobj=buffer, mode='r:')


class ArchiveProjection(unittest.TestCase):
    def test_one_input_and_ordered_overlay(self):
        result, owners = {}, {}
        with archive([('./usr/lib/a', b'first')]) as tar:
            module.add_tar(tar, result, 'oci', owners)
        with archive([('usr/lib/a', b'second')]) as tar:
            module.add_tar(tar, result, 'deb', owners)
        self.assertEqual(result['usr/lib/a']['origin'], 'deb')
        self.assertEqual(result['usr/lib/a']['size'], 6)

    def test_duplicate_normalized_name_rejected(self):
        with archive([('usr/lib/a', b'a'), ('./usr/lib/a', b'b')]) as tar:
            with self.assertRaises(ValueError):
                module.add_tar(tar, {}, 'oci', {})

    def test_traversal_rejected(self):
        with archive([('usr/../outside', b'a')]) as tar:
            with self.assertRaises(ValueError):
                module.add_tar(tar, {}, 'oci', {})

    def test_layer_identity_and_drift(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'layer'
            path.write_bytes(b'layer')
            with mock.patch.object(module, 'LAYER_SIZE', 5), mock.patch.object(
                    module, 'LAYER_SHA', hashlib.sha256(b'layer').hexdigest()):
                fd, before = module.checked_layer(path)
                try:
                    module.recheck_layer(fd, before)
                    path.write_bytes(b'other')
                    with self.assertRaises(ValueError):
                        module.recheck_layer(fd, before)
                finally:
                    module.os.close(fd)
                alias = Path(tmp) / 'alias'
                alias.symlink_to(path)
                with self.assertRaises(OSError):
                    module.checked_layer(alias)

    def test_deb_decoder_is_selected_container_command(self):
        container = 'a' * 64
        argv = module.exec_argv(container, '/usr/bin/dpkg-deb', '--fsys-tarfile',
                                '/work/n1/materials/example.deb')
        self.assertEqual(argv[:5], ['exec', '--workdir=/work/bowfin', container, '/usr/bin/env', '-i'])
        self.assertEqual(argv[-3:], ['/usr/bin/dpkg-deb', '--fsys-tarfile',
                                     '/work/n1/materials/example.deb'])
        self.assertEqual(tuple(argv[5:-3]), module.EXEC_ENV)

    def test_selected_container_identity_rejects_drift(self):
        container, image = 'a' * 64, 'sha256:' + 'b' * 64
        record = {'Id': container, 'Image': image,
                  'State': {'Running': True, 'Pid': 7, 'StartedAt': 'fixed'},
                  'HostConfig': {'ReadonlyRootfs': True, 'NetworkMode': 'none',
                                 'Privileged': False, 'PidMode': '', 'CapDrop': ['ALL'], 'CapAdd': None,
                                 'SecurityOpt': ['no-new-privileges']},
                  'Config': {'User': '0:0', 'WorkingDir': '/work/bowfin',
                             'Cmd': ['/bin/sh', '-c', "umask 022; trap 'exit 0' TERM INT; while :; do /bin/sleep 1; done"]},
                  'Mounts': [{'Type': 'bind', 'Source': '/work/n1/orchestration/selected-inputs/ubuntu',
                              'Destination': '/work/n1/materials', 'RW': False}]}
        def capture(_):
            return json.dumps([record]).encode()
        with mock.patch.object(module, 'docker_capture', side_effect=capture):
            self.assertEqual(module.container_identity(container, image)['pid'], 7)
            record['Mounts'][0]['RW'] = True
            with self.assertRaises(ValueError):
                module.container_identity(container, image)

    def test_identity_record_must_be_exact(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'id'
            path.write_text('a' * 64 + '\n', encoding='ascii')
            module.check_record(path, 'a' * 64)
            with self.assertRaises(ValueError): module.check_record(path, 'b' * 64)
            path.write_text('a' * 64, encoding='ascii')
            with self.assertRaises(ValueError): module.check_record(path, 'a' * 64)

    def test_bounded_stream_counts_all_consumed_bytes(self):
        reader = module.BoundedStream(io.BytesIO(b'abcdef'))
        self.assertEqual(reader.read(2), b'ab')
        self.assertEqual(reader.read(4), b'cdef')
        self.assertEqual(reader.size, 6)
        self.assertEqual(reader.digest.hexdigest(), hashlib.sha256(b'abcdef').hexdigest())
        with self.assertRaises(ValueError): reader.read(-1)

    def test_streaming_tar_round_trip(self):
        buffer = io.BytesIO()
        with tarfile.open(fileobj=buffer, mode='w') as tar:
            info = tarfile.TarInfo('one')
            info.size = 3
            tar.addfile(info, io.BytesIO(b'abc'))
        raw = buffer.getvalue()
        reader = module.BoundedStream(io.BytesIO(raw))
        projected = {}
        with tarfile.open(fileobj=reader, mode='r|') as tar:
            module.add_tar(tar, projected, 'deb', {})
        while reader.read(1048576):
            pass
        self.assertEqual(reader.size, len(raw))
        self.assertEqual(reader.digest.hexdigest(), hashlib.sha256(raw).hexdigest())
        self.assertEqual(projected['one']['sha256'], hashlib.sha256(b'abc').hexdigest())

    def test_selected_stream_observation_with_mocked_client(self):
        buffer = io.BytesIO()
        with tarfile.open(fileobj=buffer, mode='w') as tar:
            info = tarfile.TarInfo('one')
            info.size = 3
            tar.addfile(info, io.BytesIO(b'abc'))
        raw = buffer.getvalue()
        class FakeProcess:
            def __init__(self):
                self.stdout = io.BytesIO(raw)
            def wait(self, **_kwargs):
                return 0
            def poll(self):
                return 0
        captures = {}
        actual_tmpfile = tempfile.TemporaryFile
        def fake_retain(path, data):
            captures[path] = data
        with mock.patch.object(module, 'capture_prefix', return_value=Path('/synthetic/stream')), \
             mock.patch.object(module, 'retain', side_effect=fake_retain), \
             mock.patch.object(module.tempfile, 'TemporaryFile', side_effect=lambda **_: actual_tmpfile()), \
             mock.patch.object(module.subprocess, 'Popen', return_value=FakeProcess()) as process:
            projection = {}
            record = module.selected_deb_stream('a' * 64, '/work/n1/materials/a.deb', projection, 'a.deb', {})
        self.assertEqual(record['stdout_sha256'], hashlib.sha256(raw).hexdigest())
        self.assertEqual(record['container_exec_settlement'], 'UNPROVED')
        self.assertEqual(record['exit_status'], 0)
        self.assertEqual(projection['one']['sha256'], hashlib.sha256(b'abc').hexdigest())
        self.assertIn('/synthetic/stream.stderr', captures)
        self.assertIn('/synthetic/stream.json', captures)
        self.assertIn('/usr/bin/dpkg-deb', process.call_args.args[0])


if __name__ == '__main__':
    unittest.main()
