#!/usr/bin/env python3
"""Check an explicit N1 candidate checkout and frozen-baseline ancestry.

This verifies bytes and scope only. The caller must independently establish and
maintain kernel-enforced read-only source custody for the entire evidence run.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess

BASELINE = 'fb67a7608ab75d9b6721e91b58dbf61e8edaace1'
BASE_TREE = 'c9e5047eaec9430698cd7a82c1d05205d729994f'
HEX = re.compile(r'[0-9a-f]{40}\Z')
ALLOWED_EXACT = {
    'compiler/Cargo.toml',
    'compiler/execution/mod.rs', 'compiler/execution/machine.rs',
    'compiler/execution/machine/conformance.rs',
    'compiler/execution/machine/conformance/compare.rs',
    'compiler/execution/machine/conformance/n1.rs',
    'compiler/tests/bed_038_n1.rs', 'compiler/tests/bed_038_n1_emit.rs',
    '.github/workflows/bed-038-n1.yml',
}
ALLOWED_PREFIXES = (
    'compiler/execution/native/',
    'compiler/tests/bed_038_n1_data/',
    'tools/bed-038-n1/',
)

def fail(message):
    raise ValueError(message)

def git(repo, *args, check=True):
    result = subprocess.run(['/usr/bin/git', '-c', 'safe.directory=' + str(repo),
                             '-c', 'core.fsmonitor=false',
                             '-C', str(repo), *args],
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            env={'PATH': '/usr/bin:/bin', 'LC_ALL': 'C', 'TZ': 'UTC',
                                 'GIT_CONFIG_NOSYSTEM': '1', 'GIT_CONFIG_GLOBAL': '/dev/null',
                                 'GIT_TERMINAL_PROMPT': '0', 'GIT_OPTIONAL_LOCKS': '0',
                                 # Commit ancestry and trees must describe the named objects,
                                 # not mutable local replacement references.
                                 'GIT_NO_REPLACE_OBJECTS': '1'}, check=False)
    if check and result.returncode:
        fail('git operation failed: ' + args[0])
    return result

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('source', type=Path)
    parser.add_argument('candidate')
    parser.add_argument('candidate_tree')
    args = parser.parse_args()
    if not HEX.fullmatch(args.candidate) or not HEX.fullmatch(args.candidate_tree):
        fail('candidate commit/tree must be full lowercase SHA-1')
    if args.candidate == BASELINE:
        fail('candidate must be a distinct implementation descendant')
    source = args.source
    if not source.is_absolute() or source.is_symlink() or not source.is_dir():
        fail('source path')
    for parent in (source, *source.parents):
        if parent.is_symlink():
            fail('symlinked source path component')
    if (source / '.git').is_symlink() or not (source / '.git').is_dir():
        fail('unsupported git metadata')
    # Git still honors the legacy graft file even with replacement objects
    # disabled. Reject it outright, including a symlink or an empty file:
    # otherwise a root commit can be made to appear descended from BASELINE.
    raw_grafts = git(source, 'rev-parse', '--git-path', 'info/grafts').stdout
    if not raw_grafts.endswith(b'\n') or b'\n' in raw_grafts[:-1] or b'\0' in raw_grafts:
        fail('invalid git graft path')
    grafts = Path(os.fsdecode(raw_grafts[:-1]))
    if not grafts.is_absolute():
        grafts = source / grafts
    if os.path.lexists(grafts):
        fail('git graft metadata present')
    # Peeling an annotated tag to a tree or commit is not proof that the
    # selected object identity itself is a commit.
    if git(source, 'cat-file', '-t', args.candidate).stdout != b'commit\n':
        fail('candidate object is not a commit')
    if git(source, 'rev-parse', 'HEAD').stdout.decode().strip() != args.candidate:
        fail('checkout head differs from selected candidate')
    if git(source, 'rev-parse', args.candidate + '^{tree}').stdout.decode().strip() != args.candidate_tree:
        fail('candidate tree mismatch')
    if git(source, 'rev-parse', BASELINE + '^{tree}').stdout.decode().strip() != BASE_TREE:
        fail('baseline tree mismatch')
    if git(source, 'merge-base', '--is-ancestor', BASELINE, args.candidate, check=False).returncode != 0:
        fail('baseline ancestry unproved')
    changed = [os.fsdecode(p) for p in git(source, 'diff', '--name-only', '--no-renames', '-z', BASELINE, args.candidate, '--').stdout.split(b'\0') if p]
    for name in changed:
        if name not in ALLOWED_EXACT and not any(name.startswith(prefix) for prefix in ALLOWED_PREFIXES):
            fail('unauthorized delta path: ' + name)
    if not changed:
        fail('candidate has no implementation delta')
    # The two private test targets are the only authorized manifest change.
    # A path-only whitelist would also admit new dependencies or CLI targets.
    cargo_before = git(source, 'show', BASELINE + ':compiler/Cargo.toml').stdout
    cargo_after = git(source, 'show', args.candidate + ':compiler/Cargo.toml').stdout
    n1_targets = (b'\n[[test]]\nname = "bed_038_n1_emit"\n'
                  b'path = "tests/bed_038_n1_emit.rs"\n'
                  b'\n[[test]]\nname = "bed_038_n1"\n'
                  b'path = "tests/bed_038_n1.rs"\n')
    if cargo_after != cargo_before + n1_targets:
        fail('compiler manifest exceeds the two private test targets')
    raw = git(source, 'ls-tree', '-r', '-z', '--full-tree', args.candidate).stdout
    expected = {}
    for record in raw.split(b'\0'):
        if not record:
            continue
        metadata, rawpath = record.split(b'\t', 1)
        mode, kind, blob = metadata.decode('ascii').split()
        name = os.fsdecode(rawpath)
        if kind != 'blob' or mode not in ('100644', '100755') or name in expected:
            fail('unsupported tracked entry: ' + name)
        expected[name] = (mode, blob)
    expected_dirs = set()
    for name in expected:
        parent = Path(name).parent
        while parent != Path('.'):
            expected_dirs.add(parent.as_posix())
            parent = parent.parent
    seen = set()
    for path, dirs, files in os.walk(source, topdown=True, followlinks=False):
        relative = Path(path).relative_to(source)
        if relative == Path('.') and '.git' in dirs:
            if (Path(path) / '.git').is_symlink():
                fail('symlinked git metadata')
            dirs.remove('.git')
        for name in dirs:
            p = Path(path) / name
            if p.is_symlink() or not p.is_dir():
                fail('symlink or non-directory in checkout')
            if p.relative_to(source).as_posix() not in expected_dirs:
                fail('undeclared checkout directory: ' + p.relative_to(source).as_posix())
        for name in files:
            p = Path(path) / name
            rel = p.relative_to(source).as_posix()
            if rel not in expected:
                fail('undeclared checkout file: ' + rel)
            fd = os.open(p, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
            try:
                before = os.fstat(fd)
                if not stat.S_ISREG(before.st_mode):
                    fail('tracked file not regular: ' + rel)
                mode, oid = expected[rel]
                executable = bool(before.st_mode & 0o111)
                if executable != (mode == '100755'):
                    fail('tracked executable mode mismatch: ' + rel)
                permissions = stat.S_IMODE(before.st_mode)
                if permissions not in ((0o555, 0o755) if executable else (0o444, 0o644)):
                    fail('unsupported tracked permissions: ' + rel)
                if before.st_nlink != 1:
                    fail('hardlinked tracked file: ' + rel)
                h = hashlib.sha1(b'blob ' + str(before.st_size).encode() + b'\x00')
                count = 0
                while True:
                    block = os.read(fd, 1024 * 1024)
                    if not block:
                        break
                    count += len(block); h.update(block)
                after = os.fstat(fd)
                if count != before.st_size or (before.st_dev, before.st_ino, before.st_mode, before.st_mtime_ns, before.st_ctime_ns, before.st_size) != (after.st_dev, after.st_ino, after.st_mode, after.st_mtime_ns, after.st_ctime_ns, after.st_size) or h.hexdigest() != oid:
                    fail('tracked file mismatch or changed during read: ' + rel)
                seen.add(rel)
            finally:
                os.close(fd)
    if seen != set(expected):
        fail('tracked entry missing')
    if git(source, 'status', '--porcelain=v1', '--untracked-files=all').stdout:
        fail('checkout dirty')
    print(json.dumps({'status': 'PASS', 'baseline': BASELINE, 'baseline_tree': BASE_TREE,
                      'candidate': args.candidate, 'candidate_tree': args.candidate_tree,
                      'tracked_files': len(expected), 'changed_paths': changed,
                      'readonly_proven': False}, sort_keys=True, separators=(',', ':')))

if __name__ == '__main__':
    main()
