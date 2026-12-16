#!/bin/bash
# Construct an immutable source-image snapshot without a source bind mount.
# This is a future Actions orchestration component; it does not provision the
# selected toolchain or authorize a native build. It is not run locally.
set -euo pipefail
umask 022
[[ $# == 3 ]] || { echo 'usage: freeze-source.sh WORKSPACE CANDIDATE TREE' >&2; exit 1; }
workspace=$1; candidate=$2; tree=$3
[[ "$workspace" = /* && "$candidate" =~ ^[0-9a-f]{40}$ && "$tree" =~ ^[0-9a-f]{40}$ ]] || exit 1
[[ -d /work/n1/orchestration && ! -L /work/n1/orchestration && -O /work/n1/orchestration && "$(/usr/bin/readlink -e /work/n1/orchestration)" == /work/n1/orchestration ]] || exit 1
[[ -x /work/bowfin/tools/bed-038-n1/docker-local.sh && -x /usr/bin/python3 ]] || { echo 'required host orchestration tool unavailable' >&2; exit 1; }
base=/work/n1/orchestration/n1-source-freeze
[[ ! -e "$base" ]] || { echo 'source-freeze output already exists' >&2; exit 1; }
mkdir -m 0700 "$base" "$base/context" "$base/copy"
image_tag="n1-source-${candidate:0:16}-${GITHUB_RUN_ID:-0}-${GITHUB_RUN_ATTEMPT:-0}"
container=
cleanup() {
    if [[ -n "$container" ]]; then /work/bowfin/tools/bed-038-n1/docker-local.sh rm "$container" >/dev/null 2>&1 || true; fi
}
trap cleanup EXIT
/usr/bin/python3 -B "$workspace/tools/bed-038-n1/verify-source.py" "$workspace" "$candidate" "$tree" > "$base/source-before.json"
/usr/bin/cp -a -- "$workspace" "$base/context/candidate"
# Git metadata was used to establish ancestry on the host. It is not part of
# the candidate tree, and must not become undeclared build input in the image.
[[ -d "$base/context/candidate/.git" && ! -L "$base/context/candidate/.git" ]] || exit 1
/usr/bin/rm -rf -- "$base/context/candidate/.git"
manifest=/work/n1/orchestration/evidence/source-manifest.tsv
read -r manifest_tag manifest_size manifest_sha manifest_extra < /work/n1/orchestration/evidence/source-manifest.identity
[[ "$manifest_tag" == SOURCE_MANIFEST_ONLY && "$manifest_size" =~ ^[0-9]+$ &&
   "$manifest_sha" =~ ^[0-9a-f]{64}$ && -z "${manifest_extra:-}" &&
   $(/usr/bin/stat -c %s "$manifest") == "$manifest_size" ]] || exit 1
/usr/bin/python3 -B "$workspace/tools/bed-038-n1/verify-source-export.py" "$base/context/candidate" "$manifest" "$manifest_sha" "$candidate" "$tree" > "$base/source-context-check.json"
# Keep build instructions outside the copied source tree. No RUN, download,
# base image, source mount, or source modification occurs.
printf 'FROM scratch\nCOPY candidate/ /work/bowfin/\n' > "$base/context/Dockerfile"
printf 'argv=docker build --network=none --pull=false --no-cache -f Dockerfile -t %s context\n' "$image_tag" > "$base/command.txt"
DOCKER_BUILDKIT=0 /work/bowfin/tools/bed-038-n1/docker-local.sh build --network=none --pull=false --no-cache \
    -f "$base/context/Dockerfile" -t "$image_tag" "$base/context" > "$base/build.stdout" 2> "$base/build.stderr"
image=$(/work/bowfin/tools/bed-038-n1/docker-local.sh image inspect --format '{{.Id}}' "$image_tag")
[[ "$image" =~ ^sha256:[0-9a-f]{64}$ ]] || { echo 'source image identity' >&2; exit 1; }
printf '%s\n' "$image" > "$base/image-id.txt"
container=$(/work/bowfin/tools/bed-038-n1/docker-local.sh create --network=none --read-only --cap-drop=ALL \
    --security-opt=no-new-privileges "$image" /__n1_source_container_must_not_start__)
[[ "$container" =~ ^[0-9a-f]{64}$ ]] || exit 1
/work/bowfin/tools/bed-038-n1/docker-local.sh inspect "$container" > "$base/container.json"
/usr/bin/python3 -B - "$base/container.json" "$image" <<'PY'
import json,sys
records=json.load(open(sys.argv[1], encoding='utf-8'))
if len(records)!=1:
    raise SystemExit('container inspection count')
c=records[0]
if c.get('Image') != sys.argv[2] or not c.get('HostConfig',{}).get('ReadonlyRootfs'):
    raise SystemExit('source image/root filesystem configuration mismatch')
if c.get('Mounts') or c.get('State',{}).get('Running'):
    raise SystemExit('source container has mounts or was started')
if c.get('HostConfig',{}).get('NetworkMode') != 'none':
    raise SystemExit('source container network setting')
PY
/work/bowfin/tools/bed-038-n1/docker-local.sh cp "$container:/work/bowfin/." "$base/copy/"
/usr/bin/python3 -B "$workspace/tools/bed-038-n1/verify-source-export.py" "$base/copy" "$manifest" "$manifest_sha" "$candidate" "$tree" > "$base/source-image-check.json"
# COPY makes a different filesystem tree from the checked-out host source.
# Byte equality does not prove that the actual execution checkout is the same
# checkout required by FA1, nor its continuous read-only custody.
printf '%s\n' 'SOURCE_IMAGE_CONFIGURED_ONLY; distinct source copy; FA1 checkout identity and continuous custody NOT_PROVEN' > "$base/status.txt"
printf '%s\n' "$base"
