#!/usr/bin/env python3
"""Synthetic ELF-section association logic; no linker or product runs."""
from pathlib import Path
import copy
import os
import struct
import runpy
import tempfile
import unittest
from unittest import mock

module = runpy.run_path(str(Path(__file__).with_name('prove-entry-bytes.py')))
prove, parse = module['prove'], module['parse']


def pair():
    section = {'type': 1, 'flags': 6, 'address': 0, 'offset': 0, 'size': 4, 'name': '.text'}
    obj = {'bytes': b'ABCD', 'sections': [section],
           'symbols': [{'name': 'b38_n1_c_short', 'type': 2, 'binding': 1, 'section': 0, 'value': 0, 'size': 4}]}
    # Symbol section zero is reserved in ELF; use index one.
    obj['sections'].insert(0, {'type': 0, 'flags': 0})
    obj['symbols'][0]['section'] = 1
    final = {'bytes': b'zzABCDyy', 'sections': [{'type': 0, 'flags': 0},
              {'type': 1, 'flags': 6, 'address': 4096, 'offset': 0, 'size': 8, 'name': '.text'}],
             'symbols': [{'name': 'b38_n1_c_short', 'type': 2, 'binding': 0,
                          'section': 1, 'value': 4098, 'size': 4}]}
    return obj, final


class EntryProof(unittest.TestCase):
    def test_file_read_is_bounded_when_input_grows(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'entry.o'
            path.write_bytes(b'abcd')
            self.assertEqual(module['file_bytes'](path), b'abcd')
            with mock.patch.object(os, 'read', return_value=b''):
                with self.assertRaisesRegex(ValueError, 'short ELF input'):
                    module['file_bytes'](path)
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
                    module['file_bytes'](path)
            self.assertEqual(requests, [4, 1])

    def test_exact_code_is_partial_only(self):
        obj, final = pair()
        self.assertEqual(prove(obj, final, 'short', 'c')['status'], 'SECTION_BYTES_ONLY')

    def test_relocation_is_never_masked(self):
        obj, final = pair()
        obj['sections'].append({'type': 4, 'info': 1, 'size': 24})
        self.assertEqual(prove(obj, final, 'short', 'c')['status'], 'INCOMPLETE')

    def test_wrong_bytes_or_ambiguous_symbol(self):
        obj, final = pair()
        final['bytes'] = b'zzABXDyy'
        with self.assertRaises(ValueError): prove(obj, final, 'short', 'c')
        obj, final = pair()
        final['symbols'].append(copy.deepcopy(final['symbols'][0]))
        with self.assertRaises(ValueError): prove(obj, final, 'short', 'c')

    def test_wrong_entry_and_short_elf(self):
        obj, final = pair()
        with self.assertRaises(ValueError): prove(obj, final, 'wide_trap', 'c')
        with self.assertRaises(ValueError): parse(b'not-elf', 1)

    def test_only_explicit_short_control_entry(self):
        self.assertEqual(module['entry_name']('short', 'c', 'short_rhs_control'),
                         'b38_n1_c_short_rhs_control')
        self.assertEqual(module['entry_name']('short', 'llvm', 'short_rhs_control'),
                         'b38_n1_llvm_short_rhs_control')
        with self.assertRaises(ValueError): module['entry_name']('compute', 'c', 'short_rhs_control')
        with self.assertRaises(ValueError): module['entry_name']('short', 'c', 'arbitrary')

    def test_exact_same_section_relocation(self):
        obj, final = pair()
        obj['sections'][1]['size'] = 12
        obj['symbols'][0]['size'] = 5
        obj['symbols'].append({'name': 'callee', 'type': 2, 'binding': 0,
                               'section': 1, 'value': 9, 'size': 1})
        obj['symbol_table_index'] = 2
        relocation = struct.pack('<QQq', 1, (1 << 32) | 4, -4)
        obj['bytes'] = b'\xe8\0\0\0\0' + b'xxxx' + b'yyy' + relocation
        obj['sections'].append({'type': 4, 'info': 1, 'size': 24, 'offset': 12, 'entsize': 24, 'link': 2})
        final['bytes'] = b'\xe8\x04\0\0\0' + b'xxxx' + b'yyy'
        final['sections'][1].update(offset=0, size=12)
        final['symbols'][0].update(value=4096, size=5)
        result = prove(obj, final, 'short', 'c')
        self.assertEqual(result['status'], 'SECTION_RELOCATIONS_VERIFIED_ONLY')
        self.assertEqual(result['checked_relocations'][0]['linked_displacement'], 4)
        final['bytes'] = b'\xe8\x05\0\0\0' + b'xxxx' + b'yyy'
        with self.assertRaises(ValueError): prove(obj, final, 'short', 'c')


if __name__ == '__main__':
    unittest.main()
