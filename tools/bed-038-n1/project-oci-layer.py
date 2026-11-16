#!/usr/bin/env python3
"""Project only the pinned OCI layer before selected-root extraction.

The extracted root and live toolchain are not qualified by this file. In
particular this projection is not permission to enter the N1 matrix.
"""
import importlib.util
import json
from pathlib import Path
import sys
import tarfile
import os

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location('n1_archive_projection', HERE / 'project-archive-paths.py')
archive = importlib.util.module_from_spec(spec)
spec.loader.exec_module(archive)


def check_projection(projection):
    # The checkout mount pre-exists the layer application and must not be an
    # archive target, hard-link target, or descendant of an archive symlink.
    checkout = 'work/bowfin'
    for name, entry in projection.items():
        if name == checkout or name.startswith(checkout + '/'):
            raise ValueError('OCI layer targets the frozen checkout')
        if name == 'work' and entry['type'] != 'directory':
            raise ValueError('OCI layer obscures checkout ancestor')
        target = entry.get('hardlink_target')
        if target == checkout or isinstance(target, str) and target.startswith(checkout + '/'):
            raise ValueError('OCI hard link targets the frozen checkout')
    links = {name for name, entry in projection.items() if entry['type'] == 'symlink'}
    for name in projection:
        parts = name.split('/')
        if any('/'.join(parts[:index]) in links for index in range(1, len(parts))):
            raise ValueError('OCI member traverses a projected symlink')


def inspect(layer):
    projection, owners = {}, {}
    fd, before = archive.checked_layer(layer)
    try:
        with os.fdopen(os.dup(fd), 'rb') as stream, tarfile.open(fileobj=stream, mode='r:gz') as tar:
            archive.add_tar(tar, projection, 'oci-layer', owners)
        archive.recheck_layer(fd, before)
    finally:
        os.close(fd)
    check_projection(projection)
    return {'schema': 'n1-selected-oci-layer-projection-v1', 'status': 'OCI_PROJECTION_ONLY',
            'layer_size': archive.LAYER_SIZE, 'layer_sha256': archive.LAYER_SHA,
            'paths': projection, 'owners': owners,
            'reason': 'actual extracted root and live toolchain remain unverified'}


def main():
    if len(sys.argv) != 2 or sys.argv[1] != '/work/n1/tmp/oci-parent/layer.tar.gz':
        raise ValueError('unexpected OCI layer path')
    print(json.dumps(inspect(Path(sys.argv[1])), sort_keys=True, separators=(',', ':')))
    return 0


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError, tarfile.TarError) as exc:
        print('OCI layer projection rejected:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
