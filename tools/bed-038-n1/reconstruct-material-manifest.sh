#!/bin/bash
# Reconstruct the published material record from the sole authorized source
# hygiene change (two trailing spaces removed from each of lines 3, 4 and 5).
# The cleaned source and reconstructed bytes are separately authenticated.
set -euo pipefail
umask 022
[[ $# == 0 && ( $PWD == /work/bowfin || $PWD == /work/n1/runtime-root/work/bowfin ) && $(/usr/bin/id -u) == 0 && $(/usr/bin/id -g) == 0 ]] || exit 1
source=$PWD/tools/bed-038-n1/N1-TL1-MATERIAL-V1.md
[[ -f "$source" && ! -L "$source" && $(/usr/bin/stat -c %s -- "$source") == 13055 ]] || exit 1
printf '%s  %s\n' 454b537e8925ae2611f7bba9b19dcc9e913940c9c0ac50f8b097b21699f3e631 "$source" | /usr/bin/sha256sum --check --status
[[ -d /work/n1/tmp && ! -L /work/n1/tmp && $(/usr/bin/readlink -e /work/n1/tmp) == /work/n1/tmp && $(/usr/bin/stat -c '%u:%g:%a' /work/n1/tmp) == 0:0:700 ]] || exit 1
directory=$(/usr/bin/mktemp -d /work/n1/tmp/n1-material-record.XXXXXXXX)
[[ -d "$directory" && ! -L "$directory" && $(/usr/bin/stat -c '%u:%g:%a' "$directory") == 0:0:700 ]] || exit 1
target=$directory/N1-TL1-MATERIAL-V1.md
[[ ! -e "$target" && ! -L "$target" ]] || exit 1
line_number=0
while IFS= read -r line; do
    ((line_number+=1))
    if ((line_number >= 3 && line_number <= 5)); then
        printf '%s  \n' "$line"
    else
        printf '%s\n' "$line"
    fi
done < "$source" > "$target"
[[ -f "$target" && ! -L "$target" && $(/usr/bin/stat -c %s -- "$target") == 13061 ]] || exit 1
printf '%s  %s\n' 4a731aca7e4fedf44c15ab8c650eb721c48471c0812bf5ce3aa578e24b182368 "$target" | /usr/bin/sha256sum --check --status
printf '%s\n' "$target"
