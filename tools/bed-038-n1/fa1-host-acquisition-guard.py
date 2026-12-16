#!/usr/bin/env python3
"""Observe the frozen FA1 source before/after host material transport.

This is a host-orchestration observation, not chroot-runtime or cohort custody
proof. It grants no permission to build or enter a native product.
"""
import importlib.util
import json
import os
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
SOURCE = Path('/work/n1/runtime-root/work/bowfin')
EVIDENCE = Path('/work/n1/orchestration/evidence')


def module(name, filename):
    spec = importlib.util.spec_from_file_location(name, HERE / filename)
    result = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(result)
    return result


PLAN = module('n1_fa1_transport_plan', 'n1-command-plan.py')
SOURCE_CHECK = module('n1_fa1_transport_source', 'verify-source-export.py')
HELPERS = module('n1_fa1_transport_mount', 'fa1-oci-helpers.py')


def check():
    if dict(os.environ) != PLAN.ENV or os.getcwd() != str(SOURCE):
        raise ValueError('FA1 host transport environment or actual source cwd')
    old = os.umask(0o022)
    os.umask(old)
    if old != 0o022:
        raise ValueError('FA1 host transport umask')
    HELPERS.require_no_mount_capability()
    setup = json.loads(HELPERS.bounded(EVIDENCE / 'fa1-checkout-mount.json', 65536), object_pairs_hook=HELPERS.unique)
    if setup.get('status') != 'CHECKOUT_SETUP_ONLY':
        raise ValueError('FA1 checkout setup')
    HELPERS.source_mount(setup)
    source = SOURCE_CHECK.verify(SOURCE, EVIDENCE / 'source-manifest.tsv', setup['manifest_sha256'],
                                 setup['candidate'], setup['candidate_tree'])
    print(json.dumps({'schema': 'n1-fa1-host-transport-observation-v1', 'status': 'OBSERVATION_ONLY',
                      'candidate': setup['candidate'], 'candidate_tree': setup['candidate_tree'],
                      'manifest_sha256': setup['manifest_sha256'], 'source': source,
                      'source_mount': setup['mount'], 'cwd': os.getcwd(),
                      'environment': PLAN.ENV, 'cap_sys_admin': 'absent', 'no_new_privs': 1,
                      'remaining': 'actual chroot command association and continuous cohort custody'},
                     sort_keys=True, separators=(',', ':')), flush=True)


if __name__ == '__main__':
    try:
        check()
    except (OSError, ValueError, KeyError, TypeError, json.JSONDecodeError) as exc:
        print('FA1 host transport observation rejected:', type(exc).__name__, str(exc), file=sys.stderr)
        sys.exit(1)
