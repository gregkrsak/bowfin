#!/bin/bash
# Actions-only preparation for selected-base deb-stream observations. This is
# not a material, live-custody, dependency, or build-entry authorization.
set -euo pipefail
umask 022
[[ $# == 4 ]] || { echo 'usage: prepare-projection-container.sh WORKSPACE CANDIDATE TREE IMAGE' >&2; exit 1; }
workspace=$1; candidate=$2; tree=$3; image=$4
[[ $workspace == /* && $candidate =~ ^[0-9a-f]{40}$ && $tree =~ ^[0-9a-f]{40}$ && $image =~ ^sha256:[0-9a-f]{64}$ ]] || exit 1
materials=/work/n1/orchestration/selected-inputs/ubuntu
base=/work/n1/orchestration/n1-projection-preparation
manifest=/work/n1/orchestration/evidence/source-manifest.tsv
[[ -d "$materials" && ! -L "$materials" && $(/usr/bin/readlink -e "$materials") == "$materials" && ! -e "$base" && ! -L "$base" ]] || exit 1
# The image must be the exact image prepared from the authenticated OCI parent
# and checked source. A pathname or a merely matching tag is insufficient.
[[ -f /work/n1/orchestration/n1-provision-preparation/image-id.txt &&
   $(/bin/cat /work/n1/orchestration/n1-provision-preparation/image-id.txt) == "$image" ]] || exit 1
read -r tag size sha extra < /work/n1/orchestration/evidence/source-manifest.identity
[[ $tag == SOURCE_MANIFEST_ONLY && $size =~ ^[0-9]+$ && $sha =~ ^[0-9a-f]{64}$ && -z ${extra:-} && $(/usr/bin/stat -c %s "$manifest") == "$size" ]] || exit 1
/usr/bin/mkdir -m 0700 "$base" "$base/source-copy"
supervisor="umask 022; trap 'exit 0' TERM INT; while :; do /bin/sleep 1; done"
container=
keep=false
cleanup() {
    if [[ -n $container && $keep == false ]]; then /work/bowfin/tools/bed-038-n1/docker-local.sh rm "$container" >/dev/null 2>&1 || true; fi
}
trap cleanup EXIT
container=$(/work/bowfin/tools/bed-038-n1/docker-local.sh create --network=none --read-only --cap-drop=ALL \
    --security-opt=no-new-privileges --workdir=/work/bowfin --user=0:0 \
    --mount "type=bind,src=$materials,dst=/work/n1/materials,readonly" \
    "$image" /bin/sh -c "$supervisor")
[[ $container =~ ^[0-9a-f]{64}$ ]] || exit 1
printf '%s\n' "$container" > "$base/container-id.txt"
/work/bowfin/tools/bed-038-n1/docker-local.sh inspect "$container" > "$base/container.json"
/usr/bin/python3 -B - "$base/container.json" "$container" "$image" "$materials" "$supervisor" <<'PY'
import json,sys
r=json.load(open(sys.argv[1],encoding='utf-8'))
if not isinstance(r,list) or len(r)!=1: raise SystemExit('projection container count')
x=r[0]; h=x.get('HostConfig',{}); c=x.get('Config',{}); state=x.get('State',{})
if (x.get('Id')!=sys.argv[2] or x.get('Image')!=sys.argv[3] or state.get('Running') is not False or
 h.get('ReadonlyRootfs') is not True or h.get('NetworkMode')!='none' or h.get('Privileged') is not False or
 h.get('PidMode') not in ('','private') or
 set(h.get('CapDrop') or [])!={'ALL'} or h.get('CapAdd') or
 (h.get('SecurityOpt') or []) not in (['no-new-privileges'],['no-new-privileges:true']) or
 c.get('WorkingDir')!='/work/bowfin' or c.get('User')!='0:0' or c.get('Cmd')!=['/bin/sh','-c',sys.argv[5]]):
 raise SystemExit('projection container configuration')
m=x.get('Mounts') or []
if len(m)!=1 or m[0].get('Type')!='bind' or m[0].get('Source')!=sys.argv[4] or m[0].get('Destination')!='/work/n1/materials' or m[0].get('RW') is not False:
 raise SystemExit('projection container material mount')
PY
/work/bowfin/tools/bed-038-n1/docker-local.sh cp "$container:/work/bowfin/." "$base/source-copy/"
/usr/bin/python3 -B "$workspace/tools/bed-038-n1/verify-source-export.py" "$base/source-copy" "$manifest" "$sha" "$candidate" "$tree" > "$base/source-check.json"
printf '%s\n' 'PROJECTION_CONTAINER_CONFIGURED_ONLY; no start, base-tool provenance, live custody, or material projection proven' > "$base/status.txt"
keep=true
printf '%s\n' "$base"
