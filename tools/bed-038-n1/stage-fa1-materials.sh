#!/bin/bash
# Actions-only material staging after OCI bootstrap and runtime-mount setup.
# Source and staged bytes are checked, but installer/loader/cohort custody
# remain unproved. This script does not invoke an installer or build.
set -euo pipefail
umask 022
[[ $# == 0 ]] || exit 1
root=/work/n1/runtime-root
source=$root/work/bowfin
evidence=/work/n1/orchestration/evidence
selected=/work/n1/orchestration/selected-inputs
[[ -d "$root/work/n1" && ! -L "$root/work/n1" && -d "$source" && ! -L "$source" &&
   -d /work/n1/tmp/materials && ! -L /work/n1/tmp/materials &&
   -f "$selected/N1-TL1-MATERIAL-V1.md" && ! -L "$selected/N1-TL1-MATERIAL-V1.md" &&
   ! -e "$root/work/n1/tmp" ]] || exit 1
sudo -n /usr/bin/install -d -o 0 -g 0 -m 0700 "$root/work/n1/tmp"
sudo -n /usr/bin/install -d -o 0 -g 0 -m 0700 "$root/work/n1/fa1-observations"
sudo -n /usr/bin/cp -a -- /work/n1/tmp/materials "$root/work/n1/tmp/materials"
# Verify the exact staged payload bytes independently of the transport copy;
# no package resolution, install script or producer runs here.
sudo -n /usr/bin/setpriv --bounding-set=-sys_admin --no-new-privs /usr/bin/python3 -I -B -S "$source/tools/bed-038-n1/verify-materials.py" \
    "$selected/N1-TL1-MATERIAL-V1.md" "$root/work/n1/tmp/materials/ubuntu" \
    "$root/work/n1/tmp/materials/rust" > "$evidence/fa1-staged-materials.json" \
    2> "$evidence/fa1-staged-materials.stderr"
[[ ! -s "$evidence/fa1-staged-materials.stderr" ]] || exit 1
printf '%s\n' 'STAGED_BYTES_ONLY; actual installer, independent root projection and cohort custody remain INCOMPLETE' > "$evidence/fa1-staged-materials.status"
