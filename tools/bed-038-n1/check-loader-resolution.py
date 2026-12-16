#!/usr/bin/env python3
"""Future host-side loader --list observation for the pinned N1-TL1 root.

This is NOT a native-entry authorization. It executes a loader if called and
therefore must only run in the authorized Actions environment after preceding
gates. It always returns incomplete until executable closure and all other N1
gates are implemented. It is not run during source preparation.
"""
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import resource
import runpy
import stat
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
LOADER = 'usr/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2'
LOADER_SHA = 'c20a2dc8917c755f02b94049356320fe1f62ac7d9f8994731f807d9df39302da'
MAP = re.compile(r'^\s*([A-Za-z0-9._+\-]+)\s+=>\s+(/[^\s]+)\s+\(0x[0-9a-fA-F]+\)\s*$')
DIRECT = re.compile(r'^\s*(/[^\s]+)\s+\(0x[0-9a-fA-F]+\)\s*$')
VDSO = re.compile(r'^\s*(linux-vdso\.so\.1)\s+\(0x[0-9a-fA-F]+\)\s*$')


def limit_output():
    resource.setrlimit(resource.RLIMIT_FSIZE, (1048576, 1048576))
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))


def main():
    if len(sys.argv) != 5:
        raise ValueError('expected root, archive projection, Rust projection and absolute host chroot executable')
    root, archive_json, rust_json, chroot = map(Path, sys.argv[1:])
    if os.geteuid() != 0 or not root.is_absolute() or root.is_symlink() or not root.is_dir():
        raise ValueError('root identity or privilege')
    if not chroot.is_absolute() or chroot.is_symlink() or not chroot.is_file():
        raise ValueError('host chroot identity')
    chroot_info = chroot.stat()
    if not stat.S_ISREG(chroot_info.st_mode):
        raise ValueError('host chroot is not regular')
    chroot_hash = hashlib.sha256(chroot.read_bytes()).hexdigest()
    archive = json.loads(archive_json.read_text())
    rust = json.loads(rust_json.read_text())
    if archive.get('schema') != 'n1-parent-deb-projection-v1' or rust.get('schema') != 'n1-rust-payload-projection-v1':
        raise ValueError('projection schema')
    projection = dict(archive['paths'])
    for name, item in rust['paths'].items():
        name = 'opt/n1-rust/' + name
        if name in projection:
            raise ValueError('projection collision')
        projection[name] = item
    helpers = runpy.run_path(str(HERE / 'project-elf-dependencies.py'))
    read = helpers['read_projected']
    resolve = helpers['resolve']
    loader_path, loader_bytes = read(root, LOADER, projection)
    if hashlib.sha256(loader_bytes).hexdigest() != LOADER_SHA:
        raise ValueError('frozen loader mismatch')
    cache_name = 'etc/ld.so.cache'
    cache = None
    if cache_name in projection:
        cache_path, cache_data = read(root, cache_name, projection)
        cache = {'path': cache_path, 'size': len(cache_data), 'sha256': hashlib.sha256(cache_data).hexdigest()}
    elif (root / cache_name).exists() or (root / cache_name).is_symlink():
        raise ValueError('unprojected loader cache')
    preload_name = 'etc/ld.so.preload'
    if preload_name in projection or (root / preload_name).exists() or (root / preload_name).is_symlink():
        raise ValueError('loader preload exists')
    results = []
    for seed in helpers['SEEDS']:
        seed_path, seed_data = read(root, seed, projection)
        argv = [str(chroot), str(root), '/' + LOADER, '--list', '/' + seed]
        with tempfile.TemporaryFile() as stdout, tempfile.TemporaryFile() as stderr:
            try:
                process = subprocess.run(argv, cwd='/', env={'LC_ALL': 'C', 'LANG': 'C', 'TZ': 'UTC', 'PATH': '/usr/bin:/bin'},
                                         stdout=stdout, stderr=stderr, timeout=20, check=False, preexec_fn=limit_output)
            except subprocess.TimeoutExpired:
                raise ValueError('loader observation timed out')
            stdout.seek(0); stderr.seek(0)
            out, err = stdout.read(1048577), stderr.read(1048577)
        if process.returncode or len(out) > 1048576 or len(err) > 1048576 or err:
            raise ValueError('loader observation failed or exceeded limits')
        providers, vdso = {}, False
        for line in out.decode('ascii').splitlines():
            mapped, direct, virtual = MAP.fullmatch(line), DIRECT.fullmatch(line), VDSO.fullmatch(line)
            if mapped:
                soname, path = mapped.groups()
                if soname in providers:
                    raise ValueError('duplicate loader provider')
                real, data = read(root, path.lstrip('/'), projection)
                providers[soname] = {'path': path, 'projected_path': real, 'sha256': hashlib.sha256(data).hexdigest()}
            elif direct:
                real, data = read(root, direct.group(1).lstrip('/'), projection)
                if hashlib.sha256(data).hexdigest() != LOADER_SHA:
                    raise ValueError('unexpected direct loader')
            elif virtual and not vdso:
                vdso = True
            else:
                raise ValueError('unrecognized or duplicate loader output')
        results.append({'seed': seed, 'canonical_seed': seed_path, 'seed_sha256': hashlib.sha256(seed_data).hexdigest(),
                        'argv': argv, 'providers': providers, 'vdso_seen': vdso,
                        'stdout_b64': base64.b64encode(out).decode('ascii'),
                        'stderr_b64': base64.b64encode(err).decode('ascii'),
                        'stdout_sha256': hashlib.sha256(out).hexdigest(), 'stderr_sha256': hashlib.sha256(err).hexdigest()})
    print(json.dumps({'schema': 'n1-loader-observation-v1', 'status': 'INCOMPLETE',
                      'reason': 'installer log, immutable source, complete projection, final executable and native-entry gates remain required',
                      'host_chroot': {'path': str(chroot), 'sha256': chroot_hash},
                      'loader': {'path': loader_path, 'sha256': LOADER_SHA}, 'cache': cache,
                      'records': results}, sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except Exception as exc:
        print('loader resolution observation incomplete:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
