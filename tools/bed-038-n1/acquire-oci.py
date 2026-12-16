#!/usr/bin/env python3
"""Acquire only the N1-TL1 OCI parent and authenticate its descriptor chain.

This verifies registry bytes; it does not extract them or prove a projected
filesystem. A missing, ambiguous or non-linux/amd64 descriptor is a hard failure.
"""
import hashlib
import importlib.util
import gzip
import io
import json
import os
from pathlib import Path
import re
import sys
import urllib.parse
import urllib.request

PARENT = '78d4744ead1f5b19b04d0df558ab182a5300903900755e515b2ca4d10eb2044d'
CONFIG = 'd9b8c34d61a9b9a3c44cab883d7d2f2619d674966ab520186f799cf32e3e0377'
LAYER = '7a48b8f0e5c73d0cc2a85b008978396aa19d253dc1b96fdb0b769ee6dcbeca4a'
DEST = Path('/work/n1/tmp/oci-parent')
REGISTRY = 'https://registry-1.docker.io/v2/library/ubuntu/'
ACCEPT = ', '.join(('application/vnd.oci.image.index.v1+json',
                    'application/vnd.docker.distribution.manifest.list.v2+json',
                    'application/vnd.oci.image.manifest.v1+json',
                    'application/vnd.docker.distribution.manifest.v2+json'))


class SafeRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        parsed = urllib.parse.urlsplit(newurl)
        if parsed.scheme != 'https' or not parsed.hostname or parsed.username or parsed.password:
            raise ValueError('unsafe registry redirect')
        if not (parsed.hostname.endswith('.docker.com') or parsed.hostname.endswith('.docker.io')
                or parsed.hostname.endswith('.cloudflarestorage.com')):
            raise ValueError('unapproved registry redirect host')
        new = super().redirect_request(req, fp, code, msg, headers, newurl)
        if urllib.parse.urlsplit(req.full_url).hostname != parsed.hostname:
            new.remove_header('Authorization')
        return new


OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}), SafeRedirect())


def fetch(url, limit, token=None):
    headers = {'Accept': ACCEPT}
    if token is not None:
        headers['Authorization'] = 'Bearer ' + token
    with OPENER.open(urllib.request.Request(url, headers=headers), timeout=90) as response:
        data = response.read(limit + 1)
    if len(data) > limit:
        raise ValueError('registry response exceeds bound')
    return data


def checked(data, digest, size=None):
    if hashlib.sha256(data).hexdigest() != digest or (size is not None and len(data) != size):
        raise ValueError('OCI digest or size mismatch')
    return data


def parse_json(data):
    def pairs(values):
        result = {}
        for k, v in values:
            if k in result:
                raise ValueError('duplicate JSON field')
            result[k] = v
        return result
    return json.loads(data.decode('utf-8'), object_pairs_hook=pairs)


def save(name, data):
    fd = os.open(DEST / name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, 'wb') as out:
        out.write(data)
        out.flush()
        os.fsync(out.fileno())


def descriptor(value, digest, size):
    if not isinstance(value, dict) or value.get('digest') != 'sha256:' + digest or value.get('size') != size:
        raise ValueError('OCI descriptor mismatch')


def main():
    guard_spec = importlib.util.spec_from_file_location(
        'n1_host_guard', Path(__file__).resolve().with_name('fa1-host-acquisition-guard.py'))
    guard = importlib.util.module_from_spec(guard_spec)
    guard_spec.loader.exec_module(guard)
    print('HOST_SOURCE_BEFORE', flush=True)
    guard.check()
    token_url = 'https://auth.docker.io/token?service=registry.docker.io&scope=repository%3Alibrary%2Fubuntu%3Apull'
    token_doc = parse_json(fetch(token_url, 131072))
    token = token_doc.get('token')
    if not isinstance(token, str) or not token or len(token) > 16384 or '\n' in token:
        raise ValueError('registry token missing or malformed')
    parent = checked(fetch(REGISTRY + 'manifests/sha256:' + PARENT, 4_000_000, token), PARENT)
    parent_doc = parse_json(parent)
    if parent_doc.get('schemaVersion') != 2:
        raise ValueError('OCI parent schema')
    selected = parent
    selected_hash = PARENT
    selected_doc = parent_doc
    if 'manifests' in parent_doc:
        candidates = [item for item in parent_doc['manifests'] if isinstance(item, dict)
                      and item.get('platform', {}).get('os') == 'linux'
                      and item.get('platform', {}).get('architecture') == 'amd64'
                      and item.get('platform', {}).get('variant') in (None, 'v1')]
        if len(candidates) != 1:
            raise ValueError('OCI linux/amd64 manifest is missing or ambiguous')
        child = candidates[0]
        digest = child.get('digest', '')
        if not isinstance(digest, str) or not re.fullmatch('sha256:[0-9a-f]{64}', digest):
            raise ValueError('OCI child digest')
        size = child.get('size')
        if not isinstance(size, int) or isinstance(size, bool) or not 0 < size <= 4_000_000:
            raise ValueError('OCI child descriptor size')
        selected_hash = digest[7:]
        selected = checked(fetch(REGISTRY + 'manifests/' + digest, size, token), selected_hash, size)
        selected_doc = parse_json(selected)
    if selected_doc.get('schemaVersion') != 2:
        raise ValueError('OCI image schema')
    descriptor(selected_doc.get('config'), CONFIG, 2052)
    layers = selected_doc.get('layers')
    if not isinstance(layers, list) or len(layers) != 1:
        raise ValueError('OCI layer count')
    descriptor(layers[0], LAYER, 29767612)
    config = checked(fetch(REGISTRY + 'blobs/sha256:' + CONFIG, 2052, token), CONFIG, 2052)
    cfg = parse_json(config)
    if cfg.get('os') != 'linux' or cfg.get('architecture') != 'amd64':
        raise ValueError('OCI config platform')
    rootfs = cfg.get('rootfs')
    if not isinstance(rootfs, dict) or rootfs.get('type') != 'layers' or len(rootfs.get('diff_ids', [])) != 1:
        raise ValueError('OCI config rootfs')
    layer = checked(fetch(REGISTRY + 'blobs/sha256:' + LAYER, 29767612, token), LAYER, 29767612)
    diff_id = rootfs['diff_ids'][0]
    if not isinstance(diff_id, str) or not re.fullmatch(r'sha256:[0-9a-f]{64}', diff_id):
        raise ValueError('OCI uncompressed layer descriptor')
    uncompressed = hashlib.sha256()
    count = 0
    with gzip.GzipFile(fileobj=io.BytesIO(layer), mode='rb') as stream:
        while True:
            chunk = stream.read(1024 * 1024)
            if not chunk:
                break
            count += len(chunk)
            if count > 512 * 1024 * 1024:
                raise ValueError('OCI uncompressed layer exceeds bound')
            uncompressed.update(chunk)
    if 'sha256:' + uncompressed.hexdigest() != diff_id:
        raise ValueError('OCI uncompressed layer identity mismatch')
    DEST.mkdir(parents=True, mode=0o700, exist_ok=False)
    save('parent-manifest.json', parent)
    save('selected-manifest.json', selected)
    save('config.json', config)
    save('layer.tar.gz', layer)
    save('verified.json', (json.dumps({'parent_sha256': PARENT, 'selected_sha256': selected_hash,
                                      'config_sha256': CONFIG, 'layer_sha256': LAYER,
                                      'diff_id': diff_id, 'uncompressed_size': count,
                                      'status': 'OCI_BYTES_AUTHENTICATED_ONLY'},
                                     sort_keys=True, separators=(',', ':')) + '\n').encode())
    print('HOST_SOURCE_AFTER', flush=True)
    guard.check()
    print('OCI parent, platform descriptor, configuration and compressed layer authenticated; filesystem projection remains required.')


if __name__ == '__main__':
    try:
        main()
    except Exception as exc:
        print('OCI material acquisition failed:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
