#!/usr/bin/env python3
"""Actions-only selected-base deb projection in the same-checkout chroot.

This runs the pinned OCI parent's dpkg-deb as a stream decoder; it does not
install packages or authorize a build. Source/loader continuity, Rust and
complete provisioned-root reconciliation remain separate incomplete gates.
"""
import csv
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import socket
import sys
import tarfile

HOST_ROOT = Path('/work/n1/runtime-root')
HOST_SOURCE = HOST_ROOT / 'work/bowfin'
DEBS = HOST_ROOT / 'work/n1/tmp/materials/ubuntu'
LAYER = Path('/work/n1/tmp/oci-parent/layer.tar.gz')
HERE = Path(__file__).resolve().parent
EVIDENCE = Path('/work/n1/orchestration/evidence')


def module(name, filename):
    spec = importlib.util.spec_from_file_location(name, HERE / filename)
    result = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(result)
    return result


ARCHIVE = module('n1_fa1_archive', 'project-archive-paths.py')
OCI = module('n1_fa1_oci', 'project-oci-layer.py')
HELPERS = module('n1_fa1_deb_helpers', 'fa1-oci-helpers.py')
SOURCE = module('n1_fa1_deb_source', 'verify-source-export.py')
PLAN = module('n1_fa1_deb_plan', 'n1-command-plan.py')
SUPERVISED = module('n1_fa1_deb_supervised', 'fa1-deb-supervised.py')


def stream_deb(path, projection, origin, owners, evidence):
    if (path != '/work/n1/tmp/materials/ubuntu/' + origin or
            not ARCHIVE.re.fullmatch(r'[A-Za-z0-9.+~_%:-]+\.deb', origin) or
            not evidence.name.isdecimal()):
        raise ValueError('deb stream association')
    return SUPERVISED.observe(int(evidence.name), origin, projection, owners)


def main():
    if len(sys.argv) != 1 or dict(os.environ) != PLAN.ENV or os.getcwd() != str(HOST_SOURCE):
        raise ValueError('FA1 deb projection command context')
    HELPERS.require_no_mount_capability()
    prior_net = HELPERS.bounded(EVIDENCE / 'fa1-host-network-namespace.txt', 128).decode('ascii', 'strict').strip()
    current_net = os.readlink('/proc/self/ns/net')
    if (not ARCHIVE.re.fullmatch(r'net:\[[0-9]+\]', prior_net) or
            not ARCHIVE.re.fullmatch(r'net:\[[0-9]+\]', current_net) or current_net == prior_net or
            socket.if_nameindex() != [(1, 'lo')]):
        raise ValueError('deb projection network namespace or interface mismatch')
    routes = HELPERS.proc_text('/proc/self/net/route', 65536, 'ascii').splitlines()
    if not routes or any(line.strip() for line in routes[1:]):
        raise ValueError('deb projection IPv4 route')
    setup = json.loads(HELPERS.bounded(EVIDENCE / 'fa1-checkout-mount.json', 65536), object_pairs_hook=HELPERS.unique)
    if setup.get('status') != 'CHECKOUT_SETUP_ONLY':
        raise ValueError('FA1 checkout setup')
    HELPERS.source_mount(setup)
    SOURCE.verify(HOST_SOURCE, EVIDENCE / 'source-manifest.tsv', setup['manifest_sha256'],
                  setup['candidate'], setup['candidate_tree'])
    expected_layer = OCI.inspect(LAYER)
    projection = expected_layer['paths']; owners = expected_layer['owners']
    # The selected decoder is derived from the fixed parent, not discovered
    # from the produced build or the host toolchain.
    decoder = projection.get('usr/bin/dpkg-deb')
    if not decoder or decoder.get('type') != 'regular':
        raise ValueError('selected OCI decoder missing')
    ARCHIVE.regular_bytes(HOST_ROOT / 'usr/bin/dpkg-deb', decoder['size'], decoder['sha256'])
    inventory = HERE / 'N1-TL1-archives.tsv'
    ARCHIVE.regular_bytes(inventory, sha=ARCHIVE.TABLE_SHA)
    rows = list(csv.DictReader(io.StringIO(inventory.read_text(encoding='ascii')), delimiter='\t'))
    names = [r['archive'] for r in rows]
    if (len(rows) != 55 or sum(int(r['bytes']) for r in rows) != 127280630 or
            names != sorted(set(names), key=lambda n: n.encode('ascii')) or set(os.listdir(DEBS)) != set(names)):
        raise ValueError('selected deb inventory')
    evidence = EVIDENCE / 'fa1-deb-projection'
    evidence.mkdir(mode=0o755, parents=False, exist_ok=False)
    commands = EVIDENCE / 'command-records'
    commands.mkdir(mode=0o755, parents=False, exist_ok=False)
    records = []
    for index, row in enumerate(rows):
        name = row['archive']
        if '/' in name or not ARCHIVE.re.fullmatch(r'[A-Za-z0-9.+~_%:-]+\.deb', name):
            raise ValueError('unsafe deb archive name')
        local = DEBS / name
        size, digest = int(row['bytes']), row['sha256']
        ARCHIVE.regular_bytes(local, size, digest)
        record = stream_deb('/work/n1/tmp/materials/ubuntu/' + name, projection, name, owners,
                            evidence / f'{index:02d}')
        ARCHIVE.regular_bytes(local, size, digest)
        record.update({'archive': name, 'archive_size': size, 'archive_sha256': digest})
        records.append(record)
    ARCHIVE.regular_bytes(HOST_ROOT / 'usr/bin/dpkg-deb', decoder['size'], decoder['sha256'])
    HELPERS.source_mount(setup)
    SOURCE.verify(HOST_SOURCE, EVIDENCE / 'source-manifest.tsv', setup['manifest_sha256'],
                  setup['candidate'], setup['candidate_tree'])
    for path, digest in ARCHIVE.EXPECTED.items():
        item = projection.get(path)
        if not item or item.get('type') != 'regular' or item.get('sha256') != digest:
            raise ValueError('frozen selected input mismatch: ' + path)
    result = {'schema': 'n1-fa1-parent-deb-projection-v1', 'status': 'INCOMPLETE',
                      'candidate': setup['candidate'], 'candidate_tree': setup['candidate_tree'],
                      'network_namespace': current_net, 'interfaces': [[1, 'lo']],
                      'decoder': {'path': '/usr/bin/dpkg-deb', 'size': decoder['size'], 'sha256': decoder['sha256']},
                      'deb_streams': records, 'owners': owners, 'paths': projection,
                      'remaining': 'selected-base loader resolution, source/command continuity, Rust and installed-root comparison'}
    payload = (json.dumps(result, sort_keys=True, separators=(',', ':')) + '\n').encode('utf-8')
    if len(payload) > 256 * 1024 * 1024:
        raise ValueError('deb projection evidence exceeds bound')
    result_path = evidence / 'result.json'
    fd = os.open(result_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC, 0o644)
    with os.fdopen(fd, 'wb') as out:
        out.write(payload)
        out.flush()
        os.fsync(out.fileno())
    print(json.dumps({'status': 'INCOMPLETE', 'projection_path': str(result_path),
                      'projection_bytes': len(payload), 'projection_sha256': hashlib.sha256(payload).hexdigest(),
                      'reason': result['remaining']}, sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, TypeError, tarfile.TarError, json.JSONDecodeError) as exc:
        print('FA1 deb projection incomplete:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
