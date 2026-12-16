#!/usr/bin/env python3
"""Partial object-to-executable entry proof; never authorizes native entry.

This proof covers a whole executable object section with either no relocations
or explicitly computed same-section x86-64 PC-relative relocations. Every other
relocation remains INCOMPLETE; relocation bytes are never simply masked.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import struct
import sys

ROOTS = ('compute', 'trap', 'short', 'wide_trap')
ROUTES = ('llvm', 'c')


def file_bytes(path):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        before = os.fstat(fd)
        if not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or before.st_size > 1024 * 1024 * 1024:
            raise ValueError('invalid bounded ELF input')
        parts = []
        remaining = before.st_size
        while remaining:
            data = os.read(fd, min(1048576, remaining))
            if not data:
                raise ValueError('short ELF input')
            parts.append(data)
            remaining -= len(data)
        if os.read(fd, 1):
            raise ValueError('ELF input grew while reading')
        after = os.fstat(fd)
        keys = ('st_dev', 'st_ino', 'st_mode', 'st_nlink', 'st_size', 'st_mtime_ns', 'st_ctime_ns')
        raw = b''.join(parts)
        if any(getattr(before, key) != getattr(after, key) for key in keys) or len(raw) != before.st_size:
            raise ValueError('ELF input changed')
        return raw
    finally:
        os.close(fd)


def chunk(raw, start, size):
    if start < 0 or size < 0 or start > len(raw) or size > len(raw) - start:
        raise ValueError('ELF bounds')
    return raw[start:start + size]


def cstring(raw, index):
    if index >= len(raw):
        raise ValueError('ELF string offset')
    end = raw.find(b'\0', index)
    if end < 0:
        raise ValueError('ELF string termination')
    return raw[index:end].decode('ascii', 'strict')


def parse(raw, kind):
    if len(raw) < 64:
        raise ValueError('short ELF')
    h = struct.unpack_from('<16sHHIQQQIHHHHHH', raw)
    if (h[0][:7] != b'\x7fELF\x02\x01\x01' or h[1] != kind or h[2] != 62 or
            h[3] != 1 or h[8] != 64 or h[11] != 64 or h[12] == 0 or h[12] > 32768 or h[13] >= h[12]):
        raise ValueError('unsupported ELF identity or section table')
    section_data = chunk(raw, h[6], h[12] * 64)
    sections = []
    for index in range(h[12]):
        row = struct.unpack_from('<IIQQQQIIQQ', section_data, 64 * index)
        name, typ, flags, address, offset, size, link, info, alignment, entsize = row
        if typ != 8:
            chunk(raw, offset, size)
        sections.append({'name_index': name, 'type': typ, 'flags': flags, 'address': address,
                         'offset': offset, 'size': size, 'link': link, 'info': info,
                         'alignment': alignment, 'entsize': entsize})
    names = sections[h[13]]
    if names['type'] != 3:
        raise ValueError('invalid section-name table')
    strings = chunk(raw, names['offset'], names['size'])
    for section in sections:
        section['name'] = cstring(strings, section['name_index'])
    tables = [(i, s) for i, s in enumerate(sections) if s['type'] == 2]
    if len(tables) != 1:
        raise ValueError('missing or ambiguous symbol table')
    table_index, table = tables[0]
    if table['entsize'] != 24 or table['size'] % 24 or table['link'] >= len(sections):
        raise ValueError('symbol table framing')
    linked = sections[table['link']]
    if linked['type'] != 3:
        raise ValueError('invalid symbol string table')
    symbol_names = chunk(raw, linked['offset'], linked['size'])
    symbols = []
    if table['size'] // 24 > 1000000:
        raise ValueError('symbol count bound')
    for offset in range(table['offset'], table['offset'] + table['size'], 24):
        name, info, other, section, value, size = struct.unpack_from('<IBBHQQ', raw, offset)
        symbols.append({'name': cstring(symbol_names, name), 'type': info & 15, 'binding': info >> 4,
                        'section': section, 'value': value, 'size': size})
    return {'bytes': raw, 'sections': sections, 'symbols': symbols, 'symbol_table_index': table_index}


def entry(elf, name):
    matches = [item for item in elf['symbols'] if item['name'] == name and item['type'] == 2 and item['section'] != 0]
    if len(matches) != 1:
        raise ValueError('entry symbol missing or ambiguous')
    symbol = matches[0]
    if symbol['section'] >= len(elf['sections']) or symbol['size'] == 0:
        raise ValueError('entry section or size')
    section = elf['sections'][symbol['section']]
    if section['type'] != 1 or not section['flags'] & 4 or section['flags'] & 1:
        raise ValueError('entry section is not read-only executable bytes')
    return symbol, section


def entry_name(root, route, variant):
    if root not in ROOTS or route not in ROUTES:
        raise ValueError('unknown entry')
    if variant == 'normal':
        return f'b38_n1_{route}_{root}'
    if variant == 'short_rhs_control' and root == 'short':
        return f'b38_n1_{route}_short_rhs_control'
    raise ValueError('unknown or unapproved entry variant')


def prove(obj, final, root, route, variant='normal'):
    name = entry_name(root, route, variant)
    source, text = entry(obj, name)
    target, final_text = entry(final, name)
    if source['binding'] not in (1, 2) or source['size'] != target['size']:
        raise ValueError('entry binding or symbol size mismatch')
    if source['value'] + source['size'] > text['size']:
        raise ValueError('object entry range')
    final_offset = target['value'] - final_text['address']
    mapped_start = final_offset - source['value']
    if (mapped_start < 0 or mapped_start + text['size'] > final_text['size'] or
            final_offset + target['size'] > final_text['size']):
        raise ValueError('final entry mapping bounds')
    relocations = [s for s in obj['sections'] if s['type'] in (4, 9) and
                   s['info'] == source['section'] and s['size']]
    object_text = chunk(obj['bytes'], text['offset'], text['size'])
    final_bytes = chunk(final['bytes'], final_text['offset'] + mapped_start, text['size'])
    expected = bytearray(object_text)
    checked_relocations = []
    covered = set()
    for table in relocations:
        if (table['type'] != 4 or table.get('entsize') != 24 or table['size'] % 24 or
                table.get('link') != obj.get('symbol_table_index')):
            return {'status': 'INCOMPLETE', 'entry': name,
                    'entry_value': target['value'], 'entry_size': target['size'],
                    'reason': 'unsupported relocation table or symbol linkage'}
        for at in range(table['offset'], table['offset'] + table['size'], 24):
            offset, info, addend = struct.unpack('<QQq', chunk(obj['bytes'], at, 24))
            kind, symbol_index = info & 0xffffffff, info >> 32
            if (kind not in (2, 4) or symbol_index >= len(obj['symbols']) or
                    obj['symbols'][symbol_index]['section'] != source['section']):
                return {'status': 'INCOMPLETE', 'entry': name,
                        'entry_value': target['value'], 'entry_size': target['size'],
                        'reason': 'external, cross-section or unsupported relocation requires full proof'}
            if offset + 4 > len(expected) or any(i in covered for i in range(offset, offset + 4)):
                raise ValueError('relocation range or overlap')
            symbol = obj['symbols'][symbol_index]
            if symbol['value'] >= text['size']:
                raise ValueError('same-section relocation symbol range')
            # S + A - P; source and place share the same mapped section base,
            # so their base cancels. Check the actual relocated four bytes
            # before substituting them for the whole-section comparison.
            value = symbol['value'] + addend - offset
            if not -(1 << 31) <= value < (1 << 31):
                raise ValueError('PC-relative relocation overflow')
            actual = struct.unpack_from('<i', final_bytes, offset)[0]
            if actual != value:
                raise ValueError('PC-relative relocation target mismatch')
            expected[offset:offset + 4] = struct.pack('<i', value)
            covered.update(range(offset, offset + 4))
            checked_relocations.append({'offset': offset, 'type': kind, 'symbol': symbol['name'],
                                        'symbol_offset': symbol['value'], 'addend': addend,
                                        'linked_displacement': value})
    if bytes(expected) != final_bytes:
        raise ValueError('executable-section bytes differ')
    return {'status': 'SECTION_RELOCATIONS_VERIFIED_ONLY' if checked_relocations else 'SECTION_BYTES_ONLY',
            'entry': name, 'object_section': text['name'], 'checked_relocations': checked_relocations,
            'object_section_size': text['size'], 'object_section_sha256': hashlib.sha256(object_text).hexdigest(),
            'final_section': final_text['name'], 'final_section_offset': mapped_start,
            'entry_value': target['value'], 'entry_size': target['size'],
            'reason': 'source/product binding, selected inputs, rooted calls and runtime custody remain required'}


def main():
    if len(sys.argv) != 6:
        raise ValueError('expected root, route, entry variant, object and final executable')
    root, route, variant, object_path, executable_path = sys.argv[1:]
    result = prove(parse(file_bytes(object_path), 1), parse(file_bytes(executable_path), 3), root, route, variant)
    print(json.dumps(result, sort_keys=True, separators=(',', ':')))
    return 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError, UnicodeError, struct.error) as exc:
        print('object-to-entry proof incomplete:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
