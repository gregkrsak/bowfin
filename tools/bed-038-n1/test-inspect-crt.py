#!/usr/bin/env python3
"""Synthetic parsing tests; no compiler, binary, or selected tool is run."""
import pathlib
import runpy
import unittest

CHECK = runpy.run_path(str(pathlib.Path(__file__).with_name('inspect-crt.py')))['check_weak_inputs']
SYMBOLS = '''
  1: 0000000000000000     0 NOTYPE  WEAK   DEFAULT  UND __cxa_finalize
  2: 0000000000000000     0 NOTYPE  WEAK   DEFAULT  UND _ITM_registerTMCloneTable
'''
RELOCS = '''
Relocation section '.rela.text' at offset 0x100 contains 2 entries:
0000000000000081  0000000100000009 R_X86_64_GOTPCREL 0000000000000000 __cxa_finalize - 5
0000000000000093  0000000100000004 R_X86_64_PLT32 0000000000000000 __cxa_finalize - 4
'''


class StartupInputs(unittest.TestCase):
    def test_exact_selected_rows(self):
        CHECK('crtbeginS.o', SYMBOLS, RELOCS)

    def test_misplaced_section_rejects(self):
        with self.assertRaises(ValueError):
            CHECK('crtbeginS.o', SYMBOLS, RELOCS.replace('.rela.text', '.rela.data'))

    def test_duplicate_missing_wrong_offset_or_addend_reject(self):
        for relocs in (RELOCS + RELOCS.splitlines()[-1] + '\n',
                       RELOCS.replace(RELOCS.splitlines()[-1], ''),
                       RELOCS.replace('0000000000000081', '0000000000000082'),
                       RELOCS.replace('__cxa_finalize - 5', '__cxa_finalize - 6')):
            with self.subTest(relocs=relocs), self.assertRaises(ValueError):
                CHECK('crtbeginS.o', SYMBOLS, relocs)

    def test_other_weak_or_versioned_reference_rejects(self):
        for symbols in (SYMBOLS + ' 3: 0 0 NOTYPE WEAK DEFAULT UND surprise\n',
                        SYMBOLS.replace('__cxa_finalize', '__cxa_finalize@GLIBC_2.2.5')):
            with self.subTest(symbols=symbols), self.assertRaises(ValueError):
                CHECK('crtbeginS.o', symbols, RELOCS)

    def test_other_startup_input_weak_policy(self):
        CHECK('crti.o', ' 1: 0 0 NOTYPE WEAK DEFAULT UND __gmon_start__', '')
        with self.assertRaises(ValueError):
            CHECK('Scrt1.o', ' 1: 0 0 NOTYPE WEAK DEFAULT UND __gmon_start__', '')


if __name__ == '__main__':
    unittest.main()
