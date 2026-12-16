#!/usr/bin/env python3
"""Project authenticated OCI and deb payloads using the selected base tool.

This is an archive-content projection, not the required complete N1 projection:
Rust installer outputs, recursively resolved dependencies and a comparison with
an immutable provisioned root, runtime provenance and settlement remain mandatory.
If invoked, this Actions-only helper runs dpkg-deb inside a configured selected
base container. It always exits nonzero and cannot authorize build or entry.
"""
import csv
import base64
import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath
import re
import resource
import signal
import stat
import subprocess
import sys
import tarfile
import tempfile
import time

LAYER_SIZE = 29767612
LAYER_SHA = '7a48b8f0e5c73d0cc2a85b008978396aa19d253dc1b96fdb0b769ee6dcbeca4a'
TABLE_SHA = '248b3e90ebad224ce0d0110aec3d7c3db43624152bb533546ae64f4dac9cd217'
EXPECTED = {
    'usr/lib/x86_64-linux-gnu/Scrt1.o': '9438d15c4bac893a0e3aad2c2c86ccbceb59d5872bd07101949f237ee1c92a8b',
    'usr/lib/x86_64-linux-gnu/crti.o': '077ccb6c68db1794da3ee262c4a16a3c6f8e902845dd0829110ad4b7065e5aa3',
    'usr/lib/x86_64-linux-gnu/crtn.o': 'a2266079f95b84ccc2162ebbf279bcd78858a748aa1882e0bdb912316c76a58f',
    'usr/lib/x86_64-linux-gnu/libc.so': 'fe2a4ce2930fc6b3966aa987fae808375446c8d3823b8c21792e991aad9c75df',
    'usr/lib/gcc/x86_64-linux-gnu/14/crtbeginS.o': 'c6df2dc23605d640c4f144247cee010a1f9f333d9d86bcd2682dc94247ae107b',
    'usr/lib/gcc/x86_64-linux-gnu/14/crtendS.o': '055b5475bdbd115d14cff2f232414e8f36f2be88db5c5a37b3f0e1ca258a4793',
    'usr/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2': 'c20a2dc8917c755f02b94049356320fe1f62ac7d9f8994731f807d9df39302da',
}
DOCKER = '/work/bowfin/tools/bed-038-n1/docker-local.sh'
HOST_ENV = {'PATH': '/usr/bin:/bin', 'LC_ALL': 'C', 'LANG': 'C', 'TZ': 'UTC'}
CAPTURE_DIR = None
CAPTURE_ORDINAL = 0
EXEC_ENV = (
    'HOME=/work/n1/home', 'PATH=/opt/n1-rust/bin:/usr/bin:/bin',
    'LC_ALL=C', 'LANG=C', 'TZ=UTC', 'SOURCE_DATE_EPOCH=0',
    'CARGO_HOME=/work/n1/cargo-home', 'TMPDIR=/work/n1/tmp',
    'CARGO_NET_OFFLINE=true', 'CARGO_INCREMENTAL=0', 'RUST_BACKTRACE=0',
    'RUSTC=/opt/n1-rust/bin/rustc', 'RUSTDOC=/opt/n1-rust/bin/rustdoc',
    'CC=/usr/bin/gcc-14', 'AR=/usr/bin/x86_64-linux-gnu-ar',
    'CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/usr/bin/gcc-14',
    'RUSTFLAGS=-C linker=/usr/bin/gcc-14 -C target-cpu=x86-64 -C relocation-model=pic '
    '-C code-model=small -C lto=off -C debuginfo=0 -C codegen-units=16 '
    '-C link-arg=-B/usr/bin/ -C link-arg=-Wl,--build-id=none '
    '-C link-arg=-Wl,-z,relro -C link-arg=-Wl,-z,now '
    '-C link-arg=-Wl,-z,nodynamic-undefined-weak',
)


def file_limit():
    resource.setrlimit(resource.RLIMIT_FSIZE, (4 * 1024 * 1024, 4 * 1024 * 1024))
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))


def capture_prefix(kind):
    global CAPTURE_ORDINAL
    if CAPTURE_DIR is None:
        raise ValueError('projection evidence directory not initialized')
    CAPTURE_ORDINAL += 1
    return CAPTURE_DIR / (f'{CAPTURE_ORDINAL:04d}-' + kind)


def retain(path, data):
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC, 0o600)
    with os.fdopen(fd, 'wb') as stream:
        stream.write(data)
        stream.flush()
        os.fsync(stream.fileno())


def docker_capture(argv):
    """Bound the client output; a timed-out exec never proves settlement."""
    prefix = capture_prefix('docker')
    started = time.time_ns()
    code = None
    failure = None
    with tempfile.TemporaryFile(dir='/work/n1/orchestration') as out, tempfile.TemporaryFile(dir='/work/n1/orchestration') as err:
        try:
            proc = subprocess.run([DOCKER, *argv], stdin=subprocess.DEVNULL,
                                  stdout=out, stderr=err, env=HOST_ENV,
                                  timeout=120, check=False, preexec_fn=file_limit)
            code = proc.returncode
        except (OSError, subprocess.TimeoutExpired) as exc:
            failure = type(exc).__name__
        out.seek(0); err.seek(0)
        stdout, stderr = out.read(4 * 1024 * 1024 + 1), err.read(65537)
    retain(str(prefix) + '.stdout', stdout)
    retain(str(prefix) + '.stderr', stderr)
    retain(str(prefix) + '.json', (json.dumps({'argv': [DOCKER, *argv], 'environment': HOST_ENV,
           'started_unix_ns': started, 'finished_unix_ns': time.time_ns(), 'exit_status': code,
           'failure': failure, 'stdout_size': len(stdout), 'stderr_size': len(stderr),
           'stdout_limit_exceeded': len(stdout) > 4 * 1024 * 1024,
           'stderr_limit_exceeded': len(stderr) > 65536,
           'stdout_sha256': hashlib.sha256(stdout).hexdigest(),
           'stderr_sha256': hashlib.sha256(stderr).hexdigest()}, sort_keys=True, separators=(',', ':')) + '\n').encode())
    if failure is not None or code != 0 or len(stdout) > 4 * 1024 * 1024 or stderr:
        raise ValueError('selected-base observation failed or exceeded its bound')
    return stdout


def container_identity(container, image):
    raw = docker_capture(['inspect', container])
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError('duplicate Docker inspection field')
            result[key] = value
        return result
    records = json.loads(raw, object_pairs_hook=unique)
    if not isinstance(records, list) or len(records) != 1:
        raise ValueError('selected-base container inspection')
    item = records[0]; host = item.get('HostConfig', {}); state = item.get('State', {})
    config = item.get('Config', {})
    supervisor = "umask 022; trap 'exit 0' TERM INT; while :; do /bin/sleep 1; done"
    if (item.get('Id') != container or item.get('Image') != image or
            state.get('Running') is not True or not isinstance(state.get('Pid'), int) or
            isinstance(state['Pid'], bool) or state['Pid'] <= 0 or
            not state.get('StartedAt') or host.get('ReadonlyRootfs') is not True or
            host.get('NetworkMode') != 'none' or host.get('Privileged') is not False or host.get('CapAdd') or
            host.get('PidMode') not in ('', 'private') or
            set(host.get('CapDrop') or []) != {'ALL'} or
            (host.get('SecurityOpt') or []) not in (['no-new-privileges'], ['no-new-privileges:true']) or
            config.get('User') != '0:0' or config.get('WorkingDir') != '/work/bowfin' or
            config.get('Cmd') != ['/bin/sh', '-c', supervisor]):
        raise ValueError('selected-base container runtime identity')
    mounts = item.get('Mounts') or []
    if (len(mounts) != 1 or mounts[0].get('Type') != 'bind' or
            mounts[0].get('Source') != '/work/n1/orchestration/selected-inputs/ubuntu' or
            mounts[0].get('Destination') != '/work/n1/materials' or mounts[0].get('RW') is not False):
        raise ValueError('selected-base container mount')
    return {'pid': state['Pid'], 'started_at': state['StartedAt'], 'image': image,
            'inspect_sha256': hashlib.sha256(raw).hexdigest(),
            'inspect_b64': base64.b64encode(raw).decode('ascii')}


def exec_argv(container, executable, *args):
    return ['exec', '--workdir=/work/bowfin', container, '/usr/bin/env', '-i',
            *EXEC_ENV, executable, *args]


def check_inside(container, path, size, digest):
    raw = docker_capture(exec_argv(container, '/usr/bin/sha256sum', '--', path))
    if raw != (digest + '  ' + path + '\n').encode('ascii'):
        raise ValueError('selected-base file digest')
    raw_size = docker_capture(exec_argv(container, '/usr/bin/stat', '-c', '%s', '--', path))
    if raw_size != (str(size) + '\n').encode('ascii'):
        raise ValueError('selected-base file size')


class BoundedStream:
    def __init__(self, source):
        self.source = source
        self.size = 0
        self.digest = hashlib.sha256()

    def read(self, size=-1):
        if size < 0 or size > 1024 * 1024:
            raise ValueError('unbounded archive read')
        data = self.source.read(size)
        self.size += len(data)
        if self.size > 2 * 1024 * 1024 * 1024:
            raise ValueError('deb tar stream exceeds bound')
        self.digest.update(data)
        return data


def selected_deb_stream(container, path, projection, origin, owners):
    argv = ['/usr/bin/timeout', '--signal=TERM', '--kill-after=5s', '300s',
            DOCKER, *exec_argv(container, '/usr/bin/dpkg-deb', '--fsys-tarfile', path)]
    prefix = capture_prefix('deb-stream')
    start = time.time_ns()
    proc = None
    reader = None
    code = None
    failure = None
    with tempfile.TemporaryFile(dir='/work/n1/orchestration') as err:
        try:
            proc = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=err,
                                    env=HOST_ENV, preexec_fn=file_limit, start_new_session=True)
            reader = BoundedStream(proc.stdout)
            with tarfile.open(fileobj=reader, mode='r|') as tar:
                add_tar(tar, projection, origin, owners)
            # Drain the complete producer output so its digest and length refer
            # to the stream, not only to tarfile's buffered prefix.
            while reader.read(1048576):
                pass
            code = proc.wait(timeout=310)
        except BaseException as exc:
            failure = exc
            if proc is not None and proc.poll() is None:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                proc.wait()
        finally:
            if proc is not None and proc.stdout is not None:
                proc.stdout.close()
        err.seek(0)
        stderr = err.read(65537)
    record = {'argv': argv, 'environment': HOST_ENV, 'started_unix_ns': start,
              'finished_unix_ns': time.time_ns(), 'exit_status': code,
              'failure': type(failure).__name__ if failure is not None else None,
              'container_exec_settlement': 'UNPROVED',
              'stdout_size': reader.size if reader is not None else 0,
              'stdout_sha256': reader.digest.hexdigest() if reader is not None else hashlib.sha256(b'').hexdigest(),
              'stderr_size': len(stderr), 'stderr_sha256': hashlib.sha256(stderr).hexdigest()}
    record['stderr_limit_exceeded'] = len(stderr) > 65536
    retain(str(prefix) + '.stderr', stderr)
    retain(str(prefix) + '.json', (json.dumps(record, sort_keys=True, separators=(',', ':')) + '\n').encode())
    if failure is not None:
        raise failure
    if code != 0 or stderr:
        raise ValueError('selected-base dpkg-deb failed or reported diagnostics')
    return record


def regular_bytes(path, size=None, sha=None):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if not stat.S_ISREG(before.st_mode):
            raise ValueError('input not a regular file')
        h = hashlib.sha256()
        with os.fdopen(os.dup(fd), 'rb') as stream:
            for chunk in iter(lambda: stream.read(1024 * 1024), b''):
                h.update(chunk)
        after = os.fstat(fd)
        if (before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns, before.st_ctime_ns) != (after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns, after.st_ctime_ns):
            raise ValueError('input changed while hashing')
        if (size is not None and before.st_size != size) or (sha is not None and h.hexdigest() != sha):
            raise ValueError('input identity mismatch')
    finally:
        os.close(fd)


def check_record(path, expected):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or before.st_size > 128:
            raise ValueError('selected-base identity record')
        data = os.read(fd, 129)
        after = os.fstat(fd)
        keys = ('st_dev', 'st_ino', 'st_mode', 'st_nlink', 'st_size', 'st_mtime_ns', 'st_ctime_ns')
        if (any(getattr(before, key) != getattr(after, key) for key in keys) or
                data != (expected + '\n').encode('ascii')):
            raise ValueError('selected-base identity record mismatch')
    finally:
        os.close(fd)


def checked_layer(path):
    """Open the exact OCI layer and retain its descriptor across parsing."""
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or before.st_size != LAYER_SIZE:
            raise ValueError('invalid OCI layer')
        digest = hashlib.sha256()
        for block in iter(lambda: os.read(fd, 1048576), b''):
            digest.update(block)
        if digest.hexdigest() != LAYER_SHA:
            raise ValueError('OCI layer identity mismatch')
        os.lseek(fd, 0, os.SEEK_SET)
        return fd, before
    except BaseException:
        os.close(fd)
        raise


def recheck_layer(fd, before):
    os.lseek(fd, 0, os.SEEK_SET)
    digest = hashlib.sha256()
    for block in iter(lambda: os.read(fd, 1048576), b''):
        digest.update(block)
    after = os.fstat(fd)
    fields = ('st_dev', 'st_ino', 'st_mode', 'st_nlink', 'st_size', 'st_mtime_ns', 'st_ctime_ns')
    if any(getattr(before, name) != getattr(after, name) for name in fields) or digest.hexdigest() != LAYER_SHA:
        raise ValueError('OCI layer changed during projection')


def member_name(name):
    while name.startswith('./'):
        name = name[2:]
    name = name.rstrip('/')
    if not name or name == '.':
        return None
    parts = name.split('/')
    if name.startswith('/') or any(p in ('', '.', '..') for p in parts) or '\x00' in name:
        raise ValueError('unsafe archive member')
    return name


def add_tar(tar, projection, origin, owners):
    # Replacements across the fixed OCI/deb order are expected; repeated
    # normalized names within one input are not evidence of a unique path.
    seen = set()
    for info in tar:
        name = member_name(info.name)
        if name is None:
            continue
        if name in seen:
            raise ValueError('duplicate normalized archive member')
        seen.add(name)
        if '/.wh.' in '/' + name:
            raise ValueError('OCI whiteout unsupported')
        if len(projection) >= 500000 and name not in projection:
            raise ValueError('projection exceeds path bound')
        if info.isdir():
            entry = {'type': 'directory', 'mode': info.mode & 0o7777}
        elif info.issym():
            if '\x00' in info.linkname:
                raise ValueError('invalid symlink')
            entry = {'type': 'symlink', 'mode': info.mode & 0o7777, 'target': info.linkname}
        elif info.isfile():
            src = tar.extractfile(info)
            if src is None:
                raise ValueError('missing archive member data')
            h = hashlib.sha256()
            size = 0
            for block in iter(lambda: src.read(1024 * 1024), b''):
                size += len(block)
                if size > 1024 * 1024 * 1024:
                    raise ValueError('archive member exceeds size bound')
                h.update(block)
            if size != info.size:
                raise ValueError('short archive member')
            entry = {'type': 'regular', 'mode': info.mode & 0o7777, 'size': size, 'sha256': h.hexdigest()}
        elif info.islnk():
            target = member_name(info.linkname)
            existing = projection.get(target)
            if not existing or existing['type'] != 'regular':
                raise ValueError('unsupported or unresolved archive hardlink')
            entry = dict(existing)
            entry['hardlink_target'] = target
        else:
            raise ValueError('unsupported archive member type')
        # Retain payload ownership as a provisioning feasibility observation.
        # It is not a claim that extraction has succeeded or that installed
        # ownership is identical; that requires the actual selected executor.
        if not isinstance(info.uid, int) or not isinstance(info.gid, int) or info.uid < 0 or info.gid < 0:
            raise ValueError('invalid archive numeric owner')
        entry['archive_uid'] = info.uid
        entry['archive_gid'] = info.gid
        summary = owners.setdefault(origin, {'entries': 0, 'nonroot_owner': 0, 'special_mode': 0})
        summary['entries'] += 1
        summary['nonroot_owner'] += int(info.uid != 0 or info.gid != 0)
        summary['special_mode'] += int(bool(info.mode & 0o7000))
        entry['origin'] = origin
        projection[name] = entry


def main():
    global CAPTURE_DIR
    if len(sys.argv) != 6:
        raise ValueError('expected layer, selected deb directory, TSV, container and image')
    layer, debs, inventory = map(Path, sys.argv[1:4])
    container, image = sys.argv[4:]
    if (layer != Path('/work/n1/orchestration/selected-inputs/layer.tar.gz') or
            debs != Path('/work/n1/orchestration/selected-inputs/ubuntu') or
            inventory != Path('/work/bowfin/tools/bed-038-n1/N1-TL1-archives.tsv') or
            not re.fullmatch(r'[0-9a-f]{64}', container) or
            not re.fullmatch(r'sha256:[0-9a-f]{64}', image)):
        raise ValueError('selected-base transport association')
    CAPTURE_DIR = Path('/work/n1/orchestration/evidence/n1-archive-projection')
    CAPTURE_DIR.mkdir(mode=0o700, parents=False, exist_ok=False)
    check_record('/work/n1/orchestration/n1-projection-preparation/container-id.txt', container)
    check_record('/work/n1/orchestration/n1-provision-preparation/image-id.txt', image)
    regular_bytes(inventory, sha=TABLE_SHA)
    rows = list(csv.DictReader(io.StringIO(inventory.read_text()), delimiter='\t'))
    if len(rows) != 55 or sum(int(row['bytes']) for row in rows) != 127280630:
        raise ValueError('selected deb inventory')
    names = [row['archive'] for row in rows]
    if names != sorted(set(names), key=lambda n: n.encode('ascii')) or set(os.listdir(debs)) != set(names):
        raise ValueError('deb membership or order')
    projection = {}
    owners = {}
    fd, before = checked_layer(layer)
    try:
        with os.fdopen(os.dup(fd), 'rb') as stream, tarfile.open(fileobj=stream, mode='r:gz') as tar:
            add_tar(tar, projection, 'oci-layer', owners)
        recheck_layer(fd, before)
    finally:
        os.close(fd)
    identity_before = container_identity(container, image)
    # The tool identities are independently derived from the authenticated
    # parent layer, then checked against bytes copied from the live container.
    # Its complete loader/DSO resolution and continuous custody are separate
    # gates; this observation must never authorize provisioning or entry.
    tool_paths = ('usr/bin/dpkg-deb', 'usr/bin/env', 'usr/bin/sha256sum', 'usr/bin/stat')
    tools = {}
    with tempfile.TemporaryDirectory(prefix='n1-base-tool-', dir='/work/n1/orchestration') as tmp:
        for index, name in enumerate(tool_paths):
            expected = projection.get(name)
            if not expected or expected.get('type') != 'regular':
                raise ValueError('selected OCI base tool not a regular projected file')
            copied = Path(tmp) / str(index)
            docker_capture(['cp', '--quiet', container + ':/' + name, str(copied)])
            regular_bytes(copied, expected['size'], expected['sha256'])
            tools[name] = {'size': expected['size'], 'sha256': expected['sha256']}
    streams = []
    for row in rows:
        name = row['archive']
        if '/' in name or not re.fullmatch(r'[A-Za-z0-9.+~_%:-]+\.deb', name):
            raise ValueError('unsafe deb name')
        path = debs / name
        regular_bytes(path, int(row['bytes']), row['sha256'])
        inside = '/work/n1/materials/' + name
        check_inside(container, inside, int(row['bytes']), row['sha256'])
        record = selected_deb_stream(container, inside, projection, name, owners)
        check_inside(container, inside, int(row['bytes']), row['sha256'])
        regular_bytes(path, int(row['bytes']), row['sha256'])
        record.update({'archive': name, 'archive_size': int(row['bytes']), 'archive_sha256': row['sha256']})
        streams.append(record)
    identity_after = container_identity(container, image)
    if any(identity_before[k] != identity_after[k] for k in ('pid', 'started_at', 'image')):
        raise ValueError('selected-base container changed during projection')
    keys = {}
    for path, digest in EXPECTED.items():
        item = projection.get(path)
        if not item or item.get('type') != 'regular' or item.get('sha256') != digest:
            raise ValueError('specified startup, linker or loader input mismatch: ' + path)
        keys[path] = item
    print(json.dumps({'schema': 'n1-parent-deb-projection-v1', 'status': 'INCOMPLETE',
                      'reason': 'Rust installer projection, resolved closure and root comparison are not implemented',
                      'entry_count': len(projection), 'selected_frozen_inputs': keys,
                      'selected_base_tools': tools, 'container_before': identity_before,
                      'container_after': identity_after, 'deb_streams': streams,
                      'payload_ownership_observation': owners,
                      'paths': projection}, sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except Exception as exc:
        print('archive projection failed:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
