#!/usr/bin/env python3
"""Fetch only fixed N1-TL1 material from predeclared official locations.

The source-bound location table has no material authority. Every received
archive must independently match the selected size and SHA-256. This is not
the independent filesystem-projection gate.
"""
import csv
import hashlib
import importlib.util
import io
import os
from pathlib import Path
import re
import sys
import urllib.parse
import urllib.request

HERE = Path(__file__).resolve().parent
DEST = Path('/work/n1/tmp/materials')
SNAPSHOT = 'https://snapshot.ubuntu.com/ubuntu/20261108T000000Z/'
RUST = 'https://static.rust-lang.org/dist/2024-07-25/'
RUST_HASHES = {
    'channel-rust-1.80.0.toml': 'e9e37f18ace35528c48463bd16158e6e4445684d497febaa3127509dbf25701e',
    'rustc-1.80.0-x86_64-unknown-linux-gnu.tar.xz': 'ef1692e3d67236868d32ef26f96f47792b1c3a3f9747bbe05c63742464307c4f',
    'rust-std-1.80.0-x86_64-unknown-linux-gnu.tar.xz': 'c722cba93c9627e04a6a5ecc749cde9dda39f15e4d02fb6ae8d0b27e02e6488a',
    'cargo-1.80.0-x86_64-unknown-linux-gnu.tar.xz': '5602ba863f5276cfaa7ed3a8dd94d187fbd0319a1b4bbb9284e77fb6b7168a41',
}


class SameHostRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        old = urllib.parse.urlsplit(req.full_url)
        new = urllib.parse.urlsplit(newurl)
        if new.scheme != 'https' or new.hostname != old.hostname or new.username or new.password:
            raise ValueError('unexpected redirect')
        return super().redirect_request(req, fp, code, msg, headers, newurl)


OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}), SameHostRedirect())


def read_url(url, limit, host):
    request = urllib.request.Request(url, headers={'User-Agent': 'Bowfin-N1-material-acquisition/1'})
    with OPENER.open(request, timeout=60) as response:
        parsed = urllib.parse.urlsplit(response.geturl())
        if parsed.scheme != 'https' or parsed.hostname != host or parsed.username or parsed.password:
            raise ValueError('unexpected redirect')
        data = response.read(limit + 1)
    if len(data) > limit:
        raise ValueError('response exceeds bound')
    return data


def save_verified(path, data, digest, size=None):
    if (size is not None and len(data) != size) or hashlib.sha256(data).hexdigest() != digest:
        raise ValueError('fixed material identity mismatch: ' + path.name)
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, 'wb') as out:
        out.write(data)
        out.flush()
        os.fsync(out.fileno())


def validate_locations(rows, locations):
    if len(rows) != 55 or len(locations) != len(rows) or [x['archive'] for x in locations] != [x['archive'] for x in rows]:
        raise ValueError('fixed location membership or order mismatch')
    seen = set()
    for row, location in zip(rows, locations):
        path = location['snapshot_path']
        expected_name = re.sub(r'_\d+%3a', '_', row['archive'], flags=re.IGNORECASE)
        if (not re.fullmatch(r'pool/(?:main|universe)/[A-Za-z0-9.+~_/-]+\.deb', path)
                or any(part in ('', '.', '..') for part in path.split('/'))
                or path.rsplit('/', 1)[-1] != expected_name or path in seen):
            raise ValueError('unsafe or mismatched fixed archive location')
        seen.add(path)


def main():
    spec = importlib.util.spec_from_file_location('n1_host_guard', HERE / 'fa1-host-acquisition-guard.py')
    guard = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(guard)
    print('HOST_SOURCE_BEFORE', flush=True)
    guard.check()
    raw = (HERE / 'N1-TL1-archives.tsv').read_bytes()
    if hashlib.sha256(raw).hexdigest() != '248b3e90ebad224ce0d0110aec3d7c3db43624152bb533546ae64f4dac9cd217':
        raise ValueError('archive inventory identity mismatch')
    rows = list(csv.DictReader(io.StringIO(raw.decode('utf-8')), delimiter='\t'))
    if len(rows) != 55 or sum(int(row['bytes']) for row in rows) != 127280630:
        raise ValueError('archive inventory count mismatch')
    locations_raw = (HERE / 'N1-TL1-locations.tsv').read_bytes()
    if hashlib.sha256(locations_raw).hexdigest() != '0d563d42a3d2ff9de5c2480d9707c850124816d121c16291c53afda1299afa1c':
        raise ValueError('fixed location table identity mismatch')
    locations = list(csv.DictReader(io.StringIO(locations_raw.decode('ascii')), delimiter='\t'))
    validate_locations(rows, locations)
    DEST.mkdir(mode=0o700, parents=True, exist_ok=False)
    ubuntu = DEST / 'ubuntu'
    rust = DEST / 'rust'
    ubuntu.mkdir(mode=0o700)
    rust.mkdir(mode=0o700)
    for row, location in zip(rows, locations):
        path = location['snapshot_path']
        size = int(row['bytes'])
        data = read_url(SNAPSHOT + path, size, 'snapshot.ubuntu.com')
        save_verified(ubuntu / row['archive'], data, row['sha256'], size)
        print('verified archive', row['archive'], SNAPSHOT + path,
              size, row['sha256'], flush=True)
    for name, digest in RUST_HASHES.items():
        data = read_url(RUST + name, 350_000_000, 'static.rust-lang.org')
        save_verified(rust / name, data, digest)
        print('verified Rust material', name, RUST + name, len(data), digest, flush=True)
    print('HOST_SOURCE_AFTER', flush=True)
    guard.check()
    print('Material bytes verified; projection and source immutability remain required.', flush=True)


if __name__ == '__main__':
    try:
        main()
    except Exception as exc:
        print('N1 material acquisition failed:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
