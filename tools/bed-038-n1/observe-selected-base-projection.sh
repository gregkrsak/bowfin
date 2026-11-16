#!/bin/bash
# Actions-only partial observation. The emitted projection is deliberately not
# accepted as proof of material, source custody, settlement or native entry.
set -euo pipefail
umask 022
[[ $# == 4 ]] || { echo 'usage: observe-selected-base-projection.sh WORKSPACE CANDIDATE TREE IMAGE' >&2; exit 1; }
workspace=$1; candidate=$2; tree=$3; image=$4
[[ $workspace == /* && $candidate =~ ^[0-9a-f]{40}$ && $tree =~ ^[0-9a-f]{40}$ && $image =~ ^sha256:[0-9a-f]{64}$ ]] || exit 1
prep=/work/n1/orchestration/n1-projection-preparation
base=/work/n1/orchestration/evidence/n1-selected-base-observation
scratch=/work/n1/orchestration/n1-selected-base-copy
manifest=/work/n1/orchestration/evidence/source-manifest.tsv
[[ -f $prep/container-id.txt && ! -L $prep/container-id.txt && ! -e $base && ! -e $scratch ]] || exit 1
container=$(/bin/cat "$prep/container-id.txt")
[[ $container =~ ^[0-9a-f]{64}$ ]] || exit 1
read -r tag size sha extra < /work/n1/orchestration/evidence/source-manifest.identity
[[ $tag == SOURCE_MANIFEST_ONLY && $size =~ ^[0-9]+$ && $sha =~ ^[0-9a-f]{64}$ && -z ${extra:-} && $(/usr/bin/stat -c %s "$manifest") == "$size" ]] || exit 1
/usr/bin/mkdir -m 0700 "$base" "$scratch"
started=false
settled=false
finish() {
    if [[ $started == true && $settled == false ]]; then
        set +e
        /work/bowfin/tools/bed-038-n1/settle-supervisor.sh "$container" "$image" "$base/settlement" \
            > "$base/settlement.stdout" 2> "$base/settlement.stderr"
        result=$?
        printf '%s\n' "$result" > "$base/settlement.status"
        set -e
        settled=true
    fi
}
trap finish EXIT
printf 'candidate=%s\ntree=%s\nimage=%s\ncontainer=%s\nmanifest_sha256=%s\n' \
    "$candidate" "$tree" "$image" "$container" "$sha" > "$base/identity.txt"
/usr/bin/date -u +'%Y-%m-%dT%H:%M:%S.%NZ' > "$base/start-utc.txt"
# The client may fail or time out after the daemon accepted start. Enter the
# cleanup path before issuing it, so that outcome is never silently treated as
# an unstarted container.
started=true
/usr/bin/timeout --signal=TERM --kill-after=5s 120s /work/bowfin/tools/bed-038-n1/docker-local.sh start "$container" > "$base/start.stdout" 2> "$base/start.stderr"
check_copy() {
    local label=$1
    /usr/bin/mkdir -m 0700 "$scratch/$label"
    /usr/bin/timeout --signal=TERM --kill-after=5s 120s /work/bowfin/tools/bed-038-n1/docker-local.sh cp "$container:/work/bowfin/." "$scratch/$label/" \
        > "$base/source-$label-copy.stdout" 2> "$base/source-$label-copy.stderr"
    /usr/bin/python3 -B "$workspace/tools/bed-038-n1/verify-source-export.py" "$scratch/$label" "$manifest" "$sha" "$candidate" "$tree" \
        > "$base/source-$label.json" 2> "$base/source-$label.stderr"
    /usr/bin/rm -rf -- "$scratch/$label"
}
check_copy before
set +e
/usr/bin/timeout --signal=TERM --kill-after=10s 3600s /usr/bin/python3 -I -B -S \
    /work/bowfin/tools/bed-038-n1/project-archive-paths.py \
    /work/n1/orchestration/selected-inputs/layer.tar.gz \
    /work/n1/orchestration/selected-inputs/ubuntu \
    /work/bowfin/tools/bed-038-n1/N1-TL1-archives.tsv "$container" "$image" \
    > "$base/projection.json" 2> "$base/projection.stderr"
projection_status=$?
set -e
printf '%s\n' "$projection_status" > "$base/projection.status"
check_copy after
finish
/usr/bin/date -u +'%Y-%m-%dT%H:%M:%S.%NZ' > "$base/end-utc.txt"
# Even a complete byte stream is provisional. Preserve a rejected/incomplete
# record and refuse every downstream build until the independent checks exist.
printf '%s\n' 'INCOMPLETE: projection, live tool/loader custody and exec settlement are not entry authority' > "$base/status.txt"
cat "$base/status.txt" >&2
exit 1
