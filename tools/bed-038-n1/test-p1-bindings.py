#!/usr/bin/env python3
"""Synthetic P0/P1 policy checks; no producer, linker or product executes."""
import hashlib
import json
import os
from pathlib import Path
import runpy
import struct
import tempfile
import unittest
from unittest import mock

m = runpy.run_path(str(Path(__file__).with_name('check-p1-bindings.py')))
check_p0, read_at, identity = m['check_p0'], m['read_at'], m['identity']


def p0(root=4, entry=1, backend=2, plan=b'plan'):
    return (b'BWN1PRD1' + struct.pack('<II', 1, root) + bytes([entry]) + hashlib.sha256(plan).digest() +
            b'f' * 32 + b'c' * 32 + bytes([1, backend, 1]) + struct.pack('<8Q', *m['SCHEDULE']))


class P1(unittest.TestCase):
    def test_strict_ascii_unescaped_json_subset(self):
        self.assertEqual(m['parse_p1'](b'{ "name": "abc", "size": 3 }'), {'name': 'abc', 'size': 3})
        for raw in (b'{"name":"a\\u0062"}', b'{"name":"\xff"}',
                    b'{"name":"a","name":"b"}', b'{"size":NaN}'):
            with self.subTest(raw=raw), self.assertRaises((ValueError, UnicodeError)):
                m['parse_p1'](raw)

    def test_fixed_p0_and_control_are_distinct(self):
        normal = check_p0(p0(), b'plan', 'short', 'c', 'normal')
        control = check_p0(p0(entry=2), b'plan', 'short', 'c', 'short_rhs_control')
        self.assertNotEqual(normal['product'], control['product'])
        self.assertEqual(normal['plan'], control['plan'])

    def test_wrong_plan_root_backend_or_entry_rejected(self):
        for raw, plan, root, route, variant in (
            (p0(), b'other', 'short', 'c', 'normal'),
            (p0(root=2), b'plan', 'short', 'c', 'normal'),
            (p0(backend=1), b'plan', 'short', 'c', 'normal'),
            (p0(entry=2), b'plan', 'short', 'c', 'normal'),
            (p0()[:-1], b'plan', 'short', 'c', 'normal')):
            with self.subTest(root=root, route=route, variant=variant), self.assertRaises(ValueError):
                check_p0(raw, plan, root, route, variant)

    def test_regular_identity_and_symlink_rejection(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / 'work').mkdir()
            (root / 'work' / 'a').write_bytes(b'abc')
            data = read_at(root, '/work/a', 8, os.getuid(), os.getgid())
            meta = {'path': '/work/a', 'size': 3, 'sha256': hashlib.sha256(b'abc').hexdigest()}
            identity(meta, '/work/a', data)
            meta['sha256'] = '0' * 64
            with self.assertRaises(ValueError): identity(meta, '/work/a', data)
            (root / 'work' / 'a').unlink()
            (root / 'work' / 'a').symlink_to('/etc/passwd')
            with self.assertRaises(OSError): read_at(root, '/work/a', 8, os.getuid(), os.getgid())

    def test_read_at_exact_limit_and_growth(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            path = root / 'artifact'
            path.write_bytes(b'abcd')
            self.assertEqual(read_at(root, '/artifact', 4, os.getuid(), os.getgid()), b'abcd')
            real_read = os.read
            calls = []

            def grow_after_read(fd, size):
                data = real_read(fd, size)
                calls.append(size)
                if len(calls) == 1:
                    with path.open('ab') as stream:
                        stream.write(b'efgh')
                return data

            with mock.patch.object(os, 'read', side_effect=grow_after_read):
                with self.assertRaisesRegex(ValueError, 'grew while reading'):
                    read_at(root, '/artifact', 4, os.getuid(), os.getgid())
            self.assertEqual(calls, [4, 1])

    def test_ten_entries_bind_eight_objects(self):
        check = m['check']; g = check.__globals__; profile = 'dev'
        commands = g['PLAN'].command(profile)['commands']
        emit = next(row for row in commands if row['phase'] == 'emit')
        link = next(row for row in commands if row['phase'] == 'link-no-run')
        files = {}
        def item(path, data):
            files[path] = data
            return {'path': path, 'size': len(data), 'sha256': hashlib.sha256(data).hexdigest()}
        executable = '/work/target/dev/x86_64-unknown-linux-gnu/debug/deps/bed_038_n1-' + 'a' * 16
        entries = []
        for root, root_id in m['ROOT_IDS'].items():
            for route, backend in m['ROUTE_IDS'].items():
                for variant in (('normal', 'short_rhs_control') if root == 'short' else ('normal',)):
                    prefix = f'/work/n1/dev/{root}.{route}'
                    plan = (root + route).encode()
                    source = ('source' + root + route).encode()
                    obj = ('object' + root + route).encode()
                    phases = ('llvm-opt', 'llvm-llc') if route == 'llvm' else ('c-gcc',)
                    entries.append({'root': root, 'route': route, 'variant': variant,
                        'entry': g['ENTRY'].entry_name(root, route, variant),
                        'plan': item(prefix + '.plan.bin', plan),
                        'product': item(prefix + '.' + variant + '.product.bin',
                                        p0(root=root_id, entry=1 if variant == 'normal' else 2, backend=backend, plan=plan)),
                        'source': item(f'/work/n1/dev/{root}.generated.' + ('ll' if route == 'llvm' else 'c'), source),
                        'intermediate': item(f'/work/n1/dev/{root}.optimized.ll', b'intermediate' + source) if route == 'llvm' else None,
                        'object': item(prefix + '.o', obj),
                        'producer_argv': [row['argv'] for row in commands if row.get('root') == root and row['phase'] in phases],
                        'producer_environment': emit['environment']})
        record = {'schema': 'n1-p1-bindings-v1', 'candidate': 'a' * 40, 'tree': 'b' * 40,
                  'profile': profile, 'material_sha256': m['MATERIAL_SHA'],
                  'toolchain_observation_sha256': 'c' * 64, 'emit_argv': emit['argv'],
                  'emit_environment': emit['environment'], 'link_argv': link['argv'],
                  'link_environment': link['environment'],
                  'cargo_json': item('/work/n1/dev/cargo-test.jsonl', b'cargo\n'),
                  'executable': item(executable, b'exe'), 'entries': entries}
        def read(_root, path, _limit): return files[path]
        def proof(_obj, _final, root, route, variant):
            # Leave relocations incomplete: no synthetic test can authorize entry.
            index = list(m['ROOT_IDS']).index(root) * 2 + list(m['ROUTE_IDS']).index(route)
            return {'status': 'INCOMPLETE', 'entry': g['ENTRY'].entry_name(root, route, variant),
                    'entry_value': index * 16 + (1 if variant == 'short_rhs_control' else 0)}
        def invoke():
            raw = json.dumps(record, sort_keys=True).encode()
            return check(record, '/unused', 'a' * 40, 'b' * 40, profile,
                         hashlib.sha256(raw).hexdigest(), raw, executable)
        with mock.patch.dict(g, {'read_at': read}), \
             mock.patch.object(g['SELECT'], 'select', return_value=executable), \
             mock.patch.object(g['ENTRY'], 'parse', side_effect=lambda raw, _kind: raw), \
             mock.patch.object(g['ENTRY'], 'prove', side_effect=proof):
            self.assertEqual(invoke()['status'], 'INCOMPLETE')
            entries[-1]['product']['sha256'] = '0' * 64
            with self.assertRaises(ValueError): invoke()
            product_path = entries[-1]['product']['path']
            entries[-1]['product']['sha256'] = hashlib.sha256(files[product_path]).hexdigest()
            def aliased(_obj, _final, root, route, variant):
                index = list(m['ROOT_IDS']).index(root) * 2 + list(m['ROUTE_IDS']).index(route)
                return {'status': 'SECTION_BYTES_ONLY', 'final_section': '.text',
                        'final_section_offset': index * 16, 'object_section_size': 8,
                        'entry_value': index * 16}
            with mock.patch.object(g['ENTRY'], 'prove', side_effect=aliased):
                with self.assertRaises(ValueError): invoke()


if __name__ == '__main__':
    unittest.main()
