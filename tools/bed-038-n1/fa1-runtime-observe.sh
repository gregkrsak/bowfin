#!/bin/bash
# Capture this shell's own runtime facts from the eventual chroot. This helper
# never runs a compiler or product. Its host-side parser remains INCOMPLETE;
# no claim is made that another process shares these facts or that custody was
# continuous between observations.
set -euo pipefail
umask 022
[[ $# == 1 && $1 =~ ^[a-z0-9-]{1,48}$ && $PWD == /work/bowfin ]] || exit 1
[[ $(/usr/bin/id -u) == 0 && $(/usr/bin/id -g) == 0 && -d /work/n1/fa1-observations && ! -L /work/n1/fa1-observations ]] || exit 1
base=/work/n1/fa1-observations/$1
[[ ! -e $base && ! -L $base ]] || exit 1
/usr/bin/mkdir -m 0700 "$base"
# The proc paths name this shell, not a cat/stat child. No write is made under
# /work/bowfin. Host-side verification is separate and deliberately partial.
/bin/cat "/proc/$$/status" > "$base/status.txt"
/bin/cat "/proc/$$/mountinfo" > "$base/mountinfo.txt"
/usr/bin/stat -c '%d:%i' /work/bowfin > "$base/source-stat.txt"
/usr/bin/pwd -P > "$base/cwd.txt"
/usr/bin/printf '%s\n' "$$" > "$base/pid.txt"
/usr/bin/printf '%s\n' 'OBSERVATION_ONLY; command association and continuous custody NOT_PROVEN' > "$base/result.txt"
