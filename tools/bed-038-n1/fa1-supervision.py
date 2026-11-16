#!/usr/bin/env python3
"""Non-authorizing Linux owned-child supervision support for FC6 commands.

The caller must first authenticate the exact command, candidate and material
custody. This module has no executable CLI and cannot grant entry. Its result
is always INCOMPLETE until those independent gates consume its observations.
It assumes the trusted Actions host and selected toolchain, not hostile-host
containment. Do not run it locally.
"""
import ctypes
import csv
import base64
import errno
import hashlib
import importlib.util
import json
import io
import os
from pathlib import Path
import resource
import re
import selectors
import signal
import socket
import stat
import sys
import threading
import time

PR_SET_CHILD_SUBREAPER = 36
PR_GET_CHILD_SUBREAPER = 37
OUTPUT_LIMIT = 16 * 1024 * 1024
DEB_TAR_LIMIT = 2 * 1024 * 1024 * 1024
SECONDARY_LIMIT = 32
CHILD_RECORD_LIMIT = 4096
spec = importlib.util.spec_from_file_location('n1_supervision_plan', Path(__file__).resolve().with_name('n1-command-plan.py'))
PLAN = importlib.util.module_from_spec(spec)
spec.loader.exec_module(PLAN)


def load(name, filename):
    selected = importlib.util.spec_from_file_location(name, Path(__file__).resolve().with_name(filename))
    module = importlib.util.module_from_spec(selected)
    selected.loader.exec_module(module)
    return module


HELPERS = load('n1_supervision_fa1_helpers', 'fa1-oci-helpers.py')
SOURCE = load('n1_supervision_source_export', 'verify-source-export.py')
HOST_SOURCE = Path('/work/n1/runtime-root/work/bowfin')
EVIDENCE = Path('/work/n1/orchestration/evidence')


def source_observation():
    setup = json.loads(HELPERS.bounded(EVIDENCE / 'fa1-checkout-mount.json', 65536), object_pairs_hook=HELPERS.unique)
    if setup.get('status') != 'CHECKOUT_SETUP_ONLY' or os.getcwd() != str(HOST_SOURCE):
        raise ValueError('FA1 source setup or supervisor cwd')
    HELPERS.source_mount(setup)
    return SOURCE.verify(HOST_SOURCE, EVIDENCE / 'source-manifest.tsv', setup['manifest_sha256'],
                         setup['candidate'], setup['candidate_tree'])


def network_observation():
    previous = HELPERS.bounded(EVIDENCE / 'fa1-host-network-namespace.txt', 128).decode('ascii', 'strict').strip()
    current = os.readlink('/proc/self/ns/net')
    if (not re.fullmatch(r'net:\[[0-9]+\]', previous) or not re.fullmatch(r'net:\[[0-9]+\]', current) or
            current == previous or socket.if_nameindex() != [(1, 'lo')]):
        raise ValueError('supervisor network namespace or interfaces')
    routes = HELPERS.proc_text('/proc/self/net/route', 65536, 'ascii').splitlines()
    if not routes or any(line.strip() for line in routes[1:]):
        raise ValueError('supervisor network route')
    return {'host_namespace': previous, 'supervisor_namespace': current,
            'interfaces': [[1, 'lo']], 'ipv4_route_lines': len(routes) - 1}


def hash_stable_host_file(fd, before):
    """Hash only the observed size and reject a changed or growing input."""
    digest = hashlib.sha256()
    remaining = before.st_size
    while remaining:
        block = os.read(fd, min(1048576, remaining))
        if not block:
            raise ValueError('short host supervisor code input')
        digest.update(block)
        remaining -= len(block)
    if os.read(fd, 1):
        raise ValueError('host supervisor code input grew while reading')
    after = os.fstat(fd)
    keys = ('st_dev', 'st_ino', 'st_mode', 'st_uid', 'st_gid', 'st_size', 'st_mtime_ns', 'st_ctime_ns')
    if any(getattr(before, key) != getattr(after, key) for key in keys):
        raise ValueError('host supervisor code input changed')
    return digest.hexdigest()


def host_binary_identity(path):
    for directory in (Path('/usr'), Path(path).parent):
        info = directory.lstat()
        if not stat.S_ISDIR(info.st_mode) or info.st_uid != 0 or info.st_gid != 0 or stat.S_IMODE(info.st_mode) & 0o022:
            raise ValueError('unsafe host orchestration directory')
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if (not stat.S_ISREG(before.st_mode) or before.st_uid != 0 or before.st_gid != 0 or
                stat.S_IMODE(before.st_mode) & 0o022 or before.st_size > 128 * 1024 * 1024):
            raise ValueError('unsafe host orchestration executable')
        digest = hash_stable_host_file(fd, before)
        return {'path': path, 'device': before.st_dev, 'inode': before.st_ino,
                'mode': stat.S_IMODE(before.st_mode), 'size': before.st_size,
                'sha256': digest}
    finally:
        os.close(fd)


def python_identity():
    if sys.orig_argv[:4] != ['/usr/bin/python3', '-I', '-B', '-S']:
        raise ValueError('host supervisor Python launch flags')
    link = os.lstat('/usr/bin/python3')
    if link.st_uid != 0 or link.st_gid != 0 or not (stat.S_ISLNK(link.st_mode) or stat.S_ISREG(link.st_mode)):
        raise ValueError('host supervisor Python path identity')
    target = os.readlink('/proc/self/exe')
    if not target.startswith('/') or target.endswith(' (deleted)') or os.path.realpath('/usr/bin/python3') != target:
        raise ValueError('host supervisor executing Python identity')
    return {'launcher': '/usr/bin/python3', 'link': os.readlink('/usr/bin/python3') if stat.S_ISLNK(link.st_mode) else None,
            'interpreter': host_binary_identity(target), 'orig_argv': sys.orig_argv}


def executable_mapping_identities(maps):
    """Identify mapped executable files by kernel device and inode.

    This links later pathname reads to the mapped file identity. It does not
    prove that mapped pages or file bytes were immutable over the interval.
    """
    mapped = {}
    for line in maps.decode('utf-8', 'strict').splitlines():
        fields = line.split(maxsplit=5)
        if len(fields) < 5 or len(fields[1]) != 4:
            raise ValueError('host supervisor mapping format')
        if fields[1][2] != 'x':
            continue
        name = fields[5] if len(fields) == 6 else ''
        if name in ('[vdso]', '[vsyscall]'):
            continue
        if not name.startswith('/') or name.endswith(' (deleted)'):
            raise ValueError('unaccounted executable supervisor mapping')
        if not re.fullmatch(r'[0-9a-fA-F]+:[0-9a-fA-F]+', fields[3]) or not re.fullmatch(r'[0-9]+', fields[4]):
            raise ValueError('host supervisor mapping identity format')
        major, minor = (int(part, 16) for part in fields[3].split(':'))
        inode = int(fields[4], 10)
        if inode == 0:
            raise ValueError('host supervisor mapping has no file identity')
        identity = (major, minor, inode)
        path = os.path.realpath(name)
        if path in mapped and mapped[path] != identity:
            raise ValueError('host supervisor mapped pathname changed identity')
        mapped[path] = identity
    return mapped


def require_mapped_file_identity(info, mapped_identity):
    if mapped_identity is not None and (os.major(info.st_dev), os.minor(info.st_dev), info.st_ino) != mapped_identity:
        raise ValueError('host supervisor mapped file identity mismatch')


def host_runtime_identity():
    with open('/proc/self/maps', 'rb') as stream:
        maps = stream.read(4 * 1024 * 1024 + 1)
    if len(maps) > 4 * 1024 * 1024:
        raise ValueError('host supervisor mapping bound')
    mapped = executable_mapping_identities(maps)
    paths = set(mapped)
    for item in list(sys.modules.values()):
        for field in ('__file__', '__cached__'):
            name = getattr(item, field, None)
            if isinstance(name, str) and os.path.isabs(name) and os.path.isfile(name):
                paths.add(os.path.realpath(name))
    if len(paths) > 4096:
        raise ValueError('host supervisor code inventory bound')
    files = []
    for path in sorted(paths):
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
        try:
            before = os.fstat(fd)
            if (not stat.S_ISREG(before.st_mode) or before.st_uid != 0 or before.st_gid != 0 or
                    stat.S_IMODE(before.st_mode) & 0o022 or before.st_size > 128 * 1024 * 1024):
                raise ValueError('unsafe host supervisor code input')
            require_mapped_file_identity(before, mapped.get(path))
            digest = hash_stable_host_file(fd, before)
            files.append({'path': path, 'device': before.st_dev, 'inode': before.st_ino,
                          'mode': stat.S_IMODE(before.st_mode), 'size': before.st_size,
                          'sha256': digest})
        finally:
            os.close(fd)
    return {'files': files, 'maps_b64': base64.b64encode(maps).decode('ascii')}


def status_fields(raw):
    fields = {}
    for line in raw.splitlines():
        key, sep, value = line.partition(':')
        if sep:
            if key in fields:
                raise ValueError('duplicate process status field')
            fields[key] = value.strip()
    for key in ('Uid', 'Gid'):
        if fields.get(key, '').split() != ['0', '0', '0', '0']:
            raise ValueError('supervisor UID/GID is not 0/0')
    for key in ('CapInh', 'CapPrm', 'CapEff', 'CapBnd', 'CapAmb'):
        value = fields.get(key, '')
        if not value or any(c not in '0123456789abcdefABCDEF' for c in value) or int(value, 16) & (1 << 21):
            raise ValueError('supervisor may have CAP_SYS_ADMIN')
    if fields.get('NoNewPrivs') != '1':
        raise ValueError('supervisor no-new-privileges missing')


def validate_preconditions(status, uid, gid, threads):
    if uid != 0 or gid != 0 or threads != 1:
        raise ValueError('supervisor identity or thread count')
    status_fields(status)


def child_ids(text):
    if len(text) > 65536:
        raise ValueError('child inventory exceeds bound')
    values = text.split()
    # Linux pid_t is a signed 32-bit value.  Reject before int conversion so
    # oversized proc data cannot escape into a later os.kill/overflow path.
    if any(not value.isascii() or not value.isdecimal() or len(value) > 10 for value in values):
        raise ValueError('child inventory malformed')
    result = [int(value) for value in values]
    if any(not 0 < value <= 0x7fffffff for value in result) or len(result) != len(set(result)):
        raise ValueError('child inventory ambiguous')
    return result


def decoded_status(pid, status):
    if pid <= 0:
        raise ValueError('nonpositive child PID')
    if os.WIFEXITED(status):
        return {'pid': pid, 'kind': 'exit', 'value': os.WEXITSTATUS(status), 'raw': status}
    if os.WIFSIGNALED(status):
        return {'pid': pid, 'kind': 'signal', 'value': os.WTERMSIG(status), 'raw': status,
                'core_dumped': bool(os.WCOREDUMP(status))}
    raise ValueError('nonterminal child status')


def prctl_lib():
    libc = ctypes.CDLL(None, use_errno=True)
    libc.prctl.restype = ctypes.c_int
    libc.prctl.argtypes = (ctypes.c_int, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_ulong)
    return libc


def get_subreaper(libc):
    value = ctypes.c_int(-1)
    if libc.prctl(PR_GET_CHILD_SUBREAPER, ctypes.addressof(value), 0, 0, 0) != 0 or value.value not in (0, 1):
        raise OSError(ctypes.get_errno(), 'PR_GET_CHILD_SUBREAPER')
    return value.value


def set_subreaper(libc, value):
    if value not in (0, 1) or libc.prctl(PR_SET_CHILD_SUBREAPER, value, 0, 0, 0) != 0:
        raise OSError(ctypes.get_errno(), 'PR_SET_CHILD_SUBREAPER')


def children():
    path = f'/proc/self/task/{os.getpid()}/children'
    with open(path, 'r', encoding='ascii') as stream:
        data = stream.read(65537)
    return child_ids(data)


def write_record(item, data):
    offset = 0
    while offset < len(data):
        written = os.write(item['fd'], data[offset:])
        if written <= 0:
            raise OSError(errno.EIO, 'evidence write')
        item['sha'].update(data[offset:offset + written])
        item['bytes'] += written
        offset += written


def fixed_command(argv, environment):
    prefix = ['/usr/sbin/chroot', '/work/n1/runtime-root', '/bin/bash', '-c',
              'cd /work/bowfin; exec /usr/bin/env -i "$@"', '--']
    provision = ['/bin/bash', '/work/bowfin/tools/bed-038-n1/provision-materials.sh']
    if environment == PLAN.ENV and argv == prefix + [key + '=' + value for key, value in PLAN.ENV.items()] + provision:
        return {'profile': None, 'phase': 'provision', 'root': None}
    if environment == PLAN.ENV:
        raw = Path(__file__).resolve().with_name('N1-TL1-archives.tsv').read_bytes()
        if hashlib.sha256(raw).hexdigest() != '248b3e90ebad224ce0d0110aec3d7c3db43624152bb533546ae64f4dac9cd217':
            raise ValueError('selected deb inventory identity')
        rows = list(csv.DictReader(io.StringIO(raw.decode('ascii', 'strict')), delimiter='\t'))
        names = [row['archive'] for row in rows]
        if (len(names) != 55 or names != sorted(set(names), key=lambda value: value.encode('ascii')) or
                any(not re.fullmatch(r'[A-Za-z0-9.+~_%:-]+\.deb', name) for name in names)):
            raise ValueError('selected deb inventory framing')
        for name in names:
            deb = ['/usr/bin/dpkg-deb', '--fsys-tarfile', '/work/n1/tmp/materials/ubuntu/' + name]
            if argv == prefix + [key + '=' + value for key, value in PLAN.ENV.items()] + deb:
                return {'profile': None, 'phase': 'deb-projection', 'root': None, 'archive': name}
    for profile in ('dev', 'release'):
        for row in PLAN.command(profile)['commands']:
            # The matrix path is deliberately unavailable until the unique
            # Cargo selection, P1, linkage, imports and custody gates exist.
            if row['phase'] == 'matrix':
                continue
            assignments = [key + '=' + value for key, value in row['environment'].items()]
            if environment == row['environment'] and argv == prefix + assignments + row['argv']:
                return {'profile': profile, 'phase': row['phase'], 'root': row.get('root')}
    raise ValueError('argv is not one fixed FC6 pre-entry command')


def supervise(argv, environment, stdout_fd, stderr_fd, wall_seconds, cleanup_seconds):
    """Execute one already-authorized argv and retain bounded custody evidence.

    No caller may infer authorization from this function. The future caller
    must independently bind argv, environment, material, candidate, outputs
    and P1/inspection, and retain the returned record and both raw streams.
    """
    if (not isinstance(argv, list) or not argv or not isinstance(argv[0], str) or
            not argv[0].startswith('/') or any(not isinstance(x, str) or '\x00' in x for x in argv) or
            not isinstance(environment, dict) or any(not isinstance(k, str) or not isinstance(v, str)
            or not k or '=' in k or '\x00' in k or '\x00' in v for k, v in environment.items()) or
            not isinstance(wall_seconds, int) or isinstance(wall_seconds, bool) or not 0 < wall_seconds <= 5400 or
            not isinstance(cleanup_seconds, int) or isinstance(cleanup_seconds, bool) or not 0 < cleanup_seconds <= 60):
        raise ValueError('supervisor command or bound')
    allowed_envs = [PLAN.ENV]
    for profile in ('dev', 'release'):
        allowed_envs.extend(row['environment'] for row in PLAN.command(profile)['commands'])
    if environment not in allowed_envs:
        raise ValueError('supervisor environment differs from frozen command plan')
    command = fixed_command(argv, environment)
    # Source-only scaffold: complete selected-root provenance and the
    # operation-specific command admission gate are not implemented. Do not
    # remove this stop merely because a caller supplies well-formed argv.
    raise ValueError('INCOMPLETE: authenticated command admission unavailable')
    if stdout_fd < 3 or stderr_fd < 3 or stdout_fd == stderr_fd:
        raise ValueError('invalid evidence descriptors')
    max_fds = resource.getrlimit(resource.RLIMIT_NOFILE)[0]
    if not isinstance(max_fds, int) or not 3 <= max_fds <= 1048576:
        raise ValueError('unbounded inherited descriptor limit')
    streams = [os.fstat(stdout_fd), os.fstat(stderr_fd)]
    if (any(not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size != 0 for info in streams) or
            (streams[0].st_dev, streams[0].st_ino) == (streams[1].st_dev, streams[1].st_ino) or
            any(os.lseek(fd, 0, os.SEEK_CUR) != 0 for fd in (stdout_fd, stderr_fd))):
        raise ValueError('output streams are not distinct empty regular files')
    paths = []
    for fd, info in zip((stdout_fd, stderr_fd), streams):
        path = os.readlink(f'/proc/self/fd/{fd}')
        if (not re.fullmatch(r'/work/n1/orchestration/evidence/command-records/[a-z0-9._-]+\.(?:stdout|stderr)', path) or
                os.path.realpath(path) != path):
            raise ValueError('output stream is outside fixed evidence storage')
        linked = os.stat(path, follow_symlinks=False)
        if (not stat.S_ISREG(linked.st_mode) or (linked.st_dev, linked.st_ino) != (info.st_dev, info.st_ino)):
            raise ValueError('output stream path identity')
        paths.append(path)
    if not paths[0].endswith('.stdout') or not paths[1].endswith('.stderr') or paths[0][:-7] != paths[1][:-7]:
        raise ValueError('output stream pairing')
    if signal.getsignal(signal.SIGCHLD) != signal.SIG_DFL:
        raise ValueError('SIGCHLD policy does not permit reliable reaping')
    with open('/proc/self/status', encoding='ascii') as stream:
        status = stream.read(1048577)
    if len(status) > 1048576:
        raise ValueError('supervisor status bound')
    validate_preconditions(status, os.getuid(), os.getgid(), threading.active_count())
    if children():
        raise ValueError('supervisor begins with an unaccounted child')
    source_before = source_observation()
    network = network_observation()
    host_tools = [host_binary_identity(path) for path in ('/usr/bin/unshare', '/usr/bin/setpriv', '/usr/sbin/chroot')]
    host_python = python_identity()
    host_runtime = host_runtime_identity()
    libc = prctl_lib(); old = get_subreaper(libc)
    primary = None; secondary = []; secondary_dropped = 0
    direct = None; adopted = []; adopted_dropped = 0; reaped = set()
    echild = False; child = None; pending_signal = []; subreaper_active = False; subreaper_restored = False
    stream_records = {'stdout': {'fd': stdout_fd, 'bytes': 0, 'sha': hashlib.sha256(), 'eof': False},
                      'stderr': {'fd': stderr_fd, 'bytes': 0, 'sha': hashlib.sha256(), 'eof': False}}
    selector = selectors.DefaultSelector(); previous_handlers = {}; pipe_fds = set()
    started = time.time_ns(); cleanup_started = None
    def add_secondary(value):
        nonlocal secondary_dropped
        if len(secondary) < SECONDARY_LIMIT:
            secondary.append(value)
        else:
            secondary_dropped = min(secondary_dropped + 1, 0xffffffff)
    def set_primary(value):
        nonlocal primary
        if primary is None:
            primary = value
        else:
            add_secondary(value)
    def signal_handler(signum, _frame):
        if len(pending_signal) < 8:
            pending_signal.append(signum)
    def record_child(pid, raw):
        nonlocal direct, adopted_dropped
        record = decoded_status(pid, raw)
        if len(reaped) < CHILD_RECORD_LIMIT:
            reaped.add(pid)
        else:
            set_primary('child record limit exceeded')
        if pid == child:
            if direct is not None:
                set_primary('duplicate direct-child terminal observation')
            else:
                direct = record
                if record['kind'] != 'exit':
                    set_primary('direct child terminated by signal')
                elif record['value'] != 0:
                    set_primary('direct child exited nonzero')
        else:
            if len(adopted) < CHILD_RECORD_LIMIT:
                adopted.append(record)
            else:
                adopted_dropped = min(adopted_dropped + 1, 0xffffffff)
            set_primary('unexpected adopted child')
    def reap():
        nonlocal echild
        if child is not None and child > 0 and direct is None:
            try:
                pid, raw = os.waitpid(child, os.WNOHANG)
            except ChildProcessError:
                pid = 0
            if pid:
                record_child(pid, raw)
        while True:
            try:
                pid, raw = os.waitpid(-1, os.WNOHANG)
            except ChildProcessError:
                echild = True
                return
            if pid == 0:
                return
            record_child(pid, raw)
    def pump(timeout):
        for key, _ in selector.select(timeout):
            data = os.read(key.fd, 65536)
            name = key.data; item = stream_records[name]
            if not data:
                selector.unregister(key.fileobj)
                item['eof'] = True
                os.close(key.fd)
                pipe_fds.discard(key.fd)
                continue
            limit = DEB_TAR_LIMIT if name == 'stdout' and command['phase'] == 'deb-projection' else OUTPUT_LIMIT
            room = limit - item['bytes']
            keep = data[:room]
            if keep:
                write_record(item, keep)
            if len(data) > room:
                set_primary(name + ' output limit')
    try:
        set_subreaper(libc, 1)
        if get_subreaper(libc) != 1:
            raise ValueError('subreaper activation not observed')
        subreaper_active = True
        for sig in (signal.SIGINT, signal.SIGTERM):
            previous_handlers[sig] = signal.getsignal(sig)
            signal.signal(sig, signal_handler)
        out_r, out_w = os.pipe2(os.O_CLOEXEC)
        pipe_fds.update((out_r, out_w))
        err_r, err_w = os.pipe2(os.O_CLOEXEC)
        pipe_fds.update((err_r, err_w))
        old_mask = signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGINT, signal.SIGTERM})
        try:
            if pending_signal:
                raise ValueError('interrupted before fork')
            child = os.fork()
            if child == 0:
                try:
                    signal.signal(signal.SIGINT, signal.SIG_DFL)
                    signal.signal(signal.SIGTERM, signal.SIG_DFL)
                    signal.pthread_sigmask(signal.SIG_SETMASK, old_mask)
                    os.close(out_r); os.close(err_r)
                    os.dup2(out_w, 1); os.dup2(err_w, 2)
                    os.close(out_w); os.close(err_w)
                    null = os.open('/dev/null', os.O_RDONLY | os.O_CLOEXEC)
                    os.dup2(null, 0); os.close(null)
                    os.closerange(3, max_fds)
                    os.execve(argv[0], argv, environment)
                except BaseException:
                    try:
                        os.write(2, b'N1_SUPERVISOR_CHILD_INITIALIZATION_FAILURE\n')
                    except BaseException:
                        pass
                    os._exit(127)
            if child <= 0:
                raise ValueError('invalid owned child identity')
        finally:
            if child != 0:
                signal.pthread_sigmask(signal.SIG_SETMASK, old_mask)
        os.close(out_w); os.close(err_w)
        pipe_fds.discard(out_w); pipe_fds.discard(err_w)
        for name, fd in (('stdout', out_r), ('stderr', err_r)):
            os.set_blocking(fd, False)
            selector.register(fd, selectors.EVENT_READ, name)
        deadline = time.monotonic() + wall_seconds
        while primary is None:
            reap()
            for live_pid in children():
                if live_pid != child:
                    set_primary('unexpected live adopted child')
                    break
            if pending_signal:
                set_primary('supervisor signal ' + str(pending_signal[0]))
                break
            if primary is not None:
                break
            if echild and direct is None:
                set_primary('ECHILD before direct-child terminal observation')
                break
            if direct is not None and echild and not selector.get_map():
                break
            if time.monotonic() >= deadline:
                set_primary('missing output EOF after child settlement' if echild and direct is not None
                            else 'command deadline')
                break
            pump(min(0.1, max(0.0, deadline - time.monotonic())))
        if primary is not None:
            cleanup_started = time.monotonic()
            while True:
                try:
                    for pid in children():
                        if pid <= 0 or pid in reaped:
                            raise ValueError('unsafe child signal identity')
                        try:
                            os.kill(pid, signal.SIGKILL)
                        except ProcessLookupError:
                            pass
                except (OSError, ValueError) as exc:
                    add_secondary('child inventory/kill ' + type(exc).__name__)
                reap()
                if echild and not selector.get_map():
                    break
                if time.monotonic() - cleanup_started >= cleanup_seconds:
                    add_secondary('bounded cleanup or EOF incomplete')
                    break
                try:
                    pump(0.05)
                except OSError as exc:
                    add_secondary('output capture ' + type(exc).__name__)
                    break
    except BaseException as exc:
        set_primary('supervisor setup/capture ' + type(exc).__name__)
        # If fork succeeded, the positive child remains in the kernel's child
        # inventory. Never restore subreaper state until actual ECHILD.
        cleanup_started = time.monotonic()
        while time.monotonic() - cleanup_started < cleanup_seconds:
            try:
                for pid in children():
                    if pid <= 0 or pid in reaped:
                        raise ValueError('unsafe child signal identity')
                    try: os.kill(pid, signal.SIGKILL)
                    except ProcessLookupError: pass
                reap()
                if echild:
                    break
            except (OSError, ValueError) as cleanup_exc:
                add_secondary('exception cleanup ' + type(cleanup_exc).__name__)
                break
            time.sleep(0.01)
    finally:
        # Closing our read descriptors cannot qualify EOF; record their actual
        # state before cleanup and preserve already written bounded bytes.
        for key in list(selector.get_map().values()):
            try: os.close(key.fd); pipe_fds.discard(key.fd)
            except OSError as exc: add_secondary('pipe close ' + type(exc).__name__)
        selector.close()
        for fd in pipe_fds:
            try: os.close(fd)
            except OSError as exc: add_secondary('unregistered pipe close ' + type(exc).__name__)
        for sig, handler in previous_handlers.items():
            try: signal.signal(sig, handler)
            except (OSError, ValueError) as exc: add_secondary('signal restoration ' + type(exc).__name__)
        if echild:
            try:
                set_subreaper(libc, old)
                if get_subreaper(libc) != old:
                    raise ValueError('subreaper restoration mismatch')
                subreaper_restored = True
            except (OSError, ValueError) as exc: add_secondary('subreaper restoration ' + type(exc).__name__)
        else:
            add_secondary('ECHILD not established; subreaper not restored')
        for item in stream_records.values():
            try: os.fsync(item['fd'])
            except OSError as exc: add_secondary('stream sync ' + type(exc).__name__)
        try:
            source_after = source_observation()
            if source_after != source_before:
                set_primary('source checkout observation changed')
        except (OSError, ValueError, KeyError, TypeError, AttributeError, json.JSONDecodeError) as exc:
            source_after = None
            set_primary('source checkout postcheck ' + type(exc).__name__)
        try:
            network_after = network_observation()
            if network_after != network:
                set_primary('network namespace observation changed')
        except (OSError, ValueError, KeyError, TypeError, AttributeError) as exc:
            network_after = None
            set_primary('network namespace postcheck ' + type(exc).__name__)
        try:
            host_tools_after = [host_binary_identity(path) for path in ('/usr/bin/unshare', '/usr/bin/setpriv', '/usr/sbin/chroot')]
            if host_tools_after != host_tools:
                set_primary('host orchestration executable changed')
        except (OSError, ValueError) as exc:
            host_tools_after = None
            set_primary('host orchestration executable postcheck ' + type(exc).__name__)
        try:
            host_python_after = python_identity()
            if host_python_after != host_python:
                set_primary('host supervisor Python identity changed')
        except (OSError, ValueError) as exc:
            host_python_after = None
            set_primary('host supervisor Python postcheck ' + type(exc).__name__)
        try:
            host_runtime_after = host_runtime_identity()
            if host_runtime_after['files'] != host_runtime['files']:
                set_primary('host supervisor code closure changed')
        except (OSError, ValueError, UnicodeError) as exc:
            host_runtime_after = None
            set_primary('host supervisor code closure postcheck ' + type(exc).__name__)
    complete = (primary is None and not secondary and not secondary_dropped and subreaper_active and subreaper_restored and direct is not None and direct['kind'] == 'exit' and
                direct['value'] == 0 and echild and not adopted and not adopted_dropped and all(item['eof'] for item in stream_records.values()))
    return {'schema': 'n1-fa1-supervision-v1', 'status': 'INCOMPLETE', 'command_observation_complete': complete,
            'argv': argv, 'environment': environment, 'started_unix_ns': started, 'finished_unix_ns': time.time_ns(),
            'supervisor_uid': os.getuid(), 'supervisor_gid': os.getgid(), 'supervisor_status': status,
            'source_before': source_before, 'source_after': source_after,
            'network_before': network, 'network_after': network_after,
            'host_tools_before': host_tools, 'host_tools_after': host_tools_after,
            'host_python_before': host_python, 'host_python_after': host_python_after,
            'host_runtime_before': host_runtime, 'host_runtime_after': host_runtime_after,
            'subreaper_previous': old, 'subreaper_active': subreaper_active, 'subreaper_restored': subreaper_restored,
            'direct': direct, 'adopted': adopted, 'adopted_dropped': adopted_dropped, 'final_echild': echild,
            'primary_failure': primary, 'secondary_failures': secondary, 'secondary_dropped': secondary_dropped,
            'streams': {name: {'bytes': item['bytes'], 'sha256': item['sha'].hexdigest(), 'eof': item['eof']}
                        for name, item in stream_records.items()},
            'remaining': 'candidate/material/P1 authorization, exact command association and continuous custody'}


if __name__ == '__main__':
    print('INCOMPLETE: no command can be launched by this module as a CLI', file=sys.stderr)
    sys.exit(1)
