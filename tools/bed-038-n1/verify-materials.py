#!/usr/bin/env python3
"""Validate the frozen N1-TL1 material inventory; does not execute any input."""
import argparse
import csv
import hashlib
import json
import os
from pathlib import Path
import re
import stat

NORMATIVE_SHA256 = '4a731aca7e4fedf44c15ab8c650eb721c48471c0812bf5ce3aa578e24b182368'
NORMATIVE_BYTES = 13061
EXPECTED_ROWS = 55
EXPECTED_BYTES = 127280630
ROW = re.compile(r'^\| `([^`]+)` \| `([^`]+)` \| `([^`]+)` \| ([0-9]+) \| `([0-9a-f]{64})` \| `([^`]+)` \|$', re.MULTILINE)
OTHER = {
    'channel-rust-1.80.0.toml': 'e9e37f18ace35528c48463bd16158e6e4445684d497febaa3127509dbf25701e',
    'rustc-1.80.0-x86_64-unknown-linux-gnu.tar.xz': 'ef1692e3d67236868d32ef26f96f47792b1c3a3f9747bbe05c63742464307c4f',
    'rust-std-1.80.0-x86_64-unknown-linux-gnu.tar.xz': 'c722cba93c9627e04a6a5ecc749cde9dda39f15e4d02fb6ae8d0b27e02e6488a',
    'cargo-1.80.0-x86_64-unknown-linux-gnu.tar.xz': '5602ba863f5276cfaa7ed3a8dd94d187fbd0319a1b4bbb9284e77fb6b7168a41',
}

def fail(msg):
    raise ValueError(msg)

def safe_hash_at(directory, name):
    if not name or name in ('.', '..') or '/' in name or '\\' in name or '\x00' in name:
        fail('unsafe filename')
    fd = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=directory)
    try:
        before = os.fstat(fd)
        if not stat.S_ISREG(before.st_mode) or before.st_nlink != 1:
            fail('material is not regular')
        digest = hashlib.sha256(); size = 0
        while True:
            block = os.read(fd, 1024 * 1024)
            if not block:
                break
            size += len(block); digest.update(block)
        after = os.fstat(fd)
        if ((before.st_dev, before.st_ino, before.st_mode, before.st_size, before.st_mtime_ns, before.st_ctime_ns) !=
            (after.st_dev, after.st_ino, after.st_mode, after.st_size, after.st_mtime_ns, after.st_ctime_ns) or size != after.st_size):
            fail('material changed during read')
        return size, digest.hexdigest()
    finally:
        os.close(fd)

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('material_manifest', type=Path)
    parser.add_argument('archives', type=Path)
    parser.add_argument('rust', type=Path)
    args = parser.parse_args()
    mfd = os.open(args.material_manifest, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(mfd)
        if not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or before.st_size != NORMATIVE_BYTES:
            fail('normative material manifest framing')
        manifest = os.read(mfd, NORMATIVE_BYTES + 1)
        after = os.fstat(mfd)
        if ((before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns, before.st_ctime_ns) !=
                (after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns, after.st_ctime_ns)):
            fail('normative material manifest changed')
    finally:
        os.close(mfd)
    if len(manifest) != NORMATIVE_BYTES or hashlib.sha256(manifest).hexdigest() != NORMATIVE_SHA256:
        fail('normative material manifest identity')
    text = manifest.decode('utf-8', 'strict')
    try:
        table = text.split('## 2. Complete Ubuntu archive addition\n', 1)[1].split('## 3.', 1)[0]
    except IndexError:
        fail('missing archive table')
    rows = ROW.findall(table)
    if len(rows) != EXPECTED_ROWS or sum(int(r[3]) for r in rows) != EXPECTED_BYTES:
        fail('archive count or aggregate mismatch')
    expected = {row[5]: (int(row[3]), row[4]) for row in rows}
    if len(expected) != EXPECTED_ROWS:
        fail('duplicate archive name')
    records = []
    for directory, selected in ((args.archives, expected), (args.rust, OTHER)):
        dfd = os.open(directory, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC)
        try:
            if set(os.listdir(dfd)) != set(selected):
                fail('material directory membership mismatch')
            for name in sorted(selected, key=lambda value: value.encode('ascii')):
                size, digest = safe_hash_at(dfd, name)
                expected_value = selected[name]
                expected_size, expected_digest = expected_value if isinstance(expected_value, tuple) else (None, expected_value)
                if digest != expected_digest or (expected_size is not None and size != expected_size):
                    fail('material mismatch: ' + name)
                records.append({'name': name, 'size': size, 'sha256': digest})
        finally:
            os.close(dfd)
    print(json.dumps({'schema': 'N1-TL1-material-verification-v1', 'status': 'PASS',
                      'normative_manifest': NORMATIVE_SHA256, 'records': records},
                     sort_keys=True, separators=(',', ':')))

if __name__ == '__main__':
    main()
