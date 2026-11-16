#!/usr/bin/env python3
"""Check captured mount/capability facts for a running N1 container.

Inputs must be retained from that container and bound to its inspected identity
by the host orchestrator. This partial check does not establish the input binding,
source bytes or host/daemon custody and deliberately returns INCOMPLETE.
"""
import json
import re
import sys

OCTAL = re.compile(r'\\([0-7]{3})')
VOLUMES = {'/usr', '/etc', '/var', '/opt', '/work/n1', '/work/target'}


def decode(value):
    # Linux mountinfo escapes only space, tab, newline and backslash. Unknown
    # escapes or embedded NUL must not be normalized into an accepted path.
    if re.search(r'\\(?!040|011|012|134)', value):
        raise ValueError('unsupported mountinfo escape')
    decoded = OCTAL.sub(lambda m: chr(int(m.group(1), 8)), value)
    if '\x00' in decoded:
        raise ValueError('mountinfo contains NUL')
    return decoded


def check_text(lines, status, phase):
    if phase not in ('provision', 'build'):
        raise ValueError('unexpected phase')
    if len(lines) > 4 * 1024 * 1024:
        raise ValueError('mount inventory too large')
    mounts, ids = {}, set()
    for line in lines.splitlines():
        left, sep, right = line.partition(' - ')
        fields, tail = left.split(), right.split()
        if (not sep or len(fields) < 6 or len(tail) < 3 or not fields[0].isdigit()
                or not fields[1].isdigit() or not re.fullmatch(r'[0-9]+:[0-9]+', fields[2])):
            raise ValueError('malformed mountinfo')
        point = decode(fields[4])
        root = decode(fields[3])
        opts = fields[5].split(',')
        if (not point.startswith('/') or not root.startswith('/') or
                any(part in ('.', '..') for part in point.split('/')) or
                (point != '/' and (point.endswith('/') or '//' in point)) or
                ('ro' in opts) == ('rw' in opts)):
            raise ValueError('malformed mount point or access flags')
        mid = int(fields[0])
        if mid in ids or point in mounts:
            raise ValueError('duplicate mount identity or target')
        ids.add(mid)
        mounts[point] = {'id': mid, 'dev': fields[2], 'root': root,
                         'options': opts, 'fs': tail[0]}
    if '/' not in mounts or 'ro' not in mounts['/']['options']:
        raise ValueError('container root is not read-only')
    source = '/work/bowfin'
    for point in mounts:
        if point == '/work' or point == source or point.startswith(source + '/'):
            raise ValueError('source or source ancestor has a separate mount')
        if point.startswith('/work/n1/') or point.startswith('/work/target/'):
            raise ValueError('unexpected submount beneath an output root')
        if any(point.startswith(root + '/') for root in ('/usr', '/opt', '/var')):
            raise ValueError('unexpected submount beneath a toolchain volume')
        if point.startswith('/etc/') and point not in {
                '/etc/hosts', '/etc/hostname', '/etc/resolv.conf'}:
            raise ValueError('unexpected submount beneath configuration volume')
    for volume in VOLUMES:
        expected = 'rw' if phase == 'provision' or volume in {'/work/n1', '/work/target'} else 'ro'
        if volume not in mounts or expected not in mounts[volume]['options']:
            raise ValueError('phase volume missing or has incorrect write mode')
    if len(status) > 1024 * 1024:
        raise ValueError('process status too large')
    fields = {}
    for line in status.splitlines():
        key, sep, value = line.partition(':')
        if sep:
            if key in fields:
                raise ValueError('duplicate process status field')
            fields[key] = value.strip()
    for key in ('Uid', 'Gid'):
        values = fields.get(key, '').split()
        if len(values) != 4 or any(value != '0' for value in values):
            raise ValueError('container process uid/gid')
    for key in ('CapInh', 'CapPrm', 'CapEff', 'CapBnd', 'CapAmb'):
        value = fields.get(key, '')
        if not re.fullmatch(r'[0-9a-fA-F]+', value) or int(value, 16) != 0:
            raise ValueError('container process has capabilities')
    if fields.get('NoNewPrivs') != '1':
        raise ValueError('no-new-privileges missing')
    return {'schema': 'n1-running-custody-partial-v1', 'status': 'INCOMPLETE',
                      'reason': 'capture/container association, source-tree identity and host-daemon custody not established by this parser',
                      'root_mount': mounts['/'], 'provisioning_mounts': {x: mounts[x] for x in sorted(VOLUMES)},
                      'phase': phase, 'uid': 0, 'gid': 0, 'capabilities': 'zero', 'no_new_privs': 1}


def main():
    if len(sys.argv) != 4 or sys.argv[3] not in ('provision', 'build'):
        raise ValueError('expected captured mountinfo, process status and phase')
    with open(sys.argv[1], encoding='utf-8') as f:
        lines = f.read(4 * 1024 * 1024 + 1)
    with open(sys.argv[2], encoding='utf-8') as f:
        status = f.read(1024 * 1024 + 1)
    print(json.dumps(check_text(lines, status, sys.argv[3]), sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except Exception as exc:
        print('runtime custody incomplete:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
