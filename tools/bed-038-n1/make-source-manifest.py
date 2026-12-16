#!/usr/bin/env python3
"""Create a candidate-bound source manifest for the in-container check.

This supplements, but does not replace, verify-source.py or live read-only
custody. The output is data, never an authorization to run native code.
"""
import argparse
import hashlib
import os
from pathlib import Path
import re
import stat
import subprocess

HEX = re.compile(r'[0-9a-f]{40}\Z')
PATH = re.compile(r'[A-Za-z0-9_./+@-]+\Z')


def build(source, candidate, tree):
    if not HEX.fullmatch(candidate) or not HEX.fullmatch(tree):
        raise ValueError('candidate identity')
    environment = {'PATH': '/usr/bin:/bin', 'LC_ALL': 'C', 'TZ': 'UTC',
                   'GIT_CONFIG_NOSYSTEM': '1', 'GIT_CONFIG_GLOBAL': '/dev/null',
                   'GIT_TERMINAL_PROMPT': '0', 'GIT_OPTIONAL_LOCKS': '0',
                   # A replacement for the tree object can change ls-tree
                   # without changing the reported candidate^{tree} identity.
                   'GIT_NO_REPLACE_OBJECTS': '1'}
    prefix = ['/usr/bin/git', '-c', 'safe.directory=' + str(source),
              '-c', 'core.fsmonitor=false', '-C', str(source)]
    object_type = subprocess.run(prefix + ['cat-file', '-t', candidate],
                                 check=True, stdout=subprocess.PIPE,
                                 stderr=subprocess.PIPE, env=environment).stdout
    if object_type != b'commit\n':
        raise ValueError('candidate object is not a commit')
    selected_tree = subprocess.run(prefix + ['rev-parse', candidate + '^{tree}'],
                                   check=True, stdout=subprocess.PIPE,
                                   stderr=subprocess.PIPE, env=environment).stdout.decode('ascii').strip()
    if selected_tree != tree:
        raise ValueError('candidate tree mismatch')
    command = prefix + ['ls-tree', '-r', '-z', '--full-tree', candidate]
    raw = subprocess.run(command, check=True, stdout=subprocess.PIPE,
                         stderr=subprocess.PIPE, env=environment).stdout
    files, directories = [], set()
    for record in raw.split(b'\0'):
        if not record:
            continue
        meta, path_bytes = record.split(b'\t', 1)
        mode, kind, oid = meta.decode('ascii').split(' ')
        path = path_bytes.decode('ascii')
        if (kind != 'blob' or mode not in ('100644', '100755') or
                not PATH.fullmatch(path) or any(p in ('', '.', '..') for p in path.split('/')) or
                path == '.git' or path.startswith('.git/')):
            raise ValueError('unsupported source path or git mode')
        fd = os.open(source / path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
        try:
            before = os.fstat(fd)
            expected_mode = 0o755 if mode == '100755' else 0o644
            if (not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or
                    stat.S_IMODE(before.st_mode) != expected_mode):
                raise ValueError('source file type, link count or mode')
            git_hash = hashlib.sha1(b'blob ' + str(before.st_size).encode() + b'\0')
            sha = hashlib.sha256()
            size = 0
            while True:
                data = os.read(fd, 1024 * 1024)
                if not data:
                    break
                sha.update(data); git_hash.update(data); size += len(data)
            after = os.fstat(fd)
            if ((before.st_dev, before.st_ino, before.st_size, before.st_mode,
                 before.st_mtime_ns, before.st_ctime_ns) !=
                (after.st_dev, after.st_ino, after.st_size, after.st_mode,
                 after.st_mtime_ns, after.st_ctime_ns) or size != before.st_size or
                    git_hash.hexdigest() != oid):
                raise ValueError('source file changed or mismatches candidate blob')
        finally:
            os.close(fd)
        files.append(('F', path, format(expected_mode, '03o'), str(size), sha.hexdigest(), oid))
        parent = Path(path).parent
        while str(parent) != '.':
            directories.add(parent.as_posix())
            parent = parent.parent
    if not files:
        raise ValueError('empty source tree')
    lines = [('N1-SOURCE-MANIFEST-V1', candidate, tree)]
    lines.extend(('D', item) for item in sorted(directories, key=str.encode))
    lines.extend(sorted(files, key=lambda row: row[1].encode()))
    data = ''.join('\t'.join(row) + '\n' for row in lines).encode('ascii')
    if len(data) > 2 * 1024 * 1024:
        raise ValueError('source manifest exceeds bound')
    return data


def valid_output_path(output):
    evidence = Path('/work/n1/orchestration/evidence')
    return (output.is_absolute() and output.parent == evidence and
            re.fullmatch(r'[A-Za-z0-9_+@.-]+', output.name) is not None and
            output.name not in ('.', '..'))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('source', type=Path)
    parser.add_argument('candidate')
    parser.add_argument('tree')
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    evidence = Path('/work/n1/orchestration/evidence')
    if not args.source.is_absolute() or not valid_output_path(args.output):
        raise ValueError('source or output path')
    data = build(args.source, args.candidate, args.tree)
    # Resolve every ancestor by directory descriptor without following links.
    # The final evidence directory is controlled by this runner identity.
    dfd = os.open('/', os.O_RDONLY | os.O_DIRECTORY | os.O_CLOEXEC)
    try:
        for component in evidence.parts[1:]:
            child = os.open(component, os.O_RDONLY | os.O_DIRECTORY |
                            os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=dfd)
            os.close(dfd)
            dfd = child
            info = os.fstat(dfd)
            if not stat.S_ISDIR(info.st_mode) or info.st_mode & 0o022:
                raise ValueError('unsafe evidence ancestor')
        if os.fstat(dfd).st_uid != os.geteuid():
            raise ValueError('evidence directory ownership')
        fd = os.open(args.output.name, os.O_WRONLY | os.O_CREAT | os.O_EXCL |
                     os.O_NOFOLLOW | os.O_CLOEXEC, 0o600, dir_fd=dfd)
        with os.fdopen(fd, 'wb') as stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        os.fsync(dfd)
    finally:
        os.close(dfd)
    print('SOURCE_MANIFEST_ONLY', len(data), hashlib.sha256(data).hexdigest())


if __name__ == '__main__':
    main()
