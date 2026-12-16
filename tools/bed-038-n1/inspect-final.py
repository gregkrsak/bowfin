#!/usr/bin/env python3
"""Selected N1-TL1 final-ELF checks; not by itself an entry authorization.

The provider-projection digest must be independently derived from the verified
OCI/deb closure. This tool does not prove the link-input map or rooted calls.
Retain its raw output and pair it with those separate mandatory checks.
"""
import argparse
import hashlib
import json
import pathlib
import re
import subprocess
import sys

READELF = '/usr/bin/x86_64-linux-gnu-readelf'
LIBC = pathlib.Path('/usr/lib/x86_64-linux-gnu/libc.so.6')
LOADER = pathlib.Path('/usr/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2')
LIBGCC = pathlib.Path('/usr/lib/x86_64-linux-gnu/libgcc_s.so.1')
LIBC_SHA = '511f825ee075610ac9c0f7f91e2c13de2000d0f7b859f6461137e809a0a009d0'
LOADER_SHA = 'c20a2dc8917c755f02b94049356320fe1f62ac7d9f8994731f807d9df39302da'


def digest(path):
    h = hashlib.sha256()
    with path.open('rb') as source:
        for chunk in iter(lambda: source.read(1048576), b''):
            h.update(chunk)
    return h.hexdigest()


def capture(args, path):
    r = subprocess.run([READELF, *args], stdin=subprocess.DEVNULL,
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                       timeout=120, check=False)
    path.write_bytes(r.stdout)
    path.with_suffix(path.suffix + '.stderr').write_bytes(r.stderr)
    if r.returncode or r.stderr:
        raise ValueError('readelf failed')
    return r.stdout.decode('utf-8', 'strict')


def symbol_rows(text):
    for line in text.splitlines():
        p = line.split()
        if len(p) >= 8 and re.fullmatch(r'\d+:', p[0]):
            yield {'type': p[3], 'binding': p[4], 'visibility': p[5],
                   'index': p[6], 'name': p[7]}


def versioned(name):
    parts = name.replace('@@', '@').rsplit('@', 1)
    if len(parts) != 2 or not parts[0]:
        return None
    return tuple(parts)


def allowed_namespace(version):
    glibc = re.fullmatch(r'GLIBC_2\.(\d+)(?:\.(\d+))?', version)
    if glibc:
        minor, patch = int(glibc.group(1)), int(glibc.group(2) or 0)
        return (minor, patch) >= (2, 5) and (minor, patch) <= (39, 0)
    return re.fullmatch(r'GCC_\d+(?:\.\d+)+', version) is not None


def check_imports(symbols, relocs, provider_outputs):
    """Check versioned imports against the selected provider exports.

    Provider bytes and actual runtime resolution require separate evidence;
    this routine never authorizes entry.
    """
    if set(provider_outputs) != {'libc', 'libgcc'}:
        raise ValueError('provider inventory mismatch')
    exports = {}
    for provider, text in provider_outputs.items():
        for row in symbol_rows(text):
            ver = versioned(row['name'])
            if (ver and row['index'] != 'UND' and row['binding'] in ('GLOBAL', 'WEAK')
                and row['visibility'] in ('DEFAULT', 'PROTECTED') and allowed_namespace(ver[1])):
                exports.setdefault(ver, set()).add(provider)
    imports = []
    for row in symbol_rows(symbols):
        if row['index'] != 'UND' or not row['name']:
            continue
        ver = versioned(row['name'])
        if not ver or not allowed_namespace(ver[1]) or ver not in exports:
            raise ValueError('unapproved or unresolved dynamic import: ' + row['name'])
        if row['binding'] not in ('GLOBAL', 'WEAK') or row['visibility'] != 'DEFAULT':
            raise ValueError('unapproved import binding or visibility')
        imports.append({**row, 'providers': sorted(exports[ver])})
    names = {row['name'] for row in imports}
    if names & {'__gmon_start__', '_ITM_deregisterTMCloneTable', '_ITM_registerTMCloneTable'}:
        raise ValueError('optional undefined hook remains')
    if re.search(r'\b(?:__gmon_start__|_ITM_deregisterTMCloneTable|_ITM_registerTMCloneTable)\b', relocs):
        raise ValueError('optional weak hook remains a dynamic relocation target')
    cxa = [row for row in imports if row['name'] == '__cxa_finalize@GLIBC_2.2.5']
    if len(cxa) != 1 or any(cxa[0][k] != v for k, v in
         {'type': 'FUNC', 'binding': 'WEAK', 'visibility': 'DEFAULT'}.items()) or cxa[0]['providers'] != ['libc']:
        raise ValueError('versioned __cxa_finalize mismatch')
    cxa_relocations = [line for line in relocs.splitlines() if '__cxa_finalize' in line]
    if not cxa_relocations or any('R_X86_64_GLOB_DAT' not in line or
            not re.search(r'\b__cxa_finalize@GLIBC_2\.2\.5(?:\s|$)', line)
            for line in cxa_relocations):
        raise ValueError('__cxa_finalize relocation mismatch')
    return imports, cxa_relocations


def inspect_text(header, segments, dynamic, symbols, relocs, provider_outputs):
    """Check retained readelf text; provenance and final calls are separate."""
    for pattern in (r'Class:\s+ELF64\b', r'Data:\s+2\x27s complement, little endian',
                    r'Type:\s+DYN\b', r'Machine:\s+Advanced Micro Devices X86-64'):
        if not re.search(pattern, header):
            raise ValueError('ELF identity mismatch')
    if '[Requesting program interpreter: /lib64/ld-linux-x86-64.so.2]' not in segments:
        raise ValueError('interpreter mismatch')
    needed = re.findall(r'\(NEEDED\).*?\[([^]]+)\]', dynamic)
    if sorted(needed) != ['libc.so.6', 'libgcc_s.so.1']:
        raise ValueError('DT_NEEDED mismatch')
    if re.search(r'\((?:RPATH|RUNPATH|AUDIT|DEPAUDIT|TEXTREL)\)|\bTEXTREL\b', dynamic):
        raise ValueError('prohibited dynamic tag')
    imports, cxa_relocations = check_imports(symbols, relocs, provider_outputs)
    return {'needed': needed, 'imports': imports, 'cxa_relocations': cxa_relocations}


def main():
    p = argparse.ArgumentParser()
    p.add_argument('executable', type=pathlib.Path)
    p.add_argument('evidence_directory', type=pathlib.Path)
    p.add_argument('--projected-libgcc-sha256', required=True)
    a = p.parse_args()
    a.evidence_directory.mkdir(mode=0o700, parents=False, exist_ok=False)
    out = a.evidence_directory
    report = {'status': 'INCOMPLETE', 'missing_gates': ['authenticated-libgcc-projection',
              'complete-link-input-map-and-crt-weak-relocations', 'rooted-generated-call-graph']}
    try:
        if not re.fullmatch(r'[0-9a-f]{64}', a.projected_libgcc_sha256):
            raise ValueError('invalid projected libgcc digest')
        if a.executable.is_symlink() or not a.executable.is_file():
            raise ValueError('executable not regular')
        actual = {'libc': digest(LIBC), 'loader': digest(LOADER), 'libgcc': digest(LIBGCC),
                  'executable': digest(a.executable)}
        report['sha256'] = actual
        if actual['libc'] != LIBC_SHA or actual['loader'] != LOADER_SHA or actual['libgcc'] != a.projected_libgcc_sha256:
            raise ValueError('selected provider identity mismatch')
        header = capture(['-hW', str(a.executable)], out / 'header.txt')
        segments = capture(['-lW', str(a.executable)], out / 'segments.txt')
        dynamic = capture(['-dW', str(a.executable)], out / 'dynamic.txt')
        symbols = capture(['--dyn-syms', '-W', str(a.executable)], out / 'dynsym.txt')
        relocs = capture(['-rW', str(a.executable)], out / 'relocations.txt')
        provider_outputs = {
            'libc': capture(['--dyn-syms', '-W', str(LIBC)], out / 'libc-exports.txt'),
            'libgcc': capture(['--dyn-syms', '-W', str(LIBGCC)], out / 'libgcc-exports.txt'),
        }
        checked = inspect_text(header, segments, dynamic, symbols, relocs, provider_outputs)
        report.update({'partial_checks': 'PASS', **checked})
    except (OSError, UnicodeError, ValueError, subprocess.SubprocessError) as exc:
        report['error'] = str(exc)
    (out / 'summary.json').write_text(json.dumps(report, sort_keys=True, indent=2) + '\n', encoding='utf-8')
    # This program intentionally cannot qualify the final executable alone.
    return 1


if __name__ == '__main__':
    sys.exit(main())
