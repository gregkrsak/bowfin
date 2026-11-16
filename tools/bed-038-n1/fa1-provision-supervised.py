#!/usr/bin/env python3
"""Prepared supervised N1 installer wrapper; always INCOMPLETE.

The child admission gate is currently closed before fork. Successful future
supervision would still not substitute for independent projection or custody.
"""
import importlib.util
import json
import os
from pathlib import Path
import stat
import sys

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location('n1_provision_supervisor', HERE / 'fa1-supervision.py')
SUP = importlib.util.module_from_spec(spec)
spec.loader.exec_module(SUP)
EVIDENCE = Path('/work/n1/orchestration/evidence/command-records')


def record_json(value):
    path = EVIDENCE / 'provision.json'
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC, 0o644)
    with os.fdopen(fd, 'wb') as stream:
        stream.write((json.dumps(value, sort_keys=True, separators=(',', ':')) + '\n').encode())
        stream.flush()
        os.fsync(stream.fileno())


def main():
    if len(sys.argv) != 1 or dict(os.environ) != SUP.PLAN.ENV or os.getcwd() != '/work/n1/runtime-root/work/bowfin':
        raise ValueError('provision supervisor context')
    if not EVIDENCE.exists():
        EVIDENCE.mkdir(mode=0o755, parents=False, exist_ok=False)
    info = EVIDENCE.lstat()
    if not stat.S_ISDIR(info.st_mode) or EVIDENCE.is_symlink() or EVIDENCE.resolve() != EVIDENCE:
        raise ValueError('provision evidence directory')
    prefix = ['/usr/sbin/chroot', '/work/n1/runtime-root', '/bin/bash', '-c',
              'cd /work/bowfin; exec /usr/bin/env -i "$@"', '--']
    argv = prefix + [key + '=' + value for key, value in SUP.PLAN.ENV.items()] + [
        '/bin/bash', '/work/bowfin/tools/bed-038-n1/provision-materials.sh']
    SUP.fixed_command(argv, SUP.PLAN.ENV)
    flags = os.O_RDWR | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC
    out = os.open(EVIDENCE / 'provision.stdout', flags, 0o644)
    try:
        err = os.open(EVIDENCE / 'provision.stderr', flags, 0o644)
        try:
            try:
                result = SUP.supervise(argv, SUP.PLAN.ENV, out, err, 5400, 30)
            except Exception as exc:
                record_json({'status': 'INCOMPLETE', 'stage': 'command-admission-or-supervision',
                             'primary_failure': type(exc).__name__, 'detail': str(exc)[:512], 'argv': argv})
                raise
            record_json(result)
            print(json.dumps({'status': 'INCOMPLETE', 'supervision_record': str(EVIDENCE / 'provision.json'),
                              'remaining': 'independent root projection, toolchain and cohort custody'},
                             sort_keys=True, separators=(',', ':')))
        finally:
            os.close(err)
    finally:
        os.close(out)
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, TypeError) as exc:
        print('FA1 supervised installer incomplete:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
