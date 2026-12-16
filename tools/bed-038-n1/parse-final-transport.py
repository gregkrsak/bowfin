#!/usr/bin/env python3
"""Offline checks of retained selected-binutils transport, not entry authority.

Every supplied digest must be established by the independent source/product or
selected-material projection, not learned from the transport being checked.
Complete source custody, link inputs, rooted calls and runtime resolution are
separate gates. This parser deliberately cannot authorize native entry.
"""
import argparse
import importlib.util
import json
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent


def load(name, filename):
    spec = importlib.util.spec_from_file_location(name, HERE / filename)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


RECORD = load('n1_record_parser', 'parse-object-transport.py')
FINAL = load('n1_final_parser', 'inspect-final.py')
TRANSPORT = RECORD.TRANSPORT


def main():
    p = argparse.ArgumentParser()
    for name in ('candidate', 'tree', 'container', 'image', 'final-path', 'executable-sha256',
                 'libgcc-sha256', 'readelf-sha256', 'objdump-sha256'):
        p.add_argument('--' + name, required=True)
    p.add_argument('--profile', choices=('dev', 'release'), required=True)
    p.add_argument('--records', type=Path, required=True)
    a = p.parse_args()
    if not all(re.fullmatch(r'[0-9a-f]{40}', v) for v in (a.candidate, a.tree)):
        raise ValueError('candidate/tree format')
    if not re.fullmatch(r'[0-9a-f]{64}', a.container) or not re.fullmatch(r'sha256:[0-9a-f]{64}', a.image):
        raise ValueError('container/image format')
    if not all(re.fullmatch(r'[0-9a-f]{64}', v) for v in
               (a.executable_sha256, a.libgcc_sha256, a.readelf_sha256, a.objdump_sha256)):
        raise ValueError('digest format')
    cargo_profile = 'debug' if a.profile == 'dev' else 'release'
    pattern = rf'/work/target/{a.profile}/x86_64-unknown-linux-gnu/{cargo_profile}/deps/bed_038_n1-[0-9a-f]{{16,64}}'
    if not re.fullmatch(pattern, a.final_path):
        raise ValueError('unexpected Cargo executable path')

    def read_record(directory, target_kind, input_path, kind, sha, provider=None):
        table = TRANSPORT.FINAL_INSPECTIONS if target_kind == 'final' else {'dynsym': ('readelf', ('--dyn-syms', '-W'))}
        tool_key, flags = table[kind]
        tool_sha = a.objdump_sha256 if tool_key == 'objdump' else a.readelf_sha256
        config = {'profile': a.profile, 'kind': target_kind, 'root': None, 'route': None,
                  'crt': None, 'provider': provider, 'inspection': kind}
        return RECORD.inspect_record(directory, a, config, input_path, tool_key, flags, sha, tool_sha)

    names = ('header', 'segments', 'dynamic', 'dynsym', 'relocations', 'disassembly')
    final = {name: read_record(a.records / 'final' / name, 'final', a.final_path, name, a.executable_sha256)
             for name in names}
    providers = {}
    for name, sha in (('libc', FINAL.LIBC_SHA), ('libgcc', a.libgcc_sha256)):
        providers[name] = read_record(a.records / 'providers' / name / 'dynsym', 'provider',
                                      TRANSPORT.PROVIDERS[name], 'dynsym', sha, name)
    checked = FINAL.inspect_text(final['header'], final['segments'], final['dynamic'],
                                 final['dynsym'], final['relocations'], providers)
    print(json.dumps({'status': 'INCOMPLETE', 'final_checks': checked,
                      'missing': ['authenticated projection and source custody', 'exact link input map',
                                  'selected CRT verification', 'runtime provider resolution',
                                  'rooted final disassembly and generated responsibility']},
                     sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, UnicodeError, ValueError, KeyError, TypeError, json.JSONDecodeError) as exc:
        print('final transport rejected:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
