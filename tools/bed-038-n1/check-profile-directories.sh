#!/bin/bash
# Check/create the five exact FC6 profile roots. This is only a directory gate:
# it cannot prove source, toolchain or evidence custody and does not run N1.
set -euo pipefail
umask 022
[[ $# == 1 && ( $1 == dev || $1 == release ) ]] || exit 1
[[ $(/usr/bin/id -u) == 0 && $(/usr/bin/id -g) == 0 && "$PWD" == /work/bowfin ]] || exit 1
for base in /work /work/n1 /work/target; do
    [[ -d "$base" && ! -L "$base" && $(/usr/bin/readlink -e "$base") == "$base" ]] || exit 1
done
for path in /work/n1/home /work/n1/cargo-home /work/n1/tmp "/work/n1/$1" "/work/target/$1"; do
    if [[ ! -e "$path" && ! -L "$path" ]]; then
        /usr/bin/mkdir -m 0700 -- "$path"
    fi
    [[ -d "$path" && ! -L "$path" && $(/usr/bin/readlink -e "$path") == "$path" &&
       $(/usr/bin/stat -c '%u:%g:%a' -- "$path") == 0:0:700 ]] || exit 1
    # Refuse retained contents. Never erase prior output or evidence here.
    [[ -z $(/usr/bin/find "$path" -mindepth 1 -maxdepth 1 -print -quit) ]] || exit 1
done
printf '%s\n' "PROFILE_DIRECTORIES_ONLY profile=$1; custody and execution remain separate gates"
