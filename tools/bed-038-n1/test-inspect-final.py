#!/usr/bin/env python3
"""Synthetic import-policy tests; no selected binaries or tools are run."""
import pathlib
import runpy
import unittest

MODULE = runpy.run_path(str(pathlib.Path(__file__).with_name('inspect-final.py')))
CHECK = MODULE['check_imports']
INSPECT = MODULE['inspect_text']
CXA = '1: 0 0 FUNC WEAK DEFAULT UND __cxa_finalize@GLIBC_2.2.5\n'
PROVIDERS = {
    'libc': '1: 0 1 FUNC GLOBAL DEFAULT 1 __cxa_finalize@@GLIBC_2.2.5\n',
    'libgcc': '',
}
RELOCATION = '0001 0002 R_X86_64_GLOB_DAT 0000 __cxa_finalize@GLIBC_2.2.5 + 0\n'
HEADER = "Class: ELF64\nData: 2's complement, little endian\nType: DYN\nMachine: Advanced Micro Devices X86-64\n"
SEGMENTS = '[Requesting program interpreter: /lib64/ld-linux-x86-64.so.2]'
DYNAMIC = ' (NEEDED) Shared library: [libc.so.6]\n (NEEDED) Shared library: [libgcc_s.so.1]\n'


class ImportPolicy(unittest.TestCase):
    def test_exact_weak_cxa(self):
        imports, relocations = CHECK(CXA, RELOCATION, PROVIDERS)
        self.assertEqual(imports[0]['providers'], ['libc'])
        self.assertEqual(relocations, [RELOCATION.rstrip('\n')])

    def test_final_identity_and_dependency_policy(self):
        self.assertEqual(INSPECT(HEADER, SEGMENTS, DYNAMIC, CXA, RELOCATION, PROVIDERS)['needed'],
                         ['libc.so.6', 'libgcc_s.so.1'])
        cases = ((HEADER.replace('DYN', 'EXEC'), SEGMENTS, DYNAMIC),
                 (HEADER, SEGMENTS.replace('ld-linux', 'other'), DYNAMIC),
                 (HEADER, SEGMENTS, DYNAMIC + ' (NEEDED) Shared library: [libm.so.6]\n'),
                 (HEADER, SEGMENTS, DYNAMIC + ' (RUNPATH) Library runpath: [/tmp]\n'))
        for header, segments, dynamic in cases:
            with self.subTest(header=header, segments=segments, dynamic=dynamic), self.assertRaises(ValueError):
                INSPECT(header, segments, dynamic, CXA, RELOCATION, PROVIDERS)

    def test_binding_name_version_and_relocation_mismatch(self):
        for symbols, relocs in (
            (CXA.replace(' WEAK ', ' GLOBAL '), RELOCATION),
            (CXA.replace('@GLIBC_2.2.5', ''), RELOCATION),
            (CXA, RELOCATION.replace('GLOB_DAT', 'JUMP_SLOT')),
            (CXA, RELOCATION.replace('@GLIBC_2.2.5', '')),
            (CXA, RELOCATION.replace('@GLIBC_2.2.5', '@GLIBC_2.39')),
            (CXA, ''),
        ):
            with self.subTest(symbols=symbols, relocs=relocs), self.assertRaises(ValueError):
                CHECK(symbols, relocs, PROVIDERS)

    def test_unversioned_hook_and_unresolved_import(self):
        for name in ('__gmon_start__', '_ITM_deregisterTMCloneTable', 'unknown@GLIBC_2.39'):
            symbols = CXA + f'2: 0 0 FUNC WEAK DEFAULT UND {name}\n'
            with self.subTest(name=name), self.assertRaises(ValueError):
                CHECK(symbols, RELOCATION, PROVIDERS)

    def test_weak_hook_dynamic_relocation_rejects(self):
        for name in ('__gmon_start__', '_ITM_deregisterTMCloneTable', '_ITM_registerTMCloneTable'):
            with self.subTest(name=name), self.assertRaises(ValueError):
                CHECK(CXA, RELOCATION + '0003 0004 R_X86_64_GLOB_DAT 0000 ' + name + ' + 0\n', PROVIDERS)

    def test_provider_inventory_or_wrong_provider_rejects(self):
        for providers in ({'libc': PROVIDERS['libc']},
                          {'libc': '', 'libgcc': PROVIDERS['libc']},
                          {'libc': PROVIDERS['libc'], 'libgcc': PROVIDERS['libc']}):
            with self.subTest(providers=providers), self.assertRaises(ValueError):
                CHECK(CXA, RELOCATION, providers)


if __name__ == '__main__':
    unittest.main()
