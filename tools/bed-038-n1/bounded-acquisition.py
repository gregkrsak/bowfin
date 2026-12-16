#!/usr/bin/env python3
"""Bound and retain one host transport's output; not a custody proof."""
import hashlib
import json
import os
from pathlib import Path
import re
import selectors
import signal
import subprocess
import sys
import time

LIMIT = 16 * 1024 * 1024
DEADLINE = 90 * 60  # The workflow's existing overall timeout.


def main():
    if len(sys.argv) < 4 or not re.fullmatch(r'/work/n1/orchestration/evidence/acquire-(?:oci|materials|manifest|verify|guard-before|pull|guard-after|fa1-oci-bootstrap|fa1-deb-projection|fa1-provision)', sys.argv[1]):
        raise ValueError('fixed evidence prefix and command required')
    prefix = Path(sys.argv[1])
    argv = sys.argv[2:]
    if argv[:3] != ['/usr/bin/sudo', '-n', '/bin/bash']:
        raise ValueError('unexpected host transport launcher')
    fds = []
    process = None
    selector = selectors.DefaultSelector()
    started = time.time_ns()
    primary = None
    secondary = []
    code = None
    records = {}
    try:
        for name in ('stdout', 'stderr'):
            fd = os.open(str(prefix) + '.' + name, os.O_WRONLY | os.O_CREAT | os.O_EXCL |
                         os.O_NOFOLLOW | os.O_CLOEXEC, 0o600)
            fds.append(fd)
            records[name] = {'bytes': 0, 'sha256': hashlib.sha256()}
        process = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                   stderr=subprocess.PIPE,
                                   env={'PATH': '/usr/bin:/bin', 'LC_ALL': 'C', 'LANG': 'C', 'TZ': 'UTC'},
                                   start_new_session=True)
        for name, stream, fd in zip(('stdout', 'stderr'), (process.stdout, process.stderr), fds):
            selector.register(stream, selectors.EVENT_READ, (name, fd))
        deadline = time.monotonic() + DEADLINE
        while selector.get_map():
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise ValueError('transport deadline exceeded; descendant settlement unproved')
            for key, _ in selector.select(min(remaining, 0.25)):
                block = os.read(key.fd, 65536)
                if not block:
                    selector.unregister(key.fileobj)
                    continue
                name, fd = key.data
                room = LIMIT - records[name]['bytes']
                kept = block[:room]
                while kept:
                    count = os.write(fd, kept)
                    if count <= 0:
                        raise ValueError('short evidence write')
                    records[name]['sha256'].update(kept[:count])
                    records[name]['bytes'] += count
                    kept = kept[count:]
                if len(block) > room:
                    raise ValueError('transport output exceeded bound; descendant settlement unproved')
        code = process.wait(timeout=max(0.01, deadline - time.monotonic()))
        if code:
            raise ValueError('transport exited nonzero')
    except BaseException as exc:
        primary = type(exc).__name__ + ': ' + str(exc)
        if process is not None and process.poll() is None:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except OSError as kill_error:
                secondary.append('client kill: ' + type(kill_error).__name__)
            try:
                process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                secondary.append('client did not settle')
    finally:
        selector.close()
        for fd in fds:
            try:
                os.fsync(fd)
            except OSError as exc:
                secondary.append('stream sync: ' + type(exc).__name__)
            try:
                os.close(fd)
            except OSError as exc:
                secondary.append('stream close: ' + type(exc).__name__)
    result = {'schema': 'n1-host-transport-v1', 'argv': argv,
              'started_unix_ns': started, 'finished_unix_ns': time.time_ns(),
              'exit_status': code, 'primary_failure': primary, 'secondary_failures': secondary,
              'complete': primary is None and not secondary and code == 0,
              'streams': {name: {'bytes': item['bytes'], 'sha256': item['sha256'].hexdigest()}
                          for name, item in records.items()},
              'failure_settlement': None if primary is None and not secondary else 'INCOMPLETE'}
    path = str(prefix) + '.json'
    with open(path, 'x', encoding='utf-8') as stream:
        json.dump(result, stream, sort_keys=True, separators=(',', ':'))
        stream.write('\n')
        stream.flush()
        os.fsync(stream.fileno())
    return 0 if result['complete'] else 1


if __name__ == '__main__':
    sys.exit(main())
