#!/usr/bin/env python3
"""Synthetic parser checks only; no toolchain or N1 candidate is executed."""
import pathlib
import os
import runpy
import json
import sys
import tempfile
import unittest
from unittest import mock

MODULE = runpy.run_path(str(pathlib.Path(__file__).with_name('inspect-objects.py')))
CHECK = MODULE['inspect_text']
HEADER = '''Class: ELF64
Data: 2's complement, little endian
Type: REL (Relocatable file)
Machine: Advanced Micro Devices X86-64
'''
SYMBOLS = '1: 0000000000000000 10 FUNC GLOBAL DEFAULT 1 b38_n1_c_short\n'
DISASSEMBLY = '''
0000000000000000 <b38_n1_c_short>:
   0:  c3                      ret
'''


class NativeObjectParser(unittest.TestCase):
    def test_unsettled_capture_cannot_launch_inspection_tool(self):
        capture = MODULE['capture']
        subprocess = capture.__globals__['subprocess']
        with tempfile.TemporaryDirectory() as directory:
            output = pathlib.Path(directory) / 'header'
            with mock.patch.object(subprocess, 'run', side_effect=AssertionError('tool launched')) as run, \
                    mock.patch.object(subprocess, 'Popen', side_effect=AssertionError('tool launched')) as popen:
                with self.assertRaisesRegex(ValueError, 'bounded inspection capture and process settlement'):
                    capture(['/usr/bin/x86_64-linux-gnu-readelf', '-hW', '/fake/input'], output)
            run.assert_not_called()
            popen.assert_not_called()
            self.assertFalse(output.exists())
            self.assertFalse(output.with_suffix('.stderr').exists())

    def test_missing_capture_is_reported_as_incomplete(self):
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            objects = root / 'objects'
            objects.mkdir()
            (objects / 'compute.llvm.o').write_bytes(b'object')
            evidence = root / 'evidence'
            with mock.patch.object(sys, 'argv', ['inspect-objects.py', str(objects), str(evidence)]):
                self.assertEqual(MODULE['main'](), 1)
            summary = json.loads((evidence / 'object-summary.json').read_text())
            self.assertEqual(summary['status'], 'INCOMPLETE')
            self.assertEqual(summary['final_executable_gate'], 'NOT_PERFORMED')
            self.assertIn('bounded inspection capture', summary['reason'])

    def test_object_read_is_bounded_and_does_not_authorize_custody(self):
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            path = root / 'short.c.o'
            path.write_bytes(b'abcd')
            inspect = MODULE['inspect_one']
            outputs = {'header': HEADER, 'sections': '', 'symbols': SYMBOLS,
                       'relocations': '', 'disassembly': DISASSEMBLY}
            calls = []

            def fake_capture(argv, output):
                calls.append((argv, output))
                return outputs[output.name.rsplit('.', 1)[1]]

            with mock.patch.dict(inspect.__globals__, {'capture': fake_capture}):
                result = inspect(root, root, 'short', 'c')
                self.assertEqual(result['bytes'], 4)
                self.assertEqual(result['status'], 'object-checks-only')
                self.assertEqual(len(calls), 5)

                actual_read = os.read
                requests = []

                def grow_after_first_read(fd, size):
                    result = actual_read(fd, size)
                    requests.append(size)
                    if len(requests) == 1:
                        with path.open('ab') as stream:
                            stream.write(b'efgh')
                    return result

                calls.clear()
                with mock.patch.object(os, 'read', side_effect=grow_after_first_read):
                    with self.assertRaisesRegex(ValueError, 'grew while reading'):
                        inspect(root, root, 'short', 'c')
                self.assertEqual(requests, [4, 1])
                self.assertEqual(calls, [])

    def check(self, header=HEADER, sections='', symbols=SYMBOLS, relocs='', disassembly=DISASSEMBLY):
        return CHECK('short', 'c', header, sections, symbols, relocs, disassembly)

    def test_minimal_matching_object_facts(self):
        self.assertEqual(self.check()['status'], 'object-checks-only')

    def test_identity_and_tls_reject(self):
        for kwargs in ({'header': HEADER.replace('REL (Relocatable file)', 'DYN')},
                       {'sections': ' .tdata '},
                       {'symbols': SYMBOLS + '2: 0 0 TLS GLOBAL DEFAULT 1 x\n'},
                       {'relocs': ' R_X86_64_TPOFF32 x'}):
            with self.subTest(kwargs=kwargs), self.assertRaises(ValueError):
                self.check(**kwargs)

    def test_unexpected_import_and_dispatch_reject(self):
        for symbol in ('open', 'machine_step', '__libc_start_main'):
            with self.subTest(symbol=symbol), self.assertRaises(ValueError):
                self.check(symbols=SYMBOLS + f'2: 0 0 FUNC GLOBAL DEFAULT UND {symbol}\n')

    def test_indirect_or_unknown_call_reject(self):
        for instruction in ('call *%rax', 'call 100 <unregistered>',
                            'jmp *%rax', 'jmp 100 <unregistered>',
                            'jne 100 <unregistered>', 'loop 100 <unregistered>'):
            with self.subTest(instruction=instruction), self.assertRaises(ValueError):
                self.check(disassembly=DISASSEMBLY + '  1: ' + instruction + '\n')

    def test_local_branches_are_not_external_edges(self):
        disassembly = DISASSEMBLY + '  1: jne 3 <b38_n1_c_short+0x3>\n'
        self.assertEqual(self.check(disassembly=disassembly)['direct_call_edges'], [])

    def test_next_instruction_relocation_is_not_attributed_to_branch(self):
        disassembly = DISASSEMBLY + ('  1: jne 3 <b38_n1_c_short+0x3>\n'
                                    '  2: mov %rax,%rbx R_X86_64_PC32 unregistered-0x4\n')
        self.assertEqual(self.check(disassembly=disassembly)['direct_call_edges'], [])

    def test_allowed_stack_failure_is_not_semantic_approval(self):
        symbols = SYMBOLS + '2: 0 0 FUNC GLOBAL DEFAULT UND __stack_chk_fail\n'
        disassembly = DISASSEMBLY + '  1: call 0 <b38_n1_c_short>\n  2: R_X86_64_PLT32 __stack_chk_fail-0x4\n'
        result = self.check(symbols=symbols, disassembly=disassembly)
        self.assertEqual(result['undefined'], ['__stack_chk_fail'])
        self.assertEqual(result['status'], 'object-checks-only')


if __name__ == '__main__':
    unittest.main()
