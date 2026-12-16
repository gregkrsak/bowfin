#!/usr/bin/env python3
"""Synthetic container-inspection data only; no Docker or N1 invocation."""
import copy
import hashlib
import json
import pathlib
import runpy
import tempfile
import unittest
from unittest import mock

MODULE = runpy.run_path(str(pathlib.Path(__file__).with_name('check-custody-pair.py')))
CHECK = MODULE['container_identity']
OBSERVE = MODULE['observation']
CONTAINER = 'a' * 64
IMAGE = 'sha256:' + 'b' * 64
TARGETS = ('/usr', '/etc', '/var', '/opt', '/work/n1', '/work/target')


def inspection(phase):
    return [{'Id': CONTAINER, 'Image': IMAGE,
             'State': {'Running': True, 'Pid': 123, 'StartedAt': '2026-01-01T00:00:00Z'},
             'HostConfig': {'ReadonlyRootfs': True, 'NetworkMode': 'none', 'CapDrop': ['ALL'],
                            'CapAdd': None, 'Privileged': False, 'PidMode': '', 'SecurityOpt': ['no-new-privileges']},
             'Config': {'WorkingDir': '/work/bowfin', 'User': '', 'Cmd': ['/bin/sh', '-c',
                        "umask 022; trap 'exit 0' TERM INT; while :; do /bin/sleep 1; done"]},
             'Mounts': [{'Destination': target, 'Type': 'volume', 'Name': 'n' + str(index),
                         'Source': '/volume/' + str(index),
                         'RW': phase == 'provision' or target in ('/work/n1', '/work/target')}
                        for index, target in enumerate(TARGETS)]}]


class CustodyPair(unittest.TestCase):
    def test_intended_configurations(self):
        for phase in ('provision', 'build'):
            self.assertEqual(CHECK(inspection(phase), CONTAINER, IMAGE, phase)[0], 123)

    def test_reject_runtime_drift(self):
        for mutate in (
                lambda x: x[0]['State'].update(Running=False),
                lambda x: x[0]['State'].update(Pid=0),
                lambda x: x[0]['HostConfig'].update(ReadonlyRootfs=False),
                lambda x: x[0]['HostConfig'].update(NetworkMode='host'),
                lambda x: x[0]['HostConfig'].update(CapDrop=[]),
                lambda x: x[0]['HostConfig'].update(Privileged=True),
                lambda x: x[0]['HostConfig'].update(PidMode='host'),
                lambda x: x[0]['HostConfig'].update(CapAdd=['SYS_ADMIN']),
                lambda x: x[0]['HostConfig'].update(SecurityOpt=['seccomp=unconfined']),
                lambda x: x[0]['Config'].update(WorkingDir='/'),
                lambda x: x[0]['Mounts'][0].update(RW=True),
                lambda x: x[0]['Mounts'][0].update(Destination='/work/bowfin'),
                lambda x: x[0]['Mounts'].append(copy.deepcopy(x[0]['Mounts'][0]))):
            value = inspection('build')
            mutate(value)
            with self.subTest(value=value), self.assertRaises(ValueError):
                CHECK(value, CONTAINER, IMAGE, 'build')

    def test_observation_binds_live_source_and_raw_custody(self):
        candidate, tree = 'c' * 40, 'd' * 40
        manifest = f'N1-SOURCE-MANIFEST-V1\t{candidate}\t{tree}\n'.encode()
        digest = hashlib.sha256(manifest).hexdigest()
        mounts = '1 1 0:1 / / ro - overlay overlay ro\n' + ''.join(
            f'{i+2} 1 0:{i+2} / {path} {"rw" if path.startswith("/work/") else "ro"} - overlay overlay rw\n'
            for i, path in enumerate(TARGETS))
        status = ('Uid:\t0\t0\t0\t0\nGid:\t0\t0\t0\t0\nCapInh:\t0\nCapPrm:\t0\n'
                  'CapEff:\t0\nCapBnd:\t0\nCapAmb:\t0\nNoNewPrivs:\t1\n')
        partial = OBSERVE.__globals__['running'].check_text(mounts, status, 'build')
        encode = lambda value: json.dumps(value).encode()
        files = {
            'capture-identity.txt': f'candidate={candidate}\ntree={tree}\ncontainer={CONTAINER}\nimage={IMAGE}\nphase=build\nlabel=before\n'.encode(),
            'source-manifest.identity': f'SOURCE_MANIFEST_ONLY {len(manifest)} {digest}\n'.encode(),
            'source-manifest.tsv': manifest,
            'manifest-status.txt': b'copy=0\ncheck=0\ncleanup=0\n',
            'source-live.stdout': f'SOURCE_BYTES_ONLY candidate={candidate} tree={tree} manifest_sha256={digest} files=1 directories=0\n'.encode(),
            'source-live.stderr': b'',
            'source-bytes.json': encode({'status': 'PASS', 'candidate': candidate, 'candidate_tree': tree, 'manifest_sha256': digest, 'readonly_proven': False}),
            'partial-check.json': encode(partial), 'mountinfo.txt': mounts.encode(), 'status.txt': status.encode(),
            'inspect-before.json': encode(inspection('build')), 'inspect-after.json': encode(inspection('build')),
            'mount-namespace.txt': b'mnt:[100]\n', 'user-namespace.txt': b'user:[101]\n',
            'network-namespace.txt': b'net:[102]\n',
        }
        with tempfile.TemporaryDirectory() as directory:
            def read(_directory, name):
                return files[name]
            with mock.patch.dict(OBSERVE.__globals__, {'data': read}):
                result = OBSERVE(pathlib.Path(directory), 'before', candidate, tree, CONTAINER, IMAGE, 'build')
                self.assertEqual(result['mountinfo_sha256'], hashlib.sha256(mounts.encode()).hexdigest())
                original = files['source-bytes.json']
                files['source-bytes.json'] = original.replace(digest.encode(), b'0' * 64)
                with self.assertRaises(ValueError):
                    OBSERVE(pathlib.Path(directory), 'before', candidate, tree, CONTAINER, IMAGE, 'build')
                files['source-bytes.json'] = original
                files['status.txt'] = status.replace('NoNewPrivs:\t1', 'NoNewPrivs:\t0').encode()
                with self.assertRaises(ValueError):
                    OBSERVE(pathlib.Path(directory), 'before', candidate, tree, CONTAINER, IMAGE, 'build')
                files['status.txt'] = status.encode()
                files['source-live.stdout'] = files['source-live.stdout'].replace(digest.encode(), b'0' * 64)
                with self.assertRaises(ValueError):
                    OBSERVE(pathlib.Path(directory), 'before', candidate, tree, CONTAINER, IMAGE, 'build')


if __name__ == '__main__':
    unittest.main()
