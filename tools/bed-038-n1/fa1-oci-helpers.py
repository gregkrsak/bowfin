#!/usr/bin/env python3
"""Data-only helpers for the unexecuted FA1 selected-root custody path."""
import hashlib
import os
from pathlib import Path
import stat

ROOT = Path('/work/n1/runtime-root')
SOURCE = ROOT / 'work/bowfin'


def unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError('duplicate FA1 evidence field')
        result[key] = value
    return result

def bounded(path, limit):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size > limit:
            raise ValueError('invalid control record')
        data = b''
        while len(data) < info.st_size:
            piece = os.read(fd, min(1048576, info.st_size - len(data)))
            if not piece:
                raise ValueError('short control record')
            data += piece
        after = os.fstat(fd)
        attrs = ('st_dev', 'st_ino', 'st_mode', 'st_nlink', 'st_size', 'st_mtime_ns', 'st_ctime_ns')
        if any(getattr(info, a) != getattr(after, a) for a in attrs):
            raise ValueError('control record changed')
        return data
    finally:
        os.close(fd)

def proc_text(path, limit, encoding):
    # procfs reports zero st_size for these live pseudo-files.
    with open(path, 'rb') as stream:
        data = stream.read(limit + 1)
    if len(data) > limit:
        raise ValueError('proc observation exceeds bound')
    return data.decode(encoding, 'strict')

def source_mount(setup):
    raw = proc_text('/proc/self/mountinfo', 4 * 1024 * 1024, 'utf-8')
    matches = []
    for line in raw.splitlines():
        left, sep, right = line.partition(' - ')
        f, r = left.split(), right.split()
        if not sep or len(f) < 6 or len(r) < 3:
            raise ValueError('mountinfo framing')
        if f[4].startswith(str(SOURCE) + '/'):
            raise ValueError('unexpected source submount')
        if f[4] == str(SOURCE):
            matches.append((f, r))
    if len(matches) != 1:
        raise ValueError('source mount identity')
    f, r = matches[0]; expected = setup['mount']; options = f[5].split(',')
    actual = {'id': f[0], 'parent': f[1], 'device': f[2], 'root': f[3],
              'target': f[4], 'filesystem': r[0], 'mount_source': r[1]}
    if any(actual[key] != expected.get(key) for key in actual) or not {'ro', 'nodev', 'nosuid'} <= set(options) or 'rw' in options:
        raise ValueError('FA1 source mount changed or is writable')
    info = os.stat(SOURCE, follow_symlinks=False)
    if not stat.S_ISDIR(info.st_mode) or (info.st_dev, info.st_ino) != (setup['source_dev'], setup['source_ino']):
        raise ValueError('FA1 source directory identity changed')

def require_no_mount_capability():
    status = proc_text('/proc/self/status', 1048576, 'ascii')
    fields = {}
    for line in status.splitlines():
        key, sep, value = line.partition(':')
        if sep:
            if key in fields:
                raise ValueError('duplicate status field')
            fields[key] = value.strip()
    if os.getuid() != 0 or os.getgid() != 0 or os.geteuid() != 0 or os.getegid() != 0 or fields.get('NoNewPrivs') != '1':
        raise ValueError('extractor identity or no-new-privileges')
    for key in ('CapInh', 'CapPrm', 'CapEff', 'CapBnd', 'CapAmb'):
        raw = fields.get(key, '')
        try:
            value = int(raw, 16)
        except ValueError:
            raise ValueError('extractor capability field') from None
        if not raw or value & (1 << 21):
            raise ValueError('extractor retains CAP_SYS_ADMIN')


def _file_identity(info):
    # Exclude atime: reading an otherwise stable file may legitimately update
    # it. These fields bind the opened object, content extent, and path lookup
    # during one observation; they do not prove continuous custody.
    return (info.st_dev, info.st_ino, info.st_mode, info.st_nlink, info.st_size,
            info.st_uid, info.st_gid, info.st_mtime_ns, info.st_ctime_ns)


def _hash_observed_file(path, observed, expected):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if _file_identity(before) != _file_identity(observed):
            raise ValueError('extracted file changed before open: ' + str(path))
        digest = hashlib.sha256()
        remaining = before.st_size
        while remaining:
            block = os.read(fd, min(1048576, remaining))
            if not block:
                raise ValueError('short extracted file: ' + str(path))
            digest.update(block)
            remaining -= len(block)
        if os.read(fd, 1):
            raise ValueError('extracted file grew while reading: ' + str(path))
        after = os.fstat(fd)
        if (_file_identity(after) != _file_identity(before) or
                _file_identity(path.lstat()) != _file_identity(before)):
            raise ValueError('extracted file changed while reading: ' + str(path))
        if digest.hexdigest() != expected:
            raise ValueError('extracted file digest mismatch: ' + str(path))
    finally:
        os.close(fd)


def compare(root, projection):
    expected = dict(projection)
    # The original checkout was made before OCI extraction. Its parent is the
    # only permitted synthetic directory if the OCI layer does not supply it.
    expected.setdefault('work', {'type': 'directory', 'mode': 0o755})
    seen = set()
    def walk_error(error):
        # os.walk otherwise silently skips unreadable directories.
        raise error
    for directory, dirs, files in os.walk(root, topdown=True, followlinks=False, onerror=walk_error):
        relative = Path(directory).relative_to(root)
        if relative == Path('work'):
            if 'bowfin' not in dirs:
                raise ValueError('frozen source checkout missing')
            dirs.remove('bowfin')
        for name in dirs + files:
            path = Path(directory) / name
            rel = path.relative_to(root).as_posix()
            item = expected.get(rel)
            if item is None or rel in seen:
                raise ValueError('unexpected extracted path: ' + rel)
            seen.add(rel)
            info = path.lstat()
            if item['type'] == 'directory':
                if not stat.S_ISDIR(info.st_mode) or stat.S_IMODE(info.st_mode) != item['mode']:
                    raise ValueError('extracted directory mismatch: ' + rel)
            elif item['type'] == 'symlink':
                if (not stat.S_ISLNK(info.st_mode) or os.readlink(path) != item['target'] or
                        _file_identity(path.lstat()) != _file_identity(info)):
                    raise ValueError('extracted symlink mismatch: ' + rel)
            elif item['type'] == 'regular':
                if not stat.S_ISREG(info.st_mode) or stat.S_IMODE(info.st_mode) != item['mode'] or info.st_size != item['size']:
                    raise ValueError('extracted file metadata mismatch: ' + rel)
                _hash_observed_file(path, info, item['sha256'])
            else:
                raise ValueError('unsupported projected file type: ' + rel)
    if seen != set(expected):
        raise ValueError('extracted OCI path missing')
    return len(seen)
