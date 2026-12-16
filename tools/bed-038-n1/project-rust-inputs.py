#!/usr/bin/env python3
"""Project and compare authenticated Rust component payloads without installation.

Rust's 1.80 installer copies each component's manifest.in file/dir entries.
This script checks those payload bytes and deterministic payload modes against an
already-provisioned root. It does not model generated installer metadata or the
complete native dependency closure. Its status is always INCOMPLETE and it never
authorizes a build. It must not execute component code.
"""
import hashlib
import io
import json
import os
from pathlib import Path
import re
import stat
import sys
import tarfile

COMPONENTS = (
    ('rustc', 'rustc', 'ef1692e3d67236868d32ef26f96f47792b1c3a3f9747bbe05c63742464307c4f'),
    ('rust-std', 'rust-std-x86_64-unknown-linux-gnu', 'c722cba93c9627e04a6a5ecc749cde9dda39f15e4d02fb6ae8d0b27e02e6488a'),
    ('cargo', 'cargo', '5602ba863f5276cfaa7ed3a8dd94d187fbd0319a1b4bbb9284e77fb6b7168a41'),
)


def clean(value):
    if not value or value.startswith('/') or any(p in ('', '.', '..') for p in value.split('/')) or '\x00' in value:
        raise ValueError('unsafe archive or installer path')
    return value


def checked_input(path, digest):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        start = os.fstat(fd)
        if not stat.S_ISREG(start.st_mode):
            raise ValueError('Rust archive must be regular')
        h = hashlib.sha256()
        while True:
            block = os.read(fd, 1024 * 1024)
            if not block:
                break
            h.update(block)
        end = os.fstat(fd)
        if (start.st_dev, start.st_ino, start.st_size, start.st_mtime_ns, start.st_ctime_ns) != (end.st_dev, end.st_ino, end.st_size, end.st_mtime_ns, end.st_ctime_ns) or h.hexdigest() != digest:
            raise ValueError('Rust archive identity mismatch')
        os.lseek(fd, 0, os.SEEK_SET)
        return fd
    except BaseException:
        os.close(fd)
        raise


def archive_payload(path, package, component, digest):
    fd = checked_input(path, digest)
    root = package + '-1.80.0-x86_64-unknown-linux-gnu'
    prefix = root + '/' + component + '/'
    controls = {root + '/components', prefix + 'manifest.in', root + '/install.sh'}
    entries, contents = {}, {}
    try:
        with os.fdopen(fd, 'rb') as stream, tarfile.open(fileobj=stream, mode='r|xz') as tar:
            for member in tar:
                name = member.name.rstrip('/')
                while name.startswith('./'):
                    name = name[2:]
                if not name:
                    continue
                clean(name)
                if name in controls:
                    if not member.isfile() or member.size > 4 * 1024 * 1024:
                        raise ValueError('invalid installer control file')
                    if name in contents:
                        raise ValueError('duplicate installer control file')
                    contents[name] = tar.extractfile(member).read(member.size + 1)
                if not name.startswith(prefix) or name == prefix + 'manifest.in':
                    continue
                rel = clean(name[len(prefix):])
                if rel in entries:
                    raise ValueError('duplicate component archive path')
                mode = member.mode & 0o7777
                if mode & 0o7000:
                    raise ValueError('special archive mode')
                if member.isdir():
                    entries[rel] = {'type': 'directory', 'source_mode': mode}
                elif member.issym():
                    entries[rel] = {'type': 'symlink', 'target': member.linkname, 'source_mode': mode}
                elif member.isfile():
                    source = tar.extractfile(member)
                    h = hashlib.sha256()
                    count = 0
                    for block in iter(lambda: source.read(1024 * 1024), b''):
                        h.update(block); count += len(block)
                        if count > 1024 * 1024 * 1024:
                            raise ValueError('component file exceeds bound')
                    if count != member.size:
                        raise ValueError('short archive entry')
                    entries[rel] = {'type': 'regular', 'size': count, 'sha256': h.hexdigest(), 'source_mode': mode}
                else:
                    raise ValueError('unsupported component archive type')
                if len(entries) > 500000:
                    raise ValueError('component path bound')
    except BaseException:
        try:
            os.close(fd)
        except OSError:
            pass
        raise
    if set(contents) != controls:
        raise ValueError('installer component controls missing')
    components = contents[root + '/components'].decode('utf-8').splitlines()
    if components != [component]:
        raise ValueError('installer component identity mismatch')
    lines = contents[prefix + 'manifest.in'].decode('utf-8').splitlines()
    if not lines:
        raise ValueError('empty component manifest')
    result = {}
    for line in lines:
        kind, sep, source = line.partition(':')
        if not sep or kind not in ('file', 'dir'):
            raise ValueError('unsupported installer manifest entry')
        source = clean(source)
        if kind == 'file':
            match = entries.get(source)
            # The installer uses cp dereferencing for individual file entries;
            # rejecting a symlink avoids guessing its target here.
            if not match or match['type'] != 'regular':
                raise ValueError('unsupported individual file source')
            selected = [(source, match)]
        else:
            match = entries.get(source)
            if not match or match['type'] != 'directory':
                raise ValueError('missing source directory')
            selected = [(n, e) for n, e in entries.items() if n == source or n.startswith(source + '/')]
        for name, entry in selected:
            if name in result:
                raise ValueError('overlapping installer manifest entries')
            projected = {k: v for k, v in entry.items() if k != 'source_mode'}
            if entry['type'] == 'directory':
                projected['mode'] = 0o755
            elif entry['type'] == 'regular':
                executable = name.startswith('bin/') if kind == 'file' else False
                projected['mode'] = 0o755 if executable or entry['source_mode'] & 0o111 else 0o644
            else:
                projected.pop('mode', None)  # symlink mode is not chmod-managed
            result[name] = projected
    installer = contents[root + '/install.sh']
    text = installer.decode('utf-8')
    def template(name):
        values = re.findall(r'^' + name + r'=[\"\']?([A-Za-z0-9._-]+)[\"\']?$', text, re.MULTILINE)
        if len(values) != 1:
            raise ValueError('ambiguous generated installer template identity')
        return values[0]
    manifest_dir = template('TEMPLATE_REL_MANIFEST_DIR')
    version = template('TEMPLATE_RUST_INSTALLER_VERSION')
    directives = []
    for line in lines:
        kind, _, source = line.partition(':')
        directives.append(kind + ':/opt/n1-rust/' + source + '\n')
    return result, {'manifest_dir': manifest_dir, 'version': version,
                    'directives': ''.join(directives).encode(),
                    'source_directives': lines, 'source_entries': entries,
                    'installer': installer, 'component': component}


def predicted_install_log(staging, package, details):
    """Prediction for the clean, collision-free 1.80 installer success path.

    This must be independently checked against the authenticated install.sh
    and actual log before any gate can rely on it.
    """
    component = details['component']
    source_root = staging + '/' + package + '-1.80.0-x86_64-unknown-linux-gnu'
    md = '/opt/n1-rust/lib/' + details['manifest_dir']
    uninstaller = md + '/uninstall.sh'
    manifest = md + '/manifest-' + component
    lines = [
        '$ umask 022 && mkdir -p "' + md + '"',
        '$ echo "' + details['version'] + '" > "' + md + '/rust-installer-version"',
        'install: creating uninstall script at ' + uninstaller,
        '$ cp ' + source_root + '/install.sh ' + uninstaller,
        "install: installing component '" + component + "'",
        '$ echo "' + component + '" >> "' + md + '/components"',
    ]
    for directive in details['source_directives']:
        kind, _, path = directive.partition(':')
        target = '/opt/n1-rust/' + path
        source = source_root + '/' + component + '/' + path
        lines.append('$ umask 022 && mkdir -p "' + str(Path(target).parent) + '"')
        lines.append('install: copying ' + ('file ' if kind == 'file' else 'directory ') + target)
        if kind == 'file':
            mode = '755' if path.startswith('bin/') or details['source_entries'][path]['source_mode'] & 0o111 else '644'
            lines.extend(('$ cp ' + source + ' ' + target, '$ chmod ' + mode + ' ' + target))
        else:
            lines.extend(('$ cp -R ' + source + ' ' + target, '$ chmod -R u+rwX,go+rX,go-w ' + target))
        lines.append('$ echo "' + kind + ':' + target + '" >> "' + manifest + '"')
    return ('\n'.join(lines) + '\n').encode()


def inspect(root, relative, expected):
    root_fd = os.open(root, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        parts = relative.split('/')
        current = root_fd
        for part in parts[:-1]:
            following = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=current)
            if current != root_fd:
                os.close(current)
            current = following
        try:
            observed = os.stat(parts[-1], dir_fd=current, follow_symlinks=False)
            kind = expected['type']
            if kind == 'symlink':
                if not stat.S_ISLNK(observed.st_mode) or os.readlink(parts[-1], dir_fd=current) != expected['target']:
                    raise ValueError('symlink mismatch')
            elif kind == 'directory':
                if not stat.S_ISDIR(observed.st_mode) or stat.S_IMODE(observed.st_mode) != expected['mode']:
                    raise ValueError('directory mismatch')
            else:
                fd = os.open(parts[-1], os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=current)
                try:
                    before = os.fstat(fd)
                    if not stat.S_ISREG(before.st_mode) or stat.S_IMODE(before.st_mode) != expected['mode'] or before.st_size != expected['size']:
                        raise ValueError('file type, mode or size mismatch')
                    h = hashlib.sha256()
                    while True:
                        block = os.read(fd, 1024 * 1024)
                        if not block:
                            break
                        h.update(block)
                    after = os.fstat(fd)
                    if (before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns, before.st_ctime_ns) != (after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns, after.st_ctime_ns) or h.hexdigest() != expected['sha256']:
                        raise ValueError('file content or stability mismatch')
                finally:
                    os.close(fd)
        finally:
            if current != root_fd:
                os.close(current)
    finally:
        os.close(root_fd)


def main():
    if len(sys.argv) != 4:
        raise ValueError('expected Rust archive directory, installed /opt/n1-rust, and installer staging path')
    archive_dir, root = map(Path, sys.argv[1:3])
    staging = sys.argv[3]
    if not re.fullmatch(r'/work/n1/tmp/rust-components\.[A-Za-z0-9]{8}', staging):
        raise ValueError('unexpected installer staging identity')
    combined = {}
    metadata = {}
    for package, component, digest in COMPONENTS:
        name = package + '-1.80.0-x86_64-unknown-linux-gnu.tar.xz'
        projected, details = archive_payload(archive_dir / name, package, component, digest)
        overlap = set(combined) & set(projected)
        # Shared parent directories are expected when independently copied; all
        # other collisions require modeling installer backup/replacement effects.
        for path in overlap:
            if combined[path] != projected[path] or projected[path]['type'] != 'directory':
                raise ValueError('installer payload collision requires analysis')
        combined.update(projected)
        md = 'lib/' + details['manifest_dir']
        group = metadata.setdefault(md, {'components': [], 'versions': set(), 'uninstaller': None})
        group['components'].append(component)
        group['versions'].add(details['version'])
        group['uninstaller'] = details['installer']
        group['log'] = predicted_install_log(staging, package, details)
        manifest = details['directives']
        target = md + '/manifest-' + component
        if target in combined:
            raise ValueError('installer manifest collides with payload')
        combined[target] = {'type': 'regular', 'mode': 0o644, 'size': len(manifest),
                            'sha256': hashlib.sha256(manifest).hexdigest()}
    for md, group in metadata.items():
        if len(group['versions']) != 1:
            raise ValueError('installer version collision requires analysis')
        generated = {
            md + '/components': ''.join(x + '\n' for x in group['components']).encode(),
            md + '/rust-installer-version': (next(iter(group['versions'])) + '\n').encode(),
            md + '/uninstall.sh': group['uninstaller'],
            md + '/install.log': group['log'],
        }
        for name, data in generated.items():
            if name in combined:
                raise ValueError('installer metadata collides with payload')
            combined[name] = {'type': 'regular', 'mode': 0o755 if name.endswith('/uninstall.sh') else 0o644,
                              'size': len(data), 'sha256': hashlib.sha256(data).hexdigest()}
    # Installer mkdir -p creates any missing parents at umask 022.
    for path in list(combined):
        parent = Path(path).parent
        while parent != Path('.'):
            name = parent.as_posix()
            item = combined.setdefault(name, {'type': 'directory', 'mode': 0o755})
            if item['type'] != 'directory':
                raise ValueError('non-directory installation ancestor')
            parent = parent.parent
    for path, expected in sorted(combined.items()):
        inspect(root, path, expected)
    actual = set()
    for directory, subdirs, files in os.walk(root, followlinks=False):
        for name in subdirs + files:
            rel = (Path(directory) / name).relative_to(root).as_posix()
            if rel in actual:
                raise ValueError('duplicate installed path')
            actual.add(rel)
    if actual != set(combined):
        raise ValueError('unexpected or missing Rust installation path')
    print(json.dumps({'schema': 'n1-rust-payload-projection-v1', 'status': 'INCOMPLETE',
                      'reason': 'installer log prediction requires validation; recursive dependencies and immutable-root proof remain required',
                      'payload_path_count': len(combined),
                      'paths': combined}, sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except Exception as exc:
        print('Rust payload projection failed:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
