#!/usr/bin/env python3
"""Prepared selected-deb stream adapter; never an N1 entry authorization.

The underlying supervisor currently rejects command admission before fork.
If that independent gate is completed later, this adapter requires complete
owned-child settlement before parsing the fixed selected decoder's tar stream.
"""
import importlib.util
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import tarfile

HERE = Path(__file__).resolve().parent
EVIDENCE = Path('/work/n1/orchestration/evidence/command-records')


def module(name, filename):
    spec = importlib.util.spec_from_file_location(name, HERE / filename)
    value = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(value)
    return value


SUP = module('n1_deb_supervisor', 'fa1-supervision.py')
ARCHIVE = module('n1_deb_archive', 'project-archive-paths.py')


def fixed_argv(name):
    if not re.fullmatch(r'[A-Za-z0-9.+~_%:-]+\.deb', name):
        raise ValueError('invalid selected archive name')
    prefix = ['/usr/sbin/chroot', '/work/n1/runtime-root', '/bin/bash', '-c',
              'cd /work/bowfin; exec /usr/bin/env -i "$@"', '--']
    argv = prefix + [key + '=' + value for key, value in SUP.PLAN.ENV.items()] + [
        '/usr/bin/dpkg-deb', '--fsys-tarfile', '/work/n1/tmp/materials/ubuntu/' + name]
    selected = SUP.fixed_command(argv, SUP.PLAN.ENV)
    if selected.get('phase') != 'deb-projection' or selected.get('archive') != name:
        raise ValueError('archive is not selected')
    return argv


def open_evidence(index, suffix):
    if type(index) is not int or not 0 <= index < 55 or suffix not in ('stdout', 'stderr'):
        raise ValueError('deb evidence name')
    info = EVIDENCE.lstat()
    if not stat.S_ISDIR(info.st_mode) or EVIDENCE.is_symlink() or EVIDENCE.resolve() != EVIDENCE:
        raise ValueError('deb evidence directory')
    path = EVIDENCE / (f'deb-{index:02d}.' + suffix)
    return os.open(path, os.O_RDWR | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC, 0o644)


def retain_record(index, record):
    path = EVIDENCE / (f'deb-{index:02d}.json')
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC, 0o644)
    with os.fdopen(fd, 'wb') as stream:
        stream.write((json.dumps(record, sort_keys=True, separators=(',', ':')) + '\n').encode())
        stream.flush()
        os.fsync(stream.fileno())


def verify_stream(fd, expected):
    before = os.fstat(fd)
    if (not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or
            before.st_size != expected.get('bytes')):
        raise ValueError('deb spool identity')
    os.lseek(fd, 0, os.SEEK_SET)
    digest = hashlib.sha256()
    while True:
        data = os.read(fd, 1048576)
        if not data:
            break
        digest.update(data)
    after = os.fstat(fd)
    keys = ('st_dev', 'st_ino', 'st_mode', 'st_nlink', 'st_size', 'st_mtime_ns', 'st_ctime_ns')
    if any(getattr(before, k) != getattr(after, k) for k in keys) or digest.hexdigest() != expected.get('sha256'):
        raise ValueError('deb spool changed or digest mismatch')
    os.lseek(fd, 0, os.SEEK_SET)
    return (before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns, before.st_ctime_ns)


def observe(index, name, projection, owners):
    argv = fixed_argv(name)
    out = open_evidence(index, 'stdout')
    try:
        err = open_evidence(index, 'stderr')
        try:
            try:
                record = SUP.supervise(argv, SUP.PLAN.ENV, out, err, 300, 30)
            except Exception as exc:
                retain_record(index, {'status': 'INCOMPLETE', 'primary_failure': type(exc).__name__,
                                      'detail': str(exc)[:512],
                                      'stage': 'command-admission-or-supervision', 'argv': argv})
                raise
            retain_record(index, record)
            if (record.get('status') != 'INCOMPLETE' or record.get('command_observation_complete') is not True or
                    record.get('streams', {}).get('stderr', {}).get('bytes') != 0):
                raise ValueError('selected decoder custody or diagnostics incomplete')
            before = verify_stream(out, record['streams']['stdout'])
            with os.fdopen(os.dup(out), 'rb') as stream, tarfile.open(fileobj=stream, mode='r|') as tar:
                ARCHIVE.add_tar(tar, projection, name, owners)
            if verify_stream(out, record['streams']['stdout']) != before:
                raise ValueError('deb spool identity changed during parsing')
            protected = ('dev', 'proc', 'work/bowfin', 'work/n1', 'work/target')
            if any(item.get('origin') == name and
                   any(path == prefix or path.startswith(prefix + '/') for prefix in protected)
                   for path, item in projection.items()):
                raise ValueError('deb targets protected runtime overlay or source')
            return record
        finally:
            os.close(err)
    finally:
        os.close(out)


if __name__ == '__main__':
    raise SystemExit('INCOMPLETE: this module has no command-entry CLI')
