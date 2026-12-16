#!/usr/bin/env python3
"""Parse fixed selected-binutils transport records without invoking binutils.

The supplied digest expectations must come from independently authenticated
N1 material/product projections. This is not an entry-authorization gate:
source association, projection authority, final ELF and responsibility proofs
remain separate and this tool deliberately reports INCOMPLETE.
"""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import stat
import sys

HERE = Path(__file__).resolve().parent

def module(name, filename):
    spec = importlib.util.spec_from_file_location(name, HERE / filename)
    loaded = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loaded)
    return loaded

OBJECT = module('n1_object_inspection', 'inspect-objects.py')
TRANSPORT = module('n1_inspection_transport', 'inspect-transport.py')
MAX_META = 4 * 1024 * 1024
MAX_OUTPUT = 16 * 1024 * 1024
MAX_INPUT = 512 * 1024 * 1024


def regular(path, ceiling, expected_mode=None):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if not stat.S_ISREG(before.st_mode) or before.st_size > ceiling:
            raise ValueError('unbounded or non-regular evidence: ' + str(path))
        if expected_mode is not None and stat.S_IMODE(before.st_mode) != expected_mode:
            raise ValueError('evidence mode mismatch: ' + str(path))
        chunks = []
        remaining = before.st_size
        while remaining:
            block = os.read(fd, min(remaining, 1048576))
            if not block:
                raise ValueError('short evidence read: ' + str(path))
            chunks.append(block)
            remaining -= len(block)
        after = os.fstat(fd)
        if (before.st_dev, before.st_ino, before.st_mode, before.st_size,
            before.st_mtime_ns, before.st_ctime_ns) != (after.st_dev, after.st_ino,
            after.st_mode, after.st_size, after.st_mtime_ns, after.st_ctime_ns):
            raise ValueError('evidence changed during read: ' + str(path))
        return b''.join(chunks)
    finally:
        os.close(fd)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def exact_json(path):
    def pairs(items):
        result = {}
        for k, v in items:
            if k in result:
                raise ValueError('duplicate JSON key')
            result[k] = v
        return result
    return json.loads(regular(path, MAX_META).decode('utf-8', 'strict'), object_pairs_hook=pairs)


def inspect_record(directory, args, expected_config, path, tool_key, flags, input_sha, tool_sha):
    meta = exact_json(directory / 'transport.json')
    config = meta.get('configuration', {})
    tool = TRANSPORT.TOOLS[tool_key]
    if (meta.get('schema') != 'n1-inspection-transport-v1' or meta.get('status') != 'INCOMPLETE'
        or meta.get('candidate') != args.candidate or meta.get('tree') != args.tree
        or meta.get('container') != args.container or meta.get('image') != args.image
        or config != expected_config or meta.get('input_path') != path or meta.get('tool_path') != tool):
        raise ValueError('transport association mismatch')
    before = exact_json(directory / 'inspect-before.json')
    after = exact_json(directory / 'inspect-after.json')
    if not isinstance(before, list) or len(before) != 1 or not isinstance(after, list) or len(after) != 1:
        raise ValueError('container inspection count')
    identity = TRANSPORT.identity(before[0], args.container, args.image)
    if TRANSPORT.identity(after[0], args.container, args.image) != identity:
        raise ValueError('container identity changed')
    expected_identity = meta.get('container_identity')
    # JSON converts the transport's tuples to arrays.
    if json.loads(json.dumps(identity, sort_keys=True)) != expected_identity:
        raise ValueError('recorded container identity mismatch')
    for name, expected, record in (('input-before', input_sha, 'input'),
                                   ('input-after', input_sha, 'input'),
                                   ('tool-before', tool_sha, 'tool'),
                                   ('tool-after', tool_sha, 'tool')):
        mode = meta.get(record, {}).get('mode')
        if not isinstance(mode, int) or isinstance(mode, bool) or not 0 <= mode <= 0o7777:
            raise ValueError('invalid input/tool mode')
        data = regular(directory / name, MAX_INPUT, mode)
        if digest(data) != expected or meta.get(record, {}).get('size') != len(data):
            raise ValueError('input/tool digest mismatch: ' + name)
    if meta.get('input', {}).get('sha256') != input_sha or meta.get('tool', {}).get('sha256') != tool_sha:
        raise ValueError('recorded input/tool digest mismatch')
    command = meta.get('command', {})
    argv = [TRANSPORT.DOCKER, 'exec', '--workdir=/work/bowfin', args.container,
            '/usr/bin/env', '-i', 'LC_ALL=C', 'LANG=C', 'TZ=UTC', tool, *flags, path]
    if command.get('argv') != argv or command.get('exit_status') != 0:
        raise ValueError('inspection command mismatch')
    start, end = command.get('started_unix_ns'), command.get('finished_unix_ns')
    if not isinstance(start, int) or not isinstance(end, int) or end < start:
        raise ValueError('inspection timestamps')
    stdout = regular(directory / 'stdout.bin', MAX_OUTPUT)
    stderr = regular(directory / 'stderr.bin', MAX_OUTPUT)
    if (stderr or command.get('stdout', {}).get('sha256') != digest(stdout)
        or command.get('stdout', {}).get('size') != len(stdout)
        or command.get('stderr', {}).get('sha256') != digest(stderr)
        or command.get('stderr', {}).get('size') != len(stderr)):
        raise ValueError('inspection output mismatch')
    return stdout.decode('utf-8', 'strict')


def inspection(directory, args, kind):
    path = '/work/n1/' + args.profile + '/' + args.root + '.' + args.route + '.o'
    tool_key, flags = TRANSPORT.OBJECT_INSPECTIONS[kind]
    tool_sha = args.objdump_sha256 if tool_key == 'objdump' else args.readelf_sha256
    expected_config = {'profile': args.profile, 'kind': 'object', 'root': args.root,
                       'route': args.route, 'crt': None, 'provider': None, 'inspection': kind}
    return inspect_record(directory, args, expected_config, path, tool_key, flags, args.object_sha256, tool_sha)


def main():
    p = argparse.ArgumentParser()
    p.add_argument('--candidate', required=True); p.add_argument('--tree', required=True)
    p.add_argument('--container', required=True); p.add_argument('--image', required=True)
    p.add_argument('--profile', choices=('dev', 'release'), required=True)
    p.add_argument('--root', choices=OBJECT.ROOTS, required=True)
    p.add_argument('--route', choices=OBJECT.ROUTES, required=True)
    p.add_argument('--object-sha256', required=True); p.add_argument('--readelf-sha256', required=True)
    p.add_argument('--objdump-sha256', required=True); p.add_argument('--records', type=Path, required=True)
    args = p.parse_args()
    if not all(re.fullmatch(r'[0-9a-f]{40}', value) for value in (args.candidate, args.tree)):
        raise ValueError('candidate/tree format')
    if not re.fullmatch(r'[0-9a-f]{64}', args.container) or not re.fullmatch(r'sha256:[0-9a-f]{64}', args.image):
        raise ValueError('container/image format')
    if not all(re.fullmatch(r'[0-9a-f]{64}', value) for value in
               (args.object_sha256, args.readelf_sha256, args.objdump_sha256)):
        raise ValueError('digest format')
    kinds = ('header', 'sections', 'symbols', 'relocations', 'disassembly')
    texts = [inspection(args.records / kind, args, kind) for kind in kinds]
    result = OBJECT.inspect_text(args.root, args.route, *texts)
    print(json.dumps({'status': 'INCOMPLETE', 'object_checks': result,
                      'reason': 'projection authority, complete source custody, final executable and rooted responsibility remain independent gates'},
                     sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, UnicodeError, ValueError, KeyError, TypeError, json.JSONDecodeError) as exc:
        print('object transport rejected:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
