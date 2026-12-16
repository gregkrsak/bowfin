#!/usr/bin/env python3
"""Derive an explicitly provisional ELF DT_NEEDED dependency graph.

Every parsed ELF byte sequence must match its supplied parent/deb or Rust
payload projection. All candidate providers are derived from projected paths;
ambiguity, a missing provider or unsupported ELF rejects. This DOES NOT resolve
ld.so.cache/RPATH precedence, prove real loader selection, or authorize entry.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import struct
import sys

SEEDS = (
    'opt/n1-rust/bin/rustc', 'opt/n1-rust/bin/cargo',
    'usr/bin/gcc-14', 'usr/lib/gcc/x86_64-linux-gnu/14/cc1',
    'usr/lib/gcc/x86_64-linux-gnu/14/collect2',
    'usr/bin/opt-18', 'usr/bin/llc-18',
    'usr/bin/x86_64-linux-gnu-as', 'usr/bin/x86_64-linux-gnu-ld',
    'usr/bin/x86_64-linux-gnu-ar', 'usr/bin/readelf', 'usr/bin/objdump',
)


def normalize(parts):
    result = []
    for part in parts:
        if part in ('', '.'):
            continue
        if part == '..':
            if not result:
                raise ValueError('link escapes projected root')
            result.pop()
        else:
            result.append(part)
    return result


def resolve(name, projection, root=None):
    parts = normalize(name.split('/'))
    seen = set()
    while True:
        for i in range(1, len(parts) + 1):
            prefix = '/'.join(parts[:i])
            entry = projection.get(prefix)
            if entry is not None and entry.get('type') == 'symlink':
                if prefix in seen or len(seen) >= 40:
                    raise ValueError('symlink cycle or depth')
                seen.add(prefix)
                target = entry.get('target')
                if not isinstance(target, str) or '\x00' in target:
                    raise ValueError('invalid projected symlink')
                if root is not None:
                    actual = root / prefix
                    if not stat.S_ISLNK(actual.lstat().st_mode) or os.readlink(actual) != target:
                        raise ValueError('projected symlink changed or mismatched')
                parts = normalize(([] if target.startswith('/') else parts[:i-1]) + target.split('/') + parts[i:])
                break
        else:
            result = '/'.join(parts)
            if projection.get(result, {}).get('type') != 'regular':
                raise ValueError('projected path does not resolve to a regular file')
            return result


def read_projected(root, name, projection):
    resolved = resolve(name, projection, root)
    expected = projection[resolved]
    fd = os.open(root, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        parts = resolved.split('/')
        for part in parts[:-1]:
            next_fd = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=fd)
            os.close(fd)
            fd = next_fd
        file_fd = os.open(parts[-1], os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=fd)
        try:
            before = os.fstat(file_fd)
            if (not stat.S_ISREG(before.st_mode) or stat.S_IMODE(before.st_mode) != expected.get('mode')
                    or before.st_size != expected.get('size') or before.st_size > 512 * 1024 * 1024):
                raise ValueError('projected ELF file type or size mismatch')
            chunks = []
            remaining = before.st_size
            while remaining:
                block = os.read(file_fd, min(1024 * 1024, remaining))
                if not block:
                    raise ValueError('short projected ELF file')
                chunks.append(block)
                remaining -= len(block)
            if os.read(file_fd, 1):
                raise ValueError('projected ELF file grew while reading')
            after = os.fstat(file_fd)
            data = b''.join(chunks)
            if ((before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns, before.st_ctime_ns) !=
                    (after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns, after.st_ctime_ns)
                    or len(data) != before.st_size or hashlib.sha256(data).hexdigest() != expected.get('sha256')):
                raise ValueError('projected ELF bytes changed or mismatch')
            return resolved, data
        finally:
            os.close(file_fd)
    finally:
        os.close(fd)


def parse_elf(data):
    if len(data) < 64:
        raise ValueError('short ELF')
    h = struct.unpack_from('<16sHHIQQQIHHHHHH', data)
    if h[0][:6] != b'\x7fELF\x02\x01' or h[2] != 62 or h[9] != 56 or h[10] > 4096:
        raise ValueError('unsupported ELF format')
    phoff, phnum = h[5], h[10]
    if phoff + phnum * 56 > len(data):
        raise ValueError('ELF program header bounds')
    loads, dynamic, interp = [], None, None
    for i in range(phnum):
        typ, flags, offset, vaddr, paddr, filesz, memsz, align = struct.unpack_from('<IIQQQQQQ', data, phoff + 56*i)
        if offset + filesz > len(data):
            raise ValueError('ELF segment bounds')
        if typ == 1:
            loads.append((vaddr, filesz, offset))
        elif typ == 2:
            if dynamic is not None:
                raise ValueError('multiple dynamic segments')
            dynamic = (offset, filesz)
        elif typ == 3:
            if interp is not None:
                raise ValueError('multiple ELF interpreters')
            raw = data[offset:offset+filesz]
            if not raw.endswith(b'\0') or b'\0' in raw[:-1]:
                raise ValueError('malformed ELF interpreter')
            interp = raw[:-1].decode('ascii')
    if dynamic is None:
        return {'interpreter': interp, 'needed': [], 'rpath': None, 'runpath': None}
    offset, size = dynamic
    if size % 16:
        raise ValueError('unaligned dynamic section')
    tags = []
    for pos in range(offset, offset + size, 16):
        tag, val = struct.unpack_from('<qQ', data, pos)
        if tag == 0:
            break
        tags.append((tag, val))
    else:
        raise ValueError('unterminated dynamic section')
    def once(tag):
        values = [v for t, v in tags if t == tag]
        if len(values) > 1:
            raise ValueError('duplicate dynamic string table metadata')
        return values[0] if values else None
    strtab, strsz = once(5), once(10)
    strings = [v for t, v in tags if t in (1, 15, 29)]
    if strings and (strtab is None or strsz is None):
        raise ValueError('missing dynamic string table')
    table = b''
    if strtab is not None:
        matches = [(off + (strtab - addr), count - (strtab - addr)) for addr, count, off in loads
                   if addr <= strtab < addr + count]
        if len(matches) != 1 or strsz is None or strsz > matches[0][1]:
            raise ValueError('dynamic string table mapping')
        start = matches[0][0]
        table = data[start:start + strsz]
    def string(index):
        if index >= len(table):
            raise ValueError('dynamic string index')
        end = table.find(b'\0', index)
        if end < 0:
            raise ValueError('unterminated dynamic string')
        return table[index:end].decode('ascii')
    needed = [string(v) for t, v in tags if t == 1]
    if len(needed) != len(set(needed)):
        raise ValueError('duplicate needed entry')
    paths = {tag: [string(v) for t, v in tags if t == tag] for tag in (15, 29)}
    if any(len(values) > 1 for values in paths.values()):
        raise ValueError('multiple dynamic search path tags')
    return {'interpreter': interp, 'needed': needed,
            'rpath': paths[15][0] if paths[15] else None,
            'runpath': paths[29][0] if paths[29] else None}


def main():
    if len(sys.argv) != 4:
        raise ValueError('expected provisioned root, archive projection JSON and Rust payload projection JSON')
    root = Path(sys.argv[1])
    archive = json.loads(Path(sys.argv[2]).read_text())
    rust = json.loads(Path(sys.argv[3]).read_text())
    if archive.get('schema') != 'n1-parent-deb-projection-v1' or rust.get('schema') != 'n1-rust-payload-projection-v1':
        raise ValueError('projection schema mismatch')
    projection = dict(archive['paths'])
    for name, item in rust['paths'].items():
        projected_name = 'opt/n1-rust/' + name
        if projected_name in projection:
            raise ValueError('overlapping archive and Rust paths')
        projection[projected_name] = item
    by_basename = {}
    for name, entry in projection.items():
        if entry.get('type') in ('regular', 'symlink'):
            by_basename.setdefault(name.rsplit('/', 1)[-1], []).append(name)
    pending = list(SEEDS)
    graph = {}
    missing = []
    ambiguous = {}
    while pending:
        raw_name = pending.pop()
        try:
            canonical, data = read_projected(root, raw_name, projection)
            if canonical in graph:
                continue
            details = parse_elf(data)
            details['sha256'] = hashlib.sha256(data).hexdigest()
            graph[canonical] = details
            if details['interpreter']:
                pending.append(details['interpreter'].lstrip('/'))
            for needed in details['needed']:
                if not re.fullmatch(r'[A-Za-z0-9._+\-]+', needed):
                    raise ValueError('unsupported needed name')
                candidates = set()
                for path in by_basename.get(needed, []):
                    try:
                        candidates.add(resolve(path, projection))
                    except ValueError:
                        pass
                if not candidates:
                    missing.append({'requester': canonical, 'needed': needed})
                elif len(candidates) > 1:
                    ambiguous.setdefault(needed, sorted(candidates))
                else:
                    pending.extend(candidates)
        except (FileNotFoundError, ValueError) as exc:
            missing.append({'path': raw_name, 'reason': str(exc)})
    print(json.dumps({'schema': 'n1-provisional-elf-graph-v1', 'status': 'INCOMPLETE',
                      'reason': 'candidate-name graph does not establish actual loader/cache/rpath resolution or final executable closure',
                      'graph': graph, 'missing_or_rejected': missing, 'ambiguous': ambiguous},
                     sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except Exception as exc:
        print('ELF dependency projection failed:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
