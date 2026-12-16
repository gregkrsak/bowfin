#!/usr/bin/env python3
"""Guard a root-0 host transport; this does not certify selected materials."""
import importlib.util
import json
import os
from pathlib import Path
import re
import selectors
import signal
import stat
import subprocess
import time

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location('n1_command_plan', HERE / 'n1-command-plan.py')
plan = importlib.util.module_from_spec(spec)
spec.loader.exec_module(plan)


def capture_source_check(candidate, tree):
    proc = subprocess.Popen(['/usr/bin/python3', '-I', '-B', '-S',
                             '/work/bowfin/tools/bed-038-n1/verify-source.py',
                             '/work/bowfin', candidate, tree],
                            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, env=plan.ENV, start_new_session=True)
    output = {proc.stdout: bytearray(), proc.stderr: bytearray()}
    selector = selectors.DefaultSelector()
    deadline = time.monotonic() + 120
    try:
        for stream in output:
            selector.register(stream, selectors.EVENT_READ)
        while selector.get_map():
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise ValueError('host source verification timeout')
            for key, _ in selector.select(min(remaining, 0.25)):
                block = os.read(key.fd, 65536)
                if not block:
                    selector.unregister(key.fileobj)
                    continue
                output[key.fileobj].extend(block)
                if len(output[key.fileobj]) > 1024 * 1024:
                    raise ValueError('host source verification output limit')
        code = proc.wait(timeout=max(0.01, deadline - time.monotonic()))
    except BaseException:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        proc.wait()
        raise
    finally:
        selector.close()
        for stream in output:
            stream.close()
    if code or output[proc.stderr]:
        raise ValueError('host source verification failed')
    return json.loads(output[proc.stdout])


def validate(environment, cwd, uid, gid, old_umask, status, mountinfo):
    if environment != plan.ENV or cwd != '/work/bowfin' or uid != 0 or gid != 0 or old_umask != 0o022:
        raise ValueError('host acquisition environment, identity or cwd')
    fields = {}
    for line in status.splitlines():
        key, separator, value = line.partition(':')
        if separator:
            if key in fields:
                raise ValueError('duplicate process status')
            fields[key] = value.strip()
    for key in ('CapEff', 'CapPrm', 'CapBnd', 'CapAmb'):
        value = fields.get(key, '')
        if not re.fullmatch('[0-9a-fA-F]+', value) or int(value, 16) & (1 << 21):
            raise ValueError('host acquisition retains CAP_SYS_ADMIN')
    if fields.get('NoNewPrivs') != '1':
        raise ValueError('host acquisition no-new-privileges')
    matches = []
    for line in mountinfo.splitlines():
        left, separator, right = line.partition(' - ')
        fields, tail = left.split(), right.split()
        if not separator or len(fields) < 6 or len(tail) < 3:
            raise ValueError('host mountinfo framing')
        point = fields[4]
        if point.startswith('/work/bowfin/'):
            raise ValueError('host source submount')
        if point == '/work/bowfin':
            matches.append((fields, tail))
    if (len(matches) != 1 or matches[0][1][0] != 'tmpfs' or matches[0][0][3] != '/' or
            not {'ro', 'nodev', 'nosuid'} <= set(matches[0][0][5].split(',')) or
            'rw' in matches[0][0][5].split(',')):
        raise ValueError('host acquisition source mount')
    left, right = matches[0]
    return tuple(left[:6]), tuple(right[:3])


def check():
    if os.getuid() != 0 or os.getgid() != 0:
        raise ValueError('host acquisition real uid/gid')
    old = os.umask(0o022)
    os.umask(old)
    with open('/proc/self/status', encoding='ascii') as stream:
        status = stream.read(1024 * 1024 + 1)
    with open('/proc/self/mountinfo', encoding='utf-8') as stream:
        mounts = stream.read(4 * 1024 * 1024 + 1)
    if len(status) > 1024 * 1024 or len(mounts) > 4 * 1024 * 1024:
        raise ValueError('host acquisition observation exceeds bound')
    live_mount = validate(dict(os.environ), os.getcwd(), os.geteuid(), os.getegid(), old, status, mounts)
    recorded_path = '/work/n1/orchestration/evidence/host-mountinfo.txt'
    recorded_fd = os.open(recorded_path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        info = os.fstat(recorded_fd)
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size > 4 * 1024 * 1024:
            raise ValueError('recorded host mount identity')
        recorded = os.read(recorded_fd, info.st_size + 1)
        after = os.fstat(recorded_fd)
        if (len(recorded) != info.st_size or
                (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns) !=
                (after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns, after.st_ctime_ns)):
            raise ValueError('recorded host mount identity changed')
    finally:
        os.close(recorded_fd)
    if live_mount != validate(dict(os.environ), os.getcwd(), os.geteuid(), os.getegid(), old,
                              status, recorded.decode('utf-8', 'strict')):
        raise ValueError('host acquisition source mount identity drift')
    path = '/work/n1/orchestration/evidence/identity.txt'
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or before.st_size > 16384:
            raise ValueError('candidate identity record')
        raw = os.read(fd, before.st_size + 1)
        after = os.fstat(fd)
        if (len(raw) != before.st_size or
                (before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns, before.st_ctime_ns) !=
                (after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns, after.st_ctime_ns)):
            raise ValueError('candidate identity record changed')
    finally:
        os.close(fd)
    identity = {}
    for line in raw.decode('ascii', 'strict').splitlines():
        key, separator, value = line.partition('=')
        if not separator or key in identity:
            raise ValueError('candidate identity record framing')
        identity[key] = value
    candidate, tree = identity.get('candidate_commit', ''), identity.get('candidate_tree', '')
    if (not re.fullmatch('[0-9a-f]{40}', candidate) or not re.fullmatch('[0-9a-f]{40}', tree) or
            identity.get('baseline_commit') != 'fb67a7608ab75d9b6721e91b58dbf61e8edaace1' or
            identity.get('baseline_tree') != 'c9e5047eaec9430698cd7a82c1d05205d729994f'):
        raise ValueError('candidate identity record mismatch')
    # Recheck the actual checkout under the same capability/mount boundary.
    proof = capture_source_check(candidate, tree)
    if (proof.get('status') != 'PASS' or proof.get('candidate') != candidate or
            proof.get('candidate_tree') != tree):
        raise ValueError('host source verification identity')
    print(json.dumps({'schema': 'n1-host-acquisition-source-observation-v1',
                      'source': proof, 'source_mount': 'read-only tmpfs',
                      'source_mount_identity': live_mount,
                      'environment': dict(os.environ), 'cwd': os.getcwd(),
                      'uid': os.geteuid(), 'gid': os.getegid(), 'umask': '022',
                      'cap_sys_admin': 'absent', 'no_new_privs': 1},
                     sort_keys=True, separators=(',', ':')), flush=True)


if __name__ == '__main__':
    check()
