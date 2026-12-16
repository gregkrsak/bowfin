#!/bin/bash
# Execute an orchestration command only against the recorded local daemon.
# All caller-provided Docker environment/context settings are discarded.
set -euo pipefail
umask 077
base=/work/n1/orchestration
identity=$base/evidence/docker-local.identity
[[ -f "$identity" && ! -L "$identity" && -O "$identity" &&
   -d "$base/docker-home" && ! -L "$base/docker-home" && -O "$base/docker-home" &&
   -d "$base/docker-config" && ! -L "$base/docker-config" && -O "$base/docker-config" &&
   $(/usr/bin/stat -c %a "$base/docker-home") == 700 &&
   $(/usr/bin/stat -c %a "$base/docker-config") == 700 ]] || exit 1
[[ -z $(/usr/bin/find "$base/docker-home" "$base/docker-config" -mindepth 1 -print -quit) ]] || exit 1
mapfile -t selected < "$identity"
[[ ${#selected[@]} == 5 && ${selected[2]} =~ ^[0-9a-f]{64}$ &&
   $(/usr/bin/readlink -e /usr/bin/docker) == "${selected[0]}" ]] || exit 1
verify() {
    [[ $(/usr/bin/stat -Lc '%d:%i:%u:%g:%a:%s:%Y:%Z:%F' "${selected[0]}") == "${selected[1]}" &&
       $(/usr/bin/stat -Lc '%d:%i:%u:%g:%a:%F' /var/run/docker.sock) == "${selected[3]}" ]] || return 1
    local actual
    actual=$(/usr/bin/env -i HOME="$base/docker-home" DOCKER_CONFIG="$base/docker-config" DOCKER_BUILDKIT=0 \
        PATH=/usr/bin:/bin LC_ALL=C LANG=C TZ=UTC /usr/bin/docker --host unix:///var/run/docker.sock \
        info --format '{{.ID}}|{{.ServerVersion}}' </dev/null) || return 1
    [[ $actual == "${selected[4]}" ]]
}
verify || { echo 'local Docker identity drift' >&2; exit 1; }
record=$(/usr/bin/mktemp "$base/evidence/docker-command.XXXXXXXX")
{
    printf 'started_utc=%s\nendpoint=unix:///var/run/docker.sock\nargv=' "$(/usr/bin/date -u +'%Y-%m-%dT%H:%M:%S.%NZ')"
    printf '%q ' /usr/bin/docker --host unix:///var/run/docker.sock "$@"
    printf '\n'
} > "$record"
set +e
/usr/bin/env -i HOME="$base/docker-home" DOCKER_CONFIG="$base/docker-config" DOCKER_BUILDKIT=0 \
    PATH=/usr/bin:/bin LC_ALL=C LANG=C TZ=UTC /usr/bin/docker --host unix:///var/run/docker.sock "$@"
status=$?
set -e
post_status=0
verify || { echo 'local Docker identity drift after command' >&2; post_status=1; }
[[ -z $(/usr/bin/find "$base/docker-home" "$base/docker-config" -mindepth 1 -print -quit) ]] || {
    echo 'Docker client configuration changed after command' >&2; post_status=1;
}
printf 'finished_utc=%s\noperation_status=%s\npostcheck_status=%s\n' \
    "$(/usr/bin/date -u +'%Y-%m-%dT%H:%M:%S.%NZ')" "$status" "$post_status" >> "$record"
if [[ $status != 0 ]]; then
    # A later context-check failure is secondary to the operation failure.
    exit "$status"
fi
[[ $post_status == 0 ]] || exit 1
exit "$status"
