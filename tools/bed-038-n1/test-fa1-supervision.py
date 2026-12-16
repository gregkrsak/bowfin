#!/usr/bin/env python3
"""Static/synthetic supervision-policy checks; no fork, prctl or signal."""
import copy
import hashlib
import io
import os
from pathlib import Path
import runpy
import tempfile
import types
import unittest
from unittest import mock

m = runpy.run_path(str(Path(__file__).with_name('fa1-supervision.py')))
status = ('Uid:\t0\t0\t0\t0\nGid:\t0\t0\t0\t0\nCapInh:\t0\nCapPrm:\t0\nCapEff:\t0\n'
          'CapBnd:\t0\nCapAmb:\t0\nNoNewPrivs:\t1\n')


class SupervisionPolicy(unittest.TestCase):
    def test_zero_uid_and_no_mount_capability(self):
        m['validate_preconditions'](status, 0, 0, 1)
        for altered in (status.replace('CapEff:\t0', 'CapEff:\t200000'),
                        status.replace('NoNewPrivs:\t1', 'NoNewPrivs:\t0'),
                        status.replace('Uid:\t0\t0\t0\t0', 'Uid:\t1\t0\t0\t0')):
            with self.assertRaises(ValueError): m['validate_preconditions'](altered, 0, 0, 1)
        with self.assertRaises(ValueError): m['validate_preconditions'](status, 0, 0, 2)

    def test_positive_unique_child_inventory(self):
        self.assertEqual(m['child_ids']('12 34\n'), [12, 34])
        self.assertEqual(m['child_ids']('2147483647'), [2147483647])
        for text in ('0', '12 12', '-1', 'abc', '2147483648', '9' * 65536):
            with self.assertRaises(ValueError): m['child_ids'](text)

    def test_terminal_status_requires_positive_owned_pid(self):
        self.assertEqual(m['decoded_status'](123, 0)['kind'], 'exit')
        with self.assertRaises(ValueError): m['decoded_status'](0, 0)

    def test_host_file_hash_bounds_and_mutation(self):
        hash_file = m['hash_stable_host_file']
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / 'code'
            path.write_bytes(b'abcd')
            with path.open('rb') as stream:
                self.assertEqual(hash_file(stream.fileno(), os.fstat(stream.fileno())),
                                 hashlib.sha256(b'abcd').hexdigest())
            real_read = os.read
            calls = []
            def grow_after_read(fd, size):
                data = real_read(fd, size)
                calls.append(size)
                if len(calls) == 1:
                    with path.open('ab') as stream:
                        stream.write(b'efgh')
                return data
            with path.open('rb') as stream:
                before = os.fstat(stream.fileno())
                with mock.patch.object(os, 'read', side_effect=grow_after_read):
                    with self.assertRaisesRegex(ValueError, 'grew while reading'):
                        hash_file(stream.fileno(), before)
            self.assertEqual(calls, [4, 1])

            path.write_bytes(b'abcd')
            calls.clear()
            def truncate_after_partial_read(fd, size):
                data = real_read(fd, min(size, 2))
                calls.append(size)
                if len(calls) == 1:
                    with path.open('wb'):
                        pass
                return data
            with path.open('rb') as stream:
                before = os.fstat(stream.fileno())
                with mock.patch.object(os, 'read', side_effect=truncate_after_partial_read):
                    with self.assertRaisesRegex(ValueError, 'short host supervisor code input'):
                        hash_file(stream.fileno(), before)

    def test_executable_mapping_binds_open_file_device_and_inode(self):
        parse = m['executable_mapping_identities']
        require = m['require_mapped_file_identity']
        maps = (b'1000-2000 r-xp 00000000 08:01 42 /usr/bin/example\n'
                b'2000-3000 r--p 00001000 08:01 42 /usr/bin/example\n'
                b'3000-4000 r-xp 00000000 00:00 0 [vdso]\n')
        mapped = parse(maps)
        self.assertEqual(mapped, {'/usr/bin/example': (8, 1, 42)})
        good = types.SimpleNamespace(st_dev=os.makedev(8, 1), st_ino=42)
        require(good, mapped['/usr/bin/example'])
        for bad in (types.SimpleNamespace(st_dev=os.makedev(8, 1), st_ino=43),
                    types.SimpleNamespace(st_dev=os.makedev(8, 2), st_ino=42)):
            with self.assertRaisesRegex(ValueError, 'mapped file identity mismatch'):
                require(bad, mapped['/usr/bin/example'])
        # Imported module files need not themselves be executable mappings.
        require(good, None)
        for bad_maps in (
                maps + b'4000-5000 r-xp 00000000 08:01 43 /usr/bin/example\n',
                b'1000-2000 r-xp 00000000 08:01 42 /usr/bin/example (deleted)\n',
                b'1000-2000 r-xp 00000000 zz:01 42 /usr/bin/example\n',
                b'1000-2000 r-xp 00000000 08:01 0 /usr/bin/example\n',
                b'1000-2000 r-xp 00000000 00:00 0 [anonymous]\n'):
            with self.assertRaises(ValueError):
                parse(bad_maps)

    def test_only_fixed_pre_entry_command(self):
        plan = m['PLAN'].command('dev')['commands'][0]
        prefix = ['/usr/sbin/chroot', '/work/n1/runtime-root', '/bin/bash', '-c',
                  'cd /work/bowfin; exec /usr/bin/env -i "$@"', '--']
        argv = prefix + [k + '=' + v for k, v in plan['environment'].items()] + plan['argv']
        self.assertEqual(m['fixed_command'](argv, plan['environment'])['phase'], 'emit')
        wrong = copy.deepcopy(argv); wrong[-1] = '--different'
        with self.assertRaises(ValueError): m['fixed_command'](wrong, plan['environment'])
        changed = dict(plan['environment']); changed['EXTRA'] = 'x'
        with self.assertRaises(ValueError): m['fixed_command'](argv, changed)
        provision = prefix + [k + '=' + v for k, v in m['PLAN'].ENV.items()] + [
            '/bin/bash', '/work/bowfin/tools/bed-038-n1/provision-materials.sh']
        self.assertEqual(m['fixed_command'](provision, m['PLAN'].ENV)['phase'], 'provision')
        rows = list(m['csv'].DictReader(io.StringIO(Path(__file__).with_name('N1-TL1-archives.tsv').read_text()), delimiter='\t'))
        selected = prefix + [k + '=' + v for k, v in m['PLAN'].ENV.items()] + [
            '/usr/bin/dpkg-deb', '--fsys-tarfile', '/work/n1/tmp/materials/ubuntu/' + rows[0]['archive']]
        self.assertEqual(m['fixed_command'](selected, m['PLAN'].ENV)['phase'], 'deb-projection')
        selected[-1] = '/work/n1/tmp/materials/ubuntu/unselected.deb'
        with self.assertRaises(ValueError): m['fixed_command'](selected, m['PLAN'].ENV)

    def test_no_cli_execution_path(self):
        # Static source check only: do not call supervise, fork or prctl.
        source = Path(__file__).with_name('fa1-supervision.py').read_text()
        self.assertIn('INCOMPLETE: authenticated command admission unavailable', source)
        self.assertIn('INCOMPLETE: no command can be launched by this module as a CLI', source)

    def test_mocked_isolated_network_observation(self):
        observe = m['network_observation']; g = observe.__globals__
        with mock.patch.object(g['HELPERS'], 'bounded', return_value=b'net:[1]\n'), \
             mock.patch.object(g['HELPERS'], 'proc_text', return_value='Iface Destination\n'), \
             mock.patch.object(g['os'], 'readlink', return_value='net:[2]'), \
             mock.patch.object(g['socket'], 'if_nameindex', return_value=[(1, 'lo')]):
            self.assertEqual(observe()['interfaces'], [[1, 'lo']])
            with mock.patch.object(g['socket'], 'if_nameindex', return_value=[(1, 'lo'), (2, 'eth0')]):
                with self.assertRaises(ValueError): observe()


if __name__ == '__main__':
    unittest.main()
