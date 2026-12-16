#!/bin/bash
# Configure an unstarted prospective build container. This is not a phase
# transition or authorization: material projection, custody, evidence and all
# final-inspection gates must independently pass before any native entry.
set -euo pipefail
umask 022
[[ $# == 6 ]] || { echo 'usage: prepare-build-container.sh WORKSPACE CANDIDATE TREE PROVISION_CONTAINER IMAGE PROFILE' >&2; exit 1; }
workspace=$1; candidate=$2; tree=$3; provision=$4; image=$5; profile=$6
[[ "$workspace" = /* && "$candidate" =~ ^[0-9a-f]{40}$ && "$tree" =~ ^[0-9a-f]{40}$ && "$provision" =~ ^[0-9a-f]{64}$ && "$image" =~ ^sha256:[0-9a-f]{64}$ && ( "$profile" == dev || "$profile" == release ) ]] || exit 1
[[ -d /work/n1/orchestration && ! -L /work/n1/orchestration && -O /work/n1/orchestration && "$(/usr/bin/readlink -e /work/n1/orchestration)" == /work/n1/orchestration && -x /work/bowfin/tools/bed-038-n1/docker-local.sh && -x /usr/bin/python3 ]] || exit 1
base=/work/n1/orchestration/n1-build-preparation-$profile
supervisor="umask 022; trap 'exit 0' TERM INT; while :; do /bin/sleep 1; done"
[[ ! -e "$base" ]] || { echo 'build preparation already exists' >&2; exit 1; }
mkdir -m 0700 "$base" "$base/copy"
container=
keep_container=false
cleanup() {
    if [[ -n "$container" && "$keep_container" == false ]]; then /work/bowfin/tools/bed-038-n1/docker-local.sh rm "$container" >/dev/null 2>&1 || true; fi
}
trap cleanup EXIT
/work/bowfin/tools/bed-038-n1/docker-local.sh inspect "$provision" > "$base/provision-inspect.json"
volume_list=$(/usr/bin/python3 -B - "$base/provision-inspect.json" "$provision" "$image" <<'PY'
import json,re,sys
x=json.load(open(sys.argv[1],encoding='utf-8'))
if len(x)!=1: raise SystemExit('provision container inspection count')
c=x[0]; s=c.get('State',{}); h=c.get('HostConfig',{})
if (c.get('Id')!=sys.argv[2] or c.get('Image')!=sys.argv[3]
 or s.get('Running') or s.get('Status')!='exited' or s.get('ExitCode')!=0 or s.get('OOMKilled')
 or s.get('Error') or not s.get('StartedAt') or not s.get('FinishedAt')
 or s.get('StartedAt','').startswith('0001-') or s.get('FinishedAt','').startswith('0001-')
 or not h.get('ReadonlyRootfs') or h.get('NetworkMode')!='none'
 or 'ALL' not in (h.get('CapDrop') or [])):
 raise SystemExit('provision container identity or settlement')
mounts=c.get('Mounts') or []
required={'/usr','/etc','/var','/opt','/work/n1','/work/target'}
if len(mounts)!=len(required) or {m.get('Destination') for m in mounts}!=required:
 raise SystemExit('provision mount inventory')
by_target={m['Destination']:m for m in mounts}
for target in ('/usr','/etc','/var','/opt'):
 m=by_target[target]; name=m.get('Name','')
 if m.get('Type')!='volume' or not m.get('RW') or not re.fullmatch('[A-Za-z0-9][A-Za-z0-9_.-]*',name):
  raise SystemExit('provision volume identity')
 print(name)
PY
)
mapfile -t vols <<< "$volume_list"
[[ ${#vols[@]} == 4 ]] || exit 1
for volume in "${vols[@]}"; do
    [[ -z $(/work/bowfin/tools/bed-038-n1/docker-local.sh ps --quiet --filter "volume=$volume") ]] || { echo 'toolchain volume still attached to a running container' >&2; exit 1; }
done
container=$(/work/bowfin/tools/bed-038-n1/docker-local.sh create --network=none --read-only --cap-drop=ALL \
    --security-opt=no-new-privileges --workdir=/work/bowfin \
    --mount "type=volume,src=${vols[0]},dst=/usr,readonly" \
    --mount "type=volume,src=${vols[1]},dst=/etc,readonly" \
    --mount "type=volume,src=${vols[2]},dst=/var,readonly" \
    --mount "type=volume,src=${vols[3]},dst=/opt,readonly" \
    --mount type=volume,dst=/work/n1 --mount type=volume,dst=/work/target \
    "$image" /bin/sh -c "$supervisor")
[[ "$container" =~ ^[0-9a-f]{64}$ ]] || exit 1
printf '%s\n' "$container" > "$base/container-id.txt"
/work/bowfin/tools/bed-038-n1/docker-local.sh inspect "$container" > "$base/container.json"
/usr/bin/python3 -B - "$base/container.json" "$image" "$supervisor" <<'PY'
import json,sys
x=json.load(open(sys.argv[1],encoding='utf-8'))
if len(x)!=1: raise SystemExit('build container count')
c=x[0]; h=c.get('HostConfig',{})
if (c.get('Image')!=sys.argv[2] or c.get('State',{}).get('Running')
 or not h.get('ReadonlyRootfs') or h.get('NetworkMode')!='none'
 or 'ALL' not in (h.get('CapDrop') or [])
 or c.get('Config',{}).get('Cmd')!=['/bin/sh','-c',sys.argv[3]]):
 raise SystemExit('build container identity/configuration')
mounts=c.get('Mounts') or []
required={'/usr','/etc','/var','/opt','/work/n1','/work/target'}
if len(mounts)!=len(required) or {m.get('Destination') for m in mounts}!=required:
 raise SystemExit('build mount inventory')
for m in mounts:
 if m.get('Type')!='volume' or bool(m.get('RW')) != (m['Destination'] in {'/work/n1','/work/target'}):
  raise SystemExit('build mount read/write policy')
PY
/work/bowfin/tools/bed-038-n1/docker-local.sh cp "$container:/work/bowfin/." "$base/copy/"
manifest=/work/n1/orchestration/evidence/source-manifest.tsv
read -r tag size sha extra < /work/n1/orchestration/evidence/source-manifest.identity
[[ "$tag" == SOURCE_MANIFEST_ONLY && "$size" =~ ^[0-9]+$ && "$sha" =~ ^[0-9a-f]{64}$ && -z "${extra:-}" && $(/usr/bin/stat -c %s "$manifest") == "$size" ]] || exit 1
/usr/bin/python3 -B "$workspace/tools/bed-038-n1/verify-source-export.py" "$base/copy" "$manifest" "$sha" "$candidate" "$tree" > "$base/source-check.json"
printf '%s\n' 'BUILD_CONTAINER_CONFIGURED_ONLY; provisioning projection, runtime custody and native entry remain INCOMPLETE.' > "$base/status.txt"
keep_container=true
printf '%s\n' "$base"
