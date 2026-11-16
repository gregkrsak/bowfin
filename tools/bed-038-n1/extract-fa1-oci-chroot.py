#!/usr/bin/env python3
"""Actions-only same-checkout OCI bootstrap; always reports INCOMPLETE.

The host Python orchestrator preloads/authenticates the fixed layer, drops into
one already-prepared root using chroot, changes to its actual /work/bowfin, and
only then applies the layer. This is not selected-toolchain or cohort custody
proof. Do not run locally.
"""
import bz2
import base64
import gzip
import hashlib
import importlib.util
import io
import json
import lzma
import os
from pathlib import Path
import stat
import sys
import tarfile
import time
import zlib

HOST_ROOT = '/work/n1/runtime-root'
HOST_SOURCE = HOST_ROOT + '/work/bowfin'
LAYER = '/work/n1/tmp/oci-parent/layer.tar.gz'
EVIDENCE = '/work/n1/orchestration/evidence'
HERE = Path(__file__).resolve().parent


def module(name, filename):
    spec = importlib.util.spec_from_file_location(name, HERE / filename)
    value = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(value)
    return value


OCI = module('n1_oci_chroot_projection', 'project-oci-layer.py')
SOURCE = module('n1_fa1_source_export', 'verify-source-export.py')
HELPERS = module('n1_fa1_oci_helpers', 'fa1-oci-helpers.py')
PLAN = module('n1_fa1_command_plan', 'n1-command-plan.py')
STATE = {'status': 'INCOMPLETE', 'stage': 'initialization', 'argv': sys.argv}


def stable_file(path, maximum):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        info, data = SOURCE.read_stable(fd, maximum)
        return data
    finally:
        os.close(fd)


def file_identity(path):
    fd = os.open(path, os.O_RDONLY | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if not stat.S_ISREG(before.st_mode) or before.st_size > 128 * 1024 * 1024:
            raise ValueError('host orchestration code identity')
        sha = hashlib.sha256()
        while True:
            block = os.read(fd, 1048576)
            if not block:
                break
            sha.update(block)
        after = os.fstat(fd)
        keys = ('st_dev', 'st_ino', 'st_size', 'st_mtime_ns', 'st_ctime_ns')
        if any(getattr(before, k) != getattr(after, k) for k in keys):
            raise ValueError('host orchestration code changed')
        return {'path': path, 'size': before.st_size, 'sha256': sha.hexdigest()}
    finally:
        os.close(fd)


def host_code():
    # Both source and existing bytecode are retained: -B prevents writes but
    # does not prove an existing pyc was not read. This is a host observation,
    # not a claim that these files are selected N1 target material.
    paths = {os.path.realpath('/proc/self/exe')}
    for item in list(sys.modules.values()):
        for attr in ('__file__', '__cached__'):
            path = getattr(item, attr, None)
            if isinstance(path, str) and os.path.isabs(path) and os.path.isfile(path):
                paths.add(os.path.realpath(path))
    if len(paths) > 4096:
        raise ValueError('host Python code path count')
    return [file_identity(path) for path in sorted(paths)]


def mapped_code():
    with open('/proc/self/maps', 'rb') as stream:
        raw = stream.read(4 * 1024 * 1024 + 1)
    if len(raw) > 4 * 1024 * 1024:
        raise ValueError('host bootstrap mappings exceed bound')
    paths = set()
    for line in raw.decode('utf-8', 'strict').splitlines():
        fields = line.split(maxsplit=5)
        if len(fields) < 5 or len(fields[1]) != 4:
            raise ValueError('host bootstrap mapping format')
        if fields[1][2] != 'x':
            continue
        name = fields[5] if len(fields) == 6 else ''
        if name in ('[vdso]', '[vsyscall]'):
            continue
        if not name.startswith('/') or name.endswith(' (deleted)'):
            raise ValueError('unaccounted executable host mapping')
        paths.add(os.path.realpath(name))
    if len(paths) > 4096:
        raise ValueError('host bootstrap mapping count')
    return {'maps_b64': base64.b64encode(raw).decode('ascii'),
            'files': [file_identity(path) for path in sorted(paths)]}


def check_environment():
    if dict(os.environ) != PLAN.ENV:
        raise ValueError('host bootstrap environment')
    if os.getuid() != 0 or os.getgid() != 0 or os.geteuid() != 0 or os.getegid() != 0:
        raise ValueError('host bootstrap uid/gid')
    previous = os.umask(0o022)
    os.umask(previous)
    if previous != 0o022:
        raise ValueError('host bootstrap umask')
    HELPERS.require_no_mount_capability()


def read_layer():
    for directory in ('/work/n1/tmp', '/work/n1/tmp/oci-parent'):
        info = os.stat(directory, follow_symlinks=False)
        if (not stat.S_ISDIR(info.st_mode) or info.st_uid != 0 or info.st_gid != 0 or
                stat.S_IMODE(info.st_mode) != 0o700):
            raise ValueError('OCI layer custody directory')
    fd, before = OCI.archive.checked_layer(Path(LAYER))
    try:
        if before.st_uid != 0 or before.st_gid != 0 or stat.S_IMODE(before.st_mode) != 0o600:
            raise ValueError('OCI layer ownership or mode')
        data = bytearray()
        while True:
            chunk = os.read(fd, 1048576)
            if not chunk:
                break
            data.extend(chunk)
            if len(data) > OCI.archive.LAYER_SIZE:
                raise ValueError('OCI layer exceeds fixed size')
        OCI.archive.recheck_layer(fd, before)
    finally:
        os.close(fd)
    if len(data) != OCI.archive.LAYER_SIZE or hashlib.sha256(data).hexdigest() != OCI.archive.LAYER_SHA:
        raise ValueError('OCI layer memory identity')
    return bytes(data)


def projection_from_bytes(data):
    projection, owners = {}, {}
    with tarfile.open(fileobj=io.BytesIO(data), mode='r:gz', errorlevel=2) as tar:
        OCI.archive.add_tar(tar, projection, 'oci-layer', owners)
    OCI.check_projection(projection)
    # These are reserved external output locations. The layer cannot overwrite
    # bootstrap evidence or introduce an output-root symlink.
    for name in projection:
        if name == 'work/n1' or name.startswith('work/n1/') or name == 'work/target' or name.startswith('work/target/'):
            raise ValueError('OCI layer targets reserved output root')
    return projection


def retain_projection(projection):
    payload = (json.dumps({'schema': 'n1-selected-oci-layer-projection-v1',
                           'layer_sha256': OCI.archive.LAYER_SHA, 'paths': projection},
                          sort_keys=True, separators=(',', ':')) + '\n').encode('utf-8')
    if len(payload) > 256 * 1024 * 1024:
        raise ValueError('OCI projection evidence exceeds bound')
    path = EVIDENCE + '/fa1-oci-projection.json'
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC, 0o644)
    with os.fdopen(fd, 'wb') as stream:
        stream.write(payload)
        stream.flush()
        os.fsync(stream.fileno())
    return {'size': len(payload), 'sha256': hashlib.sha256(payload).hexdigest(), 'path': path}


def check_mount_fd(fd, setup):
    os.lseek(fd, 0, os.SEEK_SET)
    data = bytearray()
    while True:
        block = os.read(fd, 65536)
        if not block:
            break
        data.extend(block)
        if len(data) > 4 * 1024 * 1024:
            raise ValueError('bootstrap mountinfo bound')
    matches = []
    for line in data.decode('utf-8', 'strict').splitlines():
        left, sep, right = line.partition(' - ')
        f, r = left.split(), right.split()
        if not sep or len(f) < 6 or len(r) < 3:
            raise ValueError('bootstrap mountinfo framing')
        if f[4] in (HOST_SOURCE, '/work/bowfin'):
            matches.append((f, r))
        if f[4].startswith(HOST_SOURCE + '/') or f[4].startswith('/work/bowfin/'):
            raise ValueError('bootstrap source submount')
    if len(matches) != 1:
        raise ValueError('bootstrap source mount target')
    f, r = matches[0]
    expected = setup['mount']
    if (f[0] != expected['id'] or f[2] != expected['device'] or f[3] != expected['root'] or
            r[0] != expected['filesystem'] or r[1] != expected['mount_source'] or
            not {'ro', 'nodev', 'nosuid'} <= set(f[5].split(',')) or 'rw' in f[5].split(',')):
        raise ValueError('bootstrap mount identity or read-only state changed')
    return bytes(data)


def check_status_fd(fd):
    os.lseek(fd, 0, os.SEEK_SET)
    raw = os.read(fd, 1048577)
    if len(raw) > 1048576:
        raise ValueError('bootstrap status bound')
    fields = {}
    for line in raw.decode('ascii', 'strict').splitlines():
        key, sep, value = line.partition(':')
        if sep:
            if key in fields:
                raise ValueError('duplicate bootstrap status')
            fields[key] = value.strip()
    if fields.get('NoNewPrivs') != '1' or any(fields.get(key, '').split() != ['0'] * 4 for key in ('Uid', 'Gid')):
        raise ValueError('bootstrap identity or no-new-privileges')
    for key in ('CapInh', 'CapPrm', 'CapEff', 'CapBnd', 'CapAmb'):
        if int(fields.get(key, '-1'), 16) & (1 << 21):
            raise ValueError('bootstrap has mount capability')
    return raw


def main():
    expected_argv = ['/usr/bin/python3', '-I', '-B', '-S',
                     HOST_SOURCE + '/tools/bed-038-n1/extract-fa1-oci-chroot.py']
    if len(sys.argv) != 1 or sys.orig_argv != expected_argv or not hasattr(tarfile, 'fully_trusted_filter'):
        raise ValueError('bootstrap arguments or tarfile support')
    check_environment()
    STATE['stage'] = 'checkout-and-layer-authentication'
    setup = json.loads(stable_file(EVIDENCE + '/fa1-checkout-mount.json', 65536), object_pairs_hook=HELPERS.unique)
    if setup.get('status') != 'CHECKOUT_SETUP_ONLY':
        raise ValueError('FA1 checkout setup')
    manifest = stable_file(EVIDENCE + '/source-manifest.tsv', SOURCE.MAX_MANIFEST)
    SOURCE.verify_data(Path(HOST_SOURCE), manifest, setup['manifest_sha256'], setup['candidate'], setup['candidate_tree'])
    HELPERS.source_mount(setup)
    data = read_layer()
    projection = projection_from_bytes(data)
    projection_record = retain_projection(projection)
    code = host_code()
    mappings = mapped_code()
    STATE.update({'candidate': setup['candidate'], 'candidate_tree': setup['candidate_tree'],
                  'manifest_sha256': setup['manifest_sha256'], 'layer_sha256': OCI.archive.LAYER_SHA,
                  'host_python_code': code, 'host_executable_mappings': mappings, 'environment': PLAN.ENV,
                  'oci_projection': projection_record,
                  'interpreter_argv': sys.orig_argv,
                  'stage': 'chroot-transition'})
    # Open only read-only proc observation descriptors before chroot. Their
    # identities are observed again after the transition in the same process.
    status_fd = os.open('/proc/self/status', os.O_RDONLY | os.O_CLOEXEC)
    mount_fd = os.open('/proc/self/mountinfo', os.O_RDONLY | os.O_CLOEXEC)
    started = time.time_ns()
    try:
        os.chroot(HOST_ROOT)
        os.chdir('/work/bowfin')
        if os.getcwd() != '/work/bowfin':
            raise ValueError('bootstrap working directory')
        info = os.stat('/work/bowfin', follow_symlinks=False)
        if (info.st_dev, info.st_ino) != (setup['source_dev'], setup['source_ino']):
            raise ValueError('bootstrap checkout identity')
        if not os.statvfs('/work/bowfin').f_flag & os.ST_RDONLY:
            raise ValueError('bootstrap checkout mount is writable')
        mounts_before = check_mount_fd(mount_fd, setup)
        status_before = check_status_fd(status_fd)
        STATE.update({'cwd': os.getcwd(), 'source_dev': info.st_dev, 'source_ino': info.st_ino,
                      'status_before_b64': base64.b64encode(status_before).decode('ascii'),
                      'mountinfo_before_b64': base64.b64encode(mounts_before).decode('ascii'),
                      'stage': 'layer-extraction'})
        SOURCE.verify_data(Path('/work/bowfin'), manifest, setup['manifest_sha256'], setup['candidate'], setup['candidate_tree'])
        with tarfile.open(fileobj=io.BytesIO(data), mode='r:gz', errorlevel=2) as tar:
            tar.extractall(path='/', numeric_owner=True, filter=tarfile.fully_trusted_filter)
        if not os.statvfs('/work/bowfin').f_flag & os.ST_RDONLY:
            raise ValueError('bootstrap source became writable')
        mounts_after = check_mount_fd(mount_fd, setup)
        status_after = check_status_fd(status_fd)
        STATE.update({'status_after_b64': base64.b64encode(status_after).decode('ascii'),
                      'mountinfo_after_b64': base64.b64encode(mounts_after).decode('ascii'),
                      'stage': 'extracted-root-comparison'})
        after = os.stat('/work/bowfin', follow_symlinks=False)
        if (after.st_dev, after.st_ino) != (info.st_dev, info.st_ino):
            raise ValueError('bootstrap source changed')
        SOURCE.verify_data(Path('/work/bowfin'), manifest, setup['manifest_sha256'], setup['candidate'], setup['candidate_tree'])
        count = HELPERS.compare(Path('/'), projection)
        STATE.update({'partial_checks': 'CHROOT_OCI_ROOT_CHECKS_ONLY', 'stage': 'completed-partial',
                      'uid': os.geteuid(), 'gid': os.getegid(), 'projected_paths': count,
                      'started_unix_ns': started, 'finished_unix_ns': time.time_ns(),
                      'remaining': 'host orchestration closure, runtime mount association, Debian/Rust projection and continuous cohort custody'})
        print(json.dumps(STATE, sort_keys=True, separators=(',', ':')))
    finally:
        os.close(status_fd)
        os.close(mount_fd)
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, TypeError, tarfile.TarError, json.JSONDecodeError) as exc:
        STATE['failure'] = {'kind': type(exc).__name__, 'message': str(exc)[:512]}
        print(json.dumps(STATE, sort_keys=True, separators=(',', ':')))
        print('FA1 chroot OCI bootstrap incomplete:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
