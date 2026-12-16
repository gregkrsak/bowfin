#!/usr/bin/env python3
"""Compare retained FA1 checkout setup with one runtime observation.

This static parser does not launch a process and cannot prove a capture came
from the actual build, or continuous custody between observations. It always
returns INCOMPLETE and cannot authorize provisioning, compilation or entry.
"""
import json
import re
import sys


def unique(pairs):
    out = {}
    for key, value in pairs:
        if key in out:
            raise ValueError('duplicate JSON field')
        out[key] = value
    return out


def parse_status(raw):
    fields = {}
    for line in raw.splitlines():
        key, sep, value = line.partition(':')
        if sep:
            if key in fields:
                raise ValueError('duplicate process status')
            fields[key] = value.strip()
    for key in ('Uid', 'Gid'):
        if fields.get(key, '').split() != ['0', '0', '0', '0']:
            raise ValueError('runtime UID/GID mismatch')
    for key in ('CapInh', 'CapPrm', 'CapEff', 'CapBnd', 'CapAmb'):
        value = fields.get(key, '')
        if not re.fullmatch('[0-9a-fA-F]+', value) or int(value, 16) & (1 << 21):
            raise ValueError('runtime retains CAP_SYS_ADMIN')
    if fields.get('NoNewPrivs') != '1':
        raise ValueError('runtime lacks no-new-privileges')


def parse_mounts(raw):
    if len(raw) > 4 * 1024 * 1024:
        raise ValueError('mountinfo size')
    matches, seen = [], set()
    for line in raw.splitlines():
        left, sep, right = line.partition(' - ')
        f, r = left.split(), right.split()
        if (not sep or len(f) < 6 or len(r) < 3 or not f[0].isdigit() or
                not f[1].isdigit() or not re.fullmatch('[0-9]+:[0-9]+', f[2])):
            raise ValueError('mountinfo framing')
        if f[0] in seen:
            raise ValueError('duplicate mount ID')
        seen.add(f[0])
        if re.search(r'\\(?!040|011|012|134)', f[4]):
            raise ValueError('unknown mount path escape')
        point = re.sub(r'\\([0-7]{3})', lambda m: chr(int(m.group(1), 8)), f[4])
        if (not point.startswith('/') or '\x00' in point or
                (point != '/' and (point.endswith('/') or '//' in point)) or
                any(part in ('.', '..') for part in point.split('/'))):
            raise ValueError('invalid mount path')
        if point.startswith('/work/bowfin/'):
            raise ValueError('source submount')
        if point == '/work/bowfin':
            matches.append((f, r))
    if len(matches) != 1:
        raise ValueError('source mount target')
    f, r = matches[0]
    opts = f[5].split(',')
    if (f[3] != '/' or r[0] != 'tmpfs' or not {'ro', 'nodev', 'nosuid'} <= set(opts) or 'rw' in opts):
        raise ValueError('source mount not read-only tmpfs')
    return {'id': f[0], 'device': f[2], 'root': f[3], 'filesystem': r[0], 'mount_source': r[1]}


def check(setup, status, mounts, stat_line, cwd):
    if not isinstance(setup, dict) or setup.get('schema') != 'n1-fa1-checkout-setup-v1' or setup.get('status') != 'CHECKOUT_SETUP_ONLY':
        raise ValueError('setup record identity')
    if (not re.fullmatch('[0-9a-f]{40}', setup.get('candidate', '')) or
            not re.fullmatch('[0-9a-f]{40}', setup.get('candidate_tree', '')) or
            not re.fullmatch('[0-9a-f]{64}', setup.get('manifest_sha256', '')) or
            any(not isinstance(setup.get(k), int) or isinstance(setup[k], bool) or setup[k] < 0
                for k in ('source_dev', 'source_ino'))):
        raise ValueError('setup identity fields')
    if cwd != '/work/bowfin\n':
        raise ValueError('runtime working directory')
    parse_status(status)
    live = parse_mounts(mounts)
    expected = setup.get('mount')
    if not isinstance(expected, dict) or any(live[k] != expected.get(k) for k in live):
        raise ValueError('runtime source mount differs from checked-out mount')
    if stat_line != f"{setup.get('source_dev')}:{setup.get('source_ino')}\n":
        raise ValueError('runtime source directory identity')
    return {'schema': 'n1-fa1-runtime-partial-v1', 'status': 'INCOMPLETE',
            'candidate': setup.get('candidate'), 'candidate_tree': setup.get('candidate_tree'),
            'manifest_sha256': setup.get('manifest_sha256'), 'source_mount': live,
            'reason': 'observation-to-command association and continuous cohort custody are not established'}


def bounded(path, limit):
    with open(path, 'rb') as stream:
        raw = stream.read(limit + 1)
    if len(raw) > limit:
        raise ValueError('observation exceeds bound')
    return raw.decode('utf-8', 'strict')


def main():
    if len(sys.argv) != 6:
        raise ValueError('expected setup, process-status, mountinfo, stat and cwd files')
    setup = json.loads(bounded(sys.argv[1], 65536), object_pairs_hook=unique)
    result = check(setup, bounded(sys.argv[2], 1048576), bounded(sys.argv[3], 4 * 1048576),
                   bounded(sys.argv[4], 256), bounded(sys.argv[5], 256))
    print(json.dumps(result, sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, UnicodeError, ValueError, TypeError, json.JSONDecodeError) as exc:
        print('FA1 runtime observation rejected:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
