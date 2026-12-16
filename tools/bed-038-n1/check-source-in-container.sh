#!/bin/bash
# Read-only source-byte observation against a candidate-bound external manifest.
# This does not prove mount/namespace custody or permit provisioning or entry.
set -euo pipefail
umask 077
[[ $# == 4 ]] || { echo 'expected MANIFEST SHA256 CANDIDATE TREE' >&2; exit 1; }
manifest=$1; expected_sha=$2; candidate=$3; tree=$4
[[ "$manifest" == /work/n1/tmp/* && "$manifest" != *'/../'* && "$manifest" != *'/./'* &&
   "$expected_sha" =~ ^[0-9a-f]{64}$ && "$candidate" =~ ^[0-9a-f]{40}$ && "$tree" =~ ^[0-9a-f]{40}$ ]] || exit 1
[[ $PWD == /work/bowfin && -d /work/bowfin && ! -L /work/bowfin &&
   -d /work/n1/tmp && ! -L /work/n1/tmp && -f "$manifest" && ! -L "$manifest" ]] || exit 1
[[ $(/usr/bin/id -u) == 0 && $(/usr/bin/id -g) == 0 ]] || exit 1
# Check this exact exec process, not just the supervising container PID.
status=$(/bin/cat "/proc/$$/status")
for key in CapInh CapPrm CapEff CapBnd CapAmb; do
    value=$(/usr/bin/printf '%s\n' "$status" | /usr/bin/awk -v key="$key:" '$1 == key {print $2}')
    [[ "$value" =~ ^0+$ ]] || exit 1
done
[[ $(/usr/bin/printf '%s\n' "$status" | /usr/bin/awk '$1 == "NoNewPrivs:" {print $2}') == 1 ]] || exit 1
metadata=$(/usr/bin/stat -c '%d:%i:%s:%h:%a' -- "$manifest")
[[ $(/usr/bin/stat -c %s -- "$manifest") -le 2097152 && $(/usr/bin/stat -c %h -- "$manifest") == 1 ]] || exit 1
[[ $(/usr/bin/sha256sum -- "$manifest" | /usr/bin/cut -d ' ' -f 1) == "$expected_sha" ]] || exit 1
scratch=$(/usr/bin/mktemp -d /work/n1/tmp/source-check.XXXXXXXX)
cleanup() { /usr/bin/rm -rf -- "$scratch"; }
trap cleanup EXIT
expected=$scratch/expected; actual=$scratch/actual
: > "$expected"
exec 3< "$manifest"
IFS=$'\t' read -r tag header_candidate header_tree extra <&3 || exit 1
[[ "$tag" == N1-SOURCE-MANIFEST-V1 && "$header_candidate" == "$candidate" && "$header_tree" == "$tree" && -z "$extra" ]] || exit 1
files=0; directories=0
while IFS=$'\t' read -r kind path mode size digest oid extra <&3; do
    [[ "$path" =~ ^[A-Za-z0-9_./+@-]+$ && "$path" != /* && "$path" != .git && "$path" != .git/* &&
       "/$path/" != *'/../'* && "/$path/" != *'/./'* && "$path" != *'//'* && -z "$extra" ]] || exit 1
    case "$kind" in
        D)
            [[ -z "${mode:-}" && -z "${size:-}" && -z "${digest:-}" && -z "${oid:-}" &&
               -d "/work/bowfin/$path" && ! -L "/work/bowfin/$path" ]] || exit 1
            printf 'd\t%s\0' "$path" >> "$expected"
            ((directories+=1))
            ;;
        F)
            [[ ( "$mode" == 644 || "$mode" == 755 ) && "$size" =~ ^[0-9]+$ &&
               "$digest" =~ ^[0-9a-f]{64}$ && "$oid" =~ ^[0-9a-f]{40}$ &&
               -f "/work/bowfin/$path" && ! -L "/work/bowfin/$path" ]] || exit 1
            file=/work/bowfin/$path
            before=$(/usr/bin/stat -c '%d:%i:%h:%s:%a:%F' -- "$file")
            [[ $(/usr/bin/stat -c %h -- "$file") == 1 && $(/usr/bin/stat -c %s -- "$file") == "$size" &&
               $(/usr/bin/stat -c %a -- "$file") == "$mode" && $(/usr/bin/stat -c %F -- "$file") == 'regular file' ]] || exit 1
            [[ $(/usr/bin/sha256sum -- "$file" | /usr/bin/cut -d ' ' -f 1) == "$digest" ]] || exit 1
            [[ $(/usr/bin/stat -c '%d:%i:%h:%s:%a:%F' -- "$file") == "$before" ]] || exit 1
            printf 'f\t%s\0' "$path" >> "$expected"
            ((files+=1))
            ;;
        *) exit 1 ;;
    esac
    ((files + directories <= 100000)) || exit 1
done
exec 3<&-
((files > 0)) || exit 1
/usr/bin/sort -z -- "$expected" > "$scratch/expected-sorted"
/usr/bin/find /work/bowfin -mindepth 1 -printf '%y\t%P\0' | /usr/bin/sort -z > "$actual"
/usr/bin/cmp -s -- "$scratch/expected-sorted" "$actual" || exit 1
[[ $(/usr/bin/stat -c '%d:%i:%s:%h:%a' -- "$manifest") == "$metadata" &&
   $(/usr/bin/sha256sum -- "$manifest" | /usr/bin/cut -d ' ' -f 1) == "$expected_sha" ]] || exit 1
printf 'SOURCE_BYTES_ONLY candidate=%s tree=%s manifest_sha256=%s files=%s directories=%s\n' "$candidate" "$tree" "$expected_sha" "$files" "$directories"
