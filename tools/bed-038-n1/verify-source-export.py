#!/usr/bin/env python3
"""Authenticate an exported checkout using the externally bound Git manifest.

The manifest is generated from the selected commit only after ancestry and
scope verification. This check admits no Git metadata, extra entries, links,
or changed file bytes. It is a byte observation, not a read-only custody proof.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat

HEX40 = re.compile(r'[0-9a-f]{40}\Z')
HEX64 = re.compile(r'[0-9a-f]{64}\Z')
NAME = re.compile(r'[A-Za-z0-9_./+@-]+\Z')
MAX_MANIFEST = 2 * 1024 * 1024


def read_stable(fd, maximum):
    before = os.fstat(fd)
    if not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or before.st_size > maximum:
        raise ValueError('invalid regular file')
    blocks = []
    remaining = before.st_size
    while remaining:
        block = os.read(fd, min(1048576, remaining))
        if not block:
            raise ValueError('short file')
        blocks.append(block)
        remaining -= len(block)
    after = os.fstat(fd)
    keys = ('st_dev', 'st_ino', 'st_mode', 'st_nlink', 'st_size', 'st_mtime_ns', 'st_ctime_ns')
    if any(getattr(before, key) != getattr(after, key) for key in keys):
        raise ValueError('file changed during read')
    return before, b''.join(blocks)


def hash_stable(fd, size):
    before = os.fstat(fd)
    if (not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or
            before.st_size != size):
        raise ValueError('invalid source file')
    sha = hashlib.sha256()
    blob = hashlib.sha1(b'blob ' + str(size).encode() + b'\0')
    remaining = size
    while remaining:
        block = os.read(fd, min(1048576, remaining))
        if not block:
            raise ValueError('short source file')
        sha.update(block)
        blob.update(block)
        remaining -= len(block)
    after = os.fstat(fd)
    keys = ('st_dev', 'st_ino', 'st_mode', 'st_nlink', 'st_size', 'st_mtime_ns', 'st_ctime_ns')
    if any(getattr(before, key) != getattr(after, key) for key in keys):
        raise ValueError('source changed during read')
    return before, sha.hexdigest(), blob.hexdigest()


def parse_manifest(raw, candidate, tree):
    lines = raw.decode('ascii', 'strict').splitlines(keepends=True)
    if not lines or not all(line.endswith('\n') for line in lines):
        raise ValueError('manifest framing')
    if lines.pop(0) != f'N1-SOURCE-MANIFEST-V1\t{candidate}\t{tree}\n':
        raise ValueError('manifest association')
    entries = {}
    for line in lines:
        fields = line[:-1].split('\t')
        if len(fields) not in (2, 6) or fields[0] not in ('D', 'F'):
            raise ValueError('manifest entry')
        kind, name = fields[:2]
        if (not NAME.fullmatch(name) or name.startswith('/') or
                any(part in ('', '.', '..', '.git') for part in name.split('/')) or name in entries):
            raise ValueError('invalid or duplicate manifest path')
        if kind == 'D':
            if len(fields) != 2:
                raise ValueError('directory framing')
            entries[name] = ('D',)
        else:
            if (len(fields) != 6 or fields[2] not in ('644', '755') or
                    not re.fullmatch(r'(0|[1-9][0-9]*)', fields[3]) or
                    not HEX64.fullmatch(fields[4]) or not HEX40.fullmatch(fields[5])):
                raise ValueError('file framing')
            size = int(fields[3])
            if size > 1024 * 1024 * 1024:
                raise ValueError('source file bound')
            entries[name] = ('F', int(fields[2], 8), size, fields[4], fields[5])
        if len(entries) > 100000:
            raise ValueError('manifest path bound')
    if not any(item[0] == 'F' for item in entries.values()):
        raise ValueError('empty source')
    for name in entries:
        parts = name.split('/')
        for i in range(1, len(parts)):
            if entries.get('/'.join(parts[:i])) != ('D',):
                raise ValueError('missing directory ancestor')
    return entries


def verify_data(source, raw, manifest_sha, candidate, tree):
    if not HEX64.fullmatch(manifest_sha) or not HEX40.fullmatch(candidate) or not HEX40.fullmatch(tree):
        raise ValueError('identity framing')
    if len(raw) > MAX_MANIFEST:
        raise ValueError('manifest exceeds bound')
    if hashlib.sha256(raw).hexdigest() != manifest_sha:
        raise ValueError('manifest digest')
    entries = parse_manifest(raw, candidate, tree)
    root = os.open(source, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC)
    seen = set()
    try:
        def descend(dfd, prefix):
            names = []
            with os.scandir(dfd) as scan:
                for item in scan:
                    names.append(item.name)
                    if len(names) > len(entries):
                        raise ValueError('unexpected source entry count')
            for name in sorted(names):
                if '/' in name or name in ('', '.', '..'):
                    raise ValueError('invalid directory entry')
                path = prefix + '/' + name if prefix else name
                expected = entries.get(path)
                if expected is None or path in seen:
                    raise ValueError('unexpected source entry: ' + path)
                seen.add(path)
                flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC
                if expected[0] == 'D':
                    child = os.open(name, flags | os.O_DIRECTORY, dir_fd=dfd)
                    try:
                        if not stat.S_ISDIR(os.fstat(child).st_mode):
                            raise ValueError('directory type')
                        descend(child, path)
                    finally:
                        os.close(child)
                else:
                    child = os.open(name, flags | os.O_NONBLOCK, dir_fd=dfd)
                    try:
                        info, digest, blob = hash_stable(child, expected[2])
                    finally:
                        os.close(child)
                    if (stat.S_IMODE(info.st_mode) != expected[1] or
                            digest != expected[3] or blob != expected[4]):
                        raise ValueError('source identity mismatch: ' + path)
        descend(root, '')
    finally:
        os.close(root)
    if seen != set(entries):
        raise ValueError('source entries missing')
    return {'status': 'PASS', 'candidate': candidate, 'candidate_tree': tree,
            'manifest_sha256': manifest_sha, 'tracked_files': sum(e[0] == 'F' for e in entries.values()),
            'readonly_proven': False}


def verify(source, manifest, manifest_sha, candidate, tree):
    mfd = os.open(manifest, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        _, raw = read_stable(mfd, MAX_MANIFEST)
    finally:
        os.close(mfd)
    return verify_data(source, raw, manifest_sha, candidate, tree)


def main():
    p = argparse.ArgumentParser()
    p.add_argument('source', type=Path)
    p.add_argument('manifest', type=Path)
    p.add_argument('manifest_sha')
    p.add_argument('candidate')
    p.add_argument('tree')
    a = p.parse_args()
    if not a.source.is_absolute() or not a.manifest.is_absolute():
        raise ValueError('paths must be absolute')
    print(json.dumps(verify(a.source, a.manifest, a.manifest_sha, a.candidate, a.tree),
                     sort_keys=True, separators=(',', ':')))


if __name__ == '__main__':
    main()
