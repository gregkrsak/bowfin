#!/usr/bin/env python3
"""Strict P1 byte-association checks; never native-entry authority.

P1 is external to the executable, avoiding self-hash recursion. Its own hash
must be supplied from a separately authenticated, read-only evidence record.
The checked P0/plan still require the Rust coordinator's independent original
approval and plan validation. Relocation and rooted-call proofs remain separate.
"""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import stat
import struct
import sys

HERE = Path(__file__).resolve().parent


def load(name, file):
    spec = importlib.util.spec_from_file_location(name, HERE / file)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


PLAN = load('n1_p1_command_plan', 'n1-command-plan.py')
ENTRY = load('n1_p1_entry_proof', 'prove-entry-bytes.py')
SELECT = load('n1_p1_cargo_selection', 'select-test-executable.py')
ROOT_IDS = {'compute': 2, 'trap': 3, 'short': 4, 'wide_trap': 6}
ROUTE_IDS = {'llvm': 1, 'c': 2}
SCHEDULE = (88, 136, 48, 64, 56, 24, 40, 48)
MATERIAL_SHA = '4a731aca7e4fedf44c15ab8c650eb721c48471c0812bf5ce3aa578e24b182368'
HASH = re.compile(r'[0-9a-f]{64}\Z')
COMMIT = re.compile(r'[0-9a-f]{40}\Z')


def unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError('duplicate P1 JSON field')
        result[key] = value
    return result


def parse_p1(raw):
    # P1 contains only the fixed ASCII paths, argv/environment, symbols and
    # hashes. Escaped strings are deliberately outside this shared Rust/Python
    # subset; raw diagnostics and generated source are separate artifacts.
    if b'\\' in raw:
        raise ValueError('escaped P1 string')
    def invalid_constant(_value):
        raise ValueError('non-JSON P1 numeric constant')
    return json.loads(raw.decode('ascii', 'strict'), object_pairs_hook=unique,
                      parse_constant=invalid_constant)


def exact_keys(value, expected):
    if not isinstance(value, dict) or set(value) != set(expected):
        raise ValueError('P1 field inventory')


def read_at(root, logical, limit, expected_uid=0, expected_gid=0):
    if (not isinstance(logical, str) or not logical.startswith('/') or '\x00' in logical or
            any(part in ('', '.', '..') for part in logical[1:].split('/'))):
        raise ValueError('P1 artifact path')
    fd = os.open(root, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        parts = logical[1:].split('/')
        for part in parts[:-1]:
            following = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=fd)
            os.close(fd); fd = following
        child = os.open(parts[-1], os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=fd)
        try:
            before = os.fstat(child)
            if (not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or before.st_size > limit or
                    before.st_uid != expected_uid or before.st_gid != expected_gid or
                    stat.S_IMODE(before.st_mode) & 0o7022):
                raise ValueError('P1 artifact type, owner, permissions, link count or size')
            chunks = []
            remaining = before.st_size
            while remaining:
                data = os.read(child, min(1048576, remaining))
                if not data:
                    raise ValueError('short P1 artifact')
                chunks.append(data)
                remaining -= len(data)
            if os.read(child, 1):
                raise ValueError('P1 artifact grew while reading')
            after = os.fstat(child)
            raw = b''.join(chunks)
            keys = ('st_dev', 'st_ino', 'st_mode', 'st_uid', 'st_gid', 'st_nlink', 'st_size', 'st_mtime_ns', 'st_ctime_ns')
            if any(getattr(before, key) != getattr(after, key) for key in keys) or len(raw) != before.st_size:
                raise ValueError('P1 artifact changed while reading')
            return raw
        finally:
            os.close(child)
    finally:
        os.close(fd)


def identity(meta, expected_path, raw):
    exact_keys(meta, ('path', 'size', 'sha256'))
    if (meta['path'] != expected_path or type(meta['size']) is not int or meta['size'] != len(raw) or
            not isinstance(meta['sha256'], str) or not HASH.fullmatch(meta['sha256']) or
            meta['sha256'] != hashlib.sha256(raw).hexdigest()):
        raise ValueError('P1 artifact identity mismatch')


def check_p0(raw, plan, root, route, variant):
    ENTRY.entry_name(root, route, variant)
    if (len(raw) != 180 or raw[:8] != b'BWN1PRD1' or struct.unpack_from('<I', raw, 8)[0] != 1 or
            struct.unpack_from('<I', raw, 12)[0] != ROOT_IDS[root] or
            raw[16] != (1 if variant == 'normal' else 2) or
            raw[17:49] != hashlib.sha256(plan).digest() or raw[113] != 1 or
            raw[114] != ROUTE_IDS[route] or raw[115] != 1 or
            struct.unpack_from('<8Q', raw, 116) != SCHEDULE):
        raise ValueError('P0 record does not bind the selected plan, root, entry or route')
    return {'fixture': raw[49:81].hex(), 'contract': raw[81:113].hex(),
            'plan': raw[17:49].hex(), 'product': hashlib.sha256(raw).hexdigest()}


def check(record, root_dir, candidate, tree, profile, expected_p1_sha, p1_raw, executable):
    exact_keys(record, ('schema', 'candidate', 'tree', 'profile', 'material_sha256',
                        'toolchain_observation_sha256', 'emit_argv', 'emit_environment',
                        'link_argv', 'link_environment', 'cargo_json', 'executable', 'entries'))
    if (record['schema'] != 'n1-p1-bindings-v1' or record['candidate'] != candidate or
            record['tree'] != tree or record['profile'] != profile or record['material_sha256'] != MATERIAL_SHA or
            not isinstance(record['toolchain_observation_sha256'], str) or
            not HASH.fullmatch(record['toolchain_observation_sha256']) or
            not HASH.fullmatch(expected_p1_sha) or hashlib.sha256(p1_raw).hexdigest() != expected_p1_sha):
        raise ValueError('P1 candidate, toolchain or external digest association')
    commands = PLAN.command(profile)['commands']
    emit = next(row for row in commands if row['phase'] == 'emit')
    link = next(row for row in commands if row['phase'] == 'link-no-run')
    if (record['emit_argv'] != emit['argv'] or record['emit_environment'] != emit['environment'] or
            record['link_argv'] != link['argv'] or record['link_environment'] != link['environment']):
        raise ValueError('P1 producer or link command drift')
    cargo_profile = 'debug' if profile == 'dev' else 'release'
    pattern = rf'/work/target/{profile}/x86_64-unknown-linux-gnu/{cargo_profile}/deps/bed_038_n1-[0-9a-f]{{16,64}}'
    if not isinstance(executable, str) or not re.fullmatch(pattern, executable):
        raise ValueError('P1 executable selection')
    cargo_path = f'/work/n1/{profile}/cargo-test.jsonl'
    cargo_raw = read_at(root_dir, cargo_path, SELECT.MAX_JSON)
    identity(record['cargo_json'], cargo_path, cargo_raw)
    if SELECT.select(cargo_raw, profile) != executable:
        raise ValueError('P1 executable is not the unique Cargo JSON selection')
    executable_raw = read_at(root_dir, executable, 1024 * 1024 * 1024)
    identity(record['executable'], executable, executable_raw)
    final = ENTRY.parse(executable_raw, 3)
    entries = record['entries']
    if not isinstance(entries, list) or len(entries) != 10:
        raise ValueError('P1 entry count')
    expected = {(root, route, 'normal') for root in ROOT_IDS for route in ROUTE_IDS}
    expected |= {('short', route, 'short_rhs_control') for route in ROUTE_IDS}
    seen = set(); descriptors = set(); short_objects = {}; checks = []; spans = {}; entry_addresses = {}; root_contracts = {}
    for item in entries:
        exact_keys(item, ('root', 'route', 'variant', 'entry', 'plan', 'product', 'source', 'intermediate', 'object',
                          'producer_argv', 'producer_environment'))
        root, route, variant = item['root'], item['route'], item['variant']
        key = (root, route, variant)
        if key not in expected or key in seen or item['entry'] != ENTRY.entry_name(root, route, variant):
            raise ValueError('P1 entry identity or uniqueness')
        seen.add(key)
        prefix = f'/work/n1/{profile}/{root}.{route}'
        plan_path = prefix + '.plan.bin'
        product_path = prefix + '.' + variant + '.product.bin'
        source_path = f'/work/n1/{profile}/{root}.generated.' + ('ll' if route == 'llvm' else 'c')
        object_path = prefix + '.o'
        plan_raw = read_at(root_dir, plan_path, 65536)
        product_raw = read_at(root_dir, product_path, 65536)
        source_raw = read_at(root_dir, source_path, 64 * 1024 * 1024)
        object_raw = read_at(root_dir, object_path, 256 * 1024 * 1024)
        for meta, path, raw in ((item['plan'], plan_path, plan_raw), (item['product'], product_path, product_raw),
                                (item['source'], source_path, source_raw), (item['object'], object_path, object_raw)):
            identity(meta, path, raw)
        if route == 'llvm':
            intermediate_path = f'/work/n1/{profile}/{root}.optimized.ll'
            intermediate_raw = read_at(root_dir, intermediate_path, 64 * 1024 * 1024)
            identity(item['intermediate'], intermediate_path, intermediate_raw)
            intermediate_digest = item['intermediate']['sha256']
        else:
            if item['intermediate'] is not None:
                raise ValueError('C entry cannot have an LLVM intermediate')
            intermediate_digest = None
        association = check_p0(product_raw, plan_raw, root, route, variant)
        contract = (association['fixture'], association['contract'])
        if root_contracts.setdefault(root, contract) != contract:
            raise ValueError('root fixture or contract differs across routes or controls')
        if association['product'] in descriptors:
            raise ValueError('P0 descriptor reused across entries')
        descriptors.add(association['product'])
        phases = ('llvm-opt', 'llvm-llc') if route == 'llvm' else ('c-gcc',)
        expected_commands = [row['argv'] for row in commands if row.get('root') == root and row['phase'] in phases]
        if item['producer_argv'] != expected_commands:
            raise ValueError('P1 route producer argv')
        if item['producer_environment'] != emit['environment']:
            raise ValueError('P1 route producer environment')
        if root == 'short':
            combined = (item['source']['sha256'], intermediate_digest, item['object']['sha256'], item['plan']['sha256'])
            previous = short_objects.setdefault(route, combined)
            if previous != combined:
                raise ValueError('short control is not in the same source/object/plan')
        proof = ENTRY.prove(ENTRY.parse(object_raw, 1), final, root, route, variant)
        if type(proof.get('entry_value')) is not int or proof['entry_value'] < 0:
            raise ValueError('missing linked entry address')
        entry_addresses[key] = proof['entry_value']
        if proof['status'] in ('SECTION_BYTES_ONLY', 'SECTION_RELOCATIONS_VERIFIED_ONLY'):
            span = (proof['final_section'], proof['final_section_offset'], proof['object_section_size'])
            if object_path in spans and spans[object_path] != span:
                raise ValueError('shared object maps inconsistently into the executable')
            for other_path, other in spans.items():
                if (other_path != object_path and other[0] == span[0] and
                        max(other[1], span[1]) < min(other[1] + other[2], span[1] + span[2])):
                    raise ValueError('different object sections overlap in the executable')
            spans[object_path] = span
        checks.append({'root': root, 'route': route, 'variant': variant, 'entry': item['entry'],
                       'association': association, 'entry_proof': proof})
    if seen != expected:
        raise ValueError('P1 entry inventory')
    for route in ROUTE_IDS:
        normal = ('short', route, 'normal'); control = ('short', route, 'short_rhs_control')
        if normal in entry_addresses and control in entry_addresses and entry_addresses[normal] == entry_addresses[control]:
            raise ValueError('short control aliases the normal entry')
    return {'status': 'INCOMPLETE', 'partial_checks': 'P1_BYTES_ONLY', 'candidate': candidate,
            'tree': tree, 'profile': profile, 'p1_sha256': expected_p1_sha, 'entries': checks,
            'remaining': 'independent approval and plan validation, authenticated toolchain and P1 custody, '
                         'relocation-aware object-to-entry and rooted-call proof, coordinator consumption'}


def main():
    if len(sys.argv) != 8:
        raise ValueError('expected root, P1 path, candidate, tree, profile, P1 digest and selected executable')
    root_dir, path, candidate, tree, profile, digest, executable = sys.argv[1:]
    if (root_dir != '/work/n1/runtime-root' or profile not in ('dev', 'release') or
            not COMMIT.fullmatch(candidate) or not COMMIT.fullmatch(tree) or
            path != f'/work/n1/{profile}/auth/product-bindings.json'):
        raise ValueError('P1 command scope')
    raw = read_at(root_dir, path, 8 * 1024 * 1024)
    value = parse_p1(raw)
    print(json.dumps(check(value, root_dir, candidate, tree, profile, digest, raw, executable),
                     sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError, TypeError, KeyError, UnicodeError, json.JSONDecodeError, struct.error) as exc:
        print('P1 binding check incomplete:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
