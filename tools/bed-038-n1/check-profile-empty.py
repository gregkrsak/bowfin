#!/usr/bin/env python3
"""Check FC6 per-profile empty directories without granting build entry."""
import importlib.util
import json
import os
from pathlib import Path
import stat
import sys

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location('n1_profile_command_plan', HERE / 'n1-command-plan.py')
plan = importlib.util.module_from_spec(spec)
spec.loader.exec_module(plan)


def check(root, profile, expected_uid=0, expected_gid=0):
    if profile not in ('dev', 'release'):
        raise ValueError('invalid profile')
    records = []
    for logical in plan.command(profile)['pre_profile_empty_mode_0700']:
        fd = os.open(root, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC)
        try:
            for part in logical[1:].split('/'):
                child = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=fd)
                os.close(fd)
                fd = child
            before = os.fstat(fd)
            with os.scandir(fd) as scan:
                has_entry = next(scan, None) is not None
            if (not stat.S_ISDIR(before.st_mode) or stat.S_IMODE(before.st_mode) != 0o700 or
                    before.st_uid != expected_uid or before.st_gid != expected_gid or has_entry):
                raise ValueError('profile directory not empty, mode 0700, or root-owned: ' + logical)
            after = os.fstat(fd)
            keys = ('st_dev', 'st_ino', 'st_mode', 'st_uid', 'st_gid', 'st_mtime_ns', 'st_ctime_ns')
            if any(getattr(before, key) != getattr(after, key) for key in keys):
                raise ValueError('profile directory changed during observation')
            records.append({'path': logical, 'device': before.st_dev, 'inode': before.st_ino,
                            'mode': '0700', 'uid': before.st_uid, 'gid': before.st_gid})
        finally:
            os.close(fd)
    return {'schema': 'n1-profile-directories-v1', 'status': 'INCOMPLETE', 'profile': profile,
            'directories': records, 'reason': 'source/material custody and build authorization remain required'}


def main():
    if len(sys.argv) != 3 or sys.argv[1] != '/work/n1/runtime-root':
        raise ValueError('expected fixed selected root and profile')
    print(json.dumps(check(Path(sys.argv[1]), sys.argv[2]), sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError) as exc:
        print('profile directories incomplete:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
