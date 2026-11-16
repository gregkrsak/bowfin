#!/bin/bash
# Future Actions-only custody capture for an already-running provisioning
# container. No local invocation has been made. It always returns incomplete;
# no downstream provisioning or build may use this observation as authority.
set -euo pipefail
umask 022
[[ $# == 7 ]] || { echo 'usage: capture-runtime-custody.sh CONTAINER IMAGE WORKSPACE CANDIDATE TREE PHASE LABEL' >&2; exit 1; }
container=$1; image=$2; workspace=$3; candidate=$4; tree=$5; phase=$6; label=$7
[[ "$container" =~ ^[0-9a-f]{64}$ && "$image" =~ ^sha256:[0-9a-f]{64}$ && "$workspace" = /* && "$candidate" =~ ^[0-9a-f]{40}$ && "$tree" =~ ^[0-9a-f]{40}$ && ( "$phase" == provision || "$phase" == build ) && ( "$label" == before || "$label" == after ) ]] || exit 1
[[ -d /work/n1/orchestration && ! -L /work/n1/orchestration && -O /work/n1/orchestration && "$(/usr/bin/readlink -e /work/n1/orchestration)" == /work/n1/orchestration && -x /work/bowfin/tools/bed-038-n1/docker-local.sh && -x /usr/bin/python3 ]] || exit 1
base=/work/n1/orchestration/n1-running-custody-$phase-${container:0:12}-$label
[[ ! -e "$base" ]] || { echo 'running custody output already exists' >&2; exit 1; }
mkdir -m 0700 "$base" "$base/source-copy"
printf 'candidate=%s\ntree=%s\ncontainer=%s\nimage=%s\nphase=%s\nlabel=%s\n' "$candidate" "$tree" "$container" "$image" "$phase" "$label" > "$base/capture-identity.txt"
/usr/bin/date -u +'%Y-%m-%dT%H:%M:%S.%NZ' > "$base/start-utc.txt"
/work/bowfin/tools/bed-038-n1/docker-local.sh inspect "$container" > "$base/inspect-before.json"
/work/bowfin/tools/bed-038-n1/docker-local.sh exec "$container" /bin/cat /proc/1/mountinfo > "$base/mountinfo.txt"
/work/bowfin/tools/bed-038-n1/docker-local.sh exec "$container" /bin/cat /proc/1/status > "$base/status.txt"
/work/bowfin/tools/bed-038-n1/docker-local.sh exec "$container" /usr/bin/readlink -e /work/bowfin > "$base/source-realpath.txt"
/work/bowfin/tools/bed-038-n1/docker-local.sh exec "$container" /usr/bin/readlink -e /work/n1 > "$base/n1-realpath.txt"
/work/bowfin/tools/bed-038-n1/docker-local.sh exec "$container" /usr/bin/readlink -e /work/target > "$base/target-realpath.txt"
/work/bowfin/tools/bed-038-n1/docker-local.sh exec "$container" /usr/bin/readlink /proc/1/ns/mnt > "$base/mount-namespace.txt"
/work/bowfin/tools/bed-038-n1/docker-local.sh exec "$container" /usr/bin/readlink /proc/1/ns/user > "$base/user-namespace.txt"
/work/bowfin/tools/bed-038-n1/docker-local.sh exec "$container" /usr/bin/readlink /proc/1/ns/net > "$base/network-namespace.txt"
[[ $(cat "$base/source-realpath.txt") == /work/bowfin ]] || { echo 'source path resolves through a symlink' >&2; exit 1; }
[[ $(cat "$base/n1-realpath.txt") == /work/n1 && $(cat "$base/target-realpath.txt") == /work/target ]] || { echo 'output path resolves through a symlink' >&2; exit 1; }
if [[ "$phase" == build && "$label" == before ]]; then
    /work/bowfin/tools/bed-038-n1/docker-local.sh exec "$container" /usr/bin/find /work/n1 /work/target -mindepth 1 -print -quit > "$base/output-initial-contents.txt"
    [[ ! -s "$base/output-initial-contents.txt" ]] || { echo 'build output volumes not empty' >&2; exit 1; }
fi
# Bind the candidate-derived host manifest to an independent in-container byte
# check. The temporary copy is confined to the declared output root and the
# retained original remains in the host evidence directory. This observation
# still does not establish continuous custody or authorize provisioning.
manifest=/work/n1/orchestration/evidence/source-manifest.tsv
manifest_identity=/work/n1/orchestration/evidence/source-manifest.identity
[[ -f "$manifest" && ! -L "$manifest" && -f "$manifest_identity" && ! -L "$manifest_identity" &&
   $(/usr/bin/stat -c %h "$manifest") == 1 && $(/usr/bin/stat -c %s "$manifest") -le 2097152 ]] || exit 1
read -r manifest_tag manifest_size manifest_sha manifest_extra < "$manifest_identity"
[[ "$manifest_tag" == SOURCE_MANIFEST_ONLY && "$manifest_size" =~ ^[0-9]+$ &&
   "$manifest_sha" =~ ^[0-9a-f]{64}$ && -z "${manifest_extra:-}" &&
   $(/usr/bin/stat -c %s "$manifest") == "$manifest_size" &&
   $(/usr/bin/sha256sum "$manifest" | /usr/bin/cut -d ' ' -f 1) == "$manifest_sha" ]] || exit 1
timeout_cmd=(/usr/bin/timeout --signal=TERM --kill-after=5s 120s)
bounded() { (ulimit -f 32; "${timeout_cmd[@]}" "$@"); }
bounded /work/bowfin/tools/bed-038-n1/docker-local.sh exec "$container" /bin/sh -c '
 p=/work/n1/tmp
 [ ! -L "$p" ] || exit 1
 if [ ! -e "$p" ]; then /usr/bin/mkdir -m 0700 "$p" || exit 1; fi
 [ -d "$p" ] && [ "$(/usr/bin/readlink -e "$p")" = "$p" ] &&
 [ "$(/usr/bin/stat -c "%u:%g:%a" "$p")" = 0:0:700 ]
' > "$base/manifest-setup.stdout" 2> "$base/manifest-setup.stderr" || exit 1
bounded /work/bowfin/tools/bed-038-n1/docker-local.sh exec "$container" /usr/bin/mktemp -d /work/n1/tmp/source-manifest.XXXXXXXX \
    > "$base/manifest-tempdir.stdout" 2> "$base/manifest-tempdir.stderr" || exit 1
[[ $(/usr/bin/stat -c %s "$base/manifest-tempdir.stdout") -le 128 ]] || exit 1
tempdir=$(cat "$base/manifest-tempdir.stdout")
[[ "$tempdir" =~ ^/work/n1/tmp/source-manifest\.[A-Za-z0-9]{8}$ ]] || exit 1
printf '%s\n' "$tempdir" > "$base/manifest-tempdir.txt"
set +e
bounded /work/bowfin/tools/bed-038-n1/docker-local.sh cp "$manifest" "$container:$tempdir/manifest.tsv" > "$base/manifest-copy.stdout" 2> "$base/manifest-copy.stderr"
copy_status=$?
check_status=125
if [[ $copy_status == 0 ]]; then
    bounded /work/bowfin/tools/bed-038-n1/docker-local.sh exec --workdir=/work/bowfin "$container" /bin/bash \
      /work/bowfin/tools/bed-038-n1/check-source-in-container.sh "$tempdir/manifest.tsv" "$manifest_sha" "$candidate" "$tree" \
      > "$base/source-live.stdout" 2> "$base/source-live.stderr"
    check_status=$?
fi
bounded /work/bowfin/tools/bed-038-n1/docker-local.sh exec "$container" /bin/rm -rf -- "$tempdir" > "$base/manifest-cleanup.stdout" 2> "$base/manifest-cleanup.stderr"
cleanup_status=$?
set -e
printf 'copy=%s\ncheck=%s\ncleanup=%s\n' "$copy_status" "$check_status" "$cleanup_status" > "$base/manifest-status.txt"
[[ $copy_status == 0 && $check_status == 0 && $cleanup_status == 0 ]] || {
    echo 'live source observation failed; Docker exec settlement remains unproved' >&2
    exit 1
}
/work/bowfin/tools/bed-038-n1/docker-local.sh cp "$container:/work/bowfin/." "$base/source-copy/"
/usr/bin/python3 -B "$workspace/tools/bed-038-n1/verify-source-export.py" "$base/source-copy" "$manifest" "$manifest_sha" "$candidate" "$tree" > "$base/source-bytes.json"
/work/bowfin/tools/bed-038-n1/docker-local.sh inspect "$container" > "$base/inspect-after.json"
/usr/bin/python3 -B - "$base/inspect-before.json" "$base/inspect-after.json" "$container" "$image" "$phase" <<'PY'
import json,sys
before=json.load(open(sys.argv[1], encoding='utf-8'))
after=json.load(open(sys.argv[2], encoding='utf-8'))
if len(before)!=1 or len(after)!=1: raise SystemExit('container inspection count')
def identity(c):
 state=c.get('State',{}); host=c.get('HostConfig',{}); config=c.get('Config',{})
 security=host.get('SecurityOpt') or []
 supervisor="umask 022; trap 'exit 0' TERM INT; while :; do /bin/sleep 1; done"
 if (c.get('Id') != sys.argv[3] or c.get('Image') != sys.argv[4]
     or not state.get('Running') or state.get('Pid',0)<=0 or not state.get('StartedAt')
     or not host.get('ReadonlyRootfs') or host.get('NetworkMode')!='none'
     or host.get('Privileged') is not False or host.get('CapAdd')
     or host.get('PidMode') not in ('','private')
     or set(host.get('CapDrop') or [])!={'ALL'}
     or len(security)!=1 or security[0] not in ('no-new-privileges','no-new-privileges:true')
     or config.get('WorkingDir')!='/work/bowfin' or config.get('User') not in ('','0','0:0')
     or config.get('Cmd')!=['/bin/sh','-c',supervisor]):
  raise SystemExit('container runtime identity/configuration')
 mounts=c.get('Mounts') or []
 required={'/usr','/etc','/var','/opt','/work/n1','/work/target'}
 if len(mounts)!=len(required) or {m.get('Destination') for m in mounts}!=required:
  raise SystemExit('container mount inventory')
 if any(m.get('Type')!='volume' or bool(m.get('RW')) != (sys.argv[5]=='provision' or m['Destination'] in {'/work/n1','/work/target'}) for m in mounts):
  raise SystemExit('container mount type or mode')
 return (state['Pid'],state.get('StartedAt'),c['Image'],tuple(security),
         tuple(sorted((m.get('Name'),m.get('Source'),m.get('Destination'),m.get('RW')) for m in mounts)))
if identity(before[0])!=identity(after[0]): raise SystemExit('container identity or mounts drifted')
PY
set +e
/usr/bin/python3 -B "$workspace/tools/bed-038-n1/check-running-custody.py" "$base/mountinfo.txt" "$base/status.txt" "$phase" > "$base/partial-check.json" 2> "$base/partial-check.stderr"
check=$?
set -e
[[ $check == 1 ]] || { echo 'partial custody checker did not fail closed' >&2; exit 1; }
/usr/bin/python3 -B - "$base/partial-check.json" <<'PY'
import json,sys
x=json.load(open(sys.argv[1], encoding='utf-8'))
if x.get('status') != 'INCOMPLETE' or x.get('schema') != 'n1-running-custody-partial-v1':
 raise SystemExit('custody observation missing or rejected')
PY
/usr/bin/date -u +'%Y-%m-%dT%H:%M:%S.%NZ' > "$base/end-utc.txt"
printf '%s\n' 'INCOMPLETE: trusted host/daemon custody and cross-phase source identity must be independently established.' > "$base/result.txt"
cat "$base/result.txt" >&2
exit 1
