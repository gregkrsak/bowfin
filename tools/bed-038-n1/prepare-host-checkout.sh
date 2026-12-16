#!/bin/bash
# Candidate checkout for a possible root-0 host acquisition phase. Setup is
# completed before provisioning: the checkout is never made writable again.
# This script is Actions-only and has not been executed. A successful exit is
# a host snapshot check, not complete source or toolchain custody proof.
set -euo pipefail
umask 022
[[ $# == 3 ]] || { echo 'usage: prepare-host-checkout.sh WORKSPACE CANDIDATE TREE' >&2; exit 1; }
workspace=$1; candidate=$2; tree=$3
[[ $workspace = /* && $candidate =~ ^[0-9a-f]{40}$ && $tree =~ ^[0-9a-f]{40}$ ]] || exit 1
[[ -d /work/n1/orchestration/evidence && ! -L /work/n1/orchestration/evidence &&
   $(/usr/bin/readlink -e /work/n1/orchestration/evidence) == /work/n1/orchestration/evidence ]] || exit 1
[[ ! -e /work/bowfin && ! -L /work/bowfin ]] || { echo 'host source path already exists' >&2; exit 1; }
evidence=/work/n1/orchestration/evidence
/usr/bin/python3 -B "$workspace/tools/bed-038-n1/verify-source.py" "$workspace" "$candidate" "$tree" > "$evidence/host-origin-check.json"
sudo -n /usr/bin/install -d -o 0 -g 0 -m 0755 /work/bowfin
sudo -n /usr/bin/mount -t tmpfs -o nodev,nosuid,mode=0755 tmpfs /work/bowfin
# Clone complete history and explicitly select the literal commit.  This is
# setup before the immutable phase, never an edit to the original checkout.
sudo -n /usr/bin/env -i PATH=/usr/bin:/bin LC_ALL=C TZ=UTC GIT_CONFIG_NOSYSTEM=1 \
    GIT_CONFIG_GLOBAL=/dev/null GIT_TERMINAL_PROMPT=0 \
    /usr/bin/git -c "safe.directory=$workspace" -c protocol.file.allow=always clone --no-local --no-hardlinks --no-checkout -- "$workspace" /work/bowfin \
    > "$evidence/host-clone.stdout" 2> "$evidence/host-clone.stderr"
sudo -n /usr/bin/env -i PATH=/usr/bin:/bin LC_ALL=C TZ=UTC GIT_CONFIG_NOSYSTEM=1 \
    GIT_CONFIG_GLOBAL=/dev/null GIT_TERMINAL_PROMPT=0 \
    /usr/bin/git -C /work/bowfin checkout --detach "$candidate" \
    > "$evidence/host-checkout.stdout" 2> "$evidence/host-checkout.stderr"
sudo -n /usr/bin/mount -o remount,ro,nodev,nosuid /work/bowfin
/usr/bin/python3 -B - "$evidence/host-mountinfo.txt" <<'PY'
import pathlib, sys
data = pathlib.Path('/proc/self/mountinfo').read_text(encoding='utf-8')
matches = []
for line in data.splitlines():
    left, sep, right = line.partition(' - ')
    fields, tail = left.split(), right.split()
    if not sep or len(fields) < 6 or len(tail) < 3:
        raise SystemExit('host mountinfo framing')
    if fields[4].startswith('/work/bowfin/'):
        raise SystemExit('host source submount')
    if fields[4] == '/work/bowfin':
        matches.append((fields, tail))
if (len(matches) != 1 or not matches[0][1] or matches[0][1][0] != 'tmpfs'
        or matches[0][0][3] != '/'
        or not {'ro', 'nodev', 'nosuid'} <= set(matches[0][0][5].split(','))
        or 'rw' in matches[0][0][5].split(',')):
    raise SystemExit('host checkout is not exactly one read-only tmpfs mount')
pathlib.Path(sys.argv[1]).write_text(data, encoding='utf-8')
PY
/usr/bin/python3 -B /work/bowfin/tools/bed-038-n1/verify-source.py /work/bowfin "$candidate" "$tree" > "$evidence/host-readonly-check.json"
printf '%s\n' 'HOST_SOURCE_SNAPSHOT_ONLY; continuous custody and all material gates remain unproved' > "$evidence/host-source-status.txt"
