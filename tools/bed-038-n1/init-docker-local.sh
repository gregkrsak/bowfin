#!/bin/bash
# Set up one local-only, credential-free Docker control-plane identity.
# This setup is not material, source-custody, or execution evidence.
set -euo pipefail
umask 077
base=/work/n1/orchestration
evidence=$base/evidence
[[ -d "$base" && ! -L "$base" && -O "$base" &&
   -d "$evidence" && ! -L "$evidence" && -O "$evidence" ]] || exit 1
[[ ! -e "$base/docker-home" && ! -L "$base/docker-home" &&
   ! -e "$base/docker-config" && ! -L "$base/docker-config" &&
   ! -e "$evidence/docker-local.identity" && ! -L "$evidence/docker-local.identity" ]] || exit 1
mkdir -m 0700 "$base/docker-home" "$base/docker-config"
real=$(/usr/bin/readlink -e /usr/bin/docker)
[[ $real == /* && -f $real && ! -L $real && $(/usr/bin/stat -c %u "$real") == 0 ]] || exit 1
mode=$(/usr/bin/stat -c %a "$real")
[[ $mode =~ ^[0-7]{3,4}$ ]] && (( (8#$mode & 8#022) == 0 )) || exit 1
client=$(/usr/bin/stat -Lc '%d:%i:%u:%g:%a:%s:%Y:%Z:%F' "$real")
client_sha=$(/usr/bin/sha256sum "$real" | /usr/bin/cut -d ' ' -f 1)
socket=$(/usr/bin/stat -Lc '%d:%i:%u:%g:%a:%F' /var/run/docker.sock)
[[ $socket == *':socket' && $(/usr/bin/stat -Lc %u /var/run/docker.sock) == 0 ]] || exit 1
env_args=(HOME="$base/docker-home" DOCKER_CONFIG="$base/docker-config" DOCKER_BUILDKIT=0 PATH=/usr/bin:/bin LC_ALL=C LANG=C TZ=UTC)
daemon=$(/usr/bin/env -i "${env_args[@]}" /usr/bin/docker --host unix:///var/run/docker.sock info --format '{{.ID}}|{{.ServerVersion}}' </dev/null)
[[ $daemon =~ ^[A-Za-z0-9:._-]{1,128}\|[A-Za-z0-9:._+-]{1,128}$ ]] || exit 1
[[ -z $(/usr/bin/find "$base/docker-home" "$base/docker-config" -mindepth 1 -print -quit) ]] || exit 1
printf '%s\n%s\n%s\n%s\n%s\n' "$real" "$client" "$client_sha" "$socket" "$daemon" > "$evidence/docker-local.identity"
printf '%s\n' 'LOCAL_DOCKER_IDENTITY_ONLY; this is not a source-custody proof' > "$evidence/docker-local.status"
