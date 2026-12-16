#!/usr/bin/env python3
"""Actions-only OCI extraction into the FA1 root with source mount frozen.

The host bootstrap tar is identified and its output is compared against the
independent fixed-layer projection. This checks only OCI extraction; selected
Debian/Rust installation, dependency closure and cohort custody remain gates.
Do not invoke outside the authorized Actions environment.
"""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import selectors
import signal
import stat
import subprocess
import sys
import time

ROOT = Path('/work/n1/runtime-root')
SOURCE = ROOT / 'work/bowfin'
EVIDENCE = Path('/work/n1/orchestration/evidence')
LAYER = Path('/work/n1/tmp/oci-parent/layer.tar.gz')
HERE = Path(__file__).resolve().parent


def module(name, filename):
    spec = importlib.util.spec_from_file_location(name, HERE / filename)
    value = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(value)
    return value


OCI = module('n1_oci_projection', 'project-oci-layer.py')
SOURCE_CHECK = module('n1_source_export', 'verify-source-export.py')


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


def stable_sha(path):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if not stat.S_ISREG(before.st_mode):
            raise ValueError('bootstrap tool type')
        h = hashlib.sha256()
        while True:
            data = os.read(fd, 1048576)
            if not data:
                break
            h.update(data)
        after = os.fstat(fd)
        if (before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns, before.st_ctime_ns) != (after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns, after.st_ctime_ns):
            raise ValueError('bootstrap tool changed')
        return {'size': before.st_size, 'sha256': h.hexdigest()}
    finally:
        os.close(fd)


def execute_tar(fd, output):
    argv = ['/usr/bin/tar', '--extract', '--gzip', '--numeric-owner', '--same-owner',
            '--same-permissions', '--delay-directory-restore', '--file', f'/proc/self/fd/{fd}',
            '--directory', str(ROOT)]
    started = time.time_ns(); stdout = bytearray(); stderr = bytearray(); code = None; failure = None
    try:
        proc = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                cwd='/', env={'PATH': '/usr/bin:/bin', 'LC_ALL': 'C', 'LANG': 'C', 'TZ': 'UTC'},
                                pass_fds=(fd,), start_new_session=True)
        selector = selectors.DefaultSelector()
        for stream, target in ((proc.stdout, stdout), (proc.stderr, stderr)):
            selector.register(stream, selectors.EVENT_READ, target)
        deadline = time.monotonic() + 600
        try:
            while selector.get_map():
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise ValueError('tar extraction timeout')
                for key, _ in selector.select(min(remaining, 0.25)):
                    data = os.read(key.fd, 65536)
                    if not data:
                        selector.unregister(key.fileobj)
                    else:
                        key.data.extend(data)
                        if len(key.data) > 1048576:
                            raise ValueError('tar extraction output bound')
            code = proc.wait(timeout=max(0.01, deadline - time.monotonic()))
        except BaseException:
            if proc.poll() is None:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                proc.wait()
            raise
        finally:
            selector.close(); proc.stdout.close(); proc.stderr.close()
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        failure = type(exc).__name__
    (output / 'tar.stdout').write_bytes(stdout)
    (output / 'tar.stderr').write_bytes(stderr)
    record = {'argv': argv, 'cwd': '/', 'started_unix_ns': started, 'finished_unix_ns': time.time_ns(),
              'exit_status': code, 'failure': failure, 'stdout_sha256': hashlib.sha256(stdout).hexdigest(),
              'stderr_sha256': hashlib.sha256(stderr).hexdigest()}
    (output / 'tar-command.json').write_text(json.dumps(record, sort_keys=True, separators=(',', ':')) + '\n', encoding='utf-8')
    if failure is not None or code != 0 or stderr:
        raise ValueError('OCI bootstrap tar did not complete cleanly')


def _file_identity(info):
    # Reading may update atime. The remaining metadata binds the descriptor
    # and path only during this observation, not through the whole run.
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


def main():
    if len(sys.argv) != 1:
        raise ValueError('no arguments expected')
    require_no_mount_capability()
    setup = json.loads(bounded(EVIDENCE / 'fa1-checkout-mount.json', 65536))
    if setup.get('status') != 'CHECKOUT_SETUP_ONLY':
        raise ValueError('FA1 checkout setup missing')
    source_mount(setup)
    manifest = EVIDENCE / 'source-manifest.tsv'
    SOURCE_CHECK.verify(SOURCE, manifest, setup['manifest_sha256'], setup['candidate'], setup['candidate_tree'])
    output = EVIDENCE / 'fa1-oci-extraction'
    output.mkdir(mode=0o755, parents=False, exist_ok=False)
    projection = OCI.inspect(LAYER)
    (output / 'oci-projection.json').write_text(json.dumps(projection, sort_keys=True, separators=(',', ':')) + '\n', encoding='utf-8')
    tool = stable_sha('/usr/bin/tar')
    fd, identity = OCI.archive.checked_layer(LAYER)
    try:
        execute_tar(fd, output)
        OCI.archive.recheck_layer(fd, identity)
    finally:
        os.close(fd)
    if stable_sha('/usr/bin/tar') != tool:
        raise ValueError('host bootstrap tar changed')
    source_mount(setup)
    SOURCE_CHECK.verify(SOURCE, manifest, setup['manifest_sha256'], setup['candidate'], setup['candidate_tree'])
    count = compare(ROOT, projection['paths'])
    report = {'status': 'INCOMPLETE', 'partial_checks': 'OCI_ROOT_CHECKS_ONLY', 'candidate': setup['candidate'],
              'candidate_tree': setup['candidate_tree'], 'layer_sha256': OCI.archive.LAYER_SHA,
              'bootstrap_tar': tool, 'projected_paths': count,
              'remaining': 'host-bootstrap command context, Debian and Rust projection, runtime identity, read-only build root and continuous custody'}
    (output / 'summary.json').write_text(json.dumps(report, sort_keys=True, separators=(',', ':')) + '\n', encoding='utf-8')
    print(json.dumps(report, sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, TypeError, json.JSONDecodeError) as exc:
        print('FA1 OCI extraction incomplete:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
