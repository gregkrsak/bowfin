#!/usr/bin/env python3
"""Reconcile two retained phase observations; not an execution authority.

This independently compares source identity, container identity, mounted
volumes, namespaces and the observed mount graph.  Continuous custody,
material projection and authenticated capture-command execution remain
separate mandatory gates; the program always returns INCOMPLETE.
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

MAX_FILE = 4 * 1024 * 1024
spec = importlib.util.spec_from_file_location(
    'n1_running_custody', Path(__file__).resolve().with_name('check-running-custody.py'))
running = importlib.util.module_from_spec(spec)
spec.loader.exec_module(running)


def data(directory, name):
    fd = os.open(directory / name, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or before.st_size > MAX_FILE:
            raise ValueError('invalid retained observation')
        chunks = []
        remaining = before.st_size
        while remaining:
            chunk = os.read(fd, min(remaining, 1048576))
            if not chunk:
                raise ValueError('truncated observation')
            chunks.append(chunk)
            remaining -= len(chunk)
        after = os.fstat(fd)
        fields = ('st_dev', 'st_ino', 'st_mode', 'st_size', 'st_mtime_ns', 'st_ctime_ns')
        if any(getattr(before, key) != getattr(after, key) for key in fields):
            raise ValueError('observation changed while reading')
        return b''.join(chunks)
    finally:
        os.close(fd)


def parsed(raw):
    def pairs(entries):
        result = {}
        for key, value in entries:
            if key in result:
                raise ValueError('duplicate JSON key')
            result[key] = value
        return result
    return json.loads(raw.decode('utf-8', 'strict'), object_pairs_hook=pairs)


def container_identity(value, container, image, phase):
    if not isinstance(value, list) or len(value) != 1 or not isinstance(value[0], dict):
        raise ValueError('container inspection framing')
    item = value[0]
    state, host, config = item.get('State', {}), item.get('HostConfig', {}), item.get('Config', {})
    security = host.get('SecurityOpt') or []
    supervisor = "umask 022; trap 'exit 0' TERM INT; while :; do /bin/sleep 1; done"
    if (item.get('Id') != container or item.get('Image') != image or
            state.get('Running') is not True or not isinstance(state.get('Pid'), int) or
            isinstance(state['Pid'], bool) or state['Pid'] <= 0 or not state.get('StartedAt') or
            host.get('ReadonlyRootfs') is not True or host.get('NetworkMode') != 'none' or
            host.get('Privileged') is not False or host.get('CapAdd') or
            host.get('PidMode') not in ('', 'private') or
            set(host.get('CapDrop') or []) != {'ALL'} or len(security) != 1 or
            security[0] not in ('no-new-privileges', 'no-new-privileges:true') or
            config.get('WorkingDir') != '/work/bowfin' or config.get('User') not in ('', '0', '0:0') or
            config.get('Cmd') != ['/bin/sh', '-c', supervisor]):
        raise ValueError('container runtime identity or policy')
    required = {'/usr', '/etc', '/var', '/opt', '/work/n1', '/work/target'}
    mounts = item.get('Mounts')
    if not isinstance(mounts, list) or len(mounts) != len(required):
        raise ValueError('container volume count')
    rows = []
    for mount in mounts:
        target = mount.get('Destination')
        expected_rw = phase == 'provision' or target in {'/work/n1', '/work/target'}
        if (target not in required or mount.get('Type') != 'volume' or
                mount.get('RW') is not expected_rw or not mount.get('Name') or not mount.get('Source')):
            raise ValueError('container volume policy')
        rows.append((target, mount['Name'], mount['Source'], expected_rw))
    if {r[0] for r in rows} != required:
        raise ValueError('missing or duplicate volume')
    return state['Pid'], state['StartedAt'], tuple(security), tuple(sorted(rows))


def observation(directory, label, candidate, tree, container, image, phase):
    if directory.is_symlink() or not directory.is_dir():
        raise ValueError('observation directory')
    identity = (f'candidate={candidate}\ntree={tree}\ncontainer={container}\nimage={image}\n'
                f'phase={phase}\nlabel={label}\n').encode()
    if data(directory, 'capture-identity.txt') != identity:
        raise ValueError('capture association')
    evidence = Path('/work/n1/orchestration/evidence')
    record = data(evidence, 'source-manifest.identity').decode('ascii', 'strict')
    match = re.fullmatch(r'SOURCE_MANIFEST_ONLY ([0-9]+) ([0-9a-f]{64})\n', record)
    manifest = data(evidence, 'source-manifest.tsv')
    if (not match or int(match.group(1)) != len(manifest) or
            match.group(2) != hashlib.sha256(manifest).hexdigest() or
            not manifest.startswith(f'N1-SOURCE-MANIFEST-V1\t{candidate}\t{tree}\n'.encode())):
        raise ValueError('candidate-bound source manifest')
    if data(directory, 'manifest-status.txt') != b'copy=0\ncheck=0\ncleanup=0\n':
        raise ValueError('source manifest transport or check failed')
    live = data(directory, 'source-live.stdout').decode('ascii', 'strict')
    pattern = (rf'SOURCE_BYTES_ONLY candidate={candidate} tree={tree} '
               rf'manifest_sha256={match.group(2)} files=[1-9][0-9]* directories=[0-9]+\n')
    if not re.fullmatch(pattern, live) or data(directory, 'source-live.stderr'):
        raise ValueError('live source-byte check')
    source = parsed(data(directory, 'source-bytes.json'))
    if (source.get('status') != 'PASS' or source.get('candidate') != candidate or
            source.get('candidate_tree') != tree or source.get('manifest_sha256') != match.group(2) or
            source.get('readonly_proven') is not False):
        raise ValueError('source byte association')
    partial = parsed(data(directory, 'partial-check.json'))
    if (partial.get('schema') != 'n1-running-custody-partial-v1' or
            partial.get('status') != 'INCOMPLETE' or partial.get('phase') != phase or
            partial.get('capabilities') != 'zero' or partial.get('no_new_privs') != 1):
        raise ValueError('partial runtime custody observation')
    mountinfo = data(directory, 'mountinfo.txt')
    status = data(directory, 'status.txt')
    if running.check_text(mountinfo.decode('utf-8', 'strict'),
                          status.decode('utf-8', 'strict'), phase) != partial:
        raise ValueError('partial result does not match retained raw observations')
    first = container_identity(parsed(data(directory, 'inspect-before.json')), container, image, phase)
    last = container_identity(parsed(data(directory, 'inspect-after.json')), container, image, phase)
    if first != last:
        raise ValueError('container changed during observation')
    ns = []
    for kind in ('mount', 'user', 'network'):
        raw = data(directory, kind + '-namespace.txt').decode('ascii').strip()
        expected = {'mount': 'mnt', 'user': 'user', 'network': 'net'}[kind]
        if not re.fullmatch(expected + r':\[[0-9]+\]', raw):
            raise ValueError('namespace identity')
        ns.append(raw)
    return {'container': first, 'namespaces': ns,
            'mountinfo_sha256': hashlib.sha256(mountinfo).hexdigest(),
            'source': source}


def main():
    parser = argparse.ArgumentParser()
    for key in ('before', 'after', 'candidate', 'tree', 'container', 'image', 'phase'):
        parser.add_argument('--' + key, required=True)
    args = parser.parse_args()
    if (not re.fullmatch('[0-9a-f]{40}', args.candidate) or
            not re.fullmatch('[0-9a-f]{40}', args.tree) or
            not re.fullmatch('[0-9a-f]{64}', args.container) or
            not re.fullmatch('sha256:[0-9a-f]{64}', args.image) or
            args.phase not in ('provision', 'build')):
        raise ValueError('invalid association')
    root = Path('/work/n1/orchestration')
    for label, supplied in (('before', args.before), ('after', args.after)):
        expected = root / ('n1-running-custody-' + args.phase + '-' + args.container[:12] + '-' + label)
        if Path(supplied) != expected:
            raise ValueError('observation outside the fixed phase path')
        for ancestor in (expected, *expected.parents):
            if ancestor.is_symlink() or not ancestor.is_dir():
                raise ValueError('symlinked or missing observation ancestor')
    common = (args.candidate, args.tree, args.container, args.image, args.phase)
    before = observation(Path(args.before), 'before', *common)
    after = observation(Path(args.after), 'after', *common)
    if before != after:
        raise ValueError('cross-phase observation changed')
    print(json.dumps({'schema': 'n1-custody-pair-partial-v1', 'status': 'INCOMPLETE',
                      'candidate': args.candidate, 'tree': args.tree, 'phase': args.phase,
                      'mountinfo_sha256': before['mountinfo_sha256'],
                      'reason': 'capture command authority, continuous source custody and material projection remain unproved'},
                     sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, UnicodeError, ValueError, TypeError, KeyError) as exc:
        print('custody pair rejected:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
