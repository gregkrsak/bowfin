#!/usr/bin/env python3
"""Compare a frozen FA1 root to provisional parent/deb/Rust projections.

This is a bounded observation, not authority for a build: input projection
provenance, full mount/command continuity and loader resolution remain gates.
"""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import stat
import sys

HERE = Path(__file__).resolve().parent
ROOT = Path('/work/n1/runtime-root')
EVIDENCE = Path('/work/n1/orchestration/evidence')


def module(name, filename):
    spec = importlib.util.spec_from_file_location(name, HERE / filename)
    value = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(value)
    return value


HELPERS = module('n1_fa1_root_helpers', 'fa1-oci-helpers.py')
SOURCE = module('n1_fa1_root_source', 'verify-source-export.py')


def load_json(path):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or before.st_size > 256 * 1024 * 1024:
            raise ValueError('projection file framing')
        data = bytearray()
        while len(data) < before.st_size:
            block = os.read(fd, min(1048576, before.st_size - len(data)))
            if not block:
                raise ValueError('projection file truncated')
            data.extend(block)
        after = os.fstat(fd)
        if (before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns, before.st_ctime_ns) != (after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns, after.st_ctime_ns):
            raise ValueError('projection file changed')
    finally:
        os.close(fd)
    value = json.loads(data.decode('utf-8', 'strict'), object_pairs_hook=HELPERS.unique)
    return value, {'size': len(data), 'sha256': hashlib.sha256(data).hexdigest()}


def decode_path(value):
    if re.search(r'\\(?!040|011|012|134)', value):
        raise ValueError('invalid mount escape')
    value = re.sub(r'\\([0-7]{3})', lambda m: chr(int(m.group(1), 8)), value)
    if (not value.startswith('/') or '\x00' in value or
            (value != '/' and (value.endswith('/') or '//' in value)) or
            any(part in ('.', '..') for part in value.split('/'))):
        raise ValueError('invalid mount path')
    return value


def mount_policy(raw, setup):
    base = str(ROOT)
    policy = {base: ('tmpfs', 'ro'), base + '/work/bowfin': ('tmpfs', 'ro'),
              base + '/work/n1': ('tmpfs', 'rw'), base + '/work/target': ('tmpfs', 'rw'),
              base + '/dev': ('tmpfs', 'rw'), base + '/dev/shm': ('tmpfs', 'rw'),
              base + '/proc': ('proc', 'rw')}
    required = {base: {'ro', 'nodev', 'nosuid'},
                base + '/work/bowfin': {'ro', 'nodev', 'nosuid'},
                base + '/work/n1': {'rw', 'nodev', 'nosuid'},
                base + '/work/target': {'rw', 'nodev', 'nosuid'},
                base + '/dev': {'rw', 'nosuid'},
                base + '/dev/shm': {'rw', 'nodev', 'nosuid'},
                base + '/proc': {'rw', 'nodev', 'nosuid', 'noexec'}}
    actual = {}; ids = set()
    for line in raw.splitlines():
        left, sep, right = line.partition(' - '); f, r = left.split(), right.split()
        if not sep or len(f) < 6 or len(r) < 3 or not f[0].isdigit() or not f[1].isdigit():
            raise ValueError('mountinfo framing')
        point = decode_path(f[4])
        if point != base and not point.startswith(base + '/'):
            continue
        if point in actual or f[0] in ids or point not in policy:
            raise ValueError('unexpected, duplicate or ambiguous root mount')
        ids.add(f[0]); opts = set(f[5].split(',')); fs, mode = policy[point]
        if r[0] != fs or mode not in opts or not required[point] <= opts or ('ro' in opts) == ('rw' in opts):
            raise ValueError('root mount type or mode mismatch')
        actual[point] = {'id': f[0], 'device': f[2], 'root': f[3], 'type': r[0], 'options': sorted(opts)}
    if set(actual) != set(policy):
        raise ValueError('required root mount missing')
    source = actual[base + '/work/bowfin']; selected = setup.get('mount', {})
    if (source['id'] != selected.get('id') or source['device'] != selected.get('device') or
            source['root'] != selected.get('root') or not {'ro', 'nodev', 'nosuid'} <= set(source['options'])):
        raise ValueError('source mount no longer matches checkout')
    return actual


def merged_projection(deb, rust):
    if (deb.get('schema') != 'n1-fa1-parent-deb-projection-v1' or deb.get('status') != 'INCOMPLETE' or
            rust.get('schema') != 'n1-rust-payload-projection-v1' or rust.get('status') != 'INCOMPLETE' or
            not isinstance(deb.get('paths'), dict) or not isinstance(rust.get('paths'), dict)):
        raise ValueError('partial projection input')
    result = dict(deb['paths'])
    for name in ('dev', 'proc'):
        if result.get(name, {}).get('type') != 'directory' or result[name].get('origin') != 'oci-layer':
            raise ValueError('runtime overlay placeholder lacks selected OCI provenance')
    if 'opt/n1-rust' in result:
        raise ValueError('Rust root collides with selected parent/debs')
    result['opt/n1-rust'] = {'type': 'directory', 'mode': 0o755}
    for path, entry in rust['paths'].items():
        name = 'opt/n1-rust/' + path
        if name in result:
            raise ValueError('Rust payload collision')
        result[name] = entry
    result.setdefault('work', {'type': 'directory', 'mode': 0o755})
    return result


def digest_fd(path, info):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if (not stat.S_ISREG(before.st_mode) or before.st_dev != info.st_dev or
                before.st_ino != info.st_ino or before.st_size != info.st_size):
            raise ValueError('file changed before read')
        sha = hashlib.sha256()
        while True:
            data = os.read(fd, 1048576)
            if not data: break
            sha.update(data)
        after = os.fstat(fd)
        if (before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns, before.st_ctime_ns) != (after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns, after.st_ctime_ns):
            raise ValueError('file changed while read')
        return sha.hexdigest()
    finally:
        os.close(fd)


def compare(root, projection):
    # Only these mount roots and descendants are excluded, and only after the
    # exact mount policy has been checked. Their obscured image placeholders
    # are checked by the earlier selected-OCI projection, not reinterpreted.
    overlays = {'dev', 'proc', 'work/bowfin', 'work/n1', 'work/target'}
    expected = {name: item for name, item in projection.items()
                if not any(name == prefix or name.startswith(prefix + '/') for prefix in overlays)}
    seen = set()
    for directory, dirs, files in os.walk(root, topdown=True, followlinks=False):
        rel_dir = Path(directory).relative_to(root)
        for name in list(dirs):
            rel = (rel_dir / name).as_posix()
            if rel in overlays:
                dirs.remove(name)
        for name in dirs + files:
            path = Path(directory) / name; rel = path.relative_to(root).as_posix()
            if rel in overlays:
                continue
            item = expected.get(rel)
            if item is None or rel in seen:
                raise ValueError('unexpected root path: ' + rel)
            seen.add(rel); info = path.lstat(); kind = item.get('type')
            if kind == 'directory':
                if not stat.S_ISDIR(info.st_mode) or stat.S_IMODE(info.st_mode) != item.get('mode'):
                    raise ValueError('directory mismatch: ' + rel)
            elif kind == 'symlink':
                if not stat.S_ISLNK(info.st_mode) or os.readlink(path) != item.get('target'):
                    raise ValueError('symlink mismatch: ' + rel)
            elif kind == 'regular':
                if (not stat.S_ISREG(info.st_mode) or stat.S_IMODE(info.st_mode) != item.get('mode') or
                        info.st_size != item.get('size') or digest_fd(path, info) != item.get('sha256')):
                    raise ValueError('regular file mismatch: ' + rel)
            else:
                raise ValueError('unsupported projected path type')
    if seen != set(expected):
        raise ValueError('projected root path missing')
    return len(seen)


def main():
    if len(sys.argv) != 3:
        raise ValueError('expected parent/deb projection and Rust projection')
    if not os.statvfs(ROOT).f_flag & os.ST_RDONLY:
        raise ValueError('selected root is not read-only')
    HELPERS.require_no_mount_capability()
    setup, setup_identity = load_json(EVIDENCE / 'fa1-checkout-mount.json')
    deb, deb_identity = load_json(sys.argv[1]); rust, rust_identity = load_json(sys.argv[2])
    if (deb.get('candidate') != setup.get('candidate') or deb.get('candidate_tree') != setup.get('candidate_tree')):
        raise ValueError('projection candidate mismatch')
    mounts = mount_policy(HELPERS.proc_text('/proc/self/mountinfo', 4 * 1024 * 1024, 'utf-8'), setup)
    SOURCE.verify(ROOT / 'work/bowfin', EVIDENCE / 'source-manifest.tsv', setup['manifest_sha256'],
                  setup['candidate'], setup['candidate_tree'])
    count = compare(ROOT, merged_projection(deb, rust))
    if mount_policy(HELPERS.proc_text('/proc/self/mountinfo', 4 * 1024 * 1024, 'utf-8'), setup) != mounts:
        raise ValueError('mount graph changed')
    SOURCE.verify(ROOT / 'work/bowfin', EVIDENCE / 'source-manifest.tsv', setup['manifest_sha256'],
                  setup['candidate'], setup['candidate_tree'])
    print(json.dumps({'schema': 'n1-fa1-root-comparison-v1', 'status': 'INCOMPLETE',
                      'candidate': setup['candidate'], 'candidate_tree': setup['candidate_tree'],
                      'checked_paths': count, 'inputs': {'setup': setup_identity, 'deb': deb_identity, 'rust': rust_identity},
                      'mounts': mounts, 'remaining': 'projection provenance, exact loader resolution, '
                      'command/phase association and continuous custody'}, sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, TypeError, json.JSONDecodeError) as exc:
        print('FA1 root comparison incomplete:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
