#!/usr/bin/env python3
"""Check selected N1-TL1 startup bytes and weak-symbol policy.

A PASS from this script is only a startup-input check. The complete actual
link map, final dynamic imports/providers, and rooted native calls are still
required independently before native entry.
"""
import argparse
import hashlib
import json
import pathlib
import re
import subprocess
import sys

READELF = '/usr/bin/x86_64-linux-gnu-readelf'
SELECTED = {
 '/usr/lib/x86_64-linux-gnu/Scrt1.o': '9438d15c4bac893a0e3aad2c2c86ccbceb59d5872bd07101949f237ee1c92a8b',
 '/usr/lib/x86_64-linux-gnu/crti.o': '077ccb6c68db1794da3ee262c4a16a3c6f8e902845dd0829110ad4b7065e5aa3',
 '/usr/lib/x86_64-linux-gnu/crtn.o': 'a2266079f95b84ccc2162ebbf279bcd78858a748aa1882e0bdb912316c76a58f',
 '/usr/lib/gcc/x86_64-linux-gnu/14/crtbeginS.o': 'c6df2dc23605d640c4f144247cee010a1f9f333d9d86bcd2682dc94247ae107b',
 '/usr/lib/gcc/x86_64-linux-gnu/14/crtendS.o': '055b5475bdbd115d14cff2f232414e8f36f2be88db5c5a37b3f0e1ca258a4793',
 '/usr/lib/x86_64-linux-gnu/libc.so': 'fe2a4ce2930fc6b3966aa987fae808375446c8d3823b8c21792e991aad9c75df',
}
ALLOWED = {
 'crti.o': {'__gmon_start__'},
 'crtbeginS.o': {'_ITM_deregisterTMCloneTable', '_ITM_registerTMCloneTable', '__cxa_finalize'},
}


def capture(args, name):
    p = subprocess.run([READELF, *args], stdin=subprocess.DEVNULL,
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                       timeout=60, check=False)
    name.write_bytes(p.stdout)
    name.with_suffix(name.suffix + '.stderr').write_bytes(p.stderr)
    if p.returncode or p.stderr:
        raise ValueError('readelf failure for ' + str(name))
    return p.stdout.decode('utf-8', 'strict')


def check_weak_inputs(name, symbols, relocations):
    """Check selected startup weak references, including their exact section.

    This verifies a selected input only, not its participation in a final link.
    """
    weak = []
    for line in symbols.splitlines():
        fields = line.split()
        if len(fields) >= 8 and re.fullmatch(r'\d+:', fields[0]) and fields[4] == 'WEAK' and fields[6] == 'UND':
            weak.append(fields[7])
    if len(weak) != len(set(weak)) or not set(weak).issubset(ALLOWED.get(name, set())):
        raise ValueError('unexpected weak input: ' + name)
    if name != 'crtbeginS.o':
        return

    section = None
    rows = []
    for line in relocations.splitlines():
        heading = re.match(r"\s*Relocation section '([^']+)'", line)
        if heading:
            section = heading.group(1)
        if '__cxa_finalize' not in line:
            continue
        fields = line.split()
        if (section != '.rela.text' or len(fields) < 7 or
                not re.fullmatch(r'[0-9a-fA-F]+', fields[0]) or
                fields[4] != '__cxa_finalize'):
            raise ValueError('unparsed or misplaced __cxa_finalize relocation')
        rows.append((int(fields[0], 16), fields[2], ' '.join(fields[-2:])))
    expected = {(0x81, 'R_X86_64_GOTPCREL', '- 5'),
                (0x93, 'R_X86_64_PLT32', '- 4')}
    if len(rows) != 2 or set(rows) != expected or '__cxa_finalize' not in weak:
        raise ValueError('__cxa_finalize input relocation mismatch')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('evidence_directory', type=pathlib.Path)
    a = parser.parse_args()
    a.evidence_directory.mkdir(mode=0o700, parents=False, exist_ok=False)
    out = a.evidence_directory
    data = {'status': 'INCOMPLETE', 'inputs': [],
            'missing_gates': ['actual-final-link-participation', 'other-link-inputs',
                              'final-imports-and-providers', 'rooted-calls']}
    try:
        for name, expected in SELECTED.items():
            path = pathlib.Path(name)
            if not path.is_file():
                raise ValueError('selected input missing: ' + name)
            actual = hashlib.sha256(path.read_bytes()).hexdigest()
            data['inputs'].append({'path': name, 'sha256': actual})
            if actual != expected:
                raise ValueError('selected input digest mismatch: ' + name)
            if path.suffix != '.o':
                continue
            syms = capture(['-sW', name], out / (path.name + '.symbols'))
            relocs = capture(['-rW', name], out / (path.name + '.relocations'))
            check_weak_inputs(path.name, syms, relocs)
        data['selected_startup_checks'] = 'PASS'
    except (OSError, UnicodeError, ValueError, subprocess.SubprocessError) as exc:
        data['error'] = str(exc)
    (out / 'summary.json').write_text(json.dumps(data, sort_keys=True, indent=2) + '\n', encoding='utf-8')
    return 1


if __name__ == '__main__':
    sys.exit(main())
