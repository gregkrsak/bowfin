#!/bin/bash
# Prepare, but do not start, the N1-TL1 provisioning container. The selected
# OCI parent must already have been authenticated and made available locally.
# Rootfs and source are read-only; only explicitly listed toolchain and output
# destinations are mounted writable. Later runtime custody is not proven here.
set -euo pipefail
umask 022
[[ $# == 5 ]] || { echo 'usage: prepare-provision-container.sh WORKSPACE CANDIDATE TREE SOURCE_IMAGE OCI_VERIFIED_JSON' >&2; exit 1; }
workspace=$1; candidate=$2; tree=$3; source_image=$4; verified=$5
[[ "$workspace" = /* && "$candidate" =~ ^[0-9a-f]{40}$ && "$tree" =~ ^[0-9a-f]{40}$ && "$source_image" =~ ^sha256:[0-9a-f]{64}$ && "$verified" = /* ]] || exit 1
[[ -d /work/n1/orchestration && ! -L /work/n1/orchestration && -O /work/n1/orchestration && "$(/usr/bin/readlink -e /work/n1/orchestration)" == /work/n1/orchestration && -x /work/bowfin/tools/bed-038-n1/docker-local.sh && -x /usr/bin/python3 ]] || exit 1
base_ref=docker.io/library/ubuntu@sha256:78d4744ead1f5b19b04d0df558ab182a5300903900755e515b2ca4d10eb2044d
config=sha256:d9b8c34d61a9b9a3c44cab883d7d2f2619d674966ab520186f799cf32e3e0377
base=/work/n1/orchestration/n1-provision-preparation
supervisor="umask 022; trap 'exit 0' TERM INT; while :; do /bin/sleep 1; done"
[[ ! -e "$base" ]] || { echo 'provision preparation output already exists' >&2; exit 1; }
mkdir -m 0700 "$base" "$base/context" "$base/context/work-n1" "$base/context/work-target" "$base/copy"
container=
keep_container=false
cleanup() {
    if [[ -n "$container" && "$keep_container" == false ]]; then /work/bowfin/tools/bed-038-n1/docker-local.sh rm "$container" >/dev/null 2>&1 || true; fi
}
trap cleanup EXIT
/work/bowfin/tools/bed-038-n1/docker-local.sh image inspect "$base_ref" > "$base/base-image.json"
/usr/bin/python3 -B - "$verified" "$base/base-image.json" "$config" <<'PY'
import json,re,sys
v=json.load(open(sys.argv[1], encoding='utf-8'))
x=json.load(open(sys.argv[2], encoding='utf-8'))
if (v.get('parent_sha256') != '78d4744ead1f5b19b04d0df558ab182a5300903900755e515b2ca4d10eb2044d'
 or v.get('config_sha256') != sys.argv[3][7:]
 or v.get('layer_sha256') != '7a48b8f0e5c73d0cc2a85b008978396aa19d253dc1b96fdb0b769ee6dcbeca4a'
 or v.get('status') != 'OCI_BYTES_AUTHENTICATED_ONLY'):
 raise SystemExit('OCI acquisition evidence identity mismatch')
diff=v.get('diff_id','')
if not re.fullmatch('sha256:[0-9a-f]{64}',diff):
 raise SystemExit('OCI uncompressed layer identity missing')
if (len(x)!=1 or x[0].get('Id') != sys.argv[3]
 or x[0].get('Os') != 'linux' or x[0].get('Architecture') != 'amd64'
 or x[0].get('RootFS',{}).get('Layers') != [diff]):
 raise SystemExit('local engine parent differs from authenticated OCI parent')
PY
cat > "$base/context/Dockerfile" <<EOF
FROM $base_ref
COPY --from=$source_image /work/bowfin/ /work/bowfin/
COPY work-n1/ /work/n1/
COPY work-target/ /work/target/
EOF
image_tag="n1-provision-${candidate:0:16}-${GITHUB_RUN_ID:-0}-${GITHUB_RUN_ATTEMPT:-0}"
DOCKER_BUILDKIT=0 /work/bowfin/tools/bed-038-n1/docker-local.sh build --network=none --pull=false --no-cache \
    -f "$base/context/Dockerfile" -t "$image_tag" "$base/context" > "$base/build.stdout" 2> "$base/build.stderr"
image=$(/work/bowfin/tools/bed-038-n1/docker-local.sh image inspect --format '{{.Id}}' "$image_tag")
[[ "$image" =~ ^sha256:[0-9a-f]{64}$ ]] || exit 1
printf '%s\n' "$image" > "$base/image-id.txt"
# Anonymous volumes are restricted to these toolchain/output locations. They
# do not overlay the source or any of its ancestors.
container=$(/work/bowfin/tools/bed-038-n1/docker-local.sh create --network=none --read-only --cap-drop=ALL \
    --security-opt=no-new-privileges --workdir=/work/bowfin \
    --mount type=volume,dst=/usr --mount type=volume,dst=/etc \
    --mount type=volume,dst=/var --mount type=volume,dst=/opt \
    --mount type=volume,dst=/work/n1 --mount type=volume,dst=/work/target \
    "$image" /bin/sh -c "$supervisor")
[[ "$container" =~ ^[0-9a-f]{64}$ ]] || exit 1
printf '%s\n' "$container" > "$base/container-id.txt"
/work/bowfin/tools/bed-038-n1/docker-local.sh inspect "$container" > "$base/container.json"
/usr/bin/python3 -B - "$base/container.json" "$image" "$supervisor" <<'PY'
import json,sys
x=json.load(open(sys.argv[1], encoding='utf-8'))
if len(x)!=1: raise SystemExit('container count')
c=x[0]; h=c.get('HostConfig',{})
if (c.get('Image')!=sys.argv[2] or not h.get('ReadonlyRootfs')
 or h.get('NetworkMode')!='none' or c.get('State',{}).get('Running')
 or c.get('Config',{}).get('Cmd')!=['/bin/sh','-c',sys.argv[3]]):
 raise SystemExit('container image, root, network or running state')
if 'ALL' not in (h.get('CapDrop') or []): raise SystemExit('capabilities not dropped')
expected={'/usr','/etc','/var','/opt','/work/n1','/work/target'}
mounts=c.get('Mounts') or []
if len(mounts)!=len(expected) or {m.get('Destination') for m in mounts}!=expected:
 raise SystemExit('unexpected mount inventory')
for mount in mounts:
 if mount.get('Type')!='volume' or not mount.get('RW'):
  raise SystemExit('unexpected provisioning mount')
PY
/work/bowfin/tools/bed-038-n1/docker-local.sh cp "$container:/work/bowfin/." "$base/copy/"
manifest=/work/n1/orchestration/evidence/source-manifest.tsv
read -r tag size sha extra < /work/n1/orchestration/evidence/source-manifest.identity
[[ "$tag" == SOURCE_MANIFEST_ONLY && "$size" =~ ^[0-9]+$ && "$sha" =~ ^[0-9a-f]{64}$ && -z "${extra:-}" && $(/usr/bin/stat -c %s "$manifest") == "$size" ]] || exit 1
/usr/bin/python3 -B "$workspace/tools/bed-038-n1/verify-source-export.py" "$base/copy" "$manifest" "$sha" "$candidate" "$tree" > "$base/source-check.json"
printf '%s\n' 'PROVISION_CONTAINER_CONFIGURED_ONLY; actual mounts, source custody, projection and build gates NOT_PROVEN' > "$base/status.txt"
keep_container=true
printf '%s\n' "$base"
