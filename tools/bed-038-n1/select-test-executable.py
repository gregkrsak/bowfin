#!/usr/bin/env python3
"""Select the single FC6 matrix executable from retained Cargo JSON.

This is a parsing boundary, not a native-entry grant. The caller must bind the
JSON to the selected candidate and build, authenticate the executable bytes,
and complete material, source-custody, imports and rooted-call checks.
"""
import argparse
import json
from pathlib import Path
import re
import sys

MAX_JSON = 64 * 1024 * 1024
MAX_LINE = 4 * 1024 * 1024


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError('duplicate Cargo JSON key')
        result[key] = value
    return result


def invalid_constant(_value):
    raise ValueError('invalid Cargo JSON numeric constant')


def select(data, profile):
    if len(data) > MAX_JSON or not data.endswith(b'\n'):
        raise ValueError('Cargo JSON exceeds bound or lacks final newline')
    matches = []
    for raw in data.splitlines():
        if len(raw) > MAX_LINE:
            raise ValueError('Cargo JSON line exceeds bound')
        try:
            obj = json.loads(raw, object_pairs_hook=unique_object, parse_constant=invalid_constant)
        except (UnicodeDecodeError, json.JSONDecodeError, RecursionError) as exc:
            raise ValueError('malformed Cargo JSON') from exc
        if not isinstance(obj, dict):
            raise ValueError('Cargo record is not an object')
        if obj.get('reason') == 'compiler-artifact':
            target = obj.get('target')
            if not isinstance(target, dict) or not isinstance(target.get('name'), str):
                raise ValueError('malformed Cargo artifact target')
            if target['name'] == 'bed_038_n1':
                matches.append(obj)
    if len(matches) != 1:
        raise ValueError('matrix artifact count is not exactly one')
    item = matches[0]
    metadata = item.get('profile')
    if item['target'].get('kind') != ['test'] or not isinstance(metadata, dict) or metadata.get('test') is not True:
        raise ValueError('matrix artifact is not the test target')
    value = item.get('executable')
    cargo_profile = 'debug' if profile == 'dev' else 'release'
    pattern = rf'/work/target/{profile}/x86_64-unknown-linux-gnu/{cargo_profile}/deps/bed_038_n1-[0-9a-f]{{16,64}}'
    if not isinstance(value, str) or re.fullmatch(pattern, value) is None:
        raise ValueError('matrix executable path outside selected target')
    return value


def main():
    p = argparse.ArgumentParser()
    p.add_argument('--profile', required=True, choices=('dev', 'release'))
    p.add_argument('cargo_json', type=Path)
    a = p.parse_args()
    with a.cargo_json.open('rb') as f:
        data = f.read(MAX_JSON + 1)
    print(json.dumps({'status': 'SELECTION_ONLY', 'profile': a.profile,
                      'executable': select(data, a.profile)}, sort_keys=True))
    return 0


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError) as exc:
        print('matrix executable selection failed:', str(exc), file=sys.stderr)
        sys.exit(1)
